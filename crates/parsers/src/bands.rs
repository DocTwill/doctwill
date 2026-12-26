//! The tables of one worksheet: runs of rows, and runs of columns inside them.
//!
//! A blank row or column separates two tables. There are five exceptions, and each needs proof in
//! the file: rows and columns that nobody sees, because they are hidden or because they are empty
//! and too thin for any text, part a table only from another one with names of its own; a merged
//! range holds its rows and columns together; the rows after a single blank row carry on the table
//! above when they fit its columns and bring no header of their own, as they do some rows below
//! names that have no values yet; merged cells above a single blank row stay with the names that they
//! divide into groups up to the last one; and values without labels of their own stay with the labels
//! at their left. Tables beside each other can end at different rows, so what stands below the shorter
//! one is read as if it stood alone. Hidden values never show.
use super::{spreadsheet::address, spreadsheet_links::Links};
use crate::room::{End, Gauge, Merged};
use calamine::Dimensions;
use doctwill_core::{Builder, Error, Limits, Merge, Result, Source, TableCell, invalid};
use doctwill_renderers::Grid;
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap, HashSet},
    ops::Range,
    rc::Rc,
};

pub(super) const MAX_ROWS: u32 = 1_048_576;
pub(super) const MAX_COLUMNS: u32 = 16_384;
/// A header with its titles is not longer than this.
const HEADER_ROWS: usize = 6;
/// Rows that can part names from the values below them, where nothing else has these names.
pub(super) const FAR: u32 = 5;
/// Rows of words above the first values of a table that can hold its names. A column that says `end
/// of row` everywhere makes several cells of every title.
const WORDS: usize = 16;
/// Parts of a sheet that are further apart than this are never one table.
const GAP: usize = 256;
/// The cells that a sheet keeps to read parts beside each other again, at most, and the rows of a
/// table that keep them until an empty column shows such parts.
const KEPT: (usize, usize) = (1 << 18, 64);
/// So many cells of a table say whether a word below it is one of its values.
const KNOWN: usize = 1 << 10;
/// Parts inside parts of a sheet are read to this depth.
const DEPTH: usize = 8;
/// Values stand at most this many empty columns away from their labels.
const SPACERS: usize = 6;
/// Names that tables repeat from a header above them take at most this many bytes on a sheet, and
/// this many more for each column of a table. A long name above many small tables would fill the
/// memory.
const NAMES: (usize, usize) = (1 << 16, 64);

/// A line of names alone is at most this many rows above the table that it names, as a title is.
const NEAR: u32 = 4;

/// Empty rows lower than this and empty columns narrower than this, in points, look like a line and
/// not like a gap: the smallest print does not fit in. All of those side by side count together.
pub(super) const LINE: f32 = 6.0;
/// How many columns of a table say whether the lines between them go on through an empty row.
const LOOKED_AT: usize = 64;
/// What shows takes a pixel of the screen or more.
const PIXEL: f32 = 0.75;
/// The width of a digit in the usual type, which is the unit of the columns of a workbook.
pub(super) const DIGIT: f32 = 5.25;

/// Which rows and columns of a sheet do not show, and which of them are too thin to make a gap.
pub(super) trait Hiding {
    fn row(&self, row: u32) -> bool;
    fn column(&self, column: u32) -> bool;
    /// The height of a row that shows, where the file gives one below `LINE`.
    fn low(&self, _row: u32) -> Option<f32> {
        None
    }
    /// The width of a column that shows, where the file gives one below `LINE`.
    fn narrow(&self, _column: u32) -> Option<f32> {
        None
    }
    /// Between how many of these columns there is a line in this empty row.
    fn lines(&self, _row: u32, _columns: &[u32]) -> usize {
        0
    }
    /// The row behind this hidden one, or behind all that the file hides together with it.
    fn behind(&self, row: u32) -> u32 {
        row + 1
    }
    /// Those of these rows that show.
    fn shown(&self, rows: Range<u32>) -> impl Iterator<Item = u32>
    where
        Self: Sized,
    {
        let mut next = rows.start;
        std::iter::from_fn(move || {
            while next < rows.end && self.row(next) {
                next = self.behind(next);
            }
            let row = next;
            next = next.saturating_add(1);
            (row < rows.end).then_some(row)
        })
    }
    /// Those of these empty rows that keep a place in their table. What is no gap has none.
    fn kept(&self, rows: Range<u32>) -> impl Iterator<Item = u32>
    where
        Self: Sized,
    {
        self.shown(rows).filter(|&row| self.low(row).is_none())
    }
    /// How many blank rows a person sees in these empty ones, up to `FAR`.
    fn blanks(&self, rows: Range<u32>) -> u32
    where
        Self: Sized,
    {
        let (mut blanks, mut height) = (0, 0.0);
        for row in self.shown(rows) {
            height += self.low(row).unwrap_or(LINE).max(PIXEL);
            if height >= LINE {
                (blanks, height) = (blanks + 1, 0.0);
            }
            if blanks == FAR {
                break;
            }
        }
        blanks
    }
    /// Whether a person sees no gap in these empty columns.
    fn closes(&self, columns: Range<u32>) -> bool {
        let few = columns.len() <= GAP;
        let shown = columns.filter(|&column| !self.column(column));
        let mut widths = shown.map(|column| self.narrow(column).unwrap_or(LINE).max(PIXEL));
        few && widths
            .try_fold(0.0, |sum, width| {
                (sum + width < LINE).then_some(sum + width)
            })
            .is_some()
    }
}

/// How many blank rows a person sees in these empty ones below a table with these columns. Where
/// the lines between its columns go on through all of them, they are rows of the table that nobody
/// has filled in, and there is no gap. A third of the lines is enough: some frames leave out others.
/// Those around a table do not count, as one box can hold two tables. Titles and lists have no
/// columns, and a blank row parts them from what is below.
fn gap(rows: Range<u32>, columns: Option<impl Iterator<Item = u32>>, hidden: &impl Hiding) -> u32 {
    let blanks = hidden.blanks(rows.clone());
    let Some(columns) = columns.filter(|_| (1..FAR).contains(&blanks)) else {
        return blanks;
    };
    let mut columns: Vec<_> = columns.collect();
    columns.sort_unstable();
    columns.dedup();
    columns.truncate(LOOKED_AT);
    let goes_on = |row| {
        let lines = hidden.lines(row, &columns);
        lines > 0 && 3 * lines >= columns.len() - 1
    };
    match hidden.shown(rows).all(goes_on) {
        true => 0,
        false => blanks,
    }
}

/// What a cell holds, as far as it tells something about its column.
pub(super) enum Value<'a> {
    Text(&'a str),
    Number(f64),
    /// With a number that tells it from another date.
    Date(u64),
    /// Booleans, errors and formulas without a result. They fit any column.
    Other,
}

pub(crate) const TEXT: u8 = 1;
pub(crate) const NUMBER: u8 = 2;
pub(crate) const DATE: u8 = 4;
/// A whole number that can be a year, or one of several that count up from column to column.
/// Headers often hold years and dates.
pub(crate) const YEAR: u8 = 8;
pub(crate) const OTHER: u8 = 16;
const LABELS: u8 = TEXT | DATE | YEAR;
pub(crate) const VALUES: u8 = NUMBER | DATE | YEAR;

fn fits(found: u8, column: u8) -> bool {
    let wide = |kinds: u8| {
        if kinds & YEAR == 0 {
            kinds
        } else {
            kinds | NUMBER
        }
    };
    found & OTHER != 0
        || column & !OTHER == 0
        || wide(found) & wide(column) & (TEXT | NUMBER | DATE) != 0
}

#[derive(Clone, Copy)]
struct Seen {
    column: u32,
    kind: u8,
    /// Tells a text or a date from another one. The bits of a number.
    words: u64,
    /// A date, or a text with a letter. Only these can name a row.
    names: bool,
    /// Whether it can name a column: such a cell, a year, or a text such as `2019/20`. A mark such as
    /// `-` cannot, nor a number that is stored as a text, nor a label such as `Month:`.
    speaks: bool,
    /// A text with a digit in it.
    digits: bool,
}

impl Seen {
    fn number(&self) -> Option<f64> {
        (self.kind & (NUMBER | YEAR) != 0).then(|| f64::from_bits(self.words))
    }
}

/// A number that tells a text from another one. The start of a long text is enough.
pub(super) fn mark(text: &str) -> u64 {
    let bytes = &text.as_bytes()[..text.len().min(256)];
    bytes.chunks(8).fold(text.len() as u64, |mark, chunk| {
        let mut word = [0; 8];
        word[..chunk.len()].copy_from_slice(chunk);
        let mark = mark ^ u64::from_le_bytes(word);
        mark.wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(29)
    })
}

/// The cell of a row in this column.
fn at(cells: &[Seen], column: u32) -> Option<&Seen> {
    let i = cells.binary_search_by_key(&column, |cell| cell.column);
    i.ok().map(|i| &cells[i])
}

/// The first row of a table with several cells, which is where its header would be.
struct Head {
    row: u32,
    kinds: u8,
    cells: Vec<Seen>,
}

impl Head {
    fn kind(&self, column: u32) -> u8 {
        at(&self.cells, column).map_or(0, |cell| cell.kind)
    }
    fn repeats(&self, other: &Self) -> bool {
        self.kinds == TEXT
            && self.cells.len() == other.cells.len()
            && self
                .cells
                .iter()
                .zip(&other.cells)
                .all(|(a, b)| a.words == b.words)
    }
}

/// Whether no two of these cells say the same.
fn differ(cells: &[Seen]) -> bool {
    let mut words: Vec<_> = cells.iter().map(|cell| cell.words).collect();
    words.sort_unstable();
    words.windows(2).all(|pair| pair[0] != pair[1])
}

/// A number that tells a row of names from another one. It has three or more, and nothing else.
fn spoken(cells: &[Seen]) -> Option<u64> {
    let names = cells.len() > 2 && cells.iter().all(|cell| cell.kind == TEXT && cell.speaks);
    let mark = |mark: u64, cell: &Seen| {
        (mark ^ cell.words)
            .wrapping_mul(0x9E37_79B9_7F4A_7C15)
            .rotate_left(29)
    };
    names.then(|| cells.iter().fold(0, mark))
}

/// The numbers of a column count up by one in a numbered list.
#[derive(Clone, Copy)]
enum Count {
    Empty,
    Up(f64, f64),
    Broken,
}

impl Count {
    fn then(self, next: Self) -> Self {
        match (self, next) {
            (Self::Empty, count) | (count, Self::Empty) => count,
            (Self::Up(first, last), Self::Up(next, end)) if next == last + 1.0 => {
                Self::Up(first, end)
            }
            _ => Self::Broken,
        }
    }
}

/// The rows a column fills, and what it holds below the head.
struct Column {
    first: u32,
    last: u32,
    kinds: u8,
    /// The number of cells above, in and below the head.
    cells: usize,
    /// The number of cells that can name their row.
    names: usize,
    /// The number of texts with a digit.
    digits: usize,
    /// Whether the header has a name for it. A mark such as `*` is none.
    named: bool,
    /// The cells below the header: how many are values, how many are words, and what they hold.
    /// Marks such as `-`, which can stand for a number, do not count.
    values: usize,
    words: usize,
    data: u8,
    count: Count,
    /// Whether a text of its own stands above the head in this column, and whether that text
    /// reaches over the next columns.
    title: bool,
    wide: bool,
}

impl Column {
    const EMPTY: Self = Self {
        first: u32::MAX,
        last: 0,
        kinds: 0,
        cells: 0,
        names: 0,
        digits: 0,
        named: false,
        values: 0,
        words: 0,
        data: 0,
        count: Count::Empty,
        title: false,
        wide: false,
    };
    fn add(&mut self, first: u32, last: u32, kinds: u8) {
        self.first = self.first.min(first);
        self.last = self.last.max(last);
        self.kinds |= kinds;
    }
    /// Whether it can name the rows: half of its cells, or more, are dates or have a letter. A title
    /// above them can be the other half.
    fn labels(&self) -> bool {
        self.kinds & (NUMBER | YEAR | OTHER) == 0 && self.names * 2 >= self.cells
    }
}

/// What rows hold where they go on after empty cells.
#[derive(Default)]
struct Leap {
    rows: usize,
    /// The rows below the head. In some of them a value follows, in others the name of the values
    /// after it.
    body: usize,
    values: usize,
    names: usize,
}

impl Leap {
    fn add(&mut self, other: &Self) {
        self.rows += other.rows;
        self.body += other.body;
        self.values += other.values;
        self.names += other.names;
    }
}

/// A column that follows empty cells, the last filled one before them, and the nearest one at the
/// left that names the row.
type Place = (u32, Option<u32>, Option<u32>);

/// A row of words below values. What follows tells whether it belongs to them or begins a table.
struct Waiting {
    row: u32,
    cells: Vec<Seen>,
    /// Hidden columns with data in this row.
    hidden: Vec<u32>,
}

impl Waiting {
    /// A single text, such as the title of a table. It can have a number before it. What the row
    /// below says as well in the same column, such as `end of row`, does not count.
    fn title(&self, below: &Self) -> Option<&Seen> {
        let own =
            |cell: &&Seen| at(&below.cells, cell.column).is_none_or(|b| b.words != cell.words);
        let mut own = self.cells.iter().filter(own);
        let title = match (own.next(), own.next(), own.next()) {
            (Some(title), None, _) => title,
            (Some(number), Some(title), None) if !number.names => title,
            _ => return None,
        };
        Some(title).filter(|title| title.names)
    }
    /// Whether it has names for most values of the row below it.
    fn names(&self, next: &[Seen]) -> bool {
        let values = next.iter().filter(|cell| cell.kind & VALUES != 0);
        let named = |cell: &&Seen| at(&self.cells, cell.column).is_some_and(|name| name.speaks);
        values.clone().filter(named).count() * 2 > values.count()
    }
    /// Whether it can hold names for groups of the columns that the row below names: each one stands
    /// above another name, or at the left of all.
    fn groups(&self, below: &Self) -> bool {
        let first = below.cells[0].column;
        (self.cells.iter())
            .all(|cell| cell.column < first || at(&below.cells, cell.column).is_some())
    }
}

/// Rows without a separating blank row.
#[derive(Default)]
pub(super) struct Band {
    /// The rows that show.
    pub rows: Vec<u32>,
    pub links: Links,
    columns: BTreeMap<u32, Column>,
    leaps: BTreeMap<Place, Leap>,
    /// Hidden columns that hold data, lie under a merged range or stand between two others.
    hidden: BTreeSet<u32>,
    spans: Vec<Dimensions>,
    /// The first and last row with data, also when they are hidden.
    first: u32,
    last: u32,
    cells: usize,
    /// What the rows above the head hold, which have a single text or number each.
    lone: u8,
    head: Option<Head>,
    /// How many rows of the header below the head have a single text or number.
    alone: usize,
    /// The next row with several cells, and whether it holds only text.
    second: Option<(u32, bool)>,
    /// What all columns hold below the head.
    below: u8,
    /// Whether the header has ended. It goes on with rows of words, years and dates below the head.
    body: bool,
    /// Whether a column has more than one value below the header.
    long: bool,
    /// While the rows of the band are read: the texts that stand alone above the head, and the rows
    /// of the header below it.
    titles: Vec<u64>,
    names: Vec<Vec<Seen>>,
    /// The first rows of nothing but names. One that comes again is the header of another table,
    /// also where this one stands below the lines of a form.
    spoken: Vec<u64>,
    /// Whether it begins right below the band above.
    touches: bool,
    /// The cells from the row `since` on. They tell the tables of a part of the band apart. The
    /// bands above keep `spent` cells.
    kept: Vec<(u32, Seen)>,
    since: u32,
    spent: usize,
    /// Where nobody sees a gap between the bands above and this one: what they are together. Such bands
    /// can be one table and keep their cells together.
    follows: Option<Together>,
}

/// A band with those that it follows.
#[derive(Clone, Copy, Default)]
struct Together {
    rows: usize,
    /// Whether an empty column lies inside of one.
    apart: bool,
    /// Whether one has several cells in a row. Single texts below each other are titles or a list.
    several: bool,
}

/// How a part of a table begins that stands beside others. All names of a table stand above its values,
/// also those of a part at its right.
#[derive(Clone, Default)]
struct Start {
    /// The row that names its columns.
    names: Option<u32>,
    /// The first row with values.
    values: Option<u32>,
    /// Whether this part or the one before it is a list of labels with their values, and begins beside
    /// names of columns in the other.
    list: bool,
}

impl Start {
    /// Whether names stand beside values, which makes the next part another table.
    fn is_apart(&self, next: &Self) -> bool {
        let below = |names: Option<u32>, values: Option<u32>| {
            (names.zip(values)).is_some_and(|(names, values)| names > values)
        };
        next.list || below(next.names, self.values) || below(self.names, next.values)
    }

    fn add(&mut self, next: &Self) {
        self.names = self.names.or(next.names);
        self.values = self.values.min(next.values).or(self.values).or(next.values);
    }
}

/// The first row of a part of a table, whose cells come in reading order, if the part is a list: each
/// row has a label at the left and nothing but values beside it. In the first row that is a number,
/// because a year can be a name.
fn list(cells: &[(u32, Seen)], left: u32) -> Option<u32> {
    let mut rows = cells.chunk_by(|a, b| a.0 == b.0);
    let line = |row: &[(u32, Seen)]| {
        let mut rest = row[1..].iter();
        (row[0].1.column, row[0].1.kind) == (left, TEXT) && rest.all(|(_, c)| c.kind & VALUES != 0)
    };
    let first = rows.next()?;
    let list = line(first)
        && first[1..].iter().any(|(_, cell)| cell.kind == NUMBER)
        && rows.clone().any(|row| row.len() > 1)
        && rows.all(line);
    list.then(|| first[0].0)
}

/// Whether this row of such a part has several cells, all words, and most of them above values. They can
/// say the same.
fn names_in(cells: &[(u32, Seen)], row: u32) -> bool {
    let from = cells.partition_point(|&(at, _)| at < row);
    let to = cells.partition_point(|&(at, _)| at <= row);
    let names = &cells[from..to];
    let says = |(_, cell): &(u32, Seen)| cell.speaks && cell.kind & !LABELS == 0;
    if names.len() < 2 || !names.iter().all(says) {
        return false;
    }
    let mut values = vec![0_i64; names.len()];
    for (_, cell) in &cells[to..] {
        if let Ok(i) = names.binary_search_by_key(&cell.column, |(_, name)| name.column) {
            values[i] += if cell.kind & VALUES == 0 { -1 } else { 1 };
        }
    }
    2 * values.iter().filter(|&&values| values > 0).count() > names.len()
}

/// Consecutive columns and the rows they fill. Hidden columns in between are left out.
pub(super) struct Region {
    pub left: u32,
    pub right: u32,
    hidden: Vec<u32>,
    rows: Range<usize>,
    /// What these cells are on their own, where they do not go on as far as the band does.
    own: Option<Rc<Band>>,
}

impl Region {
    fn contains(&self, column: u32) -> bool {
        (self.left..=self.right).contains(&column)
    }
    /// Its columns that show.
    fn columns(&self) -> impl Iterator<Item = u32> {
        (self.left..=self.right).filter(|column| self.hidden.binary_search(column).is_err())
    }
    /// The number of columns that show from the left edge up to this one.
    fn index(&self, column: u32) -> usize {
        (column - self.left) as usize - self.hidden.partition_point(|&h| h < column)
    }
    fn width(&self) -> usize {
        self.index(self.right) + 1
    }
    /// Its rows, as positions in the rows of the band.
    pub fn rows(&self) -> Range<usize> {
        self.rows.clone()
    }
}

/// Collects the filled cells of a worksheet, in reading order.
#[derive(Default)]
pub(super) struct Bands {
    bands: Vec<Band>,
    /// The last row with data, and the first one after the last blank row.
    last: Option<u32>,
    start: u32,
    separated: bool,
    /// The first row behind the last gap, and whether nobody sees that gap.
    close: (u32, bool),
    row: Vec<Seen>,
    /// The rows of words right above the row at hand.
    waiting: Vec<Waiting>,
    /// Hidden columns with data in this row.
    aside: (u32, Vec<u32>),
    /// How many hidden rows hold data, the last of them, and one bit for each
    /// hidden column that holds data.
    concealed: (usize, Option<u32>, Vec<u64>),
}

impl Bands {
    /// How many hidden rows and how many hidden columns hold data.
    pub fn concealed(&self) -> (usize, usize) {
        let columns = self
            .concealed
            .2
            .iter()
            .map(|bits| bits.count_ones() as usize);
        (self.concealed.0, columns.sum())
    }

    fn reach(&mut self, row: u32) {
        if self.last.is_none_or(|last| row > last + 1) {
            self.separated = true;
            self.start = row;
        }
        self.last = Some(row);
        if !self.separated {
            self.bands.last_mut().unwrap().last = row;
        }
    }

    /// Any filled cell of a hidden row.
    pub fn hidden_row(&mut self, row: u32) {
        if self.concealed.1 != Some(row) {
            self.concealed.0 += 1;
            self.concealed.1 = Some(row);
        }
        if self.last.is_none_or(|last| row > last) {
            self.end_row();
            self.reach(row);
        }
    }

    /// Hidden rows, each with a filled cell.
    pub fn hidden_rows(&mut self, rows: Range<u32>) {
        if rows.is_empty() {
            return;
        }
        self.hidden_row(rows.start);
        self.concealed.0 += rows.len() - 1;
        self.concealed.1 = Some(rows.end - 1);
        if self.last.is_some_and(|last| rows.end - 1 > last) {
            self.last = Some(rows.end - 1);
            if !self.separated {
                self.bands.last_mut().unwrap().last = rows.end - 1;
            }
        }
    }

    fn is_open(&self, row: u32) -> bool {
        self.bands
            .last()
            .is_some_and(|band| band.rows.last() == Some(&row))
    }

    /// A filled cell of a hidden column, in a row that shows.
    pub fn hidden_column(&mut self, row: u32, column: u32) {
        let (word, bit) = ((column / 64) as usize, column % 64);
        let bits = &mut self.concealed.2;
        if word < MAX_COLUMNS.div_ceil(64) as usize {
            if bits.len() <= word {
                bits.resize(word + 1, 0);
            }
            bits[word] |= 1 << bit;
        }
        if self.aside.0 != row {
            if !self.is_open(row) {
                self.end_row();
            }
            self.aside.0 = row;
            self.aside.1.clear();
        }
        self.aside.1.push(column);
    }

    /// A filled cell that shows. Returns the rows it belongs to.
    pub fn cell(&mut self, row: u32, column: u32, value: Value<'_>) -> &mut Band {
        let (mut words, mut names, mut speaks, mut digits) = (0, false, false, false);
        let kind = match value {
            Value::Text(text) => {
                let text = text.trim();
                names = text.contains(char::is_alphabetic);
                digits = text.bytes().any(|b| b.is_ascii_digit());
                speaks = if names {
                    // `Month:` is the label of the value beside it.
                    !text.ends_with([':', '：'])
                } else {
                    digits && doctwill_core::Shown::of(text) != doctwill_core::Shown::Number
                };
                words = mark(text);
                TEXT
            }
            Value::Number(n) => {
                words = n.to_bits();
                if n.fract() == 0.0 && (1900.0..=2100.0).contains(&n) {
                    YEAR
                } else {
                    NUMBER
                }
            }
            Value::Date(date) => {
                (words, names, speaks) = (date, true, true);
                DATE
            }
            Value::Other => OTHER,
        };
        let seen = Seen {
            column,
            kind,
            words,
            names,
            speaks: speaks || kind == YEAR,
            digits,
        };
        self.seen(row, seen)
    }

    /// Tells whether a person sees a gap before this row. Comes before its cells.
    pub fn reached(&mut self, row: u32, hidden: &impl Hiding) {
        if let Some(last) = self.last.filter(|&last| row > last + 1)
            && self.close.0 != row
        {
            let band = self.bands.last();
            let several = self.row.len() > 1 || band.is_some_and(|band| band.together().several);
            let rows = self.waiting.iter().map(|row| &row.cells);
            let cells = rows
                .chain([&self.row])
                .flat_map(|row| row.iter().take(LOOKED_AT));
            let columns = band.into_iter().flat_map(Band::front);
            let columns = columns.chain(cells.map(|cell| cell.column));
            let blanks = gap(last + 1..row, several.then_some(columns), hidden);
            self.close = (row, blanks == 0);
        }
    }

    fn seen(&mut self, row: u32, seen: Seen) -> &mut Band {
        if !self.is_open(row) {
            self.end_row();
            self.reach(row);
            if std::mem::take(&mut self.separated) {
                self.settle();
                let (_, close) = std::mem::take(&mut self.close);
                self.open(Band {
                    first: self.start,
                    last: row,
                    follows: self.bands.last().filter(|_| close).map(Band::together),
                    ..Default::default()
                });
            }
            self.bands.last_mut().unwrap().rows.push(row);
        }
        self.row.push(seen);
        self.bands.last_mut().unwrap()
    }

    fn open(&mut self, mut band: Band) {
        if let Some(above) = self.bands.last_mut() {
            (above.titles, above.names) = Default::default();
            if band.follows.is_none() && !above.together().apart {
                for above in self.bands.iter_mut().rev() {
                    above.forget(above.last + 1);
                    band.spent = above.spent;
                    if above.follows.is_none() {
                        break;
                    }
                }
            } else {
                band.spent = above.spent + above.kept.len();
            }
        }
        self.bands.push(band);
    }

    fn end_row(&mut self) {
        let Some(band) = self.bands.last_mut() else {
            return;
        };
        let row = *band.rows.last().unwrap();
        let aside = self.aside.0 == row;
        if band.waits(&self.row, &self.waiting) {
            if self.waiting.len() == HEADER_ROWS {
                // Titles and names take fewer rows.
                band.take(self.waiting.remove(0));
            }
            let mut waiting = Waiting {
                row,
                cells: std::mem::take(&mut self.row),
                hidden: Vec::new(),
            };
            if aside {
                waiting.hidden.append(&mut self.aside.1);
            }
            self.waiting.push(waiting);
            return;
        }
        if !self.row.is_empty() {
            self.settle();
        }
        let band = self.bands.last_mut().unwrap();
        if aside {
            band.hidden.extend(self.aside.1.drain(..));
        }
        if !self.row.is_empty() {
            band.observe(row, &mut self.row);
            self.row.clear();
        }
    }

    /// Gives the rows that wait to the values above them, or to a table that begins with them.
    fn settle(&mut self) {
        if self.waiting.is_empty() {
            return;
        }
        let begins = (self.bands.last()).and_then(|band| band.begins(&self.waiting, &self.row));
        if begins.is_none()
            && let Some(band) = self.bands.last_mut()
            && band.is_form()
            && (self.waiting.iter().rfind(|row| row.cells.len() > 1))
                .is_some_and(|names| names.names(&self.row))
        {
            band.reopen();
        }
        for (i, waiting) in std::mem::take(&mut self.waiting).into_iter().enumerate() {
            let above = self.bands.last_mut().unwrap();
            if begins == Some(i) {
                let first = waiting.row;
                let at = above.rows.partition_point(|&row| row < first);
                let mut below = Band {
                    rows: above.rows.split_off(at),
                    first,
                    last: above.last,
                    touches: true,
                    ..Default::default()
                };
                above.last = first - 1;
                below.take(waiting);
                self.open(below);
            } else {
                above.take(waiting);
            }
        }
    }

    pub fn finish(mut self) -> Vec<Band> {
        self.end_row();
        self.settle();
        self.bands
    }
}

impl Band {
    /// Whether this is no table so far but a line such as `Level: | 22 | Month: | 3`, whose values
    /// have no names above them.
    fn is_form(&self) -> bool {
        !self.long && !self.top().flatten().any(|cell| self.names_values(cell))
    }

    /// The first row with several cells and the rows of words below it, up to the first values.
    fn top(&self) -> impl Iterator<Item = &[Seen]> {
        let names = self.names.iter().map(Vec::as_slice);
        self.head.iter().map(|head| &head.cells[..]).chain(names)
    }

    /// Begins with the header again, because the rows so far are above it.
    fn reopen(&mut self) {
        self.body = false;
        for column in self.columns.values_mut() {
            (column.values, column.words, column.data) = (0, 0, 0);
        }
    }

    fn take(&mut self, mut waiting: Waiting) {
        self.hidden.extend(waiting.hidden);
        self.observe(waiting.row, &mut waiting.cells);
    }

    /// Whether a row below the values of this table can be a title, or the names of another table.
    /// Years and dates can be names below a title, or where this table has years and dates as well.
    fn waits(&self, cells: &[Seen], waiting: &[Waiting]) -> bool {
        let known = |cell: &&Seen| {
            let mut own = self.top().filter_map(|row| at(row, cell.column));
            own.any(|own| own.words == cell.words || own.kind & cell.kind & !TEXT != 0)
        };
        self.body
            && !cells.is_empty()
            && cells.iter().all(|cell| cell.kind & LABELS != 0)
            && (!waiting.is_empty()
                || cells.iter().all(|cell| cell.kind == TEXT)
                || cells.iter().filter(known).nth(1).is_some())
    }

    /// The rows of the header, each with the number of rows above it. Below the first one, a row of
    /// words belongs to it if it names a column of values that no row above names. Otherwise it can
    /// be the first row with data, such as `Ulm | n/a | n/a`.
    fn header(&self) -> Vec<(usize, &[Seen])> {
        let mut header = Vec::new();
        let mut above: Vec<&[Seen]> = Vec::new();
        for (i, row) in self.top().enumerate() {
            let names = |cell: &Seen| {
                let named = |row: &&[Seen]| at(row, cell.column).is_some_and(|name| name.speaks);
                self.names_values(cell) && !above.iter().any(named)
            };
            if i == 0 || row.iter().any(names) {
                header.push((i, row));
            }
            above.push(row);
        }
        header
    }

    /// Which of the rows between the values of this table and the row `next` begins another table,
    /// if one does. That table has names of its own, or the ones of this table below another title.
    fn begins(&self, waiting: &[Waiting], next: &[Seen]) -> Option<usize> {
        let several = |row: &Waiting| row.cells.len() > 1;
        let header = self.header();
        let same = |own: &[Seen], cell: &Seen| {
            cell.speaks && at(own, cell.column).is_some_and(|own| own.words == cell.words)
        };
        let named = |cell: &Seen| header.iter().any(|(_, own)| same(own, cell));
        // This also knows the rows of words between the names and the first values.
        let says = |cell: &Seen| self.top().any(|own| same(own, cell));
        // The first row that says again what one of the header says, and the number of the latter.
        let again = |row: &Waiting| {
            let own = header.iter().find(|(_, own)| {
                let found = || row.cells.iter().filter(|cell| same(own, cell));
                let count = found().count();
                let name = found().find(|cell| self.names_values(cell));
                count > 1
                    && count * 2 >= row.cells.len()
                    && name.is_some_and(|name| {
                        // The same word in several columns behind the label, such as `n/a`, is a value.
                        let label = row.cells[0].column;
                        let rest = |cell: &&Seen| ![label, name.column].contains(&cell.column);
                        let mut rest = found().filter(rest).peekable();
                        rest.peek().is_none() || rest.any(|cell| cell.words != name.words)
                    })
            });
            own.map(|&(above, _)| above)
        };
        let mut rows = waiting.iter().enumerate();
        let again = rows.find_map(|(i, row)| Some((i, again(row)?)));
        let last = match again {
            Some((i, _)) => i,
            None => waiting.iter().rposition(several)?,
        };
        // The outer names of its columns stand above, and up to three lines of titles.
        let outer = waiting[..last].iter().rev().enumerate();
        let outer = outer.take_while(|(i, row)| {
            let known = again.is_some_and(|(_, own)| *i < own);
            several(row)
                && row.groups(&waiting[last - i])
                && (known || row.cells.iter().any(|cell| self.is_new(cell)))
        });
        let first = last - outer.count();
        // Such a line at the right edge holds the number of a page, or the unit below a title.
        let edge = waiting[last].cells.last().map_or(0, |cell| cell.column);
        let title = |at: usize| waiting[at].title(&waiting[at + 1]);
        let lines = (0..first)
            .rev()
            .take(3)
            .take_while(|&at| title(at).is_some());
        let top = (lines.min().unwrap_or(first)..first)
            .find(|&at| title(at).is_some_and(|title| title.column < edge))
            .unwrap_or(first);
        let begins = if again.is_some() {
            // The same header once more, as at the top of the next printed page, changes nothing.
            let other = |cell: &Seen| cell.speaks && !says(cell);
            let renamed = || {
                let below = waiting[last + 1..].iter().filter(|row| several(row));
                (waiting[first..=last].iter().flat_map(|row| &row.cells)).any(other)
                    || (below.flat_map(|row| &row.cells))
                        .any(|cell| self.names_values(cell) && other(cell))
            };
            // Words in every second row, such as `D | Fair` above `48.6 | 50`, are values.
            let rare = |cell: &Seen| {
                let column = self.columns.get(&cell.column);
                named(cell) && column.is_some_and(|c| c.values > 1 && c.values >= c.words * 4)
            };
            (top..first)
                .filter_map(title)
                .any(|title| !self.titles.contains(&title.words) && !says(title))
                || waiting[last].cells.iter().any(rare) && renamed()
        } else {
            let known = waiting[first..=last].iter().any(|row| named(&row.cells[0]));
            self.renamed(&waiting[first..=last], next, top < first, known)
        };
        begins.then_some(top)
    }

    /// Whether a cell can be the name of values: its column holds values of another kind, such as
    /// numbers below a word or a year, and few words.
    fn names_values(&self, cell: &Seen) -> bool {
        let column = self.columns.get(&cell.column);
        cell.speaks
            && column.is_some_and(|column| {
                column.data & VALUES & !cell.kind != 0 && column.values >= column.words * 2
            })
    }

    /// Whether this is the first cell of its kind among the values of its column: a word below
    /// numbers, or a year below amounts.
    fn is_new(&self, cell: &Seen) -> bool {
        let kinds = if cell.kind == TEXT { TEXT } else { LABELS };
        let column = self.columns.get(&cell.column);
        cell.speaks && column.is_none_or(|column| column.data & kinds == 0)
    }

    /// Whether these rows name the columns of the values `next` below them, as the first words among
    /// the numbers of several columns. Below a title that is proof enough. Without one, the first
    /// column must have the same name as before, if that is `known`, or none, as remarks in place of
    /// the values of a row stand behind its label.
    fn renamed(&self, names: &[Waiting], next: &[Seen], titled: bool, known: bool) -> bool {
        let Some(last) = names.last().filter(|names| names.names(next)) else {
            return false;
        };
        let (mut values, mut new, mut long) = (0, 0, false);
        for cell in next.iter().filter(|cell| cell.kind & VALUES != 0) {
            values += 1;
            if at(&last.cells, cell.column).is_some_and(|name| self.is_new(name)) {
                new += 1;
                let above = self.columns.get(&cell.column);
                long |= above.is_some_and(|column| column.values > 1);
            }
        }
        let unlabelled = known
            || names.iter().any(|row| {
                let column = self.columns.get(&row.cells[0].column);
                column.is_none_or(|column| column.names * 2 < column.cells)
            });
        let years = (names.iter().flat_map(|row| &row.cells)).any(|cell| cell.kind != TEXT);
        let proof = match (titled, new) {
            (true, 1) => values == 1 && unlabelled,
            (true, _) => new > 1 && (unlabelled || !years),
            (false, _) => new > 1 && unlabelled && long,
        };
        // A word that several columns share, such as `n/a`, is a value.
        proof && names.iter().any(|row| differ(&row.cells))
    }

    fn observe(&mut self, row: u32, cells: &mut Vec<Seen>) {
        let next = |a: &Seen, b: &Seen| {
            let (a, b) = (a.number(), b.number().filter(|_| b.column == a.column + 1));
            a.is_some_and(|n| n.fract() == 0.0 && b == Some(n + 1.0))
        };
        for run in cells.chunk_by_mut(next).filter(|run| run.len() > 2) {
            run.iter_mut().for_each(|cell| cell.kind = YEAR);
        }
        let kinds = cells.iter().fold(0, |kinds, cell| kinds | cell.kind);
        self.cells += cells.len();
        let mut below = self.head.is_some();
        // A row that says the same in every column, such as a unit, names none of them.
        let several = cells.len() > 1
            && (below || kinds != TEXT || cells.iter().any(|c| c.words != cells[0].words));
        // Values can have a head of text. A head with values is data as well.
        below |= several && kinds != TEXT;
        self.leap(cells, below);
        if self.spoken.len() < KEPT.1 {
            self.spoken.extend(spoken(cells));
        }
        self.body |= below && (kinds & !LABELS != 0 || self.names.len() == WORDS);
        for cell in cells.iter() {
            let column = self.columns.entry(cell.column).or_insert(Column::EMPTY);
            column.add(row, row, if below { cell.kind } else { 0 });
            column.cells += 1;
            column.names += usize::from(below && cell.names);
            column.digits += usize::from(cell.digits);
            column.named |= cell.speaks && !self.body && (below || several);
            if self.body && (cell.kind != TEXT || cell.speaks) {
                column.values += usize::from(cell.kind & VALUES != 0);
                column.words += usize::from(cell.kind == TEXT);
                column.data |= cell.kind;
                self.long |= column.values > 1;
            }
            column.title |= self.head.is_none() && !several;
            if let Some(n) = cell.number().filter(|_| below) {
                column.count = column.count.then(Count::Up(n, n));
            }
        }
        self.keep(row, cells);
        if below {
            self.below |= kinds;
        }
        if self.head.is_none() {
            if several {
                self.head = Some(Head {
                    row,
                    kinds,
                    cells: std::mem::take(cells),
                });
                return;
            }
            self.lone |= kinds;
            if self.titles.len() < HEADER_ROWS {
                self.titles.push(cells[0].words);
            }
            return;
        }
        if several && self.second.is_none() {
            self.second = Some((row, kinds == TEXT));
        }
        if !self.body {
            if let [title] = &cells[..] {
                self.titles.push(title.words);
                self.alone += 1;
            }
            self.names.push(std::mem::take(cells));
        }
    }

    /// Whether an empty column lies between its columns.
    fn is_apart(&self) -> bool {
        let (first, last) = (self.columns.keys().next(), self.columns.keys().next_back());
        first
            .zip(last)
            .is_some_and(|(first, last)| (last - first) as usize >= self.columns.len())
    }

    /// The first columns.
    fn front(&self) -> impl Iterator<Item = u32> {
        self.columns.keys().copied().take(LOOKED_AT)
    }

    /// How many blank rows a person sees between this table and the one below it.
    fn gap(&self, below: &Self, hidden: &impl Hiding) -> u32 {
        let several = self.together().several;
        let columns = several.then(|| self.front().chain(below.front()));
        gap(self.last + 1..below.first, columns, hidden)
    }

    /// The empty rows between this table and the one below it that keep a place in both together.
    /// Without a gap there are none.
    fn blank(&self, below: &Self, hidden: &impl Hiding) -> impl Iterator<Item = u32> {
        let gap = self.gap(below, hidden) > 0;
        hidden.kept(self.last + 1..below.first).filter(move |_| gap)
    }

    fn together(&self) -> Together {
        let above = self.follows.unwrap_or_default();
        Together {
            rows: above.rows + self.rows.len(),
            apart: above.apart || self.is_apart(),
            several: above.several || self.head.is_some(),
        }
    }

    /// Keeps the cells of a row while the table is short or has an empty column inside.
    fn keep(&mut self, row: u32, cells: &[Seen]) {
        let Together { rows, apart, .. } = self.together();
        let few = rows <= KEPT.1 || apart;
        if few && self.spent + self.kept.len() + cells.len() <= KEPT.0 {
            self.kept.extend(cells.iter().map(|&seen| (row, seen)));
        } else {
            self.forget(row + 1);
        }
    }

    /// Drops the cells of the rows above this one.
    fn forget(&mut self, row: u32) {
        (self.kept, self.since) = (Vec::new(), row);
    }

    /// Notes what follows the empty cells of a row.
    fn leap(&mut self, cells: &[Seen], below: bool) {
        let (mut at, mut name) = (0, None);
        while at < cells.len() {
            let together = cells[at..]
                .windows(2)
                .take_while(|pair| pair[0].column + 1 == pair[1].column);
            let run = &cells[at..=at + together.count()];
            let before = at.checked_sub(1).map(|i| &cells[i]);
            let first = &run[0];
            let place = (first.column, before.map(|cell| cell.column), name);
            let leap = self.leaps.entry(place).or_default();
            leap.rows += 1;
            if below {
                leap.body += 1;
                if !first.names {
                    // A number right before a text can be the number or code of what it names.
                    leap.values += usize::from(run.get(1).is_none_or(|next| !next.names));
                } else if run[1..].iter().any(|cell| !cell.names) {
                    leap.names += 1;
                } else if run.len() == 1 && first.kind == DATE {
                    leap.values += 1;
                }
            }
            name = (run.iter().rev())
                .find(|cell| cell.names)
                .map_or(name, |cell| Some(cell.column));
            at += run.len();
        }
    }

    /// Ends the band above this row. Returns whether a row is left.
    fn cut(&mut self, end: u32) -> bool {
        let rows = self.rows.partition_point(|&row| row < end);
        if rows == 0 || self.last < end {
            return rows > 0;
        }
        let last = end - 1;
        self.rows.truncate(rows);
        self.last = last;
        let mut empty = Vec::new();
        self.columns.retain(|&place, column| {
            column.last = column.last.min(last);
            // It has no rows of its own, for it stands between two others.
            if column.first == u32::MAX {
                empty.push(place);
            }
            column.first < end || column.first == u32::MAX
        });
        for column in empty {
            let sides = [column.checked_sub(1), column.checked_add(1)];
            let there = |side: Option<u32>| side.is_some_and(|c| self.columns.contains_key(&c));
            if !sides.into_iter().all(there) {
                self.columns.remove(&column);
            }
        }
        self.spans.retain_mut(|span| {
            span.end.0 = span.end.0.min(last);
            span.start.0 < end && span.start != span.end
        });
        self.kept.retain(|&(row, _)| row < end);
        self.head.take_if(|head| head.row >= end);
        self.second.take_if(|(row, _)| *row >= end);
        true
    }

    /// The merged ranges that start in these rows.
    pub fn merges(&self) -> &[Dimensions] {
        &self.spans
    }

    /// The number of cells to print, at most.
    pub fn area(&self) -> usize {
        self.columns.len().saturating_mul(self.rows.len())
    }

    /// Takes an empty column into the table.
    pub fn bridge(&mut self, column: u32) {
        self.columns.entry(column).or_insert(Column::EMPTY);
    }

    /// Whether the columns on the right need the rows on the left. They do when they are a single
    /// column that fills the same rows, and when they hold values that only the names on the left
    /// explain. `names` is the number of rows that the left side names.
    fn belongs(&self, left: &Region, names: usize, right: &Region) -> bool {
        let (mut all, mut named) = (Leap::default(), Leap::default());
        let mut facing = BTreeMap::new();
        let places = (right.left, None, None)..=(right.right, Some(u32::MAX), Some(u32::MAX));
        for (&(column, before, name), leap) in self.leaps.range(places) {
            if before.is_some_and(|before| before >= right.left) {
                continue;
            }
            all.add(leap);
            if name.is_some_and(|name| left.contains(name)) {
                named.add(leap);
            }
            if column == right.left
                && let Some(before) = before.filter(|&before| left.contains(before))
            {
                *facing.entry(before).or_insert(0) += leap.rows;
            }
        }
        let lead = &self.columns[&right.left];
        if matches!(lead.count, Count::Up(first, last) if last >= first + 2.0) {
            return false;
        }
        let mut rest = self.columns.range(right.left..=right.right).skip(1);
        let same = rest.all(|(_, column)| column.cells == 0)
            && (facing.iter())
                .any(|(c, rows)| rows * 10 >= self.columns[c].cells.max(lead.cells) * 9);
        same || named.values > 0
            && named.values * 2 >= all.body
            && named.body * 3 >= names
            && all.names * 10 <= all.body
    }

    /// How each of these parts of the band begins.
    fn starts(&self, regions: &[Region]) -> Vec<Start> {
        let mut parts: Vec<(Bands, Vec<(u32, Seen)>)> = Vec::new();
        parts.resize_with(regions.len(), Default::default);
        let kept = self.since <= self.first;
        for &(row, seen) in self.kept.iter().filter(|_| kept) {
            let i = regions.partition_point(|region| region.right < seen.column);
            if (regions.get(i)).is_some_and(|region| region.contains(seen.column)) {
                parts[i].0.seen(row, seen);
                parts[i].1.push((row, seen));
            }
        }
        let names = |bands: Bands| {
            let first = bands
                .finish()
                .into_iter()
                .find(|band| band.head.is_some())?;
            first.is_headed().then(|| first.head.unwrap().row)
        };
        let beside = |i: usize| {
            let (one, other) = (
                (&parts[i - 1].1, &regions[i - 1]),
                (&parts[i].1, &regions[i]),
            );
            let list = |a: (&Vec<_>, &Region), b: (&Vec<_>, &Region)| {
                list(a.0, a.1.left).is_some_and(|row| names_in(b.0, row))
            };
            list(one, other) || list(other, one)
        };
        let lists: Vec<_> = (0..parts.len()).map(|i| i > 0 && beside(i)).collect();
        let parts = parts.into_iter().zip(regions).zip(lists);
        let start = parts.map(|(((bands, cells), region), list)| {
            // The number of a row is no value.
            let value = |cell: &Seen| cell.kind & VALUES != 0 && cell.column > region.left;
            let values = cells.iter().find(|(_, cell)| value(cell));
            Start {
                names: names(bands),
                values: values.map(|&(row, _)| row),
                list,
            }
        });
        start.collect()
    }

    /// Takes the empty columns before such a part into the table. `spare` is the number of empty
    /// cells that this may add.
    fn attach(&mut self, hidden: &impl Hiding, spare: &mut usize) {
        let regions = self.regions();
        let closed = |pair: &[Region]| hidden.closes(pair[0].right + 1..pair[1].left);
        let starts = match regions.windows(2).any(closed) {
            true => self.starts(&regions),
            false => vec![Start::default(); regions.len()],
        };
        let mut regions = regions.into_iter().zip(starts);
        let names = |region: &Region| {
            (self.columns.range(region.left..=region.right))
                .map(|(_, column)| column.names)
                .max()
                .unwrap_or(0)
        };
        let (mut left, mut start) = regions.next().unwrap();
        let mut named = names(&left);
        let mut room = self.allowance().min(*spare);
        let mut bridges = Vec::new();
        for (region, next) in regions {
            let gap = left.right + 1..region.left;
            let shown = || gap.clone().filter(|&column| !hidden.column(column)).count();
            if gap.len() <= GAP
                && let shown = shown()
                && shown <= SPACERS
                && let padding = shown.saturating_mul(self.rows.len()) + gap.len() - shown
                && padding <= room
                && (hidden.closes(gap.clone()) && !start.is_apart(&next)
                    || self.belongs(&left, named, &region))
            {
                room -= padding;
                *spare -= padding;
                bridges.push(gap);
                named = named.max(names(&region));
                left.right = region.right;
                left.rows =
                    left.rows.start.min(region.rows.start)..left.rows.end.max(region.rows.end);
                start.add(&next);
            } else {
                named = names(&region);
                (left, start) = (region, next);
            }
        }
        for column in bridges.into_iter().flatten() {
            if hidden.column(column) {
                self.hidden.insert(column);
            } else {
                self.bridge(column);
            }
        }
    }

    /// The number of empty cells that a table of this size can take in.
    fn allowance(&self) -> usize {
        64 + 8 * self.cells
    }

    /// Adds the rows below, except for the row numbers themselves.
    fn absorb(&mut self, below: Self) {
        for (column, seen) in below.columns {
            let column = self.columns.entry(column).or_insert(Column::EMPTY);
            if self.head.is_none() {
                column.title |= seen.title;
                column.wide |= seen.wide;
            }
            column.add(seen.first, seen.last, seen.kinds);
            column.cells += seen.cells;
            column.names += seen.names;
            column.digits += seen.digits;
            column.named |= seen.named;
            column.values += seen.values;
            column.words += seen.words;
            column.count = column.count.then(seen.count);
        }
        for (place, leap) in below.leaps {
            self.leaps.entry(place).or_default().add(&leap);
        }
        self.below |= below.below;
        self.alone += below.alone;
        if self.head.is_none() {
            self.head = below.head;
            self.second = below.second;
        } else if let Some(head) = below.head {
            self.second.get_or_insert((head.row, head.kinds == TEXT));
            self.below |= head.kinds;
            for cell in head.cells {
                self.columns
                    .entry(cell.column)
                    .or_insert(Column::EMPTY)
                    .kinds |= cell.kind;
            }
        }
        if below.since > below.first {
            (self.kept, self.since) = (below.kept, below.since);
        } else {
            self.kept.extend(below.kept);
        }
        let room = KEPT.1.saturating_sub(self.spoken.len());
        self.spoken.extend(below.spoken.into_iter().take(room));
        self.spans.extend(below.spans);
        self.hidden.extend(below.hidden);
        self.links.append(below.links);
        self.cells += below.cells;
        self.last = self.last.max(below.last);
    }

    /// Whether the rows below a gap that nobody sees belong to this table. They do unless they bring
    /// names of their own, as another table does. Words alone can be the title of what follows. In a
    /// gap that is `framed` a person sees empty rows, and the lines between the columns go on.
    fn goes_on(&self, below: &Self, bold: &Bold, framed: bool) -> bool {
        let Some(first) = &below.head else {
            let known = below.columns.keys().all(|c| self.columns.contains_key(c));
            return known && (self.head.is_none() || below.lone & TEXT == 0);
        };
        let Some(header) = &self.head else {
            // A name merged over some of the columns, but not over the first one, is no title. One
            // over all columns but the first or the second is, because these name the rows.
            let ends = |band: &Self| {
                let mut columns = band.columns.keys().copied();
                Some((columns.next()?, columns.next_back()?))
            };
            let Some(((from, to), (_, right))) = ends(self).zip(ends(below)) else {
                return false;
            };
            let before = below.columns.range(..from).count();
            let merged = self.spans.iter().any(|span| span.end.1 > span.start.1);
            return merged && (before > 0 && to < right || before > 2 && to == right);
        };
        if first.repeats(header) || self.said(first) || self.is_front(below) {
            return false;
        }
        // The outer names of its columns, which are one row, or no names at all
        let only_names = self.second.is_none()
            && self.names_only()
            && header.cells.iter().all(|cell| cell.speaks);
        let opens_group = || {
            let values = |column: &Column| column.kinds & VALUES != 0;
            below.columns.values().any(values) && self.opens_group(below)
        };
        only_names
            || !(framed && below.renames(self, bold))
                && (!below.has_names(self, bold) && !below.asks() || opens_group())
    }

    /// Whether the first row names what is below it, in the same lines as the table above but behind
    /// empty rows, and nothing but its words says so. They stand above values or above texts with
    /// digits, and are no such text and none that the column above holds as well.
    fn renames(&self, above: &Self, bold: &Bold) -> bool {
        let (Some(header), Some(first)) = (&above.head, &self.head) else {
            return false;
        };
        let word = |cell: &Seen| cell.speaks && (cell.kind != TEXT || !cell.digits);
        if first.kinds & !LABELS != 0
            || first.kinds & TEXT == 0
            || !first.cells.iter().all(word)
            || !differ(&first.cells)
            || bold.all(header.row) && !bold.all(first.row)
            // Nobody knows the values of a long table any more.
            || above.since > header.row
        {
            return false;
        }
        let values = |(&c, column): (&u32, &Column)| column.kinds & VALUES & !first.kind(c) != 0;
        let codes = |cell: &&Seen| {
            let column = &self.columns[&cell.column];
            column.digits * 2 >= column.cells
        };
        let proof = match self.columns.iter().any(values) {
            true => !above.opens_group(self),
            false => first.cells.iter().filter(codes).count() > 1,
        };
        if !proof {
            return false;
        }
        let known = |cell: &Seen| {
            let own = above.kept.iter().rev().take(KNOWN);
            let mut own = own.filter(|(row, own)| *row > header.row && own.column == cell.column);
            own.any(|(_, own)| own.words == cell.words)
        };
        first.cells[0].words == header.cells[0].words || !first.cells.iter().any(known)
    }

    /// Whether the values below stand in columns of this table that hold values, or only names so far.
    fn has_values_where(&self, below: &Self) -> bool {
        let values = |column: &Column| column.kinds & VALUES != 0;
        let some = self.columns.values().any(values);
        let mut below = below.columns.iter().filter(|(_, column)| values(column));
        below.all(|(c, _)| {
            let column = self.columns.get(c);
            column.is_some_and(|column| !some || values(column))
        })
    }

    /// Whether it has names of its own below this table: words above values, or words in bold type
    /// above others. Words in place of values are no names: such a row says the same twice, or it has
    /// no bold type although the header has. A title above it makes it one of names, and so do the
    /// first name of the header or half of its names, which come again. The names of another table
    /// also are most names of the header in other columns, or different words above others where
    /// this table has nothing but values.
    fn has_names(&self, above: &Self, bold: &Bold) -> bool {
        let (Some(header), Some(first)) = (&above.head, &self.head) else {
            return false;
        };
        let heavy = bold.all(first.row);
        // A label in bold type, unlike those below it, opens a part with the names at its right.
        let opens = bold.some(first.row)
            && self.second.is_none_or(|(row, _)| !bold.some(row))
            && first.cells.iter().all(|cell| cell.speaks);
        let distinct = || differ(&first.cells);
        if self.renews(header) {
            return true;
        }
        if self.is_headed() {
            let cells = &first.cells;
            let again = |cell: &&Seen| {
                at(&header.cells, cell.column).is_some_and(|name| name.words == cell.words)
            };
            return self.lone != 0
                || cells.first().filter(again).is_some()
                || cells.iter().filter(again).count() * 2 >= cells.len()
                || (heavy || opens || !bold.all(header.row)) && distinct();
        }
        let pure = |cell: &&Seen| {
            let column = above.columns.get(&cell.column);
            column.is_some_and(|column| column.values > 0 && column.words == 0)
        };
        let mut new = first.cells.iter().filter(pure);
        if self.second.is_some()
            && (first.kinds | self.below) & VALUES == 0
            && new.clone().nth(1).is_some()
            && new.all(|cell| cell.speaks)
            && distinct()
        {
            return true;
        }
        // Numbers stored as texts are no names.
        let names = first.cells.iter().filter(|cell| cell.speaks).count();
        let plain =
            || names * 2 > first.cells.len() && self.second.is_some_and(|(row, _)| !bold.all(row));
        let values = |cell: &Seen| {
            let column = above.columns.get(&cell.column);
            column.is_some_and(|column| column.kinds & VALUES != 0)
        };
        first.kinds & !LABELS == 0
            && (heavy && plain() || opens && first.cells[1..].iter().any(values) && distinct())
    }

    /// Whether it begins with several labels such as `Height:` above numbers. No value stands beside
    /// them, so that they name what is below.
    fn asks(&self) -> bool {
        let label = |cell: &Seen| cell.names && !cell.speaks;
        let cells = self.head.as_ref().map_or(&[][..], |head| &head.cells);
        cells.len() > 1 && cells.iter().all(label) && self.below & VALUES != 0
    }

    /// Whether one of the first rows of this table holds all these names, as the header of a table
    /// does that stands below the lines of a form.
    fn said(&self, names: &Head) -> bool {
        spoken(&names.cells).is_some_and(|row| self.spoken.contains(&row)) && differ(&names.cells)
    }

    /// Whether this begins with most names of another header, two of them or more above values. They
    /// can stand in other columns than there.
    fn renews(&self, header: &Head) -> bool {
        let Some(first) = &self.head else {
            return false;
        };
        let count = first.cells.len().max(header.cells.len());
        if first.kinds & !LABELS != 0 || first.cells.len() * 2 <= count {
            return false;
        }
        let names: HashSet<u64> = header.cells.iter().map(|cell| cell.words).collect();
        let again = |cell: &&Seen| cell.speaks && names.contains(&cell.words);
        let again = first.cells.iter().filter(again);
        let values = again
            .clone()
            .filter(|cell| self.columns[&cell.column].values > 0);
        values.count() > 1 && again.count() * 2 > count
    }

    /// Whether it begins with words or years above values, as a table does. Most columns of nothing
    /// but values have a name, not counting the numbers of the rows: a text above one of them, such
    /// as `not known`, can also stand for a value.
    fn is_headed(&self) -> bool {
        let Some(head) = &self.head else {
            return false;
        };
        let values = |(&c, column): (&u32, &Column)| column.kinds & VALUES & !head.kind(c) != 0;
        let pure = (self.columns.values().enumerate())
            .filter(|(_, column)| column.values > 0 && column.words == 0);
        let (named, others): (Vec<_>, Vec<_>) = pure.partition(|(_, column)| column.named);
        head.kinds & !LABELS == 0
            && self.columns.iter().any(values)
            && named.len() > others.iter().filter(|&&(i, _)| i > 0).count()
    }

    /// Whether these parts of the same table may stand below this one: a wide table must not pad a
    /// long narrow one.
    fn room(&self, below: &[&Self], hidden: &impl Hiding, spare: usize) -> bool {
        let columns = below.iter().flat_map(|band| band.columns.keys());
        let new: BTreeSet<_> = columns.filter(|&c| !self.columns.contains_key(c)).collect();
        let width = self.columns.len() + new.len();
        let (mut above, mut rows, mut area) = (self, self.rows.len(), self.area());
        for &band in below {
            rows += above.blank(band, hidden).count() + band.rows.len();
            (above, area) = (band, area + band.area());
        }
        let padding = width.saturating_mul(rows) - area;
        let allowed = below.iter().map(|band| band.allowance()).max().unwrap_or(0);
        padding <= allowed && padding <= spare
    }

    /// Takes in a part of the same table, and the empty rows before it.
    fn join(&mut self, below: Self, hidden: &impl Hiding, spare: &mut usize) {
        let before = self.area() + below.area();
        let blank: Vec<_> = self.blank(&below, hidden).collect();
        self.rows.extend(blank);
        self.rows.extend(&below.rows);
        self.absorb(below);
        *spare = spare.saturating_sub(self.area().saturating_sub(before));
    }

    /// Whether there are only words, few rows of them, from the first with several cells on. The lines
    /// of a title above them do not count.
    fn names_only(&self) -> bool {
        self.head.as_ref().is_some_and(|head| {
            let above = self.rows.partition_point(|&row| row < head.row);
            self.rows.len() - above <= HEADER_ROWS && (head.kinds | self.below) & !LABELS == 0
        })
    }

    /// Whether these are the lines of a title or a form in front of the table below: only words, some
    /// of them alone in their row, and nothing above most columns of that table.
    fn is_front(&self, below: &Self) -> bool {
        let known = |column: &&u32| self.columns.contains_key(column);
        self.alone > 0
            && self.names_only()
            && below.columns.keys().filter(known).count() * 2 < below.columns.len()
    }

    /// Whether this is nothing but the names of the columns below, which some blank rows part from
    /// them: two of them or more stand above values, and no column of values has none.
    fn heads(&self, below: &Self, blanks: u32) -> bool {
        let Some(first) = &below.head else {
            return false;
        };
        let values = below.columns.iter();
        let mut values = values.filter(|(_, column)| column.kinds & VALUES != 0);
        let known = |column: &u32| self.columns.get(column);
        let named = values
            .clone()
            .filter(|&(column, _)| known(column).is_some_and(|names| names.named));
        blanks < FAR
            && self.names_only()
            && first.kinds & VALUES != 0
            && named.count() > 1
            && values.all(|(column, _)| known(column).is_some())
    }

    /// Whether the last row holds nothing but merged cells side by side that divide the names in the first
    /// row below up to the last one, as `First half | Second half` do. Only titles stand above it. The
    /// first names, which are those of the labels, stand beside the groups, or all groups have the same.
    fn groups(&self, below: &Self) -> bool {
        let (Some(line), Some(names)) = (&self.head, &below.head) else {
            return false;
        };
        let near = self.rows.last() == Some(&line.row) && below.rows.first() == Some(&names.row);
        let (heads, names) = (&line.cells, &names.cells);
        if !near || below.rows.len() < 2 || !heads.iter().chain(names).all(|cell| cell.speaks) {
            return false;
        }
        let ends = |band: &Self, row: u32| -> BTreeMap<u32, u32> {
            let spans = band.spans.iter().filter(|span| span.start.0 == row);
            spans.map(|span| (span.start.1, span.end.1)).collect()
        };
        let (over, wide) = (ends(self, line.row), ends(below, below.rows[0]));
        let end = |name: &Seen| *wide.get(&name.column).unwrap_or(&name.column);
        let under = |head: &Seen| {
            let right = *over.get(&head.column)?;
            let from = names.partition_point(|name| name.column < head.column);
            let upto = names.partition_point(|name| name.column <= right);
            let under = &names[from..upto];
            let (first, last) = (under.first()?, under.last()?);
            let whole = first.column == head.column && end(last) == right;
            (whole && under.len() > 1).then_some((right, under))
        };
        let Some(groups) = heads.iter().map(under).collect::<Option<Vec<_>>>() else {
            return false;
        };
        let words = |under: &[Seen]| under.iter().map(|name| name.words).collect::<Vec<_>>();
        let beside = (groups.windows(2)).all(|pair| pair[1].1[0].column == pair[0].0 + 1);
        let again = || (groups.windows(2)).all(|pair| words(pair[0].1) == words(pair[1].1));
        beside
            && groups.len() > 1
            && names
                .last()
                .is_some_and(|last| end(last) == groups[groups.len() - 1].0)
            && (heads[0].column > names[0].column || again())
    }

    /// Whether the first row below holds words above the labels alone, such as `A. | Income`, which open
    /// a group of this table if its header has a name for each column of values. Those merged with the
    /// values at their right are names.
    fn opens_group(&self, below: &Self) -> bool {
        let (Some(header), Some(first)) = (&self.head, &below.head) else {
            return false;
        };
        let named = |span: &Dimensions| {
            let ((row, left), (_, right)) = (span.start, span.end);
            row == first.row
                && right > left
                && !below.columns[&left].labels()
                && (below.columns.range(left + 1..=right)).any(|(_, c)| c.kinds & VALUES != 0)
        };
        header.cells.len() > 2
            && below.columns.iter().all(|(&c, column)| {
                self.columns.contains_key(&c)
                    && (column.kinds & VALUES == 0
                        || (first.kind(c) == 0 && header.kind(c) & LABELS != 0))
            })
            && !below.spans.iter().any(named)
    }

    /// Whether the rows after one blank row carry on this table.
    fn continues(&self, below: &Self, bold: &Bold) -> bool {
        let (Some(header), Some(first)) = (&self.head, &below.head) else {
            return false;
        };
        if first.repeats(header) || self.said(first) {
            return false;
        }
        let only_header = self.names_only();
        let known = |column: &u32| self.columns.contains_key(column);
        let names_values = first.kinds & !LABELS == 0
            && below
                .columns
                .iter()
                .any(|(&c, column)| column.kinds & VALUES & !first.kind(c) != 0);
        let labels = below.columns.keys().next();
        // A title above the values of a column, such as a total, begins a table. One above the labels
        // opens a group of this table, also where it reaches over the values.
        if (below.columns.values().skip(1)).any(|column| {
            column.title && (column.kinds & VALUES != 0 || column.wide && !column.labels())
        }) {
            return false;
        }
        if names_values && self.opens_group(below) {
            return only_header
                || (below.columns.iter())
                    .all(|(c, column)| fits(column.kinds, self.columns[c].kinds));
        }
        if names_values {
            // The rows below have a header of their own. Both are one header when they name
            // different columns of the same data, apart from the labels at the left.
            let mut rest = below.columns.keys().filter(|&&c| first.kind(c) == 0);
            return only_header
                && below.second.is_some_and(|(_, text)| !text)
                && rest.clone().nth(1).is_some()
                && rest.all(known)
                && first
                    .cells
                    .iter()
                    .all(|cell| !known(&cell.column) || Some(&cell.column) == labels);
        }
        // The labels at the left often have no header, nor those of a table beside it.
        let extra = below.columns.iter().filter(|(c, _)| !known(c));
        let unnamed = extra.clone().next().map(|(c, _)| c);
        let lacks = |(c, column): (&u32, &Column)| {
            Some(c) != labels && (below.below & VALUES == 0 || !column.labels())
        };
        if extra.clone().any(lacks) || extra.count() * 2 > below.columns.len() {
            return false;
        }
        if first.kinds != TEXT {
            return only_header
                || first.cells.iter().all(|cell| {
                    self.columns
                        .get(&cell.column)
                        .is_none_or(|column| fits(cell.kind, column.kinds))
                });
        }
        // Only text follows, so its first row can be a header too. Bold type tells.
        let heavy = bold.all(first.row);
        self.below & VALUES == 0
            && !(heavy && below.second.is_some_and(|(row, _)| !bold.all(row)))
            && (self.second.is_some()
                || (unnamed.is_none() && self.columns.len() == below.columns.len())
                || (!heavy && bold.all(header.row)))
    }

    /// Columns with cells that a person sees side by side, although the sheet has others between.
    pub fn neighbours(&self, hidden: &impl Hiding) -> Vec<(u32, u32)> {
        let filled = (self.columns.iter()).filter(|(_, column)| column.cells > 0);
        let filled: Vec<u32> = filled.map(|(&column, _)| column).collect();
        let pairs = filled.windows(2).map(|pair| (pair[0], pair[1]));
        pairs
            .filter(|&(left, right)| right > left + 1 && hidden.closes(left + 1..right))
            .collect()
    }

    pub fn regions(&self) -> Vec<Region> {
        let mut regions: Vec<(Region, u32, u32)> = Vec::new();
        for (&column, seen) in &self.columns {
            if let Some((region, first, last)) = regions.last_mut() {
                let between = self.hidden.range(region.right + 1..column);
                if between.clone().count() == (column - region.right - 1) as usize {
                    region.hidden.extend(between);
                    region.right = column;
                    *first = seen.first.min(*first);
                    *last = seen.last.max(*last);
                    continue;
                }
            }
            let region = Region {
                left: column,
                right: column,
                hidden: Vec::new(),
                rows: 0..0,
                own: None,
            };
            regions.push((region, seen.first, seen.last));
        }
        regions
            .into_iter()
            .map(|(mut region, first, last)| {
                region.rows = self.rows.partition_point(|&row| row < first)
                    ..self.rows.partition_point(|&row| row <= last);
                region
            })
            .collect()
    }
}

/// The hidden columns of a part of a band. Its rows are the ones that show.
struct Inside<'a>(&'a BTreeSet<u32>);

impl Hiding for Inside<'_> {
    fn row(&self, _: u32) -> bool {
        false
    }
    fn column(&self, column: u32) -> bool {
        self.0.contains(&column)
    }
}

impl Band {
    /// The tables of the band: its parts from left to right, and in each part those below each
    /// other from the top.
    fn tables(&self, depth: usize) -> Vec<Region> {
        let mut regions = self.regions();
        // A region is made of cells, so it has rows. One without has nothing to write.
        regions.retain(|region| !region.rows.is_empty());
        if regions.len() < 2 || depth == DEPTH {
            return regions;
        }
        let part = |column: u32| {
            let i = regions.partition_point(|region| region.right < column);
            regions
                .get(i)
                .filter(|region| region.left <= column)
                .map(|_| i)
        };
        // Counted by the rows that show, because hidden ones part no table.
        let place = |row: u32| self.rows.partition_point(|&shown| shown < row) as u32;
        let mut parts: Vec<(Bands, Vec<Dimensions>)> = Vec::new();
        parts.resize_with(regions.len(), Default::default);
        for &(row, seen) in &self.kept {
            if let Some(i) = part(seen.column) {
                parts[i].0.seen(place(row), seen);
            }
        }
        for span in &self.spans {
            let ((top, left), (bottom, right)) = (span.start, span.end);
            let end = place(bottom + 1);
            if let Some(i) = part(left).filter(|&i| Some(i) == part(right) && end > 0) {
                let (start, end) = ((place(top), left), (end - 1, right));
                parts[i].1.push(Dimensions { start, end });
            }
        }
        let parts = regions.into_iter().zip(parts);
        let tables = parts.map(|(region, (bands, spans))| {
            let known = region.width() > 1 && self.since <= self.rows[region.rows.start];
            let bands = known.then(|| self.stacks(&region, bands, spans));
            let bands = bands.flatten().into_iter().flatten().map(Rc::new);
            let mut tables = Vec::new();
            for band in bands {
                for table in band.tables(depth + 1) {
                    let rows = &band.rows[table.rows.clone()];
                    tables.push(Region {
                        rows: rows[0] as usize..rows[rows.len() - 1] as usize + 1,
                        own: table.own.or_else(|| Some(band.clone())),
                        ..table
                    });
                }
            }
            if tables.is_empty() {
                tables.push(region);
            }
            tables
        });
        tables.flatten().collect()
    }

    /// The tables below each other in one part of the band, if there are several. Where the part
    /// beside it goes on, their rows are not blank for the band. So this part is read again as if it
    /// stood alone: `bands` has its cells.
    fn stacks(&self, region: &Region, bands: Bands, spans: Vec<Dimensions>) -> Option<Vec<Band>> {
        let hidden = Inside(&self.hidden);
        // These areas had room in the whole sheet.
        let mut room = Merged::new(&Limits::default());
        let bands = merge(bands.finish(), spans, &hidden, &mut room).ok()?;
        let mut spare = self.area();
        let mut bands = named(join(bands, &hidden, &Bold::default(), &mut spare));
        let within = region.left..=region.right;
        let hides = self.hidden.range(within.clone()).copied();
        let empty = (self.columns.range(within)).filter(|(_, column)| column.cells == 0);
        let empty = empty.map(|(&column, _)| column);
        let more = hides.clone().count() + empty.clone().count();
        if bands.len() < 2 || bands.len().saturating_mul(more) > KEPT.0 {
            return None;
        }
        for band in &mut bands {
            // Empty columns that the whole band has inside a table stay there.
            let (first, last) = (band.columns.keys().next(), band.columns.keys().next_back());
            let inside = first.copied().unwrap_or(0)..=last.copied().unwrap_or(0);
            (empty.clone().filter(|column| inside.contains(column)))
                .for_each(|column| band.bridge(column));
            band.hidden.extend(hides.clone());
        }
        attach(&mut bands, &hidden, self.area(), &mut spare);
        Some(bands)
    }
}

/// The tables of a part of a sheet: each one after the first begins with words above numbers or
/// dates. The rows of such a part follow those of the table beside it, so blank ones alone prove no
/// end: `Rent | Wages` can stand four rows above its values. Titles between two tables stay apart.
fn named(parts: Vec<Band>) -> Vec<Band> {
    fn add(above: &mut Band, band: Band) {
        let next = above.rows[above.rows.len() - 1] + 1;
        above.rows.extend(next..band.rows[0]);
        above.rows.extend(&band.rows);
        above.absorb(band);
    }
    let mut tables: Vec<Band> = Vec::with_capacity(parts.len());
    let mut titles: Vec<Band> = Vec::new();
    for part in parts {
        match tables.last_mut() {
            Some(above) if above.second.is_none() => add(above, part),
            Some(_) if part.head.is_none() => titles.push(part),
            Some(_) if part.is_headed() => {
                tables.append(&mut titles);
                tables.push(part);
            }
            Some(above) => {
                titles.drain(..).for_each(|title| add(above, title));
                add(above, part);
            }
            None => tables.push(part),
        }
    }
    if let Some(above) = tables.last_mut() {
        titles.into_iter().for_each(|title| add(above, title));
    }
    tables
}

/// The first rows of the tables below the first one, among the cells of a part of a sheet in reading
/// order. The part stands beside others, whose rows part nothing here. A title belongs to the table
/// below it.
pub(super) fn below<'a>(cells: impl Iterator<Item = (u32, u32, Value<'a>)>) -> Vec<u32> {
    let mut bands = Bands::default();
    for (row, column, value) in cells {
        bands.cell(row, column, value);
    }
    let bands = bands.finish();
    let touching = bands.iter().filter(|band| band.touches);
    let mut rows: Vec<_> = touching.map(|band| band.first).collect();
    let (none, mut spare, mut title) = (BTreeSet::new(), KEPT.0, None);
    let tables = named(join(bands, &Inside(&none), &Bold::default(), &mut spare));
    for band in tables.iter().skip(1) {
        let first = *title.get_or_insert(band.first);
        if band.head.is_some() {
            rows.push(first);
            title = None;
        }
    }
    rows.sort_unstable();
    rows.dedup();
    rows
}

/// The merged ranges of a sheet without the ones that overlap another. A cell belongs to one
/// merged range at most, and a spreadsheet shows only one; a file that puts a cell in two
/// contradicts itself. The range that starts first in reading order keeps the cell, as in ODS
/// files, and a later one that overlaps it is dropped with a notice. Its cells outside the kept
/// range are then read one by one; a value under the kept range is left out and counted, as
/// behind any merge. The ranges kept stay in the order of the file.
pub(super) fn apart(out: &mut Builder, sheet: &str, spans: Vec<Dimensions>) -> Vec<Dimensions> {
    let mut order: Vec<usize> = (0..spans.len()).collect();
    // Stable: of two ranges with the same corner, the first in the file counts.
    order.sort_by_key(|&i| spans[i].start);
    let mut keep = vec![true; spans.len()];
    // The kept ranges that reach the row in hand, by their left column: right column and last
    // row. They all cover that row and do not overlap, so their columns do not either.
    let mut reaching: BTreeMap<u32, (u32, u32)> = BTreeMap::new();
    let mut ends = BinaryHeap::new();
    for i in order {
        let ((top, left), (bottom, right)) = (spans[i].start, spans[i].end);
        if top > bottom || left > right {
            // Not a range: `merge` refuses it.
            continue;
        }
        while let Some(&Reverse((end, at))) = ends.peek()
            && end < top
        {
            ends.pop();
            reaching.remove(&at);
        }
        // Of the kept ranges, only the last one that starts at or left of `right` can reach
        // into `left..=right`.
        if reaching
            .range(..=right)
            .next_back()
            .is_some_and(|(_, &(reach, _))| reach >= left)
        {
            keep[i] = false;
            continue;
        }
        reaching.insert(left, (right, bottom));
        ends.push(Reverse((bottom, left)));
    }
    let dropped = keep.iter().filter(|&&kept| !kept).count();
    match dropped {
        0 => {}
        1 => out.warn(format!(
            "Ignored a merged area of sheet {sheet} that overlaps one before it; its cells \
             are read one by one."
        )),
        n => out.warn(format!(
            "Ignored {n} merged areas of sheet {sheet} that overlap ones before them; their \
             cells are read one by one."
        )),
    }
    spans
        .into_iter()
        .zip(keep)
        .filter_map(|(span, kept)| kept.then_some(span))
        .collect()
}

/// A trailing column or an entire row may consist of covered cells only. Start from occupied bands
/// and grow through explicit merges. Never expand the sheet dimension hint.
///
/// An area that there is no room for is no part of the table: its first cell shows its text, and the
/// others are empty.
pub(super) fn merge(
    mut bands: Vec<Band>,
    spans: Vec<Dimensions>,
    hidden: &impl Hiding,
    room: &mut Merged,
) -> Result<Vec<Band>> {
    if spans.is_empty() {
        return Ok(bands);
    }
    let mut places = room.area;
    for mut span in spans {
        let ((r, c), (last, right)) = (span.start, span.end);
        if r > last || c > right || right >= MAX_COLUMNS || last >= MAX_ROWS {
            return Err(invalid("invalid worksheet merge"));
        }
        if hidden.row(r) || hidden.column(c) {
            continue;
        }
        let i = bands.partition_point(|b| *b.rows.last().unwrap() < r);
        let Some(band) = bands.get_mut(i).filter(|b| b.rows[0] <= r) else {
            continue;
        };
        // Whole-axis formatting is common on templates. Preserve the
        // occupied part without materializing a million-row decoration.
        if right == MAX_COLUMNS - 1 {
            span.end.1 = (*band.columns.keys().next_back().unwrap()).max(c);
        }
        if last == MAX_ROWS - 1 {
            span.end.0 = *band.rows.last().unwrap();
        }
        let (bottom, right) = span.end;
        let area = ((bottom - r + 1) as usize).saturating_mul((right - c + 1) as usize);
        let Some(rest) = places.checked_sub(area) else {
            room.lost += 1;
            continue;
        };
        places = rest;
        for column in c..=right {
            if hidden.column(column) {
                band.hidden.insert(column);
            } else {
                let column = band.columns.entry(column).or_insert(Column::EMPTY);
                column.add(r, bottom, 0);
            }
        }
        if right > c && band.head.as_ref().is_some_and(|head| r < head.row) {
            band.columns.get_mut(&c).unwrap().wide = true;
        }
        band.last = band.last.max(bottom);
        band.spans.push(span);
    }
    // Rows without data below the last one that has some are covered by a merge, or hidden.
    let mut cover = |band: &mut Band, end: u32| {
        let (next, before) = (*band.rows.last().unwrap() + 1, band.rows.len());
        band.rows.extend(hidden.kept(next..end).take(room.rows));
        room.rows -= band.rows.len() - before;
    };
    let mut grouped: Vec<Band> = Vec::new();
    for mut band in bands {
        // A merged range can reach from one table into the one that begins right below it.
        if let Some(above) = grouped.last_mut()
            && above.last + u32::from(!band.touches) >= band.first
        {
            cover(above, band.rows[0]);
            above.rows.append(&mut band.rows);
            above.absorb(band);
        } else {
            if let Some(above) = grouped.last_mut() {
                cover(above, above.last + 1);
            }
            grouped.push(band);
        }
    }
    if let Some(band) = grouped.last_mut() {
        cover(band, band.last + 1);
    }
    Ok(grouped)
}

/// Ends the tables of a sheet above this row, as if the sheet had no more.
pub(super) fn cut(bands: &mut Vec<Band>, end: u32) {
    bands.retain_mut(|band| band.cut(end));
}

/// Leaves as many rows of the tables as there is room for blocks. Returns where the sheet ends if
/// that is not all of them.
pub(super) fn fit(bands: &mut Vec<Band>, out: &Builder, behind: &dyn Fn() -> usize) -> Option<End> {
    let mut end: Option<End> = None;
    // Without a cell that is gone, two tables can stand where one was, and need more blocks.
    for _ in 0..16 {
        let Some(next) = blocks(bands, out, behind) else {
            return end;
        };
        cut(bands, next.row);
        end = Some(next);
    }
    bands.clear();
    end.map(|end| End { row: 0, ..end })
}

/// Where a sheet has to end whose tables write more blocks than there is room for. Each row of a
/// table is one, so a row of the sheet writes several where tables stand side by side.
fn blocks(bands: &[Band], out: &Builder, behind: &dyn Fn() -> usize) -> Option<End> {
    let mut used = out.doc.blocks.len();
    let mut gauge = Gauge::blocks(&out.limits, used);
    let most = |band: &Band| band.area();
    if gauge.has(bands.iter().map(most).fold(used, usize::saturating_add)) {
        return None;
    }
    for band in bands {
        let tables = band.tables(0);
        let mut starts: Vec<_> = tables.iter().map(|table| table.rows.start).collect();
        let mut ends: Vec<_> = tables.iter().map(|table| table.rows.end).collect();
        starts.sort_unstable();
        ends.sort_unstable();
        let (mut begun, mut over) = (0, 0);
        for (at, &row) in band.rows.iter().enumerate() {
            begun += starts[begun..]
                .iter()
                .take_while(|&&start| start <= at)
                .count();
            over += ends[over..].iter().take_while(|&&end| end <= at).count();
            used += begun - over;
            if let Some(end) = gauge.end(used, row, behind) {
                return Some(end);
            }
        }
    }
    None
}

/// Rows whose type decides something: whether all of their text is bold, and whether some of it is.
#[derive(Default)]
pub(super) struct Bold(HashMap<u32, (bool, bool)>);

impl Bold {
    pub fn rows(&self) -> Vec<u32> {
        self.0.keys().copied().collect()
    }

    /// Takes in a text of a row, or leaves it out where nobody asks for the row.
    pub fn add(&mut self, row: u32, bold: bool) {
        if let Some((all, some)) = self.0.get_mut(&row) {
            *all &= bold;
            *some |= bold;
        }
    }

    fn all(&self, row: u32) -> bool {
        self.0.get(&row).is_some_and(|&(all, _)| all)
    }

    fn some(&self, row: u32) -> bool {
        self.0.get(&row).is_some_and(|&(_, some)| some)
    }
}

/// The rows whose type decides whether a gap ends a table: one blank row, or none that a person
/// sees. Reading it takes time, so this leaves out what is clear without it.
pub(super) fn undecided(bands: &[Band], hidden: &impl Hiding) -> Bold {
    let mut rows = BTreeSet::new();
    let mut top: Option<&Head> = None;
    for pair in bands.windows(2) {
        let (above, below) = (&pair[0], &pair[1]);
        // The header of the bands that the one above follows is that of their table.
        let follows = top.filter(|_| above.follows.is_some());
        top = follows.or(above.head.as_ref());
        let (Some(header), Some(first)) = (top, &below.head) else {
            continue;
        };
        let words = first.kinds == TEXT
            && below.below & VALUES == 0
            && (below.second.is_some()
                || (above.second.is_none() && !above.columns.keys().eq(below.columns.keys())));
        let blanks = || above.gap(below, hidden);
        let labels = !below.touches && first.kinds & !LABELS == 0;
        if words && blanks() < 2 || labels && blanks() == 0 {
            rows.extend([header.row, first.row]);
            rows.extend(below.second.map(|(row, _)| row));
        }
    }
    Bold(rows.into_iter().map(|row| (row, (true, false))).collect())
}

/// Joins the parts of a table that a single blank row keeps apart, and those with a gap that nobody
/// sees. The blank row stays, so that positions are exact. `spare` is the number of empty cells that
/// this may add to the workbook.
pub(super) fn join(
    bands: Vec<Band>,
    hidden: &impl Hiding,
    bold: &Bold,
    spare: &mut usize,
) -> Vec<Band> {
    let mut joined: Vec<Band> = Vec::with_capacity(bands.len());
    let mut bands = bands.into_iter().peekable();
    while let Some(first) = bands.next() {
        // Whether the rows right below the gap go on with the table above it, whatever follows them
        let goes_on = joined.last().is_some_and(|above| {
            hidden.blanks(above.last + 1..first.first) == 1 && above.continues(&first, bold)
        });
        let mut run = Run::new(first);
        while let Some(band) = bands.next_if(|band| run.reaches(band, hidden)) {
            // Names below a table with values belong to the rows below them, also if a second gap
            // parts them from these.
            let next = bands.peek().filter(|next| !next.touches);
            let heads = |next: &Band| {
                band.heads(next, band.gap(next, hidden)) && !next.renames(&band, bold)
            };
            match next.is_some_and(heads) && !run.above().names_only() {
                true => run.begin(band),
                false => run.push(band, hidden, bold, spare),
            }
        }
        for (i, band) in run.parts.into_iter().enumerate() {
            if let Some(above) = joined.last_mut()
                && let blanks = hidden.blanks(above.last + 1..band.first)
                && (blanks == 1 || above.heads(&band, blanks))
                && above.room(&[&band], hidden, *spare)
                && !(above.gap(&band, hidden) == 0 && band.renames(above, bold))
                && (above.continues(&band, bold)
                    || above.groups(&band)
                    || i == 0 && goes_on && !band.has_names(above, bold))
            {
                above.join(band, hidden, spare);
            } else {
                joined.push(band);
            }
        }
    }
    joined
}

/// Tables with nothing between them that a person sees as a gap: the rows there are hidden, or so
/// thin that they are a line, or the lines of a frame go on through them.
struct Run {
    parts: Vec<Band>,
    /// Whether the last part is a line of words right below the table before it. It opens a group of
    /// that table if the rows below it do not begin another one.
    opens: bool,
}

impl Run {
    fn new(first: Band) -> Self {
        Self {
            parts: vec![first],
            opens: false,
        }
    }

    fn above(&self) -> &Band {
        &self.parts[self.parts.len() - 1]
    }

    fn reaches(&self, band: &Band, hidden: &impl Hiding) -> bool {
        !band.touches && self.above().gap(band, hidden) == 0
    }

    /// Takes in the first rows of another table.
    fn begin(&mut self, band: Band) {
        self.opens = false;
        self.parts.push(band);
    }

    fn push(&mut self, band: Band, hidden: &impl Hiding, bold: &Bold, spare: &mut usize) {
        let framed = hidden.blanks(self.above().last + 1..band.first) > 0;
        if self.opens
            && let [.., table, line] = &self.parts[..]
            && table.has_values_where(&band)
            && table.goes_on(&band, bold, framed)
            && table.room(&[line, &band], hidden, *spare)
        {
            let line = self.parts.pop().unwrap();
            let table = self.parts.last_mut().unwrap();
            table.join(line, hidden, spare);
            table.join(band, hidden, spare);
            self.opens = false;
            return;
        }
        let above = self.parts.last_mut().unwrap();
        if above.goes_on(&band, bold, framed) && above.room(&[&band], hidden, *spare) {
            self.opens &= band.head.is_none();
            above.join(band, hidden, spare);
        } else {
            self.opens = band.head.is_none() && (self.opens || above.head.is_some());
            self.parts.push(band);
        }
    }
}

/// Keeps values with the labels at their left where empty columns stand between them. `limit` is
/// the number of cells that this sheet may still have, and `spare` as for `join`.
pub(super) fn attach(bands: &mut [Band], hidden: &impl Hiding, limit: usize, spare: &mut usize) {
    let area = (bands.iter()).fold(0usize, |area, band| area.saturating_add(band.area()));
    let mut room = limit.saturating_sub(area).min(*spare);
    let before = room;
    for band in bands {
        band.attach(hidden, &mut room);
    }
    *spare -= before - room;
}

/// The names that the headers of a sheet give to its columns, for the tables below them.
///
/// Blank rows part the groups of a table, or its rows from their names. Rows without a header of
/// their own belong to the nearest header above that names each column of their values and has the
/// same kind of values below it, or to a line of names right above them that nothing else stands below.
#[derive(Default)]
pub(crate) struct Names {
    columns: BTreeMap<u32, Named>,
    /// Lines of names that nothing stands below yet, by their first column. None is over another one.
    alone: BTreeMap<u32, Alone>,
    /// The bytes that repeated names take so far, and the columns of all tables so far.
    repeated: usize,
    seen: usize,
}

struct Named {
    /// Which table has the header, how many columns it names, and which ones are its edges.
    table: usize,
    width: usize,
    first: bool,
    last: bool,
    name: String,
    /// What stands below the name.
    kinds: u8,
}

/// The names of a table that holds nothing else.
struct Alone {
    table: usize,
    row: u32,
    /// Whether one of them is a text. Years and dates alone can be values as well.
    text: bool,
    /// In the order of their columns.
    names: Vec<(u32, String)>,
}

impl Alone {
    fn name(&self, column: u32) -> Option<&str> {
        let at = (self.names).binary_search_by_key(&column, |(column, _)| *column);
        Some(&self.names[at.ok()?].1)
    }

    /// One labeled record can confirm a detached header when every
    /// column lines up and multiple amounts support it independently.
    /// A field-value pair, missing column, date or row of years cannot.
    fn single_record(&self, columns: &[(u32, u8)]) -> bool {
        // A single date beside a description of the report is
        // a value of that description. Several dates can name columns.
        let dates = self
            .names
            .iter()
            .skip(1)
            .filter(|(_, name)| {
                let name = name.trim();
                if matches!(
                    doctwill_core::Shown::of(name),
                    doctwill_core::Shown::Date | doctwill_core::Shown::Year
                ) {
                    return true;
                }
                let mut words = name.split_whitespace();
                let (Some(a), Some(b)) = (words.next(), words.next()) else {
                    return false;
                };
                let day = |s: &str| {
                    s.trim_matches([',', '.'])
                        .parse::<u32>()
                        .is_ok_and(|d| (1..=31).contains(&d))
                };
                let month = |s: &str| s.trim_matches([',', '.']).parse::<chrono::Month>().is_ok();
                let year = |s: &str| s.parse::<u16>().is_ok_and(|y| (1000..=9999).contains(&y));
                ((day(a) && month(b)) || (month(a) && day(b)))
                    && words.next().is_none_or(year)
                    && words.next().is_none()
            })
            .take(2)
            .count();
        self.text
            && dates != 1
            && columns.len() >= 3
            && columns.len() == self.names.len()
            && columns[0].1 == TEXT
            && columns[1..].iter().all(|&(_, kind)| kind == NUMBER)
            && columns
                .iter()
                .zip(&self.names)
                .all(|((column, _), (name, _))| column == name)
    }

    /// Whether these are the names of a table with these columns. Each column of values has one, but the
    /// first one can hold the years or the numbers of the rows. Most of the names are for this table.
    fn name_all(&self, columns: &[(u32, u8)]) -> bool {
        let named = |column: &(u32, u8)| self.name(column.0).is_some();
        let known = columns.iter().filter(|column| named(column)).count();
        let holds = |kind: u8| move |(_, kinds): &&(u32, u8)| kinds & kind != 0;
        let mut values = columns.iter().skip(1).filter(holds(VALUES)).peekable();
        known > 1
            && 2 * known >= self.names.len()
            && (self.text || columns.iter().any(|column| holds(NUMBER)(&column)))
            && values.peek().is_some()
            && values.all(named)
    }
}

impl Names {
    /// Notes the names of a table that holds nothing else, in the order of their columns, and its last
    /// row. An empty row can part them from the table that they are for. `text` says whether one of them
    /// is a text.
    pub fn alone<'n>(
        &mut self,
        table: usize,
        row: u32,
        text: bool,
        names: impl Iterator<Item = (u32, &'n str)>,
    ) {
        let names: Vec<_> = names
            .map(|(column, name)| (column, name.to_owned()))
            .collect();
        if let (Some(&(first, _)), Some(&(last, _))) = (names.first(), names.last()) {
            self.take(first, last);
            let line = Alone {
                table,
                row,
                text,
                names,
            };
            self.alone.insert(first, line);
        }
    }

    /// The only line of names over these columns that nothing stands below yet. Now something does.
    fn take(&mut self, first: u32, last: u32) -> Option<Alone> {
        let mut found = Vec::new();
        while let Some((&at, line)) = self.alone.range(..=last).next_back()
            && line
                .names
                .last()
                .is_some_and(|&(column, _)| column >= first)
        {
            found.extend(self.alone.remove(&at));
        }
        found.pop().filter(|_| found.is_empty())
    }

    /// Notes the names of a table with a header of its own: the column, what it holds and its name.
    /// Returns whether one of them stands above values.
    pub fn add<'n>(
        &mut self,
        table: usize,
        columns: impl Iterator<Item = (u32, u8, &'n str)> + Clone,
    ) -> bool {
        self.seen += columns.clone().count();
        let left = columns.clone().next().map(|(column, ..)| column);
        let right = columns.clone().last().map(|(column, ..)| column);
        let named = columns.filter(|(.., name)| !name.trim().is_empty());
        let values = named.clone().any(|(_, kinds, _)| kinds & VALUES != 0);
        if values {
            if let (Some(left), Some(right)) = (left, right) {
                self.take(left, right);
            }
            let width = named.clone().count();
            self.columns.extend(named.map(|(column, kinds, name)| {
                let named = Named {
                    table,
                    width,
                    first: Some(column) == left,
                    last: Some(column) == right,
                    name: name.to_owned(),
                    kinds,
                };
                (column, named)
            }));
        }
        values
    }

    /// The table whose header names the columns of one without, and the names. `rows` are the first and
    /// the last one of that table, `columns` says what each column holds, and `text` whether it begins
    /// with a text. Where the passage reader skips blank columns, two complete data rows
    /// or the original full table must independently confirm the remaining columns.
    pub fn over(
        &mut self,
        rows: [u32; 2],
        columns: &[(u32, u8)],
        text: impl Fn(u32) -> bool,
        repeats: impl FnOnce(usize) -> bool,
    ) -> Option<(usize, Vec<String>)> {
        self.seen += columns.len();
        let values = || columns.iter().filter(|(_, kinds)| kinds & VALUES != 0);
        // A title between a line of names and their table leaves both as they are.
        let alone = match columns {
            [] | [(_, TEXT)] => None,
            [(first, _), ..] => self.take(*first, columns[columns.len() - 1].0),
        };
        let (first, _) = values().next()?;
        // Texts above values name them, also where they make no header.
        let headed = values().filter(|(column, _)| text(*column)).count() * 2 > values().count();
        // Two lines of a label and its value look like names above a single row.
        let near = |line: &Alone| {
            (rows[0] < rows[1] || line.single_record(columns))
                && rows[0].saturating_sub(line.row) <= NEAR
                && line.name_all(columns)
        };
        if let Some(line) = alone.filter(|line| !headed && near(line)) {
            let names: Vec<_> = columns
                .iter()
                .map(|&(column, _)| line.name(column))
                .collect();
            let names: Vec<_> = names.into_iter().map(Option::unwrap_or_default).collect();
            let own = columns.iter().zip(&names);
            self.add(
                line.table,
                own.map(|(&(column, kinds), &name)| (column, kinds, name)),
            );
        }
        let header = (self.columns.get(first)).map(|named| (named.table, named.width));
        let table = header.map(|(table, _)| table);
        let known =
            |column: &u32| (self.columns.get(column)).filter(|named| Some(named.table) == table);
        let fit = |(column, kinds): &(u32, u8)| {
            known(column).is_some_and(|named| fits(*kinds, named.kinds))
        };
        // Labels below the name of a column of values are those of another table. In its first
        // column they can be the label of a sum.
        let labels = columns.iter().find(|(_, kinds)| *kinds == TEXT);
        let other = labels
            .and_then(|(column, _)| known(column))
            .is_some_and(|named| !named.first && named.kinds & TEXT == 0);
        if headed || other || !values().all(fit) {
            // Rows further down belong to these rather than to the header above them.
            for (column, _) in columns {
                self.columns.remove(column);
            }
            return None;
        }
        // One column of values fits below many headers, so the rows must be as wide as that table.
        let (table, width) = header?;
        if values().nth(1).is_none() {
            // Passages skip entirely blank columns. A gap in the middle leaves the same
            // physical span when both edges match a header that named every column.
            let (left, right) = (columns.first()?.0, columns.last()?.0);
            let spans = columns.len() < width
                && (right - left) as usize + 1 == width
                && known(&left).is_some_and(|name| name.first)
                && known(&right).is_some_and(|name| name.last)
                && repeats(table);
            if !(columns.len() == width || spans)
                || columns.iter().any(|(column, _)| known(column).is_none())
            {
                return None;
            }
        }
        let name = |(column, _): &(u32, u8)| known(column).map_or("", |named| &named.name);
        let size: usize = columns.iter().map(|column| name(column).len()).sum();
        if self.repeated + size > NAMES.0 + NAMES.1 * self.seen {
            return None;
        }
        self.repeated += size;
        let found = columns.iter().map(|column| name(column).to_owned());
        Some((table, found.collect()))
    }
}

/// Writes a band row by row. The first table streams. Those beside it are written beside the
/// document until the band ends, so that they never interleave.
pub(super) struct Writer<'a> {
    sheet: &'a str,
    band: &'a Band,
    at: usize,
    regions: Vec<Region>,
    grids: Vec<Grid>,
    /// The tables that begin further down, the next one last, and those that the row at hand is in.
    waiting: Vec<usize>,
    open: Vec<usize>,
    side: Vec<Builder>,
    /// For each region the stored values, by the row and column of the table.
    stored: Vec<Vec<(usize, usize, String)>>,
}

/// What a cell shows, with its column and the value behind the text if that is asked for.
pub(super) type Shown = (u32, String, Option<String>);

/// Adds the stored values to the cells of the table that was written last. Both are in the order
/// of reading, and nearly every cell has a value: the next one is not looked for far away.
fn store(out: &mut Builder, values: Vec<(usize, usize, String)>) {
    let table = out.doc.tables.last_mut();
    let Some(cells) = table.and_then(|table| table.cells.as_mut()) else {
        return;
    };
    let mut at = 0;
    for (row, column, value) in values {
        let before = |cell: &&TableCell| (cell.row, cell.column) < (row, column);
        at += cells[at..].iter().take_while(before).count();
        if let Some(cell) = cells.get_mut(at)
            && (cell.row, cell.column) == (row, column)
        {
            cell.value = Some(value);
        }
    }
}

/// Use the same physical row and column observations for the document
/// and the passage reader. The latter can split a table differently.
fn inherited(
    band: &Band,
    region: &Region,
    names: &mut Names,
    at: usize,
    headers: &[String],
    rows: &[usize],
) -> Option<(usize, Vec<String>)> {
    let [first, last] = [region.rows.start, region.rows.end - 1].map(|at| band.rows[at]);
    let band = region.own.as_deref().unwrap_or(band);
    // Column kinds describe cells below the head. A title on its own has none, so keep its
    // actual kind when deciding whether a line of names can reach past it.
    let kinds = |c| {
        if band.head.is_none() && band.lone == TEXT {
            TEXT
        } else {
            band.columns.get(&c).map_or(0, |column| column.kinds)
        }
    };
    let columns: Vec<_> = region.columns().map(|c| (c, kinds(c))).collect();
    let own = columns.iter().zip(headers);
    let own = own.map(|(&(c, kinds), name)| (c, kinds, &**name));
    // A header that names none of the values is the title of a group, such as `A. | Income`.
    if !rows.is_empty() && names.add(at, own) {
        return None;
    }
    let text = |c| (band.head.as_ref()).is_some_and(|head| head.kind(c) & TEXT != 0);
    let result = names.over([first, last], &columns, text, |_| false);
    if result.is_none()
        && rows.last() == Some(&region.rows.len())
        && columns.iter().all(|(_, kinds)| kinds & !LABELS == 0)
    {
        let own = columns.iter().zip(headers);
        let own = own.map(|(&(c, _), name)| (c, &**name));
        let own = own.filter(|(_, name)| !name.trim().is_empty());
        if own.clone().all(|(_, name)| !name.trim_end().ends_with(':')) && own.clone().count() > 1 {
            let words = columns
                .iter()
                .any(|(c, kinds)| kinds & TEXT != 0 || text(*c));
            names.alone(at, last, words, own);
        }
    }
    result
}

/// Names the columns of the table that was written last, where only a header above it does.
fn name(out: &mut Builder, band: &Band, region: &Region, names: &mut Names) {
    let at = out.doc.tables.len() - 1;
    let table = &out.doc.tables[at];
    if let Some((from, found)) =
        inherited(band, region, names, at, &table.headers, &table.header_rows)
    {
        let Some(mut table) = out.doc.tables.pop() else {
            return;
        };
        let last = std::mem::take(&mut table.header_rows).last().copied();
        doctwill_renderers::mark_headings(&mut out.doc, &table, 1..=last.unwrap_or(0));
        table.headers = found;
        table.header_table = Some(from);
        out.doc.tables.push(table);
    }
}

/// Merges in the visible coordinates of each table.
fn merged(band: &Band, regions: &[Region]) -> Vec<Vec<Merge>> {
    let mut merges: Vec<Vec<Merge>> = regions.iter().map(|_| Vec::new()).collect();
    // The tables in each column where a merged range starts, from the top.
    let starts = band.spans.iter().map(|span| (span.start.1, Vec::new()));
    let mut having: BTreeMap<u32, Vec<usize>> = starts.collect();
    for (i, region) in regions.iter().enumerate() {
        let columns = having.range_mut(region.left..=region.right);
        columns.for_each(|(_, tables)| tables.push(i));
    }
    for span in &band.spans {
        let ((top, left), (bottom, right)) = (span.start, span.end);
        let Ok(at) = band.rows.binary_search(&top) else {
            continue;
        };
        let tables = &having[&left];
        let below = tables.partition_point(|&i| regions[i].rows.end <= at);
        let Some(&i) = (tables.get(below)).filter(|&&i| regions[i].rows.contains(&at)) else {
            continue;
        };
        let region = &regions[i];
        let (rows, start) = (&band.rows[region.rows.clone()], at - region.rows.start);
        let rowspan = rows.partition_point(|&row| row <= bottom) - start;
        let colspan = region.index(right.min(region.right) + 1) - region.index(left);
        if rowspan > 1 || colspan > 1 {
            merges[i].push(Merge {
                row: start + 1,
                column: region.index(left) + 1,
                rowspan,
                colspan,
            });
        }
    }
    merges
}

/// A physical continuation proved by the original worksheet boundaries.
/// Coordinates are zero based and point only to visible sheet cells.
pub(crate) struct Continuation {
    pub source: [u32; 4],
    pub rows: Vec<u32>,
    pub fields: Vec<(u32, String)>,
}

/// Index only confirmed links, never the entire contents of a second
/// worksheet. A limit here leaves the normal passage decisions in place.
pub(crate) fn continuations<'a>(
    bands: &[Band],
    shown: impl Fn(u32, u32) -> &'a str,
) -> HashMap<[u32; 4], Continuation> {
    use doctwill_renderers::Header;
    let mut result = HashMap::new();
    if bands.is_empty() || bands.len() == 1 && bands[0].regions().len() < 2 {
        return result;
    }
    let mut remaining = 1_000_000usize;
    let mut names = Names::default();
    let mut origins = Vec::<([u32; 4], Vec<u32>)>::new();
    for band in bands {
        let regions = band.tables(0);
        if regions.len() > remaining {
            break;
        }
        let merges = merged(band, &regions);
        for (region, merges) in regions.iter().zip(merges) {
            let rows = &band.rows[region.rows()];
            let work = region.width().saturating_mul(rows.len().min(Header::ROWS));
            if work > remaining || origins.len() >= 65_536 {
                return result;
            }
            remaining -= work;
            let mut header = Header::default();
            for &r in rows.iter().take(Header::ROWS) {
                header.row(region.columns().map(|c| shown(r, c)));
            }
            let (fields, indices) = header.read(&merges, 0, None);
            let area = [rows[0], rows[rows.len() - 1], region.left, region.right];
            let found = inherited(band, region, &mut names, origins.len(), &fields, &indices);
            if let Some((from, fields)) = found {
                let (source, head) = &origins[from];
                if source[1] < area[0]
                    && source[2..] == area[2..]
                    && fields.len() >= 2
                    && !head.is_empty()
                    && fields
                        .iter()
                        .all(|s| !s.trim().is_empty() && !s.trim_end().ends_with([':', '：']))
                    && fields.iter().collect::<HashSet<_>>().len() == fields.len()
                {
                    let fields = region.columns().zip(fields).collect();
                    result.insert(
                        area,
                        Continuation {
                            source: *source,
                            rows: head.clone(),
                            fields,
                        },
                    );
                }
            }
            origins.push((area, indices.iter().map(|&n| rows[n - 1]).collect()));
        }
    }
    result
}

impl<'a> Writer<'a> {
    pub fn new(out: &Builder, sheet: &'a str, band: &'a Band) -> Result<Self> {
        let regions = band.tables(0);
        if regions.is_empty() {
            return Err(invalid("worksheet table without rows"));
        }
        let merges = merged(band, &regions);
        let side: Vec<_> = regions[1..].iter().map(|_| out.beside()).collect();
        let grids = (regions.iter().zip(merges).enumerate()).map(|(i, (region, merges))| {
            let out = i.checked_sub(1).map_or(out, |i| &side[i]);
            Self::grid(out, sheet, band, region, merges)
        });
        let grids = grids.collect::<Result<_>>()?;
        let mut waiting: Vec<usize> = (0..regions.len()).collect();
        waiting.sort_by_key(|&i| Reverse(regions[i].rows.start));
        Ok(Self {
            waiting,
            open: Vec::new(),
            side,
            stored: regions.iter().map(|_| Vec::new()).collect(),
            sheet,
            band,
            at: 0,
            grids,
            regions,
        })
    }

    fn grid(
        out: &Builder,
        sheet: &str,
        band: &Band,
        region: &Region,
        merges: Vec<Merge>,
    ) -> Result<Grid> {
        let rows = &band.rows[region.rows.clone()];
        let range = format!(
            "{}:{}",
            address(rows[0], region.left),
            address(rows[rows.len() - 1], region.right)
        );
        Grid::sparse(
            out,
            Source::Sheet {
                sheet: sheet.into(),
                row: None,
            },
            rows.len(),
            region.width(),
            merges,
            Some(range),
        )
    }

    /// The next row of the band, with its cells from left to right.
    pub fn row(&mut self, out: &mut Builder, values: &mut [Shown]) -> Result<()> {
        // Readers give the values of a row in the order of their columns, once
        // each and none of a hidden column. Should one not, no value takes the
        // place of another.
        if !values.is_sorted_by_key(|(column, ..)| *column) {
            values.sort_by_key(|(column, ..)| *column);
        }
        self.open.retain(|&i| self.regions[i].rows.end > self.at);
        let begins = |&mut i: &mut usize| self.regions[i].rows.start <= self.at;
        while let Some(i) = self.waiting.pop_if(begins) {
            self.open.push(i);
        }
        for &i in &self.open {
            let region = &self.regions[i];
            let from = values.partition_point(|(column, ..)| *column < region.left);
            let to = values.partition_point(|(column, ..)| *column <= region.right);
            let row = self.at - region.rows.start + 1;
            let mut fields = Vec::new();
            for (column, text, stored) in &mut values[from..to] {
                let index = region.index(*column);
                if index < fields.len() || region.hidden.binary_search(column).is_ok() {
                    continue;
                }
                fields.resize_with(index, String::new);
                fields.push(std::mem::take(text));
                let stored = stored.take().map(|value| (row, index + 1, value));
                self.stored[i].extend(stored);
            }
            let source = Source::Sheet {
                sheet: self.sheet.into(),
                row: Some(self.band.rows[self.at] as usize + 1),
            };
            let out = match i.checked_sub(1) {
                Some(i) => &mut self.side[i],
                None => &mut *out,
            };
            self.grids[i].row(out, &fields, source)?;
        }
        self.at += 1;
        Ok(())
    }

    /// A passage of an older workbook cites the table, not the cell address on the
    /// sheet. Resolve the cells of the row just written while both are known.
    pub fn locate(&self, out: &Builder, links: &mut [(u32, serde_json::Value)]) {
        if links.is_empty() {
            return;
        }
        for &i in &self.open {
            let region = &self.regions[i];
            let first = links.partition_point(|&(c, _)| c < region.left);
            let end = links.partition_point(|&(c, _)| c <= region.right);
            for (column, link) in &mut links[first..end] {
                link["table_index"] = (out.doc.tables.len() + i).into();
                link["row"] = (self.at - region.rows.start).into();
                link["column"] = (region.index(*column) + 1).into();
            }
        }
    }

    /// Writes the next row. Returns where the sheet has to end if it does not fit.
    pub fn fits(
        &mut self,
        out: &mut Builder,
        cells: &mut [Shown],
        gauge: &mut Gauge,
        row: u32,
        behind: &dyn Fn() -> usize,
    ) -> Result<Option<End>> {
        match self.row(out, cells) {
            Err(Error::Limit("max_output_bytes", _)) => return Ok(Some(gauge.full(row))),
            done => done?,
        }
        let beside: usize = (self.side.iter())
            .map(|side| side.doc.content.len() + 2)
            .sum();
        Ok(gauge.end(out.doc.content.len().saturating_add(beside), row, behind))
    }

    /// Writes the rest, as `finish` does, and tells the same.
    pub fn ends(self, out: &mut Builder, names: &mut Names, gauge: &Gauge) -> Result<Option<End>> {
        let last = self.band.rows.last().copied().unwrap_or_default();
        match self.finish(out, names) {
            Err(Error::Limit("max_output_bytes", _)) => Ok(Some(gauge.full(last))),
            done => done.map(|()| None),
        }
    }

    /// Writes the rest. `names` are those of the tables above on the sheet.
    pub fn finish(self, out: &mut Builder, names: &mut Names) -> Result<()> {
        let side = std::iter::once(None).chain(self.side.into_iter().map(Some));
        let tables = self.regions.iter().zip(self.grids).zip(self.stored);
        for (((region, grid), stored), side) in tables.zip(side) {
            match side {
                Some(mut side) => {
                    grid.finish(&mut side)?;
                    out.join(side)?;
                }
                None => grid.finish(out)?,
            }
            store(out, stored);
            name(out, self.band, region, names);
            doctwill_renderers::part_titles(out);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Sheet(Vec<u32>, Vec<u32>);
    impl Hiding for Sheet {
        fn row(&self, row: u32) -> bool {
            self.0.contains(&row)
        }
        fn column(&self, column: u32) -> bool {
            self.1.contains(&column)
        }
    }

    fn table(bands: &mut Bands, rows: Range<u32>, columns: Range<u32>) {
        for row in rows {
            for column in columns.clone() {
                bands.cell(
                    row,
                    column,
                    Value::Number(f64::from(row * 10 + column) + 0.5),
                );
            }
        }
    }

    fn span(start: (u32, u32), end: (u32, u32)) -> Dimensions {
        Dimensions { start, end }
    }

    fn builder() -> Builder {
        let path = std::path::Path::new("a.xlsx");
        Builder::new(path, doctwill_core::Format::Xlsx, b"x", Limits::default()).unwrap()
    }

    #[test]
    fn a_value_takes_no_place_of_another() {
        let mut bands = Bands::default();
        bands.cell(0, 0, Value::Text("first"));
        bands.hidden_column(0, 1);
        bands.cell(0, 2, Value::Text("third"));
        let bands = bands.finish();
        let mut out = builder();
        let mut writer = Writer::new(&out, "Data", &bands[0]).unwrap();
        // Out of order, from a hidden column, and twice
        let mut values = [(2, "third"), (1, "secret"), (0, "first"), (2, "again")]
            .map(|(c, v)| (c, v.into(), None));
        writer.row(&mut out, &mut values).unwrap();
        writer.finish(&mut out, &mut Names::default()).unwrap();
        let text = &out.doc.content;
        assert!(text.contains("first") && text.contains("third"), "{text}");
        assert!(
            !text.contains("secret") && !text.contains("again"),
            "{text}"
        );
    }

    /// Two rows and two columns of numbers with some empty ones between them.
    #[derive(Default)]
    struct Thin {
        hidden: Range<u32>,
        sizes: Vec<f32>,
    }
    impl Hiding for Thin {
        fn row(&self, row: u32) -> bool {
            self.hidden.contains(&row)
        }
        fn column(&self, column: u32) -> bool {
            self.hidden.contains(&column)
        }
        fn low(&self, row: u32) -> Option<f32> {
            self.sizes.get(row as usize).copied()
        }
        fn narrow(&self, column: u32) -> Option<f32> {
            self.low(column)
        }
    }

    #[test]
    fn what_nobody_sees_as_a_gap_parts_nothing() {
        // The rows and columns 0, 5 and 6 hold numbers.
        let read = |lines: Thin| {
            let mut bands = Bands::default();
            for row in [0, 5, 6] {
                for column in [0, 5, 6] {
                    bands.cell(
                        row,
                        column,
                        Value::Number(f64::from(row * 7 + column) + 0.5),
                    );
                }
            }
            // Below a blank row that a person sees, another column of numbers is another table.
            bands.cell(6, 7, Value::Number(1.5));
            let mut bands = join(bands.finish(), &lines, &Bold::default(), &mut 1000);
            let (rows, tables) = (bands[0].rows.clone(), bands.len());
            attach(&mut bands, &lines, 1000, &mut 1000);
            (tables, rows, bands[0].regions().len())
        };
        let thin = |sizes: [f32; 6]| Thin {
            sizes: sizes.to_vec(),
            ..Default::default()
        };
        let hidden = |hidden| Thin {
            hidden,
            ..Default::default()
        };
        assert_eq!(read(hidden(1..5)), (1, vec![0, 5, 6], 1));
        // One of them shows
        assert_eq!(read(hidden(1..4)), (2, vec![0], 2));
        // Four lines that are a gap together, and four that are none
        let (low, less) = (LINE / 4.0, LINE / 4.0 - 0.1);
        assert_eq!(read(thin([low; 6])), (2, vec![0], 2));
        assert_eq!(read(thin([less; 6])), (1, vec![0, 5, 6], 1));
        // Whatever a file says, each one takes a pixel
        let many = Thin {
            sizes: vec![0.001; 1000],
            ..Default::default()
        };
        assert_eq!((many.blanks(1..8), many.blanks(1..9)), (0, 1));
        assert_eq!((many.closes(1..8), many.closes(1..9)), (true, false));
        assert_eq!(many.blanks(1..1000), FAR);
    }

    #[test]
    fn a_table_below_a_line_has_names_of_its_own() {
        // Each row with its cells from the left; an empty one is hidden. Then the texts of some rows,
        // bold or not.
        let typed = |rows: &[&[&str]], texts: &[(u32, bool)]| {
            let mut bands = Bands::default();
            for (row, cells) in (0..).zip(rows) {
                for (column, text) in (0..).zip(*cells).filter(|(_, text)| !text.is_empty()) {
                    let value = text.parse().map_or(Value::Text(text), Value::Number);
                    bands.cell(row, column, value);
                }
            }
            let empty = (0..).zip(rows).filter(|(_, cells)| cells.is_empty());
            let hidden = Sheet(empty.map(|(row, _)| row).collect(), Vec::new());
            let bands = bands.finish();
            let mut bold = undecided(&bands, &hidden);
            bold.0
                .retain(|&row, _| texts.iter().any(|text| text.0 == row));
            texts.iter().for_each(|&(row, heavy)| bold.add(row, heavy));
            let bands = join(bands, &hidden, &bold, &mut 1000);
            bands.iter().map(|band| band.rows.len()).collect::<Vec<_>>()
        };
        let read = |rows: &[&[&str]]| typed(rows, &[]);
        let (names, ulm): (&[_], &[_]) = (&["Town", "Rent", "Fuel"], &["Ulm", "1.5", "2.5"]);
        let (others, bonn): (&[_], &[_]) = (&["Team", "Wins", "Lost"], &["Bonn", "3.5", "4.5"]);
        let empty: &[&str] = &[];
        assert_eq!(read(&[names, empty, ulm, empty, bonn, bonn]), [4]);
        // Its own names, the same names again, and a title above them
        assert_eq!(read(&[names, ulm, empty, others, bonn]), [2, 2]);
        assert_eq!(read(&[names, ulm, empty, names, bonn]), [2, 2]);
        assert_eq!(
            read(&[names, ulm, empty, &["Sport"], empty, others, bonn]),
            [2, 1, 2]
        );
        assert_eq!(read(&[&["Sport"], empty, others, bonn]), [1, 2]);
        // Words above words, where the table has numbers. One row of them is a remark, and so are
        // words that come twice.
        let (people, anna): (&[_], &[_]) = (&["Name", "City", "Job"], &["Anna", "Kiel", "cook"]);
        assert_eq!(read(&[names, ulm, empty, people, anna]), [2, 2]);
        assert_eq!(read(&[names, ulm, empty, people]), [3]);
        assert_eq!(read(&[names, ulm, empty, &["Ulm", "c", "c"], anna]), [4]);
        // Most names of the header in other columns, above values among words
        let moved: &[&str] = &["Kind", "", "Rent", "Fuel"];
        let mixed: &[&[&str]] = &[&["Ulm", "", "1.5", "2.5"], &["Bonn", "", "a b", "c d"]];
        assert_eq!(
            read(&[names, ulm, empty, moved, mixed[0], mixed[1]]),
            [2, 3]
        );
        assert_eq!(read(&[names, ulm, empty, moved, mixed[1], mixed[1]]), [5]);
        // Names that stand below the lines of a form come again.
        let (form, rent): (&[_], &[_]) = (&["Date", "10 May", "Kiel"], &["Rent", "1,5", "2,5"]);
        assert_eq!(read(&[form, names, rent, empty, names, rent]), [3, 2]);
        assert_eq!(read(&[form, names, rent, empty, rent, rent]), [5]);
        // Values in other columns than those of the table do not follow a line of words
        let (south, wide): (&[_], &[_]) = (&["South"], &["Bonn", "c", "4.5", "5.5"]);
        assert_eq!(read(&[names, ulm, empty, south, empty, bonn]), [4]);
        assert_eq!(read(&[names, ulm, empty, south, empty, wide]), [2, 1, 1]);
        // Below a header in bold type, other words are remarks if nothing in their row is bold.
        let sheet = [names, ulm, empty, others, bonn];
        assert_eq!(typed(&sheet, &[(0, true), (3, false)]), [4]);
        assert_eq!(typed(&sheet, &[(0, true), (3, true), (4, false)]), [2, 2]);
        let label = [(0, true), (3, true), (3, false), (4, false)];
        assert_eq!(typed(&sheet, &label), [2, 2]);
        assert_eq!(typed(&[names, ulm, empty, others], &label), [2, 1]);
        let bold = [(0, true), (3, true), (4, false)];
        assert_eq!(
            typed(&[names, ulm, empty, others, &["Reds", "a", "b"]], &bold),
            [2, 2]
        );
        let sums: &[&str] = &["Sum", "1.234,50", "2.345,60"];
        assert_eq!(
            typed(&[names, ulm, empty, sums, &["Ulm", "7,50", "8,60"]], &bold),
            [4]
        );
        let form: &[&str] = &["Office:", "North"];
        assert_eq!(typed(&[names, ulm, empty, form, bonn], &label), [4]);
        // Words that come twice are remarks, but not where the first or half of the names come again.
        let (closed, again): (&[_], &[_]) = (&["Kiel", "c", "c"], &["Lake", "Rent", "Rent"]);
        assert_eq!(read(&[names, ulm, empty, closed, bonn]), [4]);
        assert_eq!(
            read(&[names, ulm, empty, &["Town", "c", "c"], bonn]),
            [2, 2]
        );
        let twice: &[&str] = &["Town", "Rent", "Rent"];
        assert_eq!(read(&[twice, ulm, empty, again, bonn]), [2, 2]);
        // Words between the rows of a table open a part of it, and so do outer names above the names.
        let parts = [
            names,
            ulm,
            empty,
            &["South"],
            empty,
            &["Lake"],
            empty,
            bonn,
            bonn,
        ];
        assert_eq!(read(&parts), [6]);
        assert_eq!(read(&[names, ulm, empty, &["B.", "", ""], bonn, bonn]), [5]);
        let outer: &[&str] = &["", "2023", "2024"];
        assert_eq!(read(&[outer, empty, names, ulm, bonn]), [4]);
        // A single number below a line is a sum, and words are a note.
        assert_eq!(read(&[names, ulm, bonn, empty, &["", "5"]]), [4]);
        assert_eq!(read(&[names, ulm, bonn, empty, &["Source: city"]]), [3, 1]);
    }

    #[test]
    fn a_band_without_rows_is_refused() {
        let mut bands = Bands::default();
        bands.cell(0, 0, Value::Text("a"));
        let mut bands = bands.finish();
        bands[0].rows.clear();
        assert!(Writer::new(&builder(), "Data", &bands[0]).is_err());
    }

    #[test]
    fn joins_stop_at_their_allowance() {
        let sheet = |width| {
            let mut bands = Bands::default();
            table(&mut bands, 0..2, 0..width);
            for row in (3..203).step_by(2) {
                table(&mut bands, row..row + 1, 0..2);
            }
            bands.finish()
        };
        let none = Bold::default();
        let mut spare = 1000;
        let joined = join(sheet(2), &Sheet::default(), &none, &mut spare);
        assert_eq!((joined.len(), joined[0].rows.len(), spare), (1, 202, 800));
        // Nothing is lost when the allowance runs out, and rows are only not joined
        let mut spare = 10;
        let joined = join(sheet(2), &Sheet::default(), &none, &mut spare);
        assert_eq!((joined.len(), spare), (96, 0));
        // A wide table does not pad a narrow one
        let mut spare = 1_000_000;
        let joined = join(sheet(100), &Sheet::default(), &none, &mut spare);
        assert_eq!((joined.len(), joined[0].area()), (2, 200));
    }

    #[test]
    fn long_names_are_not_repeated_without_end() {
        let columns = [(0, TEXT), (1, NUMBER), (2, NUMBER)];
        let repeats = |name: &str, most: usize| {
            let mut names = Names::default();
            let header = columns.iter().map(|&(column, kinds)| (column, kinds, name));
            assert!(names.add(0, header));
            let mut parts = (0..most).map(|_| names.over([1, 2], &columns, |_| false, |_| false));
            parts.by_ref().take_while(Option::is_some).count()
        };
        assert_eq!(repeats("Net weight of the goods", 10_000), 10_000);
        assert_eq!(repeats(&"n".repeat(10_000), 100), 2);
    }

    #[test]
    fn a_line_of_names_alone_names_the_next_table() {
        let found = |columns: &[(u32, u8)], rows: [u32; 2], text: bool| {
            let mut names = Names::default();
            let line = [(0, "Group"), (1, "Theft"), (2, "Fraud")];
            names.alone(4, 2, text, line.into_iter());
            // A title between the two changes nothing.
            assert!(
                names
                    .over([4, 4], &[(0, TEXT)], |_| false, |_| false)
                    .is_none()
            );
            names
                .over(rows, columns, |_| false, |_| false)
                .map(|(table, names)| (table, names.join(" ")))
        };
        let named = Some((4, "Group Theft Fraud".to_owned()));
        let columns = [(0, TEXT), (1, NUMBER), (2, NUMBER)];
        assert_eq!(found(&columns, [6, 8], true), named);
        // One complete row with a label and two amounts confirms
        // all three names even when a title separates them.
        assert_eq!(found(&columns, [6, 6], true), named);
        assert_eq!(found(&columns, [6, 6], false), None);
        // A field and a value, a gap, or a partly filled row do not.
        for row in [
            &columns[..2],
            &columns[1..],
            &[(0, TEXT), (2, NUMBER)],
            &[(0, TEXT), (1, NUMBER), (2, 0)],
            &[(0, TEXT), (1, 0), (2, NUMBER)],
            &[(0, TEXT), (1, NUMBER), (2, TEXT)],
            &[(0, TEXT), (1, DATE), (2, NUMBER)],
            &[(0, TEXT), (1, NUMBER), (3, NUMBER)],
        ] {
            assert_eq!(found(row, [6, 6], true), None, "{row:?}");
        }
        // Too far below, and a column of values without a name.
        assert_eq!(found(&columns, [7, 9], true), None);
        assert_eq!(found(&columns, [7, 7], true), None);
        assert_eq!(
            found(&[(0, TEXT), (1, NUMBER), (3, NUMBER)], [6, 8], true),
            None
        );
        // Years above years can be values themselves, words above them are names.
        let years = [(0, TEXT), (1, YEAR), (2, YEAR)];
        assert_eq!(found(&years, [6, 8], false), None);
        assert_eq!(found(&years, [6, 8], true), named);
        assert_eq!(found(&years, [6, 6], true), None);
    }

    #[test]
    fn parts_beside_a_longer_one_are_read_alone_within_bounds() {
        // Names above a row of values in two columns, with hidden ones between them, beside a longer
        // column
        let tables = |rows: u32, hidden: u32| {
            let mut bands = Bands::default();
            for row in 0..rows {
                bands.cell(row, 0, Value::Number(1.5));
                if row % 4 > 1 {
                    continue;
                }
                let names = row % 4 == 0;
                let value = |name, n| {
                    if names {
                        Value::Text(name)
                    } else {
                        Value::Number(n)
                    }
                };
                bands.cell(row, 2, value("Rent", 2.5));
                if row == 0 {
                    (3..3 + hidden).for_each(|column| bands.hidden_column(row, column));
                }
                bands.cell(row, 3 + hidden, value("Wages", 3.5));
            }
            bands.finish()[0].tables(0).len()
        };
        assert_eq!((tables(400, 0), tables(400, 100)), (101, 101));
        // Too many hidden columns to look at for each table, and too many cells to keep
        assert_eq!(tables(400, 3_000), 2);
        assert_eq!(tables(200_000, 0), 2);
        // The bound holds for all bands of a sheet together
        let mut bands = Bands::default();
        for row in (0..KEPT.0 as u32).filter(|row| row % 8 != 0) {
            for column in [0, 2] {
                bands.cell(row, column, Value::Number(1.5));
            }
        }
        let kept = bands.finish().iter().map(|band| band.kept.len()).sum();
        assert!((KEPT.0 - 16..=KEPT.0).contains(&kept), "{kept}");
    }

    #[test]
    fn values_far_from_their_labels_stay_within_bounds() {
        let attached = |gap: u32, hidden: Range<u32>, limit: usize, mut spare: usize| {
            let mut bands = Bands::default();
            for row in 0..20 {
                bands.cell(row, 0, Value::Text("label"));
                bands.cell(row, gap + 1, Value::Number(f64::from(row * 7 % 11) + 0.5));
            }
            let mut bands = bands.finish();
            let hidden = Sheet(Vec::new(), hidden.collect());
            attach(&mut bands, &hidden, limit, &mut spare);
            let regions = bands[0].regions();
            (regions.len(), regions[0].width(), spare)
        };
        assert_eq!(attached(2, 0..0, 1000, 100), (1, 4, 60));
        // Neither the sheet nor the workbook has room for the empty cells
        assert_eq!(attached(2, 0..0, 79, 100), (2, 1, 100));
        assert_eq!(attached(2, 0..0, 1000, 39), (2, 1, 39));
        // Too many empty columns. A hidden one shows nothing and takes one place for all rows
        let far = SPACERS as u32 + 1;
        assert_eq!(attached(far - 1, 0..0, 1000, 200), (1, 8, 80));
        assert_eq!(attached(far, 0..0, 1000, 200), (2, 1, 200));
        assert_eq!(attached(far, 1..6, 1000, 200), (1, 4, 155));
        let wide = GAP as u32;
        assert_eq!(attached(wide, 1..wide, 1000, 300), (1, 3, 25));
        assert_eq!(attached(wide, 1..wide, 1000, 200), (2, 1, 200));
        assert_eq!(attached(wide + 1, 1..wide + 1, 1000, 300), (2, 1, 300));
    }

    #[test]
    fn hidden_cells_in_any_order_never_panic() {
        let mut bands = Bands::default();
        bands.hidden_column(0, 1);
        bands.cell(0, 0, Value::Text("a"));
        bands.hidden_column(0, 3);
        bands.cell(0, 4, Value::Text("b"));
        bands.hidden_row(5);
        bands.hidden_row(2);
        bands.hidden_column(1, 7);
        bands.cell(6, 0, Value::Date(45_000));
        bands.hidden_row(7);
        bands.cell(8, 0, Value::Other);
        let bands = bands.finish();
        assert_eq!(bands.len(), 2);
        assert_eq!((bands[1].first, bands[1].last), (5, 8));
        assert_eq!(bands[1].rows, [6, 8]);
        // Column 2 is empty, so it still separates
        let regions = bands[0].regions();
        assert_eq!(regions.len(), 2);
        assert_eq!(regions[0].width(), 1);
    }

    #[test]
    fn of_two_overlapping_merges_the_first_in_reading_order_counts() {
        let spans = vec![
            span((2, 2), (3, 3)), // first in the file, but it starts further down
            span((0, 0), (1, 1)),
            span((0, 0), (1, 1)), // repeated
            span((0, 0), (0, 1)), // the same corner
            span((1, 1), (2, 2)), // starts inside one before it
            span((0, 2), (1, 3)), // touches one before it, which is fine
            span((3, 0), (3, 2)), // runs into the first range of the file
            span((0, 4), (9, 4)), // a tall one: rows end, columns stay taken
            span((4, 0), (4, 4)), // runs into the tall one
            span((3, 0), (2, 0)), // not a range: left for `merge` to refuse
        ];
        let mut out = builder();
        let kept = apart(&mut out, "Plan", spans.clone());
        let expected: Vec<_> = [0, 1, 5, 7, 9].iter().map(|&i| spans[i]).collect();
        assert_eq!(kept, expected);
        assert_eq!(
            out.doc.warnings,
            [
                "Ignored 5 merged areas of sheet Plan that overlap ones before them; their cells \
              are read one by one."
            ]
        );
        // Ranges apart from each other are kept without a notice, whatever their order
        let mut out = builder();
        let apart_already = vec![
            span((5, 5), (6, 6)),
            span((0, 0), (4, 4)),
            span((0, 5), (4, 9)),
        ];
        assert_eq!(
            apart(&mut out, "Plan", apart_already.clone()),
            apart_already
        );
        assert!(out.doc.warnings.is_empty());
        // Many repeated and overlapping ranges take time in proportion to their number
        let n = 200_000;
        let mut many = vec![span((0, 0), (1, 1)); n];
        many.extend((0..n as u32).map(|i| span((i, i), (i + 1, i + 1))));
        let mut out = builder();
        let kept = apart(&mut out, "Plan", many);
        assert_eq!(kept.len(), 1 + (n - 1) / 2);
        assert_eq!(out.doc.warnings.len(), 1);
    }

    #[test]
    fn merges_are_checked_and_bounded() {
        let room = || Merged::new(&Limits::default());
        let bands = || {
            let mut bands = Bands::default();
            table(&mut bands, 0..3, 0..3);
            table(&mut bands, 6..8, 0..3);
            bands.finish()
        };
        let sheet = Sheet(vec![4], vec![4]);
        for bad in [
            span((2, 0), (1, 0)),
            span((0, 2), (0, 1)),
            span((0, 0), (0, MAX_COLUMNS)),
            span((0, 0), (MAX_ROWS, 0)),
        ] {
            assert!(merge(bands(), vec![bad], &sheet, &mut room()).is_err());
        }
        // Whole rows and columns end with the data
        let whole = vec![
            span((0, 0), (0, MAX_COLUMNS - 1)),
            span((1, 1), (MAX_ROWS - 1, 1)),
        ];
        let merged = merge(bands(), whole, &sheet, &mut room()).unwrap();
        assert_eq!(merged.len(), 2);
        assert_eq!((merged[0].area(), merged[0].last), (9, 2));
        // A merge holds the rows and columns under it together, and only the ones that show count
        let wide = vec![span((2, 2), (6, 5))];
        let merged = merge(bands(), wide.clone(), &sheet, &mut room()).unwrap();
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].rows, [0, 1, 2, 3, 5, 6, 7]);
        let regions = merged[0].regions();
        assert_eq!((regions.len(), regions[0].width()), (1, 5));
        // A line that holds data stays, wherever it lies under the merge, and an empty one has no place
        let lines = Thin {
            sizes: vec![1.0; 8],
            ..Default::default()
        };
        let merged = merge(bands(), vec![span((2, 2), (6, 5))], &lines, &mut room()).unwrap();
        assert_eq!(merged[0].rows, [0, 1, 2, 6, 7]);
        // There is no room for the area, so the tables stay as they are
        let mut small = Merged::new(&Limits {
            max_cells: 19,
            ..Limits::default()
        });
        let merged = merge(bands(), wide, &sheet, &mut small).unwrap();
        assert_eq!((merged.len(), merged[0].spans.len(), small.lost), (2, 0, 1));
    }

    #[test]
    fn hidden_rows_below_the_last_one_that_shows_take_no_room() {
        let mut bands = Bands::default();
        table(&mut bands, 0..3, 0..2);
        (3..90).for_each(|row| bands.hidden_row(row));
        let sheet = Sheet((3..90).collect(), Vec::new());
        let mut room = Merged::new(&Limits::default());
        room.rows = 2;
        let title = vec![span((0, 0), (0, 1))];
        let merged = merge(bands.finish(), title, &sheet, &mut room).unwrap();
        assert_eq!((merged[0].rows.len(), room.rows), (3, 2));
        // An area over empty rows adds those that there is room for
        let mut bands = Bands::default();
        table(&mut bands, 0..3, 0..2);
        let tall = vec![span((2, 0), (40, 1))];
        let merged = merge(bands.finish(), tall, &sheet, &mut room).unwrap();
        assert_eq!((merged[0].rows.len(), room.rows), (3, 2));
        let shown = Sheet::default();
        let mut bands = Bands::default();
        table(&mut bands, 0..3, 0..2);
        let tall = vec![span((2, 0), (40, 1))];
        let merged = merge(bands.finish(), tall, &shown, &mut room).unwrap();
        assert_eq!((merged[0].rows.len(), room.rows), (5, 0));
    }

    #[test]
    fn a_band_ends_as_if_the_sheet_had_no_more() {
        let write = |rows: u32, end: Option<u32>| {
            let mut bands = Bands::default();
            // Three tables beside each other, of which one is short and one begins further down
            for row in 0..rows {
                table(&mut bands, row..row + 1, 0..2);
                if row < 4 {
                    table(&mut bands, row..row + 1, 4..6);
                }
                if row > 5 {
                    table(&mut bands, row..row + 1, 8..10);
                }
            }
            let mut spans = vec![span((2, 0), (2, 1)), span((7, 8), (8, 8))];
            // A merged area of one cell is none.
            spans.truncate(if rows == 8 { 1 } else { 2 });
            let mut room = Merged::new(&Limits::default());
            let bands = merge(bands.finish(), spans, &Sheet::default(), &mut room);
            let mut bands = bands.unwrap();
            if let Some(end) = end {
                cut(&mut bands, end);
            }
            let (mut out, mut names) = (builder(), Names::default());
            for band in &bands {
                let mut writer = Writer::new(&out, "Data", band).unwrap();
                for row in &band.rows {
                    let mut cells: Vec<_> = [0, 1, 4, 5, 8, 9]
                        .map(|c| (c, format!("{row}/{c}"), None))
                        .into();
                    writer.row(&mut out, &mut cells).unwrap();
                }
                writer.finish(&mut out, &mut names).unwrap();
            }
            serde_json::to_value(&out.doc).unwrap()
        };
        // An empty column that joined two others goes with one of them.
        for (first, kept) in [([0, 0], true), ([0, 5], false), ([5, 0], false)] {
            let mut bands = Bands::default();
            for row in 0..9 {
                table(&mut bands, row..row + 1, 7..8);
                for (first, column) in first.into_iter().zip([0, 2]) {
                    if row >= first {
                        table(&mut bands, row..row + 1, column..column + 1);
                    }
                }
            }
            let mut bands = bands.finish();
            bands[0].bridge(1);
            cut(&mut bands, 5);
            let columns: Vec<_> = bands[0].columns.keys().copied().collect();
            assert_eq!(columns.contains(&1), kept, "{columns:?}");
            assert!(
                bands[0]
                    .regions()
                    .iter()
                    .all(|region| !region.rows.is_empty())
            );
        }
        for end in [1, 3, 4, 5, 6, 7, 8, 9, 11] {
            assert_eq!(write(12, Some(end)), write(end, None), "{end}");
        }
        assert_eq!(write(12, Some(0))["content"], "");
    }
}
