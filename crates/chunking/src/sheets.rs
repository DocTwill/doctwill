//! Titles in a worksheet. A sheet has them in small tables of their own: one right above a table is
//! that of this table, and the one above the first table is that of the whole sheet.
use crate::{
    grid::{Cell, Rows},
    index, same_area,
    table::{LABEL, short, shorten, title},
};
use doctwill_core::{Document, Source, Table};
use std::{collections::HashMap, ops::Range};

/// A title has at most so many lines. More of them are mostly a form or a note.
const LINES: usize = 5;
/// The most rows of a table with several texts in a row that stands above another one as its title.
const FEW: usize = 4;
/// Together, titles above each other have at most so many lines, with at most so many empty rows
/// between two of them.
const ALL: usize = 8;
const GAP: usize = 4;
/// So many tables above a title are looked at to see whether it stands at the top of the sheet.
const ABOVE: usize = 8;
/// The most bytes of a title. A longer text is a note.
const BYTES: usize = 300;
/// So many rows show whether a table has several texts beside each other.
const SAMPLE: usize = 8;

/// The titles of the sheets of a document, for the tables below the first one of a sheet.
#[derive(Debug, Default)]
pub(crate) struct Sheets {
    titles: Vec<Vec<String>>,
    /// The first column of each of these titles.
    from: Vec<usize>,
    /// The titles for a table, and how many of them it has.
    of: HashMap<usize, (usize, usize)>,
}

/// What is known of a sheet up to one of its tables.
#[derive(Clone, Copy)]
enum State {
    /// There is no table yet.
    Above,
    /// The first table has a title above it, and in its first rows as well if `inner` says so. A
    /// table with no title of its own has the first `now` lines, one with a title the first `outer`.
    Below {
        inner: bool,
        outer: usize,
        now: usize,
    },
    /// Nobody can say what belongs to the tables to come.
    Over,
}

impl Sheets {
    /// The title of a sheet goes on to its tables further down until one has a title of its own. Of
    /// two titles above the first table only the outer one goes on from there: `Budget 2027` above
    /// `Income` in one table is above `Expenses` in the next one too. If the first table has a text
    /// in its first rows below that title, those of the others stand below it as well, such as
    /// `Durham` and `Kent` below `Offences by police force area`. Rows that go on with another table
    /// have the title of that one, whatever stands between the two. A title that begins in the right
    /// half of a table further down is none of it.
    pub fn read(doc: &Document) -> Self {
        let mut sheets = Self::default();
        let mut state = State::Above;
        let mut before: Option<&Source> = None;
        // Small tables with a short text since the last table that says something of the state.
        let mut lines = 0;
        let mut first = None;
        for (at, table) in doc.tables.iter().enumerate() {
            let Source::Sheet { sheet, .. } = &table.source else {
                continue;
            };
            if !before.is_some_and(|before| same_area(before, &table.source)) {
                (state, lines, first) = (State::Above, 0, None);
            }
            before = Some(&table.source);
            if let Some(from) = table.header_table {
                let title = match first == Some(from) {
                    true => sheets
                        .titles
                        .last()
                        .map(|all| (sheets.titles.len() - 1, all.len())),
                    false => sheets.of.get(&from).copied(),
                };
                let title = title.filter(|_| Apart::read(doc, at).titles.is_empty());
                if let Some(title) = title {
                    sheets.of.insert(at, title);
                    lines = 0;
                    continue;
                }
            }
            // The data of a chart are no cells of the sheet.
            if matches!(state, State::Over) || columns(table).is_none() {
                continue;
            }
            let look = Look::read(doc, table);
            if look.several == 0 {
                lines += usize::from(look.short);
                continue;
            }
            let own = first_line(doc, table);
            let apart = Apart::read(doc, at);
            let next = match state {
                State::Above if apart.single && !apart.titles.is_empty() => {
                    let name = sheet.to_lowercase();
                    let more = |titles: &[String]| -> Vec<String> {
                        let more = titles.iter().filter(|title| title.to_lowercase() != name);
                        more.cloned().collect()
                    };
                    let (outer, inner) = apart.titles.split_at(apart.outer);
                    let mut titles = more(outer);
                    let outer = titles.len();
                    titles.extend(more(inner));
                    let now = titles.len();
                    sheets.titles.push(titles);
                    sheets.from.push(apart.from);
                    first = Some(at);
                    let inner = own.is_some();
                    State::Below { inner, outer, now }
                }
                State::Below { inner, outer, now } => {
                    let titled = !apart.titles.is_empty();
                    let count = match lines {
                        0 if !titled && (inner || own.is_none()) => now,
                        0 => outer.min(now),
                        1 if titled => outer.min(now),
                        // One of the lines can take the place of any title.
                        _ => 0,
                    };
                    let last = sheets.titles.len() - 1;
                    let titles = &sheets.titles[last][..count];
                    let mut said = apart.titles.iter().chain(&own);
                    let over =
                        columns(table).is_some_and(|under| left_half(sheets.from[last], &under));
                    if count > 0 && over && !said.any(|title| titles.contains(title)) {
                        sheets.of.insert(at, (last, count));
                    }
                    match count {
                        0 => State::Over,
                        now => State::Below { inner, outer, now },
                    }
                }
                _ => State::Over,
            };
            // A single row says nothing about the tables to come.
            if look.several > 1 {
                (state, lines) = (next, 0);
            }
        }
        sheets
    }

    /// The title of the sheet for `doc.tables[at]`, from the outside in, where it has none itself or
    /// one that stands below this.
    pub fn of(&self, at: usize) -> &[String] {
        let titles = (self.of.get(&at)).map(|&(at, count)| &self.titles[at][..count]);
        titles.unwrap_or_default()
    }
}

/// The first rows of a table.
struct Look {
    /// So many of them have more than one text: at least two where the table has names. A table
    /// without such a row lays out a letterhead or a note.
    several: usize,
    /// Whether one of them has a short text alone.
    short: bool,
}

impl Look {
    fn read(doc: &Document, table: &Table) -> Self {
        let mut look = Self {
            several: 0,
            short: false,
        };
        if !table.header_rows.is_empty() || table.header_table.is_some() {
            look.several = 2;
            return look;
        }
        let mut rows = Rows::new(table);
        let blocks = &doc.blocks[table.start_block..table.end_block];
        for block in blocks.iter().take(SAMPLE) {
            let cells = rows.read(doc.block_text(block).unwrap_or_default());
            let mut filled = cells.iter().filter(|cell| cell.filled());
            match (filled.next(), filled.next()) {
                (Some(_), Some(_)) => look.several += 1,
                (Some(cell), None) => look.short |= short(&cell.text),
                _ => {}
            }
        }
        look
    }
}

/// The text that stands alone in the first row of a table, above the names of its columns.
fn first_line(doc: &Document, table: &Table) -> Option<String> {
    table.header_rows.first().filter(|&&row| row > 1)?;
    let block = doc.block_text(doc.blocks.get(table.start_block)?)?;
    let cells = Rows::new(table).read(block);
    let (text, whole) = title(&cells);
    (whole && !text.is_empty()).then_some(text)
}

/// The titles over the columns of a table that stand in small tables of their own right above it.
pub(crate) struct Apart {
    /// From the outside in.
    pub titles: Vec<String>,
    /// The blocks that the titles give in full.
    pub blocks: Range<usize>,
    /// So many of the titles stand above those that are nearest to the table.
    outer: usize,
    /// The first column with one of them.
    from: usize,
    /// Whether each row has one text alone.
    single: bool,
}

impl Apart {
    /// At the top of a sheet, titles can stand above each other, and one of them can be long. Below
    /// another table the upper line is as often a note to that table, and so is a long text. A line
    /// that begins in the right half is a date, the number of an annex or an approval.
    pub fn read(doc: &Document, at: usize) -> Self {
        let table = &doc.tables[at];
        let start = table.start_block;
        let mut apart = Self {
            titles: Vec::new(),
            blocks: start..start,
            outer: 0,
            from: usize::MAX,
            single: true,
        };
        let Some(under) = columns(table) else {
            return apart;
        };
        let top = first(doc, at) && Look::read(doc, table).several > 1;
        let (mut next, mut left) = (start, ALL);
        let mut sources = Vec::new();
        for small in doc.tables[..at].iter().rev() {
            if small.end_block != next || !same_area(&small.source, &table.source) {
                break;
            }
            let Some(over) = Over::read(doc, small, &under, top) else {
                break;
            };
            let further = next < start;
            let near = || small.rows <= left && gap(doc, next) <= GAP;
            if further && !(over.single && near() && left_half(over.from, &under)) {
                break;
            }
            if apart.blocks.start == next {
                apart.blocks.start = over.shown;
            }
            if further {
                apart.outer += over.titles.len();
            }
            sources.splice(..0, over.sources);
            apart.titles.splice(..0, over.titles);
            apart.from = apart.from.min(over.from);
            apart.single &= over.single;
            left = left.saturating_sub(small.rows);
            next = small.start_block;
            if !(top && over.single) {
                break;
            }
        }
        if top && apart.single {
            let count = sign_off(&apart.titles);
            if count > 0 {
                // Retain the signature lines as source rows. They can
                // share a small table with the title, or stand apart.
                apart.blocks.start = apart.blocks.start.max(sources[count - 1] + 1);
                apart.outer = apart.outer.saturating_sub(count);
                apart.titles.drain(..count);
            }
        }
        apart
    }
}

/// Whether no table with several texts in its rows stands above this one on its sheet.
fn first(doc: &Document, at: usize) -> bool {
    let above = doc.tables[..at].iter().rev();
    let mut above = above.take_while(|table| same_area(&table.source, &doc.tables[at].source));
    let near = (above.by_ref().take(ABOVE)).all(|table| Look::read(doc, table).several < 2);
    near && above.next().is_none()
}

/// Whether a text begins in the left half of these columns, or before them.
fn left_half(from: usize, under: &Range<usize>) -> bool {
    from.saturating_sub(under.start) <= under.len() / 2
}

/// The empty rows of the sheet above a block.
fn gap(doc: &Document, block: usize) -> usize {
    let row = |block: usize| match doc.blocks.get(block)?.source {
        Source::Sheet { row, .. } => row,
        _ => None,
    };
    let rows = block.checked_sub(1).and_then(row).zip(row(block));
    rows.map_or(0, |(above, below)| below.saturating_sub(above + 1))
}

/// A sign-off has both a status and an attribution or date. The same
/// words in a report title, or a date below a title, are not sufficient.
fn sign_off(titles: &[String]) -> usize {
    let [first, second, ..] = titles else {
        return 0;
    };
    let first = first.trim_end_matches([':', '：', ' ']).to_lowercase();
    let mut words = first.split_whitespace();
    let Some(status) = words.next() else { return 0 };
    let approvals = [
        "approved",
        "authorised",
        "authorized",
        "reviewed",
        "verified",
        "signed",
        "certified",
        "checked",
        "approuvé",
        "aprobado",
        "aprovado",
        "genehmigt",
        "freigegeben",
        "утверждаю",
        "утверждено",
        "核准",
        "批准",
        "承認",
        "決裁",
    ];
    if !approvals.contains(&status) {
        return 0;
    }
    let by = |word: &str| matches!(word, "by" | "von" | "par" | "por" | "pelo" | "per");
    let named = match words.next() {
        None => false,
        Some(word) if by(word) && words.next().is_some() => true,
        Some(_) => return 0,
    };
    let signed = |line: &str| {
        let mut words = line.split_whitespace();
        words.next().is_some_and(|word| by(&word.to_lowercase())) && words.next().is_some()
            || line.split_whitespace().any(|word| {
                let mut name = word.chars();
                name.next().is_some_and(char::is_uppercase) && name.as_str() == "."
            })
    };
    let date = |line: &str| {
        let mut words = line.split_whitespace();
        let Some(first) = words.next() else {
            return false;
        };
        let first = if first.eq_ignore_ascii_case("on") {
            words.next().unwrap_or_default()
        } else {
            first
        };
        let mut parts = first.split(['-', '.', '/']).filter(|n| !n.is_empty());
        let number = |n: &str| n.len() <= 4 && n.bytes().all(|c| c.is_ascii_digit());
        if !parts.next().is_some_and(number) {
            return false;
        }
        if parts.next().is_some_and(number) {
            return words.next().is_none();
        }
        first.len() <= 2
            && words
                .next()
                .is_some_and(|month| month.chars().all(char::is_alphabetic))
            && words.next().is_none_or(number)
            && words.next().is_none()
    };
    if signed(second) || named && date(second) {
        return if titles.get(2).is_some_and(|line| date(line)) {
            3
        } else {
            2
        };
    }
    0
}

/// What a small table says over some columns.
struct Over {
    titles: Vec<String>,
    sources: Vec<usize>,
    /// The titles give the text from this block on in full.
    shown: usize,
    /// Whether each row has one text alone.
    single: bool,
    /// The first column with a text.
    from: usize,
}

impl Over {
    /// None for a table that is no title. `top` says that it can be a longer one.
    fn read(doc: &Document, small: &Table, under: &Range<usize>, top: bool) -> Option<Self> {
        let named = !small.header_rows.is_empty() || small.header_table.is_some();
        if named || small.rows > if top { LINES } else { FEW } {
            return None;
        }
        let wide = columns(small)?;
        let over = |cell: &Cell| {
            let (first, last) = (wide.start + cell.column, wide.start + cell.right);
            first < under.end && last >= under.start
        };
        let mut titles = Vec::new();
        let mut sources = Vec::new();
        let (mut shown, mut single, mut bytes) = (small.start_block, true, 0);
        let mut from = usize::MAX;
        let mut rows = Rows::new(small);
        for (row, i) in (small.start_block..small.end_block).enumerate() {
            let cells = rows.read(doc.block_text(&doc.blocks[i]).unwrap_or_default());
            let filled: Vec<_> = cells.iter().filter(|cell| cell.filled()).collect();
            // A text that reaches down is said once.
            if row > 0 && filled.iter().all(|cell| cell.row < row) {
                continue;
            }
            from = from.min(filled.first().map_or(from, |cell| wide.start + cell.column));
            let (mut text, whole) = match filled.iter().all(|cell| over(cell)) {
                true => title(&cells),
                false => (String::new(), false),
            };
            if let [cell] = filled[..] {
                bytes += cell.text.len();
                let long = !short(&cell.text) && cell.text.len() <= BYTES;
                if top && !whole && long && over(cell) {
                    text = shorten(&index::plain(&cell.text), LABEL);
                }
            }
            single &= filled.len() < 2 && (filled.is_empty() || !text.is_empty());
            if !whole {
                shown = i + 1;
            }
            if !text.is_empty() {
                sources.push(i);
                titles.push(text);
            }
        }
        single &= bytes <= BYTES;
        (single || small.rows <= FEW).then_some(Self {
            titles,
            sources,
            shown,
            single,
            from,
        })
    }
}

/// The columns of a table in its sheet: `B2:D9` has 1 to 3.
fn columns(table: &Table) -> Option<Range<usize>> {
    let number = |cell: &str| {
        let letters = cell.bytes().take_while(u8::is_ascii_uppercase).take(4);
        let number = letters.fold(0, |n, b| n * 26 + usize::from(b - b'A') + 1);
        number.checked_sub(1)
    };
    let (first, last) = table.range.as_deref()?.split_once(':')?;
    Some(number(first)?..number(last)? + 1)
}
