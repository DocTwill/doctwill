//! Which lines above a table are its head.
//!
//! The rows of a table without a grid are found by their values, which stand below each other. The
//! names above them stand otherwise: one in the middle over several columns, another one on two
//! lines. Left above the table as lines of text, they do not tell which values they name. A line
//! belongs to the table if the page shows it: by a short rule below a heading, by the rule at the
//! top of the table, by upright rules or a shaded box that go on through the line, or by headings
//! in the middle over the columns that they name. Any other line stays where it is, because the
//! words before a table do not name its columns.
use super::{
    columns::{self, Column},
    continuation,
    covers::{self, Edges, Ruled, Text},
    paint::{Cell, Group, Row, cell_text},
    several,
};
use crate::pdf_sheet::Area;
use doctwill_core::Shown;
use std::collections::{HashMap, HashSet};

/// Lines above one table that are looked at, and those one after the other without a sign.
const MAX_LINES: usize = 12;
const MAX_OPEN: usize = 3;
/// Rows of a table that are looked at for its head.
pub(super) const MAX_ROWS: usize = 24;
/// Lines of the page looked at for the head of one table.
const MAX_LOOKS: usize = 1_000_000;
/// The widest space above a row of a head, in ems.
const APART: f32 = 2.8;
/// How far the middle of a table is from that of its values, in ems, where a title can be told from a
/// name of the columns by its place.
const ASIDE: f32 = 4.;
/// Tables of one page whose heads are looked for in the groups before them, and the rows there.
const MAX_CHECKS: usize = 64;
const MAX_PAINTED: usize = 128;

/// What a page draws, in the frame of a writing direction.
pub(crate) struct Rules {
    pub(super) edges: Edges,
    /// The level rules from the top down, their pieces joined, and the upright ones.
    level: Vec<Area>,
    upright: Vec<Area>,
    boxes: Vec<Area>,
}

impl Rules {
    pub fn of(boxes: &[Area], axis: i8) -> Self {
        let boxes = covers::turned(boxes, axis);
        let mut pieces = boxes.clone();
        pieces.retain(|a| a.height() < 2.5 && a.width() > 3.);
        pieces.sort_by(|a, b| b.y0.total_cmp(&a.y0).then(a.x0.total_cmp(&b.x0)));
        let mut level: Vec<Area> = Vec::new();
        for band in pieces.chunk_by_mut(|a, b| a.y0 - b.y0 < 0.75) {
            band.sort_by(|a, b| a.x0.total_cmp(&b.x0));
            let from = level.len();
            for piece in band {
                match level[from..].last_mut() {
                    Some(rule) if piece.x0 - rule.x1 <= 1. => rule.x1 = rule.x1.max(piece.x1),
                    _ => level.push(*piece),
                }
            }
        }
        let upright = boxes.iter().filter(|a| a.width() < 2.5 && a.height() > 5.);
        let filled = boxes.iter().filter(|a| a.width() > 20. && a.height() > 5.);
        Self {
            edges: Edges::of(&boxes, 0),
            level,
            upright: upright.copied().collect(),
            boxes: filled.copied().collect(),
        }
    }
}

/// The groups of a page in the order of its painting, the head of each table together with its rows.
///
/// A heading in the middle over its columns begins right of the names below it. The names then look
/// as if the producer had moved on to another part of the page.
pub(super) fn topped<'a>(groups: Vec<Group<'a>>, boxes: &[Area]) -> Vec<Group<'a>> {
    let mut rules: HashMap<i8, Rules> = HashMap::new();
    let mut checks = MAX_CHECKS;
    let mut out: Vec<Group> = Vec::with_capacity(groups.len());
    for g in groups {
        let next = g.rows.first().filter(|_| checks > 0 && g.rows.len() > 2);
        let near = |row: &Row| next.is_some_and(|next| above(row, next));
        let last = out.last().filter(|last| last.axis == g.axis);
        if last.and_then(|last| last.rows.last()).is_some_and(near)
            && g.rows.iter().take(MAX_LINES).any(|r| r.cells.len() > 1)
        {
            checks -= 1;
            let body = columns::settle(g.rows.clone());
            let before = out.iter().rev().take_while(|h| h.axis == g.axis);
            let before = before.flat_map(|h| h.rows.iter().rev()).take(MAX_PAINTED);
            let (mut lines, limit) = printed(before);
            lines.reverse();
            let (rows, painted): (Vec<Row>, Vec<usize>) = lines.into_iter().unzip();
            if let Some((0, to)) = columns::band(&body) {
                let rules = rules.entry(g.axis);
                let rules = rules.or_insert_with(|| Rules::of(boxes, g.axis));
                let count = columns::head(&rows, &body[..to], limit, rules, false);
                if count > 0 {
                    let first = rows.len() - count;
                    let mut left: usize = painted[first..].iter().sum();
                    while left > 0
                        && let Some(mut last) = out.pop()
                    {
                        let from = last.rows.len().saturating_sub(left);
                        left -= last.rows.len() - from;
                        last.rows.truncate(from);
                        if !last.rows.is_empty() {
                            out.push(Group::of(last.axis, last.rows));
                        }
                    }
                    let mut head = rows;
                    head.drain(..first);
                    head.extend(g.rows);
                    out.push(Group {
                        head: count,
                        ..Group::of(g.axis, head)
                    });
                    continue;
                }
            }
        }
        out.push(g);
    }
    let mut out = named(out, boxes, &mut rules, checks);
    for group in &mut out {
        separate_tiers(group);
    }
    out
}

/// Some producers paint each heading and all its subheadings before
/// moving right to the next group. Then the first name under every
/// heading can look like a wrapped continuation of it. Repetition
/// across the full width identifies two different levels of names.
fn separate_tiers(group: &mut Group<'_>) {
    let [first, body @ ..] = group.rows.as_slice() else {
        return;
    };
    if group.head > 1 || body.len() < 2 || first.cells.len() < 4 {
        return;
    }
    let cells = &first.cells;
    let Some([top, lower]) = cells.first().map(|cell| cell.lines.as_slice()) else {
        return;
    };
    let Some(width) = (1..cells.len()).find(|&i| cells[i].lines.len() == 2) else {
        return;
    };
    let em = first.em();
    if width < 2
        || !cells.len().is_multiple_of(width)
        || !(0.6 * em..APART * em).contains(&(top.y - lower.y))
        || !body[..2].iter().all(|row| {
            row.cells.len() == cells.len()
                && row
                    .cells
                    .iter()
                    .all(|cell| Shown::of(&cell_text(cell)) == Shown::Number)
        })
    {
        return;
    }
    let mut titles = HashSet::new();
    let mut names = Vec::with_capacity(width);
    for (i, cell) in cells.iter().enumerate() {
        let name = match cell.lines.as_slice() {
            [title, name] if i % width == 0 => {
                let word = title.text();
                if (title.y - top.y).abs() > 0.25 * em
                    || !word.contains(char::is_alphabetic)
                    || !titles.insert(word)
                {
                    return;
                }
                name
            }
            [name] if i % width != 0 => name,
            _ => return,
        };
        let word = name.text();
        if (name.y - lower.y).abs() > 0.25 * em || !word.contains(char::is_alphabetic) {
            return;
        }
        if i < width {
            names.push(word);
        } else if names[i % width] != word {
            return;
        }
    }
    if names.iter().all(|word| word == &names[0]) {
        return;
    }
    let headings = group.rows[0]
        .cells
        .iter_mut()
        .step_by(width)
        .map(|cell| {
            let top = cell.lines.remove(0);
            *cell = Cell::of(std::mem::take(&mut cell.lines));
            Cell::of(vec![top])
        })
        .collect();
    group.rows.insert(0, Row { cells: headings });
    group.head = 2;
}

/// The groups of a page, with the names of the columns above each table that begins with values.
///
/// The producer can paint them at another time, the years in one block for all tables, or the words
/// above the years after these. So they are looked for by their place.
fn named<'a>(
    mut groups: Vec<Group<'a>>,
    boxes: &[Area],
    rules: &mut HashMap<i8, Rules>,
    mut checks: usize,
) -> Vec<Group<'a>> {
    let open = |g: &Group| g.head == 0 && g.rows.len() > 1;
    if !groups.iter().any(|g| open(g) && columns::unnamed(&g.rows)) {
        return groups;
    }
    // All lines of the page from the lowest one up.
    let mut places: Vec<(f32, usize, usize)> = Vec::new();
    for (n, g) in groups.iter().enumerate() {
        let rows = g.rows.iter().enumerate().skip(g.head);
        places.extend(rows.map(|(row, r)| (r.low(), n, row)));
    }
    places.sort_by(|a, b| a.0.total_cmp(&b.0));
    // The rows that go to another group, and the groups that they leave.
    let mut gone: HashSet<(usize, usize)> = HashSet::new();
    let mut left = HashSet::new();
    for n in 0..groups.len() {
        let g = &groups[n];
        if checks == 0 || left.contains(&n) || !open(g) || !columns::unnamed(&g.rows) {
            continue;
        }
        checks -= 1;
        let body = columns::settle(g.rows.clone());
        let Some((from, to)) = columns::band(&body) else {
            continue;
        };
        // The lines above it from the nearest one up, until one stands apart or in another table.
        let mut above: Vec<(usize, usize)> = Vec::new();
        let (mut next, mut end) = (&body[0], f32::MAX);
        for &(low, from, row) in &places[places.partition_point(|p| p.0 <= body[0].top())..] {
            if from == n || gone.contains(&(from, row)) {
                continue;
            }
            let (other, r) = (&groups[from], &groups[from].rows[row]);
            let over = r.cells.iter().any(|c| c.x0 < g.x1 && c.x1 > g.x0);
            if other.axis != g.axis || !over {
                continue;
            }
            if !dated(r) && (values(r) || within(&other.rows, row)) {
                end = low;
                break;
            }
            above.push((from, row));
            if low - next.top() > APART * next.em().max(r.em()) || above.len() == MAX_PAINTED {
                break;
            }
            if r.top() > next.top() {
                next = r;
            }
        }
        let rows = above.iter().map(|p| &groups[p.0].rows[p.1]);
        let (mut lines, limit) = printed(body[..from].iter().rev().chain(rows));
        lines.reverse();
        let (rows, painted): (Vec<Row>, Vec<usize>) = lines.into_iter().unzip();
        let rules = rules.entry(g.axis);
        let rules = rules.or_insert_with(|| Rules::of(boxes, g.axis));
        let count = columns::head(&rows, &body[from..to], limit.min(end), rules, true);
        let taken: usize = painted[rows.len() - count..].iter().sum();
        if taken <= from {
            continue;
        }
        gone.extend(&above[..taken - from]);
        left.extend(above[..taken - from].iter().map(|p| p.0));
        let mut head = rows;
        head.drain(..head.len() - count);
        head.extend_from_slice(&body[from..]);
        groups[n] = Group {
            head: count,
            ..Group::of(g.axis, head)
        };
        // The names of the next table can stand at its end.
        let rows = groups[n].rows.iter().enumerate().skip(count);
        places.retain(|p| p.1 != n);
        places.extend(rows.map(|(row, r)| (r.low(), n, row)));
        places.sort_by(|a, b| a.0.total_cmp(&b.0));
    }
    let mut out = Vec::with_capacity(groups.len());
    for (n, mut g) in groups.into_iter().enumerate() {
        if left.contains(&n) {
            let rows = g.rows.into_iter().enumerate();
            let rows: Vec<Row> = (rows.filter(|(row, _)| !gone.contains(&(n, *row))))
                .map(|(_, row)| row)
                .collect();
            if rows.is_empty() {
                continue;
            }
            let head = g.head;
            g = Group::of(g.axis, rows);
            g.head = head;
        }
        out.push(g);
    }
    out
}

/// Whether a row has nothing but periods, two at least, behind a label.
fn dated(row: &Row) -> bool {
    let period = |c: &Cell| several::period(&cell_text(c));
    let first = usize::from(!row.cells.first().is_some_and(period));
    row.cells.len() > first + 1 && row.cells[first..].iter().all(period)
}

/// Whether half of the fields behind the first one are amounts, or begin with one on a line of its own.
fn values(row: &Row) -> bool {
    let fields = row.cells.iter().skip(1);
    let amounts = fields
        .filter(|c| c.lines.first().is_some_and(|l| amount(&l.text())))
        .count();
    amounts > 0 && amounts * 2 >= row.cells.len() - 1
}

/// Whether a field is an amount and no year.
fn amount(text: &str) -> bool {
    let year = text.trim().len() == 4 && text.trim().bytes().all(|b| b.is_ascii_digit());
    !year && Shown::of(text) == Shown::Number
}

/// Whether a row is one of a table: it stands near below a row with values, or only lines without
/// values, such as the name of a section, stand between them.
fn within(rows: &[Row], at: usize) -> bool {
    let mut next = &rows[at];
    for row in rows[..at].iter().rev().take(MAX_LINES) {
        if !above(row, next) {
            return false;
        }
        if values(row) {
            return true;
        }
        next = row;
    }
    false
}

/// The printed lines just above each other from some rows, the last one first, each with the number
/// of rows that it is painted in, and the baseline of the text above them. An accent or a raised
/// mark can break a line into several rows.
fn printed<'a: 'b, 'b>(rows: impl Iterator<Item = &'b Row<'a>>) -> (Vec<(Row<'a>, usize)>, f32) {
    let mut lines: Vec<(Row, usize)> = Vec::new();
    for row in rows {
        let room = lines.len() <= MAX_LINES;
        let Some((line, count)) = lines.last_mut() else {
            lines.push((row.clone(), 1));
            continue;
        };
        if (row.top() - line.top()).abs() < 0.6 * line.em().max(row.em()) {
            let Some(whole) = beside(line, row) else {
                // Half a line is no head.
                let limit = line.low();
                lines.pop();
                return (lines, limit);
            };
            (*line, *count) = (whole, *count + 1);
        } else if room && above(row, line) {
            lines.push((row.clone(), 1));
        } else {
            let limit = if row.low() > line.top() {
                row.low()
            } else {
                f32::MAX
            };
            return (lines, limit);
        }
    }
    (lines, f32::MAX)
}

/// Two rows on one printed line as one row, if their fields stand beside each other. A mark can
/// stand over a field.
fn beside<'a>(a: &Row<'a>, b: &Row<'a>) -> Option<Row<'a>> {
    let mut cells = a.cells.clone();
    for c in &b.cells {
        let mut over = (0..cells.len()).filter(|&k| cells[k].x1.min(c.x1) > cells[k].x0.max(c.x0));
        match (over.next(), over.next()) {
            (None, _) => cells.push(c.clone()),
            (Some(k), None) if cells[k].length().min(c.length()) <= 2 => {
                let (long, short) = match cells[k].length() < c.length() {
                    true => (c, &cells[k]),
                    false => (&cells[k], c),
                };
                let lines = long.lines.iter().chain(&short.lines).cloned();
                cells[k] = Cell::of(lines.collect());
            }
            _ => return None,
        }
    }
    cells.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    Some(Row { cells })
}

/// Whether a row stands just above another one.
fn above(row: &Row, next: &Row) -> bool {
    let em = row.em().max(next.em());
    (0.45 * em..APART * em).contains(&(row.low() - next.top()))
}

/// A line: its texts from left to right, each with the columns that it stands over, and their words.
pub(super) struct Line {
    pub texts: Vec<Text>,
    pub words: Vec<String>,
}

impl Line {
    fn top(&self) -> f32 {
        self.texts.iter().map(|t| t.top).fold(f32::MIN, f32::max)
    }
    fn low(&self) -> f32 {
        self.texts.iter().map(|t| t.low).fold(f32::MAX, f32::min)
    }
    fn em(&self) -> f32 {
        self.texts.iter().map(|t| t.em).fold(0., f32::max)
    }

    /// Whether it has nothing but periods, two at least, behind the column of the labels.
    fn dated(&self) -> bool {
        let names = self.texts.iter().zip(&self.words);
        let names: Vec<_> = names.filter(|(t, _)| t.first > 0).collect();
        names.len() > 1 && names.iter().all(|(_, words)| several::period(words))
    }

    /// Whether it has values of a table: amounts that are no years.
    fn valued(&self) -> bool {
        self.words.iter().filter(|t| amount(t)).nth(1).is_some()
    }
}

/// The first rows of a table.
pub(super) struct Body<'a> {
    pub columns: &'a [Column],
    /// From the top, at least one, and none without a text.
    pub rows: Vec<Line>,
    /// How many of them stand above the first values.
    pub head: usize,
    /// The baseline of the last row of the table.
    pub low: f32,
    /// Whether the lines above are painted at another time than the rows.
    pub apart: bool,
}

impl Body<'_> {
    /// How many of these lines, the nearest one to the table first, are its head. `limit` is the
    /// baseline of the text above them.
    pub fn takes(mut self, lines: Vec<Line>, limit: f32, rules: &Rules) -> usize {
        self.rows.truncate(MAX_ROWS);
        let tops: Vec<f32> = lines.iter().map(Line::low).chain([limit]).collect();
        let mut sure = 0;
        // Rules that divide the rows of values too do not tell which line names the columns, and a
        // single text in a box can be the title of the table.
        let divided = self.apart && self.divided(rules);
        for (n, line) in lines.into_iter().enumerate().take(MAX_LINES) {
            if !self.fits(&line) {
                break;
            }
            let above = tops[n + 1];
            // The first column has the labels. A text that begins there names no other column.
            let names = line.texts.iter().any(|t| t.first > 0);
            let title = self.titled(&line) || self.apart && line.texts.len() == 1;
            let proved = names
                && (line.dated()
                    || self.complete(&line)
                    || self.centred(&line, rules)
                    || !divided
                        && (self.lined(&line, rules)
                            || self.crossed(&line, rules)
                            // The title can stand within the rules or the box of the table, too.
                            || !title
                                && (self.enclosed(&line, above, rules)
                                    || self.shaded(&line, n - sure, rules))));
            self.rows.insert(0, line);
            self.head += 1;
            if proved {
                sure = n + 1;
            } else if n + 1 - sure > MAX_OPEN {
                break;
            }
        }
        sure
    }

    /// A separately painted row of words can name all measured columns
    /// even if no shading or short rule distinguishes the row.
    fn complete(&self, line: &Line) -> bool {
        let count = self.columns.len();
        if !self.apart
            || self.head != 0
            || self.rows.len() < 3
            || count < 3
            || line.texts.len() != count
        {
            return false;
        }
        let measured = |r: &Line| {
            r.words.len() == count && r.words[1..].iter().all(|v| Shown::of(v) == Shown::Number)
        };
        let named = |s: &String| {
            s.contains(char::is_alphabetic)
                && s.split_whitespace().count() <= 3
                && !s.ends_with(['.', ':', '!', '?'])
        };
        if !self.rows[..3].iter().all(measured) || !line.words.iter().all(named) {
            return false;
        }
        line.texts.iter().enumerate().all(|(i, t)| {
            let c = &self.columns[i];
            let near = 0.6 * t.em;
            t.first == i
                && t.last == i
                && ((c.x0 - t.x0).abs() <= near
                    || (c.x1 - t.x1).abs() <= near
                    || (c.x0 + c.x1 - t.x0 - t.x1).abs() <= 2. * near)
        })
    }

    fn frame(&self) -> (f32, f32) {
        (self.columns[0].x0, self.columns[self.columns.len() - 1].x1)
    }

    /// Whether a line can stand in the head: near the row below it, within the table, with a place
    /// of its own for each text, and without values or the words of a caption.
    fn fits(&self, line: &Line) -> bool {
        let next = &self.rows[0];
        let em = line.em().max(next.em());
        let (from, to) = self.frame();
        let own = line.texts.windows(2).all(|t| t[0].last < t[1].first);
        let within = |t: &Text| t.x0 > from - em && t.x1 < to + em;
        let short = |w: &String| w.chars().count() <= 120;
        !line.texts.is_empty()
            && line.low() - next.top() < APART * em
            && own
            && line.texts.iter().all(within)
            && line.words.iter().all(short)
            && !line.valued()
            && !line
                .words
                .first()
                .is_some_and(|w| continuation::label(w).is_some())
    }

    /// Whether a rule below the labels and the values divides the first two rows of values.
    fn divided(&self, rules: &Rules) -> bool {
        let Some([a, b, ..]) = self.rows.get(self.head..) else {
            return false;
        };
        let between = rules.level.iter();
        let between = between.filter(|r| r.y0 < a.low() && r.y0 > b.top());
        let below = |c: &Column| between.clone().any(|r| r.x0 < c.x1 && r.x1 > c.x0);
        below(&self.columns[0]) && self.columns[1..].iter().any(below)
    }

    /// Whether a line is one text in the middle of the whole table. The names of the columns stand
    /// over these, in the middle of another place where the labels are wide.
    fn titled(&self, line: &Line) -> bool {
        let (from, to) = self.frame();
        let labels = self.columns.get(1).map_or(0., |c| c.x0 - from);
        matches!(line.texts[..], [t] if ((t.x0 + t.x1) - (from + to)).abs() < 2. * t.em
            && labels > 2. * ASIDE * t.em)
    }

    /// Whether a short rule runs below a heading over several columns, or a rule of its own below
    /// each of several names.
    fn lined(&self, line: &Line, rules: &Rules) -> bool {
        let mut looks = MAX_LOOKS;
        let (mut wide, mut own) = (0, 0);
        for t in &line.texts {
            let below = rules.edges.below(t, self.rows[0].top(), &mut looks);
            match covers::ruled(t, below, self.columns) {
                Ruled::Range(..) => wide += 1,
                Ruled::One => own += 1,
                Ruled::Nothing => {}
            }
        }
        wide > 0 || own > 1
    }

    /// Whether the rule at the top of the table stands above a line: one as wide as another rule of
    /// the table, with no other line between them. The rule at the foot of a table above stands
    /// nearer to the rows of that table, and a title has both rules of a box to itself.
    fn enclosed(&self, line: &Line, above: f32, rules: &Rules) -> bool {
        let (from, to) = self.frame();
        let em = line.em();
        let whole = |a: &&Area| {
            (from - 3. * em..=from + em).contains(&a.x0) && (to - em..=to + 3. * em).contains(&a.x1)
        };
        let (y, foot) = (line.top(), self.low - 2. * em);
        let under = match line.texts.len() {
            1 => self.rows[0].low(),
            _ => line.low(),
        };
        rules.level.iter().filter(whole).any(|a| {
            let same = |b: &Area| (a.x0 - b.x0).abs() < 2. && (a.x1 - b.x1).abs() < 2.;
            let below = |b: &Area| b.y0 < under && b.y0 > foot && same(b);
            // Letters are some 0.7 em high.
            let gap = a.y0 - y - 0.7 * em;
            gap > -0.2 * em && gap < 2.3 * em && gap < above - a.y0 && rules.level.iter().any(below)
        })
    }

    /// Whether an upright rule between two columns goes on from the first row through a line above
    /// it, and down to the last row. The rule between two columns of a page runs on below the table
    /// or above the line.
    fn crossed(&self, line: &Line, rules: &Rules) -> bool {
        let em = line.em();
        let between = |x: f32| {
            self.columns
                .windows(2)
                .any(|c| c[0].x1 <= x && x <= c[1].x0)
                && !line.texts.iter().any(|t| t.x0 < x && x < t.x1)
        };
        let at = |y: f32| {
            let hit = move |a: &&Area| a.y0 <= y && y <= a.y1;
            rules.upright.iter().filter(hit).filter(|a| between(a.x0))
        };
        let (first, last) = (self.rows[0].top() + 0.3 * em, self.low + 0.3 * em);
        at(line.low() + 0.3 * em).any(|a| {
            a.y1 < line.top() + 3. * em
                && at(last).any(|b| (a.x0 - b.x0).abs() < 1.)
                && at(first).any(|b| {
                    // It can be drawn row by row, with the space around a level rule between them.
                    (a.x0 - b.x0).abs() < 1. && a.y0 - b.y1 < 1.5 * em && b.y0 > self.low - 2. * em
                })
        })
    }

    /// Whether one box lies behind a line and the first rows of the table, but not behind values. The
    /// `open` rows below the line are not known to belong to the table, and a title can have a box.
    fn shaded(&self, line: &Line, open: usize, rules: &Rules) -> bool {
        if self.head == 0 {
            return false;
        }
        let (from, to) = self.frame();
        let em = line.em();
        let values = self.rows.get(self.head).map_or(self.low, Line::top);
        let (low, high) = (self.rows[open].low(), line.top() + 0.5 * em);
        rules.boxes.iter().any(|b| {
            b.y0 < low + 0.2 * em
                && b.y0 > values + 0.4 * em
                && b.y1 > high
                && b.x0 < from + 2. * em
                && b.x1 > to - 2. * em
        })
    }

    /// Whether each text of a line stands in the middle over several columns, or over a column of
    /// its own beside such a heading. A title in the middle of the whole table names no column.
    fn centred(&self, line: &Line, rules: &Rules) -> bool {
        let gap = |a: &Line, b: &Line| a.low() - b.top();
        let em = line.em().max(self.rows[0].em());
        let usual = self
            .rows
            .windows(2)
            .map(|w| gap(&w[0], &w[1]))
            .fold(0., f32::max);
        if gap(line, &self.rows[0]) > (1.3 * usual).max(1.7 * em) || line.texts[0].first == 0 {
            return false;
        }
        let rows = std::iter::once(line).chain(&self.rows);
        let texts: Vec<Vec<Text>> = rows.map(|r| r.texts.clone()).collect();
        let name = |row: usize, column: usize| {
            let row = row.checked_sub(1).map_or(line, |row| &self.rows[row]);
            let at = row.texts.iter().position(|t| t.first == column);
            at.map(|at| row.words[at].clone()).unwrap_or_default()
        };
        let covers = covers::across(
            &texts,
            self.columns,
            &|_, _| false,
            &name,
            self.head + 1,
            &rules.edges,
        );
        let wide: Vec<_> = covers.iter().filter(|c| c.row == 0).collect();
        let last = self.columns.len() - 1;
        match (&line.texts[..], &wide[..]) {
            ([t], [cover]) => {
                let (from, to) = self.frame();
                let middle = (from + to) * 0.5;
                cover.first == 1 && cover.last == last && ((t.x0 + t.x1) * 0.5 - middle).abs() > em
            }
            (texts, wide) => texts.len() > 1 && !wide.is_empty(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::compose::{Body, tests::parts};
    use super::*;

    /// Three columns of amounts, which end at these places, behind one of labels.
    const ENDS: [f32; 3] = [330., 430., 530.];
    const ROWS: [[&str; 4]; 5] = [
        ["", "2017", "2016", "2015"],
        ["Net sales", "15,191", "13,981", "12,988"],
        ["Cost of sales", "12,741", "11,654", "10,872"],
        ["Gross profit", "2,449", "2,327", "2,115"],
        ["Advertising", "173", "162", "147"],
    ];

    fn rule(x0: f32, x1: f32, y: f32) -> Area {
        let y1 = y + 0.5;
        Area { x0, x1, y0: y, y1 }
    }

    /// Texts with their places.
    type Texts = Vec<(&'static str, f32, f32)>;

    /// The rows of the table below each other from `top` down.
    fn table(top: f32) -> Texts {
        let row = |(i, row): (usize, &[&'static str; 4])| {
            let y = top - 14. * i as f32;
            let values = row[1..].iter().zip(ENDS);
            let values = values.map(move |(v, end)| (*v, end - 5. * v.len() as f32, y));
            let values: Vec<_> = std::iter::once((row[0], 72., y)).chain(values).collect();
            values
        };
        let texts = ROWS.iter().enumerate().flat_map(row);
        texts.filter(|t| !t.0.is_empty()).collect()
    }

    /// The first row of a table and its merged cells.
    type Table = (String, Vec<[usize; 4]>);

    /// The tables of a page and its lines of text.
    fn read(texts: &[(&str, f32, f32)], boxes: &[Area]) -> (Vec<Table>, String) {
        let (mut tables, mut lines) = (Vec::new(), Vec::new());
        for part in parts(texts, boxes) {
            match part.body {
                Body::Table(rows, merges) => {
                    let merges = merges.iter();
                    let merges = merges.map(|m| [m.row, m.column, m.rowspan, m.colspan]);
                    tables.push((rows[0].join("|"), merges.collect()));
                }
                Body::Text(t) | Body::Heading(t, _) => lines.push(t),
                Body::Region(_) => {}
            }
        }
        (tables, lines.join("/"))
    }

    const YEARS: &str = "|2017|2016|2015";

    /// The table under one line of text.
    fn under(line: &str, x: f32, boxes: &[Area]) -> (Vec<Table>, String) {
        let mut texts = vec![(line, x, 700.)];
        texts.extend(table(686.));
        read(&texts, boxes)
    }

    #[test]
    fn a_heading_alone_above_the_names_of_its_columns_is_in_the_table() {
        // In the middle of the three columns, from 300 to 530, above years.
        let head = || {
            (
                vec![("|Year ended May 31||".to_string(), vec![[1, 2, 1, 3]])],
                String::new(),
            )
        };
        assert_eq!(under("Year ended May 31", 372., &[]), head());
        // Not in the middle of them, but above a rule that is as long as they are.
        assert_eq!(
            under("Year ended May 31", 410., &[rule(298., 532., 696.)]),
            head()
        );
        // A shorter rule covers two of them.
        let two = vec![("||Restated|".to_string(), vec![[1, 3, 1, 2]])];
        assert_eq!(
            under("Restated", 440., &[rule(398., 532., 696.)]),
            (two, String::new())
        );
    }

    #[test]
    fn a_line_that_names_no_columns_stays_above_the_table() {
        let stays = |line: &str, x: f32, boxes: &[Area]| {
            let want = (vec![(YEARS.to_string(), vec![])], line.to_string());
            assert_eq!(under(line, x, boxes), want);
        };
        // The end of a paragraph, the title in the middle of the whole table and a caption.
        stays(
            "of the group in the last three years were as follows:",
            72.,
            &[],
        );
        stays("Results", 283., &[]);
        stays("Table 7: Our results", 372., &[]);
        // The rule between two columns of the page runs on below the table.
        let divider = Area {
            x0: 200.,
            x1: 200.5,
            y0: 40.,
            y1: 740.,
        };
        stays("Our results", 330., &[divider]);
        // The same rule belongs to the table where it ends with it.
        let upright = Area {
            y0: 625.,
            y1: 710.,
            ..divider
        };
        assert_eq!(under("Our results", 330., &[upright]).1, "");
    }

    #[test]
    fn a_title_in_a_box_as_wide_as_the_table_is_no_heading() {
        // The box around the text above the names, or the rules above and below the table.
        let sides = |low: f32| [rule(70., 532., 711.), rule(70., 532., low)];
        assert_eq!(under("Section 10", 340., &sides(695.)).1, "Section 10");
        assert_eq!(under("Section 10", 340., &sides(620.)).1, "");
    }

    #[test]
    fn a_title_within_the_rules_or_the_box_of_a_table_names_no_column() {
        // In the middle of the whole table, from 72 to 530, and not of its three columns of values.
        let rules = [rule(70., 532., 711.), rule(70., 532., 620.)];
        assert_eq!(under("Results", 283., &rules).1, "Results");
        assert_eq!(under("Results", 390., &rules).1, "");
        // A box behind the two lines of a title only, and behind the names of the columns as well.
        let read = |y0: f32| {
            let mut texts = vec![("Our results", 330., 714.), ("(in crowns)", 330., 700.)];
            texts.extend(table(686.));
            let (x0, x1, y1) = (70., 532., 728.);
            read(&texts, &[Area { x0, y0, x1, y1 }]).1
        };
        assert_eq!(read(696.), "Our results/(in crowns)");
        assert_eq!(read(682.), "");
    }

    #[test]
    fn the_line_that_underlines_a_title_is_no_rule_below_a_heading() {
        // The title goes from 290 to 430, over two columns. The line has a blank more at its end,
        // or goes on.
        let title = "The big results of this year";
        let line = |x1: f32| [rule(290., x1, 698.)];
        assert_eq!(under(title, 290., &line(433.)).1, title);
        assert_eq!(under(title, 290., &line(445.)).1, "");
    }

    #[test]
    fn a_line_of_a_picture_beside_a_table_is_no_rule_of_it() {
        // It goes on through the first rows, and through all of them.
        let line = |y0: f32| Area {
            x0: 250.,
            x1: 250.5,
            y0,
            y1: 712.,
        };
        assert_eq!(under("Our results", 330., &[line(655.)]).1, "Our results");
        assert_eq!(under("Our results", 330., &[line(620.)]).1, "");
    }

    #[test]
    fn the_items_of_a_list_between_two_rules_are_no_table_below_the_first_one() {
        // Four of the five lines begin with a sign, and three of the four below the first one.
        let page = |sign: &'static str| {
            let items = [
                (sign, "What to keep in mind in this lesson"),
                (sign, "Some pupils may have seen this at home"),
                (sign, "Speak to them before the lesson begins"),
                (sign, "Say who can help them and where they are"),
                ("Part", "The lesson"),
            ];
            let line = |(i, (sign, text)): (usize, &(&'static str, &'static str))| {
                let y = 700. - 14. * i as f32;
                [(*sign, 72., y), (*text, 110., y)]
            };
            let texts: Vec<_> = items.iter().enumerate().flat_map(line).collect();
            read(&texts, &[rule(70., 312., 711.), rule(70., 312., 636.)])
        };
        assert!(page("•").0.is_empty());
        assert_eq!(page("Rule").0.len(), 1);
    }

    #[test]
    fn a_line_of_names_that_is_painted_in_pieces_is_one_row_of_the_head() {
        // A mark is painted above the last name, between the names and the values.
        let page = |mark: (&'static str, f32, f32)| {
            let names = [
                ("Item", 72.),
                ("First", 305.),
                ("Second", 400.),
                ("Third", 505.),
            ];
            let mut texts: Vec<_> = names.iter().map(|(t, x)| (*t, *x, 700.)).collect();
            texts.push(mark);
            texts.extend(table(700.).into_iter().filter(|t| t.2 < 700.));
            read(
                &texts,
                &[
                    rule(70., 532., 711.),
                    rule(70., 532., 697.),
                    rule(70., 532., 639.),
                ],
            )
        };
        let (tables, lines) = page(("∆", 512., 704.));
        assert_eq!(
            (tables[0].0.as_str(), lines.as_str()),
            ("Item|First|Second|Third ∆", "")
        );
        // Another word at the same place is no mark, and half of the line is no head.
        let (tables, lines) = page(("other", 507., 704.));
        assert_eq!(tables[0].0, "Net sales|15,191|13,981|12,988");
        assert!(lines.contains("Item"), "{lines}");
    }

    #[test]
    fn the_rule_at_the_foot_of_a_table_is_not_the_top_of_the_next_one() {
        let columns: Vec<Column> = (0..4)
            .map(|k| 100. * k as f32)
            .map(|x0| Column { x0, x1: x0 + 60. })
            .collect();
        let text = |k: usize, x1: f32, y: f32| Text {
            first: k,
            last: k,
            x0: columns[k].x0,
            x1,
            top: y,
            low: y,
            em: 10.,
        };
        let row = |y: f32| Line {
            texts: (0..4).map(|k| text(k, columns[k].x1, y)).collect(),
            words: ["Sales", "17.1", "16.2", "15.3"].map(String::from).to_vec(),
        };
        // A text over the second and the third column, 30 points below the last text.
        let takes = |limit: f32, rules: &[f32]| {
            let line = Line {
                texts: vec![text(1, 210., 700.)],
                words: vec!["Income of the year".to_string()],
            };
            let rules: Vec<Area> = rules.iter().map(|y| rule(0., 360., *y)).collect();
            let table = super::Body {
                columns: &columns,
                rows: vec![row(686.), row(672.), row(658.)],
                head: 0,
                low: 658.,
                apart: false,
            };
            table.takes(vec![line], limit, &Rules::of(&rules, 0))
        };
        assert_eq!(takes(730., &[710., 654.]), 1);
        assert_eq!(takes(730., &[726., 654.]), 0);
        // One rule alone is no frame.
        assert_eq!(takes(730., &[710.]), 0);
    }

    #[test]
    fn a_heading_painted_as_a_block_of_its_own_joins_its_table_alone() {
        // The first two lines are a paragraph.
        let mut texts = vec![
            (
                "Sales grew in the last three years, as the table shows, by",
                72.,
                742.,
            ),
            ("some 8 percent each.", 72., 728.),
            ("Year ended May 31", 372., 700.),
        ];
        texts.extend(table(686.));
        let head = ("|Year ended May 31||".to_string(), vec![[1, 2, 1, 3]]);
        let text =
            "Sales grew in the last three years, as the table shows, by some 8 percent each.";
        assert_eq!(read(&texts, &[]), (vec![head], text.to_string()));
    }

    /// The table without its first row, and the years of that row.
    fn halves(top: f32) -> (Texts, Texts) {
        let mut years = table(top);
        let rows = years.split_off(3);
        (rows, years)
    }

    #[test]
    fn the_names_of_the_columns_painted_at_another_time_join_the_table() {
        let (rows, years) = halves(686.);
        let below = [
            (
                "Sales grew in the last three years, as the table shows, by",
                72.,
                560.,
            ),
            ("some 8 percent each.", 72., 546.),
        ];
        let text =
            "Sales grew in the last three years, as the table shows, by some 8 percent each.";
        let ended = [("Year ended May 31", 372., 700.)];
        let head = ("|Year ended May 31||".to_string(), vec![[1, 2, 1, 3]]);
        let head = (vec![head], text.to_string());
        // Behind all other text of the page, and the years before the words above them.
        let last = [&rows[..], &below, &ended, &years].concat();
        assert_eq!(read(&last, &[]), head);
        let first = [&years[..], &ended, &rows, &below].concat();
        assert_eq!(read(&first, &[]), head);
        // They stand too far above the table.
        let (_, far) = halves(720.);
        let far = [&rows[..], &below, &far].concat();
        assert_eq!(read(&far, &[]).0[0].0, "Net sales|15,191|13,981|12,988");
    }

    #[test]
    fn a_row_of_another_table_names_no_columns() {
        // A row without values stands above a table without names, and a rule below each of its fields.
        let row = |label, y| [(label, 72., y), ("open", 305., y), ("open", 405., y)];
        let under = |y: f32| [(72., 100.), (300., 330.), (400., 430.)].map(|(a, b)| rule(a, b, y));
        let (rows, _) = halves(686.);
        let first = |texts: &[(&str, f32, f32)], boxes: &[Area]| {
            let (tables, _) = read(texts, boxes);
            tables.iter().map(|t| t.0.clone()).collect::<Vec<_>>()
        };
        let names = [&rows[..], &row("Shops", 686.)].concat();
        assert_eq!(first(&names, &under(683.)), ["Shops|open|open|"]);
        // There are values above it, which are painted together with it.
        let values = [
            ("Old shops", 72., 700.),
            ("1,250", 305., 700.),
            ("1,375", 405., 700.),
        ];
        let more = [&rows[..], &values, &row("Shops", 686.)].concat();
        assert_eq!(first(&more, &under(683.))[0], "Old shops|1,250|1,375");
        // The rows of values have such rules too.
        let all = [under(683.), under(669.), under(655.), under(641.)].concat();
        assert_eq!(first(&names, &all)[0], "Net sales|15,191|13,981|12,988");
    }
}
