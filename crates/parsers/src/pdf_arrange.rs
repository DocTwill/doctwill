//! Decide in which order the painted blocks of a page are read.
//!
//! Columns of running text follow the paint order, which is the only witness
//! for the next column. Without parallel columns the position decides, as on
//! a form: from top to bottom, and from left to right where blocks share a band.
use super::paint::{Cell, Group, Joint, Piece, Row};
use doctwill_pdf::{extractors::forms::begins_with_box, geometry::Rect};

pub(super) struct Unit {
    pub rect: Rect,
    pub lines: usize,
    pub chars: usize,
    /// It begins with a box to tick: the words of all its lines are one item.
    pub item: bool,
    /// Whether it has columns that went behind the names of their rows.
    pub table: bool,
}

impl Unit {
    /// The block of a group that covers a place.
    pub fn of(g: &Group, rect: Rect) -> Self {
        let cells = || g.rows.iter().flat_map(|r| &r.cells);
        let first = cells().next().and_then(|cell| cell.lines.first());
        let mut lines = cells().flat_map(|cell| &cell.lines);
        Self {
            rect,
            lines: g.rows.len(),
            chars: cells().map(Cell::length).sum(),
            table: lines.any(|line| line.joint == Joint::Behind),
            item: first.is_some_and(|line| begins_with_box(line.bits[0].text)),
        }
    }
    fn top(&self) -> f32 {
        self.rect.y + self.rect.height
    }
    fn right(&self) -> f32 {
        self.rect.x + self.rect.width
    }
    /// Its lines. Those of a ruled table are not known.
    fn count(&self) -> usize {
        if self.lines == usize::MAX {
            1
        } else {
            self.lines
        }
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
    /// The first baseline of its last row, and how many lines stand there or above it.
    foot: f32,
    over: usize,
    /// Its place among the blocks of the page.
    at: usize,
}

/// Whether the rows of a block are further ones of a table with others above and below them, which have
/// several fields: they stand as close as the rows of one block do, in type of the same size. The names
/// of the columns can be a little larger than the rows. A line without letters is a rule. Lines of a text
/// stand as close to those around them as its lines do.
fn joins((above, rows, below): (&[Row], &[Row], &[Row])) -> bool {
    let next = |a: Option<&Row>, b: Option<&Row>, reach: f32, sizes: f32| {
        a.zip(b).is_some_and(|(a, b)| {
            let em = a.em().max(b.em());
            a.low() - b.top() < reach * em && (a.em() - b.em()).abs() < sizes * em
        })
    };
    let fields = |row: Option<&Row>| row.is_some_and(|row| row.cells.len() > 1);
    let first = above.iter().filter(|row| fields(Some(row))).count() == 1 && fields(above.last());
    let names = if first { 0.2 } else { 0.1 };
    let near = |reach| {
        next(above.last(), rows.first(), reach, names)
            && next(rows.last(), below.first(), reach, 0.1)
    };
    let mut lines = rows.iter().flat_map(|r| &r.cells).flat_map(|c| &c.lines);
    (fields(above.last()) && fields(below.first()) && near(4.5) || near(1.7))
        && lines.any(|line| line.text().contains(char::is_alphanumeric))
}

/// Puts blocks that stand in the gaps between the rows of another one between these rows, whenever they
/// were painted. A title and the list far below it can be one block, and the text between the two is
/// painted after them. In a table they are rows of it. Nothing else stands there, and no two of the
/// blocks stand beside each other: `heights` has the baselines of all pieces of the page, the lowest
/// first. A line beside the row above it and the one below it, as in a saying next to a paragraph, does
/// not stand between them, although full lines further up and down reach over it. A page with columns
/// of running text follows the paint order.
pub(super) fn filled<'a>(groups: Vec<Group<'a>>, heights: &[f32]) -> Vec<Group<'a>> {
    let (mut blocks, mut units) = (Vec::new(), Vec::new());
    for (at, g) in groups.iter().enumerate().filter(|(_, g)| g.axis == 0) {
        let (Some(first), Some(last)) = (g.rows.first(), g.rows.last()) else {
            continue;
        };
        let (low, top) = (last.low(), first.top() + 0.6 * first.em());
        units.push(Unit::of(g, Rect::new(g.x0, low, g.x1 - g.x0, top - low)));
        let foot = low.max(last.top() - 0.4 * last.em());
        let lines = |from: f32| {
            let cells = g.rows.iter().flat_map(|r| &r.cells);
            cells.flat_map(|c| &c.lines).filter(|l| l.y >= from).count()
        };
        blocks.push(Block {
            low,
            top,
            lines: lines(low),
            foot,
            over: lines(foot),
            at,
        });
    }
    if parallel(&units, |u| !u.table) {
        return groups;
    }
    blocks.sort_by(|a, b| a.low.total_cmp(&b.low));
    // The rows of a block that stand above the text between two heights, if that stands in a gap
    // between them. `ends` are the left and the right end of the text.
    let gap = |g: &Group, ends: (f32, f32), top: f32, low: f32| {
        let row = g.rows.partition_point(|r| r.low() >= top);
        let down = g.rows.get(row).filter(|_| row > 0)?;
        let between = low >= down.top() + 0.6 * down.em();
        let shares = |r: &Row| ends.0.max(r.x0()) < ends.1.min(r.x1());
        (between && (shares(&g.rows[row - 1]) || shares(down))).then_some(row)
    };
    // Where another block stands in this one: whole in one gap, or each of its rows in a gap of its own.
    let places = |block: &Block, other: &Block| {
        let (g, h) = (&groups[block.at], &groups[other.at]);
        let shared = g.x1.min(h.x1) - g.x0.max(h.x0);
        if shared < 0.5 * (g.x1 - g.x0).min(h.x1 - h.x0) {
            return None;
        }
        if let Some(row) = gap(g, (h.x0, h.x1), other.top, other.low) {
            return Some(vec![(row, other.at, None)]);
        }
        let rows = h
            .rows
            .iter()
            .enumerate()
            .take(if h.head == 0 { INSIDE } else { 0 });
        let rows = rows.map(|(at, r)| {
            let row = gap(g, (r.x0(), r.x1()), r.top() + 0.6 * r.em(), r.low())?;
            Some((row, other.at, Some(at)))
        });
        let rows = rows.collect::<Option<Vec<_>>>()?;
        (rows.len() == h.rows.len()).then_some(rows)
    };
    let mut into: Vec<Vec<(usize, usize, Option<usize>)>> = vec![Vec::new(); groups.len()];
    let mut held = vec![false; groups.len()];
    for block in &blocks {
        let within = |y: f32| heights.partition_point(|height| *height < y);
        // The next block can begin beside a field of the last row that has several lines. That is no gap.
        // Type with a size below zero reaches down from its line, and the foot of a block can stand above its top.
        let others = within(block.top).saturating_sub(within(block.foot));
        let others = others.saturating_sub(block.over);
        let from = blocks.partition_point(|other| other.low <= block.foot);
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
        let rows = inside.iter().rev().map(|other| places(block, other));
        if let Some(rows) = rows.collect::<Option<Vec<_>>>() {
            into[block.at] = rows.concat();
            into[block.at].iter().for_each(|late| held[late.1] = true);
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
        for &(row, other, only) in &into[at] {
            rows.extend(rest.by_ref().take(row - from));
            from = row;
            let late = match only {
                None => groups[other].take(),
                Some(only) => groups[other].as_mut().map(|g| {
                    let cells = std::mem::take(&mut g.rows[only].cells);
                    Group::of(g.axis, vec![Row { cells }])
                }),
            };
            let Some(late) = late else {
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

/// Puts the last rows of a block between the first ones of the next block, if the pen went up again and
/// they stand there: a producer can paint the first lines of all items before their other lines.
pub(super) fn threaded(groups: Vec<Group>) -> Vec<Group> {
    /// Rows of the first block that the pen can have painted too early.
    const EARLY: usize = 8;
    let mut out: Vec<Group> = Vec::with_capacity(groups.len());
    for mut below in groups {
        let Some(above) = out.last_mut() else {
            out.push(below);
            continue;
        };
        if let Some((from, rows)) = thread(above, &mut below, EARLY) {
            let mut all = std::mem::take(&mut above.rows);
            all.truncate(from);
            all.extend(rows);
            *above = Group::of(above.axis, all);
        } else {
            out.push(below);
        }
    }
    out
}

/// Whether a row begins with the number or the sign of an item.
fn names_item(row: &Row) -> bool {
    let text = row
        .cells
        .first()
        .and_then(|cell| cell.lines.first())
        .map(Piece::text);
    text.is_some_and(|text| {
        text.split_whitespace()
            .next()
            .is_some_and(super::columns::enumerator)
    })
}

/// The rows of two blocks from the height on where the second one begins, one below the other, and the
/// place of the first of them in the first block. None if they do not stand between each other.
fn thread<'a>(a: &mut Group<'a>, b: &mut Group<'a>, most: usize) -> Option<(usize, Vec<Row<'a>>)> {
    let (last, first) = (a.rows.last()?, b.rows.first()?);
    let em = last.em().max(first.em());
    let shared = a.x1.min(b.x1) - a.x0.max(b.x0);
    if a.axis != b.axis
        || a.head + b.head > 0
        || (last.em() - first.em()).abs() > 0.1 * em
        || first.top() < last.low() + 0.8 * em
        || shared < 0.5 * (a.x1 - a.x0).min(b.x1 - b.x0)
    {
        return None;
    }
    let level = |r: &Row, s: &Row| (r.top() - s.top()).abs() < 0.2 * em;
    let from = (a.rows).partition_point(|r| r.top() > first.top() && !level(r, first));
    let early = &a.rows[from..];
    if from == 0 || early.len() > most || !early.iter().all(names_item) {
        return None;
    }
    // The order of all rows, and whether each one goes on in the line of the row before it.
    let (mut i, mut j) = (from, 0);
    let mut order: Vec<(bool, usize, bool)> = Vec::with_capacity(most + b.rows.len());
    let mut between = 0;
    while i < a.rows.len() || j < b.rows.len() {
        let (r, s) = (a.rows.get(i), b.rows.get(j));
        if let (Some(r), Some(s)) = (r, s)
            && level(r, s)
        {
            let (r1, s0) = (r.cells.last()?.x1, s.cells.first()?.x0);
            if r1 > s0 {
                return None;
            }
            order.extend([(true, i, false), (false, j, true)]);
            (i, j) = (i + 1, j + 1);
            continue;
        }
        let upper = s.is_none_or(|s| r.is_some_and(|r| r.top() > s.top()));
        order.push((upper, if upper { i } else { j }, false));
        between += usize::from(upper && j > 0 && s.is_some());
        (i, j) = (i + usize::from(upper), j + usize::from(!upper));
    }
    let mut low = f32::MAX;
    let clear = order.iter().all(|&(of_a, at, goes_on)| {
        let row = if of_a { &a.rows[at] } else { &b.rows[at] };
        let clear = goes_on || low - row.top() >= 0.8 * em;
        low = row.low().min(if goes_on { low } else { f32::MAX });
        clear
    });
    if !clear || between == 0 {
        return None;
    }
    let mut rows: Vec<Row> = Vec::with_capacity(order.len());
    for (of_a, at, goes_on) in order {
        let cells = std::mem::take(
            &mut if of_a {
                &mut a.rows[at]
            } else {
                &mut b.rows[at]
            }
            .cells,
        );
        match rows.last_mut().filter(|_| goes_on) {
            Some(row) => row.cells.extend(cells),
            None => rows.push(Row { cells }),
        }
    }
    Some((from, rows))
}

/// Joins the rows of a table that stand far from each other, each painted as a block of its own: they
/// have the same fields, three or more, and each field stands at one place in all of them.
pub(super) fn spread(groups: Vec<Group>) -> Vec<Group> {
    const FAR: f32 = 10.;
    let next = |above: &Group, below: &Group| {
        let (Some(a), Some(b)) = (above.rows.last(), below.rows.first()) else {
            return false;
        };
        let em = a.em().max(b.em());
        let near = |a: f32, b: f32| (a - b).abs() < 0.5 * em;
        let same = |(a, b): (&Cell, &Cell)| {
            near(a.x0, b.x0) || near(a.x1, b.x1) || near((a.x0 + a.x1) / 2., (b.x0 + b.x1) / 2.)
        };
        above.axis == below.axis
            && a.cells.len() >= 3
            && a.cells.len() == b.cells.len()
            && (0.45 * em..FAR * em).contains(&(a.low() - b.top()))
            && a.cells.iter().zip(&b.cells).all(same)
    };
    let mut runs: Vec<Vec<Group>> = Vec::with_capacity(groups.len());
    for g in groups {
        match runs.last_mut() {
            Some(run) if run.last().is_some_and(|last| next(last, &g)) => run.push(g),
            _ => runs.push(vec![g]),
        }
    }
    let mut out = Vec::with_capacity(runs.len());
    for run in runs {
        if run.len() > 1 {
            let axis = run[0].axis;
            let rows = run.into_iter().flat_map(|g| g.rows);
            out.push(Group::of(axis, rows.collect()));
        } else {
            out.extend(run);
        }
    }
    out
}

fn parallel(units: &[Unit], of: impl Fn(&Unit) -> bool) -> bool {
    let prose = units.iter().filter(|u| u.prose() && of(u));
    let prose: Vec<_> = prose.take(200).collect();
    prose
        .iter()
        .enumerate()
        .any(|(i, a)| prose[..i].iter().any(|b| a.beside(b) > 24.))
}

/// Blocks of a page that are looked at in pairs. More of them are a drawing, or a page of many short lines.
const PAIRED: usize = 600;

/// Three lines of text: a title stands closer above the column that it belongs to.
const FAR: f32 = 36.;

/// Lines that are painted before others above them in their column, or lines painted behind others below them, if these
/// are fewer: one line painted late can stand above all others.
fn raised(units: &[Unit]) -> usize {
    let mut late = vec![false; units.len()];
    let mut early = 0;
    for (n, a) in units.iter().enumerate() {
        let mut raised = false;
        for (b, late) in units.iter().zip(&mut late).skip(n + 1) {
            let shared = a.right().min(b.right()) - a.rect.x.max(b.rect.x);
            let column = shared > 0.2 * a.rect.width.min(b.rect.width);
            if column && b.rect.y > a.top() - 2. {
                (*late, raised) = (true, true);
            }
        }
        early += if raised { a.count() } else { 0 };
    }
    let late = units.iter().zip(late).filter(|(_, late)| *late);
    early.min(late.map(|(u, _)| u.count()).sum())
}

/// For each block the ones that have to come before it by their places: those above it in its column, and the left one of
/// two columns of text of one width if the right one was painted before any of it. A foot note is painted behind the
/// text of both columns.
fn held(units: &[Unit]) -> Vec<Vec<bool>> {
    let ends = |a: &Unit, b: &Unit| {
        let shared = a.right().min(b.right()) - a.rect.x.max(b.rect.x);
        let (narrow, wide) = (
            a.rect.width.min(b.rect.width),
            a.rect.width.max(b.rect.width),
        );
        (shared > 0.2 * narrow, narrow > 0.8 * wide)
    };
    // The first painted block of the column above each block, or itself.
    let begins: Vec<usize> = (units.iter().enumerate())
        .map(|(n, a)| {
            let above = |b: &&Unit| ends(a, b) == (true, true) && b.top() >= a.top() - 2.;
            units.iter().position(|b| above(&b)).unwrap_or(n)
        })
        .collect();
    let before = |(m, a): (usize, &Unit), (n, b): (usize, &Unit)| match ends(a, b) {
        (true, _) => a.rect.y > b.top() - 2.,
        (_, alike) => {
            let left = alike && a.rect.x < b.rect.x && (m < n || begins[m] > n);
            left && a.beside(b) > 24. && a.prose() && b.prose()
        }
    };
    let row = |b| units.iter().enumerate().map(|a| before(a, b)).collect();
    units.iter().enumerate().map(row).collect()
}

/// The blocks that stand at a wrong place among the painted ones: those that have to be taken out until each of the others
/// comes behind the ones that it has to follow. First goes the block with the most lines against each of its own, as the
/// number of the page that was painted before all of its text.
fn misplaced(units: &[Unit], held: &[Vec<bool>]) -> Vec<usize> {
    let wrong = |a: usize, b: usize| held[a.min(b)][a.max(b)];
    let others = |a: usize| (0..units.len()).filter(move |&b| b != a);
    let mut against: Vec<usize> = (0..units.len())
        .map(|a| {
            let against = others(a).filter(|&b| wrong(a, b));
            against.map(|b| units[b].count()).sum()
        })
        .collect();
    let mut out = Vec::new();
    loop {
        let weight = |a: usize| against[a] as f32 / units[a].count().max(1) as f32;
        let left = (0..units.len()).filter(|&a| against[a] > 0);
        let Some(most) = left.max_by(|&a, &b| weight(a).total_cmp(&weight(b))) else {
            out.sort_unstable();
            return out;
        };
        out.push(most);
        against[most] = 0;
        for b in others(most).filter(|&b| wrong(most, b)) {
            against[b] = against[b].saturating_sub(units[most].count());
        }
    }
}

/// The blocks as they were painted, but these ones each at its place: behind the last one that they have to follow and
/// before the first one below them, as a title that was painted last, or behind all if they stand below all running text.
/// One of a line or two, or three, that stands far above the next one of its column, while no block beside it begins
/// higher, belongs to the whole page and not to the column, as the author of an article at the top right.
/// `None` if running text above one of them comes behind a block below it: the columns of two articles were painted by
/// turns then, and the headline of the lower one stands across them.
fn placed(units: &[Unit], held: &[Vec<bool>], moved: &[usize]) -> Option<Vec<usize>> {
    let mut order: Vec<usize> = (0..units.len()).filter(|n| !moved.contains(n)).collect();
    let text = order.iter().map(|&n| &units[n]).filter(|u| u.prose());
    let text: Vec<&Unit> = text.collect();
    let above = |a: &Unit, b: &Unit| a.rect.y > b.top() - 2.;
    for &m in moved {
        let this = &units[m];
        let next = order.iter().position(|&n| held[n][m]);
        let last = order.iter().rposition(|&n| held[m][n]);
        let last = last.map(|last| last + 1);
        let at = match (last, next) {
            _ if text.iter().all(|u| above(u, this)) => order.len(),
            (_, Some(next))
                if order[next..]
                    .iter()
                    .any(|&n| held[m][n] && units[n].prose()) =>
            {
                return None;
            }
            (Some(last), Some(next)) if last < next => {
                let below = |n: &usize| above(this, &units[*n]);
                let between = order[last..next].iter().position(below);
                between.map_or(next, |n| last + n)
            }
            (None, Some(next))
                if this.lines <= 3 && this.rect.y - units[order[next]].top() > FAR =>
            {
                let before = &order[..next];
                let first = before.iter().position(|&n| !above(&units[n], this));
                let beside = |n: &usize| units[*n].top() <= this.top() + 2.;
                let first = first.filter(|&first| before[first..].iter().all(beside));
                first.unwrap_or(next)
            }
            _ => next.or(last).unwrap_or(order.len()),
        };
        order.insert(at, m);
    }
    Some(order)
}

/// The blocks in the order of painting, if that is one to read.
///
/// The producer may have painted the page backwards. A step up belongs to the next column; only a few blocks, such as
/// captions, are painted later. Or one step, or two or three, bring up much of the page: then it painted the lower part
/// before the upper one, and the places decide, or a title last. If no more than a fifth of the lines stand at a wrong
/// place, only these go to theirs: the white of the page would cut the columns where a picture stands at one height in
/// both. The products of a catalogue are painted one by one, in many steps, and each of them stays whole. Lists that
/// have got their figures are no columns of text: beside each other they need an order without any step up.
fn as_painted(units: &[Unit]) -> Option<Vec<usize>> {
    let painted = || (0..units.len()).collect();
    let back = units
        .windows(2)
        .filter(|w| w[1].top() > w[0].top() + 2. && w[1].rect.x <= w[0].right() - 2.)
        .count();
    if back == 0 {
        return Some(painted());
    }
    if !parallel(units, |u| !u.table) {
        return None;
    }
    if back <= 3 && units.len() <= PAIRED {
        let all: usize = units.iter().map(Unit::count).sum();
        let raised = raised(units);
        let much = if back == 1 {
            3 * raised > all
        } else {
            5 * raised > 2 * all
        };
        if much {
            let held = held(units);
            let moved = misplaced(units, &held);
            let lines: usize = moved.iter().map(|&n| units[n].count()).sum();
            return (5 * lines <= all)
                .then(|| placed(units, &held, &moved))
                .flatten();
        }
    }
    // A table that is read line by line has many blocks of its own.
    let blocks = units.iter().filter(|u| !u.table).count();
    (back <= 3 || back * 4 <= blocks).then(painted)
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

/// The blocks as the white of the page parts them, from top to bottom and from left to right.
fn in_bands(units: &[Unit]) -> Vec<usize> {
    let mut sorted = Vec::with_capacity(units.len());
    cut(units, (0..units.len()).collect(), 0, &mut sorted);
    sorted
}

/// Indices of the blocks, which are given in paint order.
pub(super) fn order(units: &[Unit]) -> Vec<usize> {
    let painted = if parallel(units, |_| true) {
        as_painted(units)
    } else {
        None
    };
    let Some(mut order) = painted else {
        return in_bands(units);
    };
    margins(units, &mut order);
    order
}

#[cfg(test)]
mod tests {
    use super::super::paint::{pieces, tests::run};
    use super::*;

    /// Type with a size below zero reaches down from its line, so the foot of such a block stands above its top.
    #[test]
    fn type_with_a_size_below_zero_holds_no_other_block() {
        let spans = [
            run("Harbour", 50., 700., 5., 0),
            run("Ferry", 50., 697., 5., 1),
        ];
        let mut pieces = pieces(&spans).unwrap();
        pieces[0].em = -10.;
        let groups = pieces.into_iter().map(|piece| {
            let cells = vec![Cell::of(vec![piece])];
            Group::of(0, vec![Row { cells }])
        });
        assert_eq!(filled(groups.collect(), &[697., 700.]).len(), 2);
    }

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
            table: false,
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

    /// A page can be painted from its middle on: the last sections, the columns at its foot, and then the first
    /// sections. A few lines painted late, such as a note beside a picture, do not count.
    #[test]
    fn the_lower_part_painted_first_comes_behind_the_upper_one() {
        let page = |first: usize| {
            let unit = |x: f32, right: f32, low: f32, top: f32, lines| Unit {
                rect: Rect::new(x, low, right - x, top - low),
                lines,
                chars: 40 * lines,
                item: false,
                table: false,
            };
            order(&[
                unit(50., 550., 700., 720., 1),
                unit(50., 550., 290., 350., 5),
                unit(50., 290., 100., 270., 14),
                unit(310., 550., 100., 270., 14),
                unit(50., 550., 690. - 12. * first as f32, 690., first),
            ])
        };
        assert_eq!(page(20), [0, 4, 1, 2, 3]);
        assert_eq!(page(4), [0, 1, 2, 3, 4]);
    }

    /// Titles that are painted after all text bring up most of a page, but only they go to their places: a picture at one
    /// height in both columns does not cut these, nor do the notes at the foot of the left one come before the right one.
    #[test]
    fn titles_painted_last_leave_the_columns_whole() {
        let unit = |x: f32, low: f32, top: f32, lines| Unit {
            rect: Rect::new(x, low, 230., top - low),
            lines,
            chars: 40 * lines,
            item: false,
            table: false,
        };
        // The number of the page is painted first.
        let number = || unit(50., 30., 42., 1);
        let halves = [
            number(),
            unit(50., 500., 700., 16),
            unit(50., 100., 400., 24),
            unit(320., 500., 700., 16),
            unit(320., 100., 400., 24),
            unit(50., 410., 422., 1),
            unit(320., 410., 422., 1),
        ];
        assert_eq!(order(&halves), [1, 5, 2, 3, 6, 4, 0]);
        let notes = [
            number(),
            unit(50., 300., 700., 32),
            unit(320., 100., 700., 48),
            unit(50., 200., 260., 6),
            unit(50., 720., 732., 1),
        ];
        assert_eq!(order(&notes), [4, 1, 2, 3, 0]);
        // The author of the article at the top right, and the first line of a column.
        let author = |low: f32| {
            order(&[
                number(),
                unit(50., 100., 700., 48),
                unit(320., 100., low - 20., 40),
                unit(50., 716., 728., 1),
                unit(320., 676., 700., 2),
            ])
        };
        assert_eq!(author(640.), [3, 4, 1, 2, 0]);
        assert_eq!(author(676.), [3, 1, 4, 2, 0]);
    }

    /// The headline of the lower one of two articles is painted last. If the running text above it comes behind the text
    /// below it, the two were painted by turns, and it has no place. A label or a title there says nothing.
    #[test]
    fn a_headline_between_articles_that_are_painted_by_turns_has_no_place() {
        let unit = |x: f32, width: f32, low: f32, top: f32, lines| Unit {
            rect: Rect::new(x, low, width, top - low),
            lines,
            chars: 40 * lines,
            item: false,
            table: false,
        };
        let find = |above: usize| {
            let units = [
                unit(14., 130., 50., 345., 26),
                unit(159., 130., 510., 763., above),
                unit(14., 205., 360., 390., 2),
            ];
            placed(&units, &held(&units), &[2])
        };
        assert_eq!(find(20), None);
        assert_eq!(find(1), Some(vec![2, 0, 1]));
    }

    /// The products of a catalogue are painted one by one, each with its text before its title or its price above it.
    #[test]
    fn products_that_are_painted_one_by_one_stay_whole() {
        let unit = |x: f32, low: f32, lines| Unit {
            rect: Rect::new(x, low, 200., 12. * lines as f32),
            lines,
            chars: 40 * lines,
            item: false,
            table: false,
        };
        let page = [
            unit(50., 500., 5),
            unit(50., 600., 3),
            unit(300., 500., 5),
            unit(300., 600., 3),
        ];
        assert_eq!(order(&page), [0, 1, 2, 3]);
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
                table: false,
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

    /// A page whose table was read line by line, so that each row is a block, and with four titles above it
    /// that are painted last, from the lowest to the highest. The rows do not make these steps up few.
    #[test]
    fn the_rows_of_a_table_do_not_speak_for_the_order_of_the_paint() {
        let page = |table| {
            let unit = |x: f32, right: f32, low: f32, top: f32, lines, chars, table| Unit {
                rect: Rect::new(x, low, right - x, top - low),
                lines,
                chars,
                item: false,
                table,
            };
            let mut units = vec![
                unit(50., 290., 100., 700., 40, 1600, false),
                unit(320., 560., 450., 600., 10, 500, false),
            ];
            units.extend((0..16).map(|n| {
                let low = 290. - 12. * n as f32;
                unit(320., 560., low, low + 8., 1, 30, table)
            }));
            units.extend((0..4).map(|n| {
                let low = 320. + 30. * n as f32;
                unit(320., 560., low, low + 10., 1, 20, false)
            }));
            order(&units)
        };
        let text_first = |order: Vec<usize>| {
            let place = |unit| order.iter().position(|n| *n == unit);
            place(21) < place(2)
        };
        assert!(text_first(page(true)));
        assert!(!text_first(page(false)));
    }
}
