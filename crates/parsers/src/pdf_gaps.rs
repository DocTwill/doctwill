//! Contents without leaders: only a gap stands between the title of an entry and the number of its
//! page. Their rows look like those of a table, and are lines all the same.
use super::{apart::goes_on, clean_key, contents, index, paint};
use crate::pdf_sheet::Area;
use doctwill_pdf::{
    layout::TextSpan,
    pipeline::converters::{brief, depth, number, values, written},
};
use paint::{Bit, Cell, Group, Piece, Row};
use std::{
    borrow::Cow,
    cell::{Cell as Known, OnceCell},
    collections::{HashMap, HashSet},
    ops::Range,
    sync::LazyLock,
};

/// Entries that stand under a name such as "Contents". Two can be the values of anything.
const NAMED: usize = 3;
/// Different numbers of pages that never fall, without a name above them. The values of a table
/// stand in this order once in 700 times.
const RISING: usize = 6;
/// The same where the titles have the numbers of sections, which rise as well.
const NUMBERED: usize = 3;
/// One row in so many can be something else.
const ODD: usize = 8;
/// Columns of entries side by side.
const COLUMNS: usize = 3;
/// The lines of a title. A list of tables can repeat whole captions.
const LINES: usize = 12;
/// Places of the same number on a page that are looked at, and words on its line.
const ALIKE: usize = 8;
const LEVEL: usize = 512;
/// The widest gap between a number and the title behind it, in the size of its type.
const FRONT: f32 = 3.;
/// One line in so many can be no title.
const PROSE: usize = 4;
/// Groups of rows of one page that are compared with all that the page draws.
const LOOKS: usize = 64;

/// What tells contents from a table beside their rows.
pub(super) struct Page<'a> {
    /// The first view of the page, which can have a name such as "Contents".
    view: &'a str,
    /// How many pages the file has.
    pages: &'a dyn Fn() -> usize,
    /// The lines and boxes that the page draws.
    boxes: &'a [Area],
    /// The words of the page, where their places are known.
    spans: Option<&'a [TextSpan]>,
    /// The numbers of pages that are painted apart from their titles.
    numbers: HashSet<(usize, u32)>,
    lines: OnceCell<Lines<'a>>,
    named: OnceCell<bool>,
    indexed: OnceCell<bool>,
    ruled: OnceCell<bool>,
    looks: Known<usize>,
    doubt: Known<bool>,
    /// Whether some rows were the index of a book, and others were none only for want of a name.
    index: Known<(bool, bool)>,
}

impl<'a> Page<'a> {
    pub fn new(view: &'a str, pages: &'a dyn Fn() -> usize, boxes: &'a [Area]) -> Self {
        Self {
            view,
            pages,
            boxes,
            spans: None,
            numbers: HashSet::new(),
            lines: OnceCell::new(),
            named: OnceCell::new(),
            indexed: OnceCell::new(),
            ruled: OnceCell::new(),
            looks: Known::new(LOOKS),
            doubt: Known::new(false),
            index: Known::new((false, false)),
        }
    }

    /// The same page with the places of its words.
    pub fn placed(mut self, spans: &'a [TextSpan]) -> Self {
        self.spans = Some(spans);
        self
    }

    /// Whether the number of a page stands behind words of a title, on their line. A number above its
    /// title, or in front of it, comes behind the title of another entry in the text. `led` tells of
    /// leaders before the number: a title above them can fill its line.
    pub fn leads(&self, title: &str, number: &str, led: bool) -> bool {
        let Some(spans) = self.spans else {
            return true;
        };
        let lines = self.lines.get_or_init(|| Lines::of(spans));
        lines.lead(&clean_key(title), number, led)
    }

    /// A page that is known to have contents, and the index of a book if that is `index`.
    pub fn known(self, index: bool) -> Self {
        let named = OnceCell::from(true);
        Self {
            named,
            ..self.with(index)
        }
    }

    /// A page that is known to have the index of a book if that is `index`.
    pub fn with(self, index: bool) -> Self {
        let indexed = match index {
            true => OnceCell::from(true),
            false => self.indexed,
        };
        Self { indexed, ..self }
    }

    /// The page has contents, and these are the numbers of its pages.
    pub fn count<'p>(&mut self, numbers: impl Iterator<Item = &'p Piece<'p>>) {
        self.named = OnceCell::from(true);
        self.numbers.extend(numbers.filter_map(sign));
    }

    /// Whether a piece is one of these numbers.
    pub fn counts(&self, piece: &Piece) -> bool {
        !self.numbers.is_empty() && sign(piece).is_some_and(|sign| self.numbers.contains(&sign))
    }

    /// Whether the page names contents.
    pub fn named(&self) -> bool {
        *(self.named).get_or_init(|| named(self.view))
    }

    /// Whether the page names the index of a book.
    fn indexed(&self) -> bool {
        *(self.indexed).get_or_init(|| self.view.lines().any(index::name))
    }

    /// Whether the numbers of some entries can be those of pages. A cover can have no number, and
    /// a page can be lacking.
    pub fn holds(&self, greatest: u32) -> bool {
        greatest as usize <= (self.pages)() * (ODD + 1) / ODD + 1
    }

    /// Whether the numbers of a list are those of pages, by their order and by the name of the page.
    pub fn lists(&self, order: &contents::Order) -> bool {
        self.lists_as(order, || self.named())
    }

    /// The same where `named` tells whether something names contents.
    pub fn lists_as(&self, order: &contents::Order, named: impl Fn() -> bool) -> bool {
        let rising = || {
            order.different >= RISING
                && order.falls == 0
                && !order.counts()
                && self.holds(order.greatest)
        };
        order.values >= NAMED && order.falls * ODD <= order.values && (named() || rising())
    }

    /// Whether rows were no contents only for want of a name.
    pub fn doubt(&self) -> bool {
        self.doubt.get()
    }

    /// Whether rows were the index of a book: all that can be some, or only those that need no name.
    pub fn index(&self) -> Option<bool> {
        let (some, doubt) = self.index.get();
        some.then_some(!doubt)
    }

    /// Whether rows are the index of a book.
    fn indexes(&self, rows: &[Vec<&str>]) -> bool {
        let Some(sure) = index::shown(rows, |number| self.holds(number)) else {
            return false;
        };
        let (some, doubt) = self.index.get();
        let own = sure || some || self.indexed();
        self.index.set((some || own, doubt || !own));
        own
    }

    /// Whether an upright line is as high as some rows of a table.
    fn ruled(&self) -> bool {
        let upright = |b: &Area| b.x1 - b.x0 < 3. && b.y1 - b.y0 > 36.;
        *(self.ruled).get_or_init(|| self.boxes.iter().any(upright))
    }

    /// Whether what the page draws has an edge from top to bottom in half of a place, or was looked
    /// at too often.
    fn crossed(&self, (x0, x1): (f32, f32), (y0, y1): (f32, f32)) -> bool {
        let Some(looks) = self.looks.get().checked_sub(1) else {
            return true;
        };
        self.looks.set(looks);
        let edges = self.boxes.iter().filter(|b| x0 < b.x1 && b.x1 < x1);
        let high = |b: &Area| (b.y1.min(y1) - b.y0.max(y0)).max(0.);
        edges.map(high).sum::<f32>() * 2. > y1 - y0
    }
}

/// What tells a piece from all others: its first run, and where it begins on the page.
fn sign(piece: &Piece) -> Option<(usize, u32)> {
    let first = piece.bits.first()?;
    Some((std::ptr::from_ref(first.span) as usize, first.x0.to_bits()))
}

/// The words of a page in the order of their baselines, and those that begin with a number.
struct Lines<'a> {
    all: Vec<&'a TextSpan>,
    numbers: HashMap<&'a str, Vec<usize>>,
}

impl<'a> Lines<'a> {
    fn of(spans: &'a [TextSpan]) -> Self {
        let mut all: Vec<&TextSpan> = spans.iter().collect();
        all.sort_by(|a, b| a.bbox.y.total_cmp(&b.bbox.y));
        let mut numbers: HashMap<&str, Vec<usize>> = HashMap::new();
        for (i, span) in all.iter().enumerate() {
            // Leaders can stand before the number, and the next title behind it.
            let text = (span.text).trim_start_matches(|c: char| !c.is_alphanumeric());
            let word = text.split_whitespace().next().unwrap_or_default();
            let word = word.trim_end_matches(|c: char| !c.is_alphanumeric());
            if number(word).is_some() {
                numbers.entry(word).or_default().push(i);
            }
        }
        Self { all, numbers }
    }

    /// Whether the words that end next to a number on its line belong to a title.
    fn lead(&self, title: &str, number: &str, led: bool) -> bool {
        let places = self.numbers.get(number.trim_matches('*')).into_iter();
        let mut places = places.flatten().take(ALIKE).peekable();
        let own = |&i: &usize| {
            let (own, near) = (&self.all[i].bbox, 0.35 * self.all[i].font_size);
            let from = self.all.partition_point(|s| s.bbox.y < own.y - near);
            let level = self.all[from..].iter().take(LEVEL);
            let level = level.take_while(|s| s.bbox.y <= own.y + near);
            let words = level.filter(|s| s.bbox.x < own.x && letters(&s.text));
            let last = words.max_by(|a, b| a.bbox.right().total_cmp(&b.bbox.right()));
            last.map_or(led, |s| title.contains(&clean_key(&s.text)))
        };
        led && places.peek().is_none() || places.any(own)
    }
}

/// A field of a row: its text, and its left and right edge.
pub(super) struct Slot {
    pub text: String,
    pub x0: f32,
    pub x1: f32,
    /// How far apart two edges can be that are flush.
    pub near: f32,
    pub lines: usize,
}

/// The fields of a row that are one entry: those of its title, and the one behind them with the
/// number of its page or, above the numbers, the word for them.
struct Place {
    row: usize,
    title: Range<usize>,
    number: Option<usize>,
    head: bool,
}

/// The number of a page in a field of its own, also behind the word for a page: "S. 12".
pub(super) fn paged(text: &str) -> Option<(&str, Option<u32>)> {
    let text = text.trim();
    number(text).or_else(|| {
        let at = text.find(|c: char| c.is_ascii_digit())?;
        let (word, rest) = text.split_at(at);
        PAGES
            .contains(clean_key(word).as_str())
            .then(|| number(rest))?
    })
}

fn letters(text: &str) -> bool {
    text.contains(char::is_alphabetic)
}

/// The entries of rows that are contents, one column of them after the other. `ruled` tells whether
/// a line stands between two places in these rows, and `sure` whether their numbers are known to be
/// those of pages.
fn lists(
    rows: &[Vec<Slot>],
    page: &Page,
    ruled: impl Fn(f32, f32) -> bool,
    sure: bool,
) -> Option<Vec<Vec<Place>>> {
    // Most tables end with something else.
    let last = |r: &Vec<Slot>| {
        r.last()
            .filter(|_| r.len() > 1)
            .is_some_and(|s| paged(&s.text).is_some())
    };
    let ends = rows.iter().filter(|r| last(r)).count();
    if !sure && (ends < NAMED || ends * NAMED < rows.len()) {
        return None;
    }
    let mut places: Vec<Place> = Vec::with_capacity(rows.len());
    for (n, row) in rows.iter().enumerate() {
        let (mut from, mut words) = (0, false);
        for (i, slot) in row.iter().enumerate() {
            if words && slot.lines == 1 && paged(&slot.text).is_some() {
                places.push(Place {
                    row: n,
                    title: from..i,
                    number: Some(i),
                    head: false,
                });
                (from, words) = (i + 1, false);
            } else {
                words |= letters(&slot.text);
            }
        }
        if from < row.len() {
            places.push(Place {
                row: n,
                title: from..row.len(),
                number: None,
                head: false,
            });
        }
    }
    // The numbers of a column are flush at one of their edges.
    let mut columns: Vec<(f32, f32, usize)> = Vec::new();
    for slot in places.iter().filter_map(|p| rows[p.row].get(p.number?)) {
        let near = |a: f32, b: f32| (a - b).abs() < slot.near;
        let at = (columns.iter()).position(|k| near(k.0, slot.x0) || near(k.1, slot.x1));
        if at.is_none() && columns.len() == 2 * COLUMNS {
            return None;
        }
        let at = at.unwrap_or_else(|| {
            columns.push((slot.x0, slot.x1, 0));
            columns.len() - 1
        });
        let k = &mut columns[at];
        *k = (k.0.min(slot.x0), k.1.max(slot.x1), k.2 + 1);
    }
    let all: usize = columns.iter().map(|k| k.2).sum();
    columns.retain(|k| k.2 * ODD > all);
    columns.sort_by(|a, b| a.0.total_cmp(&b.0));
    if columns.is_empty() || columns.len() > COLUMNS {
        return None;
    }
    // The numbers of a column stand to the right of its titles.
    let of = |p: &Place| {
        columns
            .iter()
            .position(|k| rows[p.row][p.title.start].x0 < k.0)
    };
    let mut lefts = vec![f32::MAX; columns.len()];
    for place in &places {
        if let Some(at) = of(place) {
            lefts[at] = lefts[at].min(rows[place.row][place.title.start].x0);
        }
    }
    let mut lists: Vec<Vec<Place>> = columns.iter().map(|_| Vec::new()).collect();
    let mut numbered = vec![false; columns.len()];
    // Rows that are none of contents, and whether words name the column of the numbers that are
    // none for a page.
    let (mut odd, mut strange) = (0, false);
    // A tag can give a whole run of leaders a single replacement
    // dot. It is a field between title and page on every numbered
    // row. An isolated full stop or a ruled table supplies no proof.
    let leader =
        |row: &&Vec<Slot>| row.len() >= 3 && row[row.len() - 2].text.trim() == "." && last(row);
    let dots = ends >= NAMED
        && rows.iter().filter(leader).count() == ends
        && page.named()
        && !page.ruled();
    for mut place in places {
        let row = &rows[place.row];
        if dots
            && place.number.is_some()
            && place.title.len() > 1
            && row[place.title.end - 1].text.trim() == "."
        {
            place.title.end -= 1;
        }
        let title = &row[place.title.clone()];
        let at = of(&place);
        let list = at.unwrap_or(columns.len() - 1);
        let column = columns[list];
        let own = |s: &Slot| s.x1 > column.0 && s.x0 < column.1;
        odd += usize::from(at.is_none());
        if let Some(i) = place.number {
            // A value among the fields of a title is one of a table with several columns of them.
            // The first field can be the number of the section.
            let value = title[1..].iter().any(|s| !letters(&s.text));
            odd += usize::from(at.is_some() && (!own(&row[i]) || title.len() > 3 || value));
            numbered[list] = true;
        } else {
            let last = &title[title.len() - 1];
            let word = word(&last.text);
            if own(last) && last.x0 > (column.0 + lefts[list].min(column.0)) / 2. {
                strange |= !word;
                place.head = !numbered[list];
                // "Page" above the numbers, or "in the pocket" in the place of one.
                if title.len() > 1 && last.lines == 1 && (word || !place.head) {
                    place.title.end -= 1;
                    place.number = Some(place.title.end);
                }
            }
        }
        lists[list].push(place);
    }
    let mut order = contents::Order::default();
    let (mut sections, mut fresh) = (0, false);
    for place in lists.iter().flatten().filter(|p| !p.head) {
        let row = &rows[place.row];
        let value = place.number.and_then(|i| paged(&row[i].text));
        if let Some((part, value)) = value {
            order.add(part, value, std::mem::take(&mut fresh));
        } else {
            fresh = true;
        }
        if sections < 2 {
            let text: Vec<&str> = row[place.title.clone()].iter().map(|s| &*s.text).collect();
            sections += usize::from(depth(&text.join(" ")).is_some_and(|depth| depth > 1));
        }
    }
    if odd * ODD > order.all {
        return None;
    }
    let crossed = || {
        lists.iter().zip(&columns).any(|(list, column)| {
            let own = list.iter().filter(|p| p.number.is_some() && !p.head);
            let ends = own.map(|p| rows[p.row][p.title.end - 1].x1);
            ruled(ends.fold(f32::MIN, f32::max), column.0)
        })
    };
    let rising = || {
        let few = order.different >= NUMBERED && order.values >= 5 && sections == 2;
        (few || order.different >= RISING)
            && !strange
            && order.falls + order.again == 0
            && !order.counts()
            && page.holds(order.greatest)
    };
    let few = order.values >= NAMED && order.falls * ODD <= order.values;
    if sure || few && page.named() || rising() && !crossed() {
        return Some(lists);
    }
    page.doubt.set(page.doubt.get() || few);
    None
}

/// The only field of a row, if it is short.
fn field(row: &Row) -> String {
    match &row.cells[..] {
        [cell] if cell.lines.len() == 1 && cell.length() <= 12 => paint::cell_text(cell),
        _ => String::new(),
    }
}

/// Whether some rows are only the numbers of pages, which the producer has painted as a column of
/// their own.
fn column(rows: &[Row], page: &Page) -> bool {
    numbers(&rows.iter().map(field).collect::<Vec<_>>(), page)
}

/// Whether some texts are the numbers of pages in contents.
pub(super) fn numbers(texts: &[String], page: &Page) -> bool {
    let (mut order, mut odd) = (contents::Order::default(), 0);
    for text in texts {
        match paged(text) {
            Some((part, value)) => order.add(part, value, false),
            None => odd += 1,
        }
        if odd > 1 + texts.len() / ODD {
            return false;
        }
    }
    page.lists(&order)
}

/// A line that stands before a column of numbers.
struct Before {
    y: f32,
    x1: f32,
    /// Its group, its row there, and its place in its field.
    at: (usize, usize, usize),
    /// Whether that is the last field of the row.
    last: bool,
}

/// Puts such numbers behind the titles on whose baselines they stand.
pub(super) fn beside<'a>(mut groups: Vec<Group<'a>>, page: &Page) -> Vec<Group<'a>> {
    let columns = (0..groups.len()).filter(|&at| column(&groups[at].rows, page));
    let columns: Vec<usize> = columns.take(COLUMNS).collect();
    let end = columns.iter().map(|&at| groups[at].x0);
    let end = end.fold(f32::MIN, f32::max);
    for at in columns {
        let (axis, left) = (groups[at].axis, groups[at].x0);
        // The name of the contents can stand above the numbers.
        let numbers = groups[at]
            .rows
            .iter()
            .filter(|row| paged(&field(row)).is_some());
        let numbers: Vec<&Cell> = numbers.map(|row| &row.cells[0]).collect();
        if numbers.is_empty() {
            continue;
        }
        let least = |all: &mut dyn Iterator<Item = f32>| all.fold(f32::MAX, f32::min);
        let most = |all: &mut dyn Iterator<Item = f32>| all.fold(f32::MIN, f32::max);
        let from = least(&mut numbers.iter().map(|c| c.x0));
        let right = most(&mut numbers.iter().map(|c| c.x1));
        let low = least(&mut numbers.iter().map(|c| c.low()));
        let top = most(&mut numbers.iter().map(|c| c.top()));
        let mut lines: Vec<Before> = Vec::new();
        // The words that begin right behind the last column, and how many lines stand between the
        // numbers of this one.
        let (mut behind, mut within): (Vec<&Piece>, usize) = (Vec::new(), 0);
        for (g, group) in groups.iter().enumerate() {
            if group.axis != axis || g == at {
                continue;
            }
            for (r, row) in group.rows.iter().enumerate() {
                for (c, cell) in row.cells.iter().enumerate() {
                    let last = c + 1 == row.cells.len();
                    for (i, l) in cell.lines.iter().enumerate() {
                        let inside = l.x0 < right && l.x1 > from && low < l.y && l.y < top;
                        within += usize::from(inside);
                        if last && left >= end && (-0.3..FRONT).contains(&((l.x0 - right) / l.em)) {
                            behind.push(l);
                        }
                        if l.x1 < left + 0.3 * l.em {
                            let (y, x1, at) = (l.y, l.x1, (g, r, i));
                            lines.push(Before { y, x1, at, last });
                        }
                    }
                }
            }
        }
        // Numbers above or below their titles have words between them.
        if within * PROSE > numbers.len() {
            continue;
        }
        lines.sort_by(|a, b| a.y.total_cmp(&b.y));
        let mut taken = HashSet::new();
        let place = |number: &Row| {
            let (y, em) = (number.top(), number.em());
            let from = lines.partition_point(|l| l.y < y - 0.35 * em);
            let level = lines[from..].iter().take(LOOKS);
            let level = level.take_while(|l| l.y < y + 0.35 * em);
            let line = level.max_by(|a, b| a.x1.total_cmp(&b.x1))?;
            (line.last && taken.insert(line.at)).then_some(line.at)
        };
        let rows = &groups[at].rows;
        let places: Vec<Option<(usize, usize, usize)>> = rows.iter().map(place).collect();
        let lost = places.iter().filter(|p| p.is_none()).count();
        if lost > 1 + places.len() / ODD {
            continue;
        }
        // Lines of a text have no numbers. Those in front of their titles belong to these.
        let text = |&(g, r, i): &(usize, usize, usize)| {
            let line = groups[g].rows[r]
                .cells
                .last()
                .map(|cell| cell.lines[i].text());
            line.is_some_and(|line| goes_on(&line))
        };
        let texts = places.iter().flatten().filter(|at| text(at)).count();
        // The first one that the page paints on the line of a number.
        let mut behind: Vec<(usize, &Piece)> = behind.into_iter().enumerate().collect();
        behind.sort_by(|a, b| a.1.y.total_cmp(&b.1.y));
        let ahead = numbers.iter().filter_map(|c| {
            let (y, near) = (c.top(), 0.35 * c.em());
            let from = behind.partition_point(|(_, l)| l.y <= y - near);
            let level = behind[from..].iter().take(LOOKS);
            let level = level.take_while(|(_, l)| l.y < y + near);
            level.min_by_key(|(place, _)| place).map(|(_, l)| l)
        });
        let titles = ahead.filter(|title| !goes_on(&title.text())).count();
        if texts > 1 && texts * PROSE > places.len() || titles * 2 >= numbers.len() {
            continue;
        }
        let rows = std::mem::take(&mut groups[at].rows);
        let (mut found, mut own) = (Vec::new(), Vec::new());
        for (number, place) in rows.into_iter().zip(places) {
            match place {
                Some(place) => found.push((place, number)),
                None => own.push(number),
            }
        }
        groups[at].rows = own;
        found.sort_by_key(|(place, _)| *place);
        let mut found = found.into_iter().peekable();
        for (g, group) in groups.iter_mut().enumerate() {
            if found.peek().is_none_or(|(place, _)| place.0 != g) {
                continue;
            }
            for (r, mut row) in std::mem::take(&mut group.rows).into_iter().enumerate() {
                let mut own = Vec::new();
                while let Some((place, number)) = found.next_if(|(at, _)| (at.0, at.1) == (g, r)) {
                    group.x1 = number.cells.iter().map(|c| c.x1).fold(group.x1, f32::max);
                    own.push((place.2, number));
                }
                // The lines of one field can be entries as well: the last one is cut off first.
                let (mut first, mut below): (Option<Row>, Vec<Row>) = (None, Vec::new());
                for (line, number) in own.into_iter().rev() {
                    let field = row.cells.last_mut().filter(|_| line > 0);
                    let Some(lines) = field.map(|cell| cell.lines.split_off(line)) else {
                        first = Some(number);
                        continue;
                    };
                    let mut cells = vec![Cell::of(lines)];
                    cells.extend(number.cells);
                    below.push(Row { cells });
                }
                if let Some(cell) = (!below.is_empty()).then(|| row.cells.pop()).flatten() {
                    row.cells.push(Cell::of(cell.lines));
                }
                if let Some(number) = first {
                    row.cells.extend(number.cells);
                }
                group.rows.push(row);
                group.rows.extend(below.into_iter().rev());
            }
        }
    }
    groups.retain(|group| !group.rows.is_empty());
    groups
}

/// A line by its group, its row there, and its place in the first field of the row.
type At = (usize, usize, usize);

/// The lines of a row that are nothing but labels, as "Tabel 4" and "SECTION 1." are.
fn labels<'r, 'a>(row: &'r Row<'a>) -> impl Iterator<Item = (usize, &'r Piece<'a>)> {
    let short = |line: &Piece| {
        let bytes: usize = line.bits.iter().map(|b| b.text.len()).sum();
        bytes <= 4 * contents::LABEL
    };
    let lines = match &row.cells[..] {
        [cell] => &cell.lines[..],
        _ => &[],
    };
    let lines = lines.iter().enumerate();
    lines.filter(move |(_, line)| short(line) && contents::label(&line.text()).is_some())
}

/// Puts labels that the producer has painted as a column of their own in front of the titles on
/// whose baselines they stand, if these lead to the numbers of pages.
pub(super) fn ahead<'a>(mut groups: Vec<Group<'a>>, page: &Page) -> Vec<Group<'a>> {
    let rows = || {
        let groups = groups.iter().enumerate();
        groups.flat_map(|(g, group)| {
            let rows = group.rows.iter().enumerate();
            rows.map(move |(r, row)| ((g, r), group.axis, row))
        })
    };
    let own = rows()
        .flat_map(|((g, r), axis, row)| labels(row).map(move |(i, line)| (axis, (g, r, i), line)));
    let own: Vec<(i8, At, &Piece)> = own.collect();
    if own.len() < NAMED {
        return groups;
    }
    // All other lines, and whether they stand in the first field of their row.
    let apart: HashSet<At> = own.iter().map(|label| label.1).collect();
    let mut lines: Vec<(i8, At, bool, &Piece)> = Vec::new();
    for ((g, r), axis, row) in rows() {
        for (c, cell) in row.cells.iter().enumerate() {
            let all = cell.lines.iter().enumerate();
            let all = all.map(|(i, line)| (axis, (g, r, i), c == 0, line));
            lines.extend(all.filter(|line| !line.2 || !apart.contains(&line.1)));
        }
    }
    lines.sort_by(|a, b| a.0.cmp(&b.0).then(a.3.y.total_cmp(&b.3.y)));
    let mut taken = HashSet::new();
    let title = |&(axis, at, label): &(i8, At, &Piece<'a>)| {
        let (y, near) = (label.y, 0.35 * label.em);
        let from = lines.partition_point(|l| (l.0, l.3.y) < (axis, y - near));
        let level = lines[from..].iter().take(LOOKS);
        let level = level.take_while(|l| l.0 == axis && l.3.y < y + near);
        let behind = level.filter(|l| l.3.x0 > label.x1);
        let title = behind.min_by(|a, b| a.3.x0.total_cmp(&b.3.x0))?;
        let first = title.2 && letters(&title.3.text());
        (first && taken.insert(title.1)).then(|| (at, title.1, label.clone()))
    };
    let found: Vec<(At, At, Piece)> = own.iter().filter_map(title).collect();
    // Others can stand on lines of their own, such as the names of parts.
    if found.len() < NAMED || 2 * found.len() < own.len() {
        return groups;
    }
    let (mut order, mut seen) = (contents::Order::default(), HashSet::new());
    for &(_, (g, r, _), _) in &found {
        if !seen.insert((g, r)) {
            continue;
        }
        let fields: Vec<String> = groups[g].rows[r]
            .cells
            .iter()
            .map(paint::cell_text)
            .collect();
        // Leaders can stand in the field of the title and in that of the number.
        let text = fields.join("\t");
        let number = match values(&text).last() {
            Some(at) => paged(&text[at..]),
            None => fields.last().and_then(|text| paged(text)),
        };
        if let Some((part, value)) = number {
            order.add(part, value, false);
        }
    }
    if !page.lists(&order) {
        return groups;
    }
    let gone: HashSet<At> = found.iter().map(|label| label.0).collect();
    let mut found: HashMap<At, Piece> = found
        .into_iter()
        .map(|(_, to, label)| (to, label))
        .collect();
    let changed: HashSet<usize> = gone.iter().chain(found.keys()).map(|at| at.0).collect();
    for (g, group) in groups
        .iter_mut()
        .enumerate()
        .filter(|(g, _)| changed.contains(g))
    {
        let mut rows = Vec::with_capacity(group.rows.len());
        for (r, mut row) in std::mem::take(&mut group.rows).into_iter().enumerate() {
            // The lines of one field can be entries as well: each of them begins a row. The fields
            // behind it belong to the last one.
            let mut parts: Vec<(Option<Piece>, Vec<Piece>)> = Vec::new();
            let first = row.cells.drain(..1.min(row.cells.len()));
            for (i, line) in first.flat_map(|cell| cell.lines).enumerate() {
                if gone.contains(&(g, r, i)) {
                    continue;
                }
                let label = found.remove(&(g, r, i));
                match parts.last_mut().filter(|_| label.is_none()) {
                    Some(part) => part.1.push(line),
                    None => parts.push((label, vec![line])),
                }
            }
            rows.extend(parts.into_iter().map(|(label, lines)| {
                let label = label.map(|label| Cell::of(vec![label]));
                let cells = label.into_iter().chain([Cell::of(lines)]).collect();
                Row { cells }
            }));
            if let Some(last) = rows.last_mut() {
                last.cells.append(&mut row.cells);
            }
        }
        *group = Group::of(group.axis, rows);
    }
    groups.retain(|group| !group.rows.is_empty());
    groups
}

/// An entry: the lines of its title, and the number of its page if it has one.
pub(super) struct Entry<'r, 'a> {
    pub title: Vec<Vec<&'r Piece<'a>>>,
    pub number: Option<&'r Piece<'a>>,
    /// The fields with more pages, in an index.
    pub more: Vec<&'r Piece<'a>>,
    /// Its first and its last row.
    rows: (usize, usize),
}

/// The entries among some rows of a page, where `own` are those from the first number to the last
/// one, and the rows that they take: a title can begin above its number and go on below it.
/// `level` tells whether the rows are written from left to right, as the boxes of the page are.
pub(super) fn entries<'r, 'a>(
    all: &'r [Row<'a>],
    own: Range<usize>,
    page: &Page,
    level: bool,
) -> Option<(Range<usize>, Vec<Entry<'r, 'a>>)> {
    let rows = &all[own.clone()];
    // Most tables end with something else, so that this is all they cost.
    let paged = |r: &&Row| {
        let last = r.cells.last().filter(|c| c.length() <= 12);
        r.cells.len() > 1 && last.is_some_and(|c| paged(&paint::cell_text(c)).is_some())
    };
    let ends = rows.iter().filter(paged).count();
    // Numbers that are painted apart from their titles have shown what they are.
    let counted = |r: &&Row| (r.cells.last()).is_some_and(|c| page.counts(&c.lines[0]));
    let sure = ends > 0 && rows.iter().filter(paged).all(|r| counted(&r));
    if !sure && (ends < NAMED || ends * NAMED < rows.len()) {
        return None;
    }
    let slot = |c: &Cell| Slot {
        text: paint::cell_text(c),
        x0: c.x0,
        x1: c.x1,
        near: c.em(),
        lines: c.lines.len(),
    };
    let slots: Vec<Vec<Slot>> = (rows.iter())
        .map(|r| r.cells.iter().map(slot).collect())
        .collect();
    let high = rows.iter().map(Row::top).fold(f32::MIN, f32::max);
    let low = rows.iter().map(Row::low).fold(f32::MAX, f32::min);
    // An upright line between the titles and the numbers, or the end of boxes around the titles.
    let ruled = |end: f32, start: f32| level && page.crossed((end - 1., start + 1.), (low, high));
    let Some(mut lists) = lists(&slots, page, ruled, sure) else {
        return in_index(all, own, &slots, page);
    };
    for place in lists.iter_mut().flatten() {
        place.row += own.start;
    }
    let [list] = &mut lists[..] else {
        let entries = lists
            .iter()
            .flat_map(|list| Listing::new(list, all, &own).entries());
        let entries = entries.collect();
        return Some(within(all, own, entries));
    };
    // The rows of one field next to them can be lines of the first and the last title.
    let line = |&row: &usize| all[row].cells.len() == 1;
    let place = |row| Place {
        row,
        title: 0..1,
        number: None,
        head: false,
    };
    let above = (0..own.start).rev().take(LINES - 1).take_while(line);
    let mut above: Vec<Place> = above.map(place).collect();
    above.reverse();
    let below = (own.end..all.len()).take(LINES - 1).take_while(line);
    list.splice(0..0, above);
    list.extend(below.map(place));
    let mut entries = Listing::new(list, all, &own).entries();
    entries.retain(|entry| entry.rows.1 >= own.start && entry.rows.0 < own.end);
    let first = entries.first()?.rows.0.min(own.start);
    let last = entries.last()?.rows.1 + 1;
    Some(within(all, first..last.max(own.end), entries))
}

/// The entries of an index, whose pages stand in fields of their own.
fn in_index<'r, 'a>(
    all: &'r [Row<'a>],
    own: Range<usize>,
    slots: &[Vec<Slot>],
    page: &Page,
) -> Option<(Range<usize>, Vec<Entry<'r, 'a>>)> {
    let texts: Vec<Vec<&str>> = (slots.iter())
        .map(|row| row.iter().map(|slot| slot.text.as_str()).collect())
        .collect();
    if !page.indexes(&texts) {
        return None;
    }
    let mut out: Vec<Entry> = Vec::with_capacity(texts.len());
    for ((at, row), texts) in all[own.clone()].iter().enumerate().zip(&texts) {
        let mut rows = (own.start + at, own.start + at);
        let fields = |cells: &'r [Cell<'a>]| cells.iter().flat_map(|c| &c.lines);
        let (title, mut numbers) = match (index::kind(texts), out.last_mut()) {
            (
                index::Kind::Entry {
                    words, apart: true, ..
                },
                _,
            ) => {
                let mut title = lines(&row.cells[..words]);
                if let Some(previous) = out.last()
                    && previous.number.is_none()
                    && let [first] = &previous.title[..]
                    && let [piece] = &first[..]
                    && index::wrapped(&piece.text(), texts[0])
                    && let Some(mut before) = out.pop()
                {
                    rows.0 = before.rows.0;
                    before.title.append(&mut title);
                    title = before.title;
                }
                (title, fields(&row.cells[words..]))
            }
            (index::Kind::More, Some(last)) => {
                last.rows.1 = rows.1;
                match last.number {
                    Some(_) => last.more.extend(fields(&row.cells)),
                    None => last.title.extend(lines(&row.cells)),
                }
                continue;
            }
            _ => (lines(&row.cells), fields(&[])),
        };
        let number = numbers.next();
        let more = numbers.collect();
        out.push(Entry {
            title,
            number,
            more,
            rows,
        });
    }
    Some((own, out))
}

/// The entries from the first number to the last one, if columns of text stand so close above or below
/// them that they share their rows with them. Such a row has words in several fields, and one of them
/// begins where no field of a title does.
fn within<'r, 'a>(
    all: &[Row],
    own: Range<usize>,
    mut entries: Vec<Entry<'r, 'a>>,
) -> (Range<usize>, Vec<Entry<'r, 'a>>) {
    let (mut first, mut last) = (own.end, own.start);
    let mut edges: Vec<f32> = Vec::new();
    for entry in entries.iter().filter(|entry| entry.number.is_some()) {
        (first, last) = (first.min(entry.rows.0), last.max(entry.rows.1 + 1));
        edges.extend(entry.title.iter().flatten().map(|piece| piece.x0));
    }
    edges.sort_unstable_by(f32::total_cmp);
    let fits = |c: &Cell| {
        let at = edges.partition_point(|x| *x < c.x0 - c.em());
        edges.get(at).is_some_and(|x| *x <= c.x0 + c.em())
    };
    let beside = |r: &Row| {
        let texts: Vec<String> = r.cells.iter().map(paint::cell_text).collect();
        let named = texts.last().is_some_and(|text| word(text));
        let words = texts.iter().filter(|text| letters(text)).count();
        words > 1 && !named && !r.cells.iter().all(fits)
    };
    let text = |entry: &Entry| {
        entry.number.is_none() && all[entry.rows.0..=entry.rows.1].iter().any(beside)
    };
    let above = entries.iter().any(|e| e.rows.1 < first && text(e));
    let below = entries.iter().any(|e| e.rows.0 >= last && text(e));
    let own = Range {
        start: if above { first } else { own.start },
        end: if below { last } else { own.end },
    };
    entries.retain(|entry| own.start <= entry.rows.0 && entry.rows.1 < own.end);
    (own, entries)
}

/// A view of a page as it will be written: contents that it has as a table, or with their numbers
/// apart, are lines.
pub(super) fn settle(view: &str, page: &Page) -> String {
    let settled = super::apart::settle(view, page);
    let view = settled.as_deref().unwrap_or(view);
    let lines = |text: &str| match text.trim_start().starts_with('|') && text.contains("---") {
        true => table(&super::merged::fields(text.trim()), page).map(|lines| lines.join("\n\n")),
        false => None,
    };
    let whole = || {
        let texts = view.split("\n\n");
        let texts = texts.map(|text| lines(text).map_or(Cow::Borrowed(text), Cow::Owned));
        texts.collect::<Vec<_>>().join("\n\n")
    };
    let settled = whole();
    // A long index speaks for the short ones above it.
    match page.index() {
        Some(false) => whole(),
        _ => settled,
    }
}

/// Values at the varying ends of bars do not occupy different table
/// columns. Retain every label and value together as a line of text.
fn bar_labels(rows: &[Vec<String>], page: &Page) -> Option<Vec<String>> {
    let spans = page.spans?;
    if !(4..=256).contains(&rows.len())
        || page.boxes.len() < rows.len()
        || rows.len() * (spans.len() + page.boxes.len()) > 500_000
    {
        return None;
    }
    let mut labels = Vec::new();
    let mut axis = None::<f32>;
    let mut scale = None::<f64>;
    let mut top = f32::MAX;
    let mut columns = HashSet::new();
    for row in rows {
        let mut cells = row.iter().enumerate().filter(|(_, s)| !s.is_empty());
        let (0, name) = cells.next()? else {
            return None;
        };
        let (column, value) = cells.next()?;
        if cells.next().is_some()
            || !name.contains(char::is_alphabetic)
            || !super::grow::value(value)
        {
            return None;
        }
        let number = super::columns::worth(value)?;
        if !number.is_finite() || number <= 0. {
            return None;
        }
        let mut matches = spans
            .iter()
            .filter(|s| !s.is_invisible && s.text.trim() == name);
        let label = matches.next()?;
        if matches.next().is_some() || label.bbox.y >= top {
            return None;
        }
        top = label.bbox.y;
        let em = label.font_size.clamp(5., 24.);
        let amount = spans.iter().find(|s| {
            !s.is_invisible && s.text.trim() == value && (s.bbox.y - top).abs() < 0.35 * em
        })?;
        let bar = page.boxes.iter().find(|b| {
            let y = top + 0.3 * em;
            b.y0 < y
                && b.y1 > y
                && b.width() > 2. * b.height()
                && (0.4 * em..2.5 * em).contains(&b.height())
                && label.bbox.right() < b.x0
                && (-0.15 * em..1.5 * em).contains(&(amount.bbox.x - b.x1))
        })?;
        let ratio = bar.width() as f64 / number;
        if (bar.x0 - *axis.get_or_insert(bar.x0)).abs() > 0.35 * em
            || (ratio - *scale.get_or_insert(ratio)).abs() > 0.08 * ratio
        {
            return None;
        }
        columns.insert(column);
        labels.push(format!("{name} {value}"));
    }
    (columns.len() >= 2).then_some(labels)
}

/// The lines of a table that is written with bars, if it is contents.
pub(super) fn table(rows: &[Vec<String>], page: &Page) -> Option<Vec<String>> {
    if let Some(labels) = bar_labels(rows, page) {
        return Some(labels);
    }
    let slot = |(i, text): (usize, &String)| Slot {
        text: text.replace('*', ""),
        x0: i as f32,
        x1: i as f32 + 0.5,
        near: 0.25,
        lines: 1,
    };
    let full = |(_, text): &(usize, &String)| !text.is_empty();
    let slots: Vec<Vec<Slot>> = (rows.iter())
        .map(|r| r.iter().enumerate().filter(full).map(slot).collect())
        .filter(|r: &Vec<Slot>| !r.is_empty())
        .collect();
    let texts: Vec<Vec<&str>> = (rows.iter())
        .map(|r| {
            r.iter()
                .map(String::as_str)
                .filter(|t| !t.is_empty())
                .collect()
        })
        .filter(|r: &Vec<&str>| !r.is_empty())
        .collect();
    let Some(lists) = lists(&slots, page, |_, _| page.ruled(), false) else {
        return page.indexes(&texts).then(|| index::lines(rows));
    };
    // The letters of a printed line without its leaders.
    let length = |text: &str| {
        let line = text.trim_end_matches(|c: char| !c.is_alphanumeric());
        line.chars().count()
    };
    let title = |place: &Place| texts[place.row][place.title.clone()].join(" ");
    let places: Vec<(&Place, String)> = lists.iter().flatten().map(|p| (p, title(p))).collect();
    let longest = places.iter().map(|(_, title)| length(title)).max()?;
    let small = |title: &str| {
        let words = title.trim_start_matches(|c: char| !c.is_alphanumeric());
        words.starts_with(char::is_lowercase) && !marked(words)
    };
    // The number stands beside the first line of a title, where the lines below it go on.
    let first = places.windows(2).any(|pair| {
        let [(a, above), (b, below)] = pair else {
            return false;
        };
        a.number.is_some() && b.number.is_none() && (small(below) || breaks_off(above, 2))
    });
    let value = |(place, _): &(&Place, String)| paged(texts[place.row][place.number?])?.1;
    // The title and the number of a place. The edge of a column can run through the words before a
    // number, which then stands between those of the entries around it.
    let own = |at: usize| -> (String, Option<&str>) {
        let (place, title) = &places[at];
        let last = place.number.map(|i| texts[place.row][i]);
        if place.head || last.is_some_and(|last| paged(last).is_some()) {
            return (title.clone(), last);
        }
        let field = last.unwrap_or(texts[place.row][place.title.end - 1]);
        let page = field.rsplit(' ').next().unwrap_or(field);
        let found = paged(page).and_then(|(_, n)| n).is_some_and(|n| {
            let before = places[..at].iter().rev().take(LOOKS).find_map(value);
            let after = places[at + 1..].iter().take(LOOKS).find_map(value);
            before.max(after).is_some()
                && before.is_none_or(|v| v <= n)
                && after.is_none_or(|v| n <= v)
        });
        let line = [title.as_str(), last.unwrap_or("")].join(" ");
        match line.trim_end().strip_suffix(page).map(str::trim_end) {
            Some(words) if found && letters(words) => (words.to_owned(), Some(page)),
            _ => (title.clone(), last),
        }
    };
    let owned: Vec<(String, Option<&str>)> = (0..places.len()).map(own).collect();
    let mut out: Vec<(String, Option<&str>)> = Vec::new();
    // The last line, if the next one can belong to its title.
    let mut open: Option<&str> = None;
    for ((place, _), (title, number)) in places.iter().zip(&owned) {
        let number = *number;
        let next = title.split_whitespace().next().unwrap_or("");
        let on = open.is_some_and(|line| {
            // The next word had no room behind it.
            let full = !first && length(line) + 1 + length(next) > longest;
            small(title) || breaks_off(line, if first { 2 } else { 3 }) || full
        });
        match out
            .last_mut()
            .filter(|(_, page)| on && (page.is_none() || number.is_none()))
        {
            Some((before, page)) => {
                before.push(' ');
                before.push_str(title);
                *page = page.or(number);
            }
            None => out.push((title.clone(), number)),
        }
        open = (!place.head && number.is_some() == first).then_some(title);
    }
    let line = |(title, page): (String, Option<&str>)| match page {
        // Leaders can stand in the field of the title.
        Some(page) => brief(&format!("{title} {page}"))
            .filter(|line| written(line))
            .unwrap_or_else(|| format!("{title}\t{page}")),
        None => title,
    };
    Some(out.into_iter().map(line).collect())
}

/// A printed line of a title.
#[derive(Clone, Copy)]
struct Line {
    x0: f32,
    x1: f32,
    em: f32,
    /// Whether its first and its last letters are bold.
    bold: [bool; 2],
}

impl Line {
    fn of(pieces: &[&Piece]) -> Self {
        let bits = || pieces.iter().flat_map(|p| &p.bits);
        let bold = |b: &Bit| b.span.font_weight.is_bold();
        Self {
            x0: pieces.iter().map(|p| p.x0).fold(f32::MAX, f32::min),
            x1: pieces.iter().map(|p| p.x1).fold(f32::MIN, f32::max),
            em: pieces.iter().map(|p| p.em).fold(0., f32::max),
            bold: [bits().next(), bits().last()].map(|b| b.is_some_and(bold)),
        }
    }
}

/// The lines of the title in some fields: the number of the section stands beside the first one.
pub(super) fn lines<'r, 'a>(cells: &'r [Cell<'a>]) -> Vec<Vec<&'r Piece<'a>>> {
    let mut out: Vec<Vec<&Piece>> = Vec::new();
    for (i, piece) in cells.iter().flat_map(|c| c.lines.iter().enumerate()) {
        match out.first_mut() {
            Some(first) if i == 0 && (first[0].y - piece.y).abs() < 0.4 * piece.em => {
                first.push(piece);
            }
            _ => out.push(vec![piece]),
        }
    }
    out
}

/// Whether a word is the number of a section, or begins with one: "2.", "2)", "2.1", "２.適用".
fn counted(word: &str) -> bool {
    let rest = word.trim_start_matches(char::is_numeric);
    let mut signs = rest.chars();
    rest.len() < word.len()
        && signs.next().is_some_and(|c| ".．、)）".contains(c))
        && !signs.as_str().contains(['/', '-', '–'])
}

/// Whether a text begins with the letter or the small Roman number of an entry, "a) The Mill" or
/// "iv. The Oven": that is no small first letter of a line that goes on.
fn marked(text: &str) -> bool {
    let word = text.split_whitespace().next().unwrap_or("");
    let mark = word.trim_start_matches('(').strip_suffix([')', '.']);
    mark.is_some_and(|mark| {
        let mut signs = mark.chars();
        let letter = signs.next().is_some_and(char::is_alphabetic) && signs.next().is_none();
        letter || !mark.is_empty() && mark.chars().all(|c| "ivxl".contains(c))
    })
}

/// Whether a line ends within its title: in a comma, a dash or a word of a few small letters.
fn breaks_off(line: &str, letters: usize) -> bool {
    let line = line.trim_end_matches(|c: char| c.is_whitespace() || c == '*');
    let last = line.split_whitespace().next_back().unwrap_or("");
    let small = last.chars().count() <= letters && last.chars().all(char::is_lowercase);
    line.ends_with([',', '-', '–', '—', '&']) || small && line.split_whitespace().nth(2).is_some()
}

fn said(words: &[&Piece]) -> String {
    let words: Vec<String> = words.iter().map(|piece| piece.text()).collect();
    words.join(" ")
}

/// A printed line in a column of contents, and the number of a page beside it.
struct Printed<'r, 'a> {
    row: usize,
    head: bool,
    /// Whether it stands in one field with the line before it.
    with: bool,
    words: Vec<&'r Piece<'a>>,
    number: Option<&'r Piece<'a>>,
}

/// Whether a line goes on with the title of the line above it.
#[derive(PartialEq)]
enum Tie {
    /// It begins an entry of its own.
    Apart,
    /// Only its place speaks for it.
    Loose,
    Whole,
}

/// The printed lines of a column of contents, and the measures that tell which of them are one title.
struct Listing<'r, 'a> {
    lines: Vec<Printed<'r, 'a>>,
    /// The right edge of the titles.
    edge: f32,
    /// The lines of a title stand closer than this: two entries, the first of which is whole, do not.
    apart: f32,
    /// The same for a line below the number of its title, where the titles of the list go on there.
    below: f32,
}

impl<'r, 'a> Listing<'r, 'a> {
    /// The number stands beside one line of its title. `own` are the rows that show how wide the
    /// titles are.
    fn new(list: &[Place], rows: &'r [Row<'a>], own: &Range<usize>) -> Self {
        let mut all: Vec<Printed> = Vec::with_capacity(list.len());
        for place in list {
            let cells = &rows[place.row].cells;
            let number = place.number.map(|i| &cells[i].lines[0]);
            let lines = lines(&cells[place.title.clone()]);
            let away = |line: &[&Piece]| number.map_or(0., |n| (line[0].y - n.y).abs());
            let near = |&a: &usize, &b: &usize| away(&lines[a]).total_cmp(&away(&lines[b]));
            let beside = (0..lines.len()).min_by(near);
            for (i, words) in lines.into_iter().enumerate() {
                all.push(Printed {
                    row: place.row,
                    head: place.head,
                    with: i > 0,
                    words,
                    number: number.filter(|_| Some(i) == beside),
                });
            }
        }
        let known = all.iter().filter(|l| !l.head && own.contains(&l.row));
        let ends = known.map(|l| Line::of(&l.words).x1);
        let mut out = Self {
            edge: ends.fold(f32::MIN, f32::max),
            lines: all,
            apart: 0.,
            below: 0.,
        };
        out.apart = out.least(|i| out.numbered(i - 1));
        // Two lines with a small letter below a number show it.
        let shows = |&i: &usize| out.numbered(i - 1) && !out.numbered(i) && out.small(i);
        // So do all of the lines there together, if they stand closer than two entries do and none of them
        // begins with a word that had room above it: the names of authors stand below any title.
        let next = |&i: &usize| out.numbered(i - 1) && !out.numbered(i);
        let apart = out.least(|i| out.numbered(i - 1) && out.numbered(i));
        let mut more = (1..out.lines.len()).filter(next).peekable();
        if (1..out.lines.len()).filter(shows).nth(1).is_some()
            || more.peek().is_some() && more.all(|i| out.step(i) < apart && out.full(i))
        {
            out.below = out.least(|i| out.numbered(i));
        }
        out
    }

    /// Whether the first word of a line had no room before the edge of the titles above it.
    fn full(&self, i: usize) -> bool {
        let (a, b) = (Line::of(&self.lines[i - 1].words), &self.lines[i].words);
        let text = b[0].text();
        let word = text.split_whitespace().next().unwrap_or("");
        let em = a.em.max(b[0].em);
        a.x1 + (0.3 + 0.5 * word.chars().count() as f32) * em > self.edge
    }

    fn numbered(&self, i: usize) -> bool {
        self.lines[i].number.is_some()
    }

    /// Whether a line begins with a small letter, or with words in brackets that are no number.
    fn small(&self, i: usize) -> bool {
        let text = self.lines[i].words[0].text();
        let word = text.split_whitespace().next().unwrap_or("");
        word.starts_with(char::is_lowercase) && !marked(word)
            || word.starts_with('(') && !word.contains(')')
    }

    /// How far a line stands below the one before it.
    fn step(&self, i: usize) -> f32 {
        self.lines[i - 1].words[0].y - self.lines[i].words[0].y
    }

    /// Less than any step to one of these lines, or nothing if there is none.
    fn least(&self, of: impl Fn(usize) -> bool) -> f32 {
        let steps = (1..self.lines.len())
            .filter(|&i| of(i))
            .map(|i| self.step(i));
        let least = steps.filter(|&step| step > 0.).fold(f32::MAX, f32::min);
        if least < f32::MAX { 0.9 * least } else { 0. }
    }

    /// Whether the line `at` goes on with the title that begins with the line `from`. `number` tells
    /// whether that has its number.
    fn tie(&self, from: usize, at: usize, number: bool) -> Tie {
        let Some(line) = self.lines.get(at) else {
            return Tie::Apart;
        };
        let above = &self.lines[at - 1];
        let before = &self.lines[from.max(at.saturating_sub(LINES))..at];
        let title: Vec<String> = before.iter().map(|l| said(&l.words)).collect();
        let title = title.join(" ");
        if above.head || line.head || name(&title) {
            return Tie::Apart;
        }
        let (a, b) = (Line::of(&above.words), Line::of(&line.words));
        let first = line.words[0].text();
        let word = first.split_whitespace().next().unwrap_or("");
        let alike = a.bold[1] == b.bold[0];
        let open = breaks_off(&title, if number { 2 } else { 3 });
        // The lines of a field belong together, but the title of a part can stand above the first
        // entry or below the last one.
        if line.with {
            let part = match number {
                true => first.trim_end().ends_with(':'),
                false => !alike || counted(word) && !open,
            };
            return if part { Tie::Apart } else { Tie::Whole };
        }
        let (em, drop) = (a.em.max(b.em), self.step(at));
        let full = self.full(at);
        let sure = self.small(at) || open || number && drop < self.below;
        // A line that stands closer to the one above it is no beginning of a title.
        let begins = before.len() == 1 && at > 1 && drop >= 1.1 * self.step(at - 1);
        let near = drop < self.apart;
        let room = if number {
            full && near
        } else {
            (full || near) && !begins
        };
        // The first line of a paragraph can begin further right than the others.
        let indent = if before.len() == 1 && (sure || full) {
            4.
        } else {
            0.5
        };
        let fits = before.len() < LINES
            && !(number && line.number.is_some())
            && (0.45 * em..2.2 * em).contains(&drop)
            && (a.em - b.em).abs() < 0.08 * em
            && alike
            && (a.x0 - indent * em..a.x1).contains(&b.x0)
            && !word.starts_with(|c: char| c.is_numeric() || !c.is_alphanumeric() && c != '(');
        match fits && (sure || room) {
            true if sure || number => Tie::Whole,
            true => Tie::Loose,
            false => Tie::Apart,
        }
    }

    /// Whether an entry begins with each of the lines.
    fn begins(&self) -> Vec<bool> {
        let mut begins = vec![true; self.lines.len()];
        // The first line of the title at hand, whether it has its number, and its lines that only
        // their place ties to it.
        let (mut from, mut number, mut loose) = (0, false, Vec::new());
        for at in 1..=self.lines.len() {
            number |= self.numbered(at - 1);
            let tie = self.tie(from, at, number);
            if tie != Tie::Apart {
                begins[at] = false;
                loose.extend((tie == Tie::Loose).then_some(at));
                continue;
            }
            // Lines lead to the number of their title. Some titles without a number are no single one.
            if !number {
                loose.iter().for_each(|&i: &usize| begins[i] = true);
            }
            loose.clear();
            (from, number) = (at, false);
        }
        begins
    }

    /// The entries. A title that is too long for one line goes on below it.
    fn entries(self) -> Vec<Entry<'r, 'a>> {
        let begins = self.begins();
        let mut out: Vec<Entry> = Vec::with_capacity(begins.len());
        for (line, begins) in self.lines.into_iter().zip(begins) {
            let rows = (line.row, line.row);
            let entry = |words, number| Entry {
                title: vec![words],
                number,
                more: Vec::new(),
                rows,
            };
            let name = || line.head && name(&said(&line.words));
            // The name of the contents stands by itself, also beside the word for a page.
            if let Some(word) = line.number.filter(|_| name()) {
                out.extend([line.words, vec![word]].map(|words| entry(words, None)));
            } else if let Some(before) = out.last_mut().filter(|_| !begins) {
                before.title.push(line.words);
                before.number = before.number.or(line.number);
                before.rows.1 = line.row;
            } else {
                out.push(entry(line.words, line.number));
            }
        }
        out
    }
}

/// Whether a text is a word for a page, as it stands above the numbers.
fn word(text: &str) -> bool {
    PAGES.contains(clean_key(text).as_str())
}

/// Whether a page names contents.
pub(super) fn named(view: &str) -> bool {
    view.lines().any(name)
}

/// Whether a line of a page names contents, or a list of its figures and tables.
pub fn name(line: &str) -> bool {
    let line = line.trim_matches(|c: char| "#*_|".contains(c) || c.is_whitespace());
    if line.len() > 120 {
        return false;
    }
    // "Contents (continued)", "Contents – Part 2", "Contents: 12"
    let end = line.find([':', '(', '–', '—', '|']).or(line.find(" - "));
    let line = line[..end.unwrap_or(line.len())].trim_end();
    if NAMES.contains(clean_key(line).as_str()) {
        return true;
    }
    // The word for a page, the number of this one at the top of it, or a year.
    let beside = |(name, page): (&str, &str)| {
        NAMES.contains(clean_key(name).as_str()) && (word(page) || number(page.trim()).is_some())
    };
    let (first, last) = (line.split_once(' '), line.rsplit_once(' '));
    last.is_some_and(beside) || first.is_some_and(|(page, name)| beside((name, page)))
}

fn words(text: &'static str) -> HashSet<&'static str> {
    text.split_whitespace().collect()
}

/// The names of contents without their blanks and signs.
static NAMES: LazyLock<HashSet<&str>> = LazyLock::new(|| {
    words(
        "contents tableofcontents tableofcontent listofcontents contentspage content
        listoffigures listoftables listofillustrations listoffiguresandtables listoftablesandfigures
        listofappendices listofannexes insidethisissue inthisissue
        inhalt inhaltsverzeichnis inhaltsübersicht inhaltsangabe abbildungsverzeichnis
        tabellenverzeichnis stichwortverzeichnis indieserausgabe
        sommaire tabledesmatières matières listedesfigures listedestableaux listedesillustrations
        tabledesfigures tabledestableaux tabledesillustrations danscenuméro
        índice índicegeneral índicedecontenidos contenido contenidos tabladecontenido
        tabladecontenidos sumario índicedefiguras índicedetablas índicedecuadros listadefiguras
        listadetablas enestenúmero
        índicegeral sumário conteúdo listadetabelas listadequadros listadeilustrações
        índicedetabelas índicedequadros nestaedição
        indice sommario indicegenerale elencodellefigure elencodelletabelle indicedellefigure
        indicedelletabelle inquestonumero
        inhoud inhoudsopgave inhoudstafel inhoudsopgawe lijstvanfiguren lijstvantabellen
        indhold indholdsfortegnelse innhold innholdsfortegnelse figurliste tabelliste
        innehåll innehållsförteckning figurförteckning tabellförteckning
        sisällys sisältö sisällysluettelo kuvaluettelo taulukkoluettelo efnisyfirlit
        sisukord saturs saturarādītājs turinys
        spistreści treść spisrysunków spistabel spisilustracji
        obsah seznamobrázků seznamtabulek zoznamobrázkov zoznamtabuliek
        tartalom tartalomjegyzék ábrajegyzék táblázatjegyzék cuprins conținut
        sadržaj kazalo vsebina popisslika popistablica kazaloslik kazalotabel
        садржај содржина съдържание содержание оглавление змест зміст
        списокрисунков списоктаблиц списокиллюстраций списокрисунків перелікрисунків
        περιεχόμενα πίνακαςπεριεχομένων κατάλογοςπινάκων κατάλογοςσχημάτων
        içindekiler şekillerlistesi tablolarlistesi mündəricat
        daftarisi daftargambar daftartabel isikandungan kandungan mụclục danhmụchình danhmụcbảng
        índex sumari tauladecontinguts aurkibidea cynnwys clár përmbajtja werrej yaliyomo enhavo
        สารบัญ 目录 目錄 目次 图目录 圖目錄 表目录 表目錄 图表目录 圖表目錄 插图目录 插圖目錄
        図目次 表目次 図表目次 もくじ 목차 차례 표목차 그림목차
        תוכןהעניינים תוכןעניינים المحتويات فهرس فهرسالمحتويات جدولالمحتويات فهرست فهرستمطالب",
    )
});

/// Words for a page, as they stand above its numbers or before them.
static PAGES: LazyLock<HashSet<&str>> = LazyLock::new(|| {
    words(
        "page pages pageno pagenumber pg p pp seite seiten s pag pág página páginas pagina pagine
        blz bladzijde side sida sidan sivu sivut lk lpp psl puslapis strona str strana stránka stran
        oldal bls síða стр страница стор сторінка с страна σελ σελίδα sayfa halaman hal trang
        頁 页 頁次 頁數 頁数 页码 頁碼 ページ 쪽 페이지 면 หน้า",
    )
});

#[cfg(test)]
mod tests {
    use super::{Page, Row, TextSpan, ahead, name, paged, paint, table};
    use paint::tests::run;

    #[test]
    fn contents_have_a_name() {
        for line in [
            "# Contents",
            "**TABLE OF CONTENTS**",
            "C O N T E N T S",
            "Contents (continued)",
            "Table of Contents - Continued",
            "| Inhaltsverzeichnis |  | Seite |",
            "Inhalt Seite",
            "Inhalt 2015",
            "iv CONTENTS",
            "Table des matières",
            "СОДЕРЖАНИЕ",
            "目 次",
        ] {
            assert!(name(line), "{line}");
        }
        for line in [
            "Contents insurance",
            "The contents of this box",
            "Contents 12 cups",
            "Price list",
            "",
            "Page",
        ] {
            assert!(!name(line), "{line}");
        }
    }

    /// The lines of a table below the name of contents.
    fn written_out(rows: &[&[&str]]) -> Vec<String> {
        let rows: Vec<Vec<String>> = (rows.iter())
            .map(|row| row.iter().map(|&field| field.to_owned()).collect())
            .collect();
        table(&rows, &Page::new("Contents", &|| 40, &[])).unwrap()
    }

    #[test]
    fn a_number_can_stand_in_the_field_of_a_title() {
        let lines = written_out(&[
            &["The Mill by the River", "", "3"],
            &["The Flood", "of 1348 9", ""],
            &["Repairs in the Winter", "", "9"],
            &["The Second Wheel 12", "", ""],
            &["The Oven", "", "21"],
            &["The Barn", "", "23"],
        ]);
        let want = [
            "The Mill by the River\t3",
            "The Flood of 1348\t9",
            "Repairs in the Winter\t9",
            "The Second Wheel\t12",
            "The Oven\t21",
            "The Barn\t23",
        ];
        assert_eq!(lines, want);
    }

    #[test]
    fn leaders_can_stand_in_the_field_of_a_title() {
        let lines = written_out(&[
            &["I/2 : The Mill by the River ........", "3"],
            &["I/3 : **The Flood ...........**", "**9**"],
            &["II/1 : Repairs in the Winter .......", "12"],
        ]);
        let want = [
            "I/2 : The Mill by the River\t3",
            "I/3 : **The Flood**\t**9**",
            "II/1 : Repairs in the Winter\t12",
        ];
        assert_eq!(lines, want);
    }

    #[test]
    fn the_letter_of_an_entry_begins_no_line_that_goes_on() {
        let lines = written_out(&[
            &["1. The Mill by the River", "12"],
            &["a) The flood of", ""],
            &["the winter", "12"],
            &["b) The repairs", "13"],
            &["(c) The oven, the barn", ""],
            &["and the bridge", "16"],
            &["iv. The second wheel", "18"],
        ]);
        let want = [
            "1. The Mill by the River\t12",
            "a) The flood of the winter\t12",
            "b) The repairs\t13",
            "(c) The oven, the barn and the bridge\t16",
            "iv. The second wheel\t18",
        ];
        assert_eq!(lines, want);
    }

    /// The rows of a page with labels that are painted before their titles, and a part without a page.
    fn labelled(labels: [&str; 5], numbers: [&str; 5]) -> Vec<String> {
        let titles = ["The Mill by the River", "Flour and Water", "The Flood"];
        let titles = [&titles[..], &["The Second Wheel", "The Oven"]].concat();
        let line = |i: usize| 700. - 16. * i as f32;
        let mut spans: Vec<TextSpan> = vec![run("Contents", 72., 730., 8., 0)];
        for (i, label) in labels.into_iter().enumerate() {
            spans.push(run(label, 72., line(i), 5., spans.len()));
        }
        spans.push(run("Part II", 72., line(5), 5., spans.len()));
        for (i, (title, number)) in titles.into_iter().zip(numbers).enumerate() {
            spans.push(run(title, 140., line(i), 5., spans.len()));
            spans.push(run(number, 420., line(i), 5., spans.len()));
        }
        let groups = paint::groups(paint::pieces(&spans).unwrap());
        let groups = ahead(groups, &Page::new("Contents", &|| 40, &[]));
        let text = |row: &Row| {
            let fields: Vec<String> = row.cells.iter().map(paint::cell_text).collect();
            fields.join(" | ")
        };
        groups.iter().flat_map(|g| &g.rows).map(text).collect()
    }

    #[test]
    fn labels_painted_apart_stand_in_front_of_their_titles() {
        let pages = ["3", "5", "9", "12", "17"];
        let want = [
            "Contents",
            "Part II",
            "ITEM 1. | The Mill by the River | 3",
            "ITEM 1A. | Flour and Water | 5",
            "ITEM 2. | The Flood | 9",
            "ITEM 3. | The Second Wheel | 12",
            "ITEM 4. | The Oven | 17",
        ];
        let items = ["ITEM 1.", "ITEM 1A.", "ITEM 2.", "ITEM 3.", "ITEM 4."];
        assert_eq!(labelled(items, pages), want);
        let leaders = pages.map(|page| format!(".......... {page}"));
        let found = labelled(items, leaders.each_ref().map(String::as_str));
        assert_eq!(found[2], "ITEM 1. | The Mill by the River | .......... 3");
        // Amounts are no pages, and names are no labels.
        let amounts = labelled(items, ["3.50", "1,204", "7.10", "8.25", "9.00"]);
        assert!(amounts.contains(&"The Flood | 7.10".to_owned()));
        let names = labelled(["Anna", "Peter", "Paul", "Eva", "Hans"], pages);
        assert!(names.contains(&"The Flood | 9".to_owned()));
    }

    #[test]
    fn a_page_can_have_a_word_before_its_number() {
        assert_eq!(paged("S. 12"), Some(("", Some(12))));
        assert_eq!(paged("page 7"), Some(("", Some(7))));
        assert_eq!(paged("34–37"), Some(("", Some(34))));
        assert_eq!(paged("A-3"), Some(("A", Some(3))));
        assert_eq!(paged("xii"), Some(("", None)));
        for text in ["12 %", "1,204", "3.50", "12 May", "Peter 12", "-", ""] {
            assert_eq!(paged(text), None, "{text}");
        }
    }
}
