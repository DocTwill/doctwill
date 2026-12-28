//! What the rows of a sheet are: titles, headers, sections and data.
//!
//! The file proves some headers: Excel tables, filters, frozen rows and rows repeated on every
//! printed page. Elsewhere the rows have to tell. A header names its columns in text, years or
//! dates, and differs from the rows below it: in its look, or because numbers follow. Where the look
//! proves nothing, the rules of `load()` find the names above values. A table without any has no
//! header, and a column is called by its letter.
use super::{
    super::bands::{self, Names},
    model::{Book, Cell, Kind, Look, Sheet},
    regions::{Part, SPACER, above_names, groups_names, heads, is_counted_title, parts},
    rows::clip,
};
use crate::folders;
use calamine::Dimensions;
use doctwill_core::{Merge, Shown, scripts};
use doctwill_renderers::{
    Behind, Beside, Header, are_digits, counts_item, fields_beside, form_above, names_beside,
    numbers_above,
};
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    ops::Range,
};

/// Rows to look at when the first ones and the typical ones are compared.
const TOP: usize = 12;
const SAMPLE: usize = 48;
/// A title is at most this many rows above its table.
const TITLE_GAP: u32 = 4;
/// A header has at most this many lines.
pub(super) const NAMES: usize = 6;
pub(super) const TITLE_ROWS: usize = 8;
pub(super) const TITLE_BYTES: usize = 300;
/// A title has at most this many lines.
pub(super) const TITLE_LINES: usize = 4;
/// The name of a column has at most this many characters.
const SHORT: usize = 80;
/// Bytes of the name of a column for which there is room everywhere.
const LONG: usize = 80;

/// Places that name the header of a table, from the parts of the sheet.
#[derive(Default)]
pub(crate) struct Marks {
    /// The range of an Excel table or a filter whose first row is its header.
    pub tables: Vec<Dimensions>,
    /// The ranges of Excel tables and pivot tables, in the order of their first columns.
    pub lists: Vec<Dimensions>,
    /// The first and last row that repeat on every printed page.
    pub printed: Option<(u32, u32)>,
    pub frozen: u32,
}

#[derive(Clone, Copy)]
pub(crate) struct Line<'a> {
    pub row: u32,
    /// Its place among the rows of its block, where those that nobody sees are left out.
    pub at: u32,
    pub cells: &'a [Cell],
}

/// Merged ranges over the top rows of a table, where its header is.
#[derive(Default)]
struct Spans(Vec<(u32, u32, u32, (u32, u32))>);

impl Spans {
    /// Merged ranges never overlap, so that each row has them in order.
    fn new(merges: &[Dimensions], last: u32) -> Self {
        let mut spans = Vec::new();
        for m in merges.iter().filter(|m| m.start.0 <= last) {
            for row in m.start.0..=m.end.0.min(last).min(m.start.0 + 8) {
                spans.push((row, m.start.1, m.end.1, m.start));
            }
        }
        spans.sort_unstable();
        Self(spans)
    }

    /// The first cell of the range that lies over this position.
    fn over(&self, row: u32, column: u32) -> Option<(u32, u32)> {
        let i = self
            .0
            .partition_point(|&(r, c, ..)| (r, c) <= (row, column));
        let &(r, _, right, start) = self.0.get(i.checked_sub(1)?)?;
        (r == row && right >= column).then_some(start)
    }
}

/// One table of a sheet, or a run of text that has no columns.
pub(crate) struct Table<'a> {
    pub sheet: &'a Sheet,
    pub columns: Vec<u32>,
    /// Rows with at least one cell.
    pub lines: Vec<Line<'a>>,
    pub merges: Vec<Dimensions>,
    spans: Spans,
    /// Text above the table that says what it is, from the outside in.
    pub titles: Vec<&'a Cell>,
    /// The title of the sheet, where it stands above this table too and other tables between them.
    pub over: Vec<&'a Cell>,
    /// How many cells at the start of the header are titles as well and name no column.
    fields: usize,
    /// Positions in `lines`.
    pub header: Range<usize>,
    /// The lines of the header of a table further up, where only that one names these columns.
    pub above: Vec<Line<'a>>,
    /// A name for each column, empty where the sheet has none.
    pub names: Vec<String>,
    /// How many bytes each long name has in common with the start of another one.
    alike: Vec<usize>,
    /// How many columns at the left tell the rows apart.
    pub labels: usize,
    /// The first line with data.
    pub body: usize,
}

impl<'a> Table<'a> {
    /// The lines that name the columns.
    pub fn headers(&self) -> &[Line<'a>] {
        match self.header.is_empty() {
            true => &self.above,
            false => &self.lines[self.header.clone()],
        }
    }

    /// The line of names of a table that holds nothing else: words, years or dates side by side, with no
    /// more above them than a title or a unit, as in `United Kingdom | 2015 = 100`.
    fn only_names(&self) -> Option<&Line<'a>> {
        let (names, above) = self.lines.split_last()?;
        let name =
            |cell: &Cell| is_label(cell) && !self.sheet.shown(cell).trim_end().ends_with(':');
        let few = |line: &Line<'_>| 2 * line.cells.len() <= names.cells.len();
        let alone = above.len() <= TITLE_LINES && above.iter().all(few);
        (alone
            && names.cells.len() > 1
            && names.cells.iter().all(name)
            && !doctwill_core::titles::form_line(
                names.cells.iter().map(|cell| self.sheet.plain(cell)),
            ))
        .then_some(names)
    }

    /// What the columns hold in these lines.
    fn kinds(&self, lines: &[Line<'_>]) -> Vec<(u32, u8)> {
        let mut kinds: Vec<_> = self.columns.iter().map(|&column| (column, 0)).collect();
        for cell in lines.iter().flat_map(|line| line.cells) {
            kinds[self.position(cell.column)].1 |= match cell.kind {
                Kind::Text => bands::TEXT,
                Kind::Number if is_year(cell) => bands::YEAR,
                Kind::Number => bands::NUMBER,
                Kind::Date => bands::DATE,
                _ => bands::OTHER,
            };
        }
        kinds
    }

    pub fn position(&self, column: u32) -> usize {
        self.columns.partition_point(|&c| c < column)
    }

    /// The columns, by place, that a merged area covers.
    pub fn places(&self, merge: &Dimensions) -> Range<usize> {
        self.position(merge.start.1)..self.position(merge.end.1 + 1)
    }

    /// Whether a column has a name, and another one than the column before it.
    pub fn is_apart(&self, i: usize) -> bool {
        let name = &self.names[i];
        !name.is_empty() && (i == 0 || *name != self.names[i - 1])
    }

    /// The name of a column in at most so many bytes. A longer one has no end, or no middle where
    /// another column begins with the same words: only what follows them tells the two apart.
    pub fn name(&self, i: usize, most: usize) -> String {
        let name = &self.names[i];
        match self.alike.get(i) {
            Some(&alike) if name.len() > most && alike > most / 2 => {
                without_middle(name, most, alike)
            }
            _ => clip(name, most),
        }
    }

    /// The same in words about the table, where a local file is named without its folders.
    pub fn told(&self, i: usize, most: usize) -> String {
        match folders::text(&self.names[i]) {
            Cow::Owned(short) => clip(&short, most),
            Cow::Borrowed(_) => self.name(i, most),
        }
    }

    fn set_names(&mut self, names: Vec<String>) {
        self.alike = alike(&names);
        self.names = names;
    }
}

/// How many bytes each name has in common with the start of another one that is not the same, with
/// marks for the tags of raised text. Nothing where all of them have room everywhere.
fn alike(names: &[String]) -> Vec<usize> {
    if names.iter().all(|name| name.len() <= LONG) {
        return Vec::new();
    }
    let names: Vec<_> = names.iter().map(|name| scripts::untagged(name)).collect();
    let mut order: Vec<_> = (0..names.len()).collect();
    order.sort_by_key(|&i| &names[i]);
    let mut alike = vec![0; names.len()];
    // In this order the one with the longest common start stands next to a name.
    let same = |a: &usize, b: &usize| names[*a] == names[*b];
    let groups: Vec<_> = order.chunk_by(same).collect();
    for pair in groups.windows(2) {
        let (a, b) = (&names[pair[0][0]], &names[pair[1][0]]);
        let common = a.bytes().zip(b.bytes()).take_while(|(a, b)| a == b).count();
        for &i in pair[0].iter().chain(pair[1]) {
            alike[i] = common.max(alike[i]);
        }
    }
    alike
}

/// The start of a long name, and its end or what comes after the bytes that another begins with.
fn without_middle(name: &str, most: usize, alike: usize) -> String {
    let start = clip(name, most / 3);
    let room = most.saturating_sub(start.len() + 1);
    // No tag is cut in two where a mark stands for it.
    let marks = scripts::untagged(name);
    let Some(tail) = marks.len().checked_sub(room) else {
        return clip(name, most);
    };
    let name = &*marks;
    let border = |mut at: usize| {
        while !name.is_char_boundary(at) {
            at -= 1;
        }
        at
    };
    let differs = border(alike);
    let word = name[..differs].rfind(' ').map_or(0, |space| space + 1);
    let differs = if word > most / 3 { word } else { differs };
    let end = border(tail);
    if end > differs {
        return format!("{start} {}", clip(&scripts::tagged(&name[differs..]), room));
    }
    let next = name[end..differs].find(' ');
    let next = next.filter(|_| !name[..end].ends_with(' '));
    let rest = &name[end + next.map_or(0, |space| space + 1)..];
    format!("{start} {}", scripts::tagged(rest))
}

fn is_year(cell: &Cell) -> bool {
    cell.kind == Kind::Number
        && cell.number.fract() == 0.0
        && (1900.0..=2100.0).contains(&cell.number)
}

/// Text, a year or a date, which is what headers are made of.
pub(super) fn is_label(cell: &Cell) -> bool {
    matches!(cell.kind, Kind::Text | Kind::Date) || is_year(cell)
}

/// The cells of a line in these columns, and so many of those before them.
fn cells_in<'a>(line: &Line<'a>, left: u32, right: u32, before: usize) -> &'a [Cell] {
    let from = line.cells.partition_point(|cell| cell.column < left);
    let to = line.cells.partition_point(|cell| cell.column <= right);
    &line.cells[from.saturating_sub(before)..to]
}

/// Words, years and dates, as names of columns are.
fn header_like(line: &Line<'_>) -> bool {
    line.cells.iter().all(is_label)
}

/// Whether these are three or more numbers that rise by the same step. They can begin again.
fn is_scale(numbers: impl Iterator<Item = f64>) -> bool {
    let numbers: Vec<_> = numbers.collect();
    let Some(length) = (1..numbers.len())
        .find(|&at| numbers[at] <= numbers[at - 1])
        .or(Some(numbers.len()))
        .filter(|&length| length > 2)
    else {
        return false;
    };
    let step = numbers[1] - numbers[0];
    let even = |pair: &[f64]| (pair[1] - pair[0] - step).abs() <= step * 1e-6;
    numbers
        .chunks(length)
        .all(|part| part[0] == numbers[0] && part.windows(2).all(even))
}

/// The words of a title but the short ones, which any two texts can have in common.
fn words(title: &str) -> HashSet<String> {
    let words = title.split(|c: char| !c.is_alphabetic());
    let words = words.filter(|word| word.chars().count() > 3);
    words.map(str::to_lowercase).collect()
}

/// Whether a program stored this amount as a text: a number with decimals or with groups of digits, as
/// `14.549,81` and `5,000` are. `12` and `1.1` are none.
fn is_amount(sheet: &Sheet, cell: &Cell) -> bool {
    let text = sheet.plain(cell).trim();
    // Most names have no digit at all, and no amount is this long.
    if cell.kind != Kind::Text || text.len() > 64 || !text.contains(char::is_numeric) {
        return false;
    }
    let signs: Vec<_> = text.chars().collect();
    let parted = signs.windows(4).any(|four| {
        let sign = four[1].is_whitespace() || ".,'’٫٬".contains(four[1]);
        sign && [four[0], four[2], four[3]].iter().all(|c| c.is_numeric())
    });
    parted && Shown::of(text) == Shown::Number
}

/// The amounts among these cells of a line that are texts, if they are at least half of the cells behind
/// the first one.
pub(super) fn amounts<'a>(sheet: &Sheet, cells: &'a [Cell]) -> Vec<&'a Cell> {
    let amounts: Vec<_> = cells.iter().filter(|c| is_amount(sheet, c)).collect();
    if 2 * amounts.len() + 1 < cells.len() {
        return Vec::new();
    }
    amounts
}

/// Whether these amounts of line `at` are values, and no names such as `3.11 | 3.12`, which have words or
/// real numbers below them.
pub(super) fn are_values(sheet: &Sheet, lines: &[Line<'_>], at: usize, amounts: &[&Cell]) -> bool {
    !amounts.is_empty() && among_values(lines, at, amounts, |cell| is_amount(sheet, cell))
}

/// Whether these cells of line `at` stand among values. At least half of the next cells below them are
/// such texts, too, or there are none, or values stand right above at least half of them.
fn among_values(
    lines: &[Line<'_>],
    at: usize,
    cells: &[&Cell],
    stored: impl Fn(&Cell) -> bool,
) -> bool {
    let near = lines[at + 1..]
        .iter()
        .take_while(|line| line.at <= lines[at].at + NAMES as u32);
    let next = |cell: &&Cell| near.clone().find_map(|line| cell_at(line, cell.column));
    let (mut same, mut all) = (0, 0);
    for cell in cells.iter().filter_map(next) {
        same += usize::from(stored(cell));
        all += 1;
    }
    let above = lines[..at].last();
    let above = above.filter(|line| line.at + 1 == lines[at].at);
    let value = |cell: &Cell| !is_label(cell) || stored(cell);
    let known = |line: &Line<'_>| {
        let above = cells.iter().filter_map(|cell| cell_at(line, cell.column));
        2 * above.filter(|cell| value(cell)).count() >= cells.len()
    };
    2 * same >= all || above.is_some_and(known)
}

struct Reader<'a, 'b> {
    book: &'a Book,
    sheet: &'a Sheet,
    marks: &'b Marks,
}

/// The tables of a sheet in reading order.
pub(crate) fn tables<'a>(book: &'a Book, sheet: &'a Sheet, marks: &Marks) -> Vec<Table<'a>> {
    let reader = Reader { book, sheet, marks };
    let mut found: Vec<Table<'a>> = Vec::new();
    // Titles wait for the table below them. Without one they are text of their own.
    let mut waiting: Vec<Table<'a>> = Vec::new();
    for block in &sheet.blocks {
        let top = block.rows.first().copied().unwrap_or(0);
        let last = |table: &Table<'_>| table.lines[table.lines.len() - 1].row;
        while waiting.first().is_some_and(|t| top - last(t) > TITLE_GAP) {
            found.push(waiting.remove(0));
        }
        let parts = parts(book, sheet, &marks.lists, block);
        let alone = parts.len() == 1;
        let mut tables = Vec::new();
        let read = parts
            .into_iter()
            .flat_map(|part| reader.read(part, &block.merges));
        for table in read {
            if alone && reader.is_title(&table) {
                waiting.push(table);
            } else {
                tables.push(table);
            }
        }
        if !tables.is_empty() {
            let outer: Vec<_> = waiting
                .drain(..)
                .flat_map(|title| title.lines)
                .flat_map(|line| line.cells)
                .collect();
            for mut table in tables {
                let own = std::mem::take(&mut table.titles);
                table.titles = outer.iter().copied().chain(own).collect();
                found.push(table);
            }
        }
    }
    found.extend(waiting);
    reader.continued_pairs(&mut found);
    pass_names(&mut found);
    reader.physical_headers(&mut found);
    reader.pass_title(&mut found);
    reader.pass_cards(&mut found);
    reader.pass_labels(&mut found);
    found
}

/// Where a continuation omits every middle value, the original
/// header can still be established by two complete rows. Match
/// the label and value columns by position and keep forms separate.
fn sparse_after_table(above: &Table<'_>, here: &Table<'_>) -> bool {
    let [line] = here.lines.as_slice() else {
        return false;
    };
    let [label, value] = line.cells else {
        return false;
    };
    if above.header.is_empty()
        || above.columns.len() < 3
        || above.columns[0] != label.column
        || above.columns.last() != Some(&value.column)
        || label.kind != Kind::Text
        || value.kind != Kind::Number
        || is_year(value)
        || !here.merges.is_empty()
    {
        return false;
    }
    // Position alone also fits a separate field and its value.
    // An advancing label independently establishes the continuation.
    fn serial(s: &str) -> Option<(&str, u32)> {
        let s = s.trim();
        let prefix = s.trim_end_matches(|c: char| c.is_ascii_digit());
        if !prefix.contains(char::is_alphabetic) || prefix.trim_end().ends_with([':', '：']) {
            return None;
        }
        Some((prefix, s[prefix.len()..].parse().ok()?))
    }
    let Some((prefix, number)) = serial(here.sheet.plain(label)) else {
        return false;
    };
    let [.., first, last] = &above.lines[above.body..] else {
        return false;
    };
    [first, last].into_iter().zip([2, 1]).all(|(line, step)| {
        let cells = line.cells;
        cells.len() == above.columns.len()
            && cells[0].kind == Kind::Text
            && cells
                .last()
                .is_some_and(|c| c.kind == Kind::Number && !is_year(c))
            && serial(above.sheet.plain(&cells[0]))
                .is_some_and(|(start, n)| start == prefix && n.checked_add(step) == Some(number))
    })
}

/// Two adjacent single-record sections can supply the same evidence as
/// two complete sparse rows in one section. The shared header check
/// independently requires the exact physical left and right boundaries.
fn sparse_peers(tables: &[Table<'_>], at: usize) -> bool {
    let here = &tables[at];
    let eligible = |table: &Table<'_>| {
        let [line] = table.lines.as_slice() else {
            return false;
        };
        let [label, value] = line.cells else {
            return false;
        };
        table.header.is_empty()
            && table.columns.len() == 2
            && value.column > label.column + 1
            && label.kind == Kind::Text
            && value.kind == Kind::Number
            && !is_year(value)
            && !table.sheet.plain(label).trim_end().ends_with([':', '：'])
    };
    if !eligible(here) {
        return false;
    }
    let label = here.sheet.plain(&here.lines[0].cells[0]);
    [at.checked_sub(1), Some(at + 1)]
        .into_iter()
        .flatten()
        .filter_map(|i| tables.get(i))
        .any(|other| {
            eligible(other)
                && here.columns == other.columns
                && other.sheet.plain(&other.lines[0].cells[0]) != label
        })
}

/// Names the columns of the tables that only a header further up does, by the rules for `load()`.
fn pass_names(tables: &mut [Table<'_>]) {
    if tables.len() < 2 {
        return;
    }
    let mut names = Names::default();
    for at in 0..tables.len() {
        let table = &tables[at];
        let first = table.header.start;
        if !table.header.is_empty() {
            let own = table.kinds(&table.lines[table.header.end..]);
            let own = own.into_iter().zip(&table.names);
            let own = own.map(|((column, kinds), name)| (column, kinds, &**name));
            if names.add(at, own) {
                continue;
            }
            // A detached header with several tiers already has all its names. The
            // last line alone loses the groups and the labels merged down beside them.
            if table.header.len() > 1 && table.header.end == table.lines.len() {
                let headers = table.headers();
                let mut cells = headers.iter().flat_map(|line| line.cells);
                let named = table
                    .columns
                    .iter()
                    .copied()
                    .zip(&table.names)
                    .filter(|(_, name)| !name.is_empty());
                if cells.clone().all(is_label)
                    && named.clone().count() > 1
                    && !named
                        .clone()
                        .any(|(_, name)| name.trim_end().ends_with([':', '：']))
                {
                    let text = cells.any(|cell| cell.kind == Kind::Text);
                    names.alone(
                        at,
                        headers.last().unwrap().row,
                        text,
                        named.map(|(c, name)| (c, name.as_str())),
                    );
                    continue;
                }
            }
        }
        let head = table.lines[first..]
            .iter()
            .find(|line| line.cells.len() > 1);
        let text = |column| {
            let cell = head.and_then(|line| cell_at(line, column));
            cell.is_some_and(|cell| cell.kind == Kind::Text)
        };
        let body = &table.lines[first..];
        let mut kinds = table.kinds(&body[..body.len().min(SAMPLE)]);
        if kinds.iter().all(|(_, kinds)| kinds & bands::VALUES == 0) {
            kinds = table.kinds(body);
        }
        let rows = [0, table.lines.len() - 1].map(|line| table.lines[line].row);
        let repeats = |from: usize| {
            // Do not replace a local header or read a form as a continuation just
            // because its outer columns happen to line up with a wider table.
            let complete = |line: &&Line<'_>| {
                line.cells.len() == table.columns.len()
                    && !header_like(line)
                    && !table
                        .sheet
                        .plain(&line.cells[0])
                        .trim_end()
                        .ends_with([':', '：'])
            };
            table.header.is_empty()
                && head.is_some_and(|line| !header_like(line))
                && (body.iter().take(SAMPLE).filter(complete).nth(1).is_some()
                    || sparse_peers(tables, at)
                    || sparse_after_table(&tables[from], table))
        };
        let mut found = names.over(rows, &kinds, text, repeats);
        if let Some(line) = table.only_names() {
            let shown = |cell: &Cell| {
                let words = table.sheet.shown(cell).split_whitespace();
                (cell.column, words.collect::<Vec<_>>().join(" "))
            };
            let own: Vec<_> = line.cells.iter().map(shown).collect();
            let own = own.iter().map(|(column, name)| (*column, &**name));
            // Years and dates can be values as well.
            let text = line.cells.iter().any(|cell| cell.kind == Kind::Text);
            found = found.filter(|_| !text);
            names.alone(at, line.row, text, own);
        }
        if let Some((from, found)) = found {
            let from = &tables[from];
            let above = match from.only_names() {
                Some(line) if from.header.is_empty() => vec![*line],
                _ => from.headers().to_vec(),
            };
            let table = &mut tables[at];
            (table.header, table.body) = (first..first, first);
            table.above = above;
            table.set_names(found);
        }
    }
}

impl<'a> Reader<'a, '_> {
    fn look(&self, cell: &Cell) -> Look {
        self.book.look(cell)
    }

    /// Project the physical table's names only on an unnamed passage
    /// covering the same range. No second parse or copy of the body.
    fn physical_headers(&self, tables: &mut [Table<'a>]) {
        if self.sheet.continuations.is_empty() {
            return;
        }
        let area = |t: &Table<'_>| {
            [
                t.lines[0].row,
                t.lines[t.lines.len() - 1].row,
                t.columns[0],
                t.columns[t.columns.len() - 1],
            ]
        };
        let positions: HashMap<_, _> = tables
            .iter()
            .enumerate()
            .filter(|(_, t)| t.columns.len() >= 2)
            .map(|(i, t)| (area(t), i))
            .collect();
        for at in 0..tables.len() {
            let table = &tables[at];
            if table.columns.len() < 2 || !table.header.is_empty() || !table.above.is_empty() {
                continue;
            }
            let Some(link) = self.sheet.continuations.get(&area(table)) else {
                continue;
            };
            let body = &table.lines[table.body..];
            let records: Vec<_> = body
                .iter()
                .take(SAMPLE)
                .copied()
                .filter(|line| line.cells.len() >= 2)
                .collect();
            if records.is_empty()
                || records.iter().any(|line| {
                    self.sheet
                        .plain(&line.cells[0])
                        .trim_end()
                        .ends_with([':', '：'])
                })
            {
                continue;
            }
            let confirmed = records.iter().filter(|r| !header_like(r)).count();
            if confirmed == 0
                || confirmed == 1
                    && !records.iter().any(|r| {
                        r.cells
                            .iter()
                            .filter(|c| c.kind == Kind::Number && !is_year(c))
                            .nth(1)
                            .is_some()
                    })
            {
                continue;
            }
            let [_, _, left, right] = link.source;
            let above: Vec<_> = link
                .rows
                .iter()
                .enumerate()
                .map(|(i, &row)| Line {
                    at: i as u32,
                    row,
                    cells: self.sheet.row(row, left, right),
                })
                .collect();
            if above.iter().any(|r| r.cells.is_empty()) {
                continue;
            }
            // Two-column forms and lists need evidence on both sides.
            if link.fields.len() == 2 {
                let Some(&from) = positions.get(&link.source).filter(|&&i| i < at) else {
                    continue;
                };
                let origin = &tables[from];
                let [head] = above.as_slice() else {
                    continue;
                };
                let earlier: Vec<_> = origin
                    .lines
                    .iter()
                    .filter(|l| l.row > head.row && l.cells.len() >= 2)
                    .take(SAMPLE)
                    .copied()
                    .collect();
                if !self.matching_pairs(head, &earlier, &records) {
                    continue;
                }
            }
            let mut fields = link.fields.iter().peekable();
            let projected = table
                .columns
                .iter()
                .map(|&column| {
                    while fields.peek().is_some_and(|(c, _)| *c < column) {
                        fields.next();
                    }
                    fields
                        .next()
                        .filter(|(c, _)| *c == column)
                        .map(|(_, s)| s.clone())
                })
                .collect::<Option<Vec<_>>>();
            if let Some(fields) = projected {
                let table = &mut tables[at];
                table.above = above;
                table.set_names(fields);
            }
        }
    }

    fn matching_pairs(&self, head: &Line<'_>, rows: &[Line<'_>], later: &[Line<'_>]) -> bool {
        let words = |cell: &Cell| {
            let name = self.sheet.plain(cell).trim();
            cell.kind == Kind::Text
                && name.contains(char::is_alphabetic)
                && !name.ends_with([':', '：'])
        };
        let numbers = |column: usize, lines: &[Line<'_>]| {
            !lines.is_empty()
                && lines.iter().take(SAMPLE).all(|line| {
                    line.cells.len() == 2
                        && line.cells[column].kind == Kind::Number
                        && words(&line.cells[1 - column])
                })
        };
        head.cells.len() == 2
            && head.cells.iter().all(words)
            && (0..2).any(|i| {
                if !numbers(i, rows) || !numbers(i, later) {
                    return false;
                }
                if rows.len() >= 2 && later.len() >= 2 {
                    return true;
                }
                let word = |l: &Line<'_>| self.sheet.plain(&l.cells[1 - i]).trim();
                rows.iter().take(SAMPLE).all(|row| {
                    later
                        .iter()
                        .take(SAMPLE)
                        .all(|next| word(row) != word(next))
                })
            })
    }

    /// Two plain columns can be a list of fields. A second group of the same kind without
    /// its own names is evidence for a table. Each side needs a value in the
    /// same column and the sheet reader must confirm the names. A single
    /// row with the same key as the first group cannot confirm anything.
    fn continued_pairs(&self, tables: &mut [Table<'a>]) {
        // Keep only the most recent disjoint pairs. A table beside one
        // does not interrupt it. A table reaching into either column does.
        let mut pairs = BTreeMap::<u32, (u32, usize)>::new();
        for at in 0..tables.len() {
            let (above, below) = tables.split_at_mut(at);
            let next = &below[0];
            let (Some(&left), Some(&right)) = (next.columns.first(), next.columns.last()) else {
                continue;
            };
            let mut previous = None;
            while let Some((&start, &(end, owner))) = pairs.range(..=right).next_back()
                && end >= left
            {
                pairs.remove(&start);
                if (start, end) == (left, right) {
                    previous = Some(owner);
                }
            }
            if next.columns.len() != 2 {
                continue;
            }
            pairs.insert(left, (right, at));
            let Some(from) = previous else {
                continue;
            };
            let first = &mut above[from];
            if first.columns.len() != 2
                || first.columns != next.columns
                || !first.header.is_empty()
                || !next.header.is_empty()
                || first.lines.last().unwrap().row >= next.lines[0].row
            {
                continue;
            }
            let [head, rows @ ..] = &first.lines[first.body..] else {
                continue;
            };
            if !self.matching_pairs(head, rows, &next.lines[next.body..]) {
                continue;
            }
            let (header, merges) = self.as_loaded(first, first.body);
            let (_, names) = header.read(&merges, 0, None);
            if names == [1] {
                first.header = first.body..first.body + 1;
                first.body += 1;
                self.name_columns(first);
                self.count_labels(first);
            }
        }
    }

    /// The title above the first table of a sheet is that of the sheet. It stands above the tables
    /// further down too, until a title comes that is not in smaller type. So does a text that stands
    /// alone in the same look and place. It takes over if the two have a word in common, as `Part I` and
    /// `Part II` do, and can be the line for a signature if not. A text right on the first table is the
    /// title of that table alone where another one stands apart above it. In the right half of a table
    /// further down begins a date, the number of an annex or an approval, and no title.
    fn pass_title(&self, tables: &mut [Table<'a>]) {
        let several = |table: &Table<'_>| {
            table.columns.len() > 1 && table.lines.len() > 1 || !table.header.is_empty()
        };
        let mut below = tables.iter_mut();
        let first = below.find(|table| !table.titles.is_empty() || several(table));
        let Some(first) = first.filter(|first| !first.titles.is_empty()) else {
            return;
        };
        let (top, end) = (first.lines[0].row, first.lines[first.lines.len() - 1].row);
        let place = |cell: &Cell| (cell.row, cell.column);
        let mut known: Vec<_> = first.titles.iter().map(|cell| place(cell)).collect();
        let mut title = first.titles.clone();
        let outer = title.partition_point(|cell| cell.row < top);
        let count = if outer > 0 { outer } else { title.len() };
        title.truncate(count.min(TITLE_LINES));
        let size = |cell: &Cell| self.look(cell).size;
        for table in below {
            let next = &table.lines[0].cells[0];
            let like = |old: &&Cell| {
                self.alike(old, next) && next.column <= old.column && size(next) >= size(old)
            };
            if self.stands_out(next) && title.iter().all(like) && self.is_title(table) {
                let said = words(self.sheet.plain(next));
                let akin = |old: &&Cell| !words(self.sheet.plain(old)).is_disjoint(&said);
                if !title.iter().any(akin) {
                    return;
                }
                title = table.lines.iter().flat_map(|line| line.cells).collect();
                known = title.iter().map(|cell| place(cell)).collect();
                continue;
            }
            let same = |cell: &Cell| known.contains(&place(cell));
            let others = table.titles.iter().filter(|cell| !same(cell));
            if let Some(largest) = others.map(|cell| size(cell)).max() {
                title.retain(|cell| size(cell) > largest);
            }
            if title.is_empty() {
                return;
            }
            // One beside the first table can be without a title.
            let beside = outer == 0 && table.lines[0].row <= end;
            if beside || !several(table) || table.titles.iter().any(|cell| same(cell)) {
                continue;
            }
            let (left, right) = (table.columns[0], *table.columns.last().unwrap());
            let half = left + (right - left).div_ceil(2);
            let over = title.iter().copied().filter(|cell| cell.column <= half);
            table.over = over.collect();
        }
    }

    /// Two titles with the same look can be titles of separate cards. Require the same
    /// sequence of different tables below both before carrying either title down. Compare
    /// the words themselves even where a small unstyled table reads as pairs of fields.
    fn pass_cards(&self, tables: &mut [Table<'a>]) {
        if tables.len() < 4 {
            return;
        }
        let mut starts: Vec<_> = (0..tables.len())
            .filter(|&i| !tables[i].titles.is_empty())
            .collect();
        starts.push(tables.len());
        let line = |i: usize| tables[i].lines.iter().find(|line| line.cells.len() > 1);
        let same = |i, j| {
            let (Some(a), Some(b)) = (line(i), line(j)) else {
                return false;
            };
            a.cells.len() == b.cells.len()
                && a.cells.iter().zip(b.cells).all(|(a, b)| {
                    a.column == b.column
                        && is_label(a)
                        && is_label(b)
                        && self.sheet.plain(a) == self.sheet.plain(b)
                })
        };
        let follows = |i: usize| {
            let last = tables[i - 1].lines.last().unwrap().row;
            let next = tables[i].lines[0].row;
            last < next && next - last <= TITLE_GAP
        };
        let mut give = Vec::new();
        for group in starts.windows(3) {
            let (a, b, end) = (group[0], group[1], group[2]);
            if b - a < 2 || end - b < 2 {
                continue;
            }
            let (left, right) = (
                *tables[a].titles.last().unwrap(),
                *tables[b].titles.last().unwrap(),
            );
            if left.kind != Kind::Text
                || right.kind != Kind::Text
                || self.look(left) != self.look(right)
                || left.column != right.column
                || self.sheet.plain(left) == self.sheet.plain(right)
                || [left, right]
                    .iter()
                    .any(|cell| self.sheet.plain(cell).len() > TITLE_BYTES)
                || !same(a, b)
                || same(a, a + 1)
            {
                continue;
            }
            for (i, j) in (a + 1..b).zip(b + 1..end) {
                if !follows(i) || !follows(j) || !same(i, j) {
                    break;
                }
                give.extend([(i, left), (j, right)]);
            }
        }
        for (i, title) in give {
            if tables[i].titles.is_empty() {
                tables[i].titles.push(title);
            }
        }
    }

    /// A label in the leftmost column can reach past the end of its table. The next table
    /// starts to its right and has no cell of its own in the merged column.
    fn pass_labels(&self, tables: &mut [Table<'a>]) {
        if tables.len() < 2 {
            return;
        }
        let mut labels = BTreeMap::new();
        for table in tables.iter() {
            let last = table.lines.last().unwrap().row;
            for area in &table.merges {
                if area.start.1 == table.columns[0]
                    && area.end.0 > last
                    && let Some(cell) = self.sheet.at(area.start.0, area.start.1)
                    && cell.kind == Kind::Text
                    && self.sheet.plain(cell).len() <= TITLE_BYTES
                {
                    labels.insert((area.end.1 + 1, cell.row), (area.end.0, cell));
                }
            }
        }
        if labels.is_empty() {
            return;
        }
        for table in tables {
            let (left, top) = (table.columns[0], table.lines[0].row);
            if let Some((_, &(end, cell))) = labels.range((left, 0)..(left, top)).next_back()
                && table.lines.last().unwrap().row <= end
                && !table
                    .titles
                    .iter()
                    .any(|own| (own.row, own.column) == (cell.row, cell.column))
            {
                table.titles.insert(0, cell);
            }
        }
    }

    fn stands_out(&self, cell: &Cell) -> bool {
        let look = self.look(cell);
        look.bold || look.fill.is_some()
    }

    /// Whether two cells have the same weight and fill.
    fn alike(&self, a: &Cell, b: &Cell) -> bool {
        let (a, b) = (self.look(a), self.look(b));
        (a.bold, a.fill) == (b.bold, b.fill)
    }

    fn blank_fields(&self, lines: &[Line<'_>]) -> bool {
        lines.len() >= 2
            && lines.iter().all(|line| {
                line.cells.len() == 1
                    && line.cells[0].column == lines[0].cells[0].column
                    && self.sheet.merge(&line.cells[0]).is_none()
            })
            && doctwill_core::titles::blank_fields(
                lines.iter().map(|line| self.sheet.plain(&line.cells[0])),
            )
    }

    /// A short block of single texts that says what follows, as opposed to a list or a note.
    fn is_title(&self, table: &Table<'a>) -> bool {
        let lines = &table.lines;
        let bytes: usize = lines
            .iter()
            .flat_map(|l| l.cells)
            .map(|c| self.sheet.plain(c).len())
            .sum();
        lines.len() <= TITLE_LINES
            && table.header.is_empty()
            && bytes <= TITLE_BYTES
            && lines.iter().all(|line| self.single(line))
            && !self.blank_fields(lines)
    }

    /// Whether a formula stands right beside the only text of a line. Its result shows nothing
    /// now, and the text is its name rather than a title.
    fn asks(&self, line: &Line<'_>) -> bool {
        let own = (line.row, line.cells[0].column);
        let formulas = &self.sheet.formulas;
        let next = formulas.partition_point(|f| (f.row, f.column) <= own);
        let next = formulas.get(next).filter(|next| next.row == own.0);
        next.is_some_and(|next| {
            let shows = self.sheet.at(next.row, next.column).is_some();
            next.column - own.1 <= SPACER + 1 && !shows
        })
    }

    /// One text, or a short label with its value.
    fn single(&self, line: &Line<'_>) -> bool {
        match line.cells {
            [only] => is_label(only) && !self.asks(line),
            [label, value] => {
                label.kind == Kind::Text
                    && is_label(value)
                    && self.sheet.shown(label).trim_end().ends_with(':')
            }
            _ => false,
        }
    }

    /// The tables of a part with at least one line. Frozen rows and those that each printed page
    /// repeats can hold more than the header, such as a choice. What an empty row parts from the
    /// names is a table of its own, and so are the lines of a form above them.
    fn read(&self, part: Part<'a>, merges: &[Dimensions]) -> Vec<Table<'a>> {
        let titles = part.titles.clone();
        let (mut table, names) = self.table(part, merges);
        let mut header = table.header.clone().skip(1);
        let gap = header.rfind(|&i| self.is_parted(&table, i));
        let Some(at) = names.or(gap) else {
            return vec![table];
        };
        let below = Part {
            lines: table.lines.split_off(at),
            titles: names.map_or_else(Vec::new, |_| table.titles),
        };
        let above = Part {
            lines: table.lines,
            titles,
        };
        let [above, mut below] = [above, below].map(|part| self.table(part, merges).0);
        // A single line of names below a form can look like another
        // field-value pair. The sheet reader must independently agree.
        if below.header.is_empty()
            && below.columns.len() == 2
            && (self.blank_fields(&above.lines)
                || above.lines.last().is_some_and(|line| {
                    doctwill_core::titles::form_line(
                        line.cells.iter().map(|cell| self.sheet.plain(cell)),
                    )
                }))
        {
            let (header, spans) = self.as_loaded(&below, 0);
            if header.read(&spans, 0, None).1 == [1] && below.lines.len() > 1 {
                below.header = 0..1;
                below.body = 1;
                self.name_columns(&mut below);
                self.count_labels(&mut below);
            }
        }
        vec![above, below]
    }

    /// Reads a part with at least one line. `merges` are in the order of their first rows. The second
    /// value is the line with the names, if other lines than titles stand above it.
    fn table(&self, part: Part<'a>, merges: &[Dimensions]) -> (Table<'a>, Option<usize>) {
        let lines = part.lines;
        let mut filled = BTreeSet::new();
        for line in &lines {
            let mut last = None;
            for cell in line.cells {
                // Most rows fill the same columns, so that few of them add one.
                if last != Some(cell.column) {
                    filled.insert(cell.column);
                }
                last = Some(cell.column);
            }
        }
        let columns: Vec<_> = filled.into_iter().collect();
        let (left, right) = (columns[0], columns[columns.len() - 1]);
        let (first, last) = (lines[0].row, lines[lines.len() - 1].row);
        let from = merges.partition_point(|m| m.start.0 < first);
        let to = merges.partition_point(|m| m.start.0 <= last);
        let merges: Vec<_> = merges[from..to]
            .iter()
            .filter(|m| m.start.1 <= right && m.end.1 >= left)
            .copied()
            .collect();
        let mut table = Table {
            sheet: self.sheet,
            columns,
            spans: Spans::new(&merges, lines[(lines.len() - 1).min(TOP + 8)].row),
            lines,
            merges,
            titles: part.titles,
            over: Vec::new(),
            fields: 0,
            header: 0..0,
            above: Vec::new(),
            names: Vec::new(),
            alike: Vec::new(),
            labels: 0,
            body: 0,
        };
        let names = self.find_header(&mut table);
        self.name_columns(&mut table);
        self.count_labels(&mut table);
        (table, names)
    }

    /// Whether a line can be one of names: words, years and dates, but not amounts that are texts.
    fn names_only(&self, lines: &[Line<'_>], at: usize) -> bool {
        let amounts = amounts(self.sheet, lines[at].cells);
        header_like(&lines[at]) && !are_values(self.sheet, lines, at, &amounts)
    }

    /// The last line of the header that the file itself marks.
    fn marked(&self, table: &Table<'_>) -> Option<usize> {
        let (left, right) = (table.columns[0], *table.columns.last().unwrap());
        let lines = &table.lines;
        for range in &self.marks.tables {
            if range.start.1 <= right && range.end.1 >= left {
                let i = lines.partition_point(|line| line.row < range.start.0);
                if lines.get(i).is_some_and(|line| line.row == range.start.0)
                    && i < TOP
                    && i + 1 < lines.len()
                {
                    return Some(i);
                }
            }
        }
        let last = |row: u32| {
            let below = lines.partition_point(|line| line.row <= row);
            (1..=TOP)
                .contains(&below)
                .then(|| below - 1)
                .filter(|&i| i + 1 < lines.len())
                .filter(|&i| lines[i].cells.len() > 1 && self.names_only(lines, i))
        };
        if let Some((first, end)) = self.marks.printed
            && lines[0].row <= end
            && let Some(i) = last(end)
            && lines[i].row >= first
        {
            return Some(i);
        }
        if self.marks.frozen > 0 && lines[0].row < self.marks.frozen {
            return last(self.marks.frozen - 1);
        }
        None
    }

    /// Finds the titles and the header. Returns the line with the names where other lines stand
    /// between them and the titles, which makes them the header of another table.
    fn find_header(&self, table: &mut Table<'a>) -> Option<usize> {
        let lines = &table.lines;
        let wide = table.columns.len();
        let marked = self.marked(table);
        // Titles: single texts above the first line with several cells.
        let mut top = 0;
        while top < lines.len().min(TITLE_ROWS) {
            let line = &lines[top];
            let next = lines.get(top + 1);
            let title = match line.cells {
                [only] => {
                    is_label(only)
                        && wide > 1
                        && !self.asks(line)
                        // A label over some columns in the middle belongs to the header.
                        && !self.covers_part(table, line, only)
                        && !next.is_some_and(|next| self.names_with(table, line, next))
                }
                [a, b] if wide > 3 => {
                    is_label(a)
                        && is_label(b)
                        && next.is_some_and(|next| {
                            next.cells.len() > 2 && header_like(next)
                                || next.cells.len() >= 2
                                    && self.nothing_but_names(table, top + 1).is_some()
                        })
                        && !next.is_some_and(|next| self.names_with(table, line, next))
                        && !self.tied(table, top, top, top + 1)
                        || next.is_some_and(|next| {
                            next.at == line.at + 1
                                && is_counted_title(self.sheet, line, next, top == 0)
                        })
                }
                _ => false,
            };
            if !title || marked == Some(top) {
                break;
            }
            top += 1;
        }
        if top == lines.len() {
            // Only single texts: a list or a note.
            return None;
        }
        if self.blank_fields(&lines[..top])
            && lines[top].cells.len() > 1
            && self.names_only(lines, top)
        {
            return Some(top);
        }
        if marked != Some(top)
            && lines[top]
                .cells
                .iter()
                .all(|cell| self.sheet.merge(cell).is_none())
            && doctwill_core::titles::form_line(
                lines[top].cells.iter().map(|cell| self.sheet.plain(cell)),
            )
        {
            // Answer choices can begin directly below the question,
            // leaving its number's column empty. Only split off a form
            // when the following names cover the first field too.
            let next = top + 1;
            let first = lines[top].cells[0].column;
            return (lines
                .get(next)
                .is_some_and(|line| line.cells.len() > 1 && cell_at(line, first).is_some())
                && self.names_only(lines, next))
            .then_some(next);
        }
        let first = top;
        let mut end = first;
        if let Some(mut last) = marked.filter(|&last| last >= first) {
            // A line of names over several names of the next line is not the last one.
            if self.tied(table, last, last, last + 1) {
                let most = (lines.len() - 1).min(first + NAMES);
                let more = (last + 1..most).take_while(|&at| self.continues(table, first, at));
                let end = last + 1 + more.count();
                if end > last + 1 && self.names_columns(table, first, end) {
                    last = end - 1;
                }
            }
            // Beside a name that reaches down over more rows stand further lines of names.
            let rows = lines[first].row..=lines[last].row;
            let tall =
                |m: &&Dimensions| rows.contains(&m.start.0) && m.end.0 - m.start.0 < NAMES as u32;
            let names = table.merges.iter().filter(tall);
            let reach = names.map(|m| m.end.0).max().unwrap_or(0);
            let more = (last + 1..lines.len()).take_while(|&at| {
                lines[at].row <= reach && header_like(&lines[at]) && !only_named(table, at)
            });
            end = last + 1 + more.count();
            if end == lines.len() {
                end = last + 1;
            }
        } else if wide > 1
            && self.names_only(lines, first)
            && (lines[first].cells.len() > 1
                || lines
                    .get(first + 1)
                    .is_some_and(|next| self.names_with(table, &lines[first], next)))
        {
            end = first + 1;
            while end < lines.len().min(first + NAMES) && self.continues(table, first, end) {
                end += 1;
            }
            // Merged cells tie lines of data as well. Without more proof one line names the rest.
            if end >= lines.len() || !self.names_columns(table, first, end) {
                let one = end > first + 1 && first + 1 < lines.len();
                end = first + usize::from(one && self.names_columns(table, first, first + 1));
            }
            end = self.above_labels(table, first, end);
        }
        let mut below = None;
        let empty = self.nothing_but_names(table, first);
        if empty.is_some() {
            end = first;
        }
        if end == first
            && let Some(names) = empty
                .or_else(|| self.names_by_words(table, first))
                .or_else(|| self.names_above_names(table, first))
                .or_else(|| self.names_down(table, first))
        {
            if names.start == first {
                end = names.end;
            } else {
                below = Some(names.start);
            }
        }
        // Lines of a form above the names can look like these or stand in the frozen rows.
        let mut first = first;
        if below.is_none()
            && let Some(names) = self.names_below(table, first, end)
        {
            let alone = |line: &&Line<'_>| line.cells.len() == 1;
            first += lines[first..names.start].iter().take_while(alone).count();
            end = names.end;
            if first < names.start {
                let titles = lines[first..names.start].iter().rev().take_while(alone);
                below = Some(names.start - titles.count());
            }
        }
        let names = if end > first {
            first..end
        } else {
            let start = first - self.listed(table, first);
            start..start
        };
        // Names further down have a list above them, and its first line says what all of it is about.
        let count = match below {
            Some(_) => names.start.max(1).min(first),
            None => names.start,
        };
        let titles = lines[..count].iter().flat_map(|line| line.cells);
        table.titles.extend(titles);
        // A form can have a field beside the groups of columns.
        if end > first + 1 {
            let line = heads(self.sheet, &lines[first], lines[first + 1].row);
            table.fields = fields_beside(&line);
            let fields = lines[first].cells[..table.fields].iter();
            table.titles.extend(fields);
        }
        table.body = names.end;
        table.header = names;
        below
    }

    /// How many of the lines right above this one, all of a single text, are rows and no titles. More of
    /// them than a title has are a list, and what stands above a list looks like none of its lines. A
    /// few are labels without a value where they look like the label of the first row with one.
    fn listed(&self, table: &Table<'_>, top: usize) -> usize {
        let lines = &table.lines;
        let wide = |cell: &Cell, row: u32| {
            let place = (row, cell.column);
            let merge = table.merges.binary_search_by_key(&place, |m| m.start);
            merge.is_ok_and(|at| table.merges[at].end.1 > cell.column)
        };
        let label = |line: &Line<'_>| {
            let cell = &line.cells[0];
            (
                self.look(cell),
                cell.column,
                cell.kind,
                wide(cell, line.row),
            )
        };
        if top == TITLE_ROWS && lines[top].cells.len() == 1 {
            let own = |&at: &usize| {
                let (look, column, ..) = label(&lines[at]);
                let below = lines[at + 1..].iter().take(TITLE_ROWS);
                let mut below = below.filter(|line| line.cells.len() == 1).map(label);
                below.all(|(own, place, ..)| (own, place) != (look, column))
            };
            return top - (0..top).take_while(own).count();
        }
        let (like, column, kind, over) = label(&lines[top]);
        let row = |line: &&Line<'_>| {
            let (own, place, same, wide) = label(line);
            same == kind
                && (place, own.indent) >= (column, like.indent)
                && own.size <= like.size
                && (!own.bold || like.bold)
                && own.fill == like.fill
                && (!wide || over)
        };
        let count = lines[..top].iter().rev().take_while(row).count();
        if count < TITLE_LINES { 0 } else { count }
    }

    /// Where the lines of names end if a cell at the left is merged down past them. Beside a name over
    /// several columns that is divided they go down as far as it does, or to the data beside it. Beside
    /// other cells, most of which are not merged down, it is the label of a group of rows. That line is
    /// the first one of the group, unless its other cells are names by their look or stand above
    /// numbers.
    fn above_labels(&self, table: &Table<'_>, first: usize, end: usize) -> usize {
        let (lines, left) = (&table.lines, table.columns[0]);
        if end == first || end >= lines.len() {
            return end;
        }
        let merge = |row: u32, column: u32| {
            let at = table
                .merges
                .binary_search_by_key(&(row, column), |m| m.start);
            at.ok().map(|at| &table.merges[at])
        };
        let bottom = |cell: &Cell| merge(cell.row, cell.column).map_or(cell.row, |m| m.end.0);
        let label = |line: &Line<'_>, past: u32| {
            let key = &line.cells[0];
            key.column == left && bottom(key) >= past
        };
        let past = lines[end].row;
        let across = |row: u32, column: u32| {
            let right = merge(row, column).map(|m| m.end.1);
            right.filter(|&right| right > column)
        };
        // A text over the columns in which the next label has one, too, is no name: each is a question
        // above its answers.
        let question = |at: usize, cell: &Cell| {
            let next = bottom(&lines[at].cells[0]) + 1;
            let tall = merge(next, left).filter(|m| m.end.0 > next);
            let other = tall.and_then(|_| across(next, cell.column));
            other.is_some() && other == across(cell.row, cell.column)
        };
        // Whether a line has several cells below this one, which reaches as far as that column.
        let divides = |line: &Line<'_>, cell: &Cell, right: u32| {
            let before = line.cells.partition_point(|c| c.column < cell.column);
            line.cells.partition_point(|c| c.column <= right) > before + 1
        };
        // Whether the next line divides a name over several columns.
        let divided = |at: usize, line: usize| {
            lines[line].cells.iter().any(|cell| {
                across(cell.row, cell.column).is_some_and(|right| {
                    let name = bottom(cell) == cell.row && is_label(cell);
                    name && divides(&lines[line + 1], cell, right) && !question(at, cell)
                })
            })
        };
        // Whether the columns below a name that is divided beside the label go on under the label, without
        // one text over all of them again and again. The label itself and a name that reaches down as far
        // can stand above values that take the same columns. A merged cell without a text says nothing.
        let goes_on = |at: usize, to: usize| {
            lines[at].cells.iter().all(|name| {
                let right = across(name.row, name.column);
                let mut beside = lines[at + 1..to].iter();
                let Some(right) =
                    right.filter(|&right| beside.any(|line| divides(line, name, right)))
                else {
                    return true;
                };
                let (mut whole, mut parts) = (0, 0);
                for line in lines[to..].iter().take(SAMPLE) {
                    let from = line.cells.partition_point(|cell| cell.column < name.column);
                    let below = line.cells[from..]
                        .first()
                        .filter(|cell| cell.column <= right);
                    let same = below.is_some_and(|cell| {
                        let over = across(cell.row, cell.column);
                        cell.column == name.column && over.is_some_and(|other| other >= right)
                    });
                    whole += usize::from(same && line.cells.len() > 1);
                    parts += usize::from(below.is_some());
                }
                whole * 2 <= parts
            })
        };
        let shown = |cell: &Cell| match cell.kind {
            Kind::Number if !is_year(cell) => Shown::Number,
            _ => Shown::of(self.sheet.plain(cell)),
        };
        // Whether the cells below a name that is divided beside the label are the digits of a number.
        let digits = |at: usize, to: usize| {
            let ends = |cell: &Cell| {
                let right = across(cell.row, cell.column).unwrap_or(cell.column);
                (cell.column as usize, right as usize)
            };
            lines[at].cells.iter().any(|name| {
                let Some(right) = across(name.row, name.column) else {
                    return false;
                };
                let cells = |line, before| cells_in(line, name.column, right, before).iter();
                let below = lines[at + 1..to].iter().flat_map(|line| cells(line, 0));
                // The cell before these columns can reach into them.
                let rows = lines[to..].iter().take(SAMPLE);
                let rows = rows.map(|line| cells(line, 1).map(ends));
                are_digits(ends(name), below.map(shown), rows)
            })
        };
        for at in (first..end).filter(|&at| label(&lines[at], past)) {
            let last = bottom(&lines[at].cells[0]);
            let to = lines.partition_point(|line| line.row <= last);
            let few = last - lines[at].row < NAMES as u32 && to < lines.len();
            if few && (at..to - 1).any(|line| divided(at, line)) {
                let text = |cell: &Cell| Beside {
                    column: cell.column as usize,
                    spans: across(cell.row, cell.column).is_some(),
                    kind: shown(cell),
                    item: counts_item(self.sheet.plain(cell)),
                };
                let texts = |line: &Line<'_>| line.cells.iter().map(text).collect();
                let texts: Vec<Vec<_>> = lines[at..to].iter().map(texts).collect();
                let (names, data) = names_beside(&texts);
                let last = at + names - 1;
                let cells = lines[last].cells;
                let beside = &cells[cells.partition_point(|cell| cell.column <= left)..];
                let named = match data {
                    Some(Shown::Number) => true,
                    // Above words the look tells names from the fields of a form.
                    Some(_) => self.names_columns_beside(table, last, beside, |c| question(at, c)),
                    None => goes_on(at, to),
                };
                if named && !digits(at, to) {
                    return end.max(last + 1);
                }
            }
        }
        let opens = |at: usize| {
            let rest = &lines[at].cells[1..];
            let deep = rest.iter().filter(|cell| bottom(cell) >= past).count();
            label(&lines[at], past)
                && !rest.is_empty()
                && 2 * deep <= rest.len()
                && !self.names_columns_beside(table, at, rest, |cell| question(at, cell))
        };
        // At the top the label is the one of all rows, or that of another group follows.
        let whole = || {
            let last = bottom(&lines[first].cells[0]);
            let more = |line: &Line<'_>| label(line, line.row + 1);
            lines.last().is_some_and(|line| line.row <= last)
                || lines[end..].iter().take(SAMPLE).any(more)
        };
        match (first..end).find(|&at| opens(at)) {
            Some(at) if at > first || whole() => at,
            _ => end,
        }
    }

    /// Whether these cells of a line name the columns below although a label of rows stands beside
    /// them: one is a text above numbers, or they are short, all look unlike the cells below them, and
    /// no column is without one. A question is no name.
    fn names_columns_beside(
        &self,
        table: &Table<'_>,
        at: usize,
        cells: &[Cell],
        question: impl Fn(&Cell) -> bool,
    ) -> bool {
        let below = || table.lines[at + 1..].iter().take(SAMPLE);
        let counts = |cell: &Cell| {
            let cells = below().filter_map(|line| cell_at(line, cell.column));
            cells.fold((0, 0, 0), |(numbers, same, all), other| {
                (
                    numbers + usize::from(other.kind != Kind::Text),
                    same + usize::from(self.alike(cell, other)),
                    all + 1,
                )
            })
        };
        let over_numbers = |cell: &Cell| {
            let (numbers, _, all) = counts(cell);
            cell.kind == Kind::Text && 2 * numbers > all && !question(cell)
        };
        let marked = |cell: &Cell| {
            let (_, same, all) = counts(cell);
            let short = self.sheet.plain(cell).chars().nth(SHORT).is_none();
            short && self.stands_out(cell) && (all == 0 || 2 * same < all) && !question(cell)
        };
        let named = |cell: &Cell| {
            cell.column == table.columns[0] || covered(table, at, at + 1, cell.column).is_some()
        };
        cells.iter().any(over_numbers)
            || cells.iter().all(marked) && below().flat_map(|line| line.cells).all(named)
    }

    /// The lines of names below those of a form that look like names, as the rules of `load()` find them.
    fn names_below(&self, table: &Table<'_>, first: usize, end: usize) -> Option<Range<usize>> {
        let (lines, left) = (&table.lines, table.columns[0] as usize);
        let form = |at: usize| {
            let above = lines[first..at].iter().rfind(|line| line.cells.len() > 1);
            above.is_some_and(|above| {
                let names = heads(self.sheet, &lines[at], lines[at].row + 1);
                let line = heads(self.sheet, above, lines[at].row);
                // Even perfectly aligned fields can be frozen with the names. An explicit label
                // and its adjacent amount or date are evidence, if no cell reaches into the names.
                // The names found by the sheet reader must still distinguish all the groups below.
                let answered = |pair: &[doctwill_renderers::Head<'_>]| {
                    pair[0].right + 1 == pair[1].column
                        && pair[0].text.ends_with([':', '：'])
                        && matches!(
                            Shown::of(pair[1].text),
                            Shown::Number | Shown::Year | Shown::Date
                        )
                };
                form_above(&line, &names, left)
                    || line.iter().all(|cell| !cell.tall) && line.windows(2).any(answered)
            })
        };
        let forms = || (end..lines.len().min(first + NAMES)).any(form);
        // A full-width form has a single row of answers, then a title and new names. Only
        // the sheet reader can confirm the change in what the columns hold.
        let titled = lines.len() >= first + 6
            && lines[first + 2].cells.len() == 1
            && lines[first].cells.len() >= 3
            && lines[first + 3].cells.len() == lines[first].cells.len();
        if !titled && end < first + 2 && (table.merges.is_empty() || !forms()) {
            return None;
        }
        let (header, merges) = self.as_loaded(table, first);
        let (texts, rows) = header.read(&merges, 0, None);
        let names = first + rows.first()? - 1..first + rows.last()?;
        let found = names.start > first
            && names.end >= end
            && (form(names.start) || titled && names.start == first + 3);
        (found && !divides(table, first..names.start, names.end, &texts)).then_some(names)
    }

    /// The lines from this one on and their merged cells as the rules of `load()` see them.
    fn as_loaded(&self, table: &Table<'_>, first: usize) -> (Header, Vec<Merge>) {
        let lines = &table.lines[first..];
        let mut header = Header::default();
        for line in lines.iter().take(Header::ROWS) {
            let cell = |&column| cell_at(line, column).map_or("", |cell| self.sheet.plain(cell));
            header.row(table.columns.iter().map(cell));
        }
        let last = lines[lines.len().min(Header::ROWS) - 1].row;
        let merges = table.merges.iter().take_while(|m| m.start.0 <= last);
        let merges = merges.filter_map(|m| {
            let row = lines.partition_point(|line| line.row < m.start.0);
            let rows = lines[row..].partition_point(|line| line.row <= m.end.0);
            let column = table.position(m.start.1);
            let columns = table.position(m.end.1 + 1) - column;
            (rows > 0 && columns > 0 && rows + columns > 2).then_some(Merge {
                row: row + 1,
                column: column + 1,
                rowspan: rows,
                colspan: columns,
            })
        });
        (header, merges.collect())
    }

    /// The lines of names in a table that nobody has filled in yet, by the rules of `load()`: they are all of
    /// its lines, and each cell above the last one stands over several names, goes down to that line or
    /// stands at the left. The labels of a form have a colon or empty cells beside them.
    fn nothing_but_names(&self, table: &Table<'_>, first: usize) -> Option<Range<usize>> {
        let (lines, all) = (&table.lines, table.lines.len());
        if table.merges.is_empty() || !(first + 2..=first + NAMES).contains(&all) {
            return None;
        }
        let (header, merges) = self.as_loaded(table, first);
        let (_, rows) = header.read(&merges, 0, None);
        let names = first + rows.first()? - 1..first + rows.last()?;
        let last = lines[all - 1].row;
        let mut groups = 0;
        let mut stands = |at: usize, cell: &Cell| {
            let area = self.sheet.merge(cell);
            let bottom = area.map_or(cell.row, |area| area.end.0);
            let places = area.map_or(0..1, |area| table.places(area));
            let named = |i: usize| covered(table, at + 1, all, table.columns[i]).is_some();
            let divides = bottom < last && places.len() > 1 && places.clone().all(named);
            groups += usize::from(divides);
            divides || bottom >= last || cell.column == table.columns[0]
        };
        let label = |cell: &Cell| self.sheet.plain(cell).trim_end().ends_with([':', '：']);
        let mut cells = names
            .clone()
            .flat_map(|at| lines[at].cells.iter().map(move |cell| (at, cell)));
        let names_all = cells.all(|(at, cell)| is_label(cell) && !label(cell) && stands(at, cell));
        (names == (first..all) && names_all && groups > 0).then_some(names)
    }

    /// The lines that name columns of values by the rules of `load()`, which know no looks.
    fn names_by_words(&self, table: &Table<'_>, first: usize) -> Option<Range<usize>> {
        let lines = &table.lines[first..];
        // Pairs of a label and its value look like a table with two columns.
        if table.columns.len() < 3 || lines.len() < 3 {
            return None;
        }
        let (header, merges) = self.as_loaded(table, first);
        let (_, rows) = header.read(&merges, 0, None);
        let names = first + rows.first()? - 1..first + rows.last()?;
        let values = |at: usize| {
            let (line, next) = (&table.lines[at], at + 1);
            let amounts = amounts(self.sheet, line.cells);
            // A field of a form can stand beside groups of columns.
            let groups = || next < names.end && above_names(self.sheet, &table.lines[..=next]);
            self.answers(line) && !groups() || are_values(self.sheet, &table.lines, at, &amounts)
        };
        if names.end == table.lines.len() || names.clone().any(values) {
            return None;
        }
        let below = || table.lines[names.end..].iter().take(SAMPLE);
        let name = |column| covered(table, names.start, names.end, column);
        // Programs that write reports often store numbers and dates as texts.
        let value = |cell: &Cell| match cell.kind {
            Kind::Number | Kind::Date => true,
            Kind::Text => matches!(
                Shown::of(self.sheet.plain(cell)),
                Shown::Number | Shown::Date
            ),
            _ => false,
        };
        let named = table.columns.iter().any(|&column| {
            let cells = below().filter_map(|line| cell_at(line, column));
            let (values, all) = cells.fold((0, 0), |(values, all), cell| {
                (values + usize::from(value(cell)), all + 1)
            });
            name(column).is_some() && 2 * values > all
        });
        // Or years and days stand above words, as in a rota.
        let days = table.columns.iter().filter(|&&column| {
            let mut cells = below().filter_map(|line| cell_at(line, column)).peekable();
            name(column).is_some_and(value) && cells.peek().is_some() && !cells.any(value)
        });
        // Or each row has a label below the empty corner.
        let left = table.columns[0];
        let corner = || name(left).is_none() && below().all(|line| line.cells[0].column == left);
        (named || days.count() > 1 || corner()).then_some(names)
    }

    /// Two lines of names, of which the second one has the look of names and the first one stands above it
    /// in the same colours: `Table 1 | Table 2` over `By size | By branch` in bold type. Unlike a row of
    /// data the first one has nothing above the labels of the rows.
    fn names_above_names(&self, table: &Table<'a>, first: usize) -> Option<Range<usize>> {
        let (lines, next) = (&table.lines, first + 1);
        let below = lines.get(next).filter(|_| next + 1 < lines.len())?;
        if lines[first].cells.len() < 3
            || lines[first].cells[0].column == table.columns[0]
            || parted(table, next)
            || !(self.names_only(lines, first) && self.names_only(lines, next))
        {
            return None;
        }
        let same = |cell: &Cell| {
            let (upper, lower) = (self.look(cell), self.look(cell_at(below, cell.column)?));
            Some(upper.fill == lower.fill && (lower.bold || !upper.bold))
        };
        let same = lines[first].cells.iter().map(same);
        let same = same.collect::<Option<Vec<_>>>()?;
        let marked = below.cells.iter().filter(|cell| self.stands_out(cell));
        // A word that comes again below is one of the values.
        let value = |cell: &Cell| {
            let cells = lines[next + 1..].iter().take(SAMPLE);
            let mut cells = cells.filter_map(|line| cell_at(line, cell.column));
            cells.any(|other| self.sheet.plain(other) == self.sheet.plain(cell))
        };
        let names = 2 * same.iter().filter(|&&same| same).count() > same.len()
            && 2 * marked.count() > below.cells.len()
            && !below.cells.iter().any(value)
            && self.names_columns(table, next, next + 1);
        names.then_some(first..next + 1)
    }

    /// The lines of names where numbers stand among them or above them, as the scale in `Soil | 1 | 2 | 3`
    /// or the weight above a name. The last one has nothing but words, most of them above numbers, and
    /// a line with values follows. The lines above it belong to the names if they are words or scales,
    /// or if they name columns that it leaves out.
    fn names_down(&self, table: &Table<'a>, first: usize) -> Option<Range<usize>> {
        let lines = &table.lines;
        let values = |at: usize| lines[at].cells.iter().any(|cell| !is_label(cell));
        let last = (first..lines.len().min(first + NAMES + 1) - 1)
            .take_while(|&at| at == first || !parted(table, at))
            .filter(|&at| lines[at].cells.len() > 1 && self.names_only(lines, at))
            .find(|&at| values(at + 1) && !parted(table, at + 1))?;
        if (first..=last).all(|at| self.names_only(lines, at)) {
            return None;
        }
        let cells = lines[last].cells;
        let mut over = 0;
        for cell in cells {
            let word = self.sheet.plain(cell);
            let (mut numbers, mut words) = (0, 0);
            let below = lines[last + 1..].iter().take(SAMPLE);
            for other in below.filter_map(|line| cell_at(line, cell.column)) {
                if other.kind != Kind::Text {
                    numbers += 1;
                } else if self.sheet.plain(other) == word {
                    // It is one of the values.
                    return None;
                } else {
                    words += 1;
                }
            }
            if numbers > words {
                over += 1;
            } else if cell.column == table.columns[0] {
                // A word above words at the left can be the label of the first row with data.
                return None;
            }
        }
        let mut start = last;
        while start > first && self.names_above(table, start - 1, start..last + 1) {
            start -= 1;
        }
        // The same word everywhere names nothing.
        let word = self.sheet.plain(&cells[0]);
        let same = start == last && cells.iter().all(|cell| self.sheet.plain(cell) == word);
        (over > 1 && 2 * over > cells.len() && !same && self.names_columns(table, start, last + 1))
            .then_some(start..last + 1)
    }

    /// Whether line `at` is one of the names that go on in the lines `below` it: words, a scale, or
    /// names of columns that have none there. Beside such names a number belongs to the one below it, but
    /// not beside the label of a row.
    fn names_above(&self, table: &Table<'_>, at: usize, below: Range<usize>) -> bool {
        let (lines, cells) = (&table.lines, table.lines[at].cells);
        if self.names_only(lines, at) {
            return cells.len() > 1;
        }
        let numbers = || cells.iter().filter(|cell| !is_label(cell));
        if is_scale(numbers().map(|cell| cell.number)) {
            return true;
        }
        let mut words = cells.iter().filter(|cell| is_label(cell)).peekable();
        let named = |cell: &Cell| {
            let mut lines = lines[below.clone()].iter();
            cell.column == table.columns[0]
                || lines.any(|line| cell_at(line, cell.column).is_some())
        };
        let (all, on) = numbers().fold((0, 0), |(all, on), cell| {
            (
                all + 1,
                on + usize::from(cell_at(&lines[at + 1], cell.column).is_some()),
            )
        });
        words.peek().is_some() && !words.any(named) && 2 * on > all
    }

    /// Short words above some names of the next line, in the same look: `Number` over
    /// `of Hospitals`.
    fn names_with(&self, table: &Table<'_>, line: &Line<'_>, next: &Line<'_>) -> bool {
        let goes_on = |cell: &Cell| {
            self.sheet.plain(cell).len() <= 24
                && cell_at(next, cell.column).is_some_and(|below| self.alike(cell, below))
        };
        line.cells[0].column != table.columns[0]
            && next.at == line.at + 1
            && next.cells.len() > 1
            && header_like(next)
            && line.cells.iter().all(goes_on)
    }

    /// A merged or centred label over several columns, but not over the whole table.
    fn covers_part(&self, table: &Table<'_>, line: &Line<'_>, cell: &Cell) -> bool {
        let (left, right) = (table.columns[0], *table.columns.last().unwrap());
        cell.column > left
            && table.merges.iter().any(|m| {
                m.start == (line.row, cell.column)
                    && m.end.1 > m.start.1
                    && (m.start.1 > left || m.end.1 < right)
            })
    }

    /// Whether a merged range holds two lines together as one header.
    fn tied(&self, table: &Table<'_>, first: usize, above: usize, below: usize) -> bool {
        let (upper, lower) = (table.lines[above].row, &table.lines[below]);
        let first = table.lines[first].row;
        table.merges.iter().any(|m| {
            // A name that reaches down from the first line of the header.
            let tall = (first..=upper).contains(&m.start.0)
                && m.start.0 == first
                && m.end.0 >= lower.row
                && m.end.0 - m.start.0 < NAMES as u32;
            let label = m.end.0 == upper
                && m.end.1 > m.start.1
                && lower
                    .cells
                    .iter()
                    .filter(|c| (m.start.1..=m.end.1).contains(&c.column))
                    .count()
                    > 1;
            tall || label
        })
    }

    /// Whether line `at` is one more line of the header that starts at `first`.
    fn continues(&self, table: &Table<'_>, first: usize, at: usize) -> bool {
        let lines = &table.lines;
        let line = &lines[at];
        // Many programs store what they count as texts. A single number can be a part of the names, and so
        // can years and those that go up one by one, as `202101 | 202102` do. Right above cells of another
        // kind they are names, too, as `5% | 10%` above amounts that are stored as such.
        let whole = |cell: &Cell| self.sheet.plain(cell).trim().parse::<u32>().ok();
        let number = |cell: &Cell| {
            cell.kind == Kind::Text
                && !whole(cell).is_some_and(|year| (1900..=2100).contains(&year))
                && Shown::of(self.sheet.plain(cell).trim()) == Shown::Number
        };
        let numbers: Vec<_> = line.cells.iter().filter(|c| number(c)).collect();
        let steps = numbers.windows(2).filter(|pair| {
            let (one, other) = (whole(pair[0]), whole(pair[1]));
            other.is_some() && one.and_then(|one| one.checked_add(1)) == other
        });
        let steps = steps.count();
        let values = numbers.len() > 1
            && 2 * numbers.len() >= line.cells.len()
            && 2 * steps < numbers.len()
            && among_values(lines, at, &numbers, number);
        // The numbers of the columns can stand between their groups and the names that divide these.
        let numbers = |at: usize| {
            let next = lines.get(at + 1).filter(|next| next.at == lines[at].at + 1);
            at > first
                && !parted(table, at)
                && next.is_some_and(|next| {
                    let above = heads(self.sheet, &lines[at - 1], lines[at].row);
                    let line = heads(self.sheet, &lines[at], next.row);
                    let names = heads(self.sheet, next, next.row + 1);
                    above.len() > 1 && numbers_above(&above, &line, &names)
                })
        };
        if numbers(at) || header_like(line) && numbers(at - 1) {
            return true;
        }
        if !header_like(line) || values || self.is_parted(table, at) || only_named(table, at) {
            return false;
        }
        if self.tied(table, first, at - 1, at) {
            return true;
        }
        // A line with nothing but a label at the left opens a section of the data.
        if line.cells.len() == 1 && line.cells[0].column == table.columns[0] {
            return false;
        }
        let Some(next) = lines.get(at + 1) else {
            return false;
        };
        let look = |line: &Line<'_>| {
            let marked = line.cells.iter().filter(|c| self.stands_out(c)).count();
            2 * marked > line.cells.len()
        };
        // Lines in the look of a header, up to the first one without it.
        let plain = lines[at..]
            .iter()
            .take(NAMES + 1)
            .position(|line| !look(line) || !header_like(line));
        // Where the values further down have the look of this line as well, it says nothing.
        let usual = |cell: &&Cell| {
            let below = lines[at + plain.unwrap_or(0)..].iter().take(SAMPLE);
            let below = below.filter_map(|line| cell_at(line, cell.column));
            let (same, all) = below.fold((0, 0), |(same, all), other| {
                (same + usize::from(self.alike(cell, other)), all + 1)
            });
            2 * same > all
        };
        if look(&lines[at - 1])
            && plain.is_some_and(|n| n > 0 && at - first + n <= NAMES)
            && 2 * line.cells.iter().filter(usual).count() <= line.cells.len()
        {
            return true;
        }
        // Words that go on in the next line, or columns that had no name yet, above numbers.
        let numbers = |column: u32| {
            lines[at + 1..]
                .iter()
                .take(SAMPLE)
                .filter_map(|l| cell_at(l, column))
                .fold((0, 0), |(n, all), c| {
                    (n + usize::from(!matches!(c.kind, Kind::Text)), all + 1)
                })
        };
        line.cells.iter().all(|c| c.kind == Kind::Text)
            && lines[first..at].iter().any(|l| l.cells.len() > 1)
            && !header_like(next)
            && line
                .cells
                .iter()
                .filter(|c| {
                    let (n, all) = numbers(c.column);
                    2 * n > all
                })
                .count()
                * 2
                > line.cells.len()
    }

    /// Whether an empty row parts a line from the one above it, which holds no groups of its names.
    fn is_parted(&self, table: &Table<'_>, at: usize) -> bool {
        let groups = |at: usize| groups_names(self.sheet, &table.lines[at - 1], &table.lines[at]);
        parted(table, at) && !groups(at)
    }

    /// Whether a line has a label with a colon beside a cell without one, as the lines of a form do.
    /// The names of columns have such signs all or not at all.
    fn answers(&self, line: &Line<'_>) -> bool {
        let asks = |cell: &Cell| {
            cell.kind == Kind::Text && self.sheet.shown(cell).trim_end().ends_with(':')
        };
        line.cells
            .windows(2)
            .any(|pair| asks(&pair[0]) && !asks(&pair[1]))
    }

    /// Whether these lines name the columns of what follows.
    fn names_columns(&self, table: &Table<'a>, first: usize, end: usize) -> bool {
        if self.answers(&table.lines[end - 1]) {
            return false;
        }
        let header = &table.lines[first..end];
        let body: Vec<_> = table.lines[end..].iter().take(SAMPLE).collect();
        let columns = table.columns.len();
        let (mut named, mut over_numbers, mut different, mut short) = (0, 0, 0, true);
        for &column in &table.columns {
            let Some(name) = header
                .iter()
                .rev()
                .find_map(|line| cell_at(line, column))
                .or_else(|| covered(table, first, end, column))
            else {
                continue;
            };
            named += 1;
            short &= self.sheet.plain(name).chars().nth(SHORT).is_none();
            let below: Vec<_> = body.iter().filter_map(|l| cell_at(l, column)).collect();
            if below.is_empty() {
                continue;
            }
            let values = below.iter().filter(|c| c.kind != Kind::Text).count();
            over_numbers += usize::from(name.kind == Kind::Text && 2 * values > below.len());
            let look = self.look(name);
            let same = below.iter().filter(|c| self.alike(name, c)).count();
            different += usize::from((look.bold || look.fill.is_some()) && 2 * same < below.len());
        }
        if named < 2 {
            return false;
        }
        if 2 * different >= named {
            return true;
        }
        if columns == 2 {
            // Pairs of a label and its value look like this too.
            return false;
        }
        let covers = body
            .iter()
            .flat_map(|line| line.cells)
            .filter(|c| covered(table, first, end, c.column).is_none())
            .map(|c| c.column)
            .collect::<BTreeSet<_>>()
            .len()
            <= 1;
        if over_numbers > 0 && covers {
            return true;
        }
        // Text over text: a full row of different words can be a header, but not of words that stand
        // among the values as well.
        let last = &table.lines[end - 1];
        let shown = |cell: &'a Cell| self.sheet.shown(cell).trim();
        let texts = last.cells.iter().all(|cell| cell.kind == Kind::Text);
        if !covers || !texts || body.len() < 3 {
            return false;
        }
        if end > first + 1 {
            return self.names_below_groups(table, first, end, &body);
        }
        // The same word in cells side by side is one heading over them where the next line has nothing but
        // other words below these cells.
        let (cells, next) = (last.cells, body[0].cells);
        let twice =
            |at: usize| at > 0 && at < cells.len() && shown(&cells[at - 1]) == shown(&cells[at]);
        let below = |cell: &Cell| {
            let at = cells.partition_point(|name| name.column < cell.column);
            is_label(cell) && (twice(at) || twice(at + 1)) && cells[at].column == cell.column
        };
        let other = |pair: &'a [Cell]| shown(&pair[0]) != shown(&pair[1]);
        let divided = next.len() > 1 && next.iter().all(below) && next.windows(2).all(other);
        // One row is a header by convention where its words are short, or where most of them are
        // questions and none of the answers is one.
        let one = (0..cells.len()).filter(|&at| !(divided && twice(at)));
        let mut words: Vec<_> = one.map(|at| shown(&cells[at])).collect();
        words.sort_unstable();
        let asks = |cell: &&'a Cell| shown(cell).ends_with(['?', '？']);
        let questions = || {
            let mut answers = body.iter().flat_map(|line| line.cells);
            2 * last.cells.iter().filter(asks).count() > columns && !answers.any(|cell| asks(&cell))
        };
        // A name that is merged down over a few rows says itself that further names stand beside it.
        let down = |cell: &Cell| {
            let area = self.sheet.merge(cell);
            area.is_some_and(|m| (1..NAMES as u32).contains(&(m.end.0 - m.start.0)))
        };
        let values = || {
            let (header, merges) = self.as_loaded(table, first);
            header.starts_with_values(&merges)
        };
        named == columns
            && words.len() > 1
            && words.windows(2).all(|pair| pair[0] != pair[1])
            && (short || questions())
            && (last.cells.iter().any(down) || !values())
    }

    /// Whether the last one of these lines names the columns, all of them texts above texts: merged
    /// headings in each line above it divide into the texts of the next one, as those of records do not
    /// again and again. Its words do not come again as values, and something else says that they are
    /// names: they are the same below several headings, a name beside them reaches down to them, or
    /// most columns hold values that come again.
    fn names_below_groups(
        &self,
        table: &Table<'a>,
        first: usize,
        end: usize,
        body: &[&Line<'a>],
    ) -> bool {
        let header = &table.lines[first..end];
        let last = &header[header.len() - 1];
        let range = |start: (u32, u32)| {
            let at = table.merges.binary_search_by_key(&start, |m| m.start);
            at.ok().map(|at| &table.merges[at])
        };
        let count = |line: &Line<'_>, m: &Dimensions| {
            let at = |column| line.cells.partition_point(|cell| cell.column < column);
            at(m.end.1 + 1) - at(m.start.1)
        };
        let divides = |line: &Line<'_>, next: &Line<'_>| {
            let ranges = line.cells.iter();
            let ranges = ranges.filter_map(|cell| range((line.row, cell.column)));
            let mut groups = ranges.filter(|m| m.end.0 < next.row && count(next, m) > 1);
            groups.any(|group| {
                let whole = |line: &&&Line<'_>| {
                    let same = range((line.row, group.start.1));
                    same.is_some_and(|m| m.end.1 == group.end.1)
                };
                let filled = body.iter().filter(|line| count(line, group) > 0);
                body.iter().filter(whole).count() * 3 <= filled.count()
            })
        };
        if !header.windows(2).all(|pair| divides(&pair[0], &pair[1])) {
            return false;
        }
        // Each column has a name in the last line, or one that reaches down to it but not into the
        // values. The corner above the labels is often empty.
        let mut tall = false;
        for (at, &column) in table.columns.iter().enumerate() {
            if cell_at(last, column).is_some() {
                continue;
            }
            match table.spans.over(last.row, column).and_then(range) {
                Some(m) if m.end.0 >= body[0].row => return false,
                Some(m) => tall |= m.start.0 < last.row,
                None if at > 0 => return false,
                None => {}
            }
        }
        let shown = |cell: &'a Cell| self.sheet.shown(cell).trim();
        let group = |cell: &Cell| covered(table, first, end - 1, cell.column).map(shown);
        let mut words: Vec<_> = last.cells.iter().map(|c| (shown(c), group(c))).collect();
        words.sort_unstable();
        if words.windows(2).any(|pair| pair[0] == pair[1]) {
            return false;
        }
        let same = words.windows(2).any(|pair| pair[0].0 == pair[1].0);
        // The header can come again, as on each page of a report.
        let names = || last.cells.iter().map(shown);
        let page = |line: &&&Line<'a>| line.cells.iter().map(shown).eq(names());
        let rows: Vec<_> = body.iter().filter(|line| !page(line)).collect();
        let mut again = 0;
        for name in last.cells {
            let cells = rows.iter().filter_map(|line| cell_at(line, name.column));
            let mut values: Vec<_> = cells.map(shown).collect();
            if values.contains(&shown(name)) {
                return false;
            }
            values.sort_unstable();
            again += usize::from(values.windows(2).any(|pair| pair[0] == pair[1]));
        }
        same || tall || 2 * again > last.cells.len()
    }

    fn name_columns(&self, table: &mut Table<'a>) {
        let mut names = vec![String::new(); table.columns.len()];
        let header = table.lines[table.header.clone()].to_vec();
        let last = header.len().saturating_sub(1);
        // Labels without a merge reach over the names at their right when these repeat and the
        // labels tell them apart, because nothing else would.
        let apart = last > 0 && {
            let above = |line: &Line<'a>, column: u32| {
                let upto = line.cells.partition_point(|cell| cell.column <= column);
                let label = line.cells[..upto].last();
                label.map(|cell| self.sheet.shown(cell).trim())
            };
            let name = |cell: &'a Cell| {
                let labels = header[..last].iter().map(|line| above(line, cell.column));
                let name = self.sheet.shown(cell).trim();
                (name, labels.collect::<Vec<_>>())
            };
            let mut words: Vec<_> = header[last].cells.iter().map(name).collect();
            words.sort_unstable();
            words.windows(2).all(|pair| pair[0] != pair[1])
        };
        // A name can have several lines, of which the last is often a unit.
        let repeat = |lines: &[Line<'a>]| {
            let text = |line: &Line<'a>, column| {
                let cell = cell_at(line, column).or_else(|| merged(table, line.row, column));
                cell.map(|cell| self.sheet.shown(cell).trim())
            };
            let name = |cell: &Cell| {
                let texts = lines.iter().map(|line| text(line, cell.column));
                texts.collect::<Vec<_>>()
            };
            let mut names: Vec<_> = header[last].cells.iter().map(name).collect();
            names.sort_unstable();
            names.windows(2).any(|pair| pair[0] == pair[1])
        };
        for (depth, line) in header.iter().enumerate() {
            let spreads = apart && depth < last && repeat(&header[depth + 1..]);
            let spreads = |column| spreads && cell_at(&header[last], column).is_some();
            let mut carried: Option<&Cell> = None;
            let fields = &line.cells[..if depth == 0 { table.fields } else { 0 }];
            let from = fields
                .last()
                .map_or(0, |cell| table.position(cell.column + 1));
            for (position, &column) in table.columns.iter().enumerate().skip(from) {
                let cell = cell_at(line, column);
                let over = merged(table, line.row, column);
                if cell.is_some() {
                    // A merged range says itself how far it reaches.
                    carried = cell.filter(|_| over.is_none());
                }
                let found = cell
                    .or(over)
                    .or_else(|| carried.filter(|c| spreads(column) || self.look(c).spread));
                let Some(cell) = found else { continue };
                let text = self.sheet.shown(cell);
                let name = &mut names[position];
                let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
                if text.is_empty() || name.ends_with(&text) {
                    continue;
                }
                if !name.is_empty() {
                    name.push(' ');
                }
                name.push_str(&text);
            }
            for (group, position) in self.behind(table, &header[depth..]) {
                let cell = merged(table, line.row, table.columns[group]);
                let words = cell.map(|cell| self.sheet.shown(cell).split_whitespace());
                for word in words.into_iter().flatten() {
                    let name = &mut names[position];
                    if !name.is_empty() {
                        name.push(' ');
                    }
                    name.push_str(word);
                }
            }
        }
        table.set_names(names);
    }

    /// The names behind a merged one in the first of these lines that belong to it, by the places of both.
    fn behind(&self, table: &Table<'a>, lines: &[Line<'a>]) -> Vec<(usize, usize)> {
        let [line, below @ .., last] = lines else {
            return Vec::new();
        };
        let own = |line: &Line<'a>, column: u32| {
            cell_at(line, column).or_else(|| merged(table, line.row, column))
        };
        let cells = |column: u32| {
            let below = below.iter().chain([last]);
            below.filter_map(move |line| own(line, column))
        };
        let texts = |column: u32| -> Vec<_> {
            let texts = cells(column).map(|cell| self.sheet.shown(cell));
            texts.collect()
        };
        let right = |start: (u32, u32)| {
            let at = table.merges.binary_search_by_key(&start, |m| m.start);
            at.map_or(start.1, |at| table.merges[at].end.1)
        };
        let mut behind = Behind::default();
        let (mut names, mut group) = (Vec::new(), None);
        for (position, &column) in table.columns.iter().enumerate() {
            let over = table.spans.over(line.row, column);
            if over.is_some() || cell_at(line, column).is_some() {
                let across = over.filter(|&start| start.0 == line.row && start.1 < column);
                if let Some(start) = across.filter(|_| across != group) {
                    let first = table.position(start.1);
                    behind.group(first, texts(table.columns[first]));
                }
                group = across;
            } else if let Some(start) = group
                && own(last, column).is_some()
            {
                // A name that begins below the group belongs to it, also where it reaches a little further.
                let belongs = cells(column).next().is_some_and(|name| {
                    let covered = (right(start) + 1).saturating_sub(name.column);
                    2 * covered > right((name.row, name.column)) - name.column
                });
                names.extend(belongs.then(|| (table.position(start.1), position)));
                behind.name(position, texts(column));
            }
        }
        names.extend(behind.again());
        names.sort_unstable();
        names.dedup();
        names
    }

    /// The columns at the left up to the last one of the first three that holds mostly text.
    fn count_labels(&self, table: &mut Table<'_>) {
        let body: Vec<_> = table.lines[table.body..].iter().take(SAMPLE).collect();
        let mut labels = 1;
        for (position, &column) in table.columns.iter().enumerate().take(3) {
            let (text, all) = body
                .iter()
                .filter_map(|line| cell_at(line, column))
                .fold((0, 0), |(text, all), c| {
                    (text + usize::from(c.kind == Kind::Text), all + 1)
                });
            if 2 * text > all {
                labels = position + 1;
            }
        }
        table.labels = labels.min(table.columns.len());
    }
}

pub(crate) fn cell_at<'a>(line: &Line<'a>, column: u32) -> Option<&'a Cell> {
    line.cells
        .binary_search_by_key(&column, |c| c.column)
        .ok()
        .map(|i| &line.cells[i])
}

/// Whether an empty row parts line `at` from the line above it. A row that a name reaches down into
/// is not empty.
fn parted(table: &Table<'_>, at: usize) -> bool {
    let (above, below) = (table.lines[at - 1].row, table.lines[at].row);
    let named = |m: &Dimensions| {
        let line = table.lines.partition_point(|line| line.row < m.start.0);
        let line = table.lines.get(line).filter(|line| line.row == m.start.0);
        line.is_some_and(|line| cell_at(line, m.start.1).is_some())
    };
    let mut tall = table.merges.iter().take_while(|m| m.start.0 <= above);
    table.lines[at].at > table.lines[at - 1].at + 1
        && !tall.any(|m| m.end.0 + 1 >= below && named(m))
}

/// The cell whose merged range lies over this position at the top of the table.
fn merged<'a>(table: &Table<'a>, row: u32, column: u32) -> Option<&'a Cell> {
    let (row, column) = table.spans.over(row, column)?;
    table.sheet.at(row, column)
}

/// Whether this line and the next one stand beside a label that is merged down and have nothing but a name
/// each, in the same column, as rows without values do.
fn only_named(table: &Table<'_>, at: usize) -> bool {
    let name = |at: usize| {
        let line = table.lines.get(at)?;
        let [only] = line.cells else { return None };
        let mut over = (table.columns.iter()).map(|&column| merged(table, line.row, column));
        let label = over.next().flatten().is_some();
        (label && !over.any(|cell| cell.is_some())).then_some(only.column)
    };
    name(at).is_some() && name(at) == name(at + 1)
}

/// Whether these lines group the columns below them: one of their texts begins between two columns whose
/// names are the same, down to the line `end`, or one is merged over some groups of the next line and not
/// over all. A form or a title does neither.
fn divides(table: &Table<'_>, above: Range<usize>, end: usize, names: &[String]) -> bool {
    let row = table.lines[end - 1].row;
    let lines = &table.lines[above];
    let cells = lines.iter().flat_map(|line| line.cells);
    let begins: BTreeSet<_> = cells.map(|cell| table.position(cell.column)).collect();
    // A merged cell gives its name to all of its columns.
    let one = |before: usize, at: usize| {
        let [before, own] = [before, at].map(|at| table.spans.over(row, table.columns[at]));
        own.is_some() && own == before
    };
    let mut last = HashMap::new();
    let mut names = names
        .iter()
        .enumerate()
        .filter(|(_, name)| !name.is_empty());
    let apart = names.any(|(at, name)| {
        let before = last.insert(name, at).filter(|&before| !one(before, at));
        before.is_some_and(|before| begins.range(before + 1..=at).next().is_some())
    });
    let wide = |m: &Dimensions| m.end.1 > m.start.1;
    let below = |row, column| (table.merges).partition_point(|m| m.start < (row, column));
    let groups = |m: &Dimensions| {
        let row = m.end.0 + 1;
        let next = below(row, m.start.1)..below(row, m.end.1 + 1);
        let all = next == (below(row, 0)..below(row + 1, 0));
        let next = &table.merges[next];
        !all && next.iter().filter(|m| wide(m)).nth(1).is_some()
            && next.first().is_some_and(|first| first.start.1 == m.start.1)
            && next.last().is_some_and(|last| last.end.1 == m.end.1)
    };
    let rows = lines.first().map_or(0, |line| line.row)..=lines.last().map_or(0, |line| line.row);
    let mut merges = table.merges.iter().filter(|m| rows.contains(&m.start.0));
    apart || merges.any(|m| wide(m) && groups(m))
}

/// The header cell of a column, its own or a merged one.
fn covered<'a>(table: &Table<'a>, first: usize, end: usize, column: u32) -> Option<&'a Cell> {
    table.lines[first..end]
        .iter()
        .rev()
        .find_map(|line| cell_at(line, column).or_else(|| merged(table, line.row, column)))
}
