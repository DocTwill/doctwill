//! Where one table ends and the next begins on a sheet that puts several of them close together.
//!
//! `bands` cuts a sheet at blank rows and columns. A form or a dashboard needs more: tables stand
//! beside each other in rows that are never blank together, and a header in the middle starts a new
//! table. A cut needs evidence in the cells: a line of names in a look of its own above numbers, or
//! words that `bands` takes for the names of another table. A plain table has none and stays whole. Of
//! lists and pivot tables the file itself says where they begin and end.
use super::{
    layout::{
        Line, NAMES, TITLE_BYTES, TITLE_LINES, TITLE_ROWS, amounts, are_values, cell_at, is_label,
    },
    model::{Area, Block, Book, Cell, Kind, Sheet},
};
use crate::bands::{self, Value};
use calamine::Dimensions;
use doctwill_renderers::{Head, groups_above, heads_above, numbers_above};
use std::{collections::BTreeSet, ops::Range};

/// Lines below a name that show what its column holds.
const BELOW: usize = 6;
/// Rows of a list that show whether its first column tells them apart.
const BODY: usize = 64;
/// Cuts inside cuts. More of them would be noise.
const DEPTH: usize = 8;
const TITLES: usize = 3;
/// Empty columns between a label and its value.
pub(super) const SPACER: u32 = 3;

/// Lines that belong together, each with its cells between the same two columns.
pub(super) struct Part<'a> {
    pub lines: Vec<Line<'a>>,
    /// Text above the part that it shares with its neighbours.
    pub titles: Vec<&'a Cell>,
}

/// Names side by side in one line.
#[derive(Clone, Copy, Debug)]
struct Run {
    line: usize,
    left: u32,
    right: u32,
    /// Nothing else stands in the line.
    whole: bool,
    /// Only merged names fill the columns between two of them where words stand below the second one.
    filled: bool,
}

struct Cutter<'a, 'b> {
    book: &'a Book,
    sheet: &'a Sheet,
    block: &'b Block,
    /// The rows that a name reaches down to which is merged over some rows, with its first and its last
    /// column.
    tall: Vec<(u32, u32, u32)>,
    parts: Vec<Part<'a>>,
}

/// A block with one area needs only one forward pass over the cells.
fn single_area<'a>(sheet: &'a Sheet, rows: &[u32], left: u32, right: u32) -> Vec<Line<'a>> {
    let mut lines = Vec::with_capacity(rows.len());
    let mut next = rows.first().map_or(0, |&first| {
        sheet.cells.partition_point(|cell| cell.row < first)
    });
    for (at, &row) in (0..).zip(rows) {
        while sheet.cells.get(next).is_some_and(|cell| cell.row < row) {
            next += 1;
        }
        let from = next;
        while sheet.cells.get(next).is_some_and(|cell| cell.row == row) {
            next += 1;
        }
        let cells = &sheet.cells[from..next];
        let line = narrow(&Line { row, at, cells }, left, right);
        if !line.cells.is_empty() {
            lines.push(line);
        }
    }
    lines
}

/// For neighbouring areas, seek directly to the requested columns.
/// Scanning to the end of each row for each area revisits every cell
/// once per list, including those outside the list being considered.
fn lines<'a>(sheet: &'a Sheet, rows: &[u32], left: u32, right: u32) -> Vec<Line<'a>> {
    let mut lines = Vec::with_capacity(rows.len());
    for (at, &row) in (0..).zip(rows) {
        let cells = sheet.row(row, left, right);
        if !cells.is_empty() {
            lines.push(Line { row, at, cells });
        }
    }
    lines
}

fn narrow<'a>(line: &Line<'a>, left: u32, right: u32) -> Line<'a> {
    let from = line.cells.partition_point(|cell| cell.column < left);
    let to = line.cells.partition_point(|cell| cell.column <= right);
    Line {
        cells: &line.cells[from..to.max(from)],
        ..*line
    }
}

fn slice<'a>(lines: &[Line<'a>], left: u32, right: u32) -> Vec<Line<'a>> {
    lines
        .iter()
        .map(|line| narrow(line, left, right))
        .filter(|line| !line.cells.is_empty())
        .collect()
}

/// A name that looks like one: words, a year or a date in bold type or on a fill.
fn proud(book: &Book, cell: &Cell) -> bool {
    is_label(cell) && {
        let look = book.look(cell);
        look.bold || look.fill.is_some()
    }
}

/// Whether a line in plain type says something about the table below it, as a title does: a single
/// text, or a number and a title right above the names.
fn is_note(lines: &[Line<'_>], at: usize) -> bool {
    let names = |line: &Line<'_>| line.cells.len() > 3 && line.cells.iter().all(is_label);
    match lines[at].cells {
        [only] => is_label(only),
        [number, title] => {
            is_label(number) && is_label(title) && lines.get(at + 1).is_some_and(names)
        }
        _ => false,
    }
}

/// Whether a line numbers the columns of a table, as `1 | 2 | 3` below their names does.
pub(super) fn numbers_columns(sheet: &Sheet, line: &Line<'_>) -> bool {
    let is = |n: usize, cell: &Cell| match cell.kind {
        Kind::Number => cell.number == n as f64,
        _ => sheet.plain(cell).trim().parse() == Ok(n),
    };
    line.cells.len() > 2 && (1..).zip(line.cells).all(|(n, cell)| is(n, cell))
}

/// The cells of a line as the rules of `load()` see them, above a line in that row.
pub(super) fn heads<'a>(sheet: &'a Sheet, line: &Line<'a>, next: u32) -> Vec<Head<'a>> {
    let head = |cell: &'a Cell| {
        let merge = sheet.merge(cell);
        Head {
            column: cell.column as usize,
            right: merge.map_or(cell.column, |merge| merge.end.1) as usize,
            tall: merge.is_some_and(|merge| merge.end.0 >= next),
            text: sheet.plain(cell).trim(),
        }
    };
    line.cells.iter().map(head).collect()
}

/// Whether the line above the last one has groups of the names in that one, though numbers stand in it, or
/// numbers that count them.
pub(super) fn above_names(sheet: &Sheet, lines: &[Line<'_>]) -> bool {
    let [before @ .., above, names] = lines else {
        return false;
    };
    let line = heads(sheet, above, names.row);
    let names = heads(sheet, names, names.row + 1);
    let before = before.last().filter(|before| before.at + 1 == above.at);
    let before = before.map_or_else(Vec::new, |before| heads(sheet, before, above.row));
    heads_above(&line, &names) || numbers_above(&before, &line, &names)
}

/// Whether a line of merged cells one empty row above the names divides these into groups.
pub(super) fn groups_names(sheet: &Sheet, above: &Line<'_>, names: &Line<'_>) -> bool {
    let line = heads(sheet, above, names.row);
    names.at == above.at + 2 && groups_above(&line, &heads(sheet, names, names.row + 1))
}

/// Whether the line above the names is the title of their table with a number at its end, as `Timber |
/// 1250` is where the title is merged over the names from the first one on and the number stands above the
/// last one. At the top of a sheet the number can be the merged cell, as in `Day | 1` above the hours.
pub(super) fn is_counted_title(
    sheet: &Sheet,
    above: &Line<'_>,
    names: &Line<'_>,
    top: bool,
) -> bool {
    let line = heads(sheet, above, names.row);
    let names = heads(sheet, names, names.row + 1);
    let ([title, number], [first, .., last]) = (&line[..], &names[..]) else {
        return false;
    };
    let counts = is_label(&above.cells[0]) && above.cells[1].kind == Kind::Number;
    let over = |head: &Head| {
        let from = names.partition_point(|name| name.column < head.column);
        let upto = names.partition_point(|name| name.column <= head.right);
        (from, upto - from)
    };
    let ((_, under), (at, below)) = (over(title), over(number));
    counts
        && (title.column, number.right) == (first.column, last.right)
        && (under > 1 && number.column == last.column || top && (at, under) == (1, 1) && below > 1)
}

/// How many of the next cells of a column are words, years or dates, and how many there are.
fn labels(lines: &[Line<'_>], column: u32, most: usize) -> (usize, usize) {
    lines
        .iter()
        .filter_map(|line| cell_at(line, column))
        .take(most)
        .fold((0, 0), |(found, all), cell| {
            (found + usize::from(is_label(cell)), all + 1)
        })
}

/// Whether the cells of a row between two columns are words side by side, and numbers stand below them.
fn names_above_numbers(sheet: &Sheet, block: &Block, (left, right): (u32, u32), row: u32) -> bool {
    let names = sheet.row(row, left, right);
    let below = block.rows.partition_point(|&r| r <= row);
    let below = &block.rows[below..block.rows.len().min(below + BELOW)];
    let number = |name: &Cell| {
        let mut column = below.iter().filter_map(|&row| sheet.at(row, name.column));
        column.any(|cell| cell.kind == Kind::Number)
    };
    names.len() > 1 && names.iter().all(is_label) && names.iter().any(number)
}

/// Whether the second area has values but nothing that tells its rows apart, and the first one
/// has labels for them.
fn unlabelled(book: &Book, sheet: &Sheet, block: &Block, left: (u32, u32), next: &Area) -> bool {
    let (Some(&first), Some(&last)) = (next.columns.first(), next.columns.last()) else {
        return false;
    };
    if first - left.1 > SPACER + 1 {
        return false;
    }
    let values = lines(sheet, &block.rows[next.rows.clone()], first, last);
    // Values beside the names of the first area, with words of their own, are none of its rows.
    let mixed = |line: &&Line<'_>| {
        let value = |cell: &Cell| cell.kind == Kind::Number && !is_label(cell);
        line.cells.iter().any(value) && line.cells.iter().any(is_label)
    };
    let beside = |line: &Line<'_>| names_above_numbers(sheet, block, left, line.row);
    if values.first().filter(mixed).is_some_and(beside)
        && values.iter().filter(mixed).count() * 2 > values.len()
    {
        return false;
    }
    let body = &values[usize::from(values.len() > 2)..];
    let (own, all) = body
        .iter()
        .filter_map(|line| cell_at(line, first))
        .filter(|cell| !proud(book, cell))
        .take(64)
        .fold((0, 0), |(own, all), cell| {
            (own + usize::from(is_label(cell)), all + 1)
        });
    if all == 0 || own * 4 > all {
        return false;
    }
    let seen = values.len().min(64);
    let named = values[..seen]
        .iter()
        .filter(|line| {
            let cells = sheet.row(line.row, left.0, left.1);
            cells.iter().any(|cell| cell.kind == Kind::Text)
        })
        .count();
    named * 3 >= seen * 2
}

/// Whether the second one of two lists goes on with the rows of the first one: it has the same rows,
/// nothing in its first column tells them apart, and no name begins the first one again.
fn goes_on(sheet: &Sheet, lines: &[Line<'_>], before: &Dimensions, list: &Dimensions) -> bool {
    let from = lines.partition_point(|line| line.row < list.start.0);
    let to = lines.partition_point(|line| line.row <= list.end.0);
    let Some((names, body)) = lines[from..to].split_first() else {
        return false;
    };
    let name = |list: &Dimensions| cell_at(names, list.start.1).map(|cell| sheet.plain(cell));
    let (own, all) = labels(&body[..body.len().min(BODY)], list.start.1, BODY);
    (before.start.0, before.end.0) == (list.start.0, list.end.0)
        && own * 4 <= all
        && (name(list).is_none() || name(list) != name(before))
}

/// The columns in which lists and pivot tables begin that stand beside another one, and the lines of
/// these lists with those above and below them up to an empty row. What stands right before one of the
/// lists goes with it, up to a gap. `lists` are in the order of their first columns.
fn beside(
    sheet: &Sheet,
    lists: &[Dimensions],
    lines: &[Line<'_>],
    (left, right): (u32, u32),
) -> (Vec<u32>, Range<usize>) {
    let (Some(first), Some(last)) = (lines.first(), lines.last()) else {
        return (Vec::new(), 0..0);
    };
    let here = lists.iter().filter(|list| {
        let ((top, from), (bottom, to)) = (list.start, list.end);
        top <= last.row && bottom >= first.row && from <= right && to >= left
    });
    let here: Vec<_> = here.collect();
    let mut cuts: Vec<(u32, u32)> = Vec::new();
    let (mut end, mut top, mut bottom) = (0, u32::MAX, 0);
    for (at, list) in here.iter().enumerate() {
        let near = |other: &&&Dimensions| {
            other.start.0 <= list.end.0 && other.end.0 >= list.start.0 && other.end.1 < list.start.1
        };
        let before = here[..at]
            .iter()
            .filter(near)
            .max_by_key(|other| other.end.1);
        if end < list.start.1
            && let Some(before) = before
            && !goes_on(sheet, lines, before, list)
        {
            cuts.push((end, list.start.1));
            top = top.min(before.start.0).min(list.start.0);
            bottom = bottom.max(before.end.0).max(list.end.0);
        }
        end = end.max(list.end.1);
    }
    if cuts.is_empty() {
        return (Vec::new(), 0..0);
    }
    let mut from = lines.partition_point(|line| line.row < top);
    let mut to = lines.partition_point(|line| line.row <= bottom);
    // Rows that are empty all over the block have no place in it.
    let near = |at: usize| (lines.get(at)).is_some_and(|line| line.row == lines[at - 1].row + 1);
    while from > 0 && near(from) {
        from -= 1;
    }
    while to > 0 && near(to) {
        to += 1;
    }
    let filled: BTreeSet<_> = (lines[from..to].iter())
        .flat_map(|line| line.cells)
        .map(|cell| cell.column)
        .collect();
    let gap = |&(end, start): &(u32, u32)| {
        let before = (end + 1..start).rev();
        before
            .take_while(|column| filled.contains(column))
            .last()
            .filter(|&column| column > end + 1)
    };
    let cuts = cuts.iter().map(|cut| gap(cut).unwrap_or(cut.1));
    (cuts.collect(), from..to)
}

/// These lines, cut where the columns begin.
fn split<'a>(lines: &[Line<'a>], cuts: &[u32]) -> Vec<Vec<Line<'a>>> {
    let mut pieces = vec![Vec::new(); cuts.len() + 1];
    for line in lines {
        let mut cells = line.cells;
        while let Some(first) = cells.first() {
            let piece = cuts.partition_point(|&cut| cut <= first.column);
            let end = cuts.get(piece).map_or(cells.len(), |&cut| {
                cells.partition_point(|cell| cell.column < cut)
            });
            let (own, rest) = cells.split_at(end);
            pieces[piece].push(Line {
                cells: own,
                ..*line
            });
            cells = rest;
        }
    }
    pieces
}

/// The parts of a block from left to right and from top to bottom. `lists` are the areas that the file
/// calls a table.
pub(super) fn parts<'a>(
    book: &'a Book,
    sheet: &'a Sheet,
    lists: &[Dimensions],
    block: &Block,
) -> Vec<Part<'a>> {
    let mut groups: Vec<(u32, u32, Range<usize>)> = Vec::new();
    for area in &block.areas {
        let (Some(&left), Some(&right)) = (area.columns.first(), area.columns.last()) else {
            continue;
        };
        if let Some(group) = groups.last_mut()
            && unlabelled(book, sheet, block, (group.0, group.1), area)
        {
            group.1 = right;
            group.2 = group.2.start.min(area.rows.start)..group.2.end.max(area.rows.end);
        } else {
            groups.push((left, right, area.rows.clone()));
        }
    }
    let tall = block.merges.iter().filter(|m| {
        let rows = m.end.0 - m.start.0;
        (1..NAMES as u32).contains(&rows) && sheet.at(m.start.0, m.start.1).is_some_and(is_label)
    });
    let tall = tall.flat_map(|m| (m.start.0 + 1..=m.end.0).map(|row| (row, m.start.1, m.end.1)));
    let mut tall: Vec<_> = tall.collect();
    tall.sort_unstable();
    let mut cutter = Cutter {
        book,
        sheet,
        block,
        tall,
        parts: Vec::new(),
    };
    let read = if block.areas.len() == 1 {
        single_area
    } else {
        lines
    };
    // `bands` has read the rows as a whole. Beside another table, each one needs a look of its own.
    let several = groups.len() > 1;
    for (left, right, rows) in groups {
        let lines = read(sheet, &block.rows[rows], left, right);
        let (cuts, rows) = beside(sheet, lists, &lines, (left, right));
        if !cuts.is_empty() {
            // Lines above them that are merged over a cut are titles of all.
            let title = |line: &&Line<'_>| match line.cells {
                [cell] => cuts
                    .iter()
                    .any(|&cut| cell.column < cut && cutter.last(cell) >= cut),
                _ => false,
            };
            let top = lines.iter().take_while(title).count();
            let titles: Vec<_> = lines[..top].iter().flat_map(|line| line.cells).collect();
            // Lines apart from the lists stay whole if a cut would part a value from its label.
            let torn = |lines: &[Line<'_>]| {
                let mut pairs = lines.iter().flat_map(|line| line.cells.windows(2));
                pairs.any(|pair| {
                    let next = pair[1].column;
                    pair[0].column + 1 == next && cuts.binary_search(&next).is_ok()
                })
            };
            let (from, to) = (rows.start.max(top), rows.end.max(top));
            let from = if torn(&lines[top..from]) { from } else { top };
            let to = if torn(&lines[to..]) { to } else { lines.len() };
            cutter.stacked(lines[top..from].to_vec(), titles.clone(), 0);
            for piece in split(&lines[from..to], &cuts) {
                cutter.stacked(piece, titles.clone(), 0);
            }
            cutter.stacked(lines[to..].to_vec(), Vec::new(), 0);
        } else if several {
            cutter.stacked(lines, Vec::new(), 0);
        } else {
            cutter.cut(lines, Vec::new(), 0);
        }
    }
    cutter.parts
}

impl<'a> Cutter<'a, '_> {
    fn proud(&self, cell: &Cell) -> bool {
        proud(self.book, cell)
    }

    /// The last column that a name covers, merged or not.
    fn last(&self, name: &Cell) -> u32 {
        let merge = self.sheet.merge(name);
        merge.map_or(name.column, |merge| merge.end.1)
    }

    /// The first and the last column of a name from the lines above that reaches down to this place.
    fn above(&self, row: u32, column: u32) -> Option<(u32, u32)> {
        let upto = (self.tall).partition_point(|&(r, left, _)| (r, left) <= (row, column));
        let (r, left, right) = self.tall[upto.checked_sub(1)?];
        (r == row && right >= column).then_some((left, right))
    }

    /// The last column that is named without a gap from this one on, before the next cell of its line.
    fn onward(&self, row: u32, mut column: u32, next: u32) -> u32 {
        while column + 1 < next
            && let Some((_, right)) = self.above(row, column + 1)
        {
            column = right;
        }
        column
    }

    /// Whether a person sees a gap between two columns.
    fn apart(&self, left: u32, right: u32) -> bool {
        right > left + 1 && self.block.neighbours.binary_search(&(left, right)).is_err()
    }

    /// Whether numbers stand below one of these names.
    fn leads(&self, names: &[Cell], below: &[Line<'a>]) -> bool {
        names.iter().any(|name| {
            below
                .iter()
                .take(BELOW)
                .filter_map(|line| cell_at(line, name.column))
                .find(|cell| !self.proud(cell))
                .is_some_and(|cell| matches!(cell.kind, Kind::Number | Kind::Date))
        })
    }

    /// Whether these lines begin with the header of a new table: names in a look of their own for
    /// every column of the rows below. Where a column has no name, the words only open a section.
    fn opens(&self, lines: &[Line<'a>]) -> bool {
        let whole = |line: &&Line<'a>| line.cells.iter().all(|cell| self.proud(cell));
        let head = lines.iter().take(BELOW).take_while(whole).count();
        let names = lines[..head].iter().flat_map(|line| line.cells);
        let mut names: Vec<_> = names.map(|cell| cell.column).collect();
        names.sort_unstable();
        names.dedup();
        let mut last = None;
        let mut body = lines[head..].iter().take(BELOW).take_while(|line| {
            let near = last.is_none_or(|last| line.at == last + 1);
            last = Some(line.at);
            near
        });
        let named =
            |cell: &Cell| cell.column < names[0] || names.binary_search(&cell.column).is_ok();
        names.len() > 1 && head < lines.len() && body.all(|line| line.cells.iter().all(named))
    }

    /// Names in the middle of a table: side by side, in a look of their own and above numbers or
    /// below an empty row.
    fn runs(&self, lines: &[Line<'a>]) -> Vec<Run> {
        let mut runs = Vec::new();
        // The look of names says nothing where rows among the others have it, as every second one
        // of a striped list does.
        let (mut data, mut plain, mut striped) = (false, true, false);
        for (i, line) in lines.iter().enumerate() {
            let cells = line.cells;
            let below = i > 0 && line.at > lines[i - 1].at + 1;
            let whole = cells.iter().all(|cell| self.proud(cell));
            let opens = data && whole && below && !striped && self.opens(&lines[i..]);
            // Right below another line, amounts that are texts are values, whatever follows them.
            let values = |cells| {
                let amounts = amounts(self.sheet, cells);
                let near = i > 0 && !below && !amounts.is_empty();
                near || are_values(self.sheet, lines, i, &amounts)
            };
            let opens = opens && !values(cells);
            striped |= whole && !below && i > 0 && plain && cells.len() > 1;
            plain = !whole;
            data |= !self.is_title(line);
            if opens {
                runs.push(Run {
                    line: i,
                    left: cells[0].column,
                    right: cells[cells.len() - 1].column,
                    whole: true,
                    filled: false,
                });
                continue;
            }
            if cells.len() < 2 {
                continue;
            }
            let mut from = 0;
            while from < cells.len() {
                if !self.proud(&cells[from]) {
                    from += 1;
                    continue;
                }
                let (mut to, mut filled) = (from + 1, false);
                while to < cells.len() && self.proud(&cells[to]) {
                    let (left, right) = (&cells[to - 1], cells[to].column);
                    if self.apart(left.column, right) {
                        // Behind a gap, labels begin a table of their own. The columns that a name covers,
                        // from its left or from the lines above, are none.
                        let (words, all) = labels(&lines[i + 1..], right, BELOW);
                        if all > 0 && 2 * words >= all {
                            if self.apart(self.onward(line.row, self.last(left), right), right) {
                                break;
                            }
                            filled = true;
                        }
                    }
                    to += 1;
                }
                let names = &cells[from..to];
                if names.len() > 1 && self.leads(names, &lines[i + 1..]) && !values(names) {
                    let next = cells.get(to).map_or(u32::MAX, |cell| cell.column);
                    let mut left = names[0].column;
                    let before = from.checked_sub(1).map(|at| cells[at].column);
                    while left > before.map_or(0, |column| column + 1)
                        && let Some((first, _)) = self.above(line.row, left - 1)
                    {
                        left = first;
                    }
                    runs.push(Run {
                        line: i,
                        left,
                        right: self.onward(line.row, self.last(&names[names.len() - 1]), next),
                        whole: names.len() == cells.len(),
                        filled,
                    });
                }
                from = to;
            }
        }
        runs
    }

    /// Cuts lines beside another table where `bands` would cut a sheet that holds nothing else.
    fn stacked(&mut self, lines: Vec<Line<'a>>, titles: Vec<&'a Cell>, depth: usize) {
        let sheet = self.sheet;
        // Rows count from the first line, and a wide gap is as good as a wider one.
        let mut rows = vec![0; lines.len()];
        for i in 1..lines.len() {
            let step = lines[i].at - lines[i - 1].at;
            rows[i] = rows[i - 1] + step.min(bands::FAR + 2);
        }
        let cells = lines.iter().zip(&rows).flat_map(|(line, &row)| {
            line.cells.iter().map(move |cell| {
                let value = match cell.kind {
                    Kind::Text => Value::Text(sheet.plain(cell)),
                    Kind::Number => Value::Number(cell.number),
                    Kind::Date => Value::Date(cell.number.to_bits()),
                    _ => Value::Other,
                };
                (row, cell.column, value)
            })
        });
        let mut cuts: Vec<usize> = (bands::below(cells).into_iter())
            .map(|row| rows.partition_point(|&r| r < row))
            .collect();
        if !cuts.is_empty() {
            // What is merged over a blank row holds the rows around it together.
            let ends =
                |line: &Line<'_>| Some((line.cells.first()?.column, line.cells.last()?.column));
            let ends = lines.iter().filter_map(ends);
            let (left, right) = ends.fold((u32::MAX, 0), |a, b| (a.0.min(b.0), a.1.max(b.1)));
            for merge in &self.block.merges {
                if merge.start.1 <= right && merge.end.1 >= left && merge.start.0 < merge.end.0 {
                    let until = |row| cuts.partition_point(|&at| lines[at].row <= row);
                    let inside = until(merge.start.0)..until(merge.end.0);
                    cuts.drain(inside);
                }
            }
        }
        if cuts.is_empty() {
            self.cut(lines, titles, depth);
        } else {
            self.pieces(&lines, &cuts, titles, depth);
        }
    }

    fn is_title(&self, line: &Line<'a>) -> bool {
        line.cells.len() <= 2
            && line.cells.iter().all(|cell| self.proud(cell))
            && amounts(self.sheet, line.cells).is_empty()
    }

    /// Whether the line above the last one has the outer names of the same header: all of it is
    /// labels, and one of them is merged over some of the names below it, but not over all. In the
    /// middle of a table it looks like a name. Beside numbers more has to tell.
    fn spans(&self, lines: &[Line<'a>]) -> bool {
        let [before @ .., above, names] = lines else {
            return false;
        };
        let merges = &self.block.merges;
        let from = merges.partition_point(|m| m.start.0 < above.row);
        let mut merges = merges[from..].iter().take_while(|m| m.start.0 == above.row);
        let near = names.at == above.at + 1;
        near && (above_names(self.sheet, lines)
            || is_counted_title(self.sheet, above, names, before.is_empty()))
            || groups_names(self.sheet, above, names)
            || above.cells.iter().all(is_label)
                && merges.any(|m| {
                    let column = |edge| names.cells.partition_point(|cell| cell.column < edge);
                    let over = column(m.end.1 + 1) - column(m.start.1);
                    (near || m.end.0 + 1 == names.row)
                        && (2..names.cells.len()).contains(&over)
                        && cell_at(above, m.start.1)
                            .is_some_and(|cell| before.is_empty() || self.proud(cell))
                })
    }

    /// The lines into which a text reaches down that is merged with cells of the line before.
    fn held(&self, lines: &[Line<'a>]) -> Vec<bool> {
        let mut held = vec![false; lines.len()];
        let ends = |line: &Line<'_>| Some((line.cells.first()?.column, line.cells.last()?.column));
        let ends = lines.iter().filter_map(ends);
        let (left, right) = ends.fold((u32::MAX, 0), |a, b| (a.0.min(b.0), a.1.max(b.1)));
        let begins = |row| self.block.merges.partition_point(|m| m.start.0 < row);
        let until = lines.last().map_or(0, |line| begins(line.row));
        let from = lines.first().map_or(0, |line| begins(line.row));
        let mut done = 0;
        for merge in &self.block.merges[from..until] {
            let ((top, first), (bottom, last)) = (merge.start, merge.end);
            let inside = top < bottom && first <= right && last >= left;
            if inside && self.sheet.at(top, first).is_some() {
                let below = lines.partition_point(|line| line.row <= top).max(done);
                done = lines.partition_point(|line| line.row <= bottom).max(done);
                held[below.min(done)..done].fill(true);
            }
        }
        held
    }

    fn cut(&mut self, lines: Vec<Line<'a>>, titles: Vec<&'a Cell>, depth: usize) {
        if lines.is_empty() {
            return;
        }
        let gap = |i: usize| lines[i].at > lines[i - 1].at + 1;
        let runs = if depth < DEPTH {
            self.runs(&lines)
        } else {
            Vec::new()
        };
        if runs.is_empty() {
            self.parts.push(Part { lines, titles });
            return;
        }
        let mut cuts: Vec<usize> = Vec::new();
        let mut last = None;
        let left = lines.iter().map(|line| line.cells[0].column).min();
        let tied = |at: usize| {
            // A name beside two lines of names reaches down here, so that these go together.
            let place = (lines[at].row, left.unwrap_or(0));
            let from = (self.tall).partition_point(|&(row, left, _)| (row, left) < place);
            let right = lines[at].cells.last().map_or(0, |cell| cell.column);
            let right = right.max(lines[at - 1].cells.last().map_or(0, |cell| cell.column));
            let tall = self.tall.get(from);
            tall.is_some_and(|&(row, column, _)| row == place.0 && column <= right)
        };
        // Merged names beside a label that reaches down to them can be a row of a form.
        let held = match runs.iter().any(|run| run.filled) {
            true => self.held(&lines),
            false => Vec::new(),
        };
        for run in &runs {
            let i = run.line;
            let goes_on = last.is_some_and(|l| l + 1 >= i);
            last = Some(i);
            if goes_on || i == 0 {
                continue;
            }
            let mut at = i;
            while at > 0
                && i - at < TITLES
                && (self.is_title(&lines[at - 1]) || self.spans(&lines[..=at]))
            {
                at -= 1;
            }
            let about = |up| self.is_title(&lines[up]) || is_note(&lines, up);
            let data = at > TITLE_ROWS || !(0..at).all(about);
            let apart = (run.whole || at < i || gap(at)) && !(run.filled && held[at]);
            if data && apart && !tied(at) && cuts.last().is_none_or(|&c| c < at) {
                cuts.push(at);
            }
        }
        if !cuts.is_empty() {
            return self.pieces(&lines, &cuts, titles, depth);
        }
        // Single lines above everything else are titles of both sides.
        let top = lines
            .iter()
            .take_while(|line| line.cells.len() == 1)
            .count();
        if let Some((left, right)) = self.seam(&lines[top..], top, &runs) {
            let mut shared = titles;
            shared.extend(lines[..top].iter().flat_map(|line| line.cells));
            let body = &lines[top..];
            self.stacked(slice(body, 0, left), shared.clone(), depth + 1);
            self.stacked(slice(body, right, u32::MAX), shared, depth + 1);
            return;
        }
        self.parts.push(Part { lines, titles });
    }

    fn pieces(
        &mut self,
        lines: &[Line<'a>],
        cuts: &[usize],
        mut titles: Vec<&'a Cell>,
        depth: usize,
    ) {
        let ends = |line: &Line<'_>| Some((line.cells.first()?.column, line.cells.last()?.column));
        let ends = lines.iter().filter_map(ends);
        let (left, right) = ends.fold((u32::MAX, 0), |a, b| (a.0.min(b.0), a.1.max(b.1)));
        // A text that is merged over all columns stands above every piece up to one with its own title.
        let over = |line: &&Line<'a>| match line.cells {
            [only] => only.column == left && self.last(only) >= right && left < right,
            _ => false,
        };
        let starts = [0].into_iter().chain(cuts.iter().copied());
        let pieces = starts.zip(cuts.iter().copied().chain([lines.len()]));
        let mut shared: Vec<&'a Cell> = Vec::new();
        let pieces: Vec<_> = pieces
            .map(|(from, to)| {
                let piece = &lines[from..to];
                let mut titles = std::mem::take(&mut titles);
                if piece.first().is_some_and(|line| line.cells.len() == 1) {
                    let own = piece.iter().take_while(over).flat_map(|line| line.cells);
                    shared = own.filter(|cell| is_label(cell)).collect();
                    let texts = shared.iter().map(|cell| self.sheet.plain(cell).len());
                    if shared.len() > TITLE_LINES || texts.sum::<usize>() > TITLE_BYTES {
                        shared.clear();
                    }
                } else {
                    titles.extend(&shared);
                }
                (piece.to_vec(), titles)
            })
            .collect();
        for (piece, titles) in pieces {
            self.cut(piece, titles, depth + 1);
        }
    }

    /// Whether a label that is merged over some rows has several of them right beside it.
    fn reaches(&self, merge: &Dimensions) -> bool {
        let ((top, left), (bottom, right)) = (merge.start, merge.end);
        let beside = |&row: &u32| self.sheet.at(row, right + 1).is_some();
        self.sheet.at(top, left).is_some_and(is_label)
            && (top..=bottom).take(64).filter(beside).nth(1).is_some()
    }

    /// Whether cells at both sides of two columns are merged down over the same rows, so that these go
    /// on from one side to the other.
    fn level(&self, left: u32, right: u32) -> bool {
        let merges = &self.block.merges;
        let beside = |merge: &&Dimensions| {
            let at = merges.binary_search_by_key(&(merge.start.0, right), |m| m.start);
            at.is_ok_and(|at| merges[at].end.0 == merge.end.0)
        };
        let ends = |m: &&Dimensions| m.end.1 == left && m.end.0 > m.start.0;
        merges.iter().filter(ends).filter(beside).nth(1).is_some()
    }

    /// Two neighbouring columns that belong to different tables: names end or begin there, nothing
    /// reaches across, no label at the left names some rows at the right, and these have labels of
    /// their own.
    fn seam(&self, lines: &[Line<'a>], top: usize, runs: &[Run]) -> Option<(u32, u32)> {
        // The filled columns, each with its first line and the number of its cells.
        let mut filled = std::collections::BTreeMap::new();
        for (at, line) in lines.iter().enumerate() {
            for cell in line.cells {
                filled.entry(cell.column).or_insert((at, 0)).1 += 1;
            }
        }
        let (first, last) = (lines.first()?.row, lines.last()?.row);
        let runs: Vec<_> = runs.iter().filter(|run| run.line >= top).collect();
        let mut seams: Vec<(u32, u32)> = runs
            .iter()
            .flat_map(|run| {
                let after = filled.range(run.right + 1..).next();
                let before = filled.range(..run.left).next_back();
                [
                    after.map(|(&right, _)| (run.right, right)),
                    before.map(|(&left, _)| (left, run.left)),
                ]
            })
            .flatten()
            .collect();
        seams.sort_unstable();
        seams.dedup();
        let mut starts: Vec<_> = runs.iter().map(|run| run.left).collect();
        starts.sort_unstable();
        // Right behind the last of three names or more, without a gap and with nothing above them, stand
        // notes to the rows: in one column, in several in which the line of the names goes on, or in one
        // beside most of the rows with hardly a cell behind it.
        let notes = |left: u32, right: u32| {
            let mut last = left;
            let behind = filled.range(right..).take_while(|&(&column, _)| {
                let on = !self.apart(last, column) && starts.binary_search(&column).is_err();
                last = column;
                on
            });
            let behind: Vec<_> = behind.collect();
            let all: usize = behind.iter().map(|(_, column)| column.1).sum();
            let one = behind.first().map_or(0, |(_, column)| column.1);
            let goes_on = |run: &Run| {
                let line = run.line - top;
                let rows = lines.len() - line - 1;
                let alone = all == one || 4 * (all - one) <= one && 2 * one >= rows;
                let named = |column| cell_at(&lines[line], column).is_some_and(is_label);
                let mut columns = behind.iter();
                columns.all(|&(&column, &(first, _))| first >= line && (alone || named(column)))
            };
            let ends = |run: &&&Run| run.right == left && run.right > run.left + 1;
            !behind.is_empty() && runs.iter().filter(ends).any(|run| goes_on(run))
        };
        // The columns that the line below the names numbers belong to one table.
        let numbered = |run: &&Run| {
            let line = lines.get(run.line - top + 1);
            let line = line.filter(|line| numbers_columns(self.sheet, line))?;
            Some((
                line.cells[0].column,
                line.cells[line.cells.len() - 1].column,
            ))
        };
        let numbered: Vec<_> = runs.iter().filter_map(numbered).collect();
        seams.into_iter().find(|&(left, right)| {
            let crossed = notes(left, right)
                || runs.iter().any(|r| r.left <= left && r.right >= right)
                || numbered
                    .iter()
                    .any(|&(first, last)| first <= left && last >= right)
                || self.block.merges.iter().any(|m| {
                    m.start.1 <= left
                        && m.start.0 <= last
                        && m.end.0 >= first
                        && (m.end.1 >= right || m.end.1 + 1 == right && self.reaches(m))
                })
                || self.level(left, right);
            if crossed {
                return false;
            }
            let (words, all) = lines
                .iter()
                .filter_map(|line| cell_at(line, right))
                .filter(|cell| !self.proud(cell))
                .fold((0, 0), |(words, all), cell| {
                    (words + usize::from(is_label(cell)), all + 1)
                });
            words > 1 && 2 * words >= all
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::visibility::Hidden;
    use calamine::DataRef;

    #[test]
    fn neighbouring_lists_keep_only_their_own_cells_and_nonempty_rows() {
        let mut book = Book::new(1 << 20);
        book.sheet("Inventory", &Hidden::default());
        let rows = [1, 2, 5, 6, 9];
        for row in rows {
            for i in 0..256 {
                let first = 4 * i;
                book.cell((row, first), &DataRef::Int(1), 0, "1");
                if row != 2 {
                    book.cell((row, first + 1), &DataRef::Int(2), 0, "2");
                    book.cell((row, first + 2), &DataRef::Int(3), 0, "3");
                }
            }
        }
        let sheet = &book.sheets[0];
        for i in 0..256 {
            let first = 4 * i + 1;
            let found = lines(sheet, &rows, first, first + 1);
            assert_eq!(
                found.iter().map(|l| (l.row, l.at)).collect::<Vec<_>>(),
                [(1, 0), (5, 2), (6, 3), (9, 4)]
            );
            for line in &found {
                assert_eq!(line.cells.len(), 2);
                assert_eq!(line.cells[0].column, first);
                assert_eq!(line.cells[1].column, first + 1);
            }
            assert!(lines(sheet, &rows, first + 2, first + 2).is_empty());
        }
    }
}
