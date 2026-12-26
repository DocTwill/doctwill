//! Passages of data: as many rows as fit, under the names of their columns.
use super::{
    layout::{Line, Table, cell_at},
    model::{Book, Cell, Formula, Kind, Sheet},
    packet::{CELL, Maker, Packet, Unit, letters, node, placed, range},
};
use crate::{
    folders,
    spreadsheet::address,
    threads::{Crew, lock},
};
use beside::{Beside, Full, Parts};
use calamine::Dimensions;
use doctwill_core::{SAME, Shown, scripts};
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    iter, mem,
    ops::Range,
    sync::{Arc, Mutex, OnceLock},
};

mod beside;
mod units;

/// Bytes of one title, of everything that stands above the rows of a passage, and of one name.
const TITLE: usize = 160;
/// Bytes of a text to read for words about it. The folders of a path take some of them.
const READ: usize = 1024;
const ABOVE: usize = 420;
const NAME: usize = 200;
/// A reader can count this many columns. In a wider table each value has the name of its column.
const BY_PLACE: usize = 24;
/// Bytes of a column name printed next to its value.
const INLINE_NAME: usize = 120;
/// A shorter shared heading saves little when replaced by an ellipsis.
const SHARED: usize = 24;
/// Bytes of a merged value that each row and column under it repeats.
const REPEAT: usize = 80;
/// Lines below a heading in which to look for a row with data.
const NEAR: usize = 4;
/// What a formula takes in a packet besides its text and the name of its sheet, and a merged area.
const FORMULA: usize = 40;
const MERGED: usize = 12;

pub(super) fn clip(text: &str, most: usize) -> String {
    // Normalize as we read. The budget applies to the words after
    // joining, and one long word must not force scanning its entire tail.
    let mut joined = String::new();
    let mut gap = false;
    for c in text.chars() {
        if c.is_whitespace() {
            gap = !joined.is_empty();
            continue;
        }
        if gap {
            joined.push(' ');
            gap = false;
        }
        joined.push(c);
        if joined.len() > most {
            break;
        }
    }
    if joined.len() <= most {
        return joined;
    }
    let text = joined;
    let mut end = most;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let end = text[..end]
        .rfind(' ')
        .filter(|&i| i > most / 2)
        .unwrap_or(end);
    format!("{}…", scripts::start(&text, end).trim_end())
}

/// The same for what a cell shows, in words about it: a local file has lost its folders there. The
/// passages of the rows have what the cells show as it is.
pub(super) fn quote(text: &str, most: usize) -> String {
    let start = (text.len() > READ).then(|| clip(text, READ));
    clip(&folders::text(start.as_deref().unwrap_or(text)), most)
}

/// A cell value on one line.
fn flat(text: &str) -> String {
    if text.contains(['\n', '\r', '\t']) || text.starts_with(' ') || text.ends_with(' ') {
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    } else {
        text.to_owned()
    }
}

/// Merged cells, as the rows go by that they cover.
#[derive(Clone)]
struct Merged<'a> {
    /// All of them in order, and how many the rows have reached.
    all: Arc<[&'a Dimensions]>,
    reached: usize,
    /// By column: the last row, the cell with the text, and whether the text stands here again.
    open: BTreeMap<u32, (u32, &'a Cell, bool)>,
}

impl<'a> Merged<'a> {
    fn new(table: &'a Table<'a>, spread: &Spread) -> Self {
        let by_place = table.columns.len() <= BY_PLACE;
        let tells =
            |m: &&Dimensions| by_place || m.end.0 > m.start.0 || !spread.of(table, m).is_empty();
        let mut merges: Vec<_> = table.merges.iter().filter(tells).collect();
        merges.sort_unstable_by_key(|m| m.start);
        Self {
            all: merges.into(),
            reached: 0,
            open: BTreeMap::new(),
        }
    }

    /// Goes on to a row below the last one.
    fn reach(&mut self, table: &Table<'a>, spread: &Spread, row: u32) {
        while let Some(&merge) = self.all.get(self.reached)
            && merge.start.0 <= row
        {
            self.reached += 1;
            let cell = table.sheet.at(merge.start.0, merge.start.1);
            let cell = cell.filter(|cell| !table.sheet.plain(cell).trim().is_empty());
            let last = merge.end.0;
            let Some(cell) = cell.filter(|_| last >= row) else {
                continue;
            };
            if table.columns.len() <= BY_PLACE {
                for &column in &table.columns[table.places(merge)] {
                    self.open.insert(column, (last, cell, false));
                }
            }
            self.open.insert(cell.column, (last, cell, true));
            for &i in spread.of(table, merge) {
                self.open.insert(table.columns[i], (last, cell, true));
            }
        }
    }

    /// Whether a merged cell at the left reaches down to a line. The line belongs to its rows. Cells
    /// that end above it go, so that no line looks at them again.
    fn labels(&mut self, line: &Line<'_>) -> bool {
        while let Some(first) = self.open.first_entry() {
            if first.get().0 >= line.row {
                return *first.key() < line.cells[0].column;
            }
            first.remove();
        }
        false
    }

    /// The merged cell that covers this column of a line, and whether its text stands there again. One
    /// that is alone in its row and begins at the left edge is a heading, which stands once.
    fn over(&self, table: &Table<'a>, line: &Line<'a>, column: u32) -> Option<(&'a Cell, bool)> {
        let &(last, cell, again) = self.open.get(&column)?;
        let alone = cell.row == line.row && line.cells.len() == 1;
        let heading = alone && cell.column == table.columns[0];
        (last >= line.row).then_some((cell, again && !heading))
    }
}

/// What a merged cell says in another cell that it covers. One amount must not look like several, so
/// an arrow stands before it in each column but the first.
fn again(sheet: &Sheet, cell: &Cell, column: u32) -> String {
    let mut text = flat(sheet.shown(cell));
    if cell.column < column && Shown::of(sheet.plain(cell).trim()) == Shown::Number {
        text.insert(0, SAME);
    }
    text
}

/// The merged areas whose value stands again in the columns that they cover, where that says which
/// columns it is about. Elsewhere it stands once.
#[derive(Default)]
struct Spread {
    /// Their first cells, in order.
    merges: Vec<(u32, u32)>,
    /// The columns, by place, that have a name of their own, or all where none has a name.
    columns: Vec<usize>,
}

impl Spread {
    fn new(table: &Table<'_>) -> Self {
        let named = !table.headers().is_empty();
        let all = 0..table.columns.len();
        // Without names nobody can tell so many columns apart.
        if table.merges.is_empty() || !named && all.len() > BY_PLACE {
            return Self::default();
        }
        // In a wide table each value has the name of its column.
        let paired = named && all.len() > BY_PLACE;
        let columns = all.filter(|&i| !named || table.is_apart(i)).collect();
        let mut spread = Self {
            merges: Vec::new(),
            columns,
        };
        // What the names before each of these columns take.
        let mut names = vec![0];
        for &i in &spread.columns {
            let name = if paired { table.names[i].len() } else { 0 };
            names.push(names[names.len() - 1] + name);
        }
        // The label of a row, and what takes up all of it beside the label, are about no single column.
        let about =
            |m: &&Dimensions| is_short(table, m) && !is_label(table, m) && !is_rest(table, m);
        let merges = table.merges.iter().filter(about);
        let merges = merges.filter(|m| match named {
            true => !spread.after(table, m).is_empty(),
            false => is_heading(table, m),
        });
        let mut merges: Vec<_> = merges.collect();
        merges.sort_unstable_by_key(|m| m.start);
        if !named && !is_grid(table) {
            // In a form only headings side by side are about columns.
            let beside = |pair: &[&Dimensions]| {
                pair[0].start.0 == pair[1].start.0
                    && table.places(pair[0]).end == table.places(pair[1]).start
            };
            let pairs: Vec<_> = merges.windows(2).map(beside).collect();
            let near = |i: usize| pairs.get(i).is_some_and(|&beside| beside);
            let mut at = 0..merges.len();
            merges.retain(|_| at.next().is_some_and(|i| near(i) || i > 0 && near(i - 1)));
        }
        // They take no more room than all texts of the rows. In a form on a fine grid most texts
        // reach over many columns.
        let lines = &table.lines[table.body..];
        let more = merges.iter().map(|m| {
            let cell = table.sheet.at(m.start.0, m.start.1);
            let bytes = cell.map_or(0, |cell| table.sheet.plain(cell).len());
            let above = |row| lines.partition_point(|line| line.row < row);
            let rows = above(m.end.0 + 1) - above(m.start.0);
            let after = spread.after(table, m);
            (after.len() * bytes + names[after.end] - names[after.start]) * rows
        });
        let more: usize = more.sum();
        let mut own = 0;
        let mut texts = lines.iter().flat_map(|line| line.cells);
        let fits = more == 0
            || texts.any(|cell| {
                own += table.sheet.plain(cell).len();
                own >= more
            });
        if fits {
            spread.merges = merges.into_iter().map(|m| m.start).collect();
        }
        spread
    }

    /// Which of `columns` a merged area covers after its first one.
    fn after(&self, table: &Table<'_>, merge: &Dimensions) -> Range<usize> {
        let covered = table.places(merge);
        let from = self.columns.partition_point(|&i| i <= covered.start);
        from..self.columns.partition_point(|&i| i < covered.end).max(from)
    }

    /// The columns, by place, in which the value of a merged area stands again.
    fn of(&self, table: &Table<'_>, merge: &Dimensions) -> &[usize] {
        match self.merges.binary_search(&merge.start) {
            Ok(_) => &self.columns[self.after(table, merge)],
            Err(_) => &[],
        }
    }
}

/// Whether a merged cell holds a text that is no title: it is not long, not as wide as the table and
/// not alone in its row over half of the columns.
fn is_short(table: &Table<'_>, merge: &Dimensions) -> bool {
    let columns = table.places(merge).len();
    let cell = table.sheet.at(merge.start.0, merge.start.1);
    let text = cell.map_or("", |cell| table.sheet.plain(cell));
    let own = table.lines.partition_point(|line| line.row < merge.start.0);
    let alone = (table.lines.get(own)).is_some_and(|line| line.cells.len() == 1);
    (2..table.columns.len()).contains(&columns)
        && (1..=REPEAT).contains(&text.len())
        && !(alone && columns * 2 >= table.columns.len())
}

/// The first line from this row on.
fn line_from<'a>(table: &'a Table<'a>, row: u32) -> Option<&'a Line<'a>> {
    table.lines[table.lines.partition_point(|line| line.row < row)..].first()
}

/// Whether a merged cell is the label of its row: the first text in it, beside a number, and in a table
/// with names whatever begins at the left edge.
fn is_label(table: &Table<'_>, merge: &Dimensions) -> bool {
    let cells = line_from(table, merge.start.0).map_or(&[][..], |line| line.cells);
    let Some(first) = cells.first().filter(|cell| cell.column == merge.start.1) else {
        return false;
    };
    let beside = || cells.iter().any(|cell| cell.kind != Kind::Text);
    !table.headers().is_empty() && first.column == table.columns[0]
        || first.kind == Kind::Text && beside()
}

/// Whether a merged cell takes up all of its row beside the label in the column before it.
fn is_rest(table: &Table<'_>, merge: &Dimensions) -> bool {
    let columns = table.places(merge);
    let label = |line: &Line<'_>| match line.cells {
        [label, _] => table.position(label.column) + 1 == columns.start,
        _ => false,
    };
    columns.end == table.columns.len() && line_from(table, merge.start.0).is_some_and(label)
}

/// Whether a merged cell of a table without names stands above several cells as their heading.
fn is_heading(table: &Table<'_>, merge: &Dimensions) -> bool {
    let cell = table.sheet.at(merge.start.0, merge.start.1);
    let number = cell.is_none_or(|cell| Shown::of(table.sheet.plain(cell)) == Shown::Number);
    let second = line_from(table, merge.end.0 + 1).and_then(|line| {
        let first = line.cells.partition_point(|c| c.column < merge.start.1);
        line.cells.get(first + 1)
    });
    !number && second.is_some_and(|c| c.column <= merge.end.1)
}

/// What stands above a line for a reader who starts there, as positions of lines.
#[derive(Clone, Copy, Default)]
struct Under {
    /// The last line inside the table that is only a heading.
    section: Option<usize>,
    /// The last line with a value in the first column.
    label: Option<usize>,
    /// The line that the ones without such a value go on with: the same, or a further question below a
    /// label that is merged down over several.
    asked: Option<usize>,
    /// Whether that line holds amounts beside its label.
    record: bool,
    second: Option<usize>,
    forward: Option<bool>,
}

/// What the passages of one table have in common.
struct Frame<'a> {
    book: &'a Book,
    sheet: usize,
    table: &'a Table<'a>,
    titles: Vec<String>,
    /// The title of the sheet that stands above this table further up, and as it stands in the head.
    over: Vec<String>,
    shared: String,
    /// The sheet and the titles, in one line.
    head: String,
    sheet_id: String,
    table_id: String,
    range: String,
    /// What the name of each column takes of the limit, and the name of the sheet.
    costs: Vec<usize>,
    cost: usize,
    /// The names of the columns as they stand with the words to search for, each made once.
    sought: Vec<OnceLock<String>>,
    /// Whether each value has the name of its column.
    paired: bool,
    /// The first column and the common heading above all the values of a wide row.
    shared_name: Option<(usize, &'a str)>,
    /// The merged values that stand in each of their columns.
    spread: Spread,
    /// The row from which on the cells of a table without names keep their places: the first one of
    /// a grid, and else that of a heading over several columns.
    placed: Option<u32>,
    told: &'a Mutex<Told>,
}

/// The titles and column names of a sheet that have a passage with their full text.
pub(super) type Told = BTreeSet<(u32, u32)>;

/// What a passage holds beside its rows.
#[derive(Clone, Copy, Default)]
struct Top {
    titles: bool,
    header: bool,
}

/// A column in the text of a row: its position in the table, where it begins, with its name if the
/// text has that, and where its value is.
struct Place {
    column: usize,
    start: usize,
    value: Range<usize>,
}

/// One row as a passage shows it, with the cells that the group of columns has in it.
struct Row<'a> {
    /// Its position in the lines of the table, and on the sheet.
    at: usize,
    row: u32,
    text: String,
    /// What the text takes of the limit, and what the evidence takes.
    cost: usize,
    proof: usize,
    /// Where the columns stand in the text.
    places: Vec<Place>,
    cells: Vec<(usize, &'a Cell)>,
    /// The header may not be about this row.
    loose: bool,
}

/// Rows that go on to the next passage.
struct Moved {
    /// The first of them, among the rows of the passage at hand.
    from: usize,
    /// What stands above them there.
    above: String,
    /// What they take in its text and in its evidence.
    cost: usize,
    proof: usize,
}

/// One merged heading over all the value columns. Only omit its exact repetition,
/// never a prefix that happens to be shared by two different headings. Each name
/// must fit in full and its remaining part must identify the column on its own.
fn shared_name<'a>(table: &'a Table<'a>) -> Option<(usize, &'a str)> {
    if table.columns.len() <= BY_PLACE {
        return None;
    }
    let [top, below] = table.headers() else {
        return None;
    };
    let cell = top.cells.last()?;
    let area = table.sheet.merge(cell)?;
    let first = table.position(cell.column);
    if first > table.labels
        || area.end.1 < *table.columns.last()?
        || area.end.0 >= below.row
        || table.columns.len() < first + 3
    {
        return None;
    }
    let common = table.sheet.plain(cell).trim();
    if !(SHARED..INLINE_NAME).contains(&common.len()) {
        return None;
    }
    let mut seen = BTreeSet::new();
    for name in &table.names[first..] {
        let rest = name.strip_prefix(common)?.strip_prefix(' ')?;
        if name.len() > INLINE_NAME || rest.is_empty() || !seen.insert(rest) {
            return None;
        }
    }
    Some((first, common))
}

pub(super) fn passages<'a, 'm>(
    maker: &mut Maker<'m>,
    crew: &Crew<'_, 'a, Maker<'m>>,
    book: &'a Book,
    sheet: usize,
    sheet_id: &str,
    table: &'a Table<'a>,
    told: &'a Mutex<Told>,
) {
    let name = &book.sheets[sheet].name;
    let (mut head, titles) = heading(maker, table, clip);
    let over = title_above(maker, table, &head, &titles);
    let shared: String = over.iter().map(|title| format!(" › {title}")).collect();
    head.insert_str(clip(name, TITLE).len(), &shared);
    let (&left, &right) = (
        table.columns.first().unwrap(),
        table.columns.last().unwrap(),
    );
    let (first, last) = (table.lines[0].row, table.lines[table.lines.len() - 1].row);
    let spread = Spread::new(table);
    let frame = Frame {
        book,
        sheet,
        table,
        head,
        titles,
        over,
        shared,
        sheet_id: sheet_id.into(),
        table_id: maker.id(),
        range: range((first, left), (last, right)),
        costs: (0..table.columns.len())
            .map(|i| maker.count(&book.untagged(table.name(i, NAME))) + 1)
            .collect(),
        cost: maker.count(name),
        sought: vec![OnceLock::new(); table.columns.len()],
        shared_name: shared_name(table),
        paired: !table.headers().is_empty()
            && table.columns.len() > BY_PLACE
            && table.body < table.lines.len(),
        placed: match table.headers().is_empty() {
            true if is_grid(table) => Some(0),
            true => spread.merges.first().map(|&(row, _)| row),
            false => None,
        },
        spread,
        told,
    };
    let (groups, under) = (frame.groups(maker), frame.under());
    let parts = Parts {
        lines: frame.shares(&groups, &under),
        groups,
        under,
        frame,
    };
    let mut beside = Beside::new(parts, crew);
    for group in 0..beside.parts.groups.len() {
        write(maker, &mut beside, group);
    }
    beside.settle(maker, 0);
}

/// The passages of one group of columns.
fn write<'a, 'm>(maker: &mut Maker<'m>, beside: &mut Beside<'_, 'a, 'm>, n: usize) {
    let parts = beside.parts.clone();
    let Parts { frame, under, .. } = &*parts;
    let (group, leading) = (&*parts.groups[n], n == 0);
    let table = frame.table;
    let mut names = frame.names(group);
    let most = maker.size * 3 / 8;
    if maker.count(&names) > most {
        names = maker
            .cut(&names, most)
            .first()
            .map_or_else(String::new, |&part| part.to_owned());
    }
    // The address of the cells comes to the head.
    let fixed = maker.count(&frame.head) + 12;
    let named = maker.count(&names);
    let mut names: Arc<str> = names.into();
    let mut rows: Vec<Row<'a>> = Vec::new();
    // What the text takes, and what the evidence takes.
    let mut used = (0, 0);
    // What the rows stand under when a passage starts in the middle of a group.
    let mut above = String::new();
    let mut top = Top {
        titles: leading,
        header: true,
    };
    // What the cells above the rows take in the evidence.
    let titles = if leading { &table.titles[..] } else { &[] };
    let headers = titles.iter().copied().chain(frame.headers(group));
    let headers: usize = headers
        .map(|cell| {
            let shown = table.sheet.shown(cell);
            let formula = table.sheet.formula(cell.row, cell.column);
            CELL + frame.merged(cell)
                + formula.map_or(0, |formula| frame.formula(maker, formula))
                + if shown.len() > 400 {
                    200
                } else {
                    maker.count(shown)
                }
        })
        .sum();
    // What stands above the rows takes in the text and in the evidence.
    let begin = |maker: &Maker<'_>, above: &str, names: &str, top: Top| {
        let names = if names.is_empty() { 0 } else { named };
        let headers = if top.header { headers } else { 0 };
        (
            fixed + names + maker.count(&above[frame.head.len()..]),
            headers,
        )
    };
    let mut all = beside.rows(n);
    while let Some(mut row) = beside.row(maker, &mut all) {
        let full = used.0 + row.cost > maker.size
            || 2 * (used.0 + row.cost) + used.1 + row.proof > maker.budget;
        if full && let Some(last) = rows.last() {
            let below = last.row + 1 == row.row;
            let below_names = if frame.paired { "" } else { &names };
            let moved = frame.moved(maker, &rows, row.at, under).filter(|moved| {
                let used = begin(maker, &moved.above, below_names, Top::default());
                let text = used.0 + moved.cost + row.cost;
                text <= maker.size && 2 * text + used.1 + moved.proof + row.proof <= maker.budget
            });
            let rest = moved.as_ref().map_or(rows.len(), |moved| moved.from);
            let rest = rows.split_off(rest);
            for row in &rest {
                used = (used.0 - row.cost, used.1 - row.proof);
            }
            let full = Full {
                group: n,
                names: names.clone(),
                above: mem::take(&mut above),
                rows: mem::replace(&mut rows, rest),
                used,
            };
            beside.passage(maker, full, top);
            top = Top::default();
            if frame.paired {
                names = Arc::default();
            }
            if let Some(moved) = moved {
                used = begin(maker, &moved.above, &names, top);
                used = (used.0 + moved.cost, used.1 + moved.proof);
                above = moved.above;
            } else if below {
                // Its formulas do not go on from the row above, which stands in another passage.
                row.proof = frame.proof(maker, &row, false);
            }
        }
        if rows.is_empty() {
            above = frame.above(row.at, under);
            used = begin(maker, &above, &names, top);
        }
        used = (used.0 + row.cost, used.1 + row.proof);
        rows.push(row);
    }
    let alone = rows.is_empty() && top.header && (leading || named > 0);
    if alone {
        (above, used) = (frame.head.clone(), (fixed + named, headers));
    }
    if !rows.is_empty() || alone {
        let full = Full {
            group: n,
            names,
            above,
            rows,
            used,
        };
        beside.passage(maker, full, top);
    }
}

/// Whether at least half of the places of a table hold a text, so that a value is known by its place in
/// the row. A text that reaches down stands in each of its rows. In a form the places say nothing.
fn is_grid(table: &Table<'_>) -> bool {
    let columns = table.columns.len();
    if columns < 3 {
        return false;
    }
    let above = |row| table.lines.partition_point(|line| line.row < row);
    let text = |merge: &&Dimensions| {
        let cell = table.sheet.at(merge.start.0, merge.start.1);
        cell.is_some_and(|cell| !table.sheet.plain(cell).trim().is_empty())
    };
    let tall = table.merges.iter().filter(|m| m.end.0 > m.start.0);
    let again = tall
        .filter(text)
        .map(|m| above(m.end.0 + 1) - above(m.start.0 + 1));
    let cells = table.lines.iter().map(|line| line.cells.len());
    cells.chain(again).sum::<usize>() * 2 >= table.lines.len() * columns
}

/// The sheet and the titles of a table in one line, and the titles alone.
pub(super) fn heading(
    maker: &Maker<'_>,
    table: &Table<'_>,
    say: fn(&str, usize) -> String,
) -> (String, Vec<String>) {
    let mut titles: Vec<String> = Vec::new();
    let mut head = clip(&table.sheet.name, TITLE);
    let mut said: Option<&Cell> = None;
    for &cell in &table.titles {
        let label = said.take().filter(|label| label.row == cell.row);
        let title = say(table.sheet.shown(cell), TITLE);
        if title.is_empty() || titles.contains(&title) || head == title {
            continue;
        }
        if head.len() + title.len() > ABOVE
            || maker.count(&head) + maker.count(&title) > maker.size / 4
        {
            break;
        }
        // A label and its value stand in one row.
        let number = label.is_some() && cell.kind == Kind::Number;
        let label = titles
            .last_mut()
            .filter(|label| number && !label.ends_with(':'));
        if let Some(label) = label {
            for text in [&mut head, label] {
                text.push_str(": ");
                text.push_str(&title);
            }
            continue;
        }
        head.push_str(if head.ends_with(':') { " " } else { " › " });
        head.push_str(&title);
        titles.push(title);
        said = Some(cell).filter(|cell| cell.kind == Kind::Text);
    }
    (head, titles)
}

/// The title of the sheet above a table further down, as far as there is room beside its own ones.
fn title_above(maker: &Maker<'_>, table: &Table<'_>, head: &str, titles: &[String]) -> Vec<String> {
    let mut over: Vec<String> = Vec::new();
    let (mut bytes, mut cost) = (head.len(), 0);
    for cell in &table.over {
        let title = clip(table.sheet.shown(cell), TITLE);
        let again = titles.contains(&title) || over.contains(&title);
        if title.is_empty() || again || title.to_lowercase() == table.sheet.name.to_lowercase() {
            continue;
        }
        bytes += title.len();
        cost += maker.count(&title);
        if bytes > ABOVE || maker.count(head) + cost > maker.size / 4 {
            break;
        }
        over.push(title);
    }
    over
}

impl<'a> Frame<'a> {
    /// Columns that one passage can hold, as positions. The labels at the left are in each group.
    fn groups(&self, maker: &Maker<'_>) -> Vec<Vec<usize>> {
        let table = self.table;
        let count = table.columns.len();
        let body = &table.lines[table.body..];
        // The usual length of a value, for the names may be short and the values long.
        let mut sizes = vec![(0usize, 0usize); count];
        // What the formulas take where no cell above has the same.
        let mut formulas = vec![0usize; count];
        let step = (body.len() / 64).max(1);
        for line in body.iter().step_by(step) {
            for cell in line.cells {
                let size = &mut sizes[table.position(cell.column)];
                let shown = table.sheet.shown(cell);
                size.0 += if shown.len() > 400 {
                    200
                } else {
                    maker.count(shown)
                };
                size.1 += 1;
                let formula = table.sheet.formula(cell.row, cell.column);
                if let Some(formula) = formula.filter(|f| !table.sheet.repeats(f)) {
                    formulas[table.position(cell.column)] += self.formula(maker, formula);
                }
            }
        }
        let seen = body.len().div_ceil(step).max(1);
        // Tokens of the name, of a value, and of a cell in the evidence. Names that stand with
        // each value take the same room as the value.
        let width = |i: usize| {
            let (name, value) = (self.costs[i], sizes[i].0 / seen + 1);
            let proof = 2 * (name + CELL) + value + formulas[i].div_ceil(seen);
            match self.paired {
                true => [0, value + name * sizes[i].1 / seen, proof],
                false => [name, value, proof],
            }
        };
        let add = |a: [usize; 3], b: [usize; 3]| [a[0] + b[0], a[1] + b[1], a[2] + b[2]];
        let room = [
            maker.size * 3 / 8,
            if self.paired {
                maker.size * 3 / 4
            } else {
                maker.size / 2
            },
            maker.budget.saturating_sub(2 * maker.size),
        ];
        let fits = |used: [usize; 3], share: usize| (0..3).all(|i| used[i] <= room[i] / share);
        if fits((0..count).map(width).fold([0; 3], add), 1) {
            return vec![(0..count).collect()];
        }
        let mut labels = table.labels;
        let fixed = |labels| (0..labels).map(width).fold([0; 3], add);
        while labels > 1 && !fits(fixed(labels), 2) {
            labels -= 1;
        }
        let mut groups = Vec::new();
        let mut used = fixed(labels);
        let mut group: Vec<usize> = (0..labels).collect();
        for i in labels..count {
            if group.len() > labels && !fits(add(used, width(i)), 1) {
                groups.push(std::mem::replace(&mut group, (0..labels).collect()));
                used = fixed(labels);
            }
            group.push(i);
            used = add(used, width(i));
        }
        groups.push(group);
        groups
    }

    /// The line with the column names, empty when the table has none.
    fn names(&self, group: &[usize]) -> String {
        if self.table.headers().is_empty() {
            return String::new();
        }
        let names: Vec<_> = group.iter().map(|&i| self.table.name(i, NAME)).collect();
        names.join(" | ").trim_end_matches([' ', '|']).to_owned()
    }

    /// Whether a line stands after a blank row and fills few columns. Such a line is often a
    /// remark or a figure of its own, so that nothing says the header speaks about it.
    fn is_loose(&self, i: usize) -> bool {
        let lines = &self.table.lines;
        let gap = |i: usize| i < lines.len() && lines[i].at > lines[i - 1].at + 1;
        i > self.table.body
            && !self.table.headers().is_empty()
            && lines[i].cells.len() * 2 < self.table.columns.len()
            && (gap(i) || (i > 1 && gap(i - 1)))
            && (i + 1 >= lines.len() || gap(i + 1) || i + 2 >= lines.len() || gap(i + 2))
    }

    /// Whether a line is a heading for those below it: a single text that looks unlike the rows
    /// with data, reaches over several columns, or stands further out than the next line. Without
    /// such a sign it can be an entry of a list, a remark, or a question that nobody answered.
    fn opens(&self, at: usize) -> bool {
        let table = self.table;
        let line = &table.lines[at];
        let [cell] = line.cells else {
            return false;
        };
        if cell.kind != Kind::Text
            || !table.columns[..table.labels].contains(&cell.column)
            || (table.columns.len() < 3 && table.headers().is_empty())
        {
            return false;
        }
        let below = &table.lines[at + 1..];
        let Some(next) = below.first() else {
            return false;
        };
        let look = self.book.look(cell);
        let place = (cell.row, cell.column);
        let merge = table
            .merges
            .binary_search_by_key(&place, |merge| merge.start);
        if look.spread || merge.is_ok_and(|i| table.merges[i].end.1 > cell.column) {
            return true;
        }
        let data = below.iter().take(NEAR).find(|line| line.cells.len() > 1);
        let other = self.book.look(&data.unwrap_or(next).cells[0]);
        (look.bold && !other.bold)
            || (look.fill.is_some() && look.fill != other.fill)
            || look.indent < self.book.look(&next.cells[0]).indent
    }

    /// For each line with data what it stands under.
    fn under(&self) -> Vec<Under> {
        let table = self.table;
        let mut under = Under::default();
        let amount = |cell: &Cell| {
            !super::layout::is_label(cell) || Shown::of(table.sheet.plain(cell)) == Shown::Number
        };
        let lines = table.lines.iter().enumerate().skip(table.body);
        lines
            .map(|(at, line)| {
                let paired = under.second.is_some();
                if let Some(second) = under.second {
                    under.forward = self.pair_continues(second, line, under.forward);
                    if under.forward.is_none() {
                        under.second = None;
                    }
                }
                let before = under;
                if self.opens(at) {
                    under = Under {
                        section: Some(at),
                        ..Under::default()
                    };
                } else {
                    let labelled = cell_at(line, table.columns[0]).is_some();
                    if labelled {
                        under.label = Some(at);
                        under.second = self.pair_row(line, 0).then_some(at);
                        under.forward = None;
                    } else if paired && self.pair_row(line, 1) {
                        under.second = Some(at);
                        under.forward = None;
                    }
                    if labelled || self.asks(under, line) {
                        under.asked = Some(at);
                        under.record = line.cells[usize::from(labelled)..].iter().any(amount);
                    }
                }
                before
            })
            .collect()
    }

    fn pair_row(&self, line: &Line<'_>, first: usize) -> bool {
        let table = self.table;
        !table.headers().is_empty()
            && table.columns.len() >= 4
            && line.cells.len() >= 4 - first
            && line.cells[2 - first].column == table.columns[2]
            && line.cells[..2 - first]
                .iter()
                .enumerate()
                .all(|(offset, cell)| {
                    cell.column == table.columns[first + offset]
                        && cell.kind == Kind::Text
                        && table.sheet.merge(cell).is_none()
                })
    }

    fn pair_continues(&self, at: usize, line: &Line<'_>, forward: Option<bool>) -> Option<bool> {
        let first = &self.table.lines[at];
        let column = self.table.columns[2];
        if line.cells.len() < 2 || line.cells[0].column != column {
            return None;
        }
        doctwill_core::titles::series_step(
            self.table.sheet.plain(cell_at(first, column)?),
            self.table.sheet.plain(&line.cells[0]),
            line.row.saturating_sub(first.row) as usize,
            forward,
        )
    }

    /// Whether the label above a line is merged down to it, and stands in it.
    fn labelled(&self, under: Under, line: &Line<'_>) -> bool {
        let label = under.label.map(|at| &self.table.lines[at].cells[0]);
        let area = label.and_then(|cell| self.table.sheet.merge(cell));
        area.is_some_and(|area| area.end.0 >= line.row)
    }

    /// Whether a line below a label that is merged down is one more with others below it, as the second
    /// question of a topic is: it has a text over several columns, and is no answer itself.
    fn asks(&self, under: Under, line: &Line<'_>) -> bool {
        let wide = |cell| (self.table.sheet.merge(cell)).is_some_and(|m| m.end.1 > m.start.1);
        self.labelled(under, line)
            && line.cells.iter().any(wide)
            && self.apart(under, line).is_none()
    }

    /// The line above that says more than its label does, as a question says above its answers: at least
    /// half of the values here stand where none begins there. A line with amounts is a record like the
    /// ones below it, unless these share no column with it, as the parts of a whole. A label that is
    /// merged down to this line stands in it, so there a value has to stand below a text over several
    /// columns.
    fn apart(&self, under: Under, line: &Line<'_>) -> Option<usize> {
        let sheet = &self.table.sheet;
        let asked = under.asked?;
        let above = self.table.lines[asked].cells;
        let mut below = !self.labelled(under, line);
        let mut new = 0;
        for cell in line.cells {
            let upto = above.partition_point(|c| c.column <= cell.column);
            let before = above[..upto].last();
            if before.is_none_or(|before| before.column < cell.column) {
                new += 1;
                let area = before.and_then(|before| sheet.merge(before));
                below |= area.is_some_and(|area| cell.column <= area.end.1);
            }
        }
        let own = line.cells.len();
        let enough = if under.record { own } else { own.div_ceil(2) };
        (below && new > 0 && new >= enough).then_some(asked)
    }

    /// The line that one without a value at the left goes on with. Below a label that is merged down only
    /// the answers to a question do, for the label stands in each line. Amounts without a label are a
    /// sum.
    fn goes_on(&self, at: usize, under: &[Under]) -> Option<usize> {
        let table = self.table;
        let line = &table.lines[at];
        if cell_at(line, table.columns[0]).is_some()
            || !line.cells.iter().any(|cell| cell.kind == Kind::Text)
            || self.opens(at)
        {
            return None;
        }
        let under = under[at - table.body];
        match self.labelled(under, line) {
            true => self.apart(under, line),
            false => under.asked,
        }
    }

    /// The rows at the end of a passage that go with a line for which it has no room: a question or a
    /// label with what follows it, and the headings right above. They are a small part of a passage,
    /// so that both are well filled.
    fn moved(
        &self,
        maker: &Maker<'_>,
        rows: &[Row<'a>],
        at: usize,
        under: &[Under],
    ) -> Option<Moved> {
        let mut from = match self.goes_on(at, under) {
            Some(label) => rows.partition_point(|row| row.at < label),
            None => rows.len(),
        };
        while from > 0 && self.opens(rows[from - 1].at) {
            from -= 1;
        }
        let (first, more) = rows[from..].split_first().filter(|_| from > 0)?;
        let cost = more.iter().fold(first.cost, |cost, row| cost + row.cost);
        // In a new passage the first of them says its formulas itself.
        let own = self.fields(&first.cells) + first.cost;
        let own = own + self.formulas(maker, &first.cells, false);
        (4 * cost <= maker.size).then(|| Moved {
            from,
            above: self.above(first.at, under),
            cost,
            proof: more.iter().fold(own, |proof, row| proof + row.proof),
        })
    }

    /// The lines that each group of columns has something to say about. A line of labels alone
    /// goes to the first group, and to others when it is the heading of what they hold.
    fn shares(&self, groups: &[Vec<usize>], under: &[Under]) -> Vec<Vec<usize>> {
        let table = self.table;
        let all = table.body..table.lines.len();
        if groups.len() < 2 {
            return vec![all.collect()];
        }
        // The labels that every group repeats. There can be more in the table than that.
        let pairs = groups[0].iter().zip(&groups[1]);
        let labels = pairs.take_while(|(a, b)| a == b).count();
        let mut owner = vec![0; table.columns.len()];
        for (n, group) in groups.iter().enumerate() {
            for &i in &group[labels..] {
                owner[i] = n;
            }
        }
        let mut shares: Vec<Vec<usize>> = vec![Vec::new(); groups.len()];
        let mut sections = vec![None; groups.len()];
        for at in all {
            let mut alone = true;
            for cell in table.lines[at].cells {
                let first = table.position(cell.column);
                if first == 0 && table.lines[at].cells.len() == 1 {
                    continue;
                }
                // A value that stands in several columns has something to say about each of them.
                let area = table.sheet.merge(cell);
                let again = area.map_or(&[][..], |area| self.spread.of(table, area));
                for &i in iter::once(&first).chain(again).filter(|&&i| i >= labels) {
                    alone = false;
                    let n = owner[i];
                    if shares[n].last() == Some(&at) {
                        continue;
                    }
                    let section = under[at - table.body].section;
                    if n > 0 && sections[n] != section {
                        sections[n] = section;
                        shares[n].extend(section);
                    }
                    shares[n].push(at);
                }
            }
            if alone {
                shares[0].push(at);
            }
        }
        shares
    }

    /// Whether a merged area is as wide as the table.
    fn is_whole(&self, area: &Dimensions) -> bool {
        let columns = &self.table.columns;
        area.start.1 <= columns[0] && area.end.1 >= columns[columns.len() - 1]
    }

    /// The text of a row, and where its columns stand in it.
    fn line(
        &self,
        line: &Line<'a>,
        group: &[usize],
        merged: &Merged<'a>,
        loose: bool,
    ) -> (String, Vec<Place>) {
        let table = self.table;
        let (mut text, mut places) = (String::new(), Vec::with_capacity(line.cells.len()));
        let named = !table.headers().is_empty() && !loose;
        let over = |column| match loose || merged.open.is_empty() {
            true => None,
            false => merged.over(table, line, column),
        };
        let sheet = table.sheet;
        let short = |cell: &Cell| flat(sheet.plain(cell)).len() <= REPEAT;
        // How many texts stand in the row, and how many places are empty. One that a merged cell covers
        // is not, also where its text does not stand again.
        let count = |(texts, empty), &i: &usize| {
            let column = table.columns[i];
            let own = cell_at(line, column).map(|cell| (cell, true));
            match own.or_else(|| over(column)) {
                Some((cell, true)) if cell.row == line.row || short(cell) => (texts + 1, empty),
                Some(_) => (texts, empty),
                None => (texts, empty + 1),
            }
        };
        let sparse = || {
            let (texts, empty) = group.iter().fold((0, 0), count);
            empty > 0 && texts * 5 < group.len() * 2
        };
        let wide = |cell: &Cell| (sheet.merge(cell)).filter(|area| table.places(area).len() > 1);
        let lone = match line.cells {
            [cell] => wide(cell),
            _ => None,
        };
        // A heading alone over at least half of the columns is no value of its first one.
        let heading = lone.is_some_and(|area| 2 * table.places(area).len() >= table.columns.len());
        // Most cells of the row are empty, so that the values name their columns themselves.
        let sparse = named && (self.paired || (group.len() > 3 && !heading && sparse()));
        let placed = match self.placed {
            Some(row) => line.row >= row,
            None => named && !sparse,
        };
        let pairs = table.columns.len() == 2
            && table.headers().is_empty()
            && line.cells[0].kind == Kind::Text;
        // A text over several columns: one from the left edge is a heading or the label of the row, and no
        // value of the first column.
        let first = line.cells.first();
        let label = first.filter(|cell| cell.column == table.columns[0]);
        let label = label.and_then(wide).is_some();
        // A sign stands where a merged cell reaches and its text is not repeated, so that an empty cell
        // is always one without a text. In a wider table nobody counts the columns, and nobody asks how
        // far a remark or a title over the whole table reaches.
        let tells = lone.is_none_or(|area| !self.is_whole(area) && short(&line.cells[0]));
        let signs = (named || placed) && tells && table.columns.len() <= BY_PLACE;
        // It points to a cell of this passage. Where the values name their columns, the place of a cell
        // from above has its name as well, and one below the same name as the place before needs none.
        let sign = |cell: &Cell, column, i| {
            let first = cell.column == column;
            let told = placed || first || table.is_apart(i);
            let here = || group.binary_search(&table.position(cell.column)).is_ok();
            let above = cell.row < line.row && !short(cell) && (placed || first);
            let sign = if above { doctwill_core::ABOVE } else { SAME };
            (signs && told && here()).then_some(sign)
        };
        let mut empty = 0;
        let mut said = false;
        for (n, &i) in group.iter().enumerate() {
            let column = table.columns[i];
            let own = cell_at(line, column);
            let over = own.is_none().then(|| over(column)).flatten();
            let (value, sign) = match (own, over) {
                (Some(cell), _) => (flat(sheet.shown(cell)), None),
                (_, Some((cell, true))) if short(cell) => (again(sheet, cell, column), None),
                (_, Some((cell, _))) => (String::new(), sign(cell, column, i)),
                _ => (String::new(), None),
            };
            if value.is_empty() && sign.is_none() {
                if placed {
                    empty += 1;
                    text.push_str(if n > 0 { " |" } else { "" });
                }
                continue;
            }
            empty = 0;
            if !text.is_empty() || (n > 0 && placed) {
                text.push_str(if pairs && !text.ends_with(':') {
                    ": "
                } else if pairs {
                    " "
                } else {
                    " | "
                });
            }
            let start = text.len();
            let names = sign != Some(SAME) && !(label && i == 0) && !heading;
            if sparse && names && !table.names[i].is_empty() {
                let name = match self.shared_name {
                    Some((first, common)) if i >= first && said => {
                        text.push_str("… ");
                        table.names[i][common.len() + 1..].to_owned()
                    }
                    Some((first, _)) if i >= first => {
                        said = true;
                        table.names[i].clone()
                    }
                    _ => table.name(i, INLINE_NAME),
                };
                text.push_str(&self.book.untagged(name));
                text.push_str(": ");
            }
            if let Some(sign) = sign {
                text.push(sign);
                continue;
            }
            let from = text.len();
            text.push_str(&value);
            places.push(Place {
                column: i,
                start,
                value: from..text.len(),
            });
        }
        // Empty cells at the end say nothing.
        for _ in 0..empty {
            if let Some(cut) = text.strip_suffix(" |") {
                text.truncate(cut.len());
            }
        }
        (text, places)
    }

    /// Line `n` of these as a passage shows it, and what it takes in the evidence when the one before
    /// it stands in the same passage.
    fn row(
        &self,
        maker: &Maker<'_>,
        group: &[usize],
        lines: &[usize],
        n: usize,
        merged: &mut Merged<'a>,
    ) -> Row<'a> {
        let table = self.table;
        let at = lines[n];
        let line = &table.lines[at];
        merged.reach(table, &self.spread, line.row);
        let loose = self.is_loose(at) && !merged.labels(line);
        let cells: Vec<_> = group
            .iter()
            .filter_map(|&i| Some((i, cell_at(line, table.columns[i])?)))
            .collect();
        let (text, places) = self.line(line, group, merged, loose);
        let mut row = Row {
            at,
            row: line.row,
            cost: maker.whole(&text) + 1,
            proof: 0,
            text,
            places,
            cells,
            loose,
        };
        let below = n > 0 && table.lines[lines[n - 1]].row + 1 == line.row;
        row.proof = self.proof(maker, &row, below);
        row
    }

    /// What a row takes in the evidence, also when the passage has the row above it.
    fn proof(&self, maker: &Maker<'_>, row: &Row<'a>, below: bool) -> usize {
        self.fields(&row.cells) + row.cost + self.formulas(maker, &row.cells, below)
    }

    /// What the area of a merged cell takes in a packet.
    fn merged(&self, cell: &Cell) -> usize {
        self.table.sheet.merge(cell).map_or(0, |_| MERGED)
    }

    /// What cells take in a packet beside their values and formulas.
    fn fields(&self, cells: &[(usize, &'a Cell)]) -> usize {
        cells
            .iter()
            .map(|&(i, cell)| self.costs[i] + CELL + self.merged(cell))
            .sum()
    }

    fn extra(&self, maker: &Maker<'_>, cells: &[(usize, &'a Cell)]) -> usize {
        let sheet = self.table.sheet;
        cells
            .iter()
            .map(|&(_, cell)| {
                let mut cost = 0;
                let shown = sheet.shown(cell);
                if cell.kind == Kind::Text
                    && shown.bytes().any(|b| b < 32 || matches!(b, b'"' | b'\\'))
                {
                    // The line may have collapsed white space completely.
                    cost += 3 * maker.quoted(shown);
                }
                // The displayed text is accounted for in the line, but a
                // rounded number may also carry its full precision in JSON.
                if cell.kind != Kind::Missing {
                    let stored = sheet.value(cell, self.book.dates);
                    if stored != shown {
                        cost += maker.count(&stored) + 5;
                    }
                }
                if !sheet.formulas.is_empty()
                    && (sheet.anchor(cell).is_some()
                        || sheet.formula(cell.row, cell.column).is_some())
                {
                    cost += 6;
                }
                cost
            })
            .sum()
    }

    fn formula(&self, maker: &Maker<'_>, formula: &Formula) -> usize {
        maker.quoted(self.table.sheet.expression(formula)) + FORMULA + self.cost
    }

    /// What the formulas of a row take in a packet. One that goes on from the row above, which the
    /// packet has as well, takes nothing.
    fn formulas(&self, maker: &Maker<'_>, cells: &[(usize, &'a Cell)], below: bool) -> usize {
        let sheet = self.table.sheet;
        if sheet.formulas.is_empty() {
            return 0;
        }
        let all = cells.iter();
        all.filter_map(|(_, cell)| sheet.formula(cell.row, cell.column))
            .filter(|formula| !below || !sheet.repeats(formula))
            .map(|formula| self.formula(maker, formula))
            .sum()
    }

    /// The sheet, the titles and what else stands above a line.
    fn above(&self, at: usize, under: &[Under]) -> String {
        let standing = match self.opens(at) {
            true => String::new(),
            false => self.standing(at, under[at - self.table.body]),
        };
        match standing.is_empty() {
            true => self.head.clone(),
            false => format!("{} › {standing}", self.head),
        }
    }

    /// The heading and the label above a line, unless the line has a label of its own or shows the one
    /// that is merged down to it. A question is said with its number above each part of its answers.
    fn standing(&self, at: usize, under: Under) -> String {
        let table = self.table;
        let line = &table.lines[at];
        let first = |at: usize| &table.lines[at].cells[..1];
        let label = under
            .label
            .filter(|_| cell_at(line, table.columns[0]).is_none());
        let label = label.map(|label| {
            let cells = first(label);
            if let Some(second) = under.second
                && let Some(cell) = cell_at(&table.lines[second], table.columns[1])
            {
                return [cells, std::slice::from_ref(cell)];
            }
            let shows = self.labelled(under, line)
                && flat(table.sheet.plain(&cells[0])).len() <= REPEAT
                && !self.is_loose(at);
            match self.apart(under, line) {
                Some(asked) if asked == label => [&[][..], table.lines[asked].cells],
                Some(asked) => [cells, table.lines[asked].cells],
                None if cells[0].kind == Kind::Text && !shows => [&[], cells],
                None => [&[][..]; 2],
            }
        });
        let texts = [under.section.map(|at| [&[][..], first(at)]), label];
        let texts = texts
            .into_iter()
            .flatten()
            .map(|cells| self.brief(cells.into_iter().flatten()));
        let texts = texts.filter(|text| !text.is_empty());
        texts.collect::<Vec<_>>().join(" › ")
    }

    /// The start of what these cells show, as long as a title can be.
    fn brief<'c>(&self, cells: impl Iterator<Item = &'c Cell>) -> String {
        let mut text = String::new();
        for cell in cells {
            if text.len() > TITLE {
                break;
            }
            if !text.is_empty() {
                text.push_str(" | ");
            }
            text.push_str(&clip(self.table.sheet.shown(cell), TITLE));
        }
        clip(&text, TITLE)
    }

    #[allow(clippy::too_many_arguments)]
    fn emit(
        &self,
        maker: &mut Maker<'_>,
        group: &[usize],
        names: &str,
        above: &str,
        under: &[Under],
        rows: &[Row<'a>],
        top: Top,
        cost: (usize, usize),
    ) {
        if (cost.0 > maker.size || 2 * cost.0 + cost.1 > maker.budget) && rows.len() == 1 {
            let about = self.about(&rows[0], under);
            return self.long(maker, group, &about, &rows[0], top);
        }
        let shown = rows.first().zip(rows.last()).map(|(a, b)| (a.row, b.row));
        let mut text = match shown.or_else(|| self.unfilled()) {
            Some((upper, lower)) => self.placed(above, group, upper, lower),
            None => above.to_owned(),
        };
        // Where each row starts.
        let mut starts = Vec::with_capacity(rows.len());
        if !names.is_empty() {
            text.push('\n');
            text.push_str(names);
        }
        for row in rows {
            text.push('\n');
            starts.push(text.len());
            text.push_str(&row.text);
        }
        if rows.is_empty() && cost.0 > maker.size && !maker.fits(&text) {
            // Titles and a header, with no data below them.
            text = maker
                .cut(&text, maker.size)
                .first()
                .map_or_else(String::new, |&part| part.to_owned());
        }
        if text.trim().is_empty() {
            return;
        }
        let over = (2 * cost.0 + cost.1).saturating_sub(maker.budget);
        let mut packet = self.packet(maker, group, rows, top, &text, over);
        packet.lead = text[..self.lead(&text)].to_owned();
        let first = top.header;
        let (index, mut units) = self.index(
            maker, group, names, above, under, rows, &starts, &text, first,
        );
        self.share(&mut units);
        packet.over.clone_from(&self.shared);
        packet.cost = (cost.0, 2 * cost.0 + cost.1);
        packet.index = Some(index);
        packet.units = units;
        packet.text = text;
        // Wait until grouping, display formats and the index projection
        // are known. Measuring only near the boundary avoids changing the
        // grouping of ordinary rows whose stored values already fit.
        let extra: usize = rows.iter().map(|r| self.extra(maker, &r.cells)).sum();
        packet.cost.1 += extra;
        if !rows.is_empty()
            && ((cost.0 >= maker.size && !maker.fits(&packet.text))
                || (packet.cost.1 > maker.budget && !maker.fits_row(self.book, &packet)))
        {
            if rows.len() == 1 {
                let about = self.about(&rows[0], under);
                return self.long(maker, group, &about, &rows[0], top);
            }
            let (first, last) = rows.split_at(rows.len() / 2);
            for (part, top) in [(first, top), (last, Top::default())] {
                let mut proof = 0;
                let mut size = 0;
                let head = self.above(part[0].at, under);
                for (i, row) in part.iter().enumerate() {
                    let below = i > 0 && part[i - 1].row + 1 == row.row;
                    size += row.cost;
                    proof += row.cost
                        + self.fields(&row.cells)
                        + self.formulas(maker, &row.cells, below);
                }
                size += maker.count(&head) + maker.count(names) + 12;
                self.emit(maker, group, names, &head, under, part, top, (size, proof));
            }
            return;
        }
        maker.packets.push(packet);
    }

    /// Adds the formulas behind the values of these cells. `over` is what the packet holds beyond
    /// the limit, which can only be when a single row has very long ones.
    fn program(
        &self,
        maker: &Maker<'_>,
        packet: &mut Packet,
        cells: impl Iterator<Item = &'a Cell>,
        mut over: usize,
    ) {
        let sheet = self.table.sheet;
        if sheet.formulas.is_empty() {
            return;
        }
        let mut groups =
            sheet.groups(cells.filter_map(|cell| sheet.formula(cell.row, cell.column)));
        let mut left_out = Vec::new();
        while over > 0
            && let Some((i, cost)) = groups
                .iter()
                .map(|group| self.formula(maker, group.formula))
                .enumerate()
                .max_by_key(|&(_, cost)| cost)
        {
            let group = groups.remove(i);
            left_out.push(range(group.first, group.last));
            over = over.saturating_sub(cost);
        }
        if let Some(first) = left_out.first() {
            let more = match left_out.len() {
                1 => String::new(),
                n => format!(" and of {} more places", n - 1),
            };
            packet.limitations.push(format!(
                "The formula of {first}{more} is too long for this packet."
            ));
        }
        if groups.is_empty() {
            return;
        }
        groups.sort_unstable_by_key(|group| group.first);
        let name = &self.book.sheets[self.sheet].name;
        let formulas: Vec<_> = groups
            .iter()
            .map(|group| {
                let mut entry = json!({
                    "cell": address(group.first.0, group.first.1),
                    "sheet": name,
                    "expression": format!("={}", sheet.expression(group.formula)),
                });
                if group.first != group.end() {
                    entry["range"] = json!(range(group.first, group.end()));
                }
                entry
            })
            .collect();
        packet.program = Some(json!({"mode": "static", "executed": false, "formulas": formulas}));
    }

    /// The first and the last row of the names in a table that nobody has filled in yet.
    fn unfilled(&self) -> Option<(u32, u32)> {
        let (header, lines) = (&self.table.header, &self.table.lines);
        let names = &lines[header.clone()];
        let ends = names.first().zip(names.last());
        ends.map(|(a, b)| (a.row, b.row))
            .filter(|_| header.end == lines.len())
    }

    /// The cells stand in the text, so that an answer can name them.
    fn placed(&self, above: &str, group: &[usize], upper: u32, lower: u32) -> String {
        let [first, last] = self.area(group, upper, lower);
        placed(above, self.lead(above), &range(first, last))
    }

    /// The first and the last cell of these rows.
    fn area(&self, group: &[usize], upper: u32, lower: u32) -> [(u32, u32); 2] {
        let columns = &self.table.columns;
        let (left, right) = (columns[group[0]], columns[group[group.len() - 1]]);
        [(upper, left), (lower, right)]
    }

    /// The part of a text that only names the sheet.
    fn lead(&self, text: &str) -> usize {
        let name = clip(&self.book.sheets[self.sheet].name, TITLE);
        match text.starts_with(&name) {
            true => name.len(),
            false => 0,
        }
    }

    /// A line about this table without the title of the sheet.
    fn nearer(&self, line: &str) -> String {
        let (sheet, rest) = line.split_at(self.lead(line));
        format!(
            "{sheet}{}",
            rest.strip_prefix(&*self.shared).unwrap_or(rest)
        )
    }

    /// Notes the title of the sheet in the units that begin with it.
    fn share(&self, units: &mut [Unit]) {
        if self.shared.is_empty() {
            return;
        }
        for unit in units {
            if unit.text[self.lead(&unit.text)..].starts_with(&self.shared) {
                unit.over.clone_from(&self.shared);
            }
        }
    }

    /// The cells that name the columns of a group.
    fn headers(&self, group: &[usize]) -> Vec<&'a Cell> {
        let table = self.table;
        let cells = table.headers().iter().flat_map(|line| line.cells);
        cells
            .filter(|cell| {
                // One further up can name more columns than these.
                let i = table.position(cell.column);
                table.columns.get(i) == Some(&cell.column) && group.binary_search(&i).is_ok()
            })
            .collect()
    }

    /// Titles and column names of which the passage has only the start, each in full in a passage
    /// of its own.
    fn notes(&self, maker: &mut Maker<'_>, cells: &[&'a Cell]) {
        let sheet = &self.book.sheets[self.sheet];
        let name = clip(&sheet.name, TITLE);
        for &cell in cells {
            if !lock(self.told).insert((cell.row, cell.column)) {
                continue;
            }
            let place = address(cell.row, cell.column);
            let value = sheet.shown(cell).trim();
            let head = format!("{name}!{place}");
            let taken = maker.count(&head) + 1;
            let texts = if maker.quoted(value) > maker.budget / 3 {
                let (head, room) = if taken * 3 > maker.size * 2 {
                    ("", maker.size)
                } else {
                    (head.as_str(), maker.size - taken)
                };
                maker
                    .cell_parts(value, sheet.plain(cell).trim(), room)
                    .into_iter()
                    .map(|v| {
                        let text = if head.is_empty() {
                            v.to_owned()
                        } else {
                            format!("{head}\n{v}")
                        };
                        (text, 0..1)
                    })
                    .collect()
            } else {
                maker.pack(&head, &[value.to_owned()])
            };
            let parts = texts.len();
            for (n, (text, _)) in texts.into_iter().enumerate() {
                let start = match text.split_once('\n') {
                    Some((head, _)) if head.ends_with(&place) => head.len() + 1,
                    _ => 0,
                };
                let piece = text[start..].to_owned();
                let mut evidence = json!({"id": maker.id(), "sheet": sheet.name, "range": place,
                    "role": "title"});
                if parts > 1 {
                    evidence["part"] = json!(n + 1);
                    evidence["parts"] = json!(parts);
                }
                let cost = maker.count(&text);
                let mut packet = Packet {
                    category: "data",
                    kind: "row",
                    context: vec![sheet.name.clone()],
                    evidence: vec![evidence],
                    sheet: Some(sheet.name.clone()),
                    cells: vec![self.book.refer(self.sheet, cell, None)],
                    nodes: vec![self.node()],
                    units: maker.units(&text, &name, &[(piece.clone(), start..text.len())]),
                    lead: text[..self.lead(&text)].to_owned(),
                    cost: (cost, 3 * cost + CELL),
                    text,
                    ..Default::default()
                };
                if let Some(area) = sheet.merge(cell) {
                    let area = range(area.start, area.end);
                    packet.data.insert("merged".into(), json!([area]));
                }
                if n == 0 {
                    let formula = sheet.formula(cell.row, cell.column);
                    packet.cost.1 += formula.map_or(0, |formula| self.formula(maker, formula));
                    let over = packet.cost.1.saturating_sub(maker.budget);
                    self.program(maker, &mut packet, std::iter::once(cell), over);
                }
                if parts > 1 {
                    packet.part = Some(self.book.untagged(piece));
                    // Parts of one text stay apart, as their evidence is the same cell.
                    packet.cost.1 = maker.budget;
                }
                maker.packets.push(packet);
            }
        }
    }

    /// The sheet as context.
    fn node(&self) -> Value {
        let sheet = &self.book.sheets[self.sheet].name;
        let source = json!({"sheet": sheet});
        node(&self.sheet_id, "sheet", sheet, "native", source)
    }

    /// The evidence for a text with these rows. The first passage of a table also answers for its
    /// titles, and the first one of a group of columns for their names. `over` is what the packet
    /// holds beyond the limit.
    fn packet(
        &self,
        maker: &mut Maker<'_>,
        group: &[usize],
        rows: &[Row<'a>],
        top: Top,
        text: &str,
        over: usize,
    ) -> Packet {
        let table = self.table;
        let sheet = &self.book.sheets[self.sheet].name;
        let header: Vec<_> = table.headers().iter().map(|line| line.row + 1).collect();
        let (mut cells, mut evidence) = (Vec::new(), Vec::new());
        if let (Some(upper), Some(lower)) = (rows.first(), rows.last()) {
            let (left, right) = (group[0], group[group.len() - 1]);
            let mut place = json!({"id": maker.id(), "sheet": sheet,
                "range": range((upper.row, table.columns[left]), (lower.row, table.columns[right])),
                "table": self.range});
            if !header.is_empty() {
                place["header_rows"] = json!(header);
            }
            if right - left + 1 != group.len() {
                let columns: Vec<_> = group.iter().map(|&i| letters(table.columns[i])).collect();
                place["columns"] = json!(columns);
            }
            evidence.push(place);
        } else if let Some((upper, lower)) = self.unfilled() {
            let [first, last] = self.area(group, upper, lower);
            evidence.push(
                json!({"id": maker.id(), "sheet": sheet, "range": range(first, last),
                "table": self.range, "header_rows": header}),
            );
        }
        let titles = if top.titles {
            table.titles.as_slice()
        } else {
            &[]
        };
        let headers = if top.header {
            self.headers(group)
        } else {
            Vec::new()
        };
        let mut merged = Vec::new();
        let mut area = |cell: &Cell| {
            let area = table.sheet.merge(cell);
            merged.extend(area.map(|area| Value::from(range(area.start, area.end))));
        };
        let (above, cut): (Vec<_>, Vec<_>) =
            titles.iter().copied().chain(headers).partition(|cell| {
                let shown = table.sheet.shown(cell);
                let says = |shown: &str| {
                    text.contains(&flat(shown)) || text.contains(&clip(shown, usize::MAX))
                };
                maker.quoted(shown) <= maker.budget / 3
                    && (says(shown) || self.book.tagged && says(table.sheet.plain(cell)))
            });
        self.notes(maker, &cut);
        for cell in &above {
            area(cell);
            cells.push(self.book.refer(self.sheet, cell, None));
        }
        if top.titles {
            let mut places: Vec<(u32, u32, u32)> = Vec::new();
            for cell in &table.titles {
                match places.last_mut() {
                    Some((row, _, right)) if *row == cell.row => *right = cell.column,
                    _ => places.push((cell.row, cell.column, cell.column)),
                }
            }
            for (row, left, right) in places {
                evidence.push(json!({"id": maker.id(), "sheet": sheet,
                    "range": range((row, left), (row, right)), "role": "title"}));
            }
        }
        if evidence.is_empty() {
            evidence.push(json!({"id": maker.id(), "sheet": sheet, "range": self.range}));
        }
        for row in rows {
            cells.extend(row.cells.iter().map(|&(i, cell)| {
                let name = (!table.names[i].is_empty() && !row.loose)
                    .then(|| group.partition_point(|&g| g < i));
                area(cell);
                self.book.refer(self.sheet, cell, name)
            }));
        }
        let mut data = Map::new();
        if !merged.is_empty() {
            data.insert("merged".into(), merged.into());
        }
        let source = json!({"sheet": sheet, "range": self.range});
        let nodes = vec![
            self.node(),
            match self.titles.last() {
                Some(title) => node(&self.table_id, "grid", title, "native", source),
                None => {
                    let title = format!("{sheet}!{}", self.range);
                    node(&self.table_id, "grid", &title, "grid", source)
                }
            },
        ];
        let mut context = vec![sheet.clone()];
        context.extend(self.over.iter().chain(&self.titles).cloned());
        let mut packet = Packet {
            category: "data",
            kind: "row",
            context,
            evidence,
            sheet: Some(sheet.clone()),
            cells,
            names: (group.iter())
                .map(|&i| self.book.untagged(table.name(i, NAME)))
                .collect(),
            data,
            nodes,
            ..Default::default()
        };
        let cells = rows
            .iter()
            .flat_map(|row| &row.cells)
            .map(|&(_, cell)| cell);
        self.program(maker, &mut packet, above.into_iter().chain(cells), over);
        packet
    }

    /// A row that does not fit in one passage: each value with the name of its column, and a long
    /// text in parts.
    fn long(
        &self,
        maker: &mut Maker<'_>,
        group: &[usize],
        above: &str,
        row: &Row<'a>,
        mut top: Top,
    ) {
        let table = self.table;
        let sheet = &self.book.sheets[self.sheet];
        if top.header {
            // The names of columns that are empty here would stand nowhere else.
            let mut names = self.headers(group);
            let filled = |column| {
                let own = |&(i, _): &(usize, _)| table.columns[i];
                row.cells.binary_search_by_key(&column, own).is_ok()
            };
            names.retain(|cell| !filled(cell.column));
            self.notes(maker, &names);
        }
        let mut head = above.to_owned();
        if let Some(&(i, key)) = row.cells.first()
            && i < table.labels
            && row.cells.len() > 1
            && sheet.plain(key).len() <= REPEAT
        {
            head.push_str(" › ");
            head.push_str(&flat(sheet.shown(key)));
        }
        let mut taken = maker.count(&head) + 13;
        if taken * 2 > maker.size {
            (head, taken) = (String::new(), 0);
        }
        let room = maker.size - taken;
        // The text and its words to search for, the cells it comes from, and the part of a cell that is
        // too long for one passage.
        type Ready<'a> = (
            [String; 2],
            Vec<(usize, &'a Cell)>,
            Option<(String, usize, usize)>,
        );
        let mut ready: Vec<Ready<'a>> = Vec::new();
        let both = |i| {
            let name = table.name(i, NAME);
            [self.book.untagged(name.clone()), self.book.typed(name)]
        };
        let (mut texts, mut cells, mut used) = (<[String; 2]>::default(), Vec::new(), 0);
        let mut metadata = 0;
        for &(i, cell) in &row.cells {
            let mut names = both(i);
            let mut named = maker.count(&names[0]) + 2;
            if names[0].is_empty() || named * 2 > room || row.loose {
                (names, named) = (Default::default(), 0);
            } else {
                names.iter_mut().for_each(|name| name.push_str(": "));
            }
            let value = sheet.shown(cell).trim();
            let cost = named + maker.count(value) + 1;
            let fields = self.fields(&[(i, cell)]) + self.extra(maker, &[(i, cell)]);
            if used > 0
                && (used + cost > room
                    || 3 * (used + cost) + 2 * taken + metadata + fields > maker.budget)
            {
                ready.push((std::mem::take(&mut texts), std::mem::take(&mut cells), None));
                used = 0;
                metadata = 0;
            }
            if cost > room || 3 * cost + 2 * taken + fields > maker.budget {
                let pieces = maker.cell_parts(value, sheet.plain(cell).trim(), room - named);
                let count = pieces.len();
                ready.extend(pieces.into_iter().enumerate().map(|(n, piece)| {
                    let part = Some((piece.to_owned(), n + 1, count));
                    let texts = names.each_ref().map(|name| format!("{name}{piece}"));
                    (texts, vec![(i, cell)], part)
                }));
                continue;
            }
            for (text, name) in texts.iter_mut().zip(&names) {
                if !text.is_empty() {
                    text.push('\n');
                }
                text.push_str(name);
                text.push_str(value);
            }
            cells.push((i, cell));
            used += cost;
            metadata += fields;
        }
        if !texts[0].is_empty() {
            ready.push((texts, cells, None));
        }
        for ([body, words], cells, part) in ready {
            let columns: Vec<_> = cells.iter().map(|&(i, _)| i).collect();
            let one = Row {
                at: row.at,
                row: row.row,
                text: String::new(),
                cost: 0,
                proof: 0,
                places: Vec::new(),
                cells,
                loose: row.loose,
            };
            let text = match head.is_empty() {
                true => body.clone(),
                false => format!("{}\n{body}", self.placed(&head, &columns, row.row, row.row)),
            };
            let extra = if part.is_some() {
                0
            } else {
                self.extra(maker, &one.cells)
            };
            let proof = self.fields(&one.cells) + extra + self.formulas(maker, &one.cells, false);
            let used = 3 * maker.quoted(&body) + 2 * taken + proof;
            let over = used.saturating_sub(maker.budget);
            // The parts of a long text have its formula and the name of its column once.
            let again = part.as_ref().is_some_and(|&(_, n, _)| n > 1);
            let header = top.header && !again;
            let mut packet = self.packet(
                maker,
                &columns,
                &[one],
                Top { header, ..top },
                &text,
                if again { 0 } else { over },
            );
            top.titles = false;
            if let Some((piece, n, count)) = part {
                packet.evidence[0]["part"] = json!(n);
                packet.evidence[0]["parts"] = json!(count);
                packet.part = Some(self.book.untagged(piece));
            }
            if again {
                packet.program = None;
            }
            packet.text = text;
            let mut at = packet.text.len() - body.len();
            if words != body {
                packet.index = Some(format!("{}{words}", &packet.text[..at]));
            }
            let lines: Vec<_> = body
                .split('\n')
                .zip(words.split('\n'))
                .map(|(line, words)| {
                    let start = at;
                    at += line.len() + 1;
                    (words.to_owned(), start..start + line.len())
                })
                .collect();
            packet.units = maker.units(&packet.text, &head, &lines);
            if packet.index.is_some() {
                // A line that is longer than a unit was cut as it stands in the passage.
                let names = columns.iter().map(|&i| both(i));
                for [name, words] in names.filter(|[name, words]| name != words) {
                    let line = format!("\n{name}: ");
                    for unit in &mut packet.units {
                        let at = match unit.text.starts_with(&line[1..]) {
                            true => Some(0),
                            false => unit.text.find(&line).map(|at| at + 1),
                        };
                        if let Some(at) = at {
                            unit.text.replace_range(at..at + name.len(), &words);
                        }
                    }
                }
            }
            packet.lead = packet.text[..self.lead(&packet.text)].to_owned();
            self.share(&mut packet.units);
            packet.over.clone_from(&self.shared);
            let cost = maker.count(&packet.text);
            packet.cost = (cost, maker.budget);
            maker.packets.push(packet);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn previews_equal_the_normalized_whole_text_up_to_the_limit() {
        // Reference implementation deliberately normalizes the entire value.
        fn reference(text: &str, most: usize) -> String {
            let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
            if text.len() <= most {
                return text;
            }
            let end = text.floor_char_boundary(most);
            let end = text[..end]
                .rfind(' ')
                .filter(|&i| i > most / 2)
                .unwrap_or(end);
            format!("{}…", &text[..end])
        }
        let mut seed = 2357u32;
        let mut next = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            seed as usize
        };
        let parts = [
            "Über", "\r\n", "普通", "\t", "    ", "  ", "\u{2003}", "é", "📐", "Mass", "\n",
        ];
        for _ in 0..10_000 {
            let n = next() % 100;
            let text = (0..n)
                .map(|_| parts[next() % parts.len()])
                .collect::<String>();
            let most = next() % 200;
            assert_eq!(clip(&text, most), reference(&text, most));
        }
        let text = "a".repeat(1 << 20);
        assert_eq!(clip(&text, 60), reference(&text, 60));
        let padded = format!("{}Revenue{}(USD thousand)", " ".repeat(400), " ".repeat(40));
        assert_eq!(clip(&padded, 22), "Revenue (USD thousand)");
    }
}
