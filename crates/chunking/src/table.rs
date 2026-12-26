//! Passages of one table. Each holds whole rows, below what a reader of that passage alone would
//! miss: the title, the names of the columns and the labels that stand above its first row.
use crate::{
    grid::{Cell, Rows},
    index, place, same_area,
    sheets::Apart,
    titles::Titles,
};
use doctwill_core::{
    ABOVE, Document, Error, Merge, Result, SAME, Shown, Source, Table, brief_names, end_name,
    is_amount, is_number, marks, scripts,
};
use std::{
    borrow::Cow,
    cell::OnceCell,
    collections::{HashMap, HashSet},
    mem,
    ops::Range,
};

/// The most characters of a title, a label or a name that passages repeat.
pub(super) const LABEL: usize = 120;
/// Repeats of at most so many bytes in a table cost less than its reader gains by them.
const CHEAP: usize = 1000;
/// So many rows show how much room the columns need.
const SAMPLE: usize = 64;
/// At most so many columns tell the rows apart.
const LABELS: usize = 8;
/// So many titles that follow each other can be the levels of one. More of them are a list.
const LEVELS: usize = 3;
/// A passage with less room than this repeats nothing.
const LEAST: usize = 40;
/// More bytes than a character or a token has on average in any text.
const UNIT: usize = 64;
/// A table of at most this part of a passage fits, also with the marks of its header.
const SMALL: usize = 8;
/// The most characters of a name that count where a search unit holds the names of some columns: the
/// unit shortens longer ones.
const NAME: usize = 40;
/// Where no label tells the rows apart, a group of columns for a search unit has at least so many
/// values on average: a row is then known by them.
const VALUES: usize = 3;
/// No table repeats so much that its passages hold more than four times its own text and this.
const MOST: usize = 32 << 20;

/// How long a passage can be, in the unit of the caller.
pub struct Room<'m> {
    pub size: usize,
    pub measure: &'m dyn Fn(&str) -> usize,
    /// Whether each unit has at least one byte, as a character or a token has.
    pub bytes: bool,
}

impl Room<'_> {
    /// The size of a line with its line break. One that no unit can fit in is only estimated.
    fn of(&self, line: &str) -> usize {
        let most = self.size.saturating_mul(UNIT);
        if line.len() <= most {
            return (self.measure)(line) + 1;
        }
        let part = &line[..line.floor_char_boundary(most)];
        let size = (self.measure)(part).saturating_mul(line.len() / part.len().max(1));
        size.max(self.size).saturating_add(2)
    }

    fn line(&self, text: String, index: String) -> Line {
        let size = match text.is_empty() {
            true => 0,
            false => self.of(&text),
        };
        Line { text, index, size }
    }

    /// Where to cut a text to fit: between two lines, cells or words if that leaves most of the room full.
    fn cut(&self, text: &str, room: usize) -> usize {
        let end = |count: usize| {
            let next = text.char_indices().nth(count);
            next.map_or(text.len(), |(at, _)| at)
        };
        // The unit can be a character or a token of several. A few steps find the place: a guess by
        // the size of the last one, which can come near from the wrong side for long, and then the
        // middle of what is left.
        let (mut best, mut over, mut count) = (1, usize::MAX, room.max(1));
        for step in 0..12 {
            let size = (self.measure)(&text[..end(count)]);
            if size <= room {
                best = best.max(count);
                if size == room || end(count) == text.len() {
                    break;
                }
            } else {
                over = over.min(count);
            }
            count = match step % 2 == 1 && over < usize::MAX {
                true => best.midpoint(over),
                false => count.saturating_mul(room) / size.max(1),
            };
            count = count.clamp(best + 1, over.max(best + 2) - 1);
            if count >= over {
                break;
            }
        }
        let end = end(best);
        if end == text.len() {
            return end;
        }
        let line = text[..end].rfind('\n').filter(|at| *at > end / 2);
        let cell = || {
            let at = text[..end].rfind(" | ").filter(|at| *at >= end / 3);
            at.map(|at| at + 3)
        };
        line.map(|at| at + 1)
            .or_else(cell)
            .or_else(|| super::word_end(text, end))
            .unwrap_or(end)
    }
}

/// One passage of a table.
pub struct Piece {
    pub text: String,
    /// The same for an index, as [`index_text`](crate::index_text) describes it.
    pub index: String,
    /// The blocks that it shows. Those of the lines that it only repeats are not among them.
    pub blocks: Vec<usize>,
    /// The columns that it shows, from left to right, where these are not all of them.
    pub columns: Option<Vec<Range<usize>>>,
    /// Counts the pages that the table has gone through.
    pub area: usize,
    /// So many lines at its start are titles and labels, in a part of a row that is too long for one
    /// passage. The lines below them are text of the row, also where they read like others.
    pub above: Option<usize>,
}

/// How passages show what they repeat.
#[derive(Clone, Copy, Default)]
pub struct Style<'a> {
    /// Stands before the title, such as the headings above the table.
    pub lead: &'a str,
    /// Whether the names of the columns are the header of a Markdown table, not a line of their own.
    pub rule: bool,
    /// The size of a search unit, which holds some rows of a passage below the names of their
    /// columns, or 0 where passages are not cut into units.
    pub unit: usize,
    /// Whether each title has a line of its own. Otherwise ` › ` stands between them.
    pub lines: bool,
    /// The blocks of the caption, which can also stand below the table: see [`Titles::of`].
    pub caption: &'a [usize],
    /// Where the table stands in the table around it: see [`Titles::inside`].
    pub inside: Option<&'a str>,
    /// The names of the columns, where the table goes on with another one and has none itself.
    pub names: Option<&'a [String]>,
    /// The title of the sheet, where the table has none itself: see [`Titles::sheet`].
    pub sheet: &'a [String],
}

/// Fills passages with the rows of `doc.tables[at]`. Where `style` names no caption, this reads the
/// titles of the whole document to find it. For many tables read [`Titles`] once and use
/// [`titled_pieces`].
pub fn pieces(doc: &Document, at: usize, room: &Room, style: Style) -> Result<Vec<Piece>> {
    if !style.caption.is_empty() {
        return titled_pieces(doc, at, room, style);
    }
    let titles = Titles::read(doc);
    let style = Style {
        caption: titles.of(at),
        inside: titles.inside(at),
        sheet: titles.sheet(at),
        ..style
    };
    titled_pieces(doc, at, room, style)
}

/// Fills passages with the rows of `doc.tables[at]`. It has the caption that `style` names, or none.
pub fn titled_pieces(doc: &Document, at: usize, room: &Room, style: Style) -> Result<Vec<Piece>> {
    let invalid = || Error::Invalid("invalid table blocks".into());
    let table = doc.tables.get(at).ok_or_else(invalid)?;
    let blocks = doc.blocks.get(table.start_block..table.end_block);
    let blocks = blocks.ok_or_else(invalid)?;
    let texts = blocks.iter().map(|b| doc.block_text(b).ok_or_else(invalid));
    let texts = texts.collect::<Result<Vec<_>>>()?;
    // The bytes of a small table prove that it fits. To count its tokens, the vocabulary would have
    // to be loaded, which takes longer than everything else.
    let above = above(doc, at, &style);
    let mut lines: Vec<_> = texts.iter().copied().chain([style.lead]).collect();
    lines.extend(above.titles.iter().map(String::as_str));
    lines.extend(above.caption.as_deref());
    lines.extend(style.names.into_iter().flatten().map(String::as_str));
    let bytes: usize = lines.iter().map(|line| line.len() + 1).sum();
    let small = Room {
        measure: &str::len,
        ..*room
    };
    let fits = bytes <= room.size / SMALL && (style.unit == 0 || bytes <= style.unit);
    let room = match room.bytes && fits {
        true => &small,
        false => room,
    };
    let last = table.header_rows.last().copied().unwrap_or(0);
    let head = match table.header_rows.first() {
        _ if room.size < LEAST => 0..0,
        // A table that goes on from the page before has the names in a block of their own.
        None if blocks.len() > table.rows => 0..1,
        _ if style.names.is_some() => 0..0,
        // Without a row below them they name nothing.
        Some(&first) if first > 0 && (first..texts.len()).contains(&last) => first - 1..last,
        _ => 0..0,
    };
    let mut filler = Filler::new(doc, at, &texts, head.clone(), room, style, above);
    let mut rows = Rows::new(table).once(filler.grid.once);
    let mut filled = false;
    for (i, text) in texts.iter().enumerate() {
        if i > 0 && !same_area(&blocks[i - 1].source, &blocks[i].source) {
            filler.close();
            filler.area += 1;
        }
        let row = Row {
            number: i,
            block: table.start_block + i,
            text,
            cells: rows.read(text),
        };
        filled |= row.filled().next().is_some();
        if i < filler.head.end {
            filler.head(&row);
        } else {
            filler.row(row);
        }
    }
    // The frame of a picture has a title and no text.
    if !filled {
        return Ok(Vec::new());
    }
    filler.end();
    // In the order of the document, and groups of columns beside each other.
    let own = table.start_block..table.end_block;
    let key = |(g, piece): &(usize, Piece)| {
        let first = piece.blocks.iter().find(|block| own.contains(block));
        (piece.area, first.copied(), *g)
    };
    filler.done.sort_by_key(key);
    Ok(filler.done.into_iter().map(|(_, piece)| piece).collect())
}

struct Row<'a> {
    number: usize,
    block: usize,
    text: &'a str,
    cells: Vec<Cell<'a>>,
}

impl Row<'_> {
    fn filled(&self) -> impl Iterator<Item = &Cell<'_>> {
        self.cells.iter().filter(|cell| cell.filled())
    }

    /// The filled cells in some columns. One that reaches down is in all of its rows.
    fn over(&self, columns: &Range<usize>) -> impl Iterator<Item = &Cell<'_>> {
        let first = self
            .cells
            .partition_point(|cell| cell.right < columns.start);
        let end = columns.end;
        let cells = self.cells[first..]
            .iter()
            .take_while(move |cell| cell.column < end);
        cells.filter(|cell| cell.filled())
    }

    /// Whether a cell reaches down into this row with a text that is not repeated.
    fn below(&self, cell: &Cell) -> bool {
        cell.row < self.number && cell.long
    }

    /// The labels of the row as the groups after the first one repeat them: the start of a long one.
    fn brief<'r>(&self, labels: &[&'r Cell]) -> Vec<Cell<'r>> {
        let again = |cell: &&'r Cell| match self.below(cell) {
            true => cell.again(),
            false => brief(cell),
        };
        labels.iter().map(again).collect()
    }

    /// The cells of the row as the first one of a passage. Nothing stands above it there, so it says
    /// again how a long text from above begins.
    fn first<'r>(&self, cells: &[&'r Cell]) -> Vec<Cell<'r>> {
        let again = |cell: &&'r Cell| match self.below(cell) {
            true => Cell {
                row: self.number,
                ..brief(cell)
            },
            false => cell.same(),
        };
        cells.iter().map(again).collect()
    }
}

/// The cell with no more than the start of a long text.
fn brief<'r>(cell: &'r Cell) -> Cell<'r> {
    match cell.long && !short(cell.words()) {
        true => cell.with(index::escape(&shorten(
            &index::plain(cell.words()),
            LABEL - 1,
        ))),
        false => cell.again(),
    }
}

pub(super) fn short(text: &str) -> bool {
    short_of(text, LABEL)
}

fn short_of(text: &str, most: usize) -> bool {
    text.len() <= most || text.chars().nth(most).is_none()
}

/// A line of a passage, what an index reads for it, and its size.
#[derive(Default)]
struct Line {
    text: String,
    index: String,
    size: usize,
}

/// A passage that can take more rows.
#[derive(Default)]
struct Open {
    text: String,
    index: String,
    blocks: Vec<usize>,
    /// The columns of its rows.
    columns: Vec<Range<usize>>,
    size: usize,
    /// Whether the names of the columns stand in it.
    named: bool,
    /// So many blocks of titles stand in it, if it shows nothing else but names that the next one says
    /// again.
    titles: Option<usize>,
    /// The rows below the names, and where the last of them stand that go with those to come.
    rows: usize,
    mark: Option<Mark>,
    /// See [`Piece::above`].
    above: Option<usize>,
}

/// A place in an open passage. From there on, its rows go with the ones that follow: the last row with
/// a label at the left, and the titles right above it.
#[derive(Clone, Copy)]
struct Mark {
    text: usize,
    index: usize,
    blocks: usize,
    size: usize,
    rows: usize,
    /// The outermost of these rows, and whether all of them are titles.
    level: Level,
    titles: bool,
}

/// What a row says of the rows below it, the outermost first.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Level {
    /// A title as wide as the table.
    Title,
    /// A label with nothing else in its row.
    Section,
    /// A row with a label of its own at the left. Rows with an empty cell there go on with it.
    Row,
}

impl Open {
    /// Adds a row below the names. One that goes on with the row above it has no level.
    fn row(&mut self, level: Option<Level>, text: &str, index: &str, size: usize) {
        let titles = level.is_some_and(|level| level < Level::Row);
        match (&mut self.mark, level) {
            // Titles stay with the row below them.
            (Some(mark), _) if mark.titles => {
                mark.level = mark.level.min(level.unwrap_or(Level::Row));
                mark.titles = titles;
            }
            (mark, Some(level)) => {
                *mark = Some(Mark {
                    text: self.text.len(),
                    index: self.index.len(),
                    blocks: self.blocks.len(),
                    size: self.size,
                    rows: self.rows,
                    level,
                    titles,
                });
            }
            _ => {}
        }
        self.push(text, index, size);
        self.rows += 1;
    }

    /// Takes the rows from the mark on out of the passage.
    fn split(&mut self, mark: Mark) -> Open {
        let after = |text: &mut String, at| {
            let rest = text.split_off(at);
            rest.strip_prefix('\n').map(str::to_owned).unwrap_or(rest)
        };
        let rest = Open {
            text: after(&mut self.text, mark.text),
            index: after(&mut self.index, mark.index),
            blocks: self.blocks.split_off(mark.blocks),
            size: self.size - mark.size,
            rows: self.rows - mark.rows,
            ..Open::default()
        };
        self.size = mark.size;
        rest
    }

    fn add(&mut self, line: &Line) {
        self.push(&line.text, &line.index, line.size);
    }

    fn push(&mut self, text: &str, index: &str, size: usize) {
        for (out, line) in [(&mut self.text, text), (&mut self.index, index)] {
            if !out.is_empty() && !line.is_empty() {
                out.push('\n');
            }
            out.push_str(line);
        }
        self.size += size;
    }
}

/// Columns that stand beside each other in a passage, after the labels of the rows.
struct Group {
    columns: Range<usize>,
    names: Line,
    /// The blocks of the names, until a passage shows them.
    header: Vec<usize>,
    open: Option<Open>,
}

impl Group {
    /// The room for the names, unless they stand in the open passage already.
    fn missing(&self) -> usize {
        match &self.open {
            Some(open) if open.named => 0,
            _ => self.names.size,
        }
    }
}

/// The first rows below the names.
struct Sample<'a> {
    columns: Vec<Column>,
    /// The cells at the left of each row.
    keys: Vec<Vec<Cell<'a>>>,
    /// The characters of the cells that a search reads: all but amounts.
    words: usize,
    /// All rows of the table below the names.
    rows: usize,
}

/// What the rows hold in one column.
#[derive(Clone, Copy, Default)]
struct Column {
    chars: usize,
    filled: usize,
    words: usize,
    whole: usize,
}

impl<'a> Sample<'a> {
    /// `texts` are the rows from the one with this number on.
    fn read(grid: &Grid, mut rows: Rows<'a>, texts: &[&'a str], number: usize) -> Self {
        let mut sample = Self {
            columns: vec![Column::default(); grid.places.len()],
            keys: Vec::new(),
            words: 0,
            rows: texts.len(),
        };
        for (i, text) in (number..).zip(texts).take(SAMPLE) {
            let mut cells = rows.read(text);
            for cell in cells.iter().filter(|cell| cell.filled()) {
                let chars = match cell.row < i && cell.long {
                    true => 1,
                    false => cell.shown().chars().count(),
                };
                if grid.spread && !cell.long && grid.headings.has(cell) {
                    let again = |&c: &usize| grid.own(c) && grid.fresh[grid.places[c]];
                    for c in (cell.column + 1..=cell.right).filter(again) {
                        sample.columns[c].chars += chars;
                    }
                }
                let own = (0..=cell.column).rev().find(|&c| grid.own(c));
                let column = &mut sample.columns[own.unwrap_or(0)];
                let amount = is_amount(cell.words(), false);
                column.chars += chars;
                column.filled += 1;
                column.words += usize::from(!amount);
                sample.words += if amount { 0 } else { chars + 1 };
                column.whole += usize::from(is_number(cell.words()));
            }
            cells.truncate(cells.partition_point(|cell| cell.column < LABELS));
            sample.keys.push(cells);
        }
        sample
    }

    /// Whether these columns distinguish the sampled rows.
    fn apart(&self, columns: Range<usize>) -> bool {
        let rows = self.keys.iter().map(|row| {
            let cells = row.iter().filter(|cell| columns.contains(&cell.column));
            let cells = cells.map(|cell| (cell.column, cell.text.as_ref()));
            cells.collect::<Vec<_>>()
        });
        rows.collect::<HashSet<_>>().len() == self.keys.len()
    }

    /// A number can be a unique key without saying what the row is about.
    /// After it and a repeated group, keep a short name that distinguishes
    /// the rows without the number. Never treat a measure as such a name.
    fn name_after_number(&self, c: usize) -> bool {
        let n = self.keys.len();
        n >= 2
            && self.columns[0].whole == n
            && self.columns[c].words == n
            && self.keys.iter().all(|row| {
                row.iter()
                    .find(|cell| cell.column == c)
                    .is_some_and(|cell| {
                        cell.right == c
                            && cell.words().chars().take(NAME + 1).count() <= NAME
                            && cell.words().contains(char::is_alphabetic)
                    })
            })
            && !self.apart(1..c)
            && self.apart(1..c + 1)
    }
}

/// What each column takes, in characters.
struct Widths<'a> {
    names: &'a [String],
    /// Whether a column has a place of its own in a row.
    own: Vec<bool>,
    /// A name at the start of a group, and right of the one before it.
    name: Vec<[usize; 2]>,
    /// A usual cell.
    cell: Vec<usize>,
    /// The size of a text with so many characters. Others measure like it.
    scale: (usize, usize),
}

impl Widths<'_> {
    fn size(&self, chars: usize) -> usize {
        chars.saturating_mul(self.scale.0).div_ceil(self.scale.1)
    }

    /// The names and the usual cells of columns side by side.
    fn of(&self, columns: Range<usize>) -> (usize, usize) {
        let start = columns.start;
        let names = columns
            .clone()
            .map(|c| self.name[c][usize::from(c > start)]);
        (names.sum(), self.cell[columns].iter().sum())
    }

    /// The columns that tell the rows apart: a key, and more if rows are still the same without them.
    fn labels(&self, sample: &Sample, most: usize) -> usize {
        let (mut labels, mut found, mut used) = (0, 0, 0);
        for (c, column) in sample.columns.iter().enumerate().take(LABELS) {
            used += self.size(self.name[c][0] + self.cell[c]);
            if used > most / 4 {
                break;
            }
            let most_are = |count: usize| count * 2 >= column.filled;
            let more = match found {
                0 => true,
                1 if most_are(column.words) => true,
                _ => {
                    most_are(column.words + column.whole)
                        && (!sample.apart(0..c) || sample.name_after_number(c))
                }
            };
            if !more {
                break;
            }
            if column.filled > 0 {
                (labels, found) = (c + 1, found + 1);
            }
        }
        // Columns that share a place stay together.
        while labels > 0 && labels < self.own.len() && !self.own[labels] {
            labels += 1;
        }
        labels
    }

    /// Groups of columns whose names take at most half of the room and leave some for a usual row.
    /// The labels stand in each of them. All columns are one group if they have room.
    fn groups(&self, labels: usize, most: usize) -> Vec<Range<usize>> {
        let all = 0..self.own.len();
        let (names, cells) = self.of(all.clone());
        let long = cells > all.len() * 40;
        if self.size(names) <= most / 2 && (long || self.size(names + cells) <= most) {
            return vec![all];
        }
        // Groups of about the same size take the fewest passages.
        let count = self.cut(labels, most, false).len();
        let (mut low, mut high) = (most / 2, most);
        for _ in 0..5 {
            let middle = (low + high) / 2;
            match self.cut(labels, middle, false).len() > count {
                true => low = middle,
                false => high = middle,
            }
        }
        let rooms = [high, (high + most) / 2, most].into_iter();
        let mut whole = rooms.map(|most| self.cut(labels, most, true));
        whole
            .find(|groups| groups.len() <= count)
            .unwrap_or_else(|| self.cut(labels, high, false))
    }

    /// As many columns in each group as fit. `whole` keeps those below one heading together where
    /// that leaves half of the group.
    fn cut(&self, labels: usize, most: usize, whole: bool) -> Vec<Range<usize>> {
        let own = 0..labels;
        let first = self.of(own.clone());
        let mut groups = vec![own];
        let (mut from, mut used) = (labels, first);
        for c in labels..self.own.len() {
            let name = self.name[c][usize::from(c > from)];
            used = (used.0 + name, used.1 + self.cell[c]);
            let wide = self.size(used.0) > most / 2 || self.size(used.0 + used.1) > most;
            if !(wide && self.own[c] && c > from) {
                continue;
            }
            let over = |c: usize| self.names[c].split_once(" / ").map(|(over, _)| over);
            let mut borders = (from + (c - from).div_ceil(2)..=c).rev();
            let border = borders.find(|&at| self.own[at] && over(at) != over(at - 1));
            let border = border.filter(|_| whole && over(c).is_some()).unwrap_or(c);
            let last = groups.len() - 1;
            groups[last].end = border;
            groups.push(border..border);
            let (names, cells) = self.of(border..c + 1);
            (from, used) = (border, (first.0 + names, first.1 + cells));
        }
        let last = groups.len() - 1;
        groups[last].end = self.own.len();
        groups
    }
}

/// Which texts over several columns head them, by row and column. Below names all of them count.
#[derive(Default)]
struct Headings(Option<Vec<(usize, usize)>>);

impl Headings {
    /// The headings in a table without names. Each covers several columns right above two texts or more,
    /// and none of these reaches over its borders. All texts of its row are headings or labels of the rows
    /// below, and the row after these goes on in their columns. A value of a form is no heading, since
    /// the borders of its rows stand at other places.
    fn read(table: &Table, texts: &[&str]) -> Self {
        let mut found = Vec::new();
        // Those that the next row can still prove wrong.
        let mut open = Vec::new();
        let mut rows = Rows::new(table);
        let mut above: Vec<Cell> = Vec::new();
        for (i, text) in texts.iter().enumerate() {
            let cells = rows.read(text);
            let here = cells.iter().filter(|cell| cell.row == i && cell.filled());
            let here: Vec<_> = here.map(|cell| (cell.column, cell.right)).collect();
            // How many texts stand right below a cell, if none of them reaches over its borders.
            let below = |cell: &Cell| {
                let upto = |column: usize| here.partition_point(|text| text.0 < column);
                let (first, end) = (upto(cell.column), upto(cell.right + 1));
                let right = |end: usize| here[..end].last().map(|text| text.1);
                let inside = right(first) < Some(cell.column) && right(end) <= Some(cell.right);
                inside.then_some(end - first)
            };
            let heads = |cell: &Cell| cell.right > cell.column && below(cell) > Some(1);
            let last = above.iter().filter(|cell| cell.filled() && cell.bottom < i);
            let last: Vec<_> = last.collect();
            if last
                .iter()
                .all(|cell| heads(cell) || below(cell) == Some(0))
                && last.iter().any(|cell| heads(cell))
            {
                let heads = last.iter().filter(|cell| heads(cell));
                open.extend(heads.map(|cell| (cell.row, cell.column)));
            } else {
                let begins =
                    |column: usize| above.binary_search_by_key(&column, |cell| cell.column);
                match here.iter().all(|text| begins(text.0).is_ok()) {
                    true => found.append(&mut open),
                    false => open.clear(),
                }
            }
            above = cells;
        }
        found.append(&mut open);
        found.sort_unstable();
        Self(Some(found))
    }

    fn has(&self, cell: &Cell) -> bool {
        let place = (cell.row, cell.column);
        let found = |headings: &Vec<_>| headings.binary_search(&place).is_ok();
        self.0.as_ref().is_none_or(found)
    }
}

/// How the rows of a table with cells over several columns are written.
struct Grid {
    /// The place of each column in a row. A column in which no text begins has nothing of its own
    /// to say and shares the place of the one before it. One in which no text ends shares that of the
    /// one behind it, if only a name begins there: where values begin in both, the second one is
    /// a level further down. No row has two texts in one place.
    places: Vec<usize>,
    /// For each column the one that has the names of its place: the last in which a text begins,
    /// since what stands above the ones before it reaches there.
    named: Vec<usize>,
    /// Whether a cell over several columns stands in each of them. What it holds is said of each,
    /// as a name is. Where that would take more room than the table itself, as in a form drawn on
    /// a fine grid, the columns only lay out the page. Where all rows have the same number of
    /// cells, their borders only stand at different places, and each cell belongs to one name. The
    /// columns of a worksheet are its own, not made of borders.
    spread: bool,
    /// In a table without names only headings do so.
    headings: Headings,
    /// For each place whether it has another name than the one before. A text stands once in places with
    /// the same name.
    fresh: Vec<bool>,
    /// Whether a text that reaches down stands only in the first row of its cell and of a passage. So it
    /// is where the rows below would get more of such texts than the table has text.
    once: bool,
    /// Whether `←` and `↑` stand where a merged cell reaches and its text is not repeated, so that an
    /// empty cell is always one without a text. Where only the borders of the rows stand at other
    /// places, no cell is merged.
    signs: bool,
    /// Ends a row that holds nothing but a label. Where a title is as wide as the table, an empty
    /// cell tells the two apart.
    blank: &'static str,
}

impl Grid {
    /// `head` is the number of rows up to the names, and `names` has one for each column, if anything
    /// names them. `sheet` is true for a table of a worksheet.
    fn read(
        table: &Table,
        texts: &[&str],
        head: usize,
        names: Option<&[String]>,
        sheet: bool,
    ) -> Self {
        let mut places: Vec<_> = (0..table.columns).collect();
        let once = Self::repeats(table, texts, head);
        if places.len() < 2 || !table.merges.iter().any(|merge| merge.colspan > 1) {
            return Self {
                named: places.clone(),
                places,
                spread: false,
                headings: Headings::default(),
                fresh: Vec::new(),
                once,
                signs: !table.merges.is_empty(),
                blank: "",
            };
        }
        let headings = match names {
            Some(_) => Headings::default(),
            None => Headings::read(table, texts),
        };
        // Where texts begin, where values do, and where texts end.
        let mut begins = vec![[false; 2]; table.columns];
        let mut ends = vec![false; table.columns];
        // What stands in the rows once, and what each column would get from cells that begin
        // before it, as differences from the column before.
        let (mut own, mut more) = (0, vec![0_isize; table.columns + 1]);
        let mut even = !sheet && table.merges.iter().all(|merge| merge.rowspan < 2);
        let mut count = None;
        let mut rows = Rows::new(table).once(once);
        for (i, text) in texts.iter().enumerate() {
            let cells = rows.read(text);
            if cells.len() > 1 {
                even &= *count.get_or_insert(cells.len()) == cells.len();
            }
            let filled = || cells.iter().filter(|cell| cell.filled());
            let several = filled().nth(1).is_some();
            for cell in filled() {
                begins[cell.column] = [true, begins[cell.column][1] || i >= head];
                ends[cell.right] = true;
                if i < head || cell.row < i && cell.long {
                    continue;
                }
                let size = cell.shown().len() + 3;
                own += size;
                let again = !cell.long && headings.has(cell);
                if cell.right > cell.column && (several || cell.column > 0) && again {
                    more[cell.column + 1] += size as isize;
                    more[cell.right + 1] -= size as isize;
                }
            }
        }
        let (mut place, mut all, mut here) = (0, 0, 0);
        let (mut value, mut ended) = (begins[0][1], ends[0]);
        let mut named = places.clone();
        for c in 1..table.columns {
            here += more[c];
            let [text, below] = begins[c];
            if text && (ended || value && below) {
                place += 1;
                all += here as usize;
                (value, ended) = (false, false);
            }
            places[c] = place;
            value |= below;
            ended |= ends[c];
            if !text {
                named[c] = named[c - 1];
            }
        }
        for c in (1..table.columns).rev() {
            if places[c] == places[c - 1] {
                named[c - 1] = named[c];
            }
        }
        let name = |c: usize| names.and_then(|names| names.get(named[c]));
        let begin = |&c: &usize| c == 0 || places[c] > places[c - 1];
        let another = |c: usize| c == 0 || names.is_none() || name(c) != name(c - 1);
        let fresh = (0..table.columns).filter(begin).map(another).collect();
        let at = |column: usize| places[column.clamp(1, table.columns) - 1];
        let whole = |merge: &Merge| {
            at(merge.column) == 0 && at(merge.column + merge.colspan.max(1) - 1) == place
        };
        let titled = place > 0 && table.merges.iter().any(whole);
        Self {
            places,
            named,
            spread: all <= own && !even,
            headings,
            fresh,
            once,
            signs: !even,
            blank: if titled { "  |" } else { "" },
        }
    }

    /// Whether the texts that reach down take more in the rows below their first one than all texts of
    /// these rows do once. In a small table they cost little, and each row tells its labels.
    fn repeats(table: &Table, texts: &[&str], head: usize) -> bool {
        if table.merges.iter().all(|merge| merge.rowspan < 2) {
            return false;
        }
        let (mut own, mut again) = (0, 0);
        let mut rows = Rows::new(table);
        for (i, text) in texts.iter().enumerate() {
            let cells = rows.read(text);
            for cell in cells.iter().filter(|cell| i >= head && cell.filled()) {
                let size = cell.shown().len() + 3;
                match cell.row < i {
                    true if cell.long => {}
                    true => again += size,
                    false => own += size,
                }
            }
        }
        again > own.max(CHEAP)
    }

    /// Whether a cell is as wide as the table, which has several columns. One without any text at the
    /// left does not count.
    fn whole(&self, cell: &Cell) -> bool {
        let last = self.places.last().copied().unwrap_or(0);
        self.places[cell.column] == 0 && last > 0 && self.places[cell.right] == last
    }

    /// Whether a text that is alone in its row is about some of the columns: it is merged over several
    /// of them and not over all. Where a single cell stands is often an accident of the layout.
    fn told(&self, cell: &Cell) -> bool {
        let [from, to] = [cell.column, cell.right].map(|column| self.places[column]);
        self.signs && to > from && !self.whole(cell)
    }

    /// Whether a column has a place of its own.
    fn own(&self, column: usize) -> bool {
        column == 0 || self.places[column] > self.places[column - 1]
    }
}

/// The hierarchy in a numbered heading. A period is required so that
/// a year, an amount or a product code alone cannot promote a label.
fn heading_number(text: &str) -> Option<&str> {
    let (number, words) = text.split_once(char::is_whitespace)?;
    if !number.contains('.') || !words.contains(char::is_alphabetic) {
        return None;
    }
    let number = number.strip_suffix('.').unwrap_or(number);
    if number.len() >= LEVELS * 4 {
        return None;
    }
    for (i, part) in number.split('.').enumerate() {
        if i >= LEVELS
            || !(1..=3).contains(&part.len())
            || !part.bytes().all(|c| c.is_ascii_digit())
        {
            return None;
        }
    }
    Some(number)
}

/// Readers often discard leading spaces. Recover a group whose first
/// value is the subtotal of the following rows, but only if the very
/// same labels follow a different subtotal. Stop at the first mismatch.
struct Subtotals {
    first: usize,
    end: usize,
    period: usize,
    parent: Option<Cell<'static>>,
}

impl Subtotals {
    fn read(table: &Table, texts: &[&str], first: usize) -> Option<Self> {
        if first == 0
            || texts.len() < first + 6
            || !table.merges.is_empty()
            || !(2..=12).contains(&table.columns)
        {
            return None;
        }
        let texts = &texts[first..];
        let child = texts[1].split('|').nth(1)?.trim();
        if child.is_empty()
            || child.len() > 120
            || !texts.iter().skip(4).take(4).any(|line| {
                line.len() <= 1024
                    && line
                        .split('|')
                        .nth(1)
                        .is_some_and(|name| name.trim() == child)
            })
        {
            return None;
        }
        let group = |rows: &[&str]| {
            let mut grid = Rows::new(table);
            let mut entries = Vec::new();
            let mut balance = 0i64;
            for (i, text) in rows.iter().enumerate() {
                if text.len() > 1024 {
                    return None;
                }
                let cells = grid.read(text);
                let [name, amount, ..] = &cells[..] else {
                    return None;
                };
                if name.long
                    || Shown::of(name.words()) != Shown::Text
                    || entries.iter().any(|other| other == name.words())
                {
                    return None;
                }
                let amount = amount.words().trim().parse::<i64>().ok()?;
                balance = if i == 0 {
                    amount
                } else {
                    balance.checked_sub(amount)?
                };
                entries.push(name.words().to_owned());
            }
            (balance == 0).then_some(entries)
        };
        for period in 3..=6.min(texts.len() / 2) {
            let Some(template) = group(&texts[..period]) else {
                continue;
            };
            let mut previous = template[0].clone();
            let follows = |rows: &&[&str]| {
                let Some(labels) = group(rows) else {
                    return false;
                };
                if labels[1..] != template[1..] || labels[0] == previous {
                    return false;
                }
                previous = labels[0].clone();
                true
            };
            let count = texts[period..]
                .chunks_exact(period)
                .take_while(follows)
                .count();
            if count > 0 {
                return Some(Self {
                    first,
                    end: first + period * (count + 1),
                    period,
                    parent: None,
                });
            }
        }
        None
    }
}

struct Filler<'a> {
    doc: &'a Document,
    room: &'a Room<'a>,
    grid: Grid,
    /// Whether rows are written anew: those with merged cells, and those in groups of columns.
    anew: bool,
    /// Whether the first passage shows the rows up to the names as the document does.
    same: bool,
    /// The rows that name the columns, and one name for each column, if something names them.
    head: Range<usize>,
    names: Vec<String>,
    possible: Option<Line>,
    /// So many columns at the left tell the rows apart. Each group repeats them.
    labels: usize,
    /// The number of columns.
    width: usize,
    groups: Vec<Group>,
    /// Whether each passage has all groups, one below the other, with the same rows.
    stacked: bool,
    /// What stands above the table, and that with the titles in its own first rows.
    titles: [Line; 2],
    /// The same with the whole of a long caption, which the passage that cites it shows.
    whole: Option<[Line; 2]>,
    /// The blocks of the titles that a passage shows in full, until one has them.
    above: Vec<usize>,
    /// What names the rows to come: the last titles as wide as the table, which belong together
    /// where they follow each other, then the last row with nothing but a label, and the last row
    /// with a label at the left.
    over: Vec<String>,
    section: Option<Cell<'static>>,
    /// Explicitly numbered sections can have siblings at several levels.
    numbered: Vec<(Cell<'static>, bool)>,
    subtotals: Option<Subtotals>,
    opening: Option<Row<'a>>,
    /// A second label may begin a new series under the same outer one.
    subgroup: Option<Row<'a>>,
    paired: bool,
    forward: Option<bool>,
    /// Whether that row holds amounts beside its label, once somebody asks.
    record: OnceCell<bool>,
    /// So many titles as wide as the table end with the last row.
    run: usize,
    area: usize,
    /// How much text the table has, and how much the passages hold.
    read: usize,
    written: usize,
    done: Vec<(usize, Piece)>,
}

impl<'a> Filler<'a> {
    fn new(
        doc: &'a Document,
        at: usize,
        texts: &[&str],
        head: Range<usize>,
        room: &'a Room<'a>,
        style: Style,
        above: Above,
    ) -> Self {
        let table = &doc.tables[at];
        let rule = style.rule;
        let first = doc.blocks.get(table.start_block);
        let sheet = first.is_some_and(|block| matches!(block.source, Source::Sheet { .. }));
        // The names can stand in a table further up, or on the page before.
        let other = style.names.filter(|_| head.is_empty());
        let named = !head.is_empty() || other.is_some() || table.header_table.is_some();
        let names = named.then(|| other.unwrap_or(&table.headers));
        let grid = Grid::read(table, texts, head.end, names, sheet);
        let (mut own, mut whole) = (Vec::new(), true);
        let mut aligned = head.start >= 2;
        let mut tagged = Tagged::default();
        let mut rows = Rows::new(table).once(grid.once);
        for (i, text) in texts.iter().enumerate().take(head.end) {
            let cells = rows.read(text);
            if i < head.start {
                let (title, all) = title(&cells);
                // A text that reaches down is said once.
                let begins = cells.iter().any(|cell| cell.filled() && cell.row == i);
                aligned &= cells.first().is_some_and(Cell::filled);
                let form = doctwill_core::titles::form_line(
                    cells.iter().filter(|c| c.filled()).map(Cell::words),
                );
                own.extend(Some(title).filter(|title| begins && !form && !title.is_empty()));
                let mut filled = cells.iter().filter(|cell| cell.filled());
                whole &= all && !filled.any(|cell| grid.told(cell));
            }
            tagged.read(&cells);
        }
        if aligned
            && whole
            && table.merges.is_empty()
            && own.len() == head.start
            && doctwill_core::titles::blank_fields(own.iter().map(String::as_str))
        {
            own.clear();
            whole = false;
        }
        use doctwill_core::Format;
        let possible = if !named
            && (2..=8).contains(&table.columns)
            && matches!(
                doc.metadata.format,
                Format::Doc | Format::Docx | Format::Rtf | Format::Odt | Format::Html | Format::Eml
            )
            && table.rows >= 3
            && table.merges.is_empty()
            && room.size >= LEAST
            && texts.iter().take(3).all(|text| text.len() <= 1024)
        {
            let mut preview = Rows::new(table);
            let rows = texts
                .iter()
                .take(3)
                .map(|text| preview.read(text).into_iter().map(|cell| cell.text));
            doctwill_core::titles::possible_columns(rows)
                .map(|text| room.line(text.clone(), text))
                .filter(|line| line.size <= room.size / 4)
        } else {
            None
        };
        let mut filler = Self {
            doc,
            room,
            grid,
            anew: !table.merges.is_empty(),
            same: false,
            head: head.clone(),
            names: Vec::new(),
            possible,
            labels: 0,
            width: table.columns,
            groups: Vec::new(),
            stacked: false,
            titles: Default::default(),
            whole: None,
            above: Vec::new(),
            over: Vec::new(),
            section: None,
            numbered: Vec::new(),
            subtotals: if matches!(
                doc.metadata.format,
                Format::Doc
                    | Format::Docx
                    | Format::Rtf
                    | Format::Html
                    | Format::Eml
                    | Format::Odt
                    | Format::Xls
                    | Format::Ods
            ) {
                Subtotals::read(table, texts, head.end)
            } else {
                None
            },
            opening: None,
            subgroup: None,
            paired: false,
            forward: None,
            record: OnceCell::new(),
            run: 0,
            area: 0,
            read: 0,
            written: 0,
            done: Vec::new(),
        };
        let all = 0..table.columns;
        let mut groups = vec![all];
        if let Some(names) = names.filter(|_| !head.is_empty() || room.size >= LEAST) {
            let names = (0..names.len()).map(|c| {
                let of_place = filler.grid.named.get(c).copied();
                let c = of_place.filter(|&c| c < names.len()).unwrap_or(c);
                shorten_name(&tagged.name(c, &names[c]), LABEL)
            });
            filler.names = names.collect();
            filler.names.resize(table.columns, String::new());
            let line = filler.header(&groups[0], rule);
            let below = &texts[head.end..];
            if !filler.stands_in_one(table, below, &line, style.unit) {
                let sample = Sample::read(&filler.grid, rows, below, head.end);
                groups = filler.arrange(&sample, &line, rule, style.unit);
            }
            if groups.len() > 1 && doc.metadata.fields.contains_key("ragged_rows") {
                // A short record need not visit column groups that
                // only the widest row has. Keep the header once, in
                // its original position, and continue with whole rows.
                groups.truncate(1);
                groups[0] = 0..table.columns;
                filler.stacked = false;
                filler.head = 0..0;
                filler.labels = 0;
                filler.names.clear();
                own.clear();
                whole = false;
            }
            filler.anew |= groups.len() > 1;
            let size: usize = texts[..head.end].iter().map(|text| room.of(text)).sum();
            // A line below the first row makes it the header of a Markdown table.
            let kept = !rule || filler.head == (0..1);
            filler.same = !filler.head.is_empty() && !filler.anew && kept && size <= room.size / 2;
        }
        if room.size >= LEAST {
            let Above {
                mut titles,
                caption,
                mut blocks,
                sheet,
            } = above;
            let own_titles = own.len();
            titles.append(&mut own);
            // The other titles are nearer to the rows than that of the sheet.
            let lead = Some(style.lead).filter(|lead| !lead.is_empty());
            let lead = lead.filter(|lead| room.of(lead) <= room.size / 4);
            titles.splice(..0, lead.map(str::to_owned));
            if !sheet.is_empty() && filler.path(&titles, style.lines).0 < titles.len() {
                let first = usize::from(lead.is_some());
                titles.drain(sheet.start + first..sheet.end + first);
            }
            let outer = titles.len() - own_titles;
            let lines = |titles: &[String]| {
                let (above, first) = filler.path(&titles[..outer], style.lines);
                let (count, all) = filler.path(titles, style.lines);
                ([first, all], above == outer, count == titles.len())
            };
            let (repeated, mut fit, mut all_fit) = lines(&titles);
            let mut first = None;
            if let Some(caption) = caption {
                titles[outer - 1] = caption;
                let shown;
                (shown, fit, all_fit) = lines(&titles);
                first = fit.then_some(shown);
            }
            if !fit {
                blocks.clear();
            }
            if whole && all_fit && !filler.same {
                blocks.extend(table.start_block..table.start_block + head.start);
            }
            (filler.titles, filler.whole, filler.above) = (repeated, first, blocks);
        }
        let group = |columns: Range<usize>| Group {
            names: filler.header(&columns, rule),
            columns,
            header: Vec::new(),
            open: None,
        };
        filler.groups = groups.into_iter().map(group).collect();
        filler
    }

    /// A line that is a row of Markdown. A passage gives its cells as the file has them.
    fn line(&self, text: &str, index: String) -> Line {
        let text = self.doc.plain_rows(text).into_owned();
        self.room.line(text, index)
    }

    /// As many titles as fit into a quarter of a passage, the outermost first.
    fn path(&self, titles: &[String], lines: bool) -> (usize, Line) {
        let mut best = (0, Line::default());
        let between = if lines { "\n" } else { " › " };
        let index: Vec<_> = titles.iter().map(|title| index::line(title)).collect();
        for count in 1..=titles.len() {
            let text = titles[..count].join(between);
            let line = self.room.line(text, index[..count].join(between));
            if line.size > self.room.size / 4 {
                break;
            }
            best = (count, line);
        }
        best
    }

    /// The names of the labels and of a group of columns.
    fn header(&self, columns: &Range<usize>, rule: bool) -> Line {
        if self.names.is_empty() {
            return Line::default();
        }
        let own = (0..self.labels).chain(columns.start.max(self.labels)..columns.end);
        let own = own.filter(|&c| self.grid.own(c));
        let mut names: Vec<_> = own.map(|c| self.names[c].as_str()).collect();
        let text = match rule {
            true => {
                let rule = " --- |".repeat(names.len());
                let names: Vec<_> = names.iter().map(|name| index::escape(name)).collect();
                let text = format!("| {} |\n|{rule}", names.join(" | "));
                self.doc.plain_rows(&text).into_owned()
            }
            false => names.join(" | "),
        };
        // A name over several columns stands in each of them.
        names.dedup();
        self.room.line(text, index::labels(names))
    }

    /// Whether `arrange` puts all columns into one group for certain, whatever the rows below the names
    /// hold. `line` has the names, and `arrange` takes other texts to measure like it. The rows count here
    /// with all their marks, which is more than `arrange` counts of them: at least four for each row.
    fn stands_in_one(&self, table: &Table, rows: &[&str], line: &Line, unit: usize) -> bool {
        // A text that reaches over other cells can count more than once.
        if rows.len() > SAMPLE || !table.merges.is_empty() {
            return false;
        }
        let bytes: usize = rows.iter().map(|text| text.len() + 5).sum();
        let scale = line.text.chars().count().max(1);
        let size = |chars: usize| chars.saturating_mul(line.size).div_ceil(scale);
        let names = self.names.iter().map(|name| name.chars().count() + 12);
        let most = self.room.size;
        size(names.sum::<usize>() + bytes) <= most / 2
            && (!(1..most).contains(&unit) || line.size + size(bytes) + rows.len() <= unit)
    }

    /// Which columns stand together: all of them if their names take at most half of a passage
    /// and leave room for a usual row, and the same in a search unit, where passages are cut into
    /// such. Long texts make no row wide, since its cells can follow each other.
    fn arrange(
        &mut self,
        sample: &Sample,
        line: &Line,
        rule: bool,
        unit: usize,
    ) -> Vec<Range<usize>> {
        let all = 0..sample.columns.len();
        let border = if rule { 9 } else { 3 };
        let scale = (line.size, line.text.chars().count().max(1));
        let own = |c: usize| self.grid.own(c);
        let cell = |c: usize| match own(c) {
            true => sample.columns[c].chars / sample.keys.len().max(1) + 3,
            false => 0,
        };
        let widths = |names: Vec<[usize; 2]>| Widths {
            names: &self.names,
            own: all.clone().map(own).collect(),
            name: names,
            cell: all.clone().map(cell).collect(),
            scale,
        };
        let most = self.room.size;
        if (1..most).contains(&unit) {
            // A unit writes a name without the words that the one before it starts with.
            let names: Vec<_> = self.names.iter().map(String::as_str).collect();
            let short = brief_names(&names, false);
            let chars = |c: usize, name: &str| match own(c) {
                true => name.chars().count().min(NAME) + border,
                false => 0,
            };
            let name = |c: usize| [chars(c, names[c]), chars(c, &short[c])];
            let widths = widths(all.clone().map(name).collect());
            let labels = widths.labels(sample, unit);
            // With few words a passage is one unit, which gives all of it.
            let row = widths.size(widths.of(all.clone()).1);
            let rows = (most.saturating_sub(line.size) / row.max(1)).min(sample.rows);
            let words = widths.size(sample.words.div_ceil(sample.keys.len().max(1)));
            let groups = match line.size + words * rows > unit {
                true => widths.groups(labels, unit),
                false => Vec::new(),
            };
            let values = (labels..all.end).filter(|&c| own(c)).count();
            if groups.len() > 1 && (values >= groups.len() * VALUES || sample.apart(0..labels)) {
                let (names, cells) = widths.of(0..labels);
                let repeated = widths.size(names + cells) * (groups.len() - 1);
                // One below the other, if that leaves room for more than one row.
                self.stacked = line.size + row + repeated <= most / 2;
                self.labels = labels;
                return groups;
            }
        }
        let name = |c: usize| match own(c) {
            true => [self.names[c].chars().count() + border; 2],
            false => [0; 2],
        };
        let widths = widths(all.clone().map(name).collect());
        let labels = widths.labels(sample, most);
        let groups = widths.groups(labels, most);
        self.labels = labels;
        groups
    }

    /// One of the first rows, up to the names of the columns.
    fn head(&mut self, row: &Row) {
        let names = self.head.contains(&row.number);
        let inside = |cell: &Cell| {
            let text = index::plain(cell.words());
            let mut names = self.names[cell.column..=cell.right].iter();
            names.any(|name| name.contains(text.trim()))
        };
        let inside = names && row.filled().all(inside);
        if self.same {
            let index = match names {
                false => self.index(row.filled()),
                true if row.number == self.head.start => self.groups[0].names.index.clone(),
                true => String::new(),
            };
            let line = self.line(row.text, index);
            return self.put(row.block, &line, names, names, inside);
        }
        if row.filled().next().is_none() {
            // An empty row says nothing above the names either.
            if let Some(open) = &mut self.groups[0].open {
                open.blocks.push(row.block);
            }
            return;
        }
        if inside {
            // Each group shows the names above its first row.
            for group in &mut self.groups {
                group.header.push(row.block);
            }
        } else if !self.above.contains(&row.block) {
            // Where a name is too long to be repeated, its row stands for itself above the first
            // rows. The words to search for have no signs.
            let whole = names && self.head.len() == 1 && self.groups.len() == 1;
            let cells: Vec<_> = row.filled().collect();
            let mut text = match cells[..] {
                [cell] if !names && !self.grid.told(cell) => cell.prose(),
                _ => {
                    let row = self.markdown(row.number, &cells, &(0..self.width), self.grid.signs);
                    self.doc.plain_rows(&row).into_owned()
                }
            };
            let mut index = self.index(row.filled().filter(|cell| whole || !row.below(cell)));
            if names {
                let cells: Vec<_> = cells
                    .iter()
                    .map(|cell| index::plain(cell.words()))
                    .collect();
                index = index::labels(cells.iter().map(String::as_str));
            }
            if whole && let Some((_, rule)) = self.groups[0].names.text.split_once('\n') {
                text = text + "\n" + rule;
            }
            self.put(row.block, &self.room.line(text, index), names, whole, false);
        }
    }

    /// Adds one of the first rows. `names` is true for a row that names columns, `whole` if no other
    /// line has to do that in this passage, and `again` if each passage says all of it again.
    fn put(&mut self, block: usize, line: &Line, names: bool, whole: bool, again: bool) {
        let limit = self.room.size + 1;
        if line.size > limit {
            self.finish(0);
            return self.cut(0, block, &line.text, usize::from(names));
        }
        let full = |open: &Open| open.size + line.size > limit;
        if self.groups[0].open.as_ref().is_some_and(full) {
            self.finish(0);
        }
        let mut open = match self.groups[0].open.take() {
            Some(open) => open,
            None => {
                let open = self.titled(usize::from(names), line.size);
                let titles = Some(open.blocks.len());
                Open { titles, ..open }
            }
        };
        open.titles = open.titles.filter(|_| again);
        open.add(line);
        open.blocks.push(block);
        open.columns.clear();
        open.columns.push(0..self.width);
        open.named |= whole;
        self.groups[0].open = Some(open);
    }

    /// A new passage below the titles, if they leave room for `size`.
    fn titled(&mut self, own: usize, size: usize) -> Open {
        let mut open = Open::default();
        let limit = self.room.size + 1;
        if !self.above.is_empty() {
            let title = &self.whole.as_ref().unwrap_or(&self.titles)[own];
            if title.size + size <= limit {
                open.add(title);
                open.blocks.append(&mut self.above);
                return open;
            }
            self.alone(own);
        }
        let title = &self.titles[own];
        if title.size + size <= limit {
            open.add(title);
        }
        open
    }

    /// Gives the titles a passage of their own if none has shown them yet.
    fn alone(&mut self, own: usize) {
        let blocks = mem::take(&mut self.above);
        let Line { text, index, .. } = &self.whole.as_ref().unwrap_or(&self.titles)[own];
        if !blocks.is_empty() && !text.is_empty() {
            self.written += text.len();
            let piece = Piece {
                text: text.clone(),
                index: index.clone(),
                blocks,
                columns: None,
                area: 0,
                above: None,
            };
            self.done.push((0, piece));
        }
    }

    /// A row below the names.
    fn row(&mut self, row: Row<'a>) {
        let limit = self.room.size + 1;
        let section = self.section(&row);
        if !row.filled().any(|cell| cell.row == row.number) {
            // It only goes on with cells from above.
            if let Some(open) = &mut self.groups[0].open {
                open.blocks.push(row.block);
            }
            return;
        }
        self.read += row.text.len();
        let most = self.read.saturating_mul(4).saturating_add(MOST);
        let repeats = self.grid.spread
            || self.grid.signs
            || !self.names.is_empty()
            || self.possible.is_some();
        if self.written > most && repeats {
            self.repeat_nothing();
        }
        let number = section
            .as_ref()
            .and_then(|(cell, _)| heading_number(cell.words()));
        if let Some((_, title)) = section.as_ref() {
            self.numbered.retain(|(parent, full)| {
                if let Some(number) = number {
                    heading_number(parent.words())
                        .and_then(|prefix| number.strip_prefix(prefix))
                        .is_some_and(|rest| rest.starts_with('.'))
                } else {
                    *full && !title
                }
            });
            if number.is_some() {
                self.section = None;
                if *title {
                    self.over.clear();
                }
            }
        }
        if let Some(totals) = &mut self.subtotals {
            if row.number < totals.first || row.number >= totals.end {
                self.subtotals = None;
            } else if (row.number - totals.first).is_multiple_of(totals.period) {
                totals.parent = row
                    .cells
                    .first()
                    .map(|cell| cell.with(cell.words().to_owned()));
            }
        }
        let labels: Vec<_> = row.over(&(0..self.labels)).collect();
        let brief = match self.groups.len() {
            1 => Vec::new(),
            _ => row.brief(&labels),
        };
        let labelled = |cell: &&Cell| cell.filled() && cell.row == row.number;
        let level = match &section {
            Some((_, true)) => Some(Level::Title),
            Some((_, false)) => Some(Level::Section),
            None => (row.cells.first().is_some_and(|cell| labelled(&cell)) || self.asks(&row))
                .then_some(Level::Row),
        };
        let mut more = None;
        let mut parts = Vec::with_capacity(self.groups.len());
        for (g, group) in self.groups.iter().enumerate() {
            let own = row.over(&group.columns);
            let mut cells: Vec<_> = own.filter(|cell| cell.column >= self.labels).collect();
            // A row has its place in each group where it has a value.
            if g > 0 && cells.is_empty() && !(group.open.is_some() && section.is_some()) {
                continue;
            }
            // Without a cell of its own it says again what the row above it says.
            let mut all = labels.iter().chain(&cells);
            if !brief.is_empty() && !self.stacked && !all.any(|cell| cell.row == row.number) {
                continue;
            }
            match g {
                0 => drop(cells.splice(..0, labels.iter().copied())),
                _ => drop(cells.splice(..0, &brief)),
            }
            if cells.is_empty() {
                continue;
            }
            let (text, size) = self.shown(g, &row, &cells);
            parts.push((g, cells, text, size));
        }
        if self.stacked {
            // The row stands in one passage with all that it holds.
            let more = |(g, .., size): &(usize, _, _, usize)| self.groups[*g].missing() + size;
            if self.held() + parts.iter().map(more).sum::<usize>() > limit {
                self.close();
            }
        }
        for (g, cells, text, size) in parts {
            let here = cells.iter().copied().filter(|cell| cell.row == row.number);
            let index = self.index(here);
            let held = match self.stacked {
                true => self.held(),
                false => self.groups[g].open.as_ref().map_or(0, |open| open.size),
            };
            let group = &mut self.groups[g];
            let fits = held + group.missing() + size <= limit;
            if fits && let Some(open) = &mut group.open {
                if !open.named {
                    open.blocks.append(&mut group.header);
                    open.add(&group.names);
                    open.named = true;
                }
                open.row(level, &text, &index, size);
                open.blocks.push(row.block);
                continue;
            }
            let mut moved = None;
            if !fits {
                moved = self.moved(&row, size);
                self.take_back(g);
                self.finish(g);
            }
            let names = self.titled_size(g);
            let first = row.first(&cells);
            let first: Vec<_> = first.iter().collect();
            if names + size > limit {
                self.spread(g, row.block, &first, &text);
                continue;
            }
            let mut open = match moved {
                Some((outer, rows)) => {
                    let start = rows.blocks.first().copied().unwrap_or(row.block);
                    let before = row.number.saturating_sub(row.block.saturating_sub(start));
                    let mut open = self.begin(g, self.over(g, outer, before), rows.size + size);
                    let above = (self.opening.iter())
                        .flat_map(|row| row.filled().filter(|cell| cell.row < row.number));
                    open.push("", &self.index(above), 0);
                    open.row(Some(outer), &rows.text, &rows.index, rows.size);
                    open.blocks.extend(rows.blocks);
                    open.row(level, &text, &index, size);
                    open
                }
                None => {
                    let again = cells.iter().any(|cell| row.below(cell));
                    let again = again.then(|| self.shown(g, &row, &first));
                    let again = again.filter(|(_, size)| names + size <= limit);
                    let told = again.is_some();
                    let (text, size) = again.unwrap_or((text, size));
                    let more = *more.get_or_insert_with(|| self.goes_on(&row));
                    let mut open = self.begin(g, self.names_of(g, &row, more), size);
                    let above = (cells.iter().zip(first))
                        .filter(|(cell, _)| cell.row < row.number && (told || !row.below(cell)));
                    open.push("", &self.index(above.map(|(_, first)| first)), 0);
                    open.row(level, &text, &index, size);
                    open
                }
            };
            open.blocks.push(row.block);
            self.groups[g].open = Some(open);
        }
        let run = mem::take(&mut self.run);
        let changed = level.is_none() && self.paired && self.pair_row(&row, 1);
        if level.is_some() {
            self.subgroup = None;
            self.paired = self.pair_row(&row, 0);
            self.forward = None;
        } else if changed {
            self.forward = None;
        } else {
            self.forward = self.pair_continues(&row);
            self.paired = self.forward.is_some();
            if !self.paired {
                self.subgroup = None;
            }
        }
        let numbered = number.is_some();
        match section {
            Some(pair) if numbered => {
                self.numbered.push(pair);
                self.opening = None;
            }
            Some((cell, true)) => {
                if !(1..LEVELS).contains(&run) {
                    self.over.clear();
                }
                self.over.push(cell.text.into_owned());
                self.run = run + 1;
                (self.section, self.opening) = (None, None);
            }
            Some((cell, false)) => (self.section, self.opening) = (Some(cell), None),
            None if changed => self.subgroup = Some(row),
            None if level.is_some() => (self.opening, self.record) = (Some(row), OnceCell::new()),
            None => {}
        }
    }

    /// Drops an open passage that shows no row, but only the titles and the names, which the next one
    /// says again above its first row.
    fn take_back(&mut self, g: usize) {
        let open = &mut self.groups[g].open;
        let Some(titles) = open
            .as_ref()
            .and_then(|open| open.titles.filter(|_| open.rows == 0))
        else {
            return;
        };
        let mut above = open.take().unwrap_or_default().blocks;
        self.groups[g].header = above.split_off(titles);
        self.above = above;
    }

    /// The size of the titles and the names above the first row of a passage.
    fn titled_size(&self, g: usize) -> usize {
        let below = self.stacked && self.groups.iter().any(|group| group.open.is_some());
        self.groups[g].names.size + if below { 0 } else { self.titles[1].size }
    }

    /// The rows at the end of the open passage that go with this row, which has no room there, and the
    /// outermost of them. The next passage begins with them, so that no cut parts a question from its
    /// answers or a title from its rows. They are a small part of a passage: both are well filled. Below
    /// a long text from above none of them moves: the first row of a passage says how that begins.
    fn moved(&mut self, row: &Row, size: usize) -> Option<(Level, Open)> {
        let long = |row: &Row| row.filled().any(|cell| row.below(cell));
        if self.groups.len() > 1 || self.opening.as_ref().is_some_and(long) {
            return None;
        }
        let more = self.goes_on(row);
        let group = &mut self.groups[0];
        let open = group.open.as_mut()?;
        let mark = open
            .mark
            .filter(|mark| mark.rows > 0 && (mark.titles || more))?;
        let moved = open.size - mark.size;
        let above = self.titles[1].size + group.names.size;
        let fits = above + moved + size <= self.room.size + 1;
        (fits && moved <= self.room.size / 4).then(|| (mark.level, open.split(mark)))
    }

    /// Each leading label must be a short, separate text. A key and a
    /// value must follow it in the same physical positions on every row.
    fn pair_row(&self, row: &Row, first: usize) -> bool {
        self.names.len() >= 4
            && row.cells.len() >= 4
            && self.groups.len() == 1
            && row.cells[..first].iter().all(|cell| !cell.filled())
            && row.cells[first..2]
                .iter()
                .enumerate()
                .all(|(offset, cell)| {
                    cell.row == row.number
                        && cell.column == first + offset
                        && cell.right == cell.column
                        && cell.bottom == row.number
                        && !cell.long
                        && Shown::of(cell.words()) == Shown::Text
                })
            && row.cells[2].column == 2
            && row.cells[2].row == row.number
            && row.cells[2].filled()
            && row.cells[3..].iter().any(Cell::filled)
    }

    fn pair_continues(&self, row: &Row) -> Option<bool> {
        if !self.paired || !self.pair_row(row, 2) {
            return None;
        }
        let opening = self.subgroup.as_ref().or(self.opening.as_ref())?;
        doctwill_core::titles::series_step(
            opening.cells[2].words(),
            row.cells[2].words(),
            row.number.saturating_sub(opening.number),
            self.forward,
        )
    }

    /// Whether a row goes on with the last one that has a label at the left. A row of amounts without a
    /// label is a sum, and not one that belongs to the last label.
    fn goes_on(&self, row: &Row) -> bool {
        let words = |cell: &Cell| Shown::of(cell.words()) == Shown::Text;
        match row.cells.first() {
            Some(cell) if cell.filled() => cell.row < row.number && self.apart(row),
            Some(_) => self.opening.is_some() && row.filled().any(words),
            None => false,
        }
    }

    /// Whether a row below a label that reaches down is one more with others below it, as the second
    /// question of a topic is: it has a cell over several columns, and is no answer itself.
    fn asks(&self, row: &Row) -> bool {
        let down = |cell: &Cell| cell.filled() && cell.row < row.number;
        let own = |cell: &&Cell| cell.row == row.number;
        row.cells.first().is_some_and(down)
            && row
                .filled()
                .filter(own)
                .any(|cell| cell.right > cell.column)
            && !self.apart(row)
    }

    /// Whether the row that this one goes on with says more than its label does, as a question says
    /// above its answers: at least half of the values here stand where none begins there. A row with
    /// amounts is a record like the ones below it, unless these share no column with it, as the parts
    /// of a whole. A label that reaches down to this row stands in it, so there a value has to stand
    /// below a cell over several columns.
    fn apart(&self, row: &Row) -> bool {
        let down = row.cells.first().is_some_and(Cell::filled);
        // Both rows go from left to right, and no cell of a row covers another one.
        let mut above = self.opening.iter().flat_map(Row::filled).peekable();
        let mut last = None;
        let (mut own, mut new, mut below) = (0_usize, 0, !down);
        for cell in row.filled().filter(|cell| cell.row == row.number) {
            while let Some(next) = above.next_if(|above| above.column <= cell.column) {
                last = Some(next);
            }
            own += 1;
            if last.is_none_or(|above| above.column < cell.column) {
                new += 1;
                below |= last.is_some_and(|above| cell.column <= above.right);
            }
        }
        let amount = |cell: &Cell| Shown::of(cell.words()) == Shown::Number;
        let record = || {
            let mut beside = self.opening.iter().flat_map(|row| row.filled().skip(1));
            beside.any(amount)
        };
        let enough = new == own || new >= own.div_ceil(2) && !self.record.get_or_init(record);
        below && new > 0 && enough
    }

    /// A row as a group of columns shows some of its cells, and its size. The signs of merged cells
    /// alone do not make it too long for a passage.
    fn shown<'t>(&self, g: usize, row: &Row<'t>, cells: &[&Cell]) -> (Cow<'t, str>, usize) {
        if !self.anew {
            // The first row of a table has the line below it that makes it the header of a Markdown
            // table. Below the names of an earlier part it would stand between two rows.
            let named = !self.names.is_empty();
            let first = row.text.split_once("\n| --- |").filter(|_| named);
            let text = self.doc.plain_rows(first.map_or(row.text, |(row, _)| row));
            let size = self.room.of(&text);
            return (text, size);
        }
        let group = &self.groups[g];
        let line = |signs: bool| {
            let line = self.markdown(row.number, cells, &group.columns, signs);
            let text = self.doc.plain_rows(&line).into_owned();
            let size = self.room.of(&text);
            (text.into(), size)
        };
        let shown = line(self.grid.signs);
        match self.grid.signs && group.names.size + shown.1 > self.room.size + 1 {
            true => line(false),
            false => shown,
        }
    }

    /// A Markdown row with the cells of one group. What a cell over several columns holds stands in
    /// each of them. Where it is not repeated, as a long text or one that is alone in its row, `←`
    /// says that the cell at the left reaches here, and `↑` that the one above does:
    /// `| Checked by Berg | ← | ← |`. A title as wide as the table has nothing beside it, `| North |`,
    /// and the label of a row without values an empty cell, `| Pump |  |`.
    fn markdown(&self, row: usize, cells: &[&Cell], columns: &Range<usize>, signs: bool) -> String {
        let places = &self.grid.places;
        let first = columns.start.max(self.labels);
        let labels = match self.labels {
            0 => 0,
            count => places[count - 1] + 1,
        };
        let place = |column: usize| match column < self.labels {
            true => places[column],
            false => labels + places[column].saturating_sub(places[first]),
        };
        let fresh = |at: usize| match at < labels {
            true => self.grid.fresh[at],
            false => self.grid.fresh[at - labels + places[first]],
        };
        let mut out = String::new();
        let mut next = 0;
        let alone = cells.len() == 1;
        let title = alone && self.grid.whole(cells[0]);
        for cell in cells {
            let below = cell.row < row && cell.long;
            if below && !signs {
                continue;
            }
            let from = place(cell.column);
            let again = self.grid.spread && !alone && !cell.long && self.grid.headings.has(cell);
            let last = match again || signs && !title {
                // The columns between the labels and this group are not here.
                true if cell.right < first => place(cell.right.min(self.labels - 1)),
                true => place(cell.right.min(columns.end - 1)),
                false => from,
            };
            out.push_str(&"|  ".repeat(from.saturating_sub(next)));
            let amount = cell.right > cell.column && Shown::of(cell.words()) == Shown::Number;
            // A group can begin inside a cell.
            let begins = cell.column < self.labels || cell.column >= first;
            for at in from..=last {
                out.push_str("| ");
                match below {
                    true => out.push(ABOVE),
                    false if at > from && !(again && fresh(at)) => out.push(SAME),
                    false => {
                        if amount && !(begins && at == from) {
                            out.push(SAME);
                        }
                        let shown = cell.shown();
                        match at > from {
                            true => out.push_str(&marks::unlinked(shown)),
                            false => out.push_str(shown),
                        }
                    }
                }
                out.push(' ');
            }
            next = last + 1;
        }
        out.push('|');
        if alone && !title && next == 1 {
            out.push_str(self.grid.blank);
        }
        out
    }

    /// The cell of a row that holds nothing else, a label for the rows below it, and whether it is a
    /// title as wide as the table. Only a title can be a year, and names rows whose columns have no
    /// names. A label that reaches down names no rows but its own.
    fn section(&self, row: &Row) -> Option<(Cell<'static>, bool)> {
        let mut filled = row.filled();
        let (Some(cell), None) = (filled.next(), filled.next()) else {
            return None;
        };
        let title = self.grid.whole(cell);
        let label = self.names.len() > 1 && (cell.column == 0 || cell.right > cell.column);
        let names = match Shown::of(cell.words()) {
            Shown::Text => title || label && cell.bottom == cell.row,
            Shown::Year | Shown::Date => title,
            _ => false,
        };
        let own = cell.row == row.number && !cell.long;
        (own && names).then(|| (cell.with(cell.words().to_owned()), title))
    }

    /// A label, or the title of some rows, as the passages after the first one repeat it.
    fn label(&self, text: &str, line: &str) -> Line {
        let mut index = String::new();
        index::field(&mut index, text, true);
        self.line(line, index)
    }

    /// The titles and the label that stand above a row of this level.
    fn over(&self, g: usize, level: Level, before: usize) -> Vec<Line> {
        let over = self.over.iter().filter(|_| level > Level::Title);
        let section = self.section.iter().filter(|_| level > Level::Section);
        let mut labels: Vec<_> = over
            .map(|text| self.label(text, &format!("| {text} |")))
            .collect();
        for (cell, title) in self.numbered.iter().filter(|(cell, _)| cell.row < before) {
            labels.push(if *title {
                self.label(cell.words(), &format!("| {} |", cell.words()))
            } else {
                self.again(g, cell)
            });
        }
        labels.extend(section.map(|cell| self.again(g, cell)));
        if let Some(parent) = self
            .subtotals
            .as_ref()
            .and_then(|totals| totals.parent.as_ref())
            && parent.row < before
        {
            labels.push(self.again(g, parent));
        }
        labels
    }

    /// A label in its shortest form. One at the left says which rows these are, and one sign tells it
    /// from a title. One further right names the same columns as in its own row, if this group shows
    /// them.
    fn again(&self, g: usize, cell: &Cell) -> Line {
        let columns = &self.groups[g].columns;
        let here = cell.column < columns.end && cell.right >= columns.start;
        let [from, to] = [cell.column, cell.right].map(|column| self.grid.places[column]);
        let merged = self.grid.signs && to > from && !self.grid.whole(cell);
        let line = match merged {
            _ if cell.column > 0 && (cell.column < self.labels || here) => {
                self.markdown(cell.row, &[cell], columns, self.grid.signs)
            }
            true => format!("| {} | {SAME} |", cell.text),
            false => format!("| {} |{}", cell.text, self.grid.blank),
        };
        self.label(&cell.text, &line)
    }

    /// The row that this one goes on with, with each cell once and in its place. One sign says that the
    /// last one is merged over several columns.
    fn opened(&self, opening: &Row) -> Line {
        let cells: Vec<_> = opening.filled().collect();
        let cells = opening.first(&cells);
        let (mut text, mut next) = (String::new(), 0);
        for (n, cell) in cells.iter().enumerate() {
            let [from, to] = [cell.column, cell.right].map(|column| self.grid.places[column]);
            text += &"|  ".repeat(from.saturating_sub(next));
            text += &format!("| {} ", cell.words());
            next = from + 1;
            if self.grid.signs && to > from {
                let to = if n + 1 < cells.len() { to } else { next };
                text += &format!("| {SAME} ").repeat(to - from);
                next = to + 1;
            }
        }
        self.line(&(text + "|"), self.index(cells.iter()))
    }

    /// What names a row that a passage begins with, the outermost first: the titles and the label above
    /// it, and what it goes on with, if there is `more` of that.
    fn names_of(&self, g: usize, row: &Row, more: bool) -> Vec<Line> {
        let mut labels = match self.section(row) {
            // A title below other rows begins a group of its own.
            Some((_, true)) if !(1..LEVELS).contains(&self.run) && self.numbered.is_empty() => {
                return Vec::new();
            }
            Some(_) => return self.over(g, Level::Section, row.number),
            None => self.over(g, Level::Row, row.number),
        };
        if self.pair_continues(row).is_some()
            && let Some(opening) = &self.opening
        {
            let a = &opening.cells[0];
            let b = &self.subgroup.as_ref().unwrap_or(opening).cells[1];
            let text = self.markdown(
                row.number,
                &[&a.with(a.words()), &b.with(b.words())],
                &self.groups[g].columns,
                self.grid.signs,
            );
            let label = self.label(&format!("{} {}", a.words(), b.words()), &text);
            if label.size <= self.room.size / 4 {
                labels.push(label);
                return labels;
            }
        }
        let Some(opening) = self.opening.as_ref().filter(|_| more) else {
            return labels;
        };
        // One group shows all of the row above.
        let whole = (self.groups.len() == 1 && self.apart(row)).then(|| self.opened(opening));
        let down = row.cells.first().is_some_and(Cell::filled);
        let label = (opening.cells.first()).filter(|cell| !cell.long && !down);
        labels.extend(
            whole
                .filter(|line| line.size <= self.room.size / 4)
                .or_else(|| label.map(|cell| self.again(g, cell))),
        );
        labels
    }

    /// A new passage for rows of this size, with the names of the columns and the labels above the rows.
    fn begin(&mut self, g: usize, mut labels: Vec<Line>, row_size: usize) -> Open {
        let mut open = match self.stacked && self.groups.iter().any(|group| group.open.is_some()) {
            // The title stands above the first group, and an empty line above every other one.
            true => Open {
                size: 1,
                ..Open::default()
            },
            false => self.titled(1, self.groups[g].names.size + row_size),
        };
        open.columns = self.columns(g);
        let group = &mut self.groups[g];
        open.blocks.append(&mut group.header);
        open.add(&group.names);
        open.named = true;
        // The nearest one counts most, and all of them leave half of the passage to the rows.
        let size = |labels: &[Line]| labels.iter().map(|line| line.size).sum::<usize>();
        let held = if self.stacked { self.held() } else { 0 };
        while !labels.is_empty()
            && (held + open.size + size(&labels) + row_size > self.room.size + 1
                || labels.len() > 1 && size(&labels) > self.room.size / 2)
        {
            labels.remove(0);
        }
        if !self.done.is_empty()
            && !self.stacked
            && let Some(hint) = &self.possible
            && open.size + size(&labels) + hint.size + row_size <= self.room.size + 1
        {
            open.add(hint);
        }
        labels.iter().for_each(|line| open.add(line));
        open
    }

    /// Shows a row that is too long for one passage cell by cell, each after the name of its
    /// column and all below the labels of the row.
    fn spread(&mut self, g: usize, block: usize, cells: &[&Cell], text: &str) {
        if self.names.is_empty() {
            return self.cut(g, block, text, 1);
        }
        let quarter = self.room.size / 4;
        if self.whole.is_some() {
            self.alone(1);
        }
        let mut above = Open::default();
        above.add(&self.titles[1]);
        above.columns.push(0..self.labels);
        let mut fields = Vec::new();
        for (n, cell) in cells.iter().enumerate() {
            let name = match shorten_name(&self.names[cell.column], quarter) {
                name if name.is_empty() => name,
                name => name + ": ",
            };
            let text = index::plain(cell.shown());
            let words = index::plain(cell.words());
            let amount = is_amount(&words, cell.column == 0);
            let line = format!("{name}{text}");
            let size = self.room.of(&line);
            let label = cell.column < self.labels || n == 0;
            let columns = cell.column..cell.right + 1;
            if label && short(&words) && above.size + size <= self.room.size / 2 {
                above.push(&line, if amount { "" } else { &line }, size);
                above.columns.push(columns);
            } else {
                fields.push((name, cell.prose(), amount, columns));
            }
        }
        let limit = self.room.size + 1;
        let mut blocks = mem::take(&mut self.above);
        // The names of empty cells are still missing.
        let shown: HashSet<_> = cells.iter().map(|cell| &self.names[cell.column]).collect();
        let columns = (0..self.labels).chain(self.groups[g].columns.clone());
        if columns
            .map(|c| &self.names[c])
            .all(|name| name.is_empty() || shown.contains(name) && name.chars().count() <= quarter)
        {
            blocks.append(&mut self.groups[g].header);
        }
        blocks.push(block);
        let begin = |blocks: Vec<usize>| Open {
            text: above.text.clone(),
            index: above.index.clone(),
            blocks,
            columns: above.columns.clone(),
            size: above.size,
            named: true,
            above: Some(above.text.lines().count()),
            ..Open::default()
        };
        // The first part shows what stands above the row, and the others only repeat it.
        let mut open = begin(blocks);
        let mut done = Vec::new();
        for (name, text, amount, columns) in &fields {
            let mut rest = text.as_str();
            while !rest.is_empty() {
                let mut end = rest.len();
                let mut line = String::new();
                let mut size = limit + 1;
                if end / UNIT <= limit {
                    line = format!("{name}{rest}");
                    size = self.room.of(&line);
                }
                if open.size + size > limit {
                    let left = limit.saturating_sub(open.size);
                    if open.size > above.size && (above.size + size <= limit || left < quarter) {
                        done.push(mem::replace(&mut open, begin(vec![block])));
                        continue;
                    }
                    end = self.room.cut(rest, left.saturating_sub(self.room.of(name)));
                    line = format!("{name}{}", rest[..end].trim_end_matches('\n'));
                    size = self.room.of(&line);
                }
                let index = if *amount {
                    String::new()
                } else {
                    index::line(&line)
                };
                open.push(&line, &index, size);
                open.columns.push(columns.clone());
                rest = rest[end..].trim_start();
            }
        }
        done.push(open);
        done.into_iter().for_each(|open| self.push(g, open));
    }

    /// Which cell texts a tiny piece can overlap. Only a complete, unambiguous
    /// pipe row can give these positions. The header rule below it has no cells.
    fn cell_offsets(&self, block: usize, text: &str) -> Option<Vec<Range<usize>>> {
        if !text.starts_with('|')
            || !self.doc.metadata.fields.contains_key("links")
            || !self
                .doc
                .blocks
                .get(block)
                .is_some_and(|b| matches!(b.source, Source::Sheet { .. }))
        {
            return None;
        }
        let line = text.lines().next()?;
        let fields = crate::grid::fields(line);
        if fields.len() != self.width {
            return None;
        }
        let offset = |field: &str| {
            let start = field.as_ptr().addr() - line.as_ptr().addr();
            start..start + field.len()
        };
        Some(fields.into_iter().map(offset).collect())
    }

    /// Shows a line that is too long in parts, each below the titles.
    fn cut(&mut self, g: usize, block: usize, mut text: &str, own: usize) {
        let offsets = self.cell_offsets(block, text);
        let length = text.len();
        while !text.is_empty() {
            let mut open = self.titled(own, self.room.size / 2);
            let room = self.room.size.saturating_sub(open.size);
            let (part, rest) = text.split_at(self.room.cut(text, room));
            open.above = Some(open.text.lines().count());
            let part = part.trim_end_matches('\n');
            open.push(part, &index::plain_rows(part), 0);
            open.blocks.push(block);
            open.columns = self.columns(g);
            let at = self.done.len();
            self.push(g, open);
            if let Some(fields) = offsets.as_ref()
                && let Some((_, piece)) = self.done.get_mut(at)
            {
                // The row had to be cut inside a cell. Do not cite the links of
                // the entire row on every part, even when labels are identical.
                let first = fields.partition_point(|f| f.end <= length - text.len());
                let end = fields.partition_point(|f| f.start < length - rest.len());
                piece.columns = Some((first < end).then_some(first..end).into_iter().collect());
            }
            text = rest;
        }
    }

    /// What an index reads for some cells of a row.
    fn index<'r>(&self, cells: impl Iterator<Item = &'r Cell<'r>>) -> String {
        let mut out = String::new();
        for cell in cells {
            index::field(&mut out, &cell.text, cell.column == 0);
        }
        out
    }

    /// Goes on with the rows alone.
    fn repeat_nothing(&mut self) {
        self.end();
        (self.grid.spread, self.grid.signs) = (false, false);
        self.stacked = false;
        (self.names, self.titles, self.labels) = Default::default();
        self.whole = None;
        self.possible = None;
        self.subgroup = None;
        self.paired = false;
        self.numbered.clear();
        self.subtotals = None;
        (self.over, self.section, self.opening) = Default::default();
        self.groups = vec![Group {
            columns: 0..self.width,
            names: Line::default(),
            header: Vec::new(),
            open: None,
        }];
    }

    fn push(&mut self, g: usize, open: Open) {
        if open.text.trim().is_empty() {
            return;
        }
        self.written += open.text.len();
        let index = match open.index.trim().is_empty() {
            true => index::plain_rows(&open.text),
            false => open.index,
        };
        let piece = Piece {
            text: open.text,
            index,
            blocks: open.blocks,
            columns: together(open.columns).filter(|all| all[0] != (0..self.width)),
            area: self.area,
            above: open.above,
        };
        self.done.push((g, piece));
    }

    /// The columns of a group, with the labels that it repeats.
    fn columns(&self, g: usize) -> Vec<Range<usize>> {
        vec![0..self.labels, self.groups[g].columns.clone()]
    }

    fn finish(&mut self, g: usize) {
        if self.stacked {
            return self.close();
        }
        if let Some(open) = self.groups[g].open.take() {
            self.push(g, open);
        }
    }

    fn close(&mut self) {
        if !self.stacked {
            return (0..self.groups.len()).for_each(|g| self.finish(g));
        }
        let mut all = Open::default();
        for open in (self.groups.iter_mut()).filter_map(|group| group.open.take()) {
            if !all.text.is_empty() {
                all.text.push('\n');
            }
            all.push(&open.text, &open.index, 0);
            all.blocks.extend(open.blocks);
            all.columns.extend(open.columns);
        }
        all.blocks.sort_unstable();
        all.blocks.dedup();
        self.push(0, all);
    }

    /// The size of all open passages.
    fn held(&self) -> usize {
        let open = self.groups.iter().filter_map(|group| group.open.as_ref());
        open.map(|open| open.size).sum()
    }

    /// Closes all passages. Names that no passage shows get one, too.
    fn end(&mut self) {
        self.close();
        let area = mem::take(&mut self.area);
        for g in 0..self.groups.len() {
            let group = &mut self.groups[g];
            let mut blocks = mem::take(&mut group.header);
            let names = mem::take(&mut group.names);
            if blocks.is_empty() {
                continue;
            }
            if names.size > self.room.size + 1 {
                self.cut(g, blocks[0], &names.text, 1);
                continue;
            }
            let mut open = self.titled(1, names.size);
            open.add(&names);
            // This group shows only its own headings and any repeated
            // labels, even though none of its columns has a value below.
            open.columns = self.columns(g);
            open.blocks.append(&mut blocks);
            self.push(g, open);
        }
        self.alone(1);
        self.area = area;
    }
}

/// Columns from left to right, and those side by side as one range. None where there are none.
fn together(mut columns: Vec<Range<usize>>) -> Option<Vec<Range<usize>>> {
    columns.retain(|range| !range.is_empty());
    columns.sort_unstable_by_key(|range| range.start);
    let mut out: Vec<Range<usize>> = Vec::with_capacity(columns.len());
    for range in columns {
        match out.last_mut().filter(|last| range.start <= last.end) {
            Some(last) => last.end = last.end.max(range.end),
            None => out.push(range),
        }
    }
    (!out.is_empty()).then_some(out)
}

/// The cells with raised or lowered text that name columns. `Table::headers` has their plain form.
#[derive(Default)]
pub(super) struct Tagged {
    /// Plain and with tags
    names: Vec<[String; 2]>,
    /// Which of them stand over a column
    over: HashMap<usize, Vec<usize>>,
}

impl Tagged {
    /// Adds a row of names.
    pub fn read(&mut self, cells: &[Cell]) {
        for cell in cells.iter().filter(|cell| cell.text.contains("<su")) {
            let text = index::plain(cell.words());
            for column in cell.column..=cell.right {
                self.over.entry(column).or_default().push(self.names.len());
            }
            self.names
                .push([scripts::plain_of(&text).into_owned(), text]);
        }
    }

    /// The name of a column on one line, with the tags of its cells.
    pub fn name(&self, column: usize, name: &str) -> String {
        // The cell has a blank where its text goes on in the next line.
        let mut name = name.replace(['\r', '\n'], " ");
        for &at in self.over.get(&column).into_iter().flatten() {
            let [plain, text] = &self.names[at];
            if name.contains(plain) {
                name = name.replace(plain, text);
            }
        }
        name
    }
}

/// The start of a text, on one line.
pub(super) fn shorten(text: &str, most: usize) -> String {
    let text = text.replace(['\r', '\n'], " ");
    if short_of(&text, most) {
        return text;
    }
    // No tag is cut in two, and no exponent.
    let text = scripts::untagged(&text);
    let Some((end, _)) = text.char_indices().nth(most) else {
        return scripts::tagged(&text).into_owned();
    };
    let word = text[..end].rfind(' ').filter(|at| *at > end / 2);
    let start = scripts::uncut(&text[..word.unwrap_or(end)]);
    scripts::tagged(&format!("{}…", start.trim_end())).into_owned()
}

/// The name of a column, whose own level ends last.
fn shorten_name(name: &str, most: usize) -> String {
    if short_of(name, most) {
        return shorten(name, most);
    }
    let name = end_name(&scripts::untagged(name), most, shorten);
    scripts::tagged(&name).into_owned()
}

/// The texts of a row as a title, as many as make a short one. And whether this shows the whole
/// row, since several cells also say where they stand. A row with an amount is no title.
pub(super) fn title(cells: &[Cell]) -> (String, bool) {
    let mut title = String::new();
    let filled = || cells.iter().filter(|cell| cell.filled());
    for cell in filled() {
        let text = index::plain(cell.words());
        if Shown::of(&text) == Shown::Number {
            return (String::new(), false);
        }
        if title.len() + text.len() >= LABEL && !short(&format!("{title} {text}")) {
            return (title, false);
        }
        if !title.is_empty() {
            title.push(' ');
        }
        title.push_str(&text);
    }
    (title, filled().count() < 2)
}

/// What stands above the rows of a table and not in them.
#[derive(Default)]
struct Above {
    /// As each passage repeats it, the outermost first. The start of a long caption stands for it.
    titles: Vec<String>,
    /// The whole of this caption, the last title, where the caller knows its block.
    caption: Option<String>,
    /// The blocks that this shows in full.
    blocks: Vec<usize>,
    /// Which of the titles are those of the sheet.
    sheet: Range<usize>,
}

/// The place in a drawing or in the table around this one, and the caption, or else the title over the
/// columns, which a sheet can hold in small tables of its own, or that of the sheet.
fn above(doc: &Document, at: usize, style: &Style) -> Above {
    let place = place(&doc.tables[at].source).into_iter();
    let mut above = Above {
        titles: place.chain(style.inside.map(str::to_owned)).collect(),
        ..Above::default()
    };
    let mut text = String::new();
    for line in style
        .caption
        .iter()
        .filter_map(|&block| doc.plain_text(block))
    {
        text.push_str(if text.is_empty() { "" } else { " " });
        text.push_str(line.trim());
    }
    if !text.is_empty() {
        above.titles.push(shorten(&text, LABEL));
        above.caption = (!short(&text)).then_some(text);
        above.blocks.extend(style.caption);
        return above;
    }
    let apart = Apart::read(doc, at);
    above.sheet = above.titles.len()..above.titles.len() + style.sheet.len();
    above.titles.extend_from_slice(style.sheet);
    above.titles.extend(apart.titles);
    above.blocks.extend(apart.blocks);
    above
}

#[cfg(test)]
mod tests {
    use super::*;
    use doctwill_core::{Builder, Format, Kind, Limits};
    use std::path::Path;

    const WORDS: [&str; 14] = [
        "",
        "Pump",
        "1,204.5",
        "2024",
        "x",
        "葛城市",
        "𝒳𝒴",
        "Flow rate at noon in the lower basin",
        "10<sup>3</sup>",
        "m<sup>2</sup><sup>a</sup>",
        "a\\|b",
        "\\_\\_",
        "Zähler<br>von Hand",
        "[Berth](https://example.org/a/b)",
    ];

    /// Numbers that are the same in each run.
    struct Dice(u64);

    impl Dice {
        fn below(&mut self, most: usize) -> usize {
            self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005);
            self.0 = self.0.wrapping_add(1_442_695_040_888_963_407);
            (self.0 >> 33) as usize % most
        }

        fn row(&mut self, columns: usize, most: usize) -> Vec<String> {
            let mut cell = || {
                let words = (0..self.below(most)).map(|_| WORDS[self.below(WORDS.len())]);
                words.collect::<Vec<_>>().join(" ").trim().to_owned()
            };
            (0..columns).map(|_| cell()).collect()
        }
    }

    /// The rows of a table whose first one names the columns.
    fn document(rows: &[Vec<String>]) -> Document {
        let limits = Limits::default();
        let mut out = Builder::new(Path::new("a.md"), Format::Md, b"", limits).unwrap();
        let names = &rows[0];
        for (row, cells) in (1..).zip(rows) {
            let rule = format!("\n|{}", " --- |".repeat(names.len()));
            let text = format!("| {} |", cells.join(" | "));
            let text = text + if row == 1 { &rule } else { "" };
            let source = Source::Row { row };
            out.block(&text, Kind::Table, source, None).unwrap();
        }
        out.doc.tables.push(Table {
            source: Source::Element { element: 1 },
            start_block: 0,
            end_block: rows.len(),
            rows: rows.len(),
            columns: names.len(),
            headers: names.iter().map(|name| index::plain(name)).collect(),
            header_rows: vec![1],
            header_table: None,
            merges: Vec::new(),
            range: None,
            cells: None,
            parent_cell: None,
        });
        out.doc
    }

    /// What is told of a table without a look at its rows is what that look says.
    #[test]
    fn a_table_stands_in_one_group_where_that_is_certain() {
        let mut dice = Dice(11);
        let (letters, tokens) = (
            |text: &str| text.chars().count(),
            |text: &str| text.len().div_ceil(4),
        );
        let measures: [&dyn Fn(&str) -> usize; 3] = [&str::len, &letters, &tokens];
        let mut found = [0; 2];
        for _ in 0..3000 {
            let columns = 1 + dice.below(9);
            let long = 1 + dice.below(4);
            let rows = 1 + dice.below(if long > 2 { 8 } else { 80 });
            let rows: Vec<_> = (0..rows).map(|_| dice.row(columns, long + 1)).collect();
            let doc = document(&rows);
            let table = &doc.tables[0];
            let texts: Vec<_> = doc
                .blocks
                .iter()
                .map(|b| doc.block_text(b).unwrap())
                .collect();
            for (size, unit) in [(60, 30), (200, 0), (300, 384), (1365, 384), (4000, 384)] {
                let measure = measures[dice.below(3)];
                let room = Room {
                    size,
                    measure,
                    bytes: true,
                };
                let rule = dice.below(4) > 0;
                let style = Style {
                    rule,
                    unit,
                    ..Style::default()
                };
                let above = Above::default();
                let mut filler = Filler::new(&doc, 0, &texts, 0..1, &room, style, above);
                filler.labels = 0;
                let line = filler.header(&(0..columns), rule);
                let one = filler.stands_in_one(table, &texts[1..], &line, unit);
                found[usize::from(one)] += 1;
                if one {
                    let mut rows = Rows::new(table);
                    rows.read(texts[0]);
                    let sample = Sample::read(&filler.grid, rows, &texts[1..], 1);
                    let groups = filler.arrange(&sample, &line, rule, unit);
                    let whole = groups.len() == 1 && groups[0] == (0..columns);
                    assert!(whole, "{groups:?} {size} {unit}\n{}", texts.join("\n"));
                }
            }
        }
        assert!(found.iter().all(|&count| count > 2000), "{found:?}");
    }
}
