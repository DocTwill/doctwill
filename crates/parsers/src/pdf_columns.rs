//! Assign the fields of painted rows to columns.
//!
//! A column is bounded by corridors which the ordinary rows leave empty. The
//! result is only used when nearly every row agrees with the same corridors,
//! so an unsound grid degrades to plain lines instead of misplaced values.
use super::compose::{Body, LONG, runs_on, wraps};
use super::covers::{self, Edges};
use super::grow;
use super::heads::{self, Rules};
use super::paint::{Bit, Cell, Group, Joint, Piece, Row, cell_text};
use super::{ranks, several};
use doctwill_core::{Merge, Shown, is_currency};
use doctwill_pdf::layout::TextSpan;
use doctwill_pdf::pipeline::converters::{ARTICLE, clause, counts_on, law};
use std::{collections::HashSet, ops::Range, sync::LazyLock};

// How far the last row may stand from the place where a field which covers
// several rows expects it.
pub(super) const NEAR: f32 = 0.55;
/// How far the signs of one column can stand from each other, in ems.
const EVEN: f32 = 0.3;
/// Letters in a line up to which its amounts can be fields of their own.
const MAX_LINE: usize = 1000;

/// The number of a formula at the end of its line: "(12)", "(2.8a)" or "(A.3)".
static NUMBER: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"\((?:[A-Z]{1,2}[.-]?)?[0-9]{1,3}(?:[.–-][0-9]{1,3}){0,2}[a-z]?\)[.,;]?$")
        .unwrap()
});

/// The area of some rows.
pub(super) struct Band {
    pub top: f32,
    pub low: f32,
    pub x0: f32,
    pub x1: f32,
    pub em: f32,
}

impl Band {
    pub fn of(rows: &[Row]) -> Self {
        let cells = || rows.iter().flat_map(|r| &r.cells);
        let top = cells().map(Cell::top).fold(f32::MIN, f32::max);
        // A field which covers several rows does not belong to the height.
        let own = |c: &&Cell| rows.len() > 1 || c.top() > top - 0.4 * c.em();
        Self {
            top,
            low: cells().filter(own).map(Cell::low).fold(f32::MAX, f32::min),
            x0: cells().map(|c| c.x0).fold(f32::MAX, f32::min),
            x1: cells().map(|c| c.x1).fold(f32::MIN, f32::max),
            em: cells().map(Cell::em).fold(0., f32::max),
        }
    }
    pub fn middle(&self) -> f32 {
        (self.top + self.low) * 0.5
    }
    pub fn level(&self, other: &Self) -> bool {
        let em = self.em.max(other.em);
        (self.top - other.top).abs() < 0.4 * em || (self.middle() - other.middle()).abs() < 0.9 * em
    }
    pub fn right_of(&self, other: &Self) -> bool {
        self.x0 >= other.x1 - 0.3 * other.em
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Column {
    pub x0: f32,
    pub x1: f32,
}

/// Whether a sign is a number in a circle, in brackets or with a point, as items have it: ①, ⑴, ⒈, ❶.
fn circled(c: char) -> bool {
    matches!(c, '\u{2460}'..='\u{249b}' | '\u{24ea}'..='\u{24ff}' | '\u{2776}'..='\u{2793}' | '\u{3251}'..='\u{325f}' | '\u{32b1}'..='\u{32bf}')
}

pub(super) fn enumerator(text: &str) -> bool {
    let t = text.trim_matches(|c: char| "()[].:•▪●○■◦‣–—-*".contains(c));
    // Signs without a letter or a digit name nothing, whatever a symbol font shows for them.
    let sign = |c: char| !c.is_alphanumeric();
    text.chars().count() <= 7
        && (t.chars().all(|c| sign(c) || circled(c))
            || t.bytes().all(|b| b.is_ascii_digit())
            || t.chars().count() == 1 && t.chars().all(char::is_alphabetic)
            || t.len() <= 5 && t.bytes().all(|b| b"ivxIVX".contains(&b)))
}

// Corridors are measured on rows which fill most of the grid. A spanning
// header or a section label says nothing about the columns below it.
fn columns(rows: &[Row]) -> Option<Vec<Column>> {
    let most = rows.iter().map(|r| r.cells.len()).max()?;
    let full: Vec<&Row> = rows
        .iter()
        .filter(|r| r.cells.len() >= 2 && r.cells.len() * 5 >= most * 3)
        .collect();
    if full.len() < 3 && !(full.len() == 2 && most >= 3) {
        return None;
    }
    let em = full.iter().map(|r| r.em()).sum::<f32>() / full.len() as f32;
    let spare = if full.len() >= 6 { full.len() / 8 } else { 0 }.max(usize::from(full.len() >= 6));
    let mut edges: Vec<(f32, i32)> = Vec::new();
    for c in full.iter().flat_map(|r| &r.cells) {
        edges.push((c.x0, 1));
        edges.push((c.x1, -1));
    }
    edges.sort_by(|a, b| a.0.total_cmp(&b.0).then(b.1.cmp(&a.1)));
    let mut out: Vec<Column> = Vec::new();
    let mut open: Option<f32> = None;
    let mut cover = 0;
    for (x, step) in edges {
        let before = cover > spare as i32;
        cover += step;
        let after = cover > spare as i32;
        if !before && after {
            match out.last_mut() {
                // Too narrow to separate anything.
                Some(last) if x - last.x1 < 0.25 * em => open = Some(last.x0),
                _ => open = Some(x),
            }
            if out.last().is_some_and(|c| Some(c.x0) == open) {
                out.pop();
            }
        } else if before
            && !after
            && let Some(x0) = open.take()
        {
            out.push(Column { x0, x1: x });
        }
    }
    (out.len() >= 2 && out.len() <= 96).then_some(out)
}

/// The columns with those that only a few rows fill.
fn sparse(rows: &[Row], mut cols: Vec<Column>) -> Vec<Column> {
    // A sparse column hides in a corridor. Two fields which overlap each
    // other, but no column, establish one.
    let mut loose: Vec<Column> = rows
        .iter()
        .filter(|r| r.cells.len() >= 2)
        .flat_map(|r| &r.cells)
        .filter(|c| cols.iter().all(|k| overlap(c, k) <= 0.))
        .map(|c| Column { x0: c.x0, x1: c.x1 })
        .collect();
    loose.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    for pair in loose.chunk_by(|a, b| b.x0 < a.x1) {
        let x1 = pair.iter().map(|c| c.x1).fold(f32::MIN, f32::max);
        let k = Column { x0: pair[0].x0, x1 };
        if pair.len() >= 2 && cols.iter().all(|c| k.x1 < c.x0 || k.x0 > c.x1) {
            cols.push(k);
        }
    }
    cols.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    cols
}

/// One column in the place of two that hold the name of a column and its values apart.
///
/// A year stands in the middle of its column and short numbers at the right edge, so that the two
/// have no place in common. The names of other columns stand to their values in the same way. A
/// wide amount in another row can also stand over both places.
fn joined(rows: &[Row], cols: Vec<Column>) -> Vec<Column> {
    let most = rows.iter().map(|r| r.cells.len()).max().unwrap_or(0);
    // Without such a pair some row fills all columns.
    if cols.len() <= most || cols.len() < 3 {
        return cols;
    }
    let value = |c: &Cell| matches!(Shown::of(&cell_text(c)), Shown::Number | Shown::Nothing);
    let values = |r: &Row| {
        let count = r.cells.iter().filter(|c| value(c)).count();
        count > 0 && count * 2 + 1 >= r.cells.len()
    };
    let Some(body) = rows.iter().position(values) else {
        return cols;
    };
    // The rows that fill each column, the ends of its names and values, and whether a value stands
    // over it and the next one.
    let mut filled: Vec<Vec<usize>> = vec![Vec::new(); cols.len()];
    let mut ends: Vec<[Option<(f32, f32)>; 2]> = vec![[None; 2]; cols.len()];
    let mut over = vec![false; cols.len()];
    for (n, r) in rows.iter().enumerate() {
        for c in &r.cells {
            let (first, last) = place(c, &cols);
            if first == last {
                filled[first].push(n);
                let side = &mut ends[first][usize::from(n >= body)];
                let (x0, x1) = side.unwrap_or((c.x0, c.x1));
                *side = Some((x0.min(c.x0), x1.max(c.x1)));
            } else if n >= body && last == first + 1 && value(c) {
                over[first] = true;
            }
        }
    }
    let apart = |k: usize| {
        let mut others = filled[k + 1].iter().peekable();
        !filled[k].iter().any(|n| {
            while others.next_if(|other| *other < n).is_some() {}
            others.peek() == Some(&n)
        })
    };
    // How far the right end of the values stands from the middle of the name.
    let shift = |name: Option<(f32, f32)>, values: Option<(f32, f32)>| {
        name.zip(values).map(|(n, v)| v.1 - (n.0 + n.1) * 0.5)
    };
    let alone = |k: usize| ends[k][0].is_some() != ends[k][1].is_some();
    let mut shifts: Vec<(Option<usize>, f32)> = Vec::new();
    let mut k = 1;
    while k < cols.len() {
        if !alone(k) {
            shifts.extend(shift(ends[k][0], ends[k][1]).map(|s| (None, s)));
            k += 1;
            continue;
        }
        let end = (k..cols.len()).find(|&k| !alone(k)).unwrap_or(cols.len());
        let turns = |k: usize| ends[k][0].is_some() != ends[k + 1][0].is_some();
        if (end - k) % 2 == 0 && (k..end - 1).all(turns) {
            for k in (k..end).step_by(2).filter(|&k| apart(k)) {
                let name = ends[k][0].or(ends[k + 1][0]);
                let values = ends[k][1].or(ends[k + 1][1]);
                shifts.extend(shift(name, values).map(|s| (Some(k), s)));
            }
        }
        k = end;
    }
    let em = rows[body].em();
    let mut join: Vec<bool> = (0..cols.len())
        .map(|k| k > 0 && over[k] && apart(k))
        .collect();
    for (i, &(pair, s)) in shifts.iter().enumerate() {
        let like = |(j, other): (usize, &(_, f32))| j != i && (other.1 - s).abs() < em;
        if let Some(k) = pair
            && shifts.iter().enumerate().any(like)
        {
            join[k] = true;
        }
    }
    let mut out: Vec<Column> = Vec::with_capacity(cols.len());
    for (k, c) in cols.into_iter().enumerate() {
        match out.last_mut() {
            Some(last) if k > 0 && join[k - 1] => last.x1 = c.x1,
            _ => out.push(c),
        }
    }
    out
}

/// The columns between the corridors of some rows.
fn corridors(rows: &[Row]) -> Option<Vec<Column>> {
    columns(rows).map(|cols| joined(rows, sparse(rows, cols)))
}

/// The columns of some rows, which stand between these upright rules, if there are any. If the
/// corridors between them leave no place for the fields of too many rows, those of a table of values
/// go by the place of each field in its row.
fn layout(rows: &[Row], walls: &[f32]) -> Option<Vec<Column>> {
    let cols = corridors(rows);
    if !walls.is_empty() {
        return cols.map(|cols| drawn(rows, walled(rows, cols, walls), walls));
    }
    match cols.as_ref().is_some_and(|cols| fits(rows, 0, cols)) {
        true => cols,
        false => ranked(rows).or(cols),
    }
}

/// How many rows have two fields in one of their columns.
fn clashes(rows: &[Row]) -> usize {
    let cols = layout(rows, &[]).unwrap_or_default();
    let clash = |r: &&Row| {
        let places: Vec<_> = r.cells.iter().map(|c| place(c, &cols)).collect();
        places.windows(2).any(|pair| pair[1].0 <= pair[0].1)
    };
    rows.iter().filter(clash).count()
}

/// Columns that end at an upright rule. Texts on both sides of it can stand close to each other.
fn walled(rows: &[Row], cols: Vec<Column>, walls: &[f32]) -> Vec<Column> {
    let mut out = Vec::with_capacity(cols.len());
    for mut c in cols {
        let (x0, x1) = (c.x0, c.x1);
        for wall in walls.iter().filter(|x| x0 < **x && **x < x1) {
            let cells = rows.iter().flat_map(|r| &r.cells);
            let cells = cells.filter(|f| f.x1 > c.x0 && f.x0 < c.x1);
            let left = cells.clone().filter(|f| f.x1 <= *wall + 0.5);
            let right = cells.filter(|f| f.x0 >= *wall - 0.5);
            let end = left.map(|f| f.x1).fold(f32::MIN, f32::max);
            let start = right.map(|f| f.x0).fold(f32::MAX, f32::min);
            if c.x0 < end && start < c.x1 {
                out.push(Column { x0: c.x0, x1: end });
                c.x0 = start;
            }
        }
        out.push(c);
    }
    out
}

/// The texts that stand in one column alone: their rows, whether all of them are signs of items,
/// and whether one is a number.
#[derive(Default)]
struct Own {
    rows: Vec<usize>,
    text: bool,
    number: bool,
}

/// Columns with those that stand between the same two rules as one, where the page does not show
/// two. Two columns have texts beside each other, and the right one has a name in the first row or
/// a text in most of the others: a line that is spread over its cell has neither.
fn drawn(rows: &[Row], cols: Vec<Column>, walls: &[f32]) -> Vec<Column> {
    let mut texts: Vec<Own> = cols.iter().map(|_| Own::default()).collect();
    for (n, r) in rows.iter().enumerate() {
        for c in &r.cells {
            let (first, last) = place(c, &cols);
            if first == last {
                let (own, text) = (&mut texts[first], cell_text(c));
                if own.rows.last() != Some(&n) {
                    own.rows.push(n);
                }
                own.text |= !item(&text);
                own.number |= Shown::of(&text) == Shown::Number;
            }
        }
    }
    let wall = |c: &Column| walls.partition_point(|x| *x <= (c.x0 + c.x1) * 0.5);
    let mut out: Vec<Column> = Vec::with_capacity(cols.len());
    let mut from = 0;
    for group in cols.chunk_by(|a, b| wall(a) == wall(b)) {
        let texts = &texts[from..from + group.len()];
        from += group.len();
        let mut all: Vec<usize> = texts.iter().flat_map(|t| &t.rows).copied().collect();
        all.sort_unstable();
        all.dedup();
        let named = |t: &Own| t.rows.first() == all.first();
        let two = |a: &Own, b: &Own| {
            // The signs of a list stand before its items and not in a column, unless the name
            // stands over the items alone.
            let list = !a.text && !b.number && (named(a) || !named(b));
            !list
                && a.rows.iter().any(|n| b.rows.binary_search(n).is_ok())
                && (named(a) && named(b) || b.rows.len() * 2 >= all.len())
        };
        for (k, c) in group.iter().enumerate() {
            match out.last_mut() {
                Some(last) if k > 0 && !two(&texts[k - 1], &texts[k]) => last.x1 = c.x1,
                _ => out.push(*c),
            }
        }
    }
    out
}

/// Whether a row is the sign of an item and its words.
fn numbered(row: &Row) -> bool {
    let [sign, words] = &row.cells[..] else {
        return false;
    };
    item(&cell_text(sign)) && Shown::of(&cell_text(words)) == Shown::Text
}

/// Whether a text is the sign of an item of a list: a bullet, a number in a circle, or a number or a
/// letter with a point or a bracket behind it. A colon stands between a label and its text.
pub(super) fn item(text: &str) -> bool {
    let bullet = !text.contains(|c: char| c.is_alphanumeric() && !circled(c));
    text.trim() != ":" && enumerator(text) && (bullet || text.ends_with(['.', ')', ']', ':']))
}

/// Whether corridors part the fields of nearly all of the rows.
pub(super) fn shared(rows: &[Row]) -> bool {
    corridors(rows).is_some_and(|cols| fits(rows, 0, &cols))
}

/// The columns of a table of values by the place of each field in its row.
fn ranked(rows: &[Row]) -> Option<Vec<Column>> {
    if !wide(rows) || !grow::values(rows) {
        return None;
    }
    let mut ranks = ranks::columns(rows).into_iter();
    ranks.find(|cols| fits(rows, 0, cols))
}

/// Whether half of the rows, three at least, have three fields or more. A sum without a label counts with
/// the row above it.
fn wide(rows: &[Row]) -> bool {
    let wide = rows.iter().filter(|r| r.cells.len() >= 3).count();
    let sums = rows.windows(2).filter(|w| adds(&w[0], &w[1]));
    wide >= 3 && wide * 2 >= rows.len() - sums.count()
}

/// The amount of a row right above another row that is nothing but one amount.
fn over<'a, 'b>(above: &'b Row<'a>, row: &Row) -> Option<&'b Cell<'a>> {
    let [Cell { lines, .. }] = &row.cells[..] else {
        return None;
    };
    let last = |c: &&Cell| c.lines.last().is_some_and(|last| below(last, &lines[0]));
    above.cells.iter().find(last).filter(|_| lines.len() == 1)
}

/// Whether a row is the sum below a row with several fields. The numbers beside the lines of a chart
/// stand below each other too, but they fall.
fn adds(above: &Row, row: &Row) -> bool {
    let number = |c: &Cell| {
        let text = cell_text(c);
        let digits = text.chars().filter(|c| c.is_ascii_digit() || *c == '.');
        digits.collect::<String>().parse::<f64>().ok()
    };
    let amount = over(above, row).filter(|_| above.cells.len() > 1);
    amount.is_some_and(|amount| {
        let both = number(amount).zip(number(&row.cells[0]));
        both.is_none_or(|(amount, sum)| sum >= amount)
    })
}

/// Whether nearly every row has a column for each of its fields, and hardly a field below the head
/// stands over two.
fn fits(rows: &[Row], head: usize, cols: &[Column]) -> bool {
    let (mut clashes, mut spans) = (0, 0);
    for (n, r) in rows.iter().enumerate() {
        let mut last = None;
        let mut clash = false;
        for c in &r.cells {
            let (at, to) = place(c, cols);
            spans += usize::from(to > at && r.cells.len() > 1 && n >= head);
            clash |= last.is_some_and(|l| at <= l);
            last = Some(to.max(last.unwrap_or(0)));
        }
        clashes += usize::from(clash);
    }
    clashes * 12 <= rows.len() && spans * 4 <= rows.len().max(8)
}

fn overlap(c: &Cell, k: &Column) -> f32 {
    c.x1.min(k.x1) - c.x0.max(k.x0)
}

pub(super) fn place(c: &Cell, cols: &[Column]) -> (usize, usize) {
    let hit = |k: &Column| {
        let w = (c.x1 - c.x0).min(k.x1 - k.x0).max(0.1);
        overlap(c, k) > 0.3 * w
    };
    if let Some(first) = cols.iter().position(hit) {
        let last = cols.iter().rposition(hit).unwrap_or(first);
        return (first, last);
    }
    let away = |k: &Column| (k.x0 - c.x1).max(c.x0 - k.x1);
    let near = (0..cols.len())
        .min_by(|&a, &b| away(&cols[a]).total_cmp(&away(&cols[b])))
        .unwrap_or(0);
    (near, near)
}

/// The spaces between fields that stand next to each other in a row.
pub(super) struct Gaps(Vec<(f32, f32)>);

impl Gaps {
    /// Of these pairs, each the end of a field and the beginning of the next one.
    pub fn new(pairs: impl Iterator<Item = (f32, f32)>) -> Self {
        let mut gaps: Vec<_> = pairs.collect();
        gaps.sort_by(|a, b| b.0.total_cmp(&a.0));
        // From right to left, the first beginning so far.
        let mut first = f32::MAX;
        for gap in &mut gaps {
            first = first.min(gap.1);
            gap.1 = first;
        }
        Self(gaps)
    }

    /// Whether a field covers one of them and more than `least` on both sides.
    pub fn under(&self, x0: f32, x1: f32, least: f32) -> bool {
        let n = self.0.partition_point(|gap| gap.0 - x0 > least);
        n > 0 && x1 - self.0[n - 1].1 > least
    }
}

/// The parts of a run which holds the values of several columns: the column and the words of
/// each. A producer can paint all values of a row in one run, with blanks between them. Every
/// word comes with the only column that it stands over. A title has words over the columns, and a
/// number with a blank in it two over one.
pub(super) fn parted(words: &[(&str, Option<usize>)]) -> Option<Vec<(usize, Range<usize>)>> {
    let mut parts: Vec<(usize, Range<usize>)> = Vec::new();
    for (i, &(_, column)) in words.iter().enumerate() {
        let at = column?;
        match parts.last_mut() {
            Some((last, _)) if *last > at => return None,
            Some((last, part)) if *last == at => part.end = i + 1,
            _ => parts.push((at, i..i + 1)),
        }
    }
    let shown = |text: &str| Shown::of(text.trim_end_matches('*'));
    let mut values = 0;
    for (_, part) in &parts {
        let part: Vec<&str> = words[part.clone()].iter().map(|word| word.0).collect();
        let one = match shown(&part.join(" ")) {
            Shown::Text => false,
            // "31.1.2024 12:30" is one date, and "9.1 12.4" is two numbers.
            Shown::Date => part.iter().any(|word| shown(word) == Shown::Date),
            _ => true,
        };
        if one {
            values += 1;
        } else if part
            .iter()
            .filter(|word| shown(word) != Shown::Text)
            .nth(1)
            .is_some()
        {
            return None;
        }
    }
    (values >= 2 && values * 3 >= parts.len() * 2).then_some(parts)
}

/// The parts of a run that holds a value and the text of the column beside it, which stand so close to each
/// other as the words of one field do. The widest blank of the run parts them, and in both columns the other
/// rows have texts and values of the same kind: `own` counts them for each column. Two such fields show each
/// column where the table has few rows, `short`.
fn beside(
    texts: &[String],
    places: &[Option<usize>],
    gap: impl Fn(usize) -> f32,
    own: &[[usize; 2]],
    short: bool,
) -> Option<Vec<(usize, Range<usize>)>> {
    /// So many other fields show the two columns.
    const KNOWN: usize = 3;
    let at = (1..texts.len()).max_by(|a, b| gap(*a).total_cmp(&gap(*b)))?;
    let side = |words: Range<usize>| {
        let column = places[words.start]?;
        let same = places[words.clone()].iter().all(|k| *k == Some(column));
        let value = amount(&texts[words.clone()].join(" "));
        same.then_some((column, value, own[column][usize::from(value)]))
    };
    let (left, right) = (side(0..at)?, side(at..texts.len())?);
    let known = left.2.min(right.2) > usize::from(short) && left.2 + right.2 >= KNOWN;
    (known && left.0 < right.0 && left.1 != right.1)
        .then(|| vec![(left.0, 0..at), (right.0, at..texts.len())])
}

/// The rows with each value of a field over several columns in a field of its own, if there is such
/// a field.
pub(super) fn divided<'a>(rows: &[Row<'a>]) -> Option<Vec<Row<'a>>> {
    let out = valued(rows);
    let own = out.as_deref().unwrap_or(rows);
    // The columns of the other rows can change with a new field, so that two values share one.
    let pairs = runs(own, Run::Pair).filter(|pairs| clashes(pairs) <= clashes(own));
    // A label over two columns can have hidden where they part.
    let again = pairs.as_deref().and_then(valued);
    again.or(pairs).or(out)
}

/// The rows with each value of a field that holds nothing else in a field of its own.
fn valued<'a>(rows: &[Row<'a>]) -> Option<Vec<Row<'a>>> {
    let values = runs(rows, Run::Values);
    let own = values.as_deref().unwrap_or(rows);
    let cols = (!shared(own)).then(|| ranked(own)).flatten();
    let touching = cols.and_then(|cols| ranks::divided(own, &cols));
    touching.or(values)
}

/// What a run of text over several columns holds.
#[derive(Clone, Copy, PartialEq)]
enum Run {
    /// Values of several columns.
    Values,
    /// A value, and the text of the column before it or behind it.
    Pair,
}

/// The rows with each value of a run over several columns in a field of its own, if there is such
/// a run of this kind. The other rows show where the columns are.
fn runs<'a>(rows: &[Row<'a>], kind: Run) -> Option<Vec<Row<'a>>> {
    let run = |c: &Cell| match &c.lines[..] {
        [line] if kind == Run::Values => line.counts(),
        [line] => line.names_value(),
        _ => false,
    };
    if !rows.iter().flat_map(|r| &r.cells).any(run) {
        return None;
    }
    let pairs = rows.iter().flat_map(|r| r.cells.windows(2));
    let gaps = Gaps::new(pairs.map(|pair| (pair[0].x1, pair[1].x0)));
    let least = |c: &Cell| 0.15 * c.em();
    let over = |c: &Cell| run(c) && gaps.under(c.x0, c.x1, least(c));
    let others = rows.iter().map(|r| Row {
        cells: r.cells.iter().filter(|c| !over(c)).cloned().collect(),
    });
    let others: Vec<Row> = others.collect();
    let columns = columns(&others)?;
    // How many texts and how many values stand in one column alone.
    let mut own = vec![[0_usize; 2]; columns.len()];
    for c in others.iter().flat_map(|r| &r.cells) {
        let (first, last) = place(c, &columns);
        if first == last {
            own[first][usize::from(amount(&cell_text(c)))] += 1;
        }
    }
    // `valued`: the row has a number in a column of its own, so it is no row of names.
    let parts = |c: &Cell<'a>, valued: bool| {
        let words = c.lines[0].words()?;
        let texts: Vec<String> = words.iter().map(Piece::text).collect();
        let only = |word: &Piece| {
            let under = |k: &Column| word.x1.min(k.x1) - word.x0.max(k.x0) > least(c);
            let mut under = (0..columns.len()).filter(|&k| under(&columns[k]));
            under.next().filter(|_| under.next().is_none())
        };
        let places: Vec<Option<usize>> = words.iter().map(only).collect();
        let parts = match kind {
            Run::Values => {
                let places = texts.iter().map(|t| t.as_str()).zip(places);
                parted(&places.collect::<Vec<_>>())?
            }
            Run::Pair => {
                let gap = |at: usize| words[at].x0 - words[at - 1].x1;
                beside(&texts, &places, gap, &own, rows.len() < 5).filter(|_| valued)?
            }
        };
        let field = |(at, part): (usize, Range<usize>)| {
            let bits = words[part].iter().flat_map(|word| word.bits.clone());
            (at, Cell::of(vec![c.lines[0].with(bits.collect())]))
        };
        Some(parts.into_iter().map(field).collect::<Vec<_>>())
    };
    let mut any = false;
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        let mut cells = Vec::with_capacity(r.cells.len());
        let number = |c: &Cell| !over(c) && Shown::of(&cell_text(c)) == Shown::Number;
        let valued = r.cells.iter().any(number);
        for (i, c) in r.cells.iter().enumerate() {
            // No other field of the row stands over one of the columns.
            let free = |parts: &Vec<(usize, Cell)>| {
                let before = i.checked_sub(1).map(|i| place(&r.cells[i], &columns).1);
                let after = r.cells.get(i + 1).map(|next| place(next, &columns).0);
                before.is_none_or(|k| k < parts[0].0)
                    && after.is_none_or(|k| k > parts[parts.len() - 1].0)
            };
            match over(c).then(|| parts(c, valued)).flatten().filter(free) {
                Some(parts) => {
                    any = true;
                    cells.extend(parts.into_iter().map(|part| part.1));
                }
                None => cells.push(c.clone()),
            }
        }
        out.push(Row { cells });
    }
    any.then_some(out)
}

/// What the rows of a band are.
pub(super) enum Grid {
    /// A table.
    Table(Body),
    /// Rows of several fields that keep to no columns which the other rows
    /// share. Nothing on the page divides such fields but the space between
    /// them: each row is a line of its own.
    Lines,
    /// The lines of a text in a narrow column, see [`spread`].
    Text,
}

/// A table, lines, or nothing. The first rows are a `head` whose columns the others show, `text`
/// writes a field, and `edges` are the lines around the rows. The columns stand between the upright
/// rules `walls` of a grid, if there is one. `clauses`: those of a contract are a list, as in `marked`.
pub(super) fn grid(
    rows: &[Row],
    head: usize,
    edges: &Edges,
    (walls, clauses): (&[f32], bool),
    text: impl Fn(&Cell) -> String,
) -> Option<Grid> {
    let body = &rows[head..];
    let is_text = spread(body);
    let several = body.iter().all(|r| r.cells.len() > 1);
    if listing(body, clauses) && !ruled(body, walls) || sums(body) || is_text && several {
        return None;
    }
    let chart = if head == 0 && walls.is_empty() {
        bars(body)
    } else {
        None
    };
    let cols = chart.or_else(|| layout(body, walls));
    // The names above the first values can each stand over a group of columns.
    let names = head + several::values(body).unwrap_or(0);
    if let Some((fields, merges)) = cols.and_then(|cols| assign(rows, names, &cols, edges, &text)) {
        // The page is still read by its rows, each of them a line of the formula.
        if walls.is_empty() && equation(body) {
            return Some(Grid::Lines);
        }
        if paragraphs(body) {
            return None;
        }
        return Some(match is_text {
            true => Grid::Text,
            false => Grid::Table(Body::Table(fields, merges)),
        });
    }
    let lines = if is_text { Grid::Text } else { Grid::Lines };
    (wide(body) && !justified(body)).then_some(lines)
}

/// The amount that a figure stands for, without its currency or unit.
pub(super) fn worth(text: &str) -> Option<f64> {
    let first = text.find(|c: char| c.is_ascii_digit())?;
    let digits: String = text[first..]
        .chars()
        .filter(|c| c.is_ascii_digit() || matches!(c, '.' | ','))
        .collect();
    let digits = digits.trim_end_matches(['.', ',']);
    // A sign before three digits or one that stands twice parts the thousands.
    let point = digits.rfind(['.', ',']).filter(|&at| {
        let (before, rest) = digits.split_at(at);
        rest.len() != 4 && !before.contains(&rest[..1])
    });
    let digits = digits.char_indices().filter_map(|(at, c)| match c {
        _ if Some(at) == point => Some('.'),
        _ => c.is_ascii_digit().then_some(c),
    });
    let worth: f64 = digits.collect::<String>().parse().ok()?;
    let less = text[..first].contains(['-', '\u{2212}', '\u{2013}', '(']);
    Some(if less { -worth } else { worth })
}

/// The two columns of a chart whose figures stand behind the names of its bars: each one at the end of
/// its bar, and so the greater ones farther to the right. In a table they stand in columns.
fn bars(rows: &[Row]) -> Option<Vec<Column>> {
    let behind = |c: &Cell| {
        c.lines
            .first()
            .is_some_and(|line| line.joint == Joint::Behind)
    };
    let figure = |r: &Row| match &r.cells[..] {
        [_, c] if behind(c) => Some((c.x0, worth(&cell_text(c))?)),
        _ => None,
    };
    let mut figures: Vec<(f32, f64)> = rows.iter().map(figure).collect::<Option<_>>()?;
    figures.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut steps, mut last) = (0, *figures.first()?);
    let far = 0.5 * rows[0].em();
    for next in &figures[1..] {
        if next.0 - last.0 > far {
            if next.1 <= last.1 {
                return None;
            }
            (steps, last) = (steps + 1, *next);
        }
    }
    let column = |at: usize| {
        let cells = rows.iter().map(|r| &r.cells[at]);
        Column {
            x0: cells.clone().map(|c| c.x0).fold(f32::MAX, f32::min),
            x1: cells.map(|c| c.x1).fold(f32::MIN, f32::max),
        }
    };
    let (names, figures) = (column(0), column(1));
    (steps >= 2 && names.x1 <= figures.x0).then(|| vec![names, figures])
}

/// Whether rows are the justified lines of a text: each of them fills the space between the same two
/// edges. A first line can be set in. The gaps in the rows of a list stand below each other, those in
/// a text do not.
fn justified(rows: &[Row]) -> bool {
    parted_anew(rows.iter()) && filled(rows).all(|fills| fills)
}

/// For each row whether it fills the space between the outer edges of those with several fields, or
/// of all if there are none.
fn filled(rows: &[Row]) -> impl Iterator<Item = bool> {
    let ends = |r: &Row| (r.cells[0].x0, r.cells[r.cells.len() - 1].x1);
    let left = rows.iter().map(|r| ends(r).0).fold(f32::MAX, f32::min);
    let several = rows.iter().any(|r| r.cells.len() > 1);
    let wide = rows.iter().filter(move |r| !several || r.cells.len() > 1);
    let right = wide.map(|r| ends(r).1).fold(f32::MIN, f32::max);
    rows.iter().map(move |r| {
        let (x0, x1) = ends(r);
        x0 - left < 3. * r.em() && (right - x1).abs() < 0.5 * r.em()
    })
}

/// Whether most gaps of the rows stand elsewhere than those of the row above.
fn parted_anew<'a>(rows: impl Iterator<Item = &'a Row<'a>> + Clone) -> bool {
    let (mut all, mut below) = (0, 0);
    for (above, row) in rows.clone().zip(rows.skip(1)) {
        let near = |a: f32, b: f32| (a - b).abs() < 0.2 * row.em();
        for (x0, x1) in gaps(row) {
            all += 1;
            below += usize::from(gaps(above).any(|gap| near(gap.0, x0) || near(gap.1, x1)));
        }
    }
    2 * below <= all
}

/// Where the gaps between the first fields of a row begin and end.
fn gaps(row: &Row) -> impl Iterator<Item = (f32, f32)> {
    let gaps = row.cells.windows(2).map(|w| (w[0].x1, w[1].x0));
    gaps.take(heads::MAX_ROWS)
}

/// Whether a word begins with a small letter, or with two behind an opening sign: "(b)" and "(n=12)"
/// stand in tables.
fn is_small(word: &str) -> bool {
    let bare = word.trim_start_matches(|c: char| !c.is_alphanumeric());
    let letters = if bare.len() < word.len() { 2 } else { 1 };
    bare.chars()
        .take_while(|c| c.is_lowercase())
        .take(letters)
        .count()
        == letters
}

/// Whether rows are justified lines of a few words, each of which stands as a field. The space between
/// the words of such a line is the same, and most of them begin with a small letter.
///
/// A line of more words between them is in one piece. One that fills the column, or a short one that
/// ends a sentence, shows that all are lines of its text. One justified line alone shows nothing.
fn spread(rows: &[Row]) -> bool {
    let even = |r: &Row| {
        let gaps = r.cells.windows(2).map(|w| w[1].x0 - w[0].x1);
        let (least, most) = gaps.fold((f32::MAX, 0_f32), |(least, most), gap| {
            (least.min(gap), most.max(gap))
        });
        most < 1.3 * least
    };
    let (mut lines, mut whole, mut shown) = (0, 0, 0);
    let (mut all, mut small) = (0, 0);
    for (row, fills) in rows.iter().zip(filled(rows)) {
        if let [one] = &row.cells[..] {
            let words = cell_text(one);
            let full = fills && words.trim().contains(char::is_whitespace);
            whole += 1;
            shown += usize::from(full || words.trim().ends_with(['.', '!', '?', '…']));
            continue;
        }
        if !fills || !even(row) {
            return false;
        }
        lines += 1;
        for word in row.cells.iter().map(cell_text) {
            if word.trim().contains(char::is_whitespace) {
                return false;
            }
            all += 1;
            small += usize::from(is_small(word.trim()));
        }
    }
    let is_text = whole == 0 && lines > 0 || shown > 0 && lines > 1;
    let mut stretched: Vec<&Row> = rows.iter().filter(|r| r.cells.len() > 1).collect();
    // The same words again have their gaps at the same places.
    stretched.dedup_by_key(|r| r.cells.iter().map(cell_text).collect::<Vec<_>>());
    is_text && 2 * small > all && parted_anew(stretched.iter().copied())
}

/// How many of the rows above a table, the last ones, are its head. `limit` is the baseline of the
/// text above them, and rows that are painted at another time than the table are `apart` from it.
pub(super) fn head(above: &[Row], body: &[Row], limit: f32, rules: &Rules, apart: bool) -> usize {
    let Some(cols) = layout(body, &[]) else {
        return 0;
    };
    let line = |r: &Row| heads::Line {
        texts: r.cells.iter().map(|c| placed(c, &cols)).collect(),
        words: r.cells.iter().map(cell_text).collect(),
    };
    let rows: Vec<heads::Line> = body.iter().take(heads::MAX_ROWS).map(line).collect();
    let field = |line: &heads::Line| {
        let mut row = vec![String::new(); cols.len()];
        for (t, words) in line.texts.iter().zip(&line.words) {
            row[t.first].push_str(words);
        }
        row
    };
    let table = heads::Body {
        head: first_values(&rows.iter().map(field).collect::<Vec<_>>()),
        low: body[body.len() - 1].low(),
        columns: &cols,
        rows,
        apart,
    };
    table.takes(above.iter().rev().map(line).collect(), limit, rules)
}

/// A field with the columns that it stands over.
fn placed(c: &Cell, cols: &[Column]) -> covers::Text {
    let (first, last) = place(c, cols);
    covers::Text {
        first,
        last,
        x0: c.x0,
        x1: c.x1,
        top: c.top(),
        low: c.low(),
        em: c.em(),
    }
}

fn assign(
    rows: &[Row],
    head: usize,
    cols: &[Column],
    edges: &Edges,
    text: impl Fn(&Cell) -> String,
) -> Option<(Vec<Vec<String>>, Vec<Merge>)> {
    if !fits(rows, head, cols) {
        return None;
    }
    let mut fields: Vec<Vec<String>> = Vec::with_capacity(rows.len());
    let (mut tall, mut drawn) = (Vec::new(), Vec::new());
    let mut texts: Vec<Vec<covers::Text>> = Vec::with_capacity(rows.len());
    let mut filled = vec![0; cols.len()];
    for (n, r) in rows.iter().enumerate() {
        let mut line = vec![String::new(); cols.len()];
        let mut places = Vec::with_capacity(r.cells.len());
        for c in &r.cells {
            let place = placed(c, cols);
            let (at, to) = (place.first, place.last);
            places.push(place);
            let field = &mut line[at];
            if !field.is_empty() {
                field.push(' ');
            }
            field.push_str(&text(c));
            let lower = |c: &Cell| r.top() - c.top() > 0.4 * c.em();
            // A value can also stand beside the last line of its own label.
            let beside = |y: f32| (y - c.top()).abs() < 0.25 * c.em();
            let mut own = r.cells.iter().filter(|o| !lower(o)).flat_map(|o| &o.lines);
            if c.rows > 1 {
                drawn.push((n, at, c.rows));
            } else if at == to && lower(c) && !own.any(|l| beside(l.y)) {
                let foot = c.top() + c.low() - r.top();
                tall.push((n, at, foot, NEAR * c.em()));
            }
        }
        for (column, rows) in filled.iter_mut().enumerate() {
            *rows += usize::from(places.iter().any(|c| c.first == column));
        }
        fields.push(line);
        texts.push(places);
    }
    // The fields of a table stand below each other. Lines of text with wide spaces share no column, or by chance one.
    if filled.iter().filter(|rows| **rows >= 2).count() < 2 {
        return None;
    }
    // A field at the middle of several rows covers them, if its column is
    // empty down to the row which is as far below it as the first is above.
    let merges = tall.into_iter().filter_map(|(row, column, foot, near)| {
        let empty = fields[row + 1..]
            .iter()
            .take_while(|f| f[column].is_empty())
            .count();
        let below = rows[row + 1..][..empty]
            .iter()
            .position(|r| (r.low() - foot).abs() <= near)?;
        Some(Merge {
            row: row + 1,
            column: column + 1,
            rowspan: below + 2,
            colspan: 1,
        })
    });
    let mut merges: Vec<Merge> = merges.collect();
    for (row, column, count) in drawn {
        let mut below = fields.iter().skip(row + 1).take(count - 1);
        if below.len() == count - 1 && below.all(|f| f[column].is_empty()) {
            merges.push(Merge {
                row: row + 1,
                column: column + 1,
                rowspan: count,
                colspan: 1,
            });
        }
    }
    // The places that a field from above reaches down into.
    let below = |m: &Merge| (m.row..m.row + m.rowspan - 1).zip(std::iter::repeat(m.column - 1));
    let held: HashSet<(usize, usize)> = merges.iter().flat_map(below).collect();
    let held = |row: usize, column: usize| held.contains(&(row, column));
    let name = |row: usize, column: usize| fields[row][column].clone();
    let values = first_values(&fields);
    let wide = covers::across(&texts, cols, &held, &name, values, edges);
    // A column holds a text that stands over no other one.
    let mut own = vec![false; cols.len()];
    let covers: HashSet<(usize, usize)> = wide.iter().map(|c| (c.row, c.text)).collect();
    for (row, texts) in texts.iter().enumerate() {
        for (i, t) in texts.iter().enumerate() {
            own[t.first] |= t.first == t.last && !covers.contains(&(row, i));
        }
    }
    for cover in wide {
        // The text stands in the first column that it covers.
        let at = texts[cover.row][cover.text].first;
        fields[cover.row].swap(at, cover.first);
        merges.push(Merge {
            row: cover.row + 1,
            column: cover.first + 1,
            rowspan: 1,
            colspan: cover.last - cover.first + 1,
        });
    }
    Some(without(fields, merges, &own))
}

/// A table without the columns that are not `own` ones. Their texts go into the next column.
fn without(
    fields: Vec<Vec<String>>,
    merges: Vec<Merge>,
    own: &[bool],
) -> (Vec<Vec<String>>, Vec<Merge>) {
    let count = own.iter().filter(|own| **own).count();
    if count == own.len() || count < 2 {
        return (fields, merges);
    }
    let before = |k: usize| own[..k].iter().filter(|own| **own).count();
    let mut out = Vec::with_capacity(fields.len());
    for row in &fields {
        let mut line = vec![String::new(); count];
        for (k, text) in row.iter().enumerate().filter(|(_, text)| !text.is_empty()) {
            let field = &mut line[before(k).min(count - 1)];
            if !field.is_empty() {
                return (fields, merges);
            }
            field.clone_from(text);
        }
        out.push(line);
    }
    let spans = merges.iter().map(|m| {
        let (first, end) = (before(m.column - 1), before(m.column - 1 + m.colspan));
        let first = first.min(count - 1);
        Merge {
            row: m.row,
            column: first + 1,
            rowspan: m.rowspan,
            colspan: end.max(first + 1) - first,
        }
    });
    let spans = spans.filter(|m| m.rowspan > 1 || m.colspan > 1).collect();
    (out, spans)
}

/// The first row with values in most of its fields behind the first one. Without such a row, the
/// one below the first full row.
pub(super) fn first_values(fields: &[Vec<String>]) -> usize {
    let filled = |row: &[String]| row.iter().skip(1).filter(|v| !v.is_empty()).count();
    let values = |row: &Vec<String>| {
        let value = |v: &&String| Shown::of(v) != Shown::Text;
        let count = row.iter().skip(1).filter(|v| !v.is_empty()).filter(value);
        let count = count.count();
        count > 0 && count * 2 >= filled(row)
    };
    // Years above amounts are the names of the columns.
    let period = |row: &Vec<String>| {
        let year = |v: &String| v.is_empty() || matches!(Shown::of(v), Shown::Year | Shown::Date);
        row[0].is_empty() && row.iter().skip(1).all(year)
    };
    let most = fields.iter().map(|row| filled(row)).max().unwrap_or(0);
    let full = || fields.iter().position(|row| filled(row) == most);
    let first = fields.iter().position(|row| values(row) && !period(row));
    first.or_else(|| full().map(|row| row + 1)).unwrap_or(0)
}

/// How far apart two fields of a line stand at least, in ems. A space between two words is narrower.
const FIELDS: f32 = 0.55;

/// Whether two lines of a page have a number apart from the words before it, one below the other, as the
/// rows of a table of values do. Signs alone, as of a currency or a leader, are no words.
pub(super) fn has_values(spans: &[TextSpan]) -> bool {
    let sign = |s: &TextSpan| !s.text.contains(char::is_alphanumeric);
    let mut runs: Vec<&TextSpan> = spans.iter().filter(|s| !sign(s)).collect();
    runs.sort_by(|a, b| b.bbox.y.total_cmp(&a.bbox.y));
    let near = |a: &&TextSpan, b: &&TextSpan| a.bbox.y - b.bbox.y < 0.2 * a.font_size;
    let number = |line: &mut [&TextSpan]| {
        line.sort_by(|a, b| a.bbox.x.total_cmp(&b.bbox.x));
        let mut before: Option<f32> = None;
        line.iter().find_map(|s| {
            let (x0, x1) = (s.bbox.x, s.bbox.x + s.bbox.width);
            let apart = before.is_some_and(|end| x0 - end > FIELDS * s.font_size);
            before = Some(before.map_or(x1, |end| end.max(x1)));
            let first = s.text.chars().find(|c| c.is_alphanumeric());
            (apart && first.is_some_and(char::is_numeric)).then_some((x0, x1))
        })
    };
    let numbers: Vec<(f32, f32)> = runs.chunk_by_mut(near).filter_map(number).collect();
    let below = |w: &[(f32, f32)]| w[0].0 < w[1].1 && w[1].0 < w[0].1;
    numbers.windows(2).any(below)
}

/// Whether some rows begin a table with a row of values, so that nothing names its columns. A label
/// can stand above the first values.
pub(super) fn unnamed(rows: &[Row]) -> bool {
    let first = rows.iter().take(3).position(|r| r.cells.len() > 1);
    let texts = |r: &Row| r.cells.iter().map(cell_text).collect::<Vec<_>>();
    first.is_some_and(|n| {
        let row = texts(&rows[n]);
        let year = |v: &String| matches!(Shown::of(v), Shown::Year | Shown::Date);
        grow::figures(row.iter()) && !row.iter().skip(1).all(year)
    })
}

/// The groups of a page, each header of a table together with its rows.
///
/// A header often has no name for the first column. The label below it then
/// starts left of everything that the header prints, as if the producer had
/// moved on to another part of the page.
pub(super) fn headed(groups: Vec<Group>) -> Vec<Group> {
    let mut out: Vec<Group> = Vec::with_capacity(groups.len());
    // The checks of a page are limited, so that work stays linear.
    let mut checks = 64;
    for g in groups {
        let head = out.last().filter(|head| checks > 0 && above(head, &g));
        // Values of one run are not under one name.
        let parted = head.and_then(|_| runs(&g.rows, Run::Values));
        let body = parted.as_deref().unwrap_or(&g.rows);
        if let Some(head) = head.filter(|head| names(&head.rows[head.rows.len() - 1], body)) {
            checks -= 1;
            // Of several tables in one group, the header is that of the first.
            let first = several::tables(body)[0].end;
            let mut rows: Vec<Row> = head.rows.iter().chain(&body[..first]).cloned().collect();
            // The rows are a table without the header, and still one with it.
            if table(&body[..first]).is_some()
                && table(&rows).is_some_and(|at| at < head.rows.len())
            {
                rows.extend_from_slice(&body[first..]);
                out.pop();
                out.push(Group::of(g.axis, rows));
                continue;
            }
        }
        out.push(g);
    }
    out
}

/// Where the first table of some rows begins.
fn table(rows: &[Row]) -> Option<usize> {
    let rows = settle(rows.to_vec());
    let (from, to) = band(&rows)?;
    let whole = to >= rows.len().min(from + 4);
    (whole && holds(&rows[from..to])).then_some(from)
}

/// Whether some rows are a table with empty space between its columns, where hardly a field stands over
/// two of them, not even in the head.
pub(super) fn holds(rows: &[Row]) -> bool {
    let table = |cols: Vec<Column>| {
        let edges = Edges::of(&[], 0);
        assign(rows, 0, &cols, &edges, |_| String::new()).is_some()
    };
    !listing(rows, true) && corridors(rows).is_some_and(table)
}

/// How many columns some rows have, if they are a table.
pub(super) fn count(rows: &[Row]) -> Option<usize> {
    match grid(rows, 0, &Edges::of(&[], 0), (&[], true), |_| String::new()) {
        Some(Grid::Table(Body::Table(fields, _))) => fields.first().map(Vec::len),
        _ => None,
    }
}

/// How many of the first rows are the caption of a table that is one only without them: the label,
/// "Table 4", with a few words beside it that stand over none of the columns, and the lines that go on
/// with them above the names.
pub(super) fn captioned(rows: &[Row]) -> usize {
    let [label, words] = rows.first().map_or(&[][..], |row| &row.cells[..]) else {
        return 0;
    };
    let label = cell_text(label);
    let end = crate::pdf_caption::table_label(&label);
    if end != Some(label.trim_end().len()) || Shown::of(&cell_text(words)) != Shown::Text {
        return 0;
    }
    let more = rows[1..].iter().take_while(|row| row.cells.len() == 1);
    let lines = 1 + more.count();
    match count(rows).is_none() && count(&rows[lines..]).is_some() {
        true => lines,
        false => 0,
    }
}

/// Whether the last row of a group has several fields and stands just above the group painted next.
fn above(head: &Group, body: &Group) -> bool {
    let (Some(row), Some(next)) = (head.rows.last(), body.rows.first()) else {
        return false;
    };
    let em = row.em().max(next.em());
    let drop = row.low() - next.top();
    head.axis == body.axis && row.cells.len() > 1 && (0.45 * em..4.5 * em).contains(&drop)
}

/// Whether a row names the columns of the rows below: each of its fields stands over a column of
/// its own, none of them over the first one.
fn names(row: &Row, body: &[Row]) -> bool {
    // The nearest rows show the columns, so that work stays linear.
    let Some(columns) = columns(&body[..body.len().min(40)]) else {
        return false;
    };
    let mut free = 1;
    row.cells.iter().all(|c| {
        let at = (free..columns.len()).find(|&k| overlap(c, &columns[k]) > 0.);
        let left = overlap(c, &columns[0]) > 0.;
        free = at.map_or(columns.len(), |at| at + 1);
        at.is_some() && !left
    })
}

/// Rows of two fields, if they are nearly all the rows with several.
fn pairs<'a, 'b>(rows: &'b [Row<'a>]) -> Option<Vec<&'b Row<'a>>> {
    let multi: Vec<&Row> = rows.iter().filter(|r| r.cells.len() >= 2).collect();
    let two = multi.iter().filter(|r| r.cells.len() == 2).count();
    (two * 10 >= multi.len() * 8).then_some(multi)
}

/// Whether rows are items with a sign or a number before each. A year with an amount is none. The articles
/// of a law are items as well, and so are the clauses of a contract, if `counts` says so.
pub(super) fn marked(rows: &[Row], counts: bool) -> bool {
    let text = |r: &Row, k: usize| cell_text(&r.cells[k]);
    let year = |r: &Row| Shown::of(&text(r, 0)) == Shown::Year && amount(&text(r, 1));
    let article = |r: &Row| law(&text(r, 0)).is_some_and(|part| part.0 == ARTICLE);
    let part = |r: &Row| article(r) && !amount(&text(r, 1));
    let item = |r: &&&Row| enumerator(&text(r, 0)) && !year(r) || part(r);
    // The clauses of a contract say something: at least half of them are sentences. Numbers and names alone
    // are contents or a list of papers, and a row with more fields is one of a table.
    let clauses = |rows: &[&Row]| {
        let said = |r: &&&Row| {
            let text = text(r, 1);
            let end = text.trim_end_matches(['"', '”', '’', ')', '*', ' ']);
            end.ends_with(['.', ';', ':', ',', '?', '!'])
        };
        let two = rows.iter().all(|r| r.cells.len() == 2);
        if !counts || !two || rows.iter().filter(said).count() * 2 < rows.len() {
            return 0;
        }
        let words = |r: &&&Row| !amount(&text(r, 1));
        let numbers = rows
            .iter()
            .filter(words)
            .filter_map(|r| clause(&text(r, 0)));
        counted(&numbers.collect::<Vec<_>>())
    };
    pairs(rows).is_some_and(|rows| {
        let items = rows.iter().filter(item).count() + clauses(&rows);
        items * 10 >= rows.len() * 8
    })
}

/// How many numbers of several parts count on from the one before or to the one behind, as those of
/// clauses do. Decimals in a column do not.
fn counted(numbers: &[Vec<u16>]) -> usize {
    let next: Vec<bool> = numbers
        .windows(2)
        .map(|n| counts_on(&n[0], &n[1]))
        .collect();
    let beside = |n: usize| next.get(n) == Some(&true) || n > 0 && next[n - 1];
    (0..numbers.len())
        .filter(|&n| numbers[n].len() > 1 && beside(n))
        .count()
}

// Numbered or bulleted items, and labels beside paragraphs, are prose.
fn listing(rows: &[Row], clauses: bool) -> bool {
    let long = |r: &&&Row| r.cells.iter().any(|c| c.length() > 240);
    marked(rows, clauses)
        || pairs(rows).is_some_and(|r| r.iter().filter(long).count() * 2 >= r.len())
}

/// Whether an upright rule stands between the first two texts of most rows. Numbers and words are
/// two columns there and no list.
fn ruled(rows: &[Row], walls: &[f32]) -> bool {
    let left = |x: f32| walls.partition_point(|wall| *wall < x);
    let several: Vec<&Row> = rows.iter().filter(|r| r.cells.len() > 1).collect();
    let own = |r: &&&Row| left(r.cells[0].x1) < left(r.cells[1].x0);
    several.iter().filter(own).count() * 2 > several.len()
}

fn relation(c: char) -> bool {
    "=≠≤≥≪≫≡≈∼≃≅∝∈⊂⊆→↦⇒⇔".contains(c)
}

/// Whether a row is a line of a formula: its number stands at the end, "x = y (2.1)", or an accent has
/// a field of its own. A row with another amount is none: "x ≥ 5 | 1.2 | (0.3)".
fn formula(row: &Row) -> bool {
    let texts: Vec<String> = row.cells.iter().map(cell_text).collect();
    let Some((last, others)) = texts.split_last().filter(|(_, others)| !others.is_empty()) else {
        return false;
    };
    let numbered = NUMBER.find(last).is_some_and(|m| {
        let before = last[..m.start()].trim_end();
        let amount = |t: &String| matches!(Shown::of(t), Shown::Number | Shown::Year);
        (before.contains(relation) || others.iter().any(|t| t.contains(relation)))
            && !before.ends_with(|c: char| c.is_numeric() || c == '%')
            && !others.iter().any(amount)
    });
    let accent = |t: &String| !t.is_empty() && t.chars().all(|c| "ˆ˜¯ˇ˙¨".contains(c));
    numbered || texts.iter().any(accent)
}

/// Whether a field ends with the sign of an integral, as "= ∫" and "(∫∫" do. What is integrated follows
/// the sign always, so the text goes on in the next field. The sign alone, or behind a word, can be the
/// name of a column.
fn open_integral(c: &Cell) -> bool {
    let last = c.lines.last().and_then(|l| l.bits.last());
    last.is_some_and(|b| b.text.trim_end().ends_with('∫')) && {
        let text = cell_text(c);
        let before = text.trim_end_matches(|c: char| c == '∫' || c.is_whitespace());
        before.ends_with(|c: char| !c.is_alphabetic())
    }
}

/// Whether the rows are the lines of an equation, whose signs stand below each other as columns do: a
/// sum, a product or an integral follows an "=", or an integral ends a field that is not the last one.
/// The sign alone can name a column of sums.
fn sums(rows: &[Row]) -> bool {
    let open = |r: &Row| {
        let before = r.cells.split_last().map(|(_, before)| before);
        before.is_some_and(|before| before.iter().any(open_integral))
    };
    rows.iter().any(|r| {
        let bits = r.cells.iter().flat_map(|c| &c.lines).flat_map(|l| &l.bits);
        let mut equals = false;
        let named = bits.flat_map(|b| b.text.chars()).any(|c| {
            equals |= matches!(c, '=' | '≤' | '≥' | '≈' | '≡');
            equals && matches!(c, '∑' | '∏' | '∫')
        });
        named || open(r)
    })
}

/// Whether every row has a sign of relation and one the number of a formula.
pub(super) fn equation(rows: &[Row]) -> bool {
    let related = |r: &Row| r.cells.iter().any(|c| cell_text(c).contains(relation));
    let mut lines = rows.iter().filter(|r| r.cells.len() >= 2);
    lines.all(related) && rows.iter().any(formula)
}

/// The last line of the last one of several fields, where it is text.
fn ending<'a, 'b>(row: &'b Row<'a>) -> Option<&'b Piece<'a>> {
    let [_, .., last] = &row.cells[..] else {
        return None;
    };
    let letters = |l: &&Piece| {
        let texts = l.bits.iter().flat_map(|b| b.text.chars());
        texts.filter(|c| c.is_alphabetic()).nth(LONG - 1).is_some()
    };
    last.lines.last().filter(letters)
}

/// The characters in a line of a paragraph that shows the right edge of its column by itself.
const LINE: usize = 24;

/// Whether the texts of many rows go on below the first field, as those of paragraphs with a number or a
/// name in front do. In a table a text goes on in its own column. A line that begins with a capital says
/// less than one in small letters: it can be the title of the rows below. The number or the name is short.
/// Two columns of prose have a line of text on each side, and where its blanks are stretched, a row of
/// theirs is one field over both.
fn paragraphs(rows: &[Row]) -> bool {
    let right = rows
        .iter()
        .filter_map(ending)
        .map(|l| l.x1)
        .fold(f32::MIN, f32::max);
    let (mut small, mut all) = (0, 0);
    for w in rows.windows(2) {
        let ([first, second, ..], [next]) = (&w[0].cells[..], &w[1].cells[..]) else {
            continue;
        };
        if next.x0 >= first.x0 + first.em() || next.x1 <= second.x0 + second.em() {
            continue;
        }
        let long = |l: &Piece| l.text().trim().chars().nth(LINE - 1).is_some();
        if first.lines.iter().any(long) || 2. * (first.x1 - first.x0) > second.x1 - second.x0 {
            continue;
        }
        let Some(last) = ending(&w[0]) else {
            continue;
        };
        let (below, line) = (&next.lines[0], last.text());
        let line = line.trim();
        let open = line.ends_with(|c: char| c.is_alphabetic() || c == ',');
        let on = runs_on(last, below, right);
        let full = open && line.chars().nth(LINE - 1).is_some() && wraps(last, below, right);
        small += usize::from(on);
        all += usize::from(on || full);
    }
    let many = rows.iter().filter(|r| r.cells.len() > 1).count();
    small >= 2 && small * 3 >= many || all >= 3 && all * 2 >= many
}

/// The items of a list among rows that are no table for it. Each has its sign or number in a field of
/// its own, or stands below a sentence in the field of the sentence.
pub(super) fn items(rows: &[Row]) -> usize {
    if !listing(rows, true) {
        return 0;
    }
    let named = |text: String| enumerator(&text) || clause(&text).is_some();
    let own = |r: &&Row| r.cells.len() >= 2 && named(cell_text(&r.cells[0]));
    let below = |l: &&Piece| match &l.bits[..] {
        [sign, text, ..] => text.x0 - sign.x1 > 0.4 * l.em && enumerator(sign.text.trim()),
        _ => false,
    };
    let lines = rows.iter().flat_map(|r| &r.cells).flat_map(|c| &c.lines);
    rows.iter().filter(own).count() + lines.filter(below).count()
}

// Dotted leaders tie a page number to its title.
pub(super) fn leader(r: &Row) -> bool {
    r.cells.iter().any(grow::leads) && !grow::accounts(r)
}

/// The rows from `start` to `end` without a numbered title above the table and the notes below it.
/// Their words begin beside the columns of the table, as those of its own numbered rows do not.
fn unnumbered(rows: &[Row], start: usize, end: usize) -> (usize, usize) {
    let all = (start, end + 1);
    let second = |r: &Row| r.cells.get(1).map(|c| c.x0);
    let plain = rows[start..=end].iter().filter(|r| !numbered(r));
    let mut columns: Vec<f32> = plain.filter_map(second).collect();
    columns.sort_by(f32::total_cmp);
    let own = |j: &usize| {
        let near = 0.3 * rows[*j].em();
        second(&rows[*j]).is_some_and(|x| {
            let at = columns.partition_point(|c| *c < x - near);
            !numbered(&rows[*j]) || columns.get(at).is_some_and(|c| *c < x + near)
        })
    };
    let Some(first) = (start..=end).find(own) else {
        return all;
    };
    let last = (first..=end).rfind(own).unwrap_or(first);
    let less = (first, last) != (start, end) && first < last;
    if less && !listing(&rows[start..=end], true) {
        (first, last + 1)
    } else {
        all
    }
}

/// Whether a row with a letter under an accent of formulas ("K̃") is the first line of a paragraph: the
/// text of its last field goes on in the line below, which begins with a small letter at the left of the
/// row and is as wide. The second line of a field stands below that field.
fn text_goes_on(row: &Row, line: &Cell) -> bool {
    let (Some(first), Some(last), em) = (row.cells.first(), row.cells.last(), row.em()) else {
        return false;
    };
    let accent = |c: char| "\u{302}\u{303}\u{304}\u{307}\u{20d7}".contains(c);
    let word = |w: &&str| w.len() > 1 && w.chars().all(char::is_alphabetic);
    line.x0 <= first.x0 + em
        && line.x1 >= last.x1 - em
        && cell_text(line).starts_with(char::is_lowercase)
        && cell_text(last)
            .split_whitespace()
            .rev()
            .take_while(word)
            .count()
            >= 2
        && row.cells.iter().any(|c| cell_text(c).contains(accent))
}

/// The first run of rows with several fields. A few lines in between, such
/// as the label of a section, belong to it, but a caption begins another
/// table.
pub(super) fn band(rows: &[Row]) -> Option<(usize, usize)> {
    let solid = |r: &Row| r.cells.len() >= 2 && !leader(r);
    // A running header or footer stands apart from the rows. The usual gap
    // is taken from the next rows only, so that work stays linear.
    let gap = |j: usize| Band::of(&rows[j - 1..j]).low - rows[j].top();
    let mut sorted: Vec<f32> = (1..rows.len().min(401))
        .map(gap)
        .filter(|g| *g > 0.)
        .collect();
    sorted.sort_by(f32::total_cmp);
    let usual = sorted.get(sorted.len() / 2).copied().unwrap_or(0.);
    let narrow = sorted.get(sorted.len() / 4).copied().unwrap_or(0.);
    let apart = |j: usize| gap(j) > (4. * rows[j - 1].em()).max(2. * usual);
    // A caption stands apart from the table above it. A sentence can begin
    // with "Table 1 shows", and an entry in a list of tables stands as close
    // to the others as they stand to each other.
    let caption = |j: usize| {
        let text = cell_text(&rows[j].cells[0]);
        let goes_on = |end: usize| text[end..].trim_start().starts_with(char::is_lowercase);
        gap(j) > 1.5 * narrow
            && super::continuation::label(&text).is_some_and(|label| !goes_on(label[0].len()))
    };
    let mut from = 0;
    while let Some(n) = rows[from..].iter().position(solid) {
        let start = from + n;
        let (mut end, mut count) = (start, 1);
        // The sums without a label since the start and since the last row. Each belongs to the row above.
        let (mut sums, mut own) = (0, 0);
        for (j, row) in rows.iter().enumerate().skip(start + 1) {
            let solid = solid(row);
            own += usize::from(adds(&rows[j - 1], row));
            // A line below a formula with its number is the text that goes on.
            let goes_on = || end + 1 == j && text_goes_on(&rows[end], &row.cells[0]);
            let text =
                || row.cells[0].length() > 90 || caption(j) || formula(&rows[end]) || goes_on();
            if j - end - own > 4 || !solid && text() || apart(j) {
                break;
            }
            if solid {
                end = j;
                count += 1;
                sums += std::mem::take(&mut own);
            }
        }
        if count >= 2 && count * 5 >= (end + 1 - start - sums) * 2 {
            let (from, mut to) = unnumbered(rows, start, end);
            // The sums below the last amount, which often have no label. The number of the page can end
            // there too, further down.
            let pitch = gap(end);
            let own = |j: usize| {
                let sum = rows.get(j).filter(|row| over(&rows[j - 1], row).is_some());
                sum.is_some_and(|row| {
                    let text = cell_text(&row.cells[0]);
                    let page = text.len() <= 4 && text.bytes().all(|b| b.is_ascii_digit());
                    gap(j) < if page { 1.3 } else { 2. } * pitch
                })
            };
            while to > end && own(to) {
                to += 1;
            }
            return Some((from, to));
        }
        from = end + 1;
    }
    None
}

/// Whether the first or the last of some rows stands apart from the others,
/// as a running header or footer does: by more than two lines, and clearly
/// more than the narrower gaps between the others. Only the nearest rows
/// count, so that work stays linear.
pub(super) fn apart(rows: &[Row], first: bool) -> bool {
    let rows = if first {
        &rows[..rows.len().min(400)]
    } else {
        &rows[rows.len().saturating_sub(400)..]
    };
    let n = rows.len();
    if n < 3 {
        return false;
    }
    let gap = |j: usize| Band::of(&rows[j - 1..j]).low - rows[j].top();
    let (edge, others, em) = if first {
        (gap(1), 2..n, rows[0].em().max(rows[1].em()))
    } else {
        (gap(n - 1), 1..n - 1, rows[n - 1].em().max(rows[n - 2].em()))
    };
    let mut usual: Vec<f32> = others.map(gap).filter(|g| *g > 0.).collect();
    usual.sort_by(f32::total_cmp);
    usual
        .get(usual.len() / 4)
        .is_some_and(|q| edge > 2. * em && edge > 1.4 * q)
}

/// Whether each field of a row lies within a column of other rows.
pub(super) fn shares(row: &Row, others: &[Row]) -> bool {
    let em = row.em();
    columns(others).is_some_and(|cols| {
        row.cells.iter().all(|c| {
            cols.iter()
                .any(|k| c.x0 >= k.x0 - 0.5 * em && c.x1 <= k.x1 + 0.5 * em)
        })
    })
}

/// The last row which a field at the middle of several rows covers is as far
/// below it as the first one is above. Its column is empty up to there. The
/// page can end before that row. The rest of the first row can be painted
/// between the field and the next row, which begins at the left of the field.
pub(super) fn covers<'a: 'b, 'b>(
    first: &Band,
    field: &Band,
    below: impl Iterator<Item = &'b Row<'a>>,
) -> bool {
    let em = first.em.max(field.em);
    let foot = 2. * field.middle() - first.top;
    if first.top - field.top < 0.4 * em {
        return false;
    }
    let (mut last, mut pitch, mut rest) = (first.top, 0f32, false);
    for l in below
        .take(200)
        .flat_map(|r| &r.cells)
        .flat_map(|c| &c.lines)
    {
        if l.y > first.top - 0.4 * em {
            if l.y < first.top + 0.4 * em && l.x0 >= field.x1 {
                rest = true;
                continue;
            }
            break;
        }
        if rest && l.x0 >= field.x1 {
            return false;
        }
        rest = false;
        if l.y < foot - NEAR * em {
            return pitch > 0. && last - l.y > 1.4 * pitch;
        }
        if l.x0 < field.x1 && field.x0 < l.x1 {
            return false;
        }
        if l.y < foot + NEAR * em {
            return true;
        }
        if l.y < last {
            pitch = pitch.max(last - l.y);
            last = l.y;
        }
    }
    pitch > 0. && last - foot < 1.4 * pitch
}

/// Puts each sign of a currency into the field of its amount. A sheet of accounts sets the signs to
/// the left edge of a column and the numbers to the right edge, and no reader sees two columns.
fn priced(row: &mut Row) {
    let sign = |c: &Cell| match &c.lines[..] {
        [line] => matches!(&line.bits[..], [bit] if bit.text.len() < 8 && is_currency(bit.text)),
        _ => false,
    };
    let amount = |c: Option<&Cell>| c.is_some_and(|c| Shown::of(&cell_text(c)) != Shown::Text);
    let signs = || (0..row.cells.len()).filter(|&i| sign(&row.cells[i]));
    if signs().next().is_none() {
        return;
    }
    // All signs of a row stand on the same side of their amounts.
    let before = signs().all(|i| amount(row.cells.get(i + 1)));
    let behind = |i: usize| i.checked_sub(1).and_then(|i| row.cells.get(i));
    if !before && !signs().all(|i| amount(behind(i))) {
        return;
    }
    let mut cells = Vec::with_capacity(row.cells.len());
    let mut rest = std::mem::take(&mut row.cells).into_iter().peekable();
    while let Some(c) = rest.next() {
        let first = &c.lines[0];
        let joins = |next: &Cell| {
            let level = (first.y - next.lines[0].y).abs() < 0.25 * first.em.max(next.em());
            level && c.lines.len() == 1 && sign(if before { &c } else { next })
        };
        let Some(next) = rest.next_if(joins) else {
            cells.push(c);
            continue;
        };
        let bits = first.bits.iter().chain(&next.lines[0].bits).cloned();
        let mut lines = vec![first.with(bits.collect())];
        lines.extend(next.lines.into_iter().skip(1));
        cells.push(Cell::of(lines));
    }
    row.cells = cells;
}

/// Makes the amounts that share a field fields of their own, where signs of a currency stand between them.
fn shared_out(row: &mut Row) {
    let first = |c: &Cell| signed(c.lines[0].bits[0].text);
    let before = row.cells.iter().any(first) && !row.cells.last().is_some_and(signs_last);
    for i in (0..row.cells.len()).rev() {
        if let Some(parts) = amounts(&row.cells[i], before) {
            row.cells.splice(i..=i, parts);
        }
    }
}

/// Whether a field of one line ends with the sign of a currency.
fn signs_last(c: &Cell) -> bool {
    let [line] = &c.lines[..] else {
        return false;
    };
    let last = |b: &Bit| b.text.trim_end().chars().next_back();
    let last = line.bits.last().and_then(last);
    last.is_some_and(|c| is_currency(c.encode_utf8(&mut [0; 4])))
}

fn signed(text: &str) -> bool {
    let first = text.trim_start().chars().next();
    first.is_some_and(|c| is_currency(c.encode_utf8(&mut [0; 4])))
}

/// Whether a text is one amount, with or without the sign of a currency. A dash behind a number
/// begins a range.
pub(super) fn amount(text: &str) -> bool {
    let sign = |c: char| c == ' ' || is_currency(c.encode_utf8(&mut [0; 4]));
    let text = text.trim_matches(sign);
    match Shown::of(text) {
        Shown::Nothing => true,
        Shown::Text => false,
        _ => !text.ends_with(['-', '–', '—']),
    }
}

/// The words of a line, each sign of a currency that is painted right behind an amount cut from it.
/// A line that is longer than any row of amounts stays as it is.
fn tokens<'a>(line: &Piece<'a>) -> Option<Vec<Bit<'a>>> {
    if line.bits.iter().map(|b| b.text.len()).sum::<usize>() > MAX_LINE {
        return None;
    }
    let sign = |text: &str| {
        let money = |&(at, c): &(usize, char)| {
            // A short dash right before the sign says that the amount is a negative one.
            let value = |c: char| c.is_ascii_digit() || matches!(c, ')' | '%' | '—');
            is_currency(c.encode_utf8(&mut [0; 4])) && text[..at].trim_end().ends_with(value)
        };
        text.char_indices().find(money).map(|(at, _)| at)
    };
    let mut out = Vec::new();
    for bit in line.words()?.into_iter().flat_map(|word| word.bits) {
        let mut rest = line.with(vec![bit]);
        while let Some((left, right)) = sign(rest.bits[0].text).and_then(|at| rest.parted(0, at)) {
            out.extend(left.bits);
            rest = right;
        }
        out.extend(rest.bits);
    }
    Some(out)
}

/// The amounts of a field in which each one has the sign of a currency before it, as fields of
/// their own. That of the first one can stand in the field before, if the row has its signs `before`
/// the amounts. A sign at the end stays with the last one.
fn amounts<'a>(c: &Cell<'a>, before: bool) -> Option<Vec<Cell<'a>>> {
    let [line] = &c.lines[..] else {
        return None;
    };
    let money = |c: char| {
        let sign = c == '$' || !c.is_ascii();
        sign && is_currency(c.encode_utf8(&mut [0; 4]))
    };
    let some = || line.bits.iter().any(|b| b.text.contains(money));
    if !before && !line.bits.first().is_some_and(|b| signed(b.text)) || !some() {
        return None;
    }
    let bits = tokens(line)?;
    let mut parts: Vec<Vec<_>> = Vec::new();
    let last = bits.len() - 1;
    for (i, b) in bits.into_iter().enumerate() {
        match parts.last_mut() {
            Some(part) if !signed(b.text) || i == last && is_currency(b.text) => part.push(b),
            _ => parts.push(vec![b]),
        }
    }
    let parts: Vec<_> = parts.into_iter().map(|bits| line.with(bits)).collect();
    (parts.len() > 1 && parts.iter().all(|part| amount(&part.text())))
        .then(|| parts.into_iter().map(|part| Cell::of(vec![part])).collect())
}

/// Puts the sign of a currency from the end of one amount before the next one, if it is that one's
/// and stands closer to the wrong number: the first amount has a sign of its own or is a
/// percentage, or signs before the amounts of other rows stand at the same place.
fn handed(rows: &mut [Row]) {
    let sign = signs_last;
    let behind = |r: &Row| r.cells.iter().rev().skip(1).any(sign);
    if !rows.iter().any(behind) {
        return;
    }
    let mut starts: Vec<f32> = (rows.iter().flat_map(|r| &r.cells))
        .filter(|c| c.lines[0].bits.first().is_some_and(|b| signed(b.text)))
        .map(|c| c.x0)
        .collect();
    starts.sort_by(f32::total_cmp);
    for row in rows.iter_mut().filter(|r| behind(r)) {
        let mut i = 0;
        while i + 1 < row.cells.len() {
            i += 1;
            let (c, next) = (&row.cells[i - 1], &row.cells[i]);
            if !sign(c) || (c.lines[0].y - next.lines[0].y).abs() > 0.25 * c.em() {
                continue;
            }
            let Some(mut bits) = tokens(&c.lines[0]) else {
                continue;
            };
            let Some(last) = bits.pop_if(|b| is_currency(b.text)) else {
                continue;
            };
            if bits.is_empty() {
                continue;
            }
            let own = c.lines[0].with(bits);
            let (text, value) = (own.text(), cell_text(next));
            let from = starts.partition_point(|x| last.x0 - x > EVEN * c.em());
            let place = starts
                .get(from)
                .is_some_and(|x| x - last.x0 < EVEN * c.em());
            let whole = text.trim_end().ends_with('%') || amount(&text) && (signed(&text) || place);
            if !whole || signed(&value) {
                continue;
            }
            let mut lines = next.lines.clone();
            let first = std::iter::once(last).chain(lines[0].bits.iter().cloned());
            lines[0] = lines[0].with(first.collect());
            // The sign stands at the end of the column before.
            let (left, x0) = (c.x0, next.x0);
            let next = Cell::of(lines);
            let mut parts = match amounts(&next, true) {
                Some(parts) => parts,
                None if amount(&value) => vec![next],
                None => continue,
            };
            parts[0].x0 = x0;
            row.cells.splice(i..=i, parts);
            row.cells[i - 1] = Cell {
                x0: left,
                ..Cell::of(vec![own])
            };
        }
    }
}

/// Whether two fields are amounts that end at the same place, as those of one column do. The bracket
/// behind a negative one can stand further right.
fn below(a: &Piece, b: &Piece) -> bool {
    let written = |p: &Piece| {
        let text = p.text();
        amount(&text) && text.contains(|c: char| c.is_ascii_digit())
    };
    (a.x1 - b.x1).abs() < 0.5 * a.em.max(b.em) && written(a) && written(b)
}

/// The rows, each sum below them a row of its own. A sum without a label is painted right after the
/// amount above it and looks like the second line of its field, but it stands as far below as the
/// rows from each other. Amounts with nothing but a sign before them are a column of their own.
fn summed(rows: Vec<Row>) -> Vec<Row> {
    let mut out: Vec<Row> = Vec::with_capacity(rows.len());
    for mut row in rows {
        let near = 0.25 * row.em();
        let pitch = out.last().map(|above| above.low() - row.top());
        let (last, others) = (row.cells.pop(), &row.cells);
        let Some(mut c) = last else {
            continue;
        };
        let level = others.iter().map(Cell::low).fold(f32::MAX, f32::min);
        let apart = |w: &[Piece]| {
            let pitch = pitch.filter(|p| *p > 0.).unwrap_or(1.3 * w[0].em);
            below(&w[0], &w[1]) && w[0].y - w[1].y > 0.95 * pitch
        };
        let named = |c: &Cell| cell_text(c).contains(char::is_alphanumeric);
        let sums = c.lines.len() > 1
            && (level - c.lines[0].y).abs() < near
            && others.iter().any(named)
            && c.lines.windows(2).all(apart);
        let more = if sums { c.lines.split_off(1) } else { vec![] };
        row.cells.push(if more.is_empty() {
            c
        } else {
            Cell::of(c.lines)
        });
        out.push(row);
        let own = |line| Row {
            cells: vec![Cell::of(vec![line])],
        };
        out.extend(more.into_iter().map(own));
    }
    out
}

/// A label can wrap before the rest of its row is painted. The other fields
/// then start beside an earlier line of the label, or beside its centre.
pub(super) fn settle<'a>(mut rows: Vec<Row<'a>>) -> Vec<Row<'a>> {
    rows.iter_mut().for_each(grow::cut);
    rows.iter_mut().for_each(shared_out);
    rows.iter_mut().for_each(priced);
    handed(&mut rows);
    let rows = summed(rows);
    let mut out: Vec<Row> = Vec::with_capacity(rows.len());
    let mut rows = rows.into_iter();
    while let Some(mut r) = rows.next() {
        if r.cells.len() > 1 {
            let em = r.cells[0].em();
            let top = r.cells[1..].iter().map(Cell::top).fold(f32::MIN, f32::max);
            let low = r.cells[1..].iter().map(Cell::low).fold(f32::MAX, f32::min);
            // A centred label has as many lines above its fields as below.
            let below = |c: &Cell| c.lines.iter().filter(|l| l.y < low - 0.3 * em).count();
            let mut spare = below(&r.cells[0]);
            while let Some(prev) = out.last() {
                let first = &r.cells[0];
                let c = &prev.cells[0];
                let drop = c.low() - first.top();
                if prev.cells.len() > 1
                    || !(0.45 * em..2.6 * em).contains(&drop)
                    || (c.em() - em).abs() > 0.1 * em
                    || c.x1.min(first.x1) < c.x0.max(first.x0)
                    || c.x1 > r.cells[1].x0 - 0.3 * em
                {
                    break;
                }
                if c.low() > top + 0.3 * em {
                    if spare == 0 {
                        break;
                    }
                    spare -= 1;
                }
                spare += below(c);
                let mut lines = out.pop().unwrap().cells.remove(0).lines;
                lines.append(&mut r.cells[0].lines);
                r.cells[0] = Cell::of(lines);
            }
        } else if let Some(prev) = out.last_mut()
            && prev.cells.len() > 1
            && over(prev, &r).is_none()
        {
            let (row, field) = (Band::of(std::slice::from_ref(prev)), Band::of(&[r.clone()]));
            if field.right_of(&row) && covers(&row, &field, rows.as_slice().iter()) {
                prev.cells.append(&mut r.cells);
                continue;
            }
        }
        out.push(r);
    }
    out
}

/// A grid can have rules around its header and its body only. One ruled row
/// then holds many painted rows. The lines of a wrapped field are different:
/// they are painted one after another, and end where the next word does not
/// fit.
pub(crate) fn records(fields: &[Vec<Piece>], rules: &[f32]) -> Option<Vec<Vec<String>>> {
    if fields.len() > 200 {
        return None;
    }
    let mut all: Vec<(usize, &Piece)> = Vec::new();
    for (column, lines) in fields.iter().enumerate() {
        all.extend(lines.iter().map(|l| (column, l)));
    }
    all.sort_by(|a, b| b.1.y.total_cmp(&a.1.y).then(a.0.cmp(&b.0)));
    let level =
        |a: &(usize, &Piece), b: &(usize, &Piece)| a.1.y - b.1.y < 0.35 * a.1.em.max(b.1.em);
    let lines: Vec<&[(usize, &Piece)]> = all.chunk_by(level).collect();
    if lines.iter().filter(|l| l[0].0 != l[l.len() - 1].0).count() < 3 {
        return None;
    }
    let first = |l: &[(usize, &Piece)]| l.iter().map(|p| p.1.painted().0).min();
    let last = |l: &[(usize, &Piece)]| l.iter().map(|p| p.1.painted().1).max();
    // The next word of a field would have fitted on the line before it.
    let ended = |a: &[(usize, &Piece)], b: &[(usize, &Piece)]| {
        let mut narrow = vec![f32::MAX; fields.len()];
        for (i, p) in a {
            narrow[*i] = narrow[*i].min(p.x1 - p.x0);
        }
        b.iter().any(|(i, q)| {
            let word = q.bits[0].text.split_whitespace().next().unwrap_or("");
            let width = narrow[*i] + 0.5 * q.em * word.chars().count() as f32;
            rules[i + 1] - rules[*i] - width > 1.5 * q.em
        })
    };
    let (mut apart, mut ends) = (0, 0);
    for w in lines.windows(2) {
        apart += usize::from(last(w[0]) < first(w[1]));
        ends += usize::from(ended(w[0], w[1]));
    }
    let pairs = lines.len() - 1;
    if apart * 10 < pairs * 9 || ends * 3 < pairs * 2 {
        return None;
    }
    let rows = lines.iter().map(|l| Row {
        cells: l
            .chunk_by(|a, b| a.0 == b.0)
            .map(|c| Cell::of(c.iter().map(|(_, p)| (*p).clone()).collect()))
            .collect(),
    });
    let place = |c: &Cell| {
        let x = (c.x0 + c.x1) * 0.5;
        let at = rules.partition_point(|r| *r <= x);
        at.saturating_sub(1).min(fields.len() - 1)
    };
    let rows = settle(rows.collect());
    Some(
        rows.iter()
            .map(|r| {
                let mut out = vec![String::new(); fields.len()];
                for c in &r.cells {
                    let field = &mut out[place(c)];
                    if !field.is_empty() {
                        field.push(' ');
                    }
                    field.push_str(&cell_text(c));
                }
                out
            })
            .collect(),
    )
}

/// Some producers paint a table one column at a time. Its fields then form
/// stacks of short lines beside each other. With `values`, one of the stacks
/// has to hold figures: most of its lines have no more letters than digits.
pub(super) fn stacked(groups: &[Group], values: bool) -> bool {
    let figures = |g: &Group| {
        let count = |t: &str, of: fn(char) -> bool| t.chars().filter(|c| of(*c)).count();
        let text = |r: &Row| r.cells.iter().map(cell_text).collect::<String>();
        let texts = g.rows.iter().map(text);
        let value = |t: &String| count(t, char::is_alphabetic) <= count(t, char::is_numeric);
        texts.filter(value).count() * 2 > g.rows.len()
    };
    let stack = |g: &Group| {
        let single = g.rows.iter().filter(|r| r.cells.len() == 1).count();
        let size: usize = g.rows.iter().map(|r| r.cells[0].length()).sum();
        g.rows.len() >= 3 && single * 5 >= g.rows.len() * 4 && size < 24 * g.rows.len()
    };
    groups.windows(2).any(|w| {
        let (a, b) = (&w[0], &w[1]);
        if !stack(a) || !stack(b) || !(b.x0 > a.x1 || b.x1 < a.x0) || a.axis != b.axis {
            return false;
        }
        let (mut i, mut j, mut shared) = (0, 0, 0);
        while i < a.rows.len() && j < b.rows.len() {
            let d = a.rows[i].top() - b.rows[j].top();
            if d.abs() < 0.25 * a.rows[i].em() {
                shared += 1;
                i += 1;
                j += 1;
            } else if d > 0. {
                i += 1;
            } else {
                j += 1;
            }
        }
        shared >= 3
            && shared * 10 >= a.rows.len().min(b.rows.len()) * 6
            && (!values || figures(a) || figures(b))
    })
}

#[cfg(test)]
mod tests {
    use super::super::compose::tests::parts;
    use super::*;

    /// The rows of the first table of a page, whose lines stand 14 points apart. A letter is 5
    /// points wide.
    fn table(lines: &[&[(&str, f32)]]) -> Vec<String> {
        let mut texts = Vec::new();
        for (i, line) in lines.iter().enumerate() {
            let y = 700. - 14. * i as f32;
            texts.extend(line.iter().map(|(t, x)| (*t, *x, y)));
        }
        let tables = parts(&texts, &[])
            .into_iter()
            .find_map(|part| match part.body {
                Body::Table(rows, _) => Some(rows),
                _ => None,
            });
        let rows = tables.unwrap_or_default();
        rows.iter().map(|row| row.join("|")).collect()
    }

    /// A field can have no line at all. Its row is none of a chart then.
    #[test]
    fn a_field_without_a_line_is_no_figure_of_a_chart() {
        let field = || Cell::of(vec![]);
        let row = || Row {
            cells: vec![field(), field()],
        };
        assert!(bars(&[]).is_none());
        assert!(bars(&[row(), row(), row()]).is_none());
    }

    /// The lines of a small table, and its rows.
    const SHOP: [&[(&str, f32)]; 4] = [
        &[("Shop", 72.), ("2017", 300.), ("2016", 400.)],
        &[("Net sales", 72.), ("15,191", 290.), ("13,981", 390.)],
        &[("Cost of sales", 72.), ("12,741", 290.), ("11,654", 390.)],
        &[("Gross profit", 72.), ("2,449", 295.), ("2,327", 395.)],
    ];
    const SHOPS: [&str; 4] = [
        "Shop|2017|2016",
        "Net sales|15,191|13,981",
        "Cost of sales|12,741|11,654",
        "Gross profit|2,449|2,327",
    ];

    #[test]
    fn the_words_beside_the_label_of_a_table_are_none_of_its_columns() {
        let label: &[(&str, f32)] = &[("Table 4", 72.), ("(continued)", 125.)];
        assert_eq!(table(&[&[label][..], &SHOP].concat()), SHOPS);
        // The title goes on in the line below.
        let more: &[(&str, f32)] = &[("of the two shops in the north", 125.)];
        assert_eq!(table(&[&[label, more][..], &SHOP].concat()), SHOPS);
    }

    #[test]
    fn a_short_sentence_right_below_the_last_row_is_a_note() {
        // It reaches the second column.
        let note: &[(&str, f32)] = &[(
            "The sums are those of the whole year and of both shops.",
            72.,
        )];
        assert_eq!(table(&[&SHOP[..], &[note]].concat()), SHOPS);
    }

    #[test]
    fn a_sum_without_a_label_counts_with_the_row_above_it() {
        let terms: [&[(&str, f32)]; 9] = [
            &[("DFT", 40.), ("111 Drawing", 75.), ("4", 267.), ("2", 340.)],
            &[("DFT", 40.), ("151 Plans", 75.), ("5", 267.), ("3", 340.)],
            &[("5", 340.)],
            &[("Second term", 40.)],
            &[("EGR 110 Work for all", 40.), ("3", 267.), ("2", 340.)],
            &[("2", 340.)],
            &[("Third term", 40.)],
            &[("MEC", 40.), ("145 Metals", 75.), ("5", 267.), ("3", 340.)],
            &[("3", 340.)],
        ];
        // Half of the rows have three fields or more, if the sums do not count.
        assert_eq!(
            table(&terms),
            [
                "DFT|111 Drawing|4|2",
                "DFT|151 Plans|5|3",
                "|||5",
                "Second term|||",
                "EGR 110 Work for all||3|2",
                "|||2",
                "Third term|||",
                "MEC|145 Metals|5|3",
                "|||3"
            ]
        );
        // Four other rows can stand between two of a table, and the sum beside them. Dots before one
        // number could also lead to a page.
        let next: [&[(&str, f32)]; 8] = [
            &[("ENG", 40.), ("114 Reports", 75.), ("3", 267.), ("3", 340.)],
            &[("12", 335.)],
            &[("Third term", 40.)],
            &[("AVI", 40.), ("230 Frames........", 75.), ("7", 340.)],
            &[("AMT", 40.), ("206 Radio.........", 75.), ("30", 262.)],
            &[("AMT", 40.), ("212 Dials", 75.), ("25", 262.), ("1", 340.)],
            &[
                ("AMT", 40.),
                ("214 Ice and rain", 75.),
                ("20", 262.),
                ("4", 340.),
            ],
            &[("15", 335.)],
        ];
        let rows = table(&next);
        assert_eq!(rows.len(), 8, "{rows:?}");
        assert_eq!(rows[..2], ["ENG|114 Reports|3|3", "|||12"]);
        assert_eq!(rows[6..], ["AMT|214 Ice and rain|20|4", "|||15"]);
    }

    #[test]
    fn the_numbers_beside_the_lines_of_a_chart_are_no_sums() {
        let names: &[(&str, f32)] = &[("Yellow", 110.), ("Grey", 190.), ("Red", 270.)];
        let chart: [&[(&str, f32)]; 6] = [
            &[("100", 40.), ("Currant", 190.)],
            &[("75", 45.)],
            &[("50", 45.)],
            &[("25", 45.)],
            &[("0", 50.)],
            names,
        ];
        assert_eq!(table(&chart), [""; 0]);
    }

    #[test]
    fn a_title_where_a_column_begins_is_no_row_of_the_table_above_it() {
        let head: &[(&str, f32)] = &[
            ("Fund", 40.),
            ("Quay", 200.),
            ("Ice", 280.),
            ("Boats", 360.),
        ];
        let rows: [&[(&str, f32)]; 3] = [
            &[("2016", 40.), ("1,204", 200.), ("988", 280.), ("310", 360.)],
            &[("2017", 40.), ("77", 200.), ("81", 280.), ("44", 360.)],
            &[("2018", 40.), ("640", 200.), ("455", 280.), ("20", 360.)],
        ];
        let title: &[(&str, f32)] = &[("All funds", 200.)];
        let page = [&[head][..], &rows, &[title, head], &rows].concat();
        assert_eq!(
            table(&page),
            [
                "Fund|Quay|Ice|Boats",
                "2016|1,204|988|310",
                "2017|77|81|44",
                "2018|640|455|20"
            ]
        );
    }

    #[test]
    fn a_numbered_title_and_notes_are_no_rows_of_the_table_between_them() {
        let own: [&[(&str, f32)]; 4] = [
            &[("Shop", 72.), ("2017", 300.), ("2016", 400.)],
            &[("Net sales (1)", 72.), ("15,191", 290.), ("13,981", 390.)],
            &[("Cost of sales", 72.), ("12,741", 290.), ("11,654", 390.)],
            &[("Gross profit", 72.), ("2,449", 295.), ("2,327", 395.)],
        ];
        let title: &[(&str, f32)] = &[("4.", 72.), ("Sales of the two parts", 100.)];
        let words = "Includes the sales of the shops that were closed.";
        let notes: [&[(&str, f32)]; 2] = [
            &[("(1)", 72.), (words, 100.)],
            &[("(2)", 72.), (words, 100.)],
        ];
        let rows = [
            "Shop|2017|2016",
            "Net sales (1)|15,191|13,981",
            "Cost of sales|12,741|11,654",
            "Gross profit|2,449|2,327",
        ];
        assert_eq!(table(&[&[title][..], &own].concat()), rows);
        assert_eq!(table(&[&own[..], &notes].concat()), rows);
        // The words of these stand in the second column of the table.
        let parts: [&[(&str, f32)]; 4] = [
            &[("(1)", 72.), ("The town and the county", 290.)],
            &[("(2)", 72.), ("The people who live there", 290.)],
            &[("Rest", 72.), ("All the others", 290.)],
            &[("Whole", 72.), ("The region", 290.)],
        ];
        assert_eq!(table(&parts).len(), 4);
    }

    #[test]
    fn rows_over_two_columns_of_prose_are_neither_a_column_nor_paragraphs_with_a_name_in_front() {
        // The blanks of every other line are stretched, so that the white between the columns is none
        // between fields. Its opening mark is painted by itself and tells nothing of the words behind it.
        let parted = [
            [
                "the dancers of the company rehearse in a",
                "hall above the harbour, and their guests",
            ],
            [
                "which the choreographer has known since",
                "over the floor and turns with the music",
            ],
            [
                "first evening was shown to all who had",
                "and there is no light. The next day they",
            ],
            [
                "spoke for a while. The music came from",
                "first, then faster, until each step is",
            ],
        ];
        let over = [
            "small town where the river is wide and slow, watch them from the stairs. A lamp hangs",
            "her childhood. She tells how a film of the until the last of them has left the stage",
            "helped to build the stage, and how nobody begin again with the first scene, slowly at",
        ];
        let mut lines: Vec<Vec<(&str, f32)>> = Vec::new();
        for (n, [left, right]) in parted.into_iter().enumerate() {
            lines.push(vec![(left, 72.), (right, 290.)]);
            lines.extend(
                over.get(n)
                    .map(|over| vec![("\u{201e}", 72.), (*over, 77.)]),
            );
        }
        let lines: Vec<&[(&str, f32)]> = lines.iter().map(|line| &line[..]).collect();
        assert_eq!(table(&lines).len(), lines.len());
    }

    #[test]
    fn a_column_without_a_text_of_its_own_is_none() {
        let line = |row: [&str; 4]| row.map(String::from).to_vec();
        let fields = vec![
            line(["Data", "First set", "", ""]),
            line(["", "direct", "transposed", ""]),
            line(["2a", "2.286", "", "2.345"]),
        ];
        let over = |row, column, colspan| Merge {
            row,
            column,
            rowspan: 1,
            colspan,
        };
        let merges = vec![over(1, 2, 3), over(2, 3, 2)];
        let (fields, merges) = without(fields, merges, &[true, true, false, true]);
        let rows = ["Data|First set|", "|direct|transposed", "2a|2.286|2.345"];
        assert_eq!(fields.iter().map(|r| r.join("|")).collect::<Vec<_>>(), rows);
        let spans = merges.iter().map(|m| (m.row, m.column, m.colspan));
        assert_eq!(spans.collect::<Vec<_>>(), [(1, 2, 2)]);
    }

    #[test]
    fn a_paragraph_that_begins_with_a_letter_under_a_hat_is_no_table() {
        let page = |hat: &'static str, next: &'static str| {
            table(&[
                &[
                    (hat, 100.),
                    ("[M] [P]", 200.),
                    ("[O]). That is, the linear", 300.),
                ],
                &[(next, 80.)],
                &[("matrix which depends on the circuit.", 80.)],
                &[("5.2", 80.), ("New Argument", 120.)],
            ])
        };
        let text =
            "constraints are satisfied if a certain vector is in a subspace generated by some";
        assert!(page("[R]-[R\u{302}]", text).is_empty());
        // Without the hat it can be a field, and so can a line that begins with a capital letter.
        assert!(!page("[R]-[R]", text).is_empty());
        let title =
            "Constraints that are satisfied by a certain vector of the subspace generated by";
        assert!(!page("[R]-[R\u{302}]", title).is_empty());
    }

    #[test]
    fn an_equation_in_several_lines_is_no_table() {
        let page = |first: &'static str, sign: &'static str| {
            table(&[
                &[(first, 72.), ("=", 150.), (sign, 200.), ("s w ds", 300.)],
                &[("=", 150.), (sign, 200.), ("s sin(b) ds", 300.)],
                &[("=", 150.), (sign, 200.), ("s cos(b) ds", 300.)],
            ])
        };
        assert_eq!(page("M(w)", "4").len(), 3);
        assert!(page("M(w)", "∫").is_empty());
        // The sign of a sum names a column too.
        let sums = table(&[
            &[("Year", 72.), ("∑", 200.), ("Mean", 300.)],
            &[("2016", 72.), ("1,204", 190.), ("12.1", 300.)],
            &[("2017", 72.), ("1,318", 190.), ("13.4", 300.)],
        ]);
        assert_eq!(sums[0], "Year|∑|Mean");
    }

    #[test]
    fn a_field_that_ends_with_an_integral_is_a_piece_of_a_formula() {
        let page = |sign: &'static str| {
            table(&[
                &[("T", 72.), (sign, 200.), ("p(x) dx", 300.)],
                &[("U", 72.), ("1", 200.), ("2", 300.)],
                &[("V", 72.), ("3", 200.), ("4", 300.)],
            ])
        };
        assert!(page("(∫∫").is_empty());
        assert!(page("2 ∫").is_empty());
        // The sign names a column of what was measured too, alone or behind a word.
        assert_eq!(page("∫").len(), 3);
        assert_eq!(page("Integral ∫").len(), 3);
    }

    #[test]
    fn a_sign_painted_behind_an_amount_goes_before_the_next_one() {
        // Each sign stands three points behind the amount before it.
        let page = |first: &'static str, sign: &'static str| {
            table(&[
                &[("2017", 300.), ("2016", 400.), ("2015", 500.)],
                &[
                    ("Net sales", 72.),
                    (first, 280.),
                    (sign, 323.),
                    ("13,981", 390.),
                    (sign, 423.),
                    ("12,988", 490.),
                ],
                &[
                    ("Cost of sales", 72.),
                    ("12,741", 290.),
                    ("11,654", 390.),
                    ("10,872", 490.),
                ],
                &[
                    ("Gross profit", 72.),
                    ("2,449", 295.),
                    ("2,327", 395.),
                    ("2,115", 495.),
                ],
            ])
        };
        assert_eq!(
            page("$ 15,191", "$")[1],
            "Net sales|$ 15,191|$ 13,981|$ 12,988"
        );
        // Without a sign before the first amount they belong to the ones before them.
        assert_eq!(
            page("  15,191", "€")[1],
            "Net sales|15,191 €|13,981 €|12,988"
        );
    }

    #[test]
    fn a_sign_goes_on_from_field_to_field_and_parts_two_amounts_in_one() {
        // The dashes stand at the right edge of their columns.
        let page = |first: &'static str, third: &'static str, x: f32| {
            table(&[
                &[("Level 1", 290.), ("Level 2", 370.), ("Total", 500.)],
                &[("Stocks", 72.), (first, 270.), ("- $", 390.), (third, x)],
                &[
                    ("Funds", 72.),
                    ("-", 325.),
                    ("3,958", 370.),
                    ("3,958", 495.),
                ],
            ])
        };
        let want = "Stocks|$ 176,435|$ -|$ 176,435";
        assert_eq!(page("$ 176,435 $", "176,435", 485.)[1], want);
        // The last two fields are painted as one, and a range is one field.
        let page = |price: &'static str| {
            table(&[
                &[
                    ("Price", 80.),
                    ("2017", 300.),
                    ("2016", 400.),
                    ("2015", 430.),
                ],
                &[(price, 72.), ("$ 91", 300.), ("$ 85 $ 72", 400.)],
                &[("$14.00", 72.), ("13", 310.), ("12", 410.), ("11", 440.)],
                &[("$15.00", 72.), ("15", 310.), ("14", 410.), ("12", 440.)],
            ])
        };
        assert_eq!(page("$13.00")[1], "$13.00|$ 91|$ 85|$ 72");
        assert_eq!(page("$1.96 - $2.84")[1], "$1.96 - $2.84|$ 91|$ 85|$ 72");
    }

    #[test]
    fn a_sign_between_two_amounts_parts_them_also_inside_a_run() {
        // The columns end at 265, 320, 360 and 400.
        let page = |rest: &[(&'static str, f32)]| {
            let row = [("Net income", 72.), ("$ 523", 240.)];
            let row: Vec<_> = row.iter().chain(rest).copied().collect();
            let years = [
                ("2017", 245.),
                ("2016", 300.),
                ("2015", 340.),
                ("2014", 380.),
            ];
            let tax = [
                ("Tax", 72.),
                ("120", 250.),
                ("110", 305.),
                ("90", 350.),
                ("85", 390.),
            ];
            let rent = [
                ("Rent", 72.),
                ("33", 255.),
                ("34", 310.),
                ("35", 350.),
                ("36", 390.),
            ];
            table(&[&years, &row, &tax, &rent]).swap_remove(1)
        };
        // The sign of the first amount is a field, or the next one stands right behind the brackets.
        let want = "Net income|$ 523|$ (59)|$ (157)|$ 205";
        let row = [("$", 285.), ("(59) $ (157) $", 300.), ("205", 385.)];
        assert_eq!(page(&row), want);
        let row = [("$ (59)$", 290.), ("(157)$", 335.), ("205", 385.)];
        assert_eq!(page(&row), want);
        assert_eq!(
            page(&[("$861,395$855,842$911,124", 280.)]),
            "Net income|$ 523|$861,395|$855,842|$911,124"
        );
    }

    #[test]
    fn a_paragraph_with_its_first_words_apart_is_no_row_of_a_table() {
        let rows = |values: [&'static str; 3], x: f32, texts: &[(&'static str, f32, f32)]| {
            let mut all = vec![("Harbour", 72., 700.), ("Boats", 290., 700.)];
            for (i, name) in ["Aberdeen", "Dundee", "Leith"].into_iter().enumerate() {
                let y = 686. - 14. * i as f32;
                all.extend([(name, 72., y), (values[i], x, y)]);
            }
            all.extend_from_slice(texts);
            let parts = parts(&all, &[]);
            let rows = parts.iter().find_map(|part| part.table());
            let rows = rows.unwrap_or_default().iter().map(|row| row.join("|"));
            rows.collect::<Vec<_>>()
        };
        let boats = |texts: &[_]| rows(["212", "148", "305"], 300., texts);
        let own = ["Harbour|Boats", "Aberdeen|212", "Dundee|148", "Leith|305"];
        let long = "The number of boats that came into each harbour in all months of the year";
        // The last line of the caption stands nearer to the first one than to the names.
        let caption = [
            ("Table 4", 72., 731.),
            (long, 117., 731.),
            ("before the strike", 72., 720.),
        ];
        assert_eq!(boats(&caption), own);
        let bold = [("Dundee and Leith:", 72., 644.), (long, 167., 644.)];
        assert_eq!(boats(&bold), own);
        assert_eq!(
            boats(&[("(1)", 72., 644.), ("In May only", 97., 644.)]),
            own
        );
        // A label with room behind it is one of a row, and so is one in front of figures.
        assert_eq!(boats(&[("Ayr", 72., 644.), (long, 240., 644.)]).len(), 5);
        let times = "ab 14.20 14.40 15.20 15.40 16.20 16.40 17.20 17.40 18.20 18.40";
        let last = [("Montrose", 72., 644.), (times, 124., 644.)];
        assert_eq!(rows([times; 3], 126., &last).len(), 5);
    }

    #[test]
    fn a_sum_without_a_label_is_a_row_of_its_own() {
        let page = |x: f32, sum: &'static str, low: f32| {
            let mut texts = vec![("Year", 72., 714.), ("Amount", 290., 714.)];
            let rows = [
                ("2024", "2,511"),
                ("2025", "1,644"),
                ("2026", "3,010"),
                ("Thereafter", "2,944"),
            ];
            for (i, (label, amount)) in rows.into_iter().enumerate() {
                let y = 700. - 14. * i as f32;
                texts.extend([(label, 72., y), (amount, 295., y)]);
            }
            texts.push((sum, x, 658. - low));
            texts.push((
                "The agreement ends when all of the notes are paid.",
                72.,
                600.,
            ));
            let parts = parts(&texts, &[]);
            let rows = parts.iter().find_map(|part| part.table());
            rows.unwrap_or_default()
                .iter()
                .map(|row| row.join("|"))
                .collect::<Vec<_>>()
        };
        for (x, sum, low) in [
            (290., "$8,109", 14.),
            (285., "$ 8,109", 18.),
            (290., "10,109", 14.),
        ] {
            let rows = page(x, sum, low);
            assert_eq!(
                rows[4..],
                ["Thereafter|2,944".to_owned(), format!("|{sum}")]
            );
        }
        // The number of the page ends there too, further down.
        assert_eq!(page(310., "82", 30.).last().unwrap(), "Thereafter|2,944");
        // The lines of one field stand closer to each other than the rows.
        assert_eq!(
            page(290., "(3.2%)", 9.).last().unwrap(),
            "Thereafter|2,944 (3.2%)"
        );
    }

    #[test]
    fn years_beside_amounts_are_a_table_and_signs_beside_them_a_list() {
        let page = |first: [&'static str; 4]| {
            let row = |k: usize, amount| [(first[k], 72.), (amount, 300.)];
            let amounts = ["$44,236", "11,785", "3,550", "1,675"];
            let rows: Vec<_> = (0..4).map(|k| row(k, amounts[k])).collect();
            table(&rows.iter().map(|r| &r[..]).collect::<Vec<_>>())
        };
        assert_eq!(page(["2003", "2004", "2005", "2006"])[1], "2004|11,785");
        assert_eq!(page(["•"; 4]), [""; 0]);
        assert_eq!(page(["1.", "2.", "3.", "4."]), [""; 0]);
    }

    #[test]
    fn the_numbers_of_clauses_are_no_column_of_a_table() {
        let page = |numbers: [&'static str; 5]| {
            let texts = [
                "The buyer pays within a month.",
                "The seller sends the goods.",
                "Both parties keep the terms secret.",
                "Duties of the buyer",
                "The buyer names a person.",
            ];
            let rows: Vec<_> = (0..5)
                .map(|n| [(numbers[n], 72.), (texts[n], 120.)])
                .collect();
            table(&rows.iter().map(|row| &row[..]).collect::<Vec<_>>()).len()
        };
        assert_eq!(page(["3.5", "3.6", "3.7", "4.", "4.1"]), 0);
        assert_eq!(page(["2.b.1", "2.b.2", "2.b.3", "2.c", "2.c.1"]), 0);
        // Decimals do not count on.
        assert_eq!(page(["3.5", "2.8", "3.1", "4.7", "1.9"]), 5);
        // Names alone are contents or a list of papers.
        let papers = [
            ("3.1", "Certificate of the company"),
            ("3.2", "Change of the certificate"),
            ("3.3", "Rules of the company"),
            ("4.1", "Plan for the shares"),
        ];
        let rows: Vec<_> = papers
            .iter()
            .map(|(n, name)| [(*n, 72.), (*name, 120.)])
            .collect();
        assert_eq!(
            table(&rows.iter().map(|row| &row[..]).collect::<Vec<_>>()).len(),
            4
        );
        // And so are the steps of a plan, where some rows name the aim before them.
        let step = |n, text| vec![(n, 300.), (text, 340.)];
        let aim = |n, text, row: Vec<_>| [vec![(n, 72.), (text, 112.)], row].concat();
        let plan = [
            aim(
                "2.3",
                "Better paths",
                step("2.3.1", "Build a path to the mill."),
            ),
            step("2.3.2", "Mend the path at the river."),
            step("2.3.3", "Put up signs at each gate."),
            step("2.3.4", "Cut the trees beside it."),
            step("2.3.5", "Count those who come."),
            aim(
                "2.4",
                "Old houses",
                step("2.4.1", "Make a list of the houses."),
            ),
        ];
        assert_eq!(
            table(&plan.iter().map(|row| &row[..]).collect::<Vec<_>>()).len(),
            6
        );
    }

    #[test]
    fn a_year_in_the_middle_of_a_column_and_the_short_numbers_at_its_edge_are_one_column() {
        // The values end 35 points right of the middle of the year above them.
        let page = |last: f32| {
            table(&[
                &[
                    ("Millions", 72.),
                    ("2011", 300.),
                    ("2010", 400.),
                    ("2009", 500.),
                ],
                &[
                    ("Common shares", 72.),
                    ("—", 340.),
                    ("—", 440.),
                    ("4", last),
                ],
                &[
                    ("Stock options", 72.),
                    ("6", 340.),
                    ("14", 435.),
                    ("12", last - 5.),
                ],
            ])
        };
        let want = [
            "Millions|2011|2010|2009",
            "Common shares|—|—|4",
            "Stock options|6|14|12",
        ];
        assert_eq!(page(540.), want);
    }

    #[test]
    fn years_above_amounts_are_names_of_columns() {
        let rows = |rows: &[&[&str]]| -> Vec<Vec<String>> {
            rows.iter()
                .map(|r| r.iter().map(|v| v.to_string()).collect())
                .collect()
        };
        let sales: &[&str] = &["Net sales", "15,191", "13,981"];
        assert_eq!(first_values(&rows(&[&["", "2017", "2016"], sales])), 1);
        assert_eq!(
            first_values(&rows(&[&["", "Group", ""], &["", "2017", "2016"], sales])),
            2
        );
        // With a label they are values.
        assert_eq!(
            first_values(&rows(&[&["Founded in", "1917", "1926"], sales])),
            0
        );
    }

    #[test]
    fn a_run_is_parted_only_between_values_over_columns_of_their_own() {
        let parts = |text: &str, columns: &[Option<usize>]| {
            let words: Vec<&str> = text.split(' ').collect();
            let places: Vec<_> = words.iter().copied().zip(columns.iter().copied()).collect();
            let part = |(at, part): (usize, Range<usize>)| (at, words[part].join(" "));
            let parts = parted(&places)?;
            Some(parts.into_iter().map(part).collect::<Vec<_>>())
        };
        let own = |parts: &[(usize, &str)]| {
            let part = |(at, text): &(usize, &str)| (*at, text.to_string());
            Some(parts.iter().map(part).collect::<Vec<_>>())
        };
        let at = |columns: &[usize]| columns.iter().copied().map(Some).collect::<Vec<_>>();
        assert_eq!(
            parts("9.1 – (12.4)", &at(&[1, 2, 4])),
            own(&[(1, "9.1"), (2, "–"), (4, "(12.4)")])
        );
        assert_eq!(
            parts("Owned houses 1.1 1.6", &at(&[0, 0, 1, 2])),
            own(&[(0, "Owned houses"), (1, "1.1"), (2, "1.6")])
        );
        // A blank between the thousands.
        assert_eq!(
            parts("1 200 1 300", &at(&[1, 1, 2, 2])),
            own(&[(1, "1 200"), (2, "1 300")])
        );
        // Two values over one column, a word over none, a title, one value, and columns that go
        // back.
        assert_eq!(parts("9.1 12.4 7.5", &at(&[1, 1, 2])), None);
        assert_eq!(parts("154 1650 7.5", &at(&[1, 1, 2])), None);
        let date = "31.1.2024 12:30 7.5";
        assert_eq!(
            parts(date, &at(&[1, 1, 2])),
            own(&[(1, "31.1.2024 12:30"), (2, "7.5")])
        );
        assert_eq!(parts("9.1 12.4", &[Some(1), None]), None);
        assert_eq!(parts("Loans of 1990 and 1994", &at(&[1, 2, 3, 4, 5])), None);
        assert_eq!(parts("Total 12.4", &at(&[0, 1])), None);
        assert_eq!(parts("9.1 12.4", &at(&[2, 1])), None);
    }
}
