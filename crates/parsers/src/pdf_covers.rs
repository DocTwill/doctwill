//! Which columns a heading covers.
//!
//! Nothing in a page says that a cell is merged. A heading over three columns is a text above
//! them, and a reader sees from lines and places what it covers: a short rule below it, a shaded
//! box around it, or its place in the middle of its columns. A heading that can be read in two
//! ways stays over the column below it, because a wrong name is worse than none.
use super::columns::Column;
use crate::pdf_sheet::Area;
use doctwill_core::Shown;
use std::{collections::HashSet, ops::RangeInclusive};

/// Lines looked at for one table.
const MAX_LOOKS: usize = 2_000_000;
/// Upright lines and boxes around one table.
const MAX_WALLS: usize = 20_000;
/// Ranges of columns that one text can stand in the middle of, from the widest.
const MAX_RANGES: usize = 8;

/// A text of a table: the first and the last column that it stands over, and its place.
#[derive(Clone, Copy, Debug)]
pub(super) struct Text {
    pub first: usize,
    pub last: usize,
    pub x0: f32,
    pub x1: f32,
    /// The baselines of its first and its last line.
    pub top: f32,
    pub low: f32,
    pub em: f32,
}

impl Text {
    fn middle(&self) -> f32 {
        (self.x0 + self.x1) * 0.5
    }
}

/// The columns that a text covers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Cover {
    pub row: usize,
    /// The number of the text in its row.
    pub text: usize,
    pub first: usize,
    pub last: usize,
}

/// The lower edges of what a page draws, from the top down, and its upright lines from left to
/// right, in the frame of a writing direction.
pub(super) struct Edges {
    level: Vec<Area>,
    upright: Vec<Area>,
    /// The boxes that are high enough for a line of text.
    boxes: Vec<Area>,
}

/// The boxes of a page in the frame of a writing direction.
pub(super) fn turned(boxes: &[Area], axis: i8) -> Vec<Area> {
    let place = |x: f32, y: f32| match axis {
        1 => (y, -x),
        -1 => (-y, x),
        2 => (-x, -y),
        _ => (x, y),
    };
    let turned = |b: &Area| {
        let (p, q) = (place(b.x0, b.y0), place(b.x1, b.y1));
        Area {
            x0: p.0.min(q.0),
            y0: p.1.min(q.1),
            x1: p.0.max(q.0),
            y1: p.1.max(q.1),
        }
    };
    boxes.iter().map(turned).collect()
}

impl Edges {
    pub fn of(boxes: &[Area], axis: i8) -> Self {
        let boxes = turned(boxes, axis);
        let upright = |b: &&Area| b.width() < 2.5 && b.height() >= 3.;
        let mut upright: Vec<Area> = boxes.iter().filter(upright).copied().collect();
        upright.sort_by(|a, b| a.x0.total_cmp(&b.x0));
        let high = |b: &&Area| b.width() >= 3. && b.height() > 5.;
        let high: Vec<Area> = boxes.iter().filter(high).copied().collect();
        let mut level = boxes;
        level.retain(|b| b.width() >= 3.);
        level.sort_by(|a, b| b.y0.total_cmp(&a.y0).then(a.x0.total_cmp(&b.x0)));
        Self {
            level,
            upright,
            boxes: high,
        }
    }

    /// The upright lines that some texts of a table stand between, and the boxes behind them.
    fn around(&self, rows: &[Vec<Text>], columns: &[Column]) -> [Vec<Area>; 2] {
        let em = rows.iter().flatten().map(|t| t.em).fold(0., f32::max);
        let left = columns[0].x0 - 3. * em;
        let right = columns[columns.len() - 1].x1 + 3. * em;
        let top = rows
            .iter()
            .flatten()
            .map(|t| t.top)
            .fold(f32::MIN, f32::max);
        let low = rows
            .iter()
            .flatten()
            .map(|t| t.low)
            .fold(f32::MAX, f32::min);
        [&self.upright, &self.boxes].map(|all| {
            let near = all.iter().filter(|b| b.y0 < top + em && b.y1 > low);
            let near = near.filter(|b| b.x1 > left && b.x0 < right);
            near.take(MAX_WALLS).copied().collect()
        })
    }

    /// The ends of the first line below a text that reaches over it, above the baseline `next`,
    /// and the ends of the whole line that it is a piece of.
    pub fn below(&self, t: &Text, next: f32, looks: &mut usize) -> Option<[(f32, f32); 2]> {
        let from = self.level.partition_point(|e| e.y0 > t.low + 0.15 * t.em);
        let to = self.level.partition_point(|e| e.y0 > next + 0.4 * t.em);
        let over = |line: &(f32, f32)| {
            line.0 <= t.x0 + 0.2 * t.em && line.1 >= t.x1 - 0.2 * t.em && line.0 < line.1
        };
        let near = self.level.get(from..to)?;
        for level in near.chunk_by(|a, b| a.y0 - b.y0 < 0.75) {
            *looks = looks.checked_sub(level.len())?;
            let mut pieces: Vec<(f32, f32)> = level.iter().map(|e| (e.x0, e.x1)).collect();
            pieces.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut lines: Vec<(f32, f32)> = Vec::new();
            for piece in &pieces {
                match lines.last_mut() {
                    Some(line) if piece.0 - line.1 <= 1. => line.1 = line.1.max(piece.1),
                    _ => lines.push(*piece),
                }
            }
            if let Some(line) = lines.into_iter().find(over) {
                let width = |p: &(f32, f32)| p.1 - p.0;
                let piece = pieces.into_iter().filter(over);
                let piece = piece.min_by(|a, b| width(a).total_cmp(&width(b)));
                return Some([piece.unwrap_or(line), line]);
            }
        }
        None
    }
}

/// The columns below a line. Each one lies below it as a whole or not at all.
fn under(line: (f32, f32), columns: &[Column]) -> Option<(usize, usize)> {
    let mut range: Option<(usize, usize)> = None;
    for (k, c) in columns.iter().enumerate() {
        let width = (c.x1 - c.x0).max(0.1);
        let part = (c.x1.min(line.1) - c.x0.max(line.0)) / width;
        if part >= 0.8 {
            range = Some((range.map_or(k, |r| r.0), k));
        } else if part > 0.2 {
            return None;
        }
    }
    range
}

/// The ends of the line below a text and of the whole line that it is a piece of.
pub(super) type Below = Option<[(f32, f32); 2]>;

/// What the lines of the page say about a text.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Ruled {
    /// The line below it runs over these columns.
    Range(usize, usize),
    /// It has a line of its own over its column.
    One,
    Nothing,
}

pub(super) fn ruled(t: &Text, below: Below, columns: &[Column]) -> Ruled {
    let Some([piece, line]) = below else {
        return Ruled::Nothing;
    };
    let whole = (0, columns.len() - 1);
    for ends in [piece, line] {
        // A line as long as the text underlines it, sometimes with a blank before or after it.
        let (left, right) = ((ends.0 - t.x0).abs(), (ends.1 - t.x1).abs());
        if left.min(right) < 0.2 * t.em && left.max(right) < 0.35 * t.em {
            continue;
        }
        let range = under(ends, columns).filter(|r| *r != whole);
        let Some((first, last)) = range.filter(|r| r.0 <= t.first && t.last <= r.1) else {
            continue;
        };
        if first < last {
            return Ruled::Range(first, last);
        }
        // The pieces of a longer line can be as wide as the columns.
        if piece == line {
            return Ruled::One;
        }
    }
    Ruled::Nothing
}

/// How a table draws the lines of its rows.
struct Drawn {
    /// What stands below each text.
    below: Vec<Vec<Below>>,
    /// The columns above lines that run below an amount and a sign of its own, as the line below a
    /// sum does. The two are one cell, and such lines do not end where the columns do.
    loose: HashSet<Range>,
    /// The columns above lines that run below any two texts of one row.
    shared: HashSet<Range>,
    /// Whether each text is only a sign.
    signs: Vec<Vec<bool>>,
    /// Whether some value of a column has a line that ends with the column.
    single: Vec<bool>,
    /// The cell that upright lines draw around each text.
    cells: Vec<Vec<Ruled>>,
    /// The first row of values.
    body: usize,
}

/// The columns of the box behind a heading that is alone in it and stands in its middle.
fn boxed(t: &Text, texts: &[Text], columns: &[Column], boxes: &[Area]) -> Ruled {
    let around = |b: &&Area| {
        b.x0 <= t.x0 + 0.2 * t.em
            && b.x1 >= t.x1 - 0.2 * t.em
            && b.y0 <= t.low + 0.1 * t.em
            && b.y1 >= t.top + 0.6 * t.em
            // The background of a whole head or table says nothing about its cells.
            && b.height() < t.top - t.low + 3. * t.em
    };
    let own = boxes.iter().filter(around);
    let own = own.min_by(|a, b| a.width().total_cmp(&b.width()));
    let Some(own) = own.filter(|b| {
        let others = |o: &&Text| o.x0 != t.x0 && o.x1 > b.x0 && o.x0 < b.x1;
        !texts.iter().any(|o| others(&o)) && ((b.x0 + b.x1) * 0.5 - t.middle()).abs() < NEAR * t.em
    }) else {
        return Ruled::Nothing;
    };
    match under((own.x0, own.x1), columns) {
        Some((first, last)) if first < last && first <= t.first && t.last <= last => {
            Ruled::Range(first, last)
        }
        _ => Ruled::Nothing,
    }
}

/// The cells that a page draws around the texts of each row.
///
/// A line between two columns that goes on in the row below and not through this row leaves one
/// cell over both. A text that is alone behind a line, in the middle of the columns there, covers
/// them too, and so does a heading in the middle of a box of its own.
fn cells(rows: &[Vec<Text>], columns: &[Column], body: usize, edges: &Edges) -> Vec<Vec<Ruled>> {
    let [walls, boxes] = edges.around(rows, columns);
    let mut out: Vec<Vec<Ruled>> = rows.iter().map(|r| vec![Ruled::Nothing; r.len()]).collect();
    let mut looks = MAX_LOOKS;
    let whole = Ruled::Range(0, columns.len() - 1);
    for (texts, out) in rows.iter().zip(&mut out).take(body) {
        if texts.len() == columns.len() || looks < texts.len() * boxes.len() {
            continue;
        }
        looks -= texts.len() * boxes.len();
        for (t, out) in texts.iter().zip(out) {
            *out = boxed(t, texts, columns, &boxes);
            if *out == whole {
                *out = Ruled::Nothing;
            }
        }
    }
    // The lines before the columns at the height of a text, and the one behind the last column.
    let last = columns.len();
    let mut at = |y: f32| -> Option<Vec<Option<f32>>> {
        looks = looks.checked_sub(walls.len() + 1)?;
        let mut before = vec![None; last + 1];
        for w in walls.iter().filter(|w| w.y0 <= y && y <= w.y1) {
            let k = columns.partition_point(|c| (c.x0 + c.x1) * 0.5 < w.x0);
            // The last one before the first text, and the first one behind the last.
            if before[k].is_none() || k < last {
                before[k] = Some(w.x0);
            }
        }
        Some(before)
    };
    if walls.is_empty() {
        return out;
    }
    let mut below: Option<Vec<bool>> = None;
    for (row, texts) in rows.iter().enumerate().rev() {
        let mut here = None;
        for (i, t) in texts.iter().enumerate() {
            let Some(before) = at((t.top + t.low) * 0.5 + 0.3 * t.em) else {
                return out;
            };
            // A line through a text belongs to something else.
            let cut = |w: &&Area| {
                w.x0 > t.x0
                    && w.x1 < t.x1
                    && w.y0 <= t.low + 0.3 * t.em
                    && w.y1 >= t.low + 0.3 * t.em
            };
            if t.last >= last || walls.iter().any(|w| cut(&w)) {
                continue;
            }
            let first = (0..=t.first).rev().find(|k| before[*k].is_some());
            let end = (t.last + 1..=last).find(|k| before[*k].is_some());
            here.get_or_insert_with(|| vec![false; last + 1]);
            if let Some(here) = &mut here {
                let lines = here.iter_mut().zip(&before);
                lines.for_each(|(a, b)| *a |= b.is_some());
            }
            let Some(below) = below.as_ref().filter(|_| first.is_some() || end.is_some()) else {
                continue;
            };
            // Without a line at the end of the table no row has one there.
            let (a, b) = (first.unwrap_or(0), end.unwrap_or(last));
            if first.is_none() && below[0] || end.is_none() && below[last] {
                continue;
            }
            let alone = |o: &Text| o.first == t.first && o.x0 == t.x0 || o.last < a || o.first >= b;
            if !texts.iter().all(alone) {
                continue;
            }
            // In the middle of the columns or of the cell that is drawn around them.
            let middle = || {
                let cell = before[a].zip(before[b]).map(|(x0, x1)| (x0 + x1) * 0.5);
                off(t, columns, (a, b - 1)) < NEAR * t.em
                    || cell.is_some_and(|x| (t.middle() - x).abs() < NEAR * t.em)
            };
            if b - a == 1 {
                out[row][i] = Ruled::One;
            } else if below[a + 1..b].contains(&true)
                || row < body && (a > 0 || b < last) && middle()
            {
                out[row][i] = Ruled::Range(a, b - 1);
            }
        }
        below = here.or(below);
    }
    out
}

impl Drawn {
    fn of(
        rows: &[Vec<Text>],
        columns: &[Column],
        names: &dyn Fn(usize, usize) -> String,
        body: usize,
        edges: &Edges,
    ) -> Self {
        let cells = cells(rows, columns, body, edges);
        let sign = |row: usize, t: &Text| {
            let words = names(row, t.first);
            !words.contains(char::is_alphanumeric) && Shown::of(&words) != Shown::Nothing
        };
        let signs = rows.iter().enumerate();
        let signs = signs.map(|(row, texts)| texts.iter().map(|t| sign(row, t)).collect());
        let signs: Vec<Vec<bool>> = signs.collect();
        let mut looks = MAX_LOOKS;
        let mut next = f32::MIN;
        let mut below: Vec<Vec<Below>> = Vec::with_capacity(rows.len());
        for texts in rows.iter().rev() {
            let line = |t| edges.below(t, next, &mut looks);
            below.push(texts.iter().map(line).collect());
            let tops = texts.iter().map(|t| t.top);
            next = tops.reduce(f32::max).unwrap_or(next);
        }
        below.reverse();
        let (mut loose, mut shared) = (HashSet::new(), HashSet::new());
        let mut single = vec![false; columns.len()];
        for (row, (texts, below)) in rows.iter().zip(&below).enumerate() {
            for (i, (t, below)) in texts.iter().zip(below).enumerate() {
                if let Ruled::Range(first, last) = ruled(t, *below, columns) {
                    let above = texts[i..].iter().take_while(|t| t.last <= last).count();
                    if above > 1 {
                        shared.insert((first, last));
                        let signs = signs[row][i..i + above].iter();
                        if signs.filter(|sign| **sign).count() + 1 >= above {
                            loose.insert((first, last));
                        }
                    }
                }
                let own = below.and_then(|[piece, _]| under(piece, columns));
                if row >= body && own == Some((t.first, t.first)) {
                    single[t.first] = true;
                }
            }
        }
        Self {
            below,
            loose,
            shared,
            signs,
            single,
            cells,
            body,
        }
    }

    /// Whether a text alone in its row, too wide for one column, is a title over the whole table:
    /// it stands in the middle of the line below it, which is as wide as the table, and not in the
    /// middle of the columns behind the labels.
    fn titled(&self, row: usize, t: &Text, columns: &[Column]) -> bool {
        let last = columns.len() - 1;
        let Some([_, line]) = self.below[row][0].filter(|_| last > 1) else {
            return false;
        };
        let near = |x: f32| (t.middle() - x).abs() < NEAR * t.em;
        under(line, columns) == Some((0, last))
            && near((line.0 + line.1) * 0.5)
            && !near((columns[1].x0 + line.1) * 0.5)
            && off(t, columns, (1, last)) >= NEAR * t.em
    }

    /// What the lines say about the texts of a row, which stands below the texts `above`.
    fn lines(&self, row: usize, texts: &[Text], above: &[Text], columns: &[Column]) -> Vec<Ruled> {
        let within = |t: &Text, (first, last): Range| first <= t.first && t.last <= last;
        // A line below several headings of the row, below a second line of names, below a sum and
        // its sign or below the values of all rows is no line of this text.
        let foreign = |t: &Text, range: Range| {
            let same = texts.iter().zip(&self.signs[row]);
            let same = same.filter(|(o, sign)| !**sign && within(o, range)).count();
            let finer = above.iter().filter(|o| within(o, range)).count();
            let own = t.first == t.last && off(t, columns, (t.first, t.last)) < NEAR * t.em;
            let values = row >= self.body;
            same > 1
                || self.loose.contains(&range)
                || (values || range.0 == 0) && self.shared.contains(&range)
                || !values && finer > 1 && own
                || values && !self.single[range.0..=range.1].contains(&true)
        };
        let line = |(t, below): (&Text, &Below)| match ruled(t, *below, columns) {
            Ruled::Range(first, last) if foreign(t, (first, last)) => Ruled::Nothing,
            line => line,
        };
        let lines = texts.iter().zip(&self.below[row]).map(line);
        let cells = self.cells[row].iter().zip(lines);
        cells
            .map(|(cell, line)| if *cell == Ruled::Nothing { line } else { *cell })
            .collect()
    }
}

/// How far a text stands from the middle of these columns.
fn off(t: &Text, columns: &[Column], (first, last): (usize, usize)) -> f32 {
    (t.middle() - (columns[first].x0 + columns[last].x1) * 0.5).abs()
}

/// How far a text in the middle of its columns can stand from their middle, in ems.
const NEAR: f32 = 0.6;
/// How far a text can stand from the edge of the column that it is set to, in ems.
const EDGE: f32 = 0.3;

/// The ranges of free columns in the middle of which a text stands, from the widest.
fn ranges(t: &Text, columns: &[Column], free: &RangeInclusive<usize>) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut last = *free.end();
    for first in *free.start()..=t.first {
        // The middle moves to the right with the first column, so that the last one moves to the
        // left.
        while last > t.last && off(t, columns, (first, last - 1)) < off(t, columns, (first, last)) {
            last -= 1;
        }
        if first < last && off(t, columns, (first, last)) < NEAR * t.em {
            out.push((first, last));
        }
    }
    out
}

/// Whether a text is too wide to stand in one column: it reaches into the next one, or past the
/// edge that the values of its own column are set to. A column is as wide as its widest text.
fn wide(t: &Text, columns: &[Column], set: &[Set]) -> bool {
    let c = &columns[t.first];
    t.first < t.last
        || t.first > 0 && t.x0 < columns[t.first - 1].x1
        || columns.get(t.last + 1).is_some_and(|c| t.x1 > c.x0)
        || set[t.first] == Set::Right && t.x1 > c.x1 + EDGE * t.em
        || set[t.first] == Set::Left && t.x0 < c.x0 - EDGE * t.em
}

/// Whether a label begins left of the other ones and does not reach the next column.
fn set_out(t: &Text, columns: &[Column]) -> bool {
    t.last == 0
        && t.x0 < columns[0].x0 - EDGE * t.em
        && columns.get(1).is_none_or(|next| t.x1 <= next.x0)
}

/// Whether labels alone in their rows, left of the other ones, stand for parts of the table: one of
/// them has two rows with values before the next text that begins as far left. The first line of a
/// label whose other lines are set in has one.
fn parted(rows: &[Vec<Text>], columns: &[Column]) -> bool {
    let mut filled = None;
    for texts in rows {
        match (&texts[..], &mut filled) {
            ([t], _) if set_out(t, columns) => filled = Some(0),
            ([t, ..], _) if set_out(t, columns) => filled = None,
            ([_, _, ..], Some(count)) => *count += 1,
            _ => {}
        }
        if filled == Some(2) {
            return true;
        }
    }
    false
}

/// Which edge of a column its texts keep to.
#[derive(Clone, Copy, PartialEq)]
enum Set {
    Left,
    Right,
    /// Both or none.
    Unknown,
}

impl Set {
    fn of(rows: &[Vec<Text>], columns: &[Column]) -> Vec<Self> {
        let mut counts = vec![[0usize; 3]; columns.len()];
        // A text alone in its line can belong to more columns than one.
        let beside = rows.iter().filter(|row| row.len() > 1).flatten();
        for t in beside.filter(|t| t.first == t.last) {
            let count = &mut counts[t.first];
            let (left, right) = (at_left(t, columns), at_right(t, columns));
            count[0] += 1;
            count[1] += usize::from(left);
            count[2] += usize::from(right);
        }
        let most = |n: usize, all: usize| n >= 3 && n * 5 >= all * 4;
        let set = |&[all, left, right]: &[usize; 3]| match (most(left, all), most(right, all)) {
            (true, false) => Self::Left,
            (false, true) => Self::Right,
            _ => Self::Unknown,
        };
        counts.iter().map(set).collect()
    }
}

fn at_left(t: &Text, columns: &[Column]) -> bool {
    (t.x0 - columns[t.first].x0).abs() < EDGE * t.em
}

fn at_right(t: &Text, columns: &[Column]) -> bool {
    (t.x1 - columns[t.last].x1).abs() < EDGE * t.em
}

/// Whether a text can stand in one column: it touches no other one, and is set to the left, to the
/// right or in the middle of its own.
fn alone(t: &Text, columns: &[Column], set: &[Set]) -> bool {
    let middle = off(t, columns, (t.first, t.last)) < NEAR * t.em;
    !wide(t, columns, set) && (middle || edged(t, columns))
}

/// Whether a text begins or ends where its columns do, as a label or a number does that is longer
/// than the others. In the middle of more columns it stands by chance then.
fn edged(t: &Text, columns: &[Column]) -> bool {
    at_left(t, columns) != at_right(t, columns)
}

/// Whether a text stands within its column, as every value of a table does.
fn within(t: &Text, columns: &[Column]) -> bool {
    let c = &columns[t.first];
    t.first == t.last && t.x0 >= c.x0 - EDGE * t.em && t.x1 <= c.x1 + EDGE * t.em
}

type Range = (usize, usize);

/// For each text one of its ranges or none, so that no two of them share a column and that they
/// cover the most columns.
fn choose(texts: &[Text], ranges: &[Vec<Range>]) -> Vec<Option<Range>> {
    struct Way {
        range: Range,
        stays: bool,
        covered: usize,
        before: usize,
    }
    let mut ways: Vec<Vec<Way>> = Vec::with_capacity(texts.len());
    for (t, ranges) in texts.iter().zip(ranges) {
        let own = std::iter::once(((t.first, t.last), true));
        let wide = ranges.iter().map(|r| (*r, false));
        let mut here = Vec::new();
        for (range, stays) in wide.chain(own) {
            let covered = if stays { 0 } else { range.1 - range.0 + 1 };
            let best = match ways.last() {
                None => Some((0, 0)),
                Some(before) => {
                    let fits = before.iter().enumerate();
                    let fits = fits.filter(|(_, w)| w.range.1 < range.0 || stays && w.stays);
                    // The first of several equal ones, which is the widest.
                    fits.map(|(i, w)| (w.covered, i))
                        .max_by_key(|(n, i)| (*n, usize::MAX - i))
                }
            };
            if let Some((most, before)) = best {
                here.push(Way {
                    range,
                    stays,
                    covered: covered + most,
                    before,
                });
            }
        }
        ways.push(here);
    }
    let mut out = vec![None; texts.len()];
    let last = ways.last().map(|w| w.iter().enumerate());
    let best = last.and_then(|w| w.max_by_key(|(i, w)| (w.covered, usize::MAX - i)));
    let mut at = best.map_or(0, |(i, _)| i);
    for (i, ways) in ways.iter().enumerate().rev() {
        let Some(way) = ways.get(at) else {
            return vec![None; texts.len()];
        };
        out[i] = (!way.stays).then_some(way.range);
        at = way.before;
    }
    out
}

/// A row of a table while its texts look for their columns.
struct Line<'a> {
    texts: &'a [Text],
    columns: &'a [Column],
    set: &'a [Set],
    /// Whether a column is taken in this row, by a text or by a cell from above.
    taken: Vec<bool>,
    /// For each column of the row below, the first column of the text that covers it.
    below: &'a [Option<usize>],
    /// What the lines of the page say about each text.
    lines: Vec<Ruled>,
    /// Whether the row stands above the values.
    head: bool,
}

impl Line<'_> {
    /// The columns of a text and the ones beside it without a text of their own.
    fn free(&self, t: &Text) -> RangeInclusive<usize> {
        let open = |k: &usize| !self.taken[*k];
        let left = (0..t.first).rev().take_while(open).last();
        let right = (t.last + 1..self.columns.len()).take_while(open).last();
        left.unwrap_or(t.first)..=right.unwrap_or(t.last)
    }

    /// Whether each of these columns has a name in the row below, and no name there covers columns
    /// on both sides of an end of the range.
    fn named(&self, (first, last): Range) -> bool {
        let below = self.below;
        below[first..=last].iter().all(Option::is_some)
            && below[first] == Some(first)
            && (below.get(last + 1)).is_none_or(|b| b.is_none() || *b != below[last])
    }

    /// Whether the columns on both sides of a range are taken, by a text of this row or by one of
    /// the ranges, so that no name of a single column can be meant.
    fn snug(&self, (first, last): Range, found: &[Option<Range>]) -> bool {
        let taken = |k: usize| {
            let mut ranges = found.iter().flatten();
            k >= self.taken.len() || self.taken[k] || ranges.any(|r| (r.0..=r.1).contains(&k))
        };
        (first <= 1 || taken(first - 1)) && taken(last + 1)
    }

    /// The columns of headings in the middle of their columns.
    fn middle(&self, name: &dyn Fn(usize) -> String) -> Vec<Option<Range>> {
        let mut doubtful = vec![false; self.texts.len()];
        let mut options: Vec<Vec<Range>> = vec![Vec::new(); self.texts.len()];
        for (i, (t, line)) in self.texts.iter().zip(&self.lines).enumerate() {
            let free = self.free(t);
            if free == (t.first..=t.first) || *line == Ruled::One {
                continue;
            }
            // A value that is shorter than the others of its column is no merged cell.
            if self.head || !within(t, self.columns) {
                options[i] = ranges(t, self.columns, &free);
                if !self.head {
                    // It fills the gap in its row, or the columns that it needs.
                    let whole = (*free.start(), *free.end());
                    let holds = |r: &&Range| {
                        let (first, last) = (&self.columns[r.0], &self.columns[r.1]);
                        t.x0 >= first.x0 - EDGE * t.em && t.x1 <= last.x1 + EDGE * t.em
                    };
                    let least = options[i].iter().rev().find(holds).copied();
                    options[i].retain(|r| *r == whole || Some(*r) == least);
                }
                // A label that begins where all labels do can be longer than its column, and one
                // that is set in stands anywhere.
                let label = t.first == 0 && (!self.head || at_left(t, self.columns));
                options[i].retain(|r| self.named(*r) && !label);
                // The first column has the labels. A heading beside others stands over values.
                if t.first > 0 && self.texts.len() > 1 && options[i].iter().any(|r| r.0 > 0) {
                    options[i].retain(|r| r.0 > 0);
                }
                options[i].truncate(MAX_RANGES);
            }
            if let Ruled::Range(first, last) = *line {
                if free.contains(&first) && free.contains(&last) {
                    options[i] = vec![(first, last)];
                    continue;
                }
                // One line can go on below several headings.
                options[i].retain(|r| first <= r.0 && r.1 <= last);
            }
            doubtful[i] = alone(t, self.columns, self.set) || edged(t, self.columns);
        }
        let mut found = choose(self.texts, &options);
        let doubts = |found: &[Option<Range>]| {
            let mut pairs = found.iter().zip(&doubtful);
            pairs.any(|(r, doubtful)| *doubtful && r.is_some())
        };
        if doubts(&found) && !self.regular(&found, &doubtful, name) {
            for (options, _) in options.iter_mut().zip(&doubtful).filter(|(_, d)| **d) {
                options.clear();
            }
            found = choose(self.texts, &options);
        }
        found
    }

    /// Whether the ranges of texts that could as well stand over one column each show a pattern.
    fn regular(
        &self,
        found: &[Option<Range>],
        doubtful: &[bool],
        name: &dyn Fn(usize) -> String,
    ) -> bool {
        let wide: Vec<Range> = found.iter().flatten().copied().collect();
        let names = |r: &Range| (r.0..=r.1).map(name).collect::<Vec<_>>();
        // The same names below two headings.
        if wide.windows(2).any(|w| names(&w[0]) == names(&w[1])) {
            return true;
        }
        // Years and dates are no second lines of a name.
        let period = |name: &String| matches!(Shown::of(name), Shown::Year | Shown::Date);
        if wide.iter().all(|r| names(r).iter().all(period)) {
            return true;
        }
        // One line below all of them, and no other column above it.
        let lined = |i: usize| match self.lines[i] {
            Ruled::Range(first, last) => {
                (first..=last).all(|k| wide.iter().any(|w| (w.0..=w.1).contains(&k)))
            }
            _ => false,
        };
        let sure = (found.iter().zip(doubtful)).any(|(r, doubtful)| r.is_some() && !doubtful);
        let same = wide.len() >= 2 && wide.windows(2).all(|w| w[0].1 - w[0].0 == w[1].1 - w[1].0);
        (0..found.len())
            .filter(|&i| doubtful[i])
            .all(|i| found[i].is_none_or(|r| lined(i) || self.snug(r, found) && (sure || same)))
    }

    /// The columns of headings that have the same names below them, one heading for each time that
    /// the names come: only the headings tell them apart. `words` are those of a text of this row.
    fn repeated(
        &self,
        name: &dyn Fn(usize) -> String,
        words: &dyn Fn(usize) -> String,
    ) -> Option<Vec<Option<Range>>> {
        // The second lines of names that come again are the same too.
        let mut heads: Vec<String> = self.texts.iter().map(|t| words(t.first)).collect();
        heads.sort_unstable();
        if heads.windows(2).any(|w| w[0] == w[1]) {
            return None;
        }
        // The names in the row below with the columns that each of them covers.
        let mut names: Vec<(Range, String)> = Vec::new();
        for (k, first) in self.below.iter().enumerate() {
            match names.last_mut() {
                Some((range, _)) if *first == Some(range.0) => range.1 = k,
                _ => names.push(((k, k), first.map(name).unwrap_or_default())),
            }
        }
        let same = |a: usize, b: usize| match (names.get(a), names.get(b)) {
            (Some(a), Some(b)) => !a.1.trim().is_empty() && a.1 == b.1,
            _ => false,
        };
        let count = self.texts.len();
        for period in 2..=names.len() / 2 {
            let mut from = 0;
            while from + 2 * period <= names.len() {
                let run = (from..names.len())
                    .take_while(|&k| same(k, k + period))
                    .count();
                let blocks = run / period + 1;
                let whole = run >= period && run % period == 0;
                let block = |b: usize| {
                    let at = from + b * period;
                    (names[at].0.0, names[at + period - 1].0.1)
                };
                let apart = |k: usize| (k + 1..from + period).all(|l| names[k].1 != names[l].1);
                if whole && (from..from + period).all(apart) {
                    let mut out: Vec<Option<Range>> = vec![None; count];
                    let mut used = vec![0; blocks];
                    for (t, out) in self.texts.iter().zip(&mut out) {
                        let inside = |b: &usize| {
                            let (first, last) = block(*b);
                            let (x0, x1) = (self.columns[first].x0, self.columns[last].x1);
                            (x0..=x1).contains(&t.middle())
                                && t.x0 > x0 - t.em
                                && t.x1 < x1 + t.em
                                && (first..=last)
                                    .all(|k| !self.taken[k] || (t.first..=t.last).contains(&k))
                        };
                        if let Some(b) = (0..blocks).find(inside) {
                            *out = Some(block(b));
                            used[b] += 1;
                        }
                    }
                    // Only a text above the labels can stand beside them.
                    let mut others = self.texts.iter().zip(&out).filter(|(_, r)| r.is_none());
                    if used.iter().all(|n| *n == 1) && others.all(|(t, _)| t.last == 0) {
                        return Some(out);
                    }
                }
                from += run.max(1);
            }
        }
        None
    }

    /// The names below several headings can form equal groups separated by
    /// wider gaps. A slightly off-center heading above each group can make
    /// the last column look independent when it is closer than the others.
    fn grouped(&self, middle: &[Option<Range>]) -> Option<Vec<Option<Range>>> {
        let skip = usize::from(self.texts.first()?.last == 0);
        let heads = &self.texts[skip..];
        let count = heads.len();
        let width = self.columns.len() - 1;
        if count < 2 || !width.is_multiple_of(count) || width / count < 3 {
            return None;
        }
        let size = width / count;
        let mut inner = 0.0_f32;
        let mut between = f32::MAX;
        let mut out = vec![None; self.texts.len()];
        let mut anchored = false;
        for (n, t) in heads.iter().enumerate() {
            let first = n * size + 1;
            let last = first + size - 1;
            let full = (first, last);
            let free = self.free(t);
            if t.first < first
                || t.last > last
                || !self.named(full)
                || !free.contains(&first)
                || !free.contains(&last)
                || off(t, self.columns, full) > t.em
            {
                return None;
            }
            if let Some(range) = middle[n + skip] {
                if range != full && range != (first, last - 1) {
                    return None;
                }
                anchored = true;
            }
            let gap = |i: usize| self.columns[i].x0 - self.columns[i - 1].x1;
            if n > 0 {
                between = between.min(gap(first));
            }
            let before = (first + 1..last).map(gap).fold(0.0_f32, f32::max);
            // The extra column must be at least as close as its siblings.
            if gap(last) > before + EDGE * t.em {
                return None;
            }
            inner = inner.max(before).max(gap(last)).max(t.em);
            out[n + skip] = Some(full);
        }
        (anchored && between > 1.5 * inner).then_some(out)
    }

    /// The columns of headings that begin where their first column begins: each one goes on to the
    /// next one. `middle` is what they cover when they stand in the middle of their columns.
    fn left(
        &self,
        middle: &[Option<Range>],
        name: &dyn Fn(usize) -> String,
    ) -> Option<Vec<Option<Range>>> {
        let range = |t: &Text| {
            let range = (t.first, *self.free(t).end());
            (t.first > 0 && range.0 < range.1).then_some(range)
        };
        let out: Vec<Option<Range>> = self.texts.iter().map(range).collect();
        let heads = || self.texts.iter().zip(&out).filter(|(_, r)| r.is_some());
        let found: Vec<Range> = out.iter().flatten().copied().collect();
        if !heads().all(|(t, _)| at_left(t, self.columns))
            || !heads().any(|(t, _)| wide(t, self.columns, self.set))
            || !found.iter().all(|r| self.named(*r))
        {
            return None;
        }
        // The names of single columns stand beside the headings, and not below them.
        let mut single = self.texts.iter().filter(|t| t.first == t.last);
        let beside = single.any(|t| self.below[t.first].is_none());
        let names = |r: &Range| (r.0..=r.1).map(name).collect::<Vec<_>>();
        let pair = |w: &[Range]| w[0].1 - w[0].0 == w[1].1 - w[1].0 || names(&w[0]) == names(&w[1]);
        let alike = found.len() >= 2 && found.windows(2).all(pair);
        // In the middle of their columns the same headings leave a name without one.
        let covered = |ranges: &[Option<Range>]| -> usize {
            let count = |r: &Range| r.1 - r.0 + 1;
            ranges.iter().flatten().map(count).sum()
        };
        let more = found.len() >= 2 && covered(&out) > covered(middle);
        (beside || alike || more).then_some(out)
    }
}

/// The texts that cover several columns. `rows` are the texts of each row from left to right,
/// `held` the columns of a row that a cell from above reaches into, `names` the words of a row by
/// column, and `body` is the first row of values.
pub(super) fn across(
    rows: &[Vec<Text>],
    columns: &[Column],
    held: &dyn Fn(usize, usize) -> bool,
    names: &dyn Fn(usize, usize) -> String,
    body: usize,
    edges: &Edges,
) -> Vec<Cover> {
    let width = columns.len();
    let set = Set::of(rows, columns);
    let mut columns = columns.to_vec();
    let drawn = Drawn::of(rows, &columns, names, body, edges);
    let parted = parted(rows, &columns);
    let mut out = Vec::new();
    let mut below: Vec<Option<usize>> = vec![None; width];
    for (row, texts) in rows.iter().enumerate().rev() {
        let mut here: Vec<Option<usize>> = vec![None; width];
        for t in texts {
            here[t.first..=t.last].fill(Some(t.first));
        }
        let above = row.checked_sub(1).map_or(&[][..], |row| &rows[row]);
        let mut found: Vec<Option<Range>> = vec![None; texts.len()];
        if let [t] = texts[..]
            && t.first == 0
            && wide(&t, &columns, &set)
            && drawn.cells[row][0] != Ruled::One
            && (parted || !set_out(&t, &columns))
            && !(1..width).any(|k| held(row, k))
        {
            // A label alone in its row runs on over the whole row.
            found[0] = Some((0, width - 1));
        } else if let [t] = texts[..]
            && wide(&t, &columns, &set)
            && drawn.titled(row, &t, &columns)
            && !(0..width).any(|k| held(row, k))
        {
            found[0] = Some((0, width - 1));
        } else if texts.len() < width && texts.windows(2).all(|t| t[0].last < t[1].first) {
            let line = Line {
                texts,
                columns: &columns,
                set: &set,
                taken: (0..width)
                    .map(|k| here[k].is_some() || held(row, k))
                    .collect(),
                below: &below,
                lines: drawn.lines(row, texts, above, &columns),
                head: row < body,
            };
            let name = |k: usize| names(row + 1, k);
            let bare = line.lines.iter().all(|line| *line == Ruled::Nothing);
            found = line.middle(&name);
            if line.head {
                let words = |k: usize| names(row, k);
                let agrees = |ranges: &Vec<Option<Range>>| {
                    let mut lines = line.lines.iter().zip(ranges);
                    lines.all(|(line, range)| match *line {
                        Ruled::Range(first, last) => *range == Some((first, last)),
                        Ruled::One => range.is_none(),
                        Ruled::Nothing => true,
                    })
                };
                let sure = line.repeated(&name, &words).filter(agrees);
                let sure = sure.or_else(|| line.grouped(&found).filter(|_| bare));
                let sure = sure.or_else(|| line.left(&found, &name).filter(|_| bare));
                found = sure.unwrap_or(found);
            }
        }
        for (i, (t, range)) in texts.iter().zip(&found).enumerate() {
            if let Some((first, last)) = *range {
                here[first..=last].fill(Some(first));
                out.push(Cover {
                    row,
                    text: i,
                    first,
                    last,
                });
            } else if t.first == t.last && !wide(t, &columns, &set) {
                // A name can be wider than the values below it.
                let c = &mut columns[t.first];
                c.x0 = c.x0.min(t.x0);
                c.x1 = c.x1.max(t.x1);
            }
        }
        if !texts.is_empty() {
            below = here;
        }
    }
    out.sort_by_key(|c| (c.row, c.first));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Five columns, each 40 points wide and 10 apart from the next one, and three rows: the
    /// headings, the names of the columns and values.
    fn columns() -> Vec<Column> {
        let column = |k: usize| Column {
            x0: 50. * k as f32,
            x1: 50. * k as f32 + 40.,
        };
        (0..5).map(column).collect()
    }

    fn text(first: usize, last: usize, middle: f32, width: f32, y: f32) -> Text {
        Text {
            first,
            last,
            x0: middle - 0.5 * width,
            x1: middle + 0.5 * width,
            top: y,
            low: y,
            em: 10.,
        }
    }

    fn found(heads: Vec<Text>, lines: &[(f32, f32)], names: [&str; 5]) -> Vec<(usize, usize)> {
        let line = |&(x0, x1): &(f32, f32)| Area {
            x0,
            x1,
            y0: 696.,
            y1: 696.5,
        };
        drawn(heads, &lines.iter().map(line).collect::<Vec<_>>(), names)
    }

    /// The columns that the headings cover, with what the page draws around them. The words of a
    /// heading are its first column.
    fn drawn(heads: Vec<Text>, boxes: &[Area], names: [&str; 5]) -> Vec<(usize, usize)> {
        let row = |y: f32| {
            let at = |k: usize| text(k, k, 50. * k as f32 + 20., 40., y);
            (0..5).map(at).collect::<Vec<_>>()
        };
        let rows = [heads, row(685.), row(670.)];
        let edges = Edges::of(boxes, 0);
        let name = |row: usize, k: usize| match row {
            0 => k.to_string(),
            _ => names[k].to_string(),
        };
        let covers = across(&rows, &columns(), &|_, _| false, &name, 2, &edges);
        covers.iter().map(|c| (c.first, c.last)).collect()
    }

    const NAMES: [&str; 5] = ["Name", "a", "b", "c", "d"];

    #[test]
    fn a_heading_covers_the_columns_above_whose_short_rule_it_stands() {
        // The heading stands over the third column only, and the rule says the rest.
        let head = || vec![text(2, 2, 120., 20., 700.)];
        assert_eq!(found(head(), &[(48., 192.)], NAMES), [(1, 3)]);
        assert_eq!(found(head(), &[(98., 142.)], NAMES), []);
        // A line below the whole table, and one that cuts a column, say nothing.
        assert_eq!(found(head(), &[(0., 240.)], NAMES), []);
        assert_eq!(found(head(), &[(70., 192.)], NAMES), []);
        // The rule is drawn in pieces that touch.
        assert_eq!(
            found(head(), &[(48., 95.), (95., 145.), (145., 192.)], NAMES),
            [(1, 3)]
        );
    }

    #[test]
    fn a_title_in_the_middle_of_a_line_as_wide_as_the_table_covers_it() {
        // The first column of the page is wider than its texts here.
        let title = |x: f32, width: f32| vec![text(2, 3, x, width, 700.)];
        assert_eq!(found(title(110., 90.), &[(-20., 240.)], NAMES), [(0, 4)]);
        // Without the line, in the middle of a shorter one, and in the middle of no line.
        assert_eq!(found(title(110., 90.), &[], NAMES), []);
        assert_eq!(found(title(110., 90.), &[(48., 172.)], NAMES), []);
        assert_eq!(found(title(128., 90.), &[(-20., 240.)], NAMES), []);
        // Over the columns behind the labels it is a heading of theirs.
        assert_eq!(found(title(145., 90.), &[(-20., 240.)], NAMES), [(1, 4)]);
        // A short one can be the name of the third column.
        let short = vec![text(2, 2, 110., 30., 700.)];
        assert_eq!(found(short, &[(-20., 240.)], NAMES), []);
    }

    /// An upright line from the first row of a table down to its last one, or from the names down.
    fn wall(x: f32, y1: f32) -> Area {
        Area {
            x0: x,
            x1: x + 0.5,
            y0: 660.,
            y1,
        }
    }

    #[test]
    fn a_heading_covers_the_cell_that_upright_lines_draw_around_it() {
        // At the left edge of its cell, whose columns have lines between them from the names down.
        let head = || vec![text(1, 1, 60., 16., 700.)];
        let cell = |top: f32| {
            [45., 95., 145., 195., 245.].map(|x| wall(x, if x == 145. { top } else { 715. }))
        };
        assert_eq!(drawn(head(), &cell(696.), NAMES), []);
        let open = [
            wall(45., 715.),
            wall(95., 696.),
            wall(145., 696.),
            wall(195., 715.),
            wall(245., 715.),
        ];
        assert_eq!(drawn(head(), &open, NAMES), [(1, 3)]);
        // Another text in the cell.
        let two = vec![text(1, 1, 60., 16., 700.), text(3, 3, 170., 16., 700.)];
        assert_eq!(drawn(two, &open, NAMES), []);
        // A line between two columns of the page that runs through the text.
        assert_eq!(
            drawn(head(), &[&open[..], &[wall(60., 740.)]].concat(), NAMES),
            []
        );
    }

    #[test]
    fn a_heading_alone_behind_an_upright_line_covers_the_columns_in_whose_middle_it_stands() {
        // The fourth column is as well in the middle of the last three.
        let head = |x: f32| vec![text(3, 3, x, 20., 700.)];
        assert_eq!(drawn(head(170.), &[], NAMES), []);
        assert_eq!(drawn(head(170.), &[wall(95., 715.)], NAMES), [(2, 4)]);
        // Not in their middle, and with a line that the names have alone.
        assert_eq!(drawn(head(180.), &[wall(95., 715.)], NAMES), []);
        assert_eq!(drawn(head(170.), &[wall(95., 696.)], NAMES), []);
    }

    #[test]
    fn a_heading_in_the_middle_of_a_box_of_its_own_covers_the_columns_of_the_box() {
        let area = |x0: f32, x1: f32, y0: f32, y1: f32| Area { x0, x1, y0, y1 };
        // Below the box, the cells of the next row have a border each, from end to end of the table.
        let borders = [-10., 98., 142., 148., 192., 198., 260.];
        let borders = borders.windows(2).map(|x| area(x[0], x[1], 696.4, 697.1));
        let borders: Vec<Area> = borders.collect();
        let head = |x: f32| vec![text(3, 3, x, 20., 700.)];
        let boxed = |heads: Vec<Text>, top: f32| {
            let cell = area(98., 242., 697., top);
            drawn(heads, &[&borders[..], &[cell]].concat(), NAMES)
        };
        assert_eq!(drawn(head(170.), &borders, NAMES), []);
        assert_eq!(boxed(head(170.), 712.), [(2, 4)]);
        // The background of a table, the text at one side of the box, and another one in it.
        assert_eq!(boxed(head(170.), 760.), []);
        assert_eq!(boxed(head(180.), 712.), []);
        let beside = text(2, 2, 120., 20., 700.);
        assert_eq!(boxed([vec![beside], head(170.)].concat(), 712.), []);
    }

    #[test]
    fn headings_above_names_that_come_again_cover_one_set_each() {
        // Above the first name of each pair, not in the middle and shorter than the column.
        let head = |k: usize, x: f32| text(k, k, x, 16., 700.);
        let pairs = ["Name", "a", "b", "a", "b"];
        let heads = || vec![head(1, 62.), head(3, 162.)];
        assert_eq!(drawn(heads(), &[], pairs), [(1, 2), (3, 4)]);
        assert_eq!(drawn(heads(), &[], NAMES), []);
        // One heading for two sets, and a third one above a name.
        assert_eq!(drawn(vec![head(1, 62.)], &[], pairs), []);
        assert_eq!(
            drawn(vec![head(1, 62.), head(2, 120.), head(3, 162.)], &[], pairs),
            []
        );
        // The second line of names that come again is the same above each set.
        let rows = [
            vec![head(1, 62.), head(3, 162.)],
            (0..5)
                .map(|k| text(k, k, 50. * k as f32 + 20., 40., 685.))
                .collect(),
        ];
        let name = |row: usize, k: usize| if row == 0 { "Number of" } else { pairs[k] }.to_string();
        let covers = across(
            &rows,
            &columns(),
            &|_, _| false,
            &name,
            1,
            &Edges::of(&[], 0),
        );
        assert_eq!(covers, []);
    }

    #[test]
    fn a_line_below_a_heading_counts_though_a_sum_has_one_too() {
        // One line below the heading, and one as long below the last amounts.
        let line = |y0: f32| Area {
            x0: 98.,
            x1: 242.,
            y0,
            y1: y0 + 0.5,
        };
        let head = || vec![text(2, 2, 120., 20., 700.)];
        assert_eq!(drawn(head(), &[line(696.), line(666.)], NAMES), [(2, 4)]);
        // One line below two headings is none of either.
        let two = vec![text(2, 2, 120., 20., 700.), text(4, 4, 220., 20., 700.)];
        assert_eq!(drawn(two, &[line(696.)], NAMES), []);
    }

    #[test]
    fn a_label_left_of_the_others_heads_a_part_of_the_table_and_is_no_first_line() {
        // Labels are set in by ten points where they belong to another one, with a value each.
        let labels = |rows: &[(f32, bool)]| -> Vec<usize> {
            let row = |(i, &(x0, value)): (usize, &(f32, bool))| {
                let y = 700. - 14. * i as f32;
                let label = text(0, 0, x0 + 10., 20., y);
                let value = value.then(|| text(1, 1, 70., 40., y));
                std::iter::once(label).chain(value).collect::<Vec<_>>()
            };
            let rows: Vec<_> = rows.iter().enumerate().map(row).collect();
            let columns = [Column { x0: 10., x1: 40. }, Column { x0: 50., x1: 90. }];
            let edges = Edges::of(&[], 0);
            let name = |_: usize, _: usize| String::new();
            let covers = across(&rows, &columns, &|_, _| false, &name, 0, &edges);
            covers.iter().map(|c| c.row).collect()
        };
        let part = [(0., false), (10., true), (10., true)];
        assert_eq!(labels(&[part, part].concat()), [0, 3]);
        // One part with one row beside others, and labels of two lines with a value beside the last.
        assert_eq!(labels(&[&part[..], &part[..2]].concat()), [0, 3]);
        let line = [(0., false), (10., true)];
        assert!(labels(&[line, line, line].concat()).is_empty());
    }

    #[test]
    fn a_heading_over_years_covers_them() {
        // In the middle of the last three columns, and of the fourth one alone.
        let head = || vec![text(3, 3, 170., 20., 700.)];
        assert_eq!(found(head(), &[], NAMES), []);
        // Names go on in a second line, years do not.
        let years = ["Name", "a", "2017", "2016", "2015"];
        assert_eq!(found(head(), &[], years), [(2, 4)]);
    }

    #[test]
    fn a_heading_in_the_middle_of_its_columns_covers_them() {
        // Between the second and the third column of values.
        let head = |x: f32, width: f32| text(2, 2, x, width, 700.);
        assert_eq!(found(vec![head(145., 8.)], &[], NAMES), [(1, 4)]);
        // Over one column it can be the first line of a name.
        assert_eq!(found(vec![head(120., 8.)], &[], NAMES), []);
        // Too wide for one column, alone and beside the name of a single column.
        assert_eq!(found(vec![head(120., 64.)], &[], NAMES), [(0, 4)]);
        let beside = vec![head(120., 64.), text(4, 4, 220., 40., 700.)];
        assert_eq!(found(beside, &[], NAMES), [(1, 3)]);
    }

    #[test]
    fn headings_that_begin_with_their_first_column_go_on_to_the_next_one() {
        let head = |first: usize, width: f32| {
            let x = 50. * first as f32;
            text(first, first, x + 0.5 * width, width, 700.)
        };
        assert_eq!(
            found(vec![head(1, 66.), head(3, 30.)], &[], NAMES),
            [(1, 2), (3, 4)]
        );
        // Nothing says that these are more than the first words of names.
        assert_eq!(found(vec![head(1, 30.), head(3, 30.)], &[], NAMES), []);
    }

    #[test]
    fn a_value_covers_the_gap_in_its_row_or_the_columns_that_it_needs() {
        let column = |k: usize| Column {
            x0: 50. * k as f32,
            x1: 50. * k as f32 + 40.,
        };
        let columns: Vec<Column> = (0..9).map(column).collect();
        let full = |y: f32| {
            let at = |k: usize| text(k, k, 50. * k as f32 + 20., 40., y);
            (0..9).map(at).collect::<Vec<_>>()
        };
        let covers = |middle: f32, others: &[usize]| {
            let at = ((middle - 20.) / 50.) as usize;
            let mut row = vec![text(at, at + 1, middle, 60., 700.)];
            row.extend(
                others
                    .iter()
                    .map(|&k| text(k, k, 50. * k as f32 + 20., 40., 700.)),
            );
            row.sort_by_key(|t| t.first);
            let rows = [row, full(685.)];
            let edges = Edges::of(&[], 0);
            let name = |_: usize, _: usize| String::new();
            let covers = across(&rows, &columns, &|_, _| false, &name, 0, &edges);
            covers.iter().map(|c| (c.first, c.last)).collect::<Vec<_>>()
        };
        // In the middle of the four empty places, and in the middle of nothing.
        assert_eq!(covers(245., &[0, 1, 2, 7, 8]), [(3, 6)]);
        assert_eq!(covers(245., &[0, 8]), [(4, 5)]);
    }

    #[test]
    fn a_label_alone_in_its_row_takes_the_whole_row_when_it_is_too_long_for_its_column() {
        assert_eq!(
            found(vec![text(0, 0, 60., 120., 700.)], &[], NAMES),
            [(0, 4)]
        );
        assert_eq!(found(vec![text(0, 0, 15., 30., 700.)], &[], NAMES), []);
    }

    #[test]
    fn a_line_below_an_amount_and_its_currency_covers_two_values() {
        let row = |y: f32, first: bool| {
            let sign = first.then(|| text(1, 1, 55., 10., y));
            let mut row = vec![text(0, 0, 20., 40., y)];
            row.extend(sign);
            row.extend((2..5).map(|k| text(k, k, 50. * k as f32 + 25., 30., y)));
            row
        };
        let rows = [row(700., true), row(685., false)];
        let line = |y: f32| Area {
            x0: 48.,
            x1: 142.,
            y0: y - 4.,
            y1: y - 3.5,
        };
        let edges = Edges::of(&[line(700.), line(685.)], 0);
        let name = |_: usize, _: usize| String::new();
        let covers = across(&rows, &columns(), &|_, _| false, &name, 0, &edges);
        assert_eq!(covers, []);
    }
}
