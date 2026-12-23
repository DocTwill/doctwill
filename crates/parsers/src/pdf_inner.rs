//! Rows and columns inside the drawn cells of a grid.
//!
//! The rules of many tables run around the head, the body and some groups of columns only. One
//! drawn cell then holds the fields of several rows or columns, and the grid alone would write them
//! into one field. The order of the paint shows these rows, as it does in a table without rules,
//! and the rules still say what belongs together.
use super::{
    columns::{self, Grid},
    compose::Body,
    heads::Rules,
    paint::{self, Cell, Piece, Row, cell_text, cjk},
    weave,
};
use crate::ruled::subrows::amount;
use doctwill_core::{Merge, Shown};
use std::{
    collections::{BTreeMap, HashSet},
    ops::Range,
};

type Fields = Vec<Vec<String>>;

/// The table that stands inside the drawn cells.
pub(crate) struct Found {
    pub fields: Fields,
    pub merges: Vec<Merge>,
    /// How many rows the paint shows, with each line of the names at the head.
    pub rows: usize,
    /// Whether no drawn row can hold several more.
    pub sure: bool,
}

/// The texts of a grid, and its rules from left to right and from the top down.
pub(crate) struct Drawn<'a, 'b> {
    /// The lines in each drawn cell. A merged cell has them in its first place.
    fields: &'b [Vec<Piece<'a>>],
    xs: &'b [f32],
    ys: &'b [f32],
    merges: &'b [Merge],
    /// For each place of the grid the first place of its cell.
    homes: Vec<usize>,
    /// For each place of the grid whether the dashes in its cell are signs of items.
    dashes: Vec<bool>,
    /// The first column with a text, which has the labels.
    first: usize,
}

/// Whether two lines stand on one baseline.
fn level(a: &Piece, b: &Piece) -> bool {
    (a.y - b.y).abs() < 0.4 * a.em.max(b.em)
}

/// Whether some lines stand on one baseline.
fn beside(lines: &[Piece]) -> bool {
    lines.windows(2).any(|w| level(&w[0], &w[1]))
}

/// Whether a drawn row looks like several rows: three texts at least stand in it, and all have as many
/// lines, two or more.
pub fn several(row: &[Vec<Piece>]) -> bool {
    let mut lines = row.iter().map(Vec::len).filter(|n| *n > 0);
    let first = lines.next().unwrap_or(0);
    let (mut count, mut same) = (1, true);
    for n in lines {
        count += 1;
        same &= n == first;
    }
    first > 1 && same && count > 2
}

/// Whether two numbers stand beside each other in a drawn cell, as those of several columns do.
pub fn values_beside(cell: &[Piece]) -> bool {
    let number = |line: &Piece| Shown::of(&line.text()) == Shown::Number;
    (cell.windows(2)).any(|w| level(&w[0], &w[1]) && number(&w[0]) && number(&w[1]))
}

/// Whether a sign stands before the items of a list and is no value, as crosses and ticks can be.
fn bullet(c: char) -> bool {
    "•▪●○■□◦‣·➢►▶❖".contains(c) || ('\u{e000}'..='\u{f8ff}').contains(&c)
}

/// Whether a field with this first word is an item of a list: a bullet stands before its words, or a
/// dash. A dash before a number is its sign.
fn begins_item(word: &str, field: &Cell) -> bool {
    word.starts_with(bullet)
        || word.starts_with(['-', '–', '—']) && {
            let words = cell_text(field);
            let words = words.trim_start().trim_start_matches(['-', '–', '—']);
            words.trim_start().starts_with(char::is_alphabetic)
        }
}

/// Whether a line is a dash.
fn dash(line: &Piece) -> bool {
    matches!(&line.bits[..], [bit] if matches!(bit.text.trim(), "-" | "–" | "—"))
}

/// Whether the dashes in a drawn cell are signs of items: nothing else ends before their words begin.
/// A dash below or above a number is a value.
fn listed(lines: &[Piece]) -> bool {
    let words = lines
        .windows(2)
        .filter(|w| dash(&w[0]) && level(&w[0], &w[1]));
    let start = words.map(|w| w[1].x0).fold(f32::MAX, f32::min);
    lines.iter().filter(|l| l.x1 < start).all(dash)
}

/// Whether a line goes on with another one beside it: as the words of an item behind its sign, as a
/// Chinese or Japanese word whose letters are set far apart, or behind one blank of such a font,
/// which is as wide as a letter. A dash is a sign only where the cell has `dashes` before its items,
/// and close to the words.
fn goes_on(a: &Piece, b: &Piece, dashes: bool) -> bool {
    let (left, right) = (a.text(), b.text());
    let (left, right) = (left.trim(), right.trim());
    let gap = (b.x0 - a.x1) / a.em.max(b.em);
    let bullets = !left.is_empty() && left.chars().all(bullet);
    let sign = bullets || dashes && gap < 3. && dash(a);
    sign && right.contains(char::is_alphabetic)
        || gap < 1.3 && left.ends_with(cjk) && right.starts_with(cjk)
        || (a.bits.last().zip(b.bits.first())).and_then(|(a, b)| paint::goes_on(a, b)) == Some(true)
}

/// Whether a text is the label of the last of these rows alone: it stands on their line, and they are the
/// only values below rows of names.
fn heads_values(label: &Cell, rows: &[Row]) -> bool {
    let number = |c: &&Cell| Shown::of(&cell_text(c)) == Shown::Number;
    let numbers = |row: &Row| row.cells.iter().filter(number).count();
    let Some((last, names)) = rows.split_last() else {
        return false;
    };
    numbers(last) * 2 > last.cells.len()
        && names.iter().all(|row| numbers(row) == 0)
        && matches!(&label.lines[..], [line] if last.cells.iter().all(|c| level(line, &c.lines[0])))
}

/// Puts texts into a row from left to right.
fn insert<'a>(row: &mut Row<'a>, cells: Vec<Cell<'a>>) {
    for c in cells {
        let at = row.cells.partition_point(|l| l.x0 < c.x0);
        row.cells.insert(at, c);
    }
}

fn first_word<'p>(line: &'p Piece) -> &'p str {
    line.bits[0].text.split_whitespace().next().unwrap_or("")
}

impl<'a, 'b> Drawn<'a, 'b> {
    pub fn new(
        fields: &'b [Vec<Piece<'a>>],
        xs: &'b [f32],
        ys: &'b [f32],
        merges: &'b [Merge],
    ) -> Self {
        let width = xs.len() - 1;
        let mut homes: Vec<usize> = (0..fields.len()).collect();
        for m in merges {
            let first = (m.row - 1) * width + m.column - 1;
            for row in 0..m.rowspan {
                homes[first + row * width..][..m.colspan].fill(first);
            }
        }
        let texts = |k: &usize| fields.iter().skip(*k).step_by(width).any(|c| !c.is_empty());
        Self {
            fields,
            xs,
            ys,
            merges,
            homes,
            dashes: fields.iter().map(|f| listed(f)).collect(),
            first: (0..width).find(texts).unwrap_or(0),
        }
    }

    fn width(&self) -> usize {
        self.xs.len() - 1
    }

    /// Whether two cells beside each other have several lines, or some cells have texts beside
    /// each other.
    pub fn crowded(&self) -> bool {
        (0..self.ys.len() - 1).any(|row| self.tall(row))
            || self.fields.iter().filter(|c| beside(c)).nth(1).is_some()
    }

    /// Whether two cells of a drawn row have several lines.
    fn tall(&self, row: usize) -> bool {
        let tall = |c: &&Vec<Piece>| c.windows(2).any(|w| !level(&w[0], &w[1]));
        let row = &self.fields[row * self.width()..][..self.width()];
        row.iter().filter(tall).nth(1).is_some()
    }

    /// How many of the drawn rows and columns have a text, and how many of them have room for one.
    pub fn filled(&self) -> [(usize, usize); 2] {
        let em = self.fields.iter().flatten().map(|l| l.em);
        let em = em.fold(f32::MAX, f32::min);
        let room = |at: &[f32]| at.windows(2).filter(|w| (w[0] - w[1]).abs() > em).count();
        let own = |lines: &Vec<Piece>| lines.iter().any(|l| !l.text().trim().is_empty());
        let rows = self
            .fields
            .chunks(self.width())
            .filter(|row| row.iter().any(own))
            .count();
        let texts = |k: &usize| self.fields.iter().skip(*k).step_by(self.width()).any(own);
        let columns = (0..self.width()).filter(texts).count();
        [(rows, columns), (room(self.ys), room(self.xs))]
    }

    /// The drawn row at a height, and the drawn cell of a field.
    fn row(&self, y: f32) -> usize {
        let at = self.ys.partition_point(|rule| *rule > y);
        at.saturating_sub(1).min(self.ys.len() - 2)
    }
    fn home(&self, c: &Cell) -> usize {
        let at = self.xs.partition_point(|rule| *rule <= (c.x0 + c.x1) * 0.5);
        let column = at.saturating_sub(1).min(self.width() - 1);
        self.homes[self.row(c.top()) * self.width() + column]
    }
    /// The width of the drawn cell at its first place.
    fn room(&self, home: usize) -> f32 {
        let column = home % self.width();
        let end = self.homes[home..].iter().take(self.width() - column);
        let end = column + end.take_while(|at| **at == home).count();
        self.xs[end] - self.xs[column]
    }

    /// The rows of the table from the top down, and whether no drawn row can hold several more. A
    /// cell that is drawn over several rows and has one text stands in the first of them.
    fn rows(&self) -> Option<(Vec<Row<'a>>, bool)> {
        let height = self.ys.len() - 1;
        let mut open = vec![false; height];
        let mut solid: Vec<(&Merge, Cell)> = Vec::new();
        let mut taken = vec![false; self.fields.len()];
        for m in self.merges.iter().filter(|m| m.rowspan > 1) {
            open[m.row - 1..m.row + m.rowspan - 2].fill(true);
            let at = (m.row - 1) * self.width() + m.column - 1;
            let lines = &self.fields[at];
            if !lines.is_empty() && !beside(lines) {
                solid.push((m, Cell::of(lines.clone())));
                taken[at] = true;
            }
        }
        // The rows between two rules that run over the whole width, and what shows them.
        let mut bands = Vec::new();
        let mut from = 0;
        for row in (0..height).filter(|&row| !open[row]) {
            let band = from..row + 1;
            from = row + 1;
            let cells = band.start * self.width()..band.end * self.width();
            let cells = cells.filter(|&at| !taken[at]);
            let mut pieces: Vec<Piece> = cells.flat_map(|at| &self.fields[at]).cloned().collect();
            pieces.sort_by_key(|p| p.painted().0);
            bands.push((band, self.painted(pieces)));
        }
        let first = |at: usize| bands.get(at).and_then(|(_, rows)| rows.as_ref()?.first());
        let signs = bands.iter().enumerate().map(|(at, (_, rows))| {
            let rows = rows.as_deref().unwrap_or_default();
            self.signs(rows, first(at + 1))
        });
        let signs: Vec<(usize, usize)> = signs.collect();
        let most = |(pairs, ends): (usize, usize)| ends * 3 >= pairs * 2;
        let sum = |a: (usize, usize), b: (usize, usize)| (a.0 + b.0, a.1 + b.1);
        let whole = most(signs.iter().copied().fold((0, 0), sum));
        let mut out: Vec<Row> = Vec::new();
        let mut sure = true;
        for ((band, rows), signs) in bands.into_iter().zip(signs) {
            match rows.filter(|_| whole || most(signs)) {
                Some(rows) => out.extend(rows),
                None => {
                    sure &= !band.clone().any(|row| self.tall(row));
                    out.extend(self.written(band, &taken)?);
                }
            }
        }
        for (m, mut cell) in solid {
            let within = m.row - 1..m.row - 1 + m.rowspan;
            let rows = out.iter().map(|r| self.row(r.top()));
            let mut first = rows.clone().position(|row| within.contains(&row))?;
            cell.rows = rows.filter(|row| within.contains(row)).count();
            // The first values can stand in one drawn row with the names above them. The drawn cell of
            // their label goes up to the top then, and covers no row of names.
            if cell.rows > m.rowspan && heads_values(&cell, &out[first..first + cell.rows]) {
                first += cell.rows - 1;
                cell.rows = 1;
            }
            let cells = &mut out[first].cells;
            let at = cells.partition_point(|c| c.x0 < cell.x0);
            cells.insert(at, cell);
        }
        Some((out, sure))
    }

    /// The rows that the paint shows in a part of the grid.
    fn painted(&self, pieces: Vec<Piece<'a>>) -> Option<Vec<Row<'a>>> {
        if pieces.iter().any(|p| !p.level()) {
            return None;
        }
        let groups = paint::groups(pieces);
        if paint::layered(&groups, true) || columns::stacked(&groups, false) {
            return None;
        }
        let mut out: Vec<Row> = Vec::new();
        for r in weave::rows(groups, true).0.into_iter().flat_map(|g| g.rows) {
            let (r, beside) = self.raised(out.last(), self.fields(r));
            // Each row begins below the one before it. A label in the middle of several rows is
            // painted with the first of them.
            if out
                .last()
                .is_some_and(|last| last.top() - r.top() < 0.45 * r.em())
            {
                return None;
            }
            match out.last_mut() {
                Some(last) if self.goes_on(last, &r.cells.iter().collect::<Vec<_>>()) => {
                    // One field from the sign of its first item to its last line.
                    let home = self.home(&r.cells[0]);
                    let at = last.cells.iter().position(|c| self.home(c) == home)?;
                    let own = last.cells[at..].iter().take_while(|c| self.home(c) == home);
                    let own = at..at + own.count();
                    let lines = last.cells.drain(own).chain(r.cells);
                    let field = Cell::of(lines.flat_map(|c| c.lines).collect());
                    last.cells.insert(at, field);
                    insert(last, beside);
                }
                Some(last) if self.staggered(last, &r) => insert(last, r.cells),
                _ => out.push(r),
            }
        }
        Some(out)
    }

    /// A row with the texts of one field in one cell.
    fn fields(&self, row: Row<'a>) -> Row<'a> {
        let mut parts: Vec<Vec<Cell>> = Vec::with_capacity(row.cells.len());
        for c in row.cells {
            let home = self.home(&c);
            match parts.last_mut() {
                Some(part)
                    if part.last().is_some_and(|last| {
                        self.home(last) == home
                            && goes_on(
                                &last.lines[last.lines.len() - 1],
                                &c.lines[0],
                                self.dashes[home],
                            )
                    }) =>
                {
                    part.push(c);
                }
                _ => parts.push(vec![c]),
            }
        }
        let whole = |mut part: Vec<Cell<'a>>| {
            if part.len() == 1 {
                return part.swap_remove(0);
            }
            Cell::of(part.into_iter().flat_map(|c| c.lines).collect())
        };
        Row {
            cells: parts.into_iter().map(whole).collect(),
        }
    }

    /// The pairs of rows in one drawn cell, and how many of these are surely no lines of fields that
    /// wrap. `next` is the first row behind the rule below them.
    fn signs(&self, rows: &[Row], next: Option<&Row>) -> (usize, usize) {
        let alone = rows.len() == 2;
        let pairs = rows.windows(2).enumerate().filter_map(|(at, w)| {
            let names = next.filter(|_| at + 2 == rows.len());
            let names = names.is_some_and(|next| self.names(&w[1], next));
            Some(self.ended(&w[0], &w[1], alone)? || names)
        });
        pairs.fold((0, 0), |(all, sure), ended| {
            (all + 1, sure + usize::from(ended))
        })
    }

    /// Whether texts beside each other in one drawn cell are names of columns: the row behind the
    /// rule below has one text under each of them.
    fn names(&self, row: &Row, next: &Row) -> bool {
        let below = self.texts(next);
        self.texts(row).iter().any(|(home, own)| {
            let column = home % self.width();
            let mut below = below.iter().filter(|(at, _)| *at % self.width() == column);
            own.len() > 1
                && below.any(|(_, below)| {
                    let mut pairs = own.iter().zip(below);
                    own.len() == below.len() && pairs.all(|(a, b)| a.x0 < b.x1 && b.x0 < a.x1)
                })
        })
    }

    /// The rows of a part of the grid as they are drawn.
    fn written(&self, band: Range<usize>, taken: &[bool]) -> Option<Vec<Row<'a>>> {
        let mut out = Vec::with_capacity(band.len());
        for row in band {
            let places = row * self.width()..(row + 1) * self.width();
            let places = places.filter(|&at| !taken[at] && !self.fields[at].is_empty());
            let cells: Vec<Cell> = places.map(|at| Cell::of(self.fields[at].clone())).collect();
            if cells.iter().any(|c| beside(&c.lines)) {
                return None;
            }
            if !cells.is_empty() {
                out.push(Row { cells });
            }
        }
        Some(out)
    }

    /// A row without the texts that stand higher than the others, and these texts, where the others go
    /// on with a field of the row before it. A value is painted behind the last line of the field that
    /// it stands beside, at the middle of its height.
    fn raised(&self, last: Option<&Row>, row: Row<'a>) -> (Row<'a>, Vec<Cell<'a>>) {
        let Some(last) = last else {
            return (row, Vec::new());
        };
        let homes: HashSet<usize> = last.cells.iter().map(|c| self.home(c)).collect();
        let shared = |c: &&Cell| homes.contains(&self.home(c));
        let (own, beside): (Vec<&Cell>, Vec<&Cell>) = row.cells.iter().partition(shared);
        let within = self.row(last.top());
        let higher = |c: &&Cell| {
            let line = &c.lines[c.lines.len() - 1];
            line.y > own[0].lines[0].y + 0.5 * line.em && self.row(c.top()) == within
        };
        if own.is_empty()
            || beside.is_empty()
            || !beside.iter().all(higher)
            || !self.goes_on(last, &own)
        {
            return (row, Vec::new());
        }
        let shared = |c: &Cell| homes.contains(&self.home(c));
        let (cells, beside) = row.cells.into_iter().partition(shared);
        (Row { cells }, beside)
    }

    /// Whether two rows are the fields of one that stand at different heights: they have no drawn
    /// cell in common, and no rule stands between them.
    fn staggered(&self, last: &Row, row: &Row) -> bool {
        let homes = last.cells.iter().chain(&row.cells).map(|c| self.home(c));
        let homes: Vec<usize> = homes.collect();
        let (above, below) = homes.split_at(last.cells.len());
        homes
            .iter()
            .all(|at| at / self.width() == homes[0] / self.width())
            && !below.iter().any(|at| above.contains(at))
    }

    /// Whether a row is one more line of a field in the row before it: words alone in a drawn cell
    /// that is as wide as the table or stands behind the labels, or an item of a list there.
    fn goes_on(&self, last: &Row, row: &[&Cell]) -> bool {
        let (c, words) = match row {
            [c] => (c, c),
            [sign, words] if columns::item(&cell_text(sign)) => (sign, words),
            _ => return false,
        };
        let home = self.home(c);
        let own = last.cells.iter().filter(|c| self.home(c) == home);
        let own: Vec<&Cell> = own.collect();
        let whole = self.room(home) == self.xs[self.width()] - self.xs[0];
        (home % self.width() > self.first || whole)
            && self.home(words) == home
            && match own[..] {
                [_] => true,
                [sign, _] => columns::item(&cell_text(sign)),
                _ => false,
            }
            && Shown::of(&cell_text(words)) == Shown::Text
    }

    /// The texts of a row in each drawn cell, without the sign of an item before its words.
    fn texts<'r>(&self, row: &'r Row<'a>) -> BTreeMap<usize, Vec<&'r Cell<'a>>> {
        let mut texts: BTreeMap<usize, Vec<&Cell>> = BTreeMap::new();
        for c in &row.cells {
            let own = texts.entry(self.home(c)).or_default();
            if own.len() == 1 && columns::item(&cell_text(own[0])) {
                own.clear();
            }
            own.push(c);
        }
        texts
    }

    /// Whether the texts that two rows have in the same drawn cells are fields of their own and not
    /// the lines of one that wraps: numbers below each other, texts beside each other, or a line
    /// behind which the next word would have fitted. For two rows `alone`, numbers in one column are
    /// not enough, because a label that wraps can have two of them: another field has to begin with
    /// figures or with the same word in both rows, or to end before its cell does. Chinese and
    /// Japanese labels are broken anywhere, and an item of a list shows nothing. `None` if a rule
    /// parts the rows.
    fn ended(&self, above: &Row, below: &Row, alone: bool) -> Option<bool> {
        let (first, second) = (self.texts(above), self.texts(below));
        let (mut shared, mut alike, mut numbers) = (0, 0, false);
        for (home, next) in &second {
            let Some(own) = first.get(home) else {
                continue;
            };
            if own.len() > 1 && next.len() > 1 {
                return Some(true);
            }
            shared += 1;
            let number = |c: &Cell| c.lines.len() == 1 && amount(&c.lines[0].text());
            if number(own[0]) && number(next[0]) {
                (alike, numbers) = (alike + 1, true);
                continue;
            }
            let (last, line) = (own[own.len() - 1], &next[0].lines[0]);
            let last = &last.lines[last.lines.len() - 1];
            let (before, word) = (first_word(&own[0].lines[0]), first_word(line));
            // Behind the labels, each item of a list begins a line of the same field.
            if home % self.width() > self.first && begins_item(word, next[0]) {
                continue;
            }
            let figure = |w: &str| w.starts_with(|c: char| c.is_ascii_digit());
            alike += usize::from(before == word || figure(before) && figure(word));
            let from = if own.len() > 1 { own[0].x0 } else { last.x0 };
            let width = last.x1 - from + 0.5 * line.em * word.chars().count() as f32;
            let anywhere = alone && word.contains(cjk);
            if !anywhere && self.room(*home) - width > 1.5 * line.em {
                return Some(true);
            }
        }
        (shared > 0).then_some(numbers && (!alone || alike > 1 || alike == shared))
    }

    /// The rows and columns that the paint shows.
    pub fn read(&self, rules: &Rules) -> Option<Found> {
        let (rows, sure) = self.rows()?;
        let (fields, merges) = table(&rows, self.xs, rules)?;
        let drawn: Vec<usize> = rows.iter().map(|r| self.row(r.top())).collect();
        let rows = fields.len();
        let (fields, merges) = wrapped(fields, merges, &drawn);
        Some(Found {
            fields,
            merges,
            rows,
            sure,
        })
    }
}

/// The table that some rows make between upright rules, with the first ones as its head.
fn table(rows: &[Row], walls: &[f32], rules: &Rules) -> Option<(Fields, Vec<Merge>)> {
    let (from, _) = columns::band(rows)?;
    let known = |more: usize| {
        let (above, body) = rows.split_at(more);
        columns::head(above, body, f32::MAX, rules, false) == more
    };
    let more = (from.max(1)..rows.len().min(from + 4)).filter(|&more| known(more));
    let mut tables = std::iter::once(0).chain(more).filter_map(|head| {
        let grid = columns::grid(rows, head, &rules.edges, (walls, true), |c: &Cell| {
            cell_text(c)
        });
        match grid? {
            Grid::Table(Body::Table(fields, merges)) => Some((fields, merges)),
            _ => None,
        }
    });
    tables.next()
}

/// A table whose head has the lines of its names in one row. `drawn` are the drawn rows around the
/// rows of the table. Names that wrap stand in one drawn row, those over several columns with all
/// their lines, and the first of them has fewer lines than others: rows would each begin with a
/// label.
fn wrapped(mut fields: Fields, mut merges: Vec<Merge>, drawn: &[usize]) -> (Fields, Vec<Merge>) {
    let value = |v: &String| Shown::of(v) == Shown::Number;
    let body = fields.iter().position(|row| row.iter().any(value));
    let wide = merges.iter().filter(|m| m.colspan > 1);
    let wide: HashSet<_> = wide.map(|m| (m.row, m.column, m.colspan)).collect();
    let (mut from, mut headed) = (0, false);
    let mut runs = Vec::new();
    for run in drawn.chunk_by(|a, b| a == b) {
        let rows = from..from + run.len();
        from = rows.end;
        let mut names = wide.iter().filter(|n| rows.contains(&(n.0 - 1)));
        // The first drawn row, or the next one below headings over several columns.
        let head = rows.start == 0 || headed;
        headed = head && names.clone().next().is_some();
        // Whether the other rows have the next line of a wide name there, or nothing.
        let alone = |&(_, column, count): &(usize, usize, usize)| {
            rows.clone().all(|row| {
                let mut places = fields[row][column - 1..][..count].iter();
                wide.contains(&(row + 1, column, count)) || places.all(String::is_empty)
            })
        };
        if (2..=4).contains(&run.len())
            && head
            && rows.end < fields.len()
            && body.is_none_or(|body| rows.end <= body)
            && names.all(alone)
            && rows.clone().any(|row| fields[row][0].is_empty())
        {
            runs.push(rows);
        }
    }
    for rows in runs.into_iter().rev() {
        let less = rows.len() - 1;
        let mut below = fields.drain(rows.start + 1..rows.end).collect::<Vec<_>>();
        for (k, name) in fields[rows.start].iter_mut().enumerate() {
            for line in below.iter_mut().map(|row| std::mem::take(&mut row[k])) {
                if !name.is_empty() && !line.is_empty() {
                    name.push_str(paint::wrap(name, &line));
                }
                name.push_str(&line);
            }
        }
        for m in &mut merges {
            let (first, end) = (m.row - 1, m.row - 1 + m.rowspan);
            let moved = |row: usize| match row {
                row if row <= rows.start => row,
                row if row < rows.end => rows.start,
                row => row - less,
            };
            let end = if end > rows.start && end < rows.end {
                rows.start + 1
            } else {
                moved(end)
            };
            m.row = moved(first) + 1;
            m.rowspan = end - moved(first);
        }
        merges.retain(|m| m.rowspan > 1 || m.colspan > 1);
        let mut seen = HashSet::new();
        merges.retain(|m| seen.insert((m.row, m.column)));
    }
    (fields, merges)
}
