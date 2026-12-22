//! What a workbook calls its cells: the words at the left of a row and the name above a column.
//!
//! In a table with a header, the columns at its left name the rows. A page without one, such as a
//! form or a report with lists side by side, is read row by row: words name the values at their
//! right, up to the next such words. Where it is open whether words name a value or only describe
//! the one before them, as a unit does, the cell has no name, because a wrong name is worse. Only
//! visible cells have one here, so that a hidden sheet never lends its words.
use super::{
    formula::{Token, pieces},
    layout::{Line, Table, cell_at, is_label},
    model::{Book, Cell, Kind, Sheet},
    rows::quote,
};
use calamine::Dimensions;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Visibility {
    Hidden,
    Mixed,
    Visible,
}

struct Concealed {
    lines: [Vec<u32>; 2],
    cells: Vec<(u32, u32)>,
}

/// Tables to look at for one cell. Where so many lie side by side, some cells stay without a name.
const NEAR: usize = 128;
/// Bytes of one label.
const LABEL: usize = 80;
/// Empty columns between a label and the cell that it speaks about.
const GAP: u32 = 2;
/// Rows to look at on each side of a cell for what its neighbours are.
const AROUND: usize = 32;

/// Where a table lies, and the last row of all tables up to it in this order.
struct Place {
    top: u32,
    bottom: u32,
    left: u32,
    right: u32,
    table: usize,
    reach: u32,
}

pub(super) struct Labels<'a> {
    pub book: &'a Book,
    tables: &'a [Vec<Table<'a>>],
    /// For each table, the columns whose words name its rows.
    keys: Vec<Vec<Vec<u32>>>,
    /// Vertical merges by sheet and column, ordered by their first row.
    merged: Vec<HashMap<u32, Vec<(u32, u32)>>>,
    /// For each table, the columns in its middle where another list begins.
    sides: Vec<Vec<Vec<u32>>>,
    /// The record layout, interruptions and source of each table's headings.
    headings: Vec<Vec<Headings>>,
    /// Figures about several records, placed alongside them for convenience.
    summaries: Vec<HashSet<(u32, u32)>>,
    places: Vec<Vec<Place>>,
    names: HashMap<String, usize>,
    concealed: Vec<Concealed>,
}

/// The words of a cell as a label. Dashes and dots are none.
pub(crate) fn label(text: &str) -> Option<String> {
    let words = quote(text, LABEL);
    let words = words.trim_end_matches([':', ' ']);
    let says = words.chars().any(char::is_alphanumeric);
    says.then(|| words.to_owned())
}

/// The words for one cell.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Name {
    /// The label of its row and the name of its column.
    pub row: Option<String>,
    pub column: Option<String>,
}

impl Name {
    /// What two cells have in common.
    pub fn common(self, other: &Name) -> Name {
        Name {
            row: self.row.filter(|row| other.row.as_ref() == Some(row)),
            column: self
                .column
                .filter(|name| other.column.as_ref() == Some(name)),
        }
    }

    /// This name behind another one, without the row or the column that both have.
    pub fn behind(self, other: &Name) -> Name {
        let row = self.row.is_some() && self.row == other.row;
        let column = self.column.is_some() && self.column == other.column;
        match (row, column) {
            (true, false) if self.column.is_some() => Name { row: None, ..self },
            (false, true) if self.row.is_some() => Name {
                column: None,
                ..self
            },
            _ => self,
        }
    }

    /// Both in one, with the row first.
    pub fn say(&self) -> Option<String> {
        match (&self.row, &self.column) {
            (Some(row), Some(column)) if row != column => Some(format!("{row} · {column}")),
            (Some(one), _) | (_, Some(one)) => Some(one.clone()),
            _ => None,
        }
    }
}

/// The columns at the left that name the rows: the first ones whose words, taken together, are
/// different in the rows. A column of groups, such as `North` for all its products, does
/// not say which row is meant, so that the next column belongs to the name as well. Behind columns
/// of words this can also be one of years or dates.
fn keys(table: &Table<'_>) -> Vec<u32> {
    if table.header.is_empty() {
        return Vec::new();
    }
    let body = || table.lines[table.body..].iter().take(2 * AROUND);
    let mut columns: Vec<u32> = Vec::new();
    for &column in table.columns.iter().take(table.labels.max(3)) {
        let cells = body().filter_map(|line| cell_at(line, column));
        let (words, all) = cells.fold((0, 0), |(words, all), cell| {
            (words + usize::from(is_label(cell)), all + 1)
        });
        // A run of labels ends at the first data column. A text on the
        // far side could be a unit, a status or the start of a second list.
        if 2 * words <= all {
            break;
        }
        columns.push(column);
    }
    let mut names = vec![String::new(); body().count()];
    let mut best = (0, 0);
    for (i, &column) in columns.iter().enumerate() {
        for (name, line) in names.iter_mut().zip(body()) {
            if let Some(cell) = cell_at(line, column) {
                name.push('\n');
                name.push_str(table.sheet.shown(cell).trim());
            }
        }
        let own: HashSet<_> = names.iter().filter(|name| !name.is_empty()).collect();
        best = best.max((own.len(), columns.len() - i));
        // Even one repeated or missing group label leaves two records
        // indistinguishable. Stop only when the next field cannot help.
        if own.len() == names.len() {
            break;
        }
    }
    columns.truncate(columns.len() + 1 - best.1.max(1));
    columns
}

/// Columns in the middle of a table whose words name the values at their right, because the table
/// is several lists under one header. Such a list has the heading of the first one again, or its
/// heading stands over the words and the values together, as that of the first list does, or the
/// words are different ones in most of the rows.
fn sides(table: &Table<'_>) -> Vec<u32> {
    let count = table.columns.len();
    if table.header.is_empty() || count < 4 {
        return Vec::new();
    }
    let mut filled = vec![(0usize, 0usize); count];
    let body = || table.lines[table.body..].iter().take(2 * AROUND);
    for cell in body().flat_map(|line| line.cells) {
        let (words, all) = &mut filled[table.position(cell.column)];
        *words += usize::from(cell.kind == Kind::Text);
        *all += 1;
    }
    let words = |i: usize| 2 * filled[i].0 > filled[i].1;
    let values = |i: usize| filled[i].1 > 0 && !words(i);
    let different = |i: usize| {
        let cells = body().filter_map(|line| cell_at(line, table.columns[i]));
        let own: HashSet<_> = cells.map(|cell| table.sheet.shown(cell).trim()).collect();
        2 * own.len() > filled[i].1
    };
    let header = &table.lines[table.header.clone()];
    let named = |i: usize| {
        let mut lines = header.iter();
        lines.any(|line| cell_at(line, table.columns[i]).is_some())
    };
    let Some(first) = (0..count).find(|&i| values(i)) else {
        return Vec::new();
    };
    let opens = |&i: &usize| {
        let again = table.names[..first].contains(&table.names[i]);
        let over = || {
            let alike = !named(first) || table.names[i] == table.names[i + 1];
            !named(i + 1) && (alike || different(i))
        };
        // A second run of distinct named records between numerical columns
        // can start a new list even with no blank column between the lists.
        words(i) && values(i + 1) && named(i) && (again || over() || different(i))
    };
    let found = (first + 1..count - 1).filter(opens);
    found.map(|i| table.columns[i]).collect()
}

mod headings;
mod lists;
use headings::Headings;

/// A sum of the cells directly above it can finish a column. A sum
/// inside a larger calculation does not establish such a boundary.
fn subtotal(sheet: &Sheet, cell: &Cell) -> bool {
    let Some(formula) = sheet.formula(cell.row, cell.column) else {
        return false;
    };
    let mut tokens = pieces(sheet.expression(formula));
    let Some((Token::Function(name), _)) = tokens.next() else {
        return false;
    };
    if !name.eq_ignore_ascii_case("SUM") {
        return false;
    }
    let Some((Token::Mark('('), _)) = tokens.next() else {
        return false;
    };
    let Some((
        Token::Place {
            sheet: None,
            first,
            last,
        },
        _,
    )) = tokens.next()
    else {
        return false;
    };
    matches!(tokens.next(), Some((Token::Mark(')'), _)))
        && tokens.next().is_none()
        && [first, last].iter().all(|c| {
            c.column.is_some_and(|col| col.at == cell.column)
                && c.row.is_some_and(|row| row.at < cell.row)
        })
        && first.row != last.row
}

/// Does the formula read its own column above the gap? Such a subtotal
/// still refers to that column even if its row stands apart from the body.
fn totals(sheet: &Sheet, row: u32, column: u32, above: u32) -> bool {
    let Some(formula) = sheet.formula(row, column) else {
        return false;
    };
    pieces(sheet.expression(formula)).any(|(token, _)| {
        let Token::Place {
            sheet: None,
            first,
            last,
        } = token
        else {
            return false;
        };
        first.row != last.row
            && [first, last].iter().all(|c| {
                c.column.is_some_and(|col| col.at == column) && c.row.is_some_and(|r| r.at <= above)
            })
    })
}

/// A statistic reading a whole set that includes its row cannot be
/// attributed to that record. A share, rank or change that also reads
/// this row separately has direct evidence of which record it describes.
fn summaries(sheet: &Sheet) -> HashSet<(u32, u32)> {
    let mut summaries = HashSet::new();
    let mut derived = Vec::new();
    for f in &sheet.formulas {
        let (row, column) = (f.row, f.column);
        if sheet.repeats(f)
            || sheet
                .formula(row + 1, column)
                .is_some_and(|below| sheet.repeats(below))
        {
            continue;
        }
        let mut covers = false;
        let mut same = false;
        let mut other = false;
        let mut plus = true;
        let mut added = None;
        let mut source = None;
        let mut vertical = true;
        for (token, _) in pieces(sheet.expression(f)) {
            let Token::Place {
                sheet: qualifier,
                first,
                last,
            } = token
            else {
                plus &= matches!(token, Token::Mark('+' | ' ' | '(' | ')'));
                continue;
            };
            if qualifier.is_some_and(|name| {
                !super::parts::unquoted(name)
                    .is_some_and(|name| name.eq_ignore_ascii_case(&sheet.name))
            }) {
                plus = false;
                vertical = false;
                continue;
            }
            let ((top, left), (bottom, right)) = super::calculations::span(first, last);
            if top != bottom {
                covers |= top <= row && row <= bottom;
                plus = false;
                vertical = false;
                continue;
            }
            same |= top == row;
            other |= top != row;
            plus &= left == right && *added.get_or_insert(left) == left;
            vertical &= left == column && right == column;
            if vertical && top != row {
                source = Some((top, left))
            }
        }
        if (covers && !same) || (plus && same && other && added != Some(column)) {
            summaries.insert((row, column));
        } else if vertical
            && !same
            && let Some(source) = source
        {
            derived.push(((row, column), source));
        }
    }
    // A ratio of two statistics in that same column is still a figure
    // about the list. Only follow a direct input, without walking chains.
    for (place, source) in derived {
        if summaries.contains(&source) {
            summaries.insert(place);
        }
    }
    summaries
}

impl<'a> Labels<'a> {
    /// `tables` has the tables of each sheet of the book.
    pub fn new(book: &'a Book, tables: &'a [Vec<Table<'a>>]) -> Self {
        let places = tables.iter().map(|tables| {
            let place = |(i, table): (usize, &Table<'a>)| Place {
                top: table.lines[0].row,
                bottom: table.lines[table.lines.len() - 1].row,
                left: table.columns[0],
                right: table.columns[table.columns.len() - 1],
                table: i,
                reach: 0,
            };
            let mut places: Vec<_> = tables.iter().enumerate().map(place).collect();
            places.sort_by_key(|place| (place.top, place.left));
            let mut reach = 0;
            for place in &mut places {
                reach = reach.max(place.bottom);
                place.reach = reach;
            }
            places
        });
        let names = book.sheets.iter().enumerate();
        let sides = tables
            .iter()
            .map(|tables| tables.iter().map(sides).collect());
        let keys = tables
            .iter()
            .map(|tables| tables.iter().map(keys).collect());
        let merged = tables
            .iter()
            .map(|tables| {
                let mut columns = HashMap::<u32, Vec<(u32, u32)>>::new();
                for area in tables.iter().flat_map(|table| &table.merges) {
                    if area.start.1 == area.end.1 && area.start.0 < area.end.0 {
                        columns
                            .entry(area.start.1)
                            .or_default()
                            .push((area.start.0, area.end.0));
                    }
                }
                for spans in columns.values_mut() {
                    spans.sort_unstable();
                }
                columns
            })
            .collect();
        let headings = tables
            .iter()
            .map(|tables| tables.iter().map(|t| Headings::new(book, t)).collect())
            .collect();
        Self {
            book,
            tables,
            concealed: book
                .sheets
                .iter()
                .map(|sheet| {
                    let lines = book
                        .hidden
                        .get(&sheet.name)
                        .map(|h| h.sorted())
                        .unwrap_or_default();
                    let mut cells: Vec<_> = sheet.concealed.iter().copied().collect();
                    cells.sort_unstable();
                    Concealed { lines, cells }
                })
                .collect(),
            keys: keys.collect(),
            merged,
            sides: sides.collect(),
            headings,
            summaries: book.sheets.iter().map(summaries).collect(),
            places: places.collect(),
            names: names
                .map(|(i, sheet)| (sheet.name.to_lowercase(), i))
                .collect(),
        }
    }

    /// The position of a visible sheet. Excel does not distinguish capitals.
    pub fn sheet(&self, name: &str) -> Option<usize> {
        match self.names.get(name) {
            Some(i) => Some(*i),
            None => self.names.get(&name.to_lowercase()).copied(),
        }
    }

    /// A concealed cell cannot supply a name, a rule, a note or evidence.
    pub fn hides(&self, index: usize, (row, column): (u32, u32)) -> bool {
        let sheet = &self.book.sheets[index];
        self.book
            .hidden
            .get(&sheet.name)
            .is_some_and(|hidden| hidden.contains(row, column))
            || sheet.concealed.contains(&(row, column))
    }

    /// Count hidden axes by their endpoints. Neither the first cell nor
    /// the two corners establish visibility of a whole list.
    pub fn visibility(&self, index: usize, area: Dimensions) -> Visibility {
        let (first, last) = (area.start, area.end);
        if first == last {
            return if self.hides(index, first) {
                Visibility::Hidden
            } else {
                Visibility::Visible
            };
        }
        let sheet = &self.book.sheets[index];
        if self.book.hidden.get(&sheet.name).is_some_and(|h| h.unclear) {
            return Visibility::Hidden;
        }
        let concealed = &self.concealed[index];
        let mut mixed = false;
        let mut visible = 1u64;
        for (lines, (a, b)) in concealed
            .lines
            .iter()
            .zip([(first.0, last.0), (first.1, last.1)])
        {
            let hidden = lines.partition_point(|&n| n <= b) - lines.partition_point(|&n| n < a);
            mixed |= hidden > 0;
            visible *= u64::from(b - a + 1) - hidden as u64;
        }
        if visible == 0 {
            return Visibility::Hidden;
        }
        let cells = &concealed.cells;
        let begin = cells.partition_point(|&c| c < first);
        let end = cells.partition_point(|&c| c <= last);
        // A sparse rectangular range can intersect many unrelated masked
        // columns. When visibility cannot be proved, never call it complete.
        if end - begin > NEAR {
            return Visibility::Mixed;
        }
        let masked = cells[begin..end]
            .iter()
            .filter(|(_, c)| (first.1..=last.1).contains(c))
            .count();
        if masked as u64 >= visible {
            Visibility::Hidden
        } else if mixed || masked > 0 {
            Visibility::Mixed
        } else {
            Visibility::Visible
        }
    }

    /// The position of the table that a cell belongs to.
    pub fn position(&self, sheet: usize, row: u32, column: u32) -> Option<usize> {
        let places = &self.places[sheet];
        let end = places.partition_point(|place| place.top <= row);
        let found = places[..end]
            .iter()
            .rev()
            .take(NEAR)
            .take_while(|place| place.reach >= row)
            .find(|p| p.bottom >= row && (p.left..=p.right).contains(&column))?;
        Some(found.table)
    }

    pub fn get(&self, sheet: usize, table: usize) -> &'a Table<'a> {
        &self.tables[sheet][table]
    }

    /// The words of a cell as a label.
    fn words(sheet: &Sheet, cell: &Cell) -> Option<String> {
        label(sheet.shown(cell))
    }

    /// What a remark about a cell is about: its own words, or else its name.
    pub fn about(&self, sheet: usize, row: u32, column: u32) -> Option<String> {
        let own = &self.book.sheets[sheet];
        let cell = own.at(row, column).filter(|cell| cell.kind == Kind::Text);
        let words = cell.and_then(|cell| Self::words(own, cell));
        words.or_else(|| self.name(sheet, row, column).say())
    }

    /// A hidden column can contain the real key of an adjoining list.
    /// A label on its far side cannot name a record on this side.
    fn start(&self, sheet: usize, column: u32) -> u32 {
        let hidden = &self.concealed[sheet].lines[1];
        let n = hidden.partition_point(|&c| c < column);
        hidden[..n].last().map_or(0, |&c| c + 1)
    }

    /// Hidden periods can lie between the only row label and the dates
    /// of a report. Only a run of data before the gap points to another list.
    fn separated(&self, sheet: usize, position: usize, column: u32) -> bool {
        let table = self.get(sheet, position);
        let start = self.start(sheet, column);
        start > table.columns[0]
            && table.columns.partition_point(|&col| col < start)
                > self.keys[sheet][position].len().max(1)
    }

    /// What the workbook calls a cell.
    pub fn name(&self, sheet: usize, row: u32, column: u32) -> Name {
        let mut name = self.found(sheet, row, column);
        if name.row.is_some() {
            // Where each cell of a row shows `N/A`, the first of them names none of the others.
            let own = &self.book.sheets[sheet];
            let shown = own.at(row, column).and_then(|cell| Self::words(own, cell));
            name.row = name.row.filter(|row| Some(row) != shown.as_ref());
        }
        name
    }

    fn found(&self, sheet: usize, row: u32, column: u32) -> Name {
        let own = &self.book.sheets[sheet];
        let Some(position) = self.position(sheet, row, column) else {
            return Name {
                row: self.beside(sheet, row, column),
                column: None,
            };
        };
        let table = self.get(sheet, position);
        let at = table.lines.partition_point(|line| line.row < row);
        if self.separated(sheet, position, column) {
            return Name::default();
        }
        let line = table.lines.get(at).filter(|line| line.row == row);
        if table.header.is_empty() {
            return Name {
                row: line.and_then(|l| {
                    let label = self.before(table, at, column)?;
                    if self.summaries[sheet].contains(&(row, column)) {
                        // This check can only withdraw a proposed name.
                        return Self::aside(table, l, column).filter(|own| *own == label);
                    }
                    Some(label)
                }),
                column: self.above(table, at, row, column),
            };
        }
        let i = table.position(column);
        let known = table.columns.get(i) == Some(&column);
        if at < table.header.end {
            return Name::default();
        }
        // A grouped list and a neighbouring list can share the same
        // formatted header line. Use the words in this row to check where
        // the current record starts, independently of the first table.
        let local =
            line.and_then(|line| self.local(table, at, line, column, &self.keys[sheet][position]));
        let side = self.sides[sheet][position].iter();
        let side = side.rev().find(|&&side| side < column);
        let headings = &self.headings[sheet][position];
        let end = headings.end;
        let hidden = &self.concealed[sheet].lines[0];
        let last_header = table.lines[table.header.end - 1].row;
        let interrupted = hidden
            .get(hidden.partition_point(|&r| r <= last_header))
            .is_some_and(|&r| r < row);
        let report = headings.continues;
        let apart = || {
            interrupted
                || (end < table.lines.len()
                    && at >= end
                    && !totals(own, row, column, table.lines[end - 1].row))
        };
        let name = known
            .then(|| {
                self.inner(table, at, row, column, side.copied())
                    .or_else(|| {
                        (!apart() && (at >= end || self.connected(table, at, column, report)))
                            .then(|| self.primary(sheet, position, column))
                            .flatten()
                    })
            })
            .flatten();
        let mut name = Name {
            row: None,
            column: name.filter(|name| !name.is_empty()),
        };
        if known && i < self.keys[sheet][position].len() && at < end {
            return name;
        }
        // A number in its own column that combines records from other
        // rows is not a property of whichever row it happens to sit on.
        if self.summaries[sheet].contains(&(row, column)) {
            // A label directly beside a figure can still name it when
            // it starts a separate list after the records at the left.
            if name.column.is_none() {
                name.row = line.and_then(|l| Self::aside(table, l, column));
            }
            return name;
        }
        name.row = line.and_then(|line| {
            if let Some(local) = local {
                return local;
            }
            if let Some(&side) = side {
                if let Some(cell) = cell_at(line, side).filter(|cell| cell.kind == Kind::Text) {
                    return Self::words(own, cell);
                }
                return self.leading(table, &self.keys[sheet][position], line, side, column);
            }
            self.row_label(sheet, position, row, column)
        });
        name
    }

    /// A statistic can have its own caption immediately to the left.
    /// A field in the preceding record cannot serve as that caption.
    fn aside(table: &Table<'a>, line: &Line<'a>, column: u32) -> Option<String> {
        let label = cell_at(line, column.checked_sub(1)?)?;
        let own = label.kind == Kind::Text
            && (table.header.is_empty() || label.column > table.columns[0])
            && label
                .column
                .checked_sub(1)
                .is_none_or(|c| table.sheet.row(line.row, c, c).is_empty());
        own.then(|| Self::words(table.sheet, label))?
    }

    /// Reject a heading if the column changes from a run of labels or
    /// units into numbers. A few missing values do not interrupt the
    /// surrounding records, and a single text can stand for a number.
    fn connected(&self, table: &Table<'a>, at: usize, column: u32, report: bool) -> bool {
        if at <= table.body {
            return true;
        }
        let current = table.lines.get(at).and_then(|line| cell_at(line, column));
        let number = current.is_none_or(|c| c.kind != Kind::Text);
        let mut text = false;
        let mut data = false;
        let mut next = table.lines.get(at).map(|line| line.at);
        for line in table.lines[table.body..at].iter().rev().take(AROUND) {
            if !report
                && (next.is_some_and(|n| n > line.at + 1)
                    || (line.cells.len() > 1
                        && current.is_some()
                        && table
                            .sheet
                            .row(line.row, column.saturating_sub(1), column + 1)
                            .is_empty()))
            {
                return false;
            }
            next = Some(line.at);
            if let Some(cell) = cell_at(line, column) {
                if number && cell.kind == Kind::Text {
                    if self.heads(cell, None)
                        && matches!(
                            headings::source(
                                self.book,
                                table,
                                table.lines.partition_point(|l| l.row < line.row)
                            ),
                            headings::Source::Own
                        )
                        && line
                            .cells
                            .iter()
                            .take(AROUND)
                            .filter(|c| self.heads(c, None))
                            .take(2)
                            .count()
                            >= 2
                    {
                        return false;
                    }
                    text = true;
                } else if cell.kind != Kind::Text {
                    data |= text;
                }
            }
        }
        if !text || data {
            return true;
        }
        // A numerical body at the top is stronger evidence than a run of
        // ordinary text values in the middle of the same uninterrupted grid.
        table.lines[table.body..at]
            .iter()
            .take(AROUND)
            .filter_map(|l| cell_at(l, column))
            .next()
            .is_some_and(|c| c.kind != Kind::Text)
    }

    /// A run of text after numbers can begin another list. A unique key
    /// can name that list. Repeated units or uncertain boundaries cannot.
    fn local(
        &self,
        table: &Table<'a>,
        at: usize,
        line: &Line<'a>,
        column: u32,
        keys: &[u32],
    ) -> Option<Option<String>> {
        let end = line.cells.partition_point(|c| c.column < column);
        let cells = &line.cells[..end];
        let near = cells
            .iter()
            .rev()
            .take(AROUND)
            .find(|c| c.kind == Kind::Text)?;
        if near.column <= keys.last().copied().unwrap_or(table.columns[0]) {
            return None;
        }
        let before = cells.partition_point(|c| c.column < near.column);
        let previous = cells[..before].iter().rev().take(AROUND);
        let after_values = previous.clone().any(|c| c.kind != Kind::Text);
        if !after_values
            && !keys.is_empty()
            && cells
                .first()
                .is_some_and(|cell| cell.column == table.columns[0] && !self.heads(cell, None))
        {
            return None;
        }
        if self.heads(near, None) {
            return Some(None);
        }
        if after_values {
            match self.list(table, at, near, column) {
                lists::Key::First => {
                    return Some(self.leading(table, keys, line, near.column, column));
                }
                lists::Key::Unknown => return Some(None),
                lists::Key::Own => {
                    if self
                        .leading(table, keys, line, near.column, column)
                        .is_some()
                    {
                        return Some(None);
                    }
                    return Some(Self::words(table.sheet, near));
                }
            }
        }
        let points = |other: &Line<'a>| {
            cell_at(other, near.column).filter(|c| c.kind == Kind::Text && !self.heads(c, None))
        };
        let words = table.sheet.shown(near).trim();
        let mut repeated = false;
        let mut differs = false;
        for other in table.lines[at.saturating_sub(AROUND)..]
            .iter()
            .take(2 * AROUND + 1)
        {
            if let Some(cell) = points(other)
                && cell.row != near.row
            {
                if table.sheet.shown(cell).trim() == words {
                    repeated = true;
                } else {
                    differs = true;
                }
            }
        }
        if differs && !repeated {
            return Some(Self::words(table.sheet, near));
        }
        Some(None)
    }

    /// The columns whose words together name a row of the table around this cell.
    pub fn keys(&self, sheet: usize, row: u32, column: u32) -> &[u32] {
        let Some(position) = self.position(sheet, row, column) else {
            return &[];
        };
        let sides = &self.sides[sheet][position];
        match self.separated(sheet, position, column) || sides.iter().any(|&side| side < column) {
            true => &[],
            false => &self.keys[sheet][position],
        }
    }

    /// The word of a row in one of these columns.
    pub fn key(&self, sheet: usize, row: u32, column: u32, key: usize) -> Option<String> {
        let key = *self.keys(sheet, row, column).get(key)?;
        self.label(sheet, row, key)
    }

    /// Only an actual merge permits a blank cell to inherit a group label.
    fn label(&self, sheet: usize, row: u32, key: u32) -> Option<String> {
        let own = &self.book.sheets[sheet];
        let cell = own.at(row, key).or_else(|| {
            let spans = self.merged[sheet].get(&key)?;
            let end = spans.partition_point(|&(from, _)| from <= row);
            let &(from, to) = spans[..end].last()?;
            own.at(from, key).filter(|_| row <= to)
        })?;
        is_label(cell).then(|| Self::words(own, cell))?
    }

    /// The words in front of a value on a page without a header.
    fn before(&self, table: &Table<'a>, at: usize, column: u32) -> Option<String> {
        let line = &table.lines[at];
        let prior = line.cells.partition_point(|cell| cell.column < column);
        // Labels are local. A sequence of remarks between numbers offers
        // no evidence for a label beyond the neighbourhood already sampled.
        let mut cells = &line.cells[prior.saturating_sub(AROUND)..prior];
        let own = cell_at(line, column).filter(|cell| cell.kind == Kind::Text);
        if let Some(own) = own
            && cells.last()?.kind != Kind::Text
            && self.names_rest(table, at, own) != Some(false)
        {
            // Words behind a value can be a label themselves.
            return None;
        }
        if own.is_some()
            && let [.., label, value] = cells
            && label.kind == Kind::Text
            && value.kind == Kind::Text
            && value.column == label.column + 1
            && !table.sheet.shown(value).trim_end().ends_with(':')
        {
            // Right behind a label stands its text, which names nothing itself.
            return None;
        }
        loop {
            let near = cells.iter().rposition(|cell| cell.kind == Kind::Text)?;
            let first = prior <= AROUND && cells[..near].iter().all(|cell| cell.kind == Kind::Text);
            if !first && cells[..near].iter().any(|c| c.kind == Kind::Text) {
                match self.list(table, at, &cells[near], column) {
                    lists::Key::First => {
                        cells = &cells[..near];
                        continue;
                    }
                    lists::Key::Unknown => return None,
                    lists::Key::Own => return Self::words(table.sheet, &cells[near]),
                }
            }
            if first || self.names_rest(table, at, &cells[near])? {
                return Self::words(table.sheet, &cells[near]);
            }
            cells = &cells[..near];
        }
    }

    /// Whether words behind a value name what follows them, as they do in the second of two lists
    /// side by side. Then each row has other words, or an empty column parts them from the first
    /// list. Units and remarks come back in other rows. Nothing where neither is to be seen.
    fn names_rest(&self, table: &Table<'a>, at: usize, cell: &Cell) -> Option<bool> {
        let lines = &table.lines;
        let near = |next: &&Line<'a>| next.row.abs_diff(cell.row) <= AROUND as u32;
        let up = lines[..at].iter().rev().take_while(near);
        let (mut words, mut different, mut apart) = (0, HashSet::new(), true);
        for line in up.chain(lines[at..].iter().take_while(near)) {
            let Some(other) = cell_at(line, cell.column) else {
                continue;
            };
            apart = apart && cell_at(line, cell.column.wrapping_sub(1)).is_none();
            if other.kind == Kind::Text {
                words += 1;
                different.insert(table.sheet.shown(other).trim().to_lowercase());
            }
        }
        match different.len() {
            n if n == words && (apart || words > 2) => Some(true),
            n if 2 * n <= words => Some(false),
            _ => apart.then_some(true),
        }
    }

    /// The name right above the values of a column on a page without a header. Behind a label in
    /// another look stands its value, such as a `no` above a number in a form.
    fn above(&self, table: &Table<'a>, at: usize, row: u32, column: u32) -> Option<String> {
        let (i, cell) = self.crown(table, at, row, column)?;
        let cells = table.lines[i].cells;
        let left = cells.iter().rev().find(|other| other.column < column);
        let name = left.is_none_or(|left| left.kind != Kind::Text || self.alike(left, cell));
        name.then(|| Self::words(table.sheet, cell))?
    }

    fn alike(&self, one: &Cell, other: &Cell) -> bool {
        let (one, other) = (self.book.look(one), self.book.look(other));
        (one.bold, one.fill) == (other.bold, other.fill)
    }

    /// The text above the values of a column, and its line. It looks different from the first of
    /// them, for a word between numbers is a value like they are.
    fn crown(
        &self,
        table: &Table<'a>,
        at: usize,
        row: u32,
        column: u32,
    ) -> Option<(usize, &'a Cell)> {
        let own = table.lines.get(at).filter(|line| line.row == row);
        let mut below = own.and_then(|line| cell_at(line, column));
        let mut next = row;
        for (i, line) in table.lines[..at].iter().enumerate().rev().take(AROUND) {
            if next - line.row != 1 {
                return None;
            }
            next = line.row;
            let Some(cell) = cell_at(line, column) else {
                // An adjacent list can keep the sheet busy through a gap
                // in this one. Do not reuse a more distant inner heading.
                if table
                    .sheet
                    .row(line.row, column.saturating_sub(1), column + 1)
                    .is_empty()
                {
                    return None;
                }
                continue;
            };
            if cell.kind == Kind::Text {
                return self.heads(cell, below).then_some((i, cell));
            }
            if !table.sheet.formulas.is_empty() && subtotal(table.sheet, cell) {
                return None;
            }
            below = Some(cell);
        }
        None
    }

    /// The name of a column in a line of names below the header, where a list in the table goes on
    /// with other columns. All cells of the list up to this one are names there.
    fn inner(
        &self,
        table: &Table<'a>,
        at: usize,
        row: u32,
        column: u32,
        side: Option<u32>,
    ) -> Option<String> {
        let (i, cell) = self.crown(table, at, row, column)?;
        let first = side.unwrap_or(table.columns[0]);
        let names = table.lines[i].cells;
        let end = names.partition_point(|other| other.column < column);
        let beside = names[..end].last().is_some_and(|other| {
            other.column >= first && other.kind == Kind::Text && self.alike(other, cell)
        });
        let line = i >= table.header.end && beside;
        (line && matches!(headings::source(self.book, table, i), headings::Source::Own))
            .then(|| Self::words(table.sheet, cell))?
    }

    /// Whether a cell looks like the name of the one below it.
    fn heads(&self, cell: &Cell, below: Option<&Cell>) -> bool {
        let look = self.book.look(cell);
        let other = below.map(|below| self.book.look(below));
        (look.bold || look.fill.is_some())
            && other.is_none_or(|other| (other.bold, other.fill) != (look.bold, look.fill))
    }

    /// The text at the left of a cell that stands outside of the tables. A text that has one in
    /// front of it as well is the value of that one and names nothing.
    fn beside(&self, index: usize, row: u32, column: u32) -> Option<String> {
        let sheet = &self.book.sheets[index];
        let before = |column: u32| {
            let left = sheet.row(row, column.saturating_sub(GAP + 1), column.checked_sub(1)?);
            left.last().filter(|cell| cell.kind == Kind::Text)
        };
        // A check with an empty result stands outside the visible grid.
        // If it reads this row of the adjoining table, use that record's
        // key. Its last word may just be a status or a unit.
        let start = column
            .saturating_sub(GAP + 1)
            .max(self.start(index, column));
        let left = sheet.row(row, start, column.checked_sub(1)?).last()?;
        if let Some(position) = self.position(index, row, left.column) {
            let table = self.get(index, position);
            if !table.header.is_empty() && table.columns.len() > 1 {
                let formula = sheet.formula(row, column)?;
                let reads = pieces(sheet.expression(formula)).any(|(token, _)| {
                    let Token::Place {
                        sheet: None,
                        first,
                        last,
                    } = token
                    else {
                        return false;
                    };
                    [first, last].iter().all(|c| {
                        c.row.is_some_and(|r| r.at == row)
                            && c.column
                                .is_some_and(|c| table.columns.binary_search(&c.at).is_ok())
                    })
                });
                if !reads {
                    return None;
                }
                return self.row_label(index, position, row, column);
            }
        }
        let cell = before(column)?;
        (before(cell.column).is_none()).then(|| Self::words(sheet, cell))?
    }

    /// The text that a reader sees next to cells without a certain name, and on which side of it
    /// they are: at the left of a single row, or on top of a single column. It only says where the
    /// cells are, which is true also where it names something else.
    pub fn landmark(
        &self,
        index: usize,
        first: (u32, u32),
        last: (u32, u32),
    ) -> Option<(&'static str, String)> {
        let sheet = &self.book.sheets[index];
        let seen = |row: u32, column: u32| match self.hides(index, (row, column)) {
            true => Err(()),
            false => Ok(sheet.at(row, column)),
        };
        // A typed text, and no result of a formula, which can be a value like all others.
        let text =
            |cell: &Cell| cell.kind == Kind::Text && sheet.formula(cell.row, cell.column).is_none();
        let before = |column: u32| {
            let near = (1..=(GAP + 1).min(column)).find_map(|n| match seen(first.0, column - n) {
                Ok(None) => None,
                Ok(Some(cell)) if text(cell) => Some(Some((n, cell))),
                _ => Some(None),
            });
            near.flatten()
        };
        // A text behind another one is the value of that one.
        let left = || before(first.1).filter(|(_, cell)| before(cell.column).is_none());
        let above = || {
            let (mut below, mut empty) = (sheet.at(first.0, first.1), 0);
            for n in 1..=(AROUND as u32).min(first.0) {
                let row = first.0 - n;
                let Some(cell) = seen(row, first.1).ok()? else {
                    empty += 1;
                    if empty > GAP {
                        return None;
                    }
                    continue;
                };
                if !text(cell) {
                    (below, empty) = (Some(cell), 0);
                    continue;
                }
                // Among the values of a column a text is one of them. Its heading stands on top or
                // looks different. In a form a text in another look than its label is a value too.
                let top = row == 0 || matches!(seen(row - 1, first.1), Ok(None));
                let label = sheet.row(row, first.1.saturating_sub(1), first.1);
                let value = matches!(label, [label, own] if label.kind == Kind::Text && !self.alike(label, own));
                return ((top || self.heads(cell, below)) && !value).then_some((n, cell));
            }
            None
        };
        let beside = (first.0 == last.0).then(left).flatten();
        let over = (first.1 == last.1).then(above).flatten();
        let (side, cell) = match (beside, over) {
            (Some((a, cell)), over) if over.is_none_or(|(b, _)| a <= b) => ("right of", cell),
            (_, Some((_, cell))) => ("below", cell),
            _ => return None,
        };
        Some((side, Self::words(sheet, cell)?))
    }

    fn row_label(&self, sheet: usize, position: usize, row: u32, column: u32) -> Option<String> {
        let words: Vec<_> = self.keys[sheet][position]
            .iter()
            .take_while(|&&key| key < column)
            .filter_map(|&key| self.label(sheet, row, key))
            .collect();
        (!words.is_empty()).then(|| words.join(" · "))
    }

    /// The name of a column between two rows, or of a whole one. Where several tables lie there, it
    /// is the one that all of them give it.
    pub fn column(&self, sheet: usize, column: u32, first: u32, last: u32) -> Option<String> {
        let places = &self.places[sheet];
        let start = places.partition_point(|place| place.reach < first);
        let over =
            |place: &&Place| place.bottom >= first && (place.left..=place.right).contains(&column);
        let below = places[start..].iter().take_while(|place| place.top <= last);
        let mut found: Option<String> = None;
        for (n, place) in below.enumerate() {
            if n == NEAR {
                return None;
            }
            if !over(&place) {
                continue;
            }
            let table = self.get(sheet, place.table);
            let at = table.lines.partition_point(|line| line.row < first);
            match self.heading(sheet, place.table, at, column) {
                Some(name) if found.as_ref().is_none_or(|found| *found == name) => {
                    found = Some(name);
                }
                Some(_) => return None,
                None => {
                    let rows = table.lines[at..].iter().take_while(|line| line.row <= last);
                    let mut cells = rows.take(AROUND).filter_map(|line| cell_at(line, column));
                    if cells.any(|cell| cell.kind != Kind::Text) {
                        return None;
                    }
                }
            }
        }
        found
    }

    /// The last row above the cells of a column where a table names its columns, for cells between
    /// two rows.
    fn head(&self, sheet: usize, column: u32, first: u32, last: u32) -> Option<u32> {
        let places = self.places[sheet].iter().take(NEAR);
        let mut heads = places
            .filter(|place| place.bottom >= first && place.top <= last)
            .filter(|place| (place.left..=place.right).contains(&column))
            .filter_map(|place| {
                let table = self.get(sheet, place.table);
                Some(table.lines[table.header.clone()].last()?.row)
            });
        let head = heads.next()?;
        heads.next().is_none().then_some(head)
    }

    /// A missing measurement can make a second block in the layout.
    /// Follow only a proved continuation of the column directly above.
    fn primary(&self, sheet: usize, mut position: usize, column: u32) -> Option<String> {
        for _ in 0..AROUND {
            let table = self.get(sheet, position);
            let i = table.position(column);
            if table.columns.get(i) != Some(&column) {
                return None;
            }
            match self.headings[sheet][position].source {
                headings::Source::Own => return Some(table.told(i, LABEL)),
                headings::Source::Unknown => return None,
                headings::Source::Previous(row) => {
                    let prior = self.position(sheet, row, column)?;
                    if prior == position {
                        return None;
                    }
                    let other = self.get(sheet, prior);
                    // A hidden adjacent field can conceal the second
                    // distinct heading needed to prove this is a record.
                    if other.columns[0] != table.columns[0]
                        || other.columns.last() > table.columns.last()
                        || self.separated(sheet, prior, column)
                        || self.start(sheet, column) > table.columns[0]
                        || self.concealed[sheet].lines[1]
                            .binary_search(&(column + 1))
                            .is_ok()
                    {
                        return None;
                    }
                    if other.lines.partition_point(|l| l.row < row)
                        >= self.headings[sheet][prior].end
                    {
                        return None;
                    }
                    position = prior;
                }
            }
        }
        None
    }

    /// What a table calls a column, for cells that begin at this line.
    fn heading(&self, sheet: usize, position: usize, at: usize, column: u32) -> Option<String> {
        let table = self.get(sheet, position);
        // Unlike row labels, the heading of a range lies on its own
        // column. A hidden adjoining key cannot obscure a direct heading.
        if self.separated(sheet, position, column) {
            let head = table.lines[table.header.clone()]
                .iter()
                .rev()
                .find_map(|line| cell_at(line, column))?;
            return (at < self.headings[sheet][position].end && head.kind == Kind::Text)
                .then(|| Self::words(table.sheet, head))?;
        }
        if table.header.is_empty() {
            // The cells can begin with their own name.
            let cell = cell_at(table.lines.get(at)?, column)?;
            let below = table
                .lines
                .get(at + 1)
                .and_then(|line| cell_at(line, column));
            return match cell.kind == Kind::Text && below.is_some() && self.heads(cell, below) {
                true => Self::words(table.sheet, cell),
                false => self.above(table, at, cell.row, column),
            };
        }
        let i = table.position(column);
        table.columns.get(i).filter(|&&c| c == column)?;
        let inner = table.lines.get(at).and_then(|line| {
            let side = self.sides[sheet][position].iter();
            let side = side.rev().find(|&&side| side < column);
            self.inner(table, at, line.row, column, side.copied())
        });
        let name = inner.or_else(|| {
            (at < self.headings[sheet][position].end)
                .then(|| self.primary(sheet, position, column))
                .flatten()
        })?;
        (!name.is_empty()).then_some(name)
    }
}

impl crate::workflows::Names for Labels<'_> {
    fn cell(&self, sheet: &str, row: u32, column: u32) -> Option<String> {
        let sheet = self.sheet(sheet)?;
        if self.hides(sheet, (row, column)) {
            return None;
        }
        // The words of a row can change when the macro runs, a heading stays.
        let Name { row, column } = self.name(sheet, row, column);
        column.or(row).map(super::calculations::apart)
    }
    fn column(&self, sheet: &str, column: u32, rows: Option<(u32, u32)>) -> Option<(String, u32)> {
        let sheet = self.sheet(sheet)?;
        let (first, last) = match rows {
            Some(rows) => rows,
            None => {
                let over = |place: &&Place| (place.left..=place.right).contains(&column);
                let place = self.places[sheet].iter().filter(over);
                let bottom = place.map(|place| place.bottom).max()?;
                (bottom, bottom)
            }
        };
        let name = Labels::column(self, sheet, column, first, last)?;
        let head = self.head(sheet, column, first, last)?;
        Some((super::calculations::apart(name), head))
    }
}
