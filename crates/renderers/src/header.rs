//! Which rows of a table name its columns.
//!
//! A title and notes often stand above the names, and the names can take several rows. What the
//! cells show has to tell: a name is a text, or a year or date above numbers.
use crate::Looks;
use doctwill_core::{Merge, Shown, is_currency};
use std::cmp::Ordering;
use std::collections::HashMap;
use std::ops::Range;

/// Rows to look at. Notes above a header and the first values below it are among them.
const SAMPLE: usize = 64;
/// A header has at most this many rows.
const DEPTH: usize = 8;
/// Names reach down over so many rows more than the other names beside them, at most.
const REACH: usize = 3;
/// Whether the names look like the values below them shows in the first rows.
const LOOKS: usize = 16;
/// The names of columns are rarely longer than this, and a shorter text with a full stop can be one.
const SENTENCE: usize = 60;
/// Rows of sums or codes above the names, at most.
const SUMS: usize = 3;
/// A text stands out from its column where a value would do so in one of this many columns, or in fewer.
const CHANCE: usize = 8;
/// A text that is longer than this explains something, and is no code.
const LONG: usize = 40;
/// A single word above such texts is not longer than this.
const WORD: usize = 20;
/// A text that is longer than this names nothing, but for a question above at least so many short answers.
const NAME: usize = 200;
const ANSWERS: usize = 4;
/// A text that counts on from the one beside it, as a time or a date does, is not longer than this.
const COUNTS: usize = 32;
/// The rows below the names that are cut like them, where rows further down are cut in other places.
const FIT: usize = 4;
/// The minutes after which a clock shows the same time.
const HALF_DAY: u64 = 12 * 60;

/// Only mark lower tiers when a named span divides into named children
/// at every step. A title, a merged body row or an empty group cannot do so.
pub(super) fn group_depth(rows: &[Vec<String>], merges: &[Merge], width: usize) -> Option<usize> {
    let top = merges.iter().take_while(|m| m.row == 1);
    // One merged label starting at the left, beside a code or a date,
    // may be a title even when it stops short of the right edge.
    if !top.clone().any(|m| m.colspan > 1 && m.column > 1)
        || top.clone().any(|m| m.colspan == width)
    {
        return None;
    }
    let lines = Lines::new(&rows[..rows.len().min(SAMPLE)], merges);
    let first = lines.cells.iter().position(|line| line.len() > 1)?;
    let tiers = lines.header(first);
    let depth = tiers.end;
    if tiers.start != 0
        || depth < 2
        || depth >= rows.len()
        || lines.cells[..depth].iter().any(Vec::is_empty)
    {
        return None;
    }
    // A two-row corner next to groups already identifies both tiers
    // for a reader of the HTML. Keep that representation.
    if depth == 2 {
        if top.clone().any(|m| m.column == 1 && m.rowspan == 2) {
            return None;
        }
        // A code, duration or price beside labels in another panel is
        // still a record. A year can name a column of amounts.
        if lines
            .own(1)
            .iter()
            .any(|cell| cell.kind != Shown::Year && lines.text(cell).contains(char::is_numeric))
        {
            return None;
        }
    }
    let mut divides = vec![false; depth - 1];
    let mut parent = vec![None; width];
    for (id, m) in merges.iter().take_while(|m| m.row <= depth).enumerate() {
        let end = m.row + m.rowspan - 1;
        if end > depth {
            return None;
        }
        let left = m.column - 1;
        // A child crossing between groups would acquire the wrong name.
        let above = parent.get_mut(left..left + m.colspan)?;
        if above.iter().any(|p| *p != above[0]) {
            return None;
        }
        above.fill(Some(id));
        if end < depth && m.colspan > 1 && !rows[m.row - 1].get(left)?.trim().is_empty() {
            let children = rows[end].get(left..left + m.colspan)?;
            // Without a deeper tier to distinguish the children, a
            // repeated placeholder cannot name every column of a group.
            if depth == 2 {
                let mut names = children.iter().map(|s| s.trim()).filter(|s| !s.is_empty());
                if let Some(first) = names.next()
                    && names.next() == Some(first)
                    && names.all(|s| s == first)
                {
                    return None;
                }
            }
            if children
                .iter()
                .enumerate()
                // With only one division, require a change of role in two
                // sibling columns: labels over amounts, not fields like
                // those below. More tiers already prove nested groups.
                .filter(|(j, v)| {
                    !v.trim().is_empty()
                        && (depth > 2
                            || lines.values[depth].get(left + j) == Some(&Some(Shown::Number)))
                })
                .take(2)
                .count()
                == 2
            {
                divides[end - 1] = true;
            }
        }
    }
    divides.into_iter().all(|v| v).then_some(depth)
}

/// The rows of a header that begins with titles as wide as the table: the titles and one or two rows
/// of names. Only names above two columns of values count, as no form with labels and answers has.
pub(super) fn titled_depth(rows: &[Vec<String>], merges: &[Merge], width: usize) -> Option<usize> {
    let lines = Lines::new(&rows[..rows.len().min(SAMPLE)], merges);
    let first = lines.cells.iter().position(|line| line.len() > 1)?;
    let title = |line: &Vec<Cell>| match line[..] {
        [cell] => cell.column == 0 && cell.right + 1 == width && cell.bottom == cell.top,
        _ => false,
    };
    if width < 3 || !(1..=3).contains(&first) || !lines.cells[..first].iter().all(title) {
        return None;
    }
    let names = lines.header(first);
    if names.start != first || names.len() > 2 || names.end + 1 >= lines.cells.len() {
        return None;
    }
    let above = lines.above(names.end - 1, names.end);
    let named = above.filter(|(_, what)| *what == Above::Name).count();
    (named >= 2).then_some(names.end)
}

#[derive(Clone, Copy)]
struct Cell {
    column: usize,
    /// The last column that it covers, and its first and last row.
    right: usize,
    top: usize,
    bottom: usize,
    kind: Shown,
    /// Whether it is a letter such as `X` or `[c]`, which can stand in the place of a number.
    letter: bool,
}

impl Cell {
    fn spans(&self) -> bool {
        self.right > self.column
    }
}

/// Names behind a merged group of columns, which itself ends before them. They belong to it where they come
/// again behind another one that divides alike, as `Total` behind 2023 and behind 2024 with `Boats` and
/// `Ropes` below each. Nothing else would tell them apart.
#[derive(Default)]
pub struct Behind<'a> {
    /// The groups by their columns, each with the texts of the first name below it.
    groups: Vec<(usize, Vec<&'a str>)>,
    /// The names, each with the place of its group among these, its column and its texts.
    names: Vec<(usize, usize, Vec<&'a str>)>,
}

impl<'a> Behind<'a> {
    pub fn group(&mut self, column: usize, first: Vec<&'a str>) {
        self.groups.push((column, first));
    }

    /// A name behind the last group.
    pub fn name(&mut self, column: usize, texts: Vec<&'a str>) {
        if let Some(group) = self.groups.len().checked_sub(1) {
            self.names.push((group, column, texts));
        }
    }

    /// The columns of the groups and of the names that belong to them.
    pub fn again(&self) -> Vec<(usize, usize)> {
        let words = |texts: &[&'a str]| -> Vec<&'a str> {
            texts
                .iter()
                .flat_map(|text| text.split_whitespace())
                .collect()
        };
        // Groups that divide alike have the place of the first one of them.
        let (mut firsts, mut alike) = (HashMap::new(), HashMap::new());
        for &(group, ..) in &self.names {
            alike
                .entry(group)
                .or_insert_with(|| match words(&self.groups[group].1) {
                    first if first.is_empty() => group,
                    first => *firsts.entry(first).or_insert(group),
                });
        }
        let names = self.names.iter();
        let keys: Vec<_> = names
            .map(|(group, _, texts)| (alike[group], words(texts)))
            .collect();
        let mut seen = HashMap::new();
        for ((group, ..), key) in self.names.iter().zip(&keys) {
            let (first, several) = seen.entry(key).or_insert((group, false));
            *several |= *first != group;
        }
        let names = self.names.iter().zip(&keys);
        let again = names.filter(|(_, key)| !key.1.is_empty() && seen[key].1);
        again
            .map(|((group, column, _), _)| (self.groups[*group].0, *column))
            .collect()
    }
}

/// A text beside a name that is merged down.
pub struct Beside {
    pub column: usize,
    /// Whether it covers several columns.
    pub spans: bool,
    pub kind: Shown,
    /// Whether it only counts an item of a list.
    pub item: bool,
}

/// How many of these rows hold names, where one name at their left is merged down over all of them, and
/// what data begin below them, if any do. The name can be the label of a group, too, which stands beside
/// the names and beside data: numbers below the words of their own column, two rows with words below
/// words, or the items of a list. One row of words below words holds units or parts of a name.
pub fn names_beside(rows: &[Vec<Beside>]) -> (usize, Option<Shown>) {
    let mut named: HashMap<usize, Shown> = HashMap::new();
    for (at, row) in rows.iter().enumerate() {
        let below_words = |row: &[Beside], kind: Shown| {
            let below = row.iter().filter(|text| {
                let name = named.get(&text.column);
                text.kind == kind && name.is_some_and(|&name| name != Shown::Number)
            });
            2 * below.count() >= row.len().max(1)
        };
        let words = |at: usize| {
            rows.get(at)
                .is_some_and(|row| below_words(row, Shown::Text))
        };
        if below_words(row, Shown::Number) {
            return (at, Some(Shown::Number));
        }
        // Words stand beside the sign of an item, no amount as in `0.5 | 1 | 2.5`.
        let words_of = |text: &Beside| text.kind == Shown::Text && !text.item;
        let item = matches!(&row[..], [sign, text, ..] if at > 0 && sign.item && words_of(text));
        if item || words(at) && words(at + 1) {
            return (at, Some(Shown::Text));
        }
        let own = row.iter().filter(|text| !text.spans);
        named.extend(own.map(|text| (text.column, text.kind)));
    }
    (rows.len(), None)
}

/// Whether the cells below a text over several columns are the digits of one number and name nothing. A
/// form can have a cell for each digit, and its rows further down are cut in other places: in most of
/// them a cell takes in several of the digits, but not all, and what stands beside them. `further` gives
/// the first and the last column of the cells in these rows.
pub fn are_digits<R: Iterator<Item = (usize, usize)>>(
    (first, last): (usize, usize),
    below: impl Iterator<Item = Shown>,
    further: impl Iterator<Item = R>,
) -> bool {
    let (numbers, all) = below.fold((0, 0), |(numbers, all), kind| {
        (numbers + usize::from(kind == Shown::Number), all + 1)
    });
    if 2 * numbers <= all {
        return false;
    }
    let inner = |column: usize| (first + 1..last).contains(&column);
    let (mut other, mut same) = (0, 0);
    for row in further {
        let (cut, begins) = row.fold((false, false), |(cut, begins), (left, right)| {
            let across = left < first && inner(right) || right > last && inner(left);
            (cut || across, begins || (first..=last).contains(&left))
        });
        other += usize::from(cut);
        same += usize::from(begins && !cut);
    }
    other > same
}

/// A cell of a line above the names of columns, or one of these names.
pub struct Head<'a> {
    pub column: usize,
    /// The last column that it covers.
    pub right: usize,
    /// Whether it reaches down to the next line.
    pub tall: bool,
    pub text: &'a str,
}

/// Whether merged cells of a line divide into the names below it, also where numbers stand among them,
/// as in `Physics | 1250 | Chemistry | 980`: each one begins and ends where names do. The names are the
/// same below two of them, or one beside them reaches down to the names. Numbers over several names
/// count on, as the days `8 | 9` do, and others are values.
pub fn heads_above(line: &[Head], names: &[Head]) -> bool {
    let mut groups: Vec<(&Head, &[Head])> = Vec::new();
    for head in line
        .iter()
        .filter(|head| head.right > head.column && !head.tall)
    {
        let from = names.partition_point(|name| name.column < head.column);
        let upto = names.partition_point(|name| name.column <= head.right);
        let under = &names[from..upto];
        let ends = under.first().zip(under.last());
        let ends = ends.map(|(first, last)| (first.column, last.right));
        let words = |name: &Head| name.text.contains(char::is_alphanumeric);
        if under.len() < 2 || ends != Some((head.column, head.right)) || !under.iter().all(words) {
            return false;
        }
        groups.push((head, under));
    }
    let names = |head: &Head| !matches!(Shown::of(head.text), Shown::Number | Shown::Nothing);
    let same = |pair: &&[(&Head, &[Head])]| {
        let ((head, a), (next, b)) = (pair[0], pair[1]);
        a.len() == b.len()
            && (names(head) && names(next) || follows(head.text, next.text).is_some())
            && a.iter().zip(b).all(|(a, b)| alike(a.text, b.text))
    };
    let again = groups.windows(2).filter(same).count();
    let tall = line.iter().any(|head| head.tall);
    // Values such as `0 | 0 | none | none` tell no groups apart.
    let mut texts: Vec<_> = groups.iter().map(|(head, _)| head.text).collect();
    texts.sort_unstable();
    let differ = texts.windows(2).all(|pair| pair[0] != pair[1]);
    !groups.is_empty() && differ && (tall || again > 0 && 2 * again + 1 >= groups.len())
}

/// Whether a line holds nothing but merged cells side by side that divide the names of columns up to the
/// last one, so that not even an empty row parts them from these. The first names, which are those of the
/// labels, stand beside them, or the names below a group come again below the next one.
pub fn groups_above(line: &[Head], names: &[Head]) -> bool {
    let (Some(first), Some(last)) = (names.first(), names.last()) else {
        return false;
    };
    let under = |head: &Head| {
        let from = names.partition_point(|name| name.column < head.column);
        &names[from..names.partition_point(|name| name.column <= head.right)]
    };
    let divides = |head: &Head| {
        let under = under(head);
        let ends = under.first().zip(under.last());
        under.len() > 1
            && ends.is_some_and(|(a, b)| (a.column, b.right) == (head.column, head.right))
            && !matches!(Shown::of(head.text), Shown::Number | Shown::Nothing)
    };
    let words = |name: &Head| name.text.contains(char::is_alphabetic);
    let again = |pair: &[Head]| {
        let (a, b) = (under(&pair[0]), under(&pair[1]));
        a.len() == b.len() && a.iter().zip(b).all(|(a, b)| alike(a.text, b.text))
    };
    line.len() > 1
        && line.iter().all(divides)
        && names.iter().all(words)
        && line
            .windows(2)
            .all(|pair| pair[1].column == pair[0].right + 1)
        && line[line.len() - 1].right == last.right
        && (line[0].column > first.column || line.windows(2).all(again))
}

/// Whether numbers in a line above the names count on from one name to the next, three or more, as
/// `1 | 2 | 3 | Total` does. The line has nothing but these and words, each above a name with letters.
/// Right below other names, `above`, they are values, unless these are groups that divide into them. The
/// numbers of all columns from the first one on tell nothing, but groups can stand above them.
pub fn numbers_above(above: &[Head], line: &[Head], names: &[Head]) -> bool {
    let named = |head: &Head| {
        let at = names.binary_search_by_key(&head.column, |name| name.column);
        at.is_ok_and(|at| names[at].text.contains(char::is_alphabetic))
    };
    let numbers = line.iter().filter(|head| whole(head.text).is_some());
    let numbers: Vec<_> = numbers.collect();
    let count = numbers.windows(2).all(|pair| {
        pair[1].column == pair[0].right + 1 && follows(pair[0].text, pair[1].text).is_some()
    });
    let words = |head: &Head| {
        whole(head.text).is_some()
            || !matches!(Shown::of(head.text), Shown::Number | Shown::Nothing)
    };
    // The days of a calendar have entries above some of them.
    let grouped = |number: &&Head| {
        let at = above.partition_point(|head| head.column <= number.column);
        let group = at.checked_sub(1).map(|at| &above[at]);
        group.is_some_and(|group| {
            group.right >= number.right
                && group.column + (number.right - number.column) < group.right
        })
    };
    let columns = || numbers.len() == names.len() && whole(line[0].text) == Some(1);
    let place = match above.len() {
        0 | 1 => !columns(),
        _ => numbers.iter().all(grouped),
    };
    numbers.len() > 2
        && count
        && place
        && (line.iter()).all(|head| (head.tall || named(head)) && words(head))
}

/// Whether a line above the names has the labels and answers of a form: it begins in the first column,
/// `left`, nothing in it reaches down to the names, and one of these stands across the border of two of
/// its cells. Groups of columns end where names do.
pub fn form_above(line: &[Head], names: &[Head], left: usize) -> bool {
    let across = |name: &Head| {
        let from = line.partition_point(|cell| cell.right < name.column);
        let upto = line.partition_point(|cell| cell.column <= name.right);
        upto > from + 1 && line[from].column < name.column && line[upto - 1].right > name.right
    };
    line.first().is_some_and(|cell| cell.column == left)
        && line.iter().all(|cell| !cell.tall)
        && names.iter().any(across)
}

/// How many cells at the start of a line of groups tell about the whole table instead: a label and its
/// value, as in `District | 14 | Named in 2024 | Named in 2025`, each above one name. Beside groups with
/// numbers of their own such a number can be theirs.
pub fn fields_beside(line: &[Head]) -> usize {
    let [name, value, groups @ ..] = line else {
        return 0;
    };
    let kind = |head: &Head| Shown::of(head.text);
    let words = |head: &Head| !matches!(kind(head), Shown::Number | Shown::Nothing);
    let one = |head: &Head| head.right == head.column && !head.tall;
    let asks = |head: &Head| label(head.text) == Some(Label::Alone);
    let answers = asks(name) && !asks(value) || words(name) && kind(value) == Shown::Number;
    let group = |head: &Head| head.right > head.column && words(head);
    let whole = one(name) && one(value) && answers && !groups.is_empty();
    2 * usize::from(whole && groups.iter().all(group))
}

/// Whether a text only counts an item of a list, as `a.`, `(2)`, `iv)` and a dash do.
pub fn counts_item(text: &str) -> bool {
    let text = text.trim();
    let numeral = |part: &str| {
        let one = |c: char| c.is_alphabetic() && part.chars().nth(1).is_none();
        let roman = |c: char| matches!(c.to_ascii_lowercase(), 'i' | 'v' | 'x');
        // A year with a dot can be a name.
        part.len() < 4 && part.chars().all(|c| c.is_ascii_digit())
            || part.chars().all(roman)
            || part.chars().all(one)
    };
    let signs = |c: char| matches!(c, '.' | '(' | ')');
    let mut parts = text.split(signs).filter(|part| !part.is_empty());
    match text.contains(signs) {
        true => parts.clone().next().is_some() && parts.all(numeral),
        false => matches!(text, "-" | "–" | "—" | "•" | "·" | "▪" | "*"),
    }
}

/// The cell that covers a column.
fn over(line: &[Cell], column: usize) -> Option<&Cell> {
    let at = line.partition_point(|cell| cell.right < column);
    line.get(at).filter(|cell| cell.column <= column)
}

/// The first rows of a table, as they arrive.
#[derive(Default)]
pub struct Header {
    rows: Vec<Vec<String>>,
}

impl Header {
    /// How many rows at the top it looks at.
    pub const ROWS: usize = SAMPLE;
    /// Of so many it asks how they look.
    pub const LOOKS: usize = LOOKS;

    /// Keeps a row while it can be part of the header or tell where it ends.
    pub fn row<'a>(&mut self, fields: impl Iterator<Item = &'a str>) {
        if self.rows.len() < Self::ROWS {
            self.rows.push(fields.map(str::to_owned).collect());
        }
    }

    /// Whether the first row holds values and no names, as `1. | Which rope?` does above `2. | Which boat?`.
    pub fn starts_with_values(&self, merges: &[Merge]) -> bool {
        !self.rows.is_empty() && Lines::new(&self.rows, merges).holds_values(0, false)
    }

    /// The name of each column, and the rows that hold the names, counted from one. Without such
    /// rows the first one with several cells stands in. `declared` is the number of rows that the
    /// file itself calls a header. The merged ranges are in reading order. `looks` is asked only
    /// where the texts leave it open whether a row is one of names.
    pub fn read(
        mut self,
        merges: &[Merge],
        declared: usize,
        looks: Option<Looks>,
    ) -> (Vec<String>, Vec<usize>) {
        let lines = Lines::new(&self.rows, merges);
        let Some(first) = lines.cells.iter().position(|line| line.len() > 1) else {
            return (self.rows.into_iter().next().unwrap_or_default(), Vec::new());
        };
        let rows = match declared.min(self.rows.len()) {
            count if count > first => {
                // A file can mark only the first of the rows that its merged cells tie together.
                let last = (first..count).find_map(|row| lines.tied(row, merges));
                first..last.map_or(count, |last| count.max(last + 1))
            }
            _ => {
                let mut rows = lines.found(first, merges);
                let top = if rows.is_empty() { first } else { rows.start };
                let line = &lines.cells[top];
                if line
                    .iter()
                    .all(|cell| cell.top == top && cell.bottom == top)
                    && doctwill_core::titles::form_line(line.iter().map(|cell| lines.text(cell)))
                {
                    let next = top + 1;
                    rows = if lines.cells.get(next).is_some_and(|line| {
                        line.len() > 1
                            && !doctwill_core::titles::form_line(
                                line.iter().map(|cell| lines.text(cell)),
                            )
                    }) {
                        let below = lines.found(next, merges);
                        below.start.max(next)..below.end.max(next)
                    } else {
                        0..0
                    };
                }
                // Without looks, as in a sheet, blank rows can part the names from their values.
                match looks.is_none_or(|looks| lines.set_apart(&rows, looks)) {
                    true => rows,
                    false => 0..0,
                }
            }
        };
        let rows = lines.reached(rows);
        let filled: Vec<_> = (rows.clone().filter(|&row| !lines.cells[row].is_empty()))
            .map(|row| row + 1)
            .collect();
        let names = match filled[..] {
            [] => self.rows.swap_remove(first),
            [row] if merges.is_empty() => self.rows.swap_remove(row - 1),
            _ => lines.names(rows),
        };
        (names, filled)
    }
}

/// What a row has above a column of values.
#[derive(Clone, Copy, PartialEq)]
enum Above {
    Name,
    /// A name for this column and its neighbours.
    Group,
    /// The same kind of value.
    Value,
    Nothing,
}

#[derive(PartialEq)]
enum Label {
    /// `Unit:`
    Alone,
    /// `Unit: kg`
    WithValue,
}

/// Whether a colon makes a text a label. The one in `12:30` does not.
fn label(text: &str) -> Option<Label> {
    let colon = |c: char| matches!(c, ':' | '：');
    let name = text.trim_end_matches(colon);
    if name.len() < text.len() {
        return Some(Label::Alone);
    }
    let digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
    let calls = |(at, sign): (usize, &str)| {
        !digit(text[..at].chars().last()) || !digit(text[at + sign.len()..].chars().next())
    };
    (text.match_indices(colon).any(calls)).then_some(Label::WithValue)
}

/// Whether two texts are the same up to the numbers and blanks in them, such as `Page 4` and `Page12`.
fn alike(a: &str, b: &str) -> bool {
    folded(a).eq(folded(b))
}

/// Whether a text lists several amounts, with dashes for those that are missing and signs of a currency.
fn lists_amounts(text: &str) -> bool {
    let mut words = text.split_whitespace().map(|word| (word, Shown::of(word)));
    let amount = |(word, kind): (&str, Shown)| {
        matches!(kind, Shown::Number | Shown::Nothing) || is_currency(word)
    };
    text.contains(char::is_whitespace) && words.all(amount)
}

/// Whether a text stands in brackets.
fn in_brackets(text: &str) -> bool {
    text.starts_with(['(', '（', '[']) && text.ends_with([')', '）', ']'])
}

/// Whether one pair of round brackets stands around a whole text, which can have others inside.
fn in_one_pair(text: &str) -> bool {
    let mut open = 0;
    let first = text.char_indices().find_map(|(at, c)| {
        open += i32::from(matches!(c, '(' | '（')) - i32::from(matches!(c, ')' | '）'));
        (open <= 0).then_some(at + c.len_utf8())
    });
    first == Some(text.len()) && text.starts_with(['(', '（'])
}

/// The signs of a text without blanks, one for each number in it.
fn folded(text: &str) -> impl Iterator<Item = char> + '_ {
    let mut number = false;
    let signs = text.chars().filter(|c| !c.is_whitespace());
    signs.filter_map(move |c| {
        let more = number && c.is_numeric();
        number = c.is_numeric();
        (!more).then_some(if number { '0' } else { c })
    })
}

/// Whether a text differs from all texts below it in its column more than one of them would. It is
/// shorter or longer than each, as one of `n` values is in two of `n` columns, or most of the others
/// come again and it does not. That says nothing where all of its row comes again as they do.
fn stands_out_from(text: &str, below: &[&str], again: bool) -> bool {
    let long = |text: &str| text.chars().count();
    let (own, n) = (long(text), below.len() + 1);
    if below.is_empty() || below.iter().any(|other| alike(text, other)) {
        return false;
    }
    let ends =
        below.iter().all(|other| long(other) > own) || below.iter().all(|other| long(other) < own);
    let ends = ends && 2 * CHANCE <= n;
    if ends || again {
        return ends;
    }
    let mut times: HashMap<String, usize> = HashMap::new();
    for other in below {
        *times.entry(folded(other).collect()).or_default() += 1;
    }
    let once = times.values().filter(|&&times| times == 1).count();
    (once + 1) * CHANCE <= n
}

/// Whether a text has more letters than this. A character of Chinese or Japanese says about as much as three.
fn longer(text: &str, than: usize) -> bool {
    let size = |c: char| if c >= '\u{2E80}' { 3 } else { 1 };
    text.chars().take(than + 1).map(size).sum::<usize>() > than
}

/// Whether a text is longer than a name and a sentence ends in it.
fn prose(text: &str) -> bool {
    if !longer(text, SENTENCE - 1) {
        return false;
    }
    let ends = |(at, sign): (usize, &str)| {
        let mut after = text[at + sign.len()..].chars();
        match after.next() {
            // `1. Costs`
            _ if at < SENTENCE / 3 => false,
            None => true,
            Some(c) if c.is_whitespace() => !after
                .find(|c| c.is_alphanumeric())
                .is_some_and(char::is_lowercase),
            Some(_) => !sign.is_ascii(),
        }
    };
    text.match_indices(['.', '!', '?', '。', '！', '？', '।', '۔', '؟'])
        .any(ends)
}

struct Lines<'a> {
    rows: &'a [Vec<String>],
    /// The filled cells of each row, with those that reach down into it.
    cells: Vec<Vec<Cell>>,
    /// For each row, what most cells of a column hold from there on, if those are values.
    values: Vec<Vec<Option<Shown>>>,
    /// Whether cells of a row count up, as names such as hours, days or the numbers of weeks do.
    counts: Vec<bool>,
}

/// A whole number without the brackets around it.
fn unbracketed(text: &str) -> &str {
    let inner = text
        .strip_prefix('(')
        .and_then(|text| text.strip_suffix(')'));
    inner.filter(|inner| whole(inner).is_some()).unwrap_or(text)
}

/// The cells of a row that count up from one column to the next with the same step, five or more, or
/// three codes such as `01` or numbers in brackets from `(1)` on, which hardly ever do so by chance.
fn counts_up<'a>(line: &[Cell], said: impl Fn(&Cell) -> &'a str) -> Vec<Range<usize>> {
    let text = |cell: &Cell| unbracketed(said(cell));
    let (mut runs, mut from, mut step) = (Vec::new(), 0, None);
    for at in 1..=line.len() {
        let before = &line[at - 1];
        let beside = line.get(at);
        let beside = beside.filter(|cell| cell.column == before.right + 1);
        let next = beside.and_then(|cell| match before.kind {
            Shown::Number => follows(text(before), text(cell)),
            _ => counts_on(text(before), text(cell)),
        });
        if next.is_none() || at - from > 1 && next != step {
            let code = matches!(said(&line[from]).as_bytes(), [b'0', _, ..] | b"(1)");
            let least = if code { 3 } else { 5 };
            if at - from >= least {
                runs.push(from..at);
            }
            from = at - usize::from(next.is_some());
        }
        step = next;
    }
    runs
}

/// Whether these texts count the columns of a table, three or more, as `1 | 2 | 3` and `(1) | (2) | (3)` do.
/// The first ones can have letters, as in `A | B | 1 | 2`, and a sum can say so, as `5 = 3 + 4` does.
fn counts_columns<'a>(texts: impl Iterator<Item = &'a str>) -> bool {
    let (mut letters, mut last) = (0, 0);
    for text in texts {
        let text = text.trim_start_matches('(');
        let digits = text.bytes().take_while(u8::is_ascii_digit).count();
        let (number, rest) = text.split_at(digits);
        let rest = rest.trim_start_matches([')', '.', ' ']);
        let counts = match number {
            "" => {
                let letter = text.trim_end_matches([')', '.']);
                let first = matches!(letter, "A" | "a" | "А" | "а");
                letters += 1;
                last == 0 && letter.chars().count() == 1 && (first || letters > 1)
            }
            _ => {
                last += 1;
                number.parse() == Ok(last) && (rest.is_empty() || rest.starts_with(['=', '(']))
            }
        };
        if !counts {
            return false;
        }
    }
    last > 1 && letters + last > 2
}

/// Whether the cells of a row that count up are values: in one of three rows below them the cells count
/// up as well, as in a calendar, or differ from them only in their numbers, as in a timetable. Below
/// the same label at the left the names come again, and can count on.
fn counts_again<'a>(
    row: &[Cell],
    run: &Range<usize>,
    below: &[Vec<Cell>],
    text: impl Fn(&Cell) -> &'a str,
) -> bool {
    let run = &row[run.start..run.end.min(run.start + SAMPLE)];
    let (first, right) = (&run[0], run[run.len() - 1].right);
    let label = row.first().filter(|cell| cell.right < first.column);
    let number = whole(text(first)).is_some();
    let (mut again, mut all) = (0, 0);
    for line in below {
        let names = label.zip(line.first());
        if names.is_some_and(|(a, b)| a.top < b.top && text(a) == text(b)) {
            continue;
        }
        let under = &line[line.partition_point(|cell| cell.column < first.column)..];
        let under = &under[..under
            .partition_point(|cell| cell.column <= right)
            .min(SAMPLE)];
        if under.first().is_none_or(|next| text(next) == text(first)) {
            continue;
        }
        let same =
            |cell: &&Cell| over(run, cell.column).is_some_and(|name| alike(text(name), text(cell)));
        let next = |two: &&[Cell]| follows(text(&two[0]), text(&two[1])).is_some();
        let same = match number {
            true => under.windows(2).filter(next).count(),
            false => under.iter().filter(same).count(),
        };
        again += usize::from(2 * same >= under.len() && (under.len() > 2 || !number));
        all += 1;
    }
    again > 0 && again * 3 >= all
}

/// The value of a whole number.
fn whole(text: &str) -> Option<u64> {
    text.parse().ok()
}

/// One, if the second text is the next whole number after the first.
fn follows(before: &str, text: &str) -> Option<u64> {
    let next = whole(before)?.checked_add(1);
    (whole(text) == next).then_some(1)
}

/// How far a text counts on from another one: a number or a Roman numeral by one, a time of day by
/// minutes, and the number in equal words by any step, as `Week 4` and `Week 6` do.
fn counts_on(before: &str, text: &str) -> Option<u64> {
    if before.len().max(text.len()) > COUNTS {
        return None;
    }
    let numeral = || Some(roman(text)? == roman(before)? + 1);
    if follows(before, text).is_some() || numeral() == Some(true) {
        return Some(1);
    }
    let digits = |text: &str| text.contains(|c: char| c.is_ascii_digit());
    if whole(before).is_some() || !digits(before) || !alike(before, text) {
        return None;
    }
    let mut step = None;
    let steps = |((a, clock), (b, _)): ((u64, bool), (u64, bool))| match clock {
        // The halves of a day follow each other.
        true => (b + HALF_DAY - a % HALF_DAY) % HALF_DAY,
        false => b.saturating_sub(a),
    };
    let same = numbers(before).zip(numbers(text)).all(|(a, b)| {
        a == b || {
            let next = steps((a, b));
            next > 0 && *step.get_or_insert(next) == next
        }
    });
    step.filter(|_| same)
}

/// The numbers in a text, and the times of day as minutes.
fn numbers(text: &str) -> impl Iterator<Item = (u64, bool)> + '_ {
    let mut words = text.split(|c: char| !c.is_ascii_digit() && c != ':');
    let clock = |word: &str| {
        let (hour, minute) = word.split_once(':')?;
        let minutes = |text: &str| text.parse::<u8>().ok().map(u64::from);
        Some((60 * minutes(hour)? + minutes(minute)?, true))
    };
    let number = move |word: &str| clock(word).or_else(|| Some((whole(word)?, false)));
    std::iter::from_fn(move || words.by_ref().find_map(number))
}

/// The value of a Roman numeral up to 39.
fn roman(text: &str) -> Option<usize> {
    let tens = text.bytes().take_while(|&b| b == b'X').count();
    let ones = ["", "I", "II", "III", "IV", "V", "VI", "VII", "VIII", "IX"];
    let one = ones.iter().position(|one| *one == &text[tens..])?;
    (tens < 4 && !text.is_empty()).then_some(10 * tens + one)
}

impl<'a> Lines<'a> {
    fn new(rows: &'a [Vec<String>], merges: &[Merge]) -> Self {
        let anchor = |row: usize, column: usize| {
            let at = merges.partition_point(|m| (m.row, m.column) < (row + 1, column + 1));
            (merges.get(at)).filter(|m| (m.row, m.column) == (row + 1, column + 1))
        };
        let mut cells: Vec<Vec<Cell>> = Vec::with_capacity(rows.len());
        for (top, row) in rows.iter().enumerate() {
            let above = cells.last().into_iter().flatten().copied();
            let mut tall = above.filter(|cell| cell.bottom >= top).peekable();
            let mut line: Vec<Cell> = Vec::new();
            for (column, text) in row.iter().enumerate() {
                line.extend(tall.next_if(|cell| cell.column <= column));
                if text.trim().is_empty() || line.last().is_some_and(|cell| cell.right >= column) {
                    continue;
                }
                let (right, bottom) = anchor(top, column).map_or((column, top), |m| {
                    (column + m.colspan.max(1) - 1, top + m.rowspan.max(1) - 1)
                });
                let mut word = text.trim().trim_matches(['[', ']', '(', ')']).chars();
                line.push(Cell {
                    column,
                    right,
                    top,
                    bottom,
                    kind: Shown::of(text),
                    letter: word.next().is_some_and(char::is_alphabetic) && word.next().is_none(),
                });
            }
            line.extend(tall);
            cells.push(line);
        }
        let text = |cell: &Cell| rows[cell.top][cell.column].trim();
        let runs: Vec<_> = cells.iter().map(|line| counts_up(line, text)).collect();
        let text = |cell: &Cell| unbracketed(text(cell));
        let names = |row: usize| {
            let run = runs[row].first();
            run.is_some_and(|run| !counts_again(&cells[row], run, &cells[row + 1..], text))
        };
        let counts: Vec<_> = (0..rows.len()).map(names).collect();
        for ((line, runs), &names) in cells.iter_mut().zip(&runs).zip(&counts) {
            // Numbers such as hours or days name columns of numbers as years do.
            let kind = if names { Shown::Year } else { Shown::Number };
            for cell in runs.iter().flat_map(Range::clone) {
                if line[cell].kind != Shown::Year && whole(text(&line[cell])).is_some() {
                    line[cell].kind = kind;
                }
            }
        }
        Self {
            rows,
            values: values(&cells),
            cells,
            counts,
        }
    }

    fn text(&self, cell: &Cell) -> &str {
        self.rows[cell.top][cell.column].trim()
    }

    /// The cells that begin in a row.
    fn own(&self, row: usize) -> Vec<&Cell> {
        self.cells[row]
            .iter()
            .filter(|cell| cell.top == row)
            .collect()
    }

    /// What a row has above the columns that hold values from another row on.
    fn above(&self, row: usize, from: usize) -> impl Iterator<Item = (usize, Above)> {
        let below = self.values[from].iter().enumerate();
        below.filter_map(move |(column, below)| {
            let below = (*below)?;
            let above = match over(&self.cells[row], column) {
                None => Above::Nothing,
                Some(cell) => match cell.kind {
                    Shown::Text if cell.spans() => Above::Group,
                    Shown::Text => Above::Name,
                    Shown::Year | Shown::Date if below == Shown::Number => Above::Name,
                    Shown::Nothing => Above::Nothing,
                    _ => Above::Value,
                },
            };
            Some((column, above))
        })
    }

    /// Whether the cells of a row can name columns: text, and years or dates above numbers.
    fn can_name(&self, row: usize) -> bool {
        let numbers = self.cells[row]
            .iter()
            .any(|cell| cell.kind == Shown::Number);
        !numbers
            && !self
                .above(row, row + 1)
                .any(|(_, what)| what == Above::Value)
    }

    /// The rows of the header. `first` is the first one with several cells.
    fn header(&self, first: usize) -> Range<usize> {
        let lines = &self.cells;
        let most = lines.iter().map(Vec::len).max().unwrap_or(0);
        let full = |row: usize| lines[row].len() * 2 > most;
        // The names fill most columns and come before the first full row of values. Only titles,
        // notes, groups of columns, and pairs of a label and its value stand above them. A line of
        // such pairs can hold numbers as well, as in `Level: | 22 | Month: | 3`, and so can a line of
        // groups.
        let groups = |row: usize| row + 1 < lines.len() && self.heads(row, row + 1);
        let value = |&row: &usize| full(row) && !self.can_name(row) && !groups(row);
        let values = |from: usize| (from..lines.len()).find(value);
        let named = |rows: Range<usize>| {
            (rows.start..rows.end).any(|row| full(row) && self.can_name(row) && !self.notes(row))
        };
        let mut body = values(first);
        while let Some(row) = body.filter(|&row| self.notes(row))
            && let Some(next) = values(row + 1).filter(|&next| named(row + 1..next))
        {
            body = Some(next);
        }
        // Sums can stand above the names, and so can codes or the numbers of the columns.
        if let Some(row) = body.filter(|&row| row < first + SUMS && !named(first..row))
            && let Some(names) =
                (row + 1..=row + SUMS).find(|&row| self.stands_out(row) && full(row))
        {
            body = values(names + 1);
        }
        let last = body.unwrap_or(lines.len());
        // Names stand above values, or groups of them beside names that reach down.
        let names = |row: usize| {
            let line = self.own(row);
            let groups =
                line.iter().any(|cell| cell.spans()) && line.iter().any(|cell| cell.bottom > row);
            groups && self.can_name(row) || self.stands_out(row)
        };
        let fields =
            |row: usize| row + 1 < lines.len() && self.fields(row, row + 1) && names(row + 1);
        let rows = || {
            let rows = (first..last).filter(|&row| lines[row].len() > 1 && self.can_name(row));
            rows.filter(|&row| !fields(row))
        };
        let score = |row: usize| {
            let above: Vec<_> = self.above(row, last).map(|(_, what)| what).collect();
            let count = |kind| above.iter().filter(|&&what| what == kind).count();
            (count(Above::Name), count(Above::Group))
        };
        let best = rows().rev().max_by_key(|&row| score(row));
        let wide = |notes: bool| rows().find(|&row| full(row) && (notes || !self.notes(row)));
        let head = match wide(body.is_none()).or_else(|| wide(true)) {
            // Pairs can fill a narrow table. The names stand above more of the values.
            Some(row) => {
                let better = best.filter(|&best| score(best).0 > score(row).0 + 1);
                better.unwrap_or(row)
            }
            None => match best.filter(|&row| score(row) > (0, 0)) {
                Some(row) => row,
                None => return 0..0,
            },
        };
        let captions = (head..lines.len().min(head + 2)).any(|row| self.captions(row));
        if captions || self.form(head) || self.tells(head) {
            return 0..0;
        }
        let top = self.outer(head);
        let mut end = head + 1;
        while end - top < DEPTH {
            // A blank row can keep the last names apart.
            let next = end + usize::from(lines.get(end).is_some_and(Vec::is_empty));
            if next + 1 >= lines.len() || !self.goes_on(top, next) {
                break;
            }
            end = next + 1;
        }
        top..end
    }

    /// A form can be as wide as the table below it. Its single row of answers and the table's
    /// values differ in kind in a column. A title and a new set of names stand between them.
    fn after_form(&self, first: usize) -> bool {
        let [labels, answers, title, names, one, two, ..] = &self.cells[first..] else {
            return false;
        };
        let [title] = &title[..] else {
            return false;
        };
        let words =
            |cell: &Cell| cell.kind == Shown::Text && self.text(cell).contains(char::is_alphabetic);
        if !words(title)
            || title.top != first + 2
            || title.bottom != title.top
            || names.len() < 3
            || names.len() != labels.len()
            || answers.len() != labels.len()
            || one.len() < 2
            || two.len() < 2
        {
            return false;
        }
        let single = |cell: &Cell| !cell.spans() && cell.bottom == cell.top;
        let mut changed = false;
        for ((label, answer), name) in labels.iter().zip(answers).zip(names) {
            if label.column != name.column
                || answer.column != name.column
                || !single(label)
                || !single(answer)
                || !single(name)
                || !words(label)
                || !words(name)
            {
                return false;
            }
            let number = |line: &[Cell]| {
                over(line, name.column)
                    .is_some_and(|cell| cell.kind == Shown::Number && single(cell))
            };
            changed |=
                words(answer) && number(one) && number(two) && self.text(label) != self.text(name);
        }
        changed && !self.holds_values(first + 3, false)
    }

    /// The rows of the header as the texts and the merged cells tell them. `first` is the first one
    /// with several cells.
    fn found(&self, first: usize, merges: &[Merge]) -> Range<usize> {
        if self.after_form(first) {
            return first + 3..first + 4;
        }
        let rows = self.header(first);
        // The fields of a form can stand above a table, as `Date | 31.12.2025` does. Below the names of
        // another table stand its rows.
        let counted = self.counted();
        if let Some(names) = counted.filter(|names| !rows.contains(&(names.end - 1))) {
            let other = self.names_only(rows.clone());
            let below = other.end..names.start;
            if other.is_empty() || self.cut_like(other.end - 1, below) != Some(true) {
                return names;
            }
        }
        if merges.is_empty() {
            return self.names_only(rows);
        }
        let top = if rows.is_empty() { first } else { rows.start };
        let tied = (top..rows.end.max(top + 1)).find_map(|row| self.tied(row, merges));
        let rows = match tied.filter(|&last| last >= rows.end) {
            Some(last) => top..last + 1,
            None => self.above_labels(self.names_only(rows), merges),
        };
        let (end, last) = (rows.end, self.cells.len());
        let more = !rows.is_empty() && rows.len() < DEPTH && end < last && self.parts(end);
        let rows = rows.start..end + usize::from(more);
        match self.crossed(&rows, merges) {
            true => self.below_a_line(rows.end, merges),
            false => rows,
        }
    }

    /// The names in the first row below a line of a form, such as `Course | Title | Hours` below
    /// `Fee: | Yes`. Values that can stand only below names have to tell.
    fn below_a_line(&self, row: usize, merges: &[Merge]) -> Range<usize> {
        if self.cells.get(row).is_none_or(|line| line.len() < 2) {
            return 0..0;
        }
        // The line can look like groups of columns above the names.
        let rows = row..self.header(row).end;
        let below = rows.end..self.cells.len();
        let named = || {
            let mut names = self.own(row).into_iter();
            names.any(|name| self.over_values(name, &below)) && !self.holds_values(row, false)
        };
        match rows.len() == 1 && named() && !self.crossed(&rows, merges) {
            true => rows,
            false => 0..0,
        }
    }

    /// The rows of the names and those that most of the last names reach down to. The other names go on
    /// there, as `Name of` above `the ship` does: above values a name ends in its own row. Half of the
    /// names are enough if they end together. Labels at both sides of a grid reach down beside its values.
    fn reached(&self, mut rows: Range<usize>) -> Range<usize> {
        while let Some(last) = rows.clone().next_back() {
            let line = &self.cells[last];
            let ends = line.iter().map(|name| name.bottom);
            let tall: Vec<_> = ends.filter(|&end| end > last).collect();
            let Some(&end) = tall.iter().min() else { break };
            let far = end - last > REACH || end - rows.start >= DEPTH;
            if tall.len() < 2 || far || end + 1 >= self.cells.len() {
                break;
            }
            let value = |cell: &Cell| {
                let group = over(line, cell.column).is_some_and(Cell::spans);
                cell.kind == Shown::Number && !group
            };
            let mut below = (last + 1..=end).flat_map(|row| self.own(row));
            let enough = match (tall.len() * 2).cmp(&line.len()) {
                Ordering::Less => false,
                Ordering::Equal => tall.iter().all(|&other| other == end) && !below.any(value),
                Ordering::Greater => true,
            };
            if !enough {
                break;
            }
            rows.end = end + 1;
        }
        rows
    }

    /// Whether something sets the rows of the header apart from the rows below them. The first row of
    /// a list of people, of labels with their values or of boxes to tick is like all others. Names
    /// look another way, or their place or what stands below them tells. A row that no other one
    /// follows names nothing, and neither does one above lines over the whole width alone.
    fn set_apart(&self, rows: &Range<usize>, looks: Looks) -> bool {
        let width = self.values[0].len();
        let line = |line: &Vec<Cell>| match line[..] {
            [only] => only.column == 0 && only.spans() && only.right + 1 == width,
            _ => false,
        };
        let below = &self.cells[rows.end..];
        if rows.len() == 1 && !below.is_empty() && below.iter().all(line) {
            // Three names or more above one short line, such as `No entries`, are those of an empty table.
            let names = self.own(rows.start);
            let entries = below.len() > 1 || longer(self.text(&below[0][0]), NAME);
            if names.len() < 3 || entries || names.iter().any(|name| name.kind != Shown::Text) {
                return false;
            }
        }
        let last = rows.end == self.cells.len() && rows.end < SAMPLE;
        self.count_below(rows.end).is_some()
            || rows.clone().any(|row| self.names_columns(row, rows))
            || !(last || rows.is_empty() || self.blends_in(rows, looks))
    }

    /// Whether most cells of these rows look like the cells below them, or like each third one where
    /// the colour of the rows changes. A cell that reaches down to the last row has none below it.
    fn blends_in(&self, rows: &Range<usize>, looks: Looks) -> bool {
        let below = rows.end..self.cells.len().min(LOOKS);
        let looks: Vec<_> = (rows.start..below.end).map(looks).collect();
        let look = |cell: &Cell| {
            let line = looks.get(cell.top - rows.start)?;
            let at = line.binary_search_by_key(&cell.column, |look| look.0);
            at.ok().map(|at| line[at].1)
        };
        rows.clone().all(|row| {
            let (mut like, mut unlike, mut all) = (0, 0, 0);
            for name in self.own(row) {
                let Some(own) = look(name).filter(|_| name.bottom + 1 < self.cells.len()) else {
                    continue;
                };
                let values = below.clone().flat_map(|row| self.under(name, row));
                let (same, found) = values.filter_map(look).fold((0, 0), |(same, found), look| {
                    (same + usize::from(look == own), found + 1)
                });
                all += 1;
                match found {
                    0 => {}
                    _ if same * 3 >= found => like += 1,
                    _ => unlike += 1,
                }
            }
            like > unlike && like * 2 >= all
        })
    }

    /// Whether a row of the header names columns, however it looks: a group of columns in it divides
    /// into names, it has nothing at the left where the rows below have their labels, it comes again
    /// above another part of the table, it counts its names, or they stand above values or above
    /// texts that are all of another kind.
    fn names_columns(&self, row: usize, rows: &Range<usize>) -> bool {
        let own = self.own(row);
        let below = rows.end..self.cells.len();
        let inside = |row: usize| {
            let above = |cell: &Cell| over(&self.cells[row - 1], cell.column);
            let mut own = self.own(row).into_iter();
            own.all(|cell| above(cell).is_none_or(|name| name.right >= cell.right))
        };
        let divides = |group: &&Cell| self.divides(group, group.bottom + 1..rows.end);
        if own.iter().any(divides) && (rows.start + 1..rows.end).all(inside) {
            return true;
        }
        let same = |row: usize| {
            let line = self.own(row);
            line.len() == own.len()
                && line
                    .iter()
                    .zip(&own)
                    .all(|(a, b)| self.text(a) == self.text(b))
        };
        let label = |row: usize| self.cells[row].first().is_some_and(|cell| cell.column == 0);
        let (mut again, mut labels, mut all) = (0, 0, 0);
        for row in below.clone().filter(|&row| !self.cells[row].is_empty()) {
            again += usize::from(same(row));
            labels += usize::from(label(row));
            all += 1;
        }
        let corner = row + 1 == rows.end && !own.is_empty() && !label(row);
        // All names, or most of them above texts that count
        let others = || {
            let others = own.iter().filter_map(|name| self.over_others(name, &below));
            let (all, count) = others.fold((0, 0), |(all, count), counts| {
                (all + 1, count + usize::from(counts))
            });
            all == own.len() || count > own.len() / 2
        };
        corner && all > 0 && labels * 4 >= all * 3
            || own.len() > 2 && !self.repeats(row) && again > 0 && again * 2 < all
            || own
                .windows(2)
                .any(|pair| self.counts(pair[0], pair[1], &below))
            || own.len() > 1 && others()
            || own.iter().any(|name| self.over_values(name, &below))
    }

    /// Whether two names only count, such as `Step 1` and `Step 2`, and no such texts stand below them.
    fn counts(&self, name: &Cell, next: &Cell, below: &Range<usize>) -> bool {
        let (text, next) = (self.text(name), self.text(next));
        let numbers = text
            .split(|c: char| !c.is_numeric())
            .filter(|n| !n.is_empty());
        if name.kind != Shown::Text || numbers.count() != 1 || text == next || !alike(text, next) {
            return false;
        }
        let values = below.clone().flat_map(|row| self.under(name, row));
        let (same, all) = values.fold((0, 0), |(same, all), value| {
            (same + usize::from(alike(text, self.text(value))), all + 1)
        });
        same * 4 < all
    }

    /// Whether numbers stand in the texts below a cell, if these are the same up to them, as `Cell 1`
    /// and `Cell 3` are, and other than its own.
    fn over_others(&self, name: &Cell, below: &Range<usize>) -> Option<bool> {
        let values = below.clone().flat_map(|row| self.under(name, row));
        let mut values = values.map(|cell| self.text(cell)).peekable();
        let first = values.next()?;
        let same = values.peek().is_some()
            && !alike(self.text(name), first)
            && values.all(|text| alike(text, first));
        same.then(|| first.contains(char::is_numeric))
    }

    /// Whether what stands below a cell makes it a name: a text has numbers or dates below it, or a
    /// year numbers, words have codes such as `B12`, and a single word has long texts. Where numbers,
    /// dates and words stand below each other, they are the values of different labels.
    fn over_values(&self, name: &Cell, below: &Range<usize>) -> bool {
        let text = self.text(name);
        let (mut numbers, mut dates, mut codes, mut long, mut all) = (0, 0, 0, 0, 0);
        for value in below.clone().flat_map(|row| self.under(name, row)) {
            let text = self.text(value);
            // Dashes and marks stand for a value that is missing.
            if !text.contains(char::is_alphanumeric) {
                continue;
            }
            all += 1;
            match value.kind {
                Shown::Number => numbers += 1,
                Shown::Year | Shown::Date => dates += 1,
                _ if longer(text, LONG) => long += 1,
                _ => codes += usize::from(text.contains(char::is_numeric)),
            }
        }
        let most = |count: usize| count > 0 && count * 4 >= all * 3;
        match name.kind {
            Shown::Text => {
                let words = !text.contains(char::is_numeric);
                let mixed = numbers * 2 >= all && most(numbers + dates + codes);
                let word = !longer(text, WORD) && !text.contains(char::is_whitespace);
                most(numbers)
                    || most(dates)
                    || mixed
                    || words && codes > 1 && most(codes)
                    || word && most(long)
            }
            Shown::Year | Shown::Date => most(numbers),
            _ => false,
        }
    }

    /// Whether a row holds more names below groups of columns alone, as `Rail | Bus | Air` below
    /// `Travel`. Nothing stands at the left of them, and no values need to follow. Below
    /// `1. | The costs are:` the row `a. | the transport` is an item and no name: no row with a label
    /// goes on below it, or those that do have one text over these columns as well.
    fn parts(&self, row: usize) -> bool {
        let (names, line) = (&self.cells[row - 1], self.own(row));
        let left = names.first().zip(line.first());
        let inside = |cell: &&Cell| {
            let name = over(names, cell.column);
            name.is_some_and(|name| name.spans() && name.bottom < row && name.right >= cell.right)
        };
        let Some(group) = names.iter().find(|name| self.divides(name, row..row + 1)) else {
            return false;
        };
        let goes_on = || {
            let firsts = (row + 1..self.cells.len()).filter_map(|below| self.first(below));
            let labels = firsts.clone().filter(|label| label.right < group.column);
            let (whole, parts) = self.below(group, labels.clone().map(|label| label.top));
            (firsts.clone().next().is_none() || labels.clone().next().is_some())
                && whole * 2 <= parts
        };
        left.is_some_and(|(name, part)| name.right < part.column)
            && line.iter().all(inside)
            && self.can_name(row)
            && !self.notes(row)
            && goes_on()
    }

    /// The first cell that begins in a row.
    fn first(&self, row: usize) -> Option<&Cell> {
        self.cells[row].iter().find(|cell| cell.top == row)
    }

    /// How many of these rows have one value for a whole group of columns beside others, and how many
    /// begin a value below it. A text from the left edge on covers the labels too, as a note does.
    fn below(&self, group: &Cell, rows: impl Iterator<Item = usize>) -> (usize, usize) {
        rows.fold((0, 0), |(whole, parts), row| {
            let covers =
                |cell: &Cell| cell.top == row && cell.column > 0 && cell.right >= group.right;
            let covered = over(&self.cells[row], group.column).is_some_and(covers);
            (
                whole + usize::from(covered && self.own(row).len() > 1),
                parts + usize::from(self.under(group, row).next().is_some()),
            )
        })
    }

    /// The cells that begin in a row below another cell.
    fn under(&self, over: &Cell, row: usize) -> impl Iterator<Item = &Cell> {
        let line = &self.cells[row];
        let from = line.partition_point(|cell| cell.column < over.column);
        let right = over.right;
        let below = line[from..].iter().take_while(move |c| c.column <= right);
        below.filter(move |cell| cell.top == row)
    }

    /// Whether the cells in these rows below a cell over several columns begin in more than one of them.
    fn divides(&self, group: &Cell, rows: Range<usize>) -> bool {
        let mut columns = rows
            .flat_map(|row| self.under(group, row))
            .map(|cell| cell.column);
        let first = columns.next();
        group.spans() && columns.any(|column| Some(column) != first)
    }

    /// The last row of a header that begins with this row, where merged cells tell it: the name at
    /// the left reaches down to it, and a group of columns beside it divides on the way. The names
    /// below such a group can be numbers, as in `Loss at a distance of | 2 | 4 | 8`. In a table of
    /// records the next one is cut in the same way, or has one value for the whole group. Where the
    /// name at the left stands beside data as well, the names end above them.
    fn tied(&self, row: usize, merges: &[Merge]) -> Option<usize> {
        let (last, group) = self.framed(row, merges)?;
        let (names, data) = self.names_among(row..last + 1);
        let end = row + names - 1;
        let named = data != Some(Shown::Text) || self.names_each(group, end);
        let named = named && !self.digits(group, end);
        (last + 1 < self.cells.len() && named).then_some(end)
    }

    /// Whether the numbers below a cell over several columns, up to this row, are the digits of one.
    fn digits(&self, group: &Cell, last: usize) -> bool {
        let below = (group.bottom + 1..=last).flat_map(|row| self.under(group, row));
        // The cell before these columns can reach into them.
        let rows = (last + 1..self.cells.len()).map(|row| {
            let line = &self.cells[row];
            let from = line.partition_point(|cell| cell.column < group.column);
            let line = line[from.saturating_sub(1)..].iter();
            let line = line.take_while(|cell| cell.column <= group.right);
            line.filter(move |cell| cell.top == row)
                .map(|cell| (cell.column, cell.right))
        });
        are_digits(
            (group.column, group.right),
            below.map(|cell| cell.kind),
            rows,
        )
    }

    /// Whether each column below a cell over several ones has a name that ends with the rows up to this
    /// one. The fields of a form fill only some of them.
    fn names_each(&self, group: &Cell, last: usize) -> bool {
        let named = |row: usize, column: usize| {
            let name = over(&self.cells[row], column).filter(|name| name.top > group.bottom);
            name.is_some_and(|name| name.bottom <= last)
        };
        // A blank row can follow the names.
        let row = (group.bottom + 1..=last).rfind(|&row| self.first(row).is_some());
        row.is_some_and(|row| (group.column..=group.right).all(|column| named(row, column)))
    }

    /// The last row that the name at the left reaches down to, also where the table ends with it, and
    /// a cell over the group of columns that divides on the way.
    fn framed(&self, row: usize, merges: &[Merge]) -> Option<(usize, &Cell)> {
        let line = self.own(row);
        let name = line.first()?;
        // The corner can be empty.
        let corner = merges.binary_search_by_key(&(row + 1, 1), |m| (m.row, m.column));
        let (left, last) = match corner.map(|at| row + merges[at].rowspan.max(1) - 1) {
            Ok(last) if last > row => (0, last),
            _ => (name.column, name.bottom),
        };
        if last == row || last - row >= DEPTH || last >= self.cells.len() {
            return None;
        }
        let inside = |row: usize| {
            let mut own = self.own(row).into_iter();
            own.all(|cell| cell.bottom <= last && cell.column >= left)
        };
        // A name that neither reaches down nor spans has a unit below it, or nothing.
        let mut loose = line.iter().filter(|c| c.bottom < last && !c.spans());
        let single = |cell: &&&Cell| {
            let below = (cell.bottom + 1..=last).map(|row| self.under(cell, row).count());
            below.sum::<usize>() < 2
        };
        if !(row..=last).all(inside)
            || loose.clone().count() * 2 > line.len()
            || !loose.all(|cell| single(&cell))
        {
            return None;
        }
        let group = line.into_iter().find(|cell| {
            cell.kind != Shown::Number && self.divides(cell, cell.bottom + 1..last + 1)
        })?;
        let cut = |row: usize| {
            let own = self.cells[row].iter().filter(move |cell| cell.top == row);
            own.map(|cell| (cell.column, cell.right, cell.bottom > cell.top))
        };
        let below = last + 1..self.cells.len();
        if below.clone().any(|below| cut(below).eq(cut(row))) {
            return None;
        }
        let (whole, parts) = self.below(group, below);
        (whole * 2 <= parts).then_some((last, group))
    }

    /// How many of these rows hold names, where one at their left is merged down over all of them, and
    /// what data begin below them.
    fn names_among(&self, rows: Range<usize>) -> (usize, Option<Shown>) {
        let texts = |row: usize| {
            let texts = self.own(row).into_iter().map(|cell| Beside {
                column: cell.column,
                spans: cell.spans(),
                kind: cell.kind,
                item: counts_item(self.text(cell)),
            });
            texts.collect()
        };
        names_beside(&rows.map(texts).collect::<Vec<_>>())
    }

    /// The rows of a header without those in which the labels of the rows below begin: a merged cell
    /// at the left reaches past the names, and most cells beside it do not, or it reaches further than
    /// names do. A row with a name above numbers stays, as names can stand beside such a label. A text
    /// over several columns is none where the next label has one in the same place: each is a question
    /// above its answers.
    fn above_labels(&self, mut rows: Range<usize>, merges: &[Merge]) -> Range<usize> {
        let (top, end, last) = (rows.start, rows.end, self.cells.len());
        if rows.is_empty() || end >= last {
            return rows;
        }
        // Several amounts in one cell are a text as well.
        let words = |cell: &&Cell| {
            matches!(cell.kind, Shown::Year | Shown::Date)
                || self.text(cell).contains(char::is_alphabetic)
        };
        let next = self.tall(top).map(|bottom| bottom + 1);
        let next = next.filter(|&row| row >= end && row < last && self.tall(row).is_some());
        let beside = next.map_or_else(Vec::new, |row| self.own(row));
        let question = |cell: &Cell| {
            let at = beside.binary_search_by_key(&cell.column, |c| c.column);
            cell.spans() && at.is_ok_and(|at| beside[at].right == cell.right)
        };
        let named = |row: usize, right: usize| {
            self.above(row, row + 1).any(|(column, what)| {
                let cell = over(&self.cells[row], column).filter(|cell| cell.top == row);
                let name = matches!(what, Above::Name | Above::Group);
                name && column > right && cell.filter(words).is_some_and(|cell| !question(cell))
            })
        };
        let label = |row: usize| {
            let line = self.own(row);
            let first = *line.first()?;
            // Cells without a text can reach down as well.
            let from = merges.partition_point(|merge| merge.row <= row);
            let merged = merges[from..]
                .iter()
                .take_while(|merge| merge.row == row + 1);
            let empty = merged.filter(|merge| {
                let text = line.binary_search_by_key(&merge.column, |cell| cell.column + 1);
                text.is_err()
            });
            let empty = empty.map(|merge| row + merge.rowspan.max(1) - 1);
            let reach = line.iter().map(|cell| cell.bottom).chain(empty);
            let (deep, all) = reach.fold((0, 0), |(deep, all), bottom| {
                (deep + usize::from(bottom >= end), all + 1)
            });
            let beside = row + 1..last.min(first.bottom + 1);
            // No name reaches down over more rows than a header has, unless all cells of the row do.
            let tall = first.bottom - row >= DEPTH && line.iter().any(|cell| cell.bottom == row);
            (first.column == 0
                && first.bottom >= end
                && (deep * 2 <= all || tall)
                && !named(row, first.right)
                && !(row == top && self.names_beside_label(row, first))
                && !self.explains(beside)
                && !self.ends_with_names(row, merges))
            .then_some(first)
        };
        if let Some(row) = (top + 1..end).find(|&row| label(row).is_some()) {
            rows.end = row;
            return rows;
        }
        if rows.len() > 1 {
            // Below the first row only its merged cells can tell.
            let line = self.own(top);
            let reaches = line.iter().any(|cell| cell.bottom >= end);
            let ends = |cell: &&Cell| cell.bottom > cell.top && cell.bottom + 1 == end;
            // Beside a label that goes on past them, words above words can be the fields of a form or
            // the items of a list. The columns of names go on below the label.
            let label = line.first().filter(|first| first.bottom >= end);
            let label = label.map(|first| top..last.min(first.bottom + 1));
            let data = label.clone().map(|label| self.names_among(label));
            let names = |cell: &Cell| {
                let goes_on = || {
                    let below = label.as_ref().map_or(end, |label| label.end)..last;
                    let (whole, parts) = self.below(cell, below);
                    whole * 2 <= parts
                };
                match data {
                    None | Some((_, Some(Shown::Number))) => true,
                    Some((_, None)) => goes_on(),
                    Some((count, _)) => {
                        end <= top + count && self.names_each(cell, end - 1) && goes_on()
                    }
                }
            };
            let split = |row: usize| {
                let mut own = self.own(row).into_iter();
                own.any(|cell| {
                    !question(cell) && self.divides(cell, cell.bottom + 1..end) && names(cell)
                })
            };
            if !reaches
                || line.iter().any(ends)
                || rows.clone().any(split)
                || (top + 1..end).any(|row| named(row, 0))
            {
                return rows;
            }
            rows.end = top + 1;
        }
        // The label of the first group stands for all rows, or for more than names have, or that of
        // another group follows.
        let group = |first: &Cell| {
            first.bottom + 1 >= last
                || first.bottom - top >= DEPTH
                || (top + 1..last).any(|row| self.tall(row).is_some())
        };
        if label(top).is_some_and(group) {
            rows.end = top;
        }
        rows
    }

    /// Whether the cells beside a label that is merged down name columns: words stand above values, or
    /// two of them stand beside an empty place where the rows below have labels of their own.
    fn names_beside_label(&self, row: usize, label: &Cell) -> bool {
        let below = row + 1..self.cells.len();
        let line = self.own(row);
        let mut names = line.iter().filter(|cell| {
            cell.column > label.right && self.text(cell).contains(char::is_alphabetic)
        });
        let beside = |row: usize| over(&self.cells[row], label.right + 1).is_some();
        let inside = row + 1..self.cells.len().min(label.bottom + 1);
        let labels = inside.clone().filter(|&row| beside(row)).count();
        let corner = !beside(row) && labels > 0 && labels * 4 >= inside.len() * 3;
        corner && names.clone().nth(1).is_some() || names.any(|name| self.over_values(name, &below))
    }

    /// Whether the table is only a header from this row on, and its values follow in the next one: beside
    /// a group of columns that divides, another name reaches down to the last row or another group divides.
    /// With one of each, it can be the label of a form.
    fn ends_with_names(&self, row: usize, merges: &[Merge]) -> bool {
        let rows = self.cells.len();
        let tells = |cell: &&&Cell| {
            cell.bottom > row && cell.bottom + 1 == rows
                || self.divides(cell, cell.bottom + 1..rows)
        };
        self.framed(row, merges)
            .is_some_and(|(last, _)| last + 1 == rows)
            && self.names_among(row..rows).0 == rows - row
            && self.own(row).iter().filter(tells).count() > 2
    }

    /// Whether all that begins in these rows are words in brackets, one below each name, and more rows
    /// follow. A single one is the unit of a table, and the last ones explain where to sign.
    fn explains(&self, rows: Range<usize>) -> bool {
        let words = |text: &str| in_brackets(text) && text.contains(char::is_alphabetic);
        let more = rows.end < self.cells.len();
        let mut cells = rows.flat_map(|row| self.own(row));
        more && cells.clone().nth(1).is_some() && cells.all(|cell| words(self.text(cell)))
    }

    /// The last row of the cell that begins in this row of the first column, if it has several.
    fn tall(&self, row: usize) -> Option<usize> {
        let cell = self.cells[row].first()?;
        (cell.column == 0 && cell.top == row && cell.bottom > row).then_some(cell.bottom)
    }

    /// Whether most rows below the names are cut in other places, so that a cell stands below parts
    /// of two names. A form is like that, and the answers in its first row name nothing. In a row
    /// with as many cells as there are names, only the borders stand elsewhere: with as many texts,
    /// or as many cells drawn. Names of amounts stay, however the cells below them are cut.
    fn crossed(&self, rows: &Range<usize>, merges: &[Merge]) -> bool {
        if rows.is_empty() || self.over_amounts(rows.end) {
            return false;
        }
        let names = &self.cells[rows.end - 1];
        let corner = usize::from(names.first().is_some_and(|name| name.column > 0));
        let drawn = self.drawn(rows.end - 1, merges);
        let crosses = |cell: &&Cell| {
            let from = names.partition_point(|name| name.right < cell.column);
            let upto = names.partition_point(|name| name.column <= cell.right);
            upto > from + 1
                && (names[from].column < cell.column || names[upto - 1].right > cell.right)
        };
        // A value alone in its row below a name over the same columns
        let alone = |cell: &Cell| {
            let name = over(names, cell.column).filter(|name| name.spans() && name.column > 0);
            name.is_some_and(|name| (name.column, name.right) == (cell.column, cell.right))
        };
        let (mut crossing, mut all) = (0, 0);
        for (row, cells) in (rows.end..self.cells.len()).zip(&drawn[1..]) {
            let line = self.own(row);
            if line.len() > 1 {
                let more = self.cells[row].len().checked_sub(names.len());
                let fits = more.is_some_and(|more| more <= corner)
                    || *cells == names.len()
                    || *cells == drawn[0];
                crossing += usize::from(!fits && line.iter().any(crosses));
                all += 1;
                // The names of the first rows are not those of another part below them.
                if crossing == 0 && all >= FIT {
                    return false;
                }
            } else {
                all += usize::from(line.first().is_some_and(|cell| alone(cell)));
            }
        }
        crossing > 1 && crossing * 2 > all
    }

    /// How many cells each row from this one on has, also without a text or from a row above.
    fn drawn(&self, from: usize, merges: &[Merge]) -> Vec<usize> {
        let rows = self.rows.len();
        // The rows end with their last text.
        let mut width = self.rows.iter().map(Vec::len).max().unwrap_or(0);
        // The places that merged cells cover at their right, as differences from the row before.
        let mut covered = vec![0_isize; rows - from + 1];
        for merge in merges.iter().take_while(|m| m.row <= rows) {
            let first = merge.row - 1;
            let last = first.saturating_add(merge.rowspan.max(1)).min(rows);
            let more = merge.colspan.saturating_sub(1);
            width = width.max(merge.column.saturating_add(more));
            if last > from {
                covered[first.max(from) - from] += more as isize;
                covered[last - from] -= more as isize;
            }
        }
        covered.pop();
        let mut all = 0;
        let cells = covered.iter().map(|more| {
            all += more;
            width.saturating_sub(all as usize)
        });
        cells.collect()
    }

    /// Whether amounts or years stand below two names side by side, in the first part of a table with
    /// titles inside. The answers in a form do not, as each of them has its label before it.
    fn over_amounts(&self, from: usize) -> bool {
        let width = self.rows.iter().map(Vec::len).max().unwrap_or(0);
        let title = |line: &[Cell]| match line {
            [cell] => cell.column == 0 && cell.right + 1 >= width,
            _ => false,
        };
        let lines = &self.cells[from..];
        let first = lines.iter().take_while(|line| line.len() < 2).count();
        let part = lines[first..].iter().take_while(|line| !title(line));
        let below = from..from + first + part.count();
        let amounts = |name: &Cell| {
            let values = below.clone().flat_map(|row| self.under(name, row));
            let empty =
                |value: &&Cell| value.kind == Shown::Nothing || is_currency(self.text(value));
            let values = values.filter(|value| !empty(value));
            let (count, all) = values.fold((0, 0), |(count, all), value| {
                let amount = matches!(value.kind, Shown::Number | Shown::Year);
                let amounts = amount || lists_amounts(self.text(value));
                (count + usize::from(amounts), all + 1)
            });
            count > 0 && count * 4 >= all * 3
        };
        let mut before = false;
        self.cells[from - 1].iter().any(|name| {
            let both = [before, amounts(name)];
            before = both[1];
            both == [true, true]
        })
    }

    /// The rows of a header without those at its end that are data.
    fn names_only(&self, mut rows: Range<usize>) -> Range<usize> {
        while !rows.is_empty() && self.holds_values(rows.end - 1, rows.len() > 1) {
            rows.end -= 1;
        }
        rows
    }

    /// Whether more texts of a row are values than names. A text that also fills a quarter of the cells below it, two at
    /// least, is a value of its column: a colon between a label and its text, a box to tick, the same unit in each row, or
    /// the same words with other numbers. A text above numbers is a name. Below other names it takes no more values than
    /// names.
    ///
    /// A column can also say its name in each row, as a link or a button does. Then most texts of the row stand out from
    /// what is below them, which those of a row of data hardly ever do.
    fn holds_values(&self, row: usize, below_names: bool) -> bool {
        if self.counts[row] {
            return false;
        }
        let own = self.own(row);
        let name = |cell: &Cell| {
            own.binary_search_by_key(&cell.column, |name| name.column)
                .ok()
        };
        let same = |cell: &Cell| name(cell).is_some_and(|at| self.text(own[at]) == self.text(cell));
        let mut below = vec![Vec::new(); own.len()];
        let lines = (row + 1..self.cells.len()).map(|row| self.own(row));
        // The whole header comes again, as on each page of a report.
        let (again, lines): (Vec<_>, Vec<_>) =
            lines.partition(|line| line.len() > 1 && line.iter().all(|cell| same(cell)));
        for cell in lines.iter().flatten() {
            if let Some(at) = name(cell) {
                below[at].push(self.text(cell));
            }
        }
        // So do most rows of some lists.
        let again = !again.is_empty() && {
            let mut times: HashMap<Vec<_>, usize> = HashMap::new();
            for line in &lines {
                let texts = line.iter().map(|cell| (cell.column, self.text(cell)));
                *times.entry(texts.collect()).or_default() += 1;
            }
            times.values().filter(|&&times| times > 1).sum::<usize>() * 2 > lines.len()
        };
        let value = |(name, below): (&&Cell, &Vec<&str>)| {
            let text = self.text(name);
            let same = below.iter().filter(|other| alike(text, other)).count();
            let words = matches!(name.kind, Shown::Text | Shown::Nothing);
            (words && same > 1 && same * 4 >= below.len()).then_some(text)
        };
        // Columns that hold nothing can all say so with the same word.
        let mut values: Vec<_> = own.iter().zip(&below).filter_map(value).collect();
        values.sort_unstable();
        values.dedup();
        let above = self.above(row, row + 1);
        let names: Vec<_> = above
            .filter(|(_, what)| *what == Above::Name)
            .map(|(column, _)| column)
            .collect();
        if values.is_empty() || values.len() + usize::from(below_names) <= names.len() {
            return false;
        }
        let stands_out = |(name, below): &(&&Cell, &Vec<&str>)| {
            let text = self.text(name);
            // One that comes again is a value, also above numbers.
            !below.iter().any(|other| alike(text, other))
                && (names.contains(&name.column) || stands_out_from(text, below, again))
        };
        own.iter().zip(&below).filter(stands_out).count() * 2 <= own.len()
    }

    /// Whether a row names columns although values stand above it: its words differ, and three of
    /// them or more stand above most values. In a form, words in brackets explain what stands above,
    /// and a cell can list several amounts.
    fn stands_out(&self, row: usize) -> bool {
        if row + 1 >= self.cells.len() || !self.can_name(row) || self.notes(row) {
            return false;
        }
        let line = self.own(row);
        let mut words: Vec<_> = line.iter().map(|cell| self.text(cell)).collect();
        let amounts = |w: &str| w.split_whitespace().all(|n| Shown::of(n) == Shown::Number);
        let others = (words.iter()).filter(|w| in_brackets(w) || amounts(w));
        let others = others.count();
        words.sort_unstable();
        words.dedup();
        // A merged name counts once, however many columns it covers.
        let (mut names, mut without) = (Vec::new(), 0);
        for (column, what) in self.above(row, row + 1) {
            match over(&self.cells[row], column) {
                Some(cell) if matches!(what, Above::Name | Above::Group) => names.push(cell.column),
                _ => without += 1,
            }
        }
        names.dedup();
        names.len() > 2
            && names.len() >= without * 3
            && others * 2 < line.len()
            && words.len() * 8 >= line.len() * 7
            && !line.iter().any(|cell| cell.letter)
    }

    /// Whether a row says the same in two columns.
    fn repeats(&self, row: usize) -> bool {
        let mut words: Vec<_> = self
            .own(row)
            .into_iter()
            .map(|cell| self.text(cell))
            .collect();
        words.sort_unstable();
        words.windows(2).any(|pair| pair[0] == pair[1])
    }

    /// Whether half of a row are notes such as `Unit: kg`, or labels with a value beside them. Names can
    /// have a colon too.
    fn notes(&self, row: usize) -> bool {
        let line = self.own(row);
        let label = |cell: &Cell| label(self.text(cell));
        let mut below = (row + 1..self.rows.len()).map(|row| self.own(row));
        let below = below.find(|line| !line.is_empty());
        let title = below.is_some_and(|line| line.len() == 1);
        let note = |(at, cell): &(usize, &&Cell)| match label(cell) {
            Some(Label::Alone) => match line.get(at + 1) {
                Some(next) if next.column == cell.right + 1 => label(next) != Some(Label::Alone),
                // A form that nobody has filled in yet, above the title of a table. Other names
                // stand below a name such as `of which:`.
                _ => title && cell.right + 1 < self.rows[row].len(),
            },
            what => what.is_some(),
        };
        line.iter().enumerate().filter(note).count() * 2 >= line.len() && !self.over_names(row)
    }

    /// Whether the cells of a row belong to the names below them, whatever stands in them. One over
    /// several names stands beside the only name of the first column, as in `Region | Measure: income`
    /// above ` | 2019 | 2020`, or only these cells tell the names apart, as `Men: all | Women: all` do
    /// above `2019 | 2020 | 2019 | 2020`. The number in `4 | Costs: harbour office` is that of a title.
    fn over_names(&self, row: usize) -> bool {
        if !self.can_name(row) {
            return false;
        }
        let line = self.own(row);
        let mut below = (row + 1..self.cells.len()).filter(|&row| self.first(row).is_some());
        let (Some((name, groups)), Some(next)) = (line.split_first(), below.next()) else {
            return false;
        };
        let names = self.own(next);
        let (Some(first), Some(last), Some(group)) = (names.first(), names.last(), groups.last())
        else {
            return false;
        };
        let divides = |group: &&Cell| self.divides(group, next..next + 1);
        // The name ends where the names below end, and is no label of the rows.
        let grouped = |row: usize| self.own(row).iter().any(|cell| cell.spans());
        let beside = name.right < first.column
            && last.right <= group.right
            && (next..name.bottom).all(grouped);
        // Numbers of the columns can stand between.
        let again = |row: usize| {
            let same = |two: &[&Cell]| self.texts(two[0], row) == self.texts(two[1], row);
            line.windows(2).all(same)
        };
        beside && groups.iter().any(divides)
            || line.iter().all(divides) && (again(next) || below.next().is_some_and(again))
    }

    /// The texts that begin in a row below a cell.
    fn texts(&self, over: &Cell, row: usize) -> Vec<&str> {
        self.under(over, row).map(|cell| self.text(cell)).collect()
    }

    /// Whether this row and most rows below it are the labels of a form, filled in or not.
    fn form(&self, first: usize) -> bool {
        let labels = |row: usize| {
            let line = self.own(row);
            let labels = line.iter().filter(|cell| label(self.text(cell)).is_some());
            labels.count() * 2 >= line.len()
        };
        let below = (first + 1..self.cells.len()).filter(|&row| self.own(row).len() > 1);
        let below: Vec<_> = below.map(labels).collect();
        labels(first) && below.iter().filter(|&&labels| labels).count() * 2 > below.len()
    }

    /// Whether a row says in brackets what belongs above it, as `(signature) | (name)` does on a form. The unit of
    /// a name or a year stands below it, and is often the same for all. One of the captions stands below an empty
    /// place, a line to write on or a number. Names in brackets stand above numbers, or first of several rows.
    fn captions(&self, row: usize) -> bool {
        let line = self.own(row);
        let letters = |text: &str| text.chars().filter(|c| c.is_alphabetic()).count();
        let words = line.iter().filter(|cell| letters(self.text(cell)) > 2);
        let differ = |cell: &&Cell| self.text(cell) != self.text(line[0]);
        if line.len() < 2
            || !line.iter().all(|cell| in_one_pair(self.text(cell)))
            || !line.iter().any(differ)
            || words.count() * 2 <= line.len()
        {
            return false;
        }
        let mut below = self.cells[row + 1..].iter().filter(|line| !line.is_empty());
        if self.cells[..row].iter().all(Vec::is_empty) {
            return below.all(|line| line.len() < 2);
        }
        let numbers = below.next().map_or(0, |below| {
            let number = |cell: &&&Cell| {
                over(below, cell.column).is_some_and(|below| below.kind == Shown::Number)
            };
            line.iter().filter(number).count()
        });
        let free = |cell: &&Cell| {
            over(&self.cells[row - 1], cell.column).is_none_or(|above| {
                let text = self.text(above);
                let year = Shown::of(text.trim_end_matches('.'));
                !matches!(year, Shown::Year | Shown::Date) && !text.contains(char::is_alphabetic)
            })
        };
        numbers * 2 < line.len() && line.iter().any(free)
    }

    /// Whether half of a row are sentences, above others that are as well, or longer than any name. Such a
    /// table lays out a text, as those of minutes and glossaries do, and its first row is one of them all.
    fn tells(&self, row: usize) -> bool {
        let line = self.own(row);
        let below = |cell: &Cell| -> Vec<&str> {
            let rows = self.cells.iter().enumerate().skip(row + 1);
            let own =
                rows.filter_map(|(at, line)| over(line, cell.column).filter(|cell| cell.top == at));
            own.map(|cell| self.text(cell)).collect()
        };
        let tells = |cell: &&&Cell| {
            let text = self.text(cell);
            if longer(text, NAME) {
                let below = below(cell);
                // Names typed into one cell with blanks between them stand above figures typed the same way.
                let words = |text: &str| text.contains(char::is_alphabetic);
                let figures = !below.is_empty() && !below.iter().any(|text| words(text));
                return !(figures && words(text))
                    && (below.len() < ANSWERS || below.iter().any(|text| longer(text, LONG)));
            }
            prose(text) && {
                let below = below(cell);
                below.iter().filter(|text| prose(text)).count() * 2 > below.len()
            }
        };
        let told = line.iter().filter(tells).count();
        told > 0 && told * 2 >= line.len()
    }

    /// The first of the rows above the names that have groups of columns.
    fn outer(&self, head: usize) -> usize {
        let lines = &self.cells;
        // Names that reach down can leave a row between that has nothing of its own, or only a text at
        // the left.
        let empty = |row: usize| match self.own(row)[..] {
            [] => !lines[row].is_empty(),
            [only] => {
                let tall = lines[row].iter().filter(|cell| cell.top < row);
                only.column == 0 && !only.spans() && tall.filter(|cell| cell.spans()).count() > 1
            }
            _ => false,
        };
        // An empty row can part the groups from their names.
        let above = |top: usize| {
            let row = (0..top).rev().find(|&row| !empty(row))?;
            let far = row.checked_sub(1).filter(|_| lines[row].is_empty());
            let far = far.filter(|&far| {
                groups_above(&self.line(far, top), &self.named(top)) && !self.cut_across(far)
            });
            Some(far.unwrap_or(row))
        };
        let mut top = head;
        while let Some(row) = above(top)
            && head - row < DEPTH
            && (self.groups(row, top) || self.heads(row, top) || self.numbers(row, top))
            && !self.is_field(row, top)
            && !self.fields(row, top)
        {
            top = row;
        }
        top
    }

    /// Whether the next row above this one ends its cells in other places. Groups of groups end where these do,
    /// and the lines of a form anywhere.
    fn cut_across(&self, row: usize) -> bool {
        let line = self.own(row);
        let mut above = (0..row).rev().map(|row| self.own(row));
        let above = above.find(|line| !line.is_empty()).unwrap_or_default();
        let ends = |cell: &&Cell| line.iter().any(|own| own.right == cell.right);
        above.len() > 1 && !above.iter().all(ends)
    }

    /// The names right above a row that counts the columns, as in official forms. The rows below are cut
    /// like it. Where several such tables with other names follow each other, none of them names all rows.
    fn counted(&self) -> Option<Range<usize>> {
        let mut counts =
            (1..self.cells.len()).filter_map(|row| Some((row, self.count_below(row)?)));
        let (end, names) = counts.next()?;
        let same = |others: &[&Cell]| {
            others.len() == names.len()
                && (others.iter().zip(&names)).all(|(a, b)| self.text(a) == self.text(b))
        };
        if !counts.all(|(_, others)| same(&others)) {
            return None;
        }
        let rows = self.outer(names.iter().map(|name| name.top).min()?)..end;
        let other = self.cut_like(end, end + 1..self.cells.len()) == Some(false);
        (rows.len() <= DEPTH && !other).then_some(rows)
    }

    /// Whether most cells of these rows are as wide as the cell above them in another row, if any of the
    /// rows has more than one text.
    fn cut_like(&self, above: usize, rows: Range<usize>) -> Option<bool> {
        let (mut like, mut all) = (0, 0);
        for own in rows.map(|row| self.own(row)).filter(|own| own.len() > 1) {
            let wide = |cell: &&&Cell| {
                let name = over(&self.cells[above], cell.column);
                name.is_some_and(|name| (name.column, name.right) == (cell.column, cell.right))
            };
            like += own.iter().filter(wide).count();
            all += own.len();
        }
        (all > 0).then_some(like * 2 >= all)
    }

    /// The names that have this row right below them, if it counts the columns: a text as wide as each
    /// number.
    fn count_below(&self, row: usize) -> Option<Vec<&Cell>> {
        let line = self.cells.get(row)?;
        let own = |cell: &Cell| cell.top == row && cell.bottom == row;
        if !counts_columns(line.iter().map(|cell| self.text(cell))) || !line.iter().all(own) {
            return None;
        }
        let above = self.cells.get(row.checked_sub(1)?)?;
        // Beside a name that reaches down over several rows, another one can leave the last of them empty.
        let top = above.iter().map(|cell| cell.top).min()?;
        let name = |cell: &Cell| {
            let mut rows = self.cells[top..row].iter().rev();
            let name = rows.find_map(|line| over(line, cell.column))?;
            let wide = (name.column, name.right) == (cell.column, cell.right);
            (wide && self.text(name).contains(char::is_alphabetic)).then_some(name)
        };
        let names: Vec<_> = line.iter().map(name).collect::<Option<_>>()?;
        // `yes | no | yes` is a row of answers.
        let mut texts: Vec<_> = names.iter().map(|name| self.text(name)).collect();
        texts.sort_unstable();
        texts.dedup();
        (texts.len() > 2 && texts.len() * 2 > names.len()).then_some(names)
    }

    /// Whether a row above the names has groups of columns, and not a title or a note.
    fn groups(&self, row: usize, below: usize) -> bool {
        let line = self.own(row);
        let starts = |row: usize| self.own(row).first().is_some_and(|cell| cell.column == 0);
        let names = self
            .above(row, below + 1)
            .filter(|&(column, what)| column > 0 && what == Above::Name);
        let apart = match line[..] {
            [] => return false,
            [only] => {
                // One over all that stands below it is the title, also where the first columns are empty.
                let inside = |cell: &Cell| only.column <= cell.column && cell.right <= only.right;
                let title = || self.cells[below..].iter().flatten().all(inside);
                only.column > 0 && (only.spans() || self.repeats(below)) && !title()
            }
            _ => {
                !starts(row)
                    || !starts(below)
                    || line.iter().any(|cell| cell.spans())
                    || names.count() > 1
            }
        };
        apart && !self.notes(row) && self.can_name(row)
    }

    /// Whether a row above the names is a line of a form.
    fn is_field(&self, row: usize, below: usize) -> bool {
        self.cells[row].iter().all(|cell| cell.bottom < below)
            && form_above(&self.line(row, below), &self.line(below, below + 1), 0)
    }

    /// Whether a row above the names has nothing but fields of a form, as `as of | 31.12.2025` is one: right before
    /// each date or number stands its label, above a name, and it is no group of names. One over all names behind the
    /// label is none either if the row above has a label and its value in the same places. Groups can have a field
    /// beside them, and a version and a date can stand among many names.
    fn fields(&self, row: usize, below: usize) -> bool {
        let line = self.own(row);
        let places = |line: &[&Cell]| -> Vec<_> {
            line.iter().map(|cell| (cell.column, cell.right)).collect()
        };
        let mut above = (0..row).rev().map(|row| self.own(row));
        let above = above.find(|line| !line.is_empty());
        let again = line.len() == 2 && above.is_some_and(|above| places(&above) == places(&line));
        let field = |at: usize| {
            let label = at.checked_sub(1).map(|at| line[at]).filter(|label| {
                label.kind == Shown::Text
                    && label.bottom == row
                    && label.right + 1 == line[at].column
            });
            label.is_some_and(|label| over(&self.cells[below], label.column).is_some())
                && (again || self.under(line[at], below).count() < 2)
        };
        let value = |&at: &usize| matches!(line[at].kind, Shown::Date | Shown::Number);
        let group = |cell: &&Cell| cell.kind == Shown::Text && self.under(cell, below).count() > 1;
        let values: Vec<_> = (0..line.len()).filter(value).collect();
        !values.is_empty()
            && 4 * values.len() >= line.len()
            && !line.iter().any(group)
            && values.into_iter().all(field)
    }

    /// A cell above the row `next`, or a name.
    fn head(&self, cell: &Cell, next: usize) -> Head<'_> {
        Head {
            column: cell.column,
            right: cell.right,
            tall: cell.bottom >= next,
            text: self.text(cell),
        }
    }

    /// The cells that begin in a row, above the row `next`.
    fn line(&self, row: usize, next: usize) -> Vec<Head<'_>> {
        let line = self.own(row).into_iter();
        line.map(|cell| self.head(cell, next)).collect()
    }

    /// The names in a row, also those that begin above it.
    fn named(&self, row: usize) -> Vec<Head<'_>> {
        let names = self.cells[row].iter();
        names.map(|cell| self.head(cell, row + 1)).collect()
    }

    /// Whether a row above the names has groups of columns, though numbers stand in it.
    fn heads(&self, row: usize, below: usize) -> bool {
        !self.notes(row) && heads_above(&self.line(row, below), &self.named(below))
    }

    /// Whether numbers in a row above the names count these.
    fn numbers(&self, row: usize, below: usize) -> bool {
        let above = row
            .checked_sub(1)
            .map_or_else(Vec::new, |above| self.line(above, row));
        numbers_above(&above, &self.line(row, below), &self.named(below))
    }

    /// Whether one more row belongs to the header. It has a name above the values that no name from
    /// above reaches: above most of them if nothing stands at the left, else above all. And it is no
    /// row of the data: it has no name of its own at the left, or the first one there, or different
    /// words above several columns of values, or one above the numbers of the rows.
    fn goes_on(&self, top: usize, row: usize) -> bool {
        let line = self.own(row);
        let above = &self.cells[top..row];
        if self.cells[row].is_empty() || !self.can_name(row) {
            return false;
        }
        // A text over the labels and the values together is the title of the rows below it.
        let values = |column: usize| self.values[row + 1][column].is_some();
        if let [only] = line[..]
            && !values(only.column)
            && (only.column + 1..=only.right).any(values)
        {
            return false;
        }
        let named = |column: usize| above.iter().any(|line| over(line, column).is_some());
        let left = line.first().is_some_and(|cell| cell.column == 0);
        let apart = !left || !named(0);
        let (mut names, mut without) = (Vec::new(), 0);
        for (column, what) in self.above(row, row + 1) {
            match what {
                Above::Name | Above::Group => {
                    let cell = over(&self.cells[row], column).filter(|cell| cell.top == row);
                    names.extend(cell.map(|cell| self.text(cell)));
                }
                _ if apart && named(column) => {}
                _ => without += 1,
            }
        }
        if without > 0 && (left || without >= names.len()) {
            return false;
        }
        if names.is_empty() && !line.is_empty() {
            // Above text only merged ranges can tie the rows of a header together.
            let split = |group: &Cell| {
                let at = line.partition_point(|cell| cell.column < group.column);
                line.get(at + 1)
                    .is_some_and(|cell| cell.column <= group.right)
            };
            let tall = !left && over(&self.cells[row], 0).is_some();
            let divides = above.last().is_some_and(|line| line.iter().any(split));
            return tall && divides && !self.notes(row) || self.says_again(row);
        }
        let numbered = self.values[row + 1].first().is_some_and(Option::is_some);
        apart
            || names.iter().any(|&name| name != names[0])
            || numbered && line.len() > 2 && !self.repeats(row)
    }

    /// Whether a row says something about each of the names right above it but the first ones, as `High | Low`
    /// below `Najviša | Najniža` does: it has nothing at the left, where the rows below have their labels, and
    /// no other words stand in its columns.
    fn says_again(&self, row: usize) -> bool {
        let Some(above) = row.checked_sub(1).map(|row| self.own(row)) else {
            return false;
        };
        let line = self.own(row);
        let Some(first) = line.first().filter(|cell| cell.column > 0) else {
            return false;
        };
        let names = &above[above.partition_point(|name| name.column < first.column)..];
        let same =
            |(name, cell): (&&Cell, &&Cell)| (name.column, name.right) == (cell.column, cell.right);
        let word = |cell: &&Cell| {
            let text = self.text(cell);
            cell.kind == Shown::Text && !longer(text, LONG) && text.contains(char::is_alphabetic)
        };
        let below = &self.cells[row + 1..];
        let labels = below
            .iter()
            .filter(|line| line.first().is_some_and(|cell| cell.column == 0));
        let words = below
            .iter()
            .flatten()
            .any(|cell| cell.column >= first.column && cell.kind == Shown::Text);
        // Beside names of the labels, a few texts can be a record without a label.
        let (least, records) = if names.len() == above.len() {
            (2, 1)
        } else {
            (3, 3)
        };
        line.len() >= least
            && names.len() == line.len()
            && names.iter().zip(&line).all(same)
            && line.iter().all(word)
            && labels.count() >= records
            && !words
    }

    /// The names of a header with several rows, from the outside in: `2024 / Net`. A group without
    /// a merged range reaches over the empty cells at its right where only it can tell two equal
    /// names apart.
    fn names(&self, rows: Range<usize>) -> Vec<String> {
        let (first, last) = (rows.start, rows.end - 1);
        let spreads = self.repeats(last);
        let mut names = vec![Vec::new(); self.values[0].len()];
        // A form can have a field beside the groups of columns.
        let line = self.own(first);
        let line: Vec<_> = line
            .into_iter()
            .map(|cell| self.head(cell, first + 1))
            .collect();
        let fields = match first < last {
            true => fields_beside(&line)
                .checked_sub(1)
                .map(|at| line[at].column),
            false => None,
        };
        for row in rows.rev() {
            let mut group = None;
            let mut behind = Behind::default();
            let from = fields
                .filter(|_| row == first)
                .map_or(0, |column| column + 1);
            for (column, name) in names.iter_mut().enumerate().skip(from) {
                let mut cell = over(&self.cells[row], column);
                let reaches = spreads && row < last && over(&self.cells[last], column).is_some();
                if let Some(cell) = cell {
                    group = Some(cell).filter(|cell| cell.top == row);
                    if column == cell.column && cell.spans() {
                        behind.group(column, name.clone());
                    }
                } else if let Some(group) = group.filter(|group| group.spans()) {
                    // A name that begins below the group belongs to it, also where it reaches a little further.
                    let own = (row + 1..=last).find_map(|row| over(&self.cells[row], column));
                    let belongs = own.is_some_and(|own| {
                        let covered = (group.right + 1).saturating_sub(own.column);
                        2 * covered > own.right - own.column
                    });
                    cell = belongs.then_some(group);
                    if reaches {
                        behind.name(column, name.clone());
                    }
                } else if reaches {
                    cell = group;
                }
                let text = cell.map(|cell| self.text(cell));
                name.extend(text.filter(|&text| name.last() != Some(&text)));
            }
            for (group, column) in behind.again() {
                let text = over(&self.cells[row], group).map(|cell| self.text(cell));
                let name = &mut names[column];
                name.extend(text.filter(|&text| name.last() != Some(&text)));
            }
        }
        let join = |name: &Vec<&str>| name.iter().rev().copied().collect::<Vec<_>>().join(" / ");
        names.iter().map(join).collect()
    }
}

/// Reads the rows from below and counts what each column holds. A text over several columns, such as
/// a note below the table, says nothing about any but the first.
fn values(cells: &[Vec<Cell>]) -> Vec<Vec<Option<Shown>>> {
    let ends = cells.iter().filter_map(|line| line.last());
    let columns = ends.map(|cell| cell.right + 1).max().unwrap_or(0);
    let mut seen = vec![(0, 0, 0, None); columns];
    let mut values = vec![vec![None; columns]];
    for (row, line) in cells.iter().enumerate().rev() {
        for cell in line.iter().filter(|cell| cell.top == row) {
            let text = cell.kind == Shown::Text;
            let right = if text { cell.column } else { cell.right };
            for (all, letters, found, kind) in &mut seen[cell.column..=right] {
                *letters += usize::from(cell.letter);
                *all += usize::from(cell.kind != Shown::Nothing && !cell.letter);
                if matches!(cell.kind, Shown::Number | Shown::Year | Shown::Date) {
                    *found += 1;
                    *kind = kind.filter(|&k| k == Shown::Number).or(Some(cell.kind));
                }
            }
        }
        let most = |&(all, letters, found, kind): &(usize, usize, usize, Option<Shown>)| {
            kind.filter(|_| found * 3 >= all * 2 && found * 4 >= all + letters)
        };
        values.push(seen.iter().map(most).collect());
    }
    values.reverse();
    values
}
