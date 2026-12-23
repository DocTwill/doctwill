//! Columns of running text, found by the white between them.
//!
//! A page can paint its columns row by row, so that one run goes over a gutter.
//! The first view then reads across the columns, and it holds every word and no
//! sentence. Here the white between two words is followed from line to line, also
//! inside a run, by the places of the letters. The text beside it goes down a
//! column if its lines are full: they break where the next word has no room. That
//! holds for a text in any script, and not for the rows of a table.

use super::{
    compose::{self, Body, Part},
    contents, links, merged,
    paint::{self, Bit, Piece},
    quietly,
    side_by_side::{self, letters},
};
use crate::{
    pdf_evidence::right_to_left,
    pdf_signs::{self, marker, readable},
};
use doctwill_core::Merge;
use doctwill_pdf::{
    PdfDocument,
    geometry::Rect,
    layout::TextSpan,
    structure::{Table, TableCell, TableRow, TableShape},
};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    rc::Rc,
};

/// The least width of a gutter, in the size of the text. Less is the space of a word.
const NARROW: f32 = 0.35;
/// White that is more than the space of a word, in the size of the text and in the spaces of its line and beside it.
const WIDE: f32 = 0.55;
const SPACES: f32 = 1.6;
/// The lines on both sides of a gutter that show it.
const ROWS: usize = 5;
/// The lines whose white has a place in common. A scan that leans by one degree moves a gutter by half a letter there.
const STRAIGHT: usize = 24;
/// The most that a line stands below the one that it goes on, in the size of the text.
const NEXT: f32 = 2.4;
/// How often the page is parted again without the gutters that are none.
const ROUNDS: usize = 12;
/// The largest page of a newspaper has about a thousand lines and three hundred paragraphs.
const MAX_PIECES: usize = 20_000;
const MAX_LINES: usize = 2_000;
const MAX_BLOCKS: usize = 600;
/// White places followed at the same time or looked at in one run, and rows looked at beside a row.
const MAX_OPEN: usize = 64;
const NEAR: usize = 8;

/// The text of a page with its columns one after the other, and the tables in it that have merged cells. None if
/// the page has no columns, or if the view that was chosen follows them: `painted` is the reading that took the
/// place of the first view.
pub(super) fn recover(
    pdf: &PdfDocument,
    page: usize,
    all: &[TextSpan],
    (view, tags): (&str, bool),
    painted: Option<&[Part]>,
) -> Option<(String, Vec<TableShape>)> {
    if !open(all) {
        return None;
    }
    // A vertical line, as in the margin, is of no column. It comes last.
    let upright = all.iter().filter(|run| run.wmode != 0);
    // Neither is a line written from the right above or below the columns, as in a running head.
    let turned = turned(all)?;
    let level: Vec<TextSpan>;
    let spans = if upright.clone().next().is_none() && turned.is_empty() {
        all
    } else {
        let own = |run: &&TextSpan| run.wmode == 0 && !turned.iter().any(|line| line.holds(run));
        level = all.iter().filter(own).cloned().collect();
        &level
    };
    let pieces: Vec<Piece> = (paint::pieces(spans)?.into_iter())
        .flat_map(Piece::freed)
        .collect();
    if pieces.len() > MAX_PIECES {
        return None;
    }
    let rows = rows(&pieces, lean(&pieces));
    let white = gutters(&rows);
    if white.is_empty() {
        return None;
    }
    let read = painted.map(compose::text_of);
    // The addresses of links are no letters of the page.
    let (first, _) = links::apart(view);
    let (read, known) = links::apart(read.as_deref().unwrap_or(view));
    let old = Read::new(&read);
    let find = |tables: &mut Vec<Table>| {
        let columns = Columns::find(&pieces, (&rows, white.clone()), &old, tables)?;
        let joins = columns.joins();
        let followed = joins.iter().filter(|join| old.holds(join)).count();
        // Else there is nothing to win. And tags tell more of a page than its white does, unless they tear the lines
        // of text on both sides of it.
        let good = 20 * followed < 19 * joins.len() && (!tags || columns.texts());
        good.then_some((columns, joins))
    };
    let (mut columns, mut joins) = find(&mut Vec::new())?;
    let mut tables = match painted {
        Some(parts) => parts.iter().filter_map(table).collect(),
        None => {
            let mut tables = quietly(|| pdf.page_tables(page, spans)).ok()?;
            let more = shown(view, (&pieces, &rows), &tables);
            tables.extend(more);
            tables
        }
    };
    if !tables.is_empty() {
        // The tags of a table tell its cells.
        if tags {
            return None;
        }
        (columns, joins) = find(&mut tables)?;
    }
    if !turned.is_empty() {
        let ends = |g: &Gutter| g.ends(&rows, false);
        let beside = |line: &Turned| {
            let level = |(top, low): (f32, f32)| {
                line.y < top + 0.5 * line.em && line.y > low - 0.5 * line.em
            };
            columns.gutters.iter().map(ends).any(level)
        };
        if turned.iter().any(beside) {
            return None;
        }
    }
    let (parts, across) = columns.parts(&pieces);
    let grade = |columns: &Columns, read: &Read| {
        let placed = columns.placed(read);
        Grade {
            joins: joins.iter().filter(|join| read.holds(join)).count(),
            torn: parts.iter().filter(|part| !read.holds(part)).count(),
            crossed: across.iter().filter(|pair| read.holds(pair)).count(),
            jumps: columns.jumps(&placed),
            raised: Columns::raised(&placed),
        }
    };
    // The page is composed again only if its lines are better in this order.
    let plan = |columns: &Columns| {
        let order = columns.order()?;
        let was = grade(columns, &old);
        let keys = order.iter().map(|&i| columns.lines[i].key.as_str());
        let new = grade(columns, &Read::new(&keys.collect::<String>()));
        let good = new.better(&was, joins.len());
        good.then_some((order, was))
    };
    // The words that are written from the right stay whole.
    let from_right = |text: &str| {
        let words = text
            .split(|c| !right_to_left(c))
            .filter(|word| !word.is_empty());
        let mut words: Vec<String> = words.map(str::to_owned).collect();
        words.sort_unstable();
        words
    };
    let right = from_right(&read);
    // The letters and signs of the text must be the ones of one of the readings. These can have lost some of the page.
    let views = [first, read].map(|view| letters(&view));
    let whole = |text: &str| {
        let held = letters(&links::apart(text).0);
        views.iter().any(|view| {
            let count = |c: &char| view.get(c).copied().unwrap_or(0);
            let kept =
                |(c, n): (&char, &usize)| *n == count(c) || !c.is_alphanumeric() && *n > count(c);
            held.iter().all(kept) && view.keys().all(|c| held.contains_key(c))
        })
    };
    let composed = |columns: &Columns, (order, was): &(Vec<usize>, Grade), tags: bool| {
        let mut runs = columns.runs(&pieces, order);
        for line in &turned {
            let low = |run: &TextSpan| run.bbox.y < line.y - 0.5 * line.em;
            let at = runs.iter().position(low).unwrap_or(runs.len());
            runs.splice(at..at, all.iter().filter(|run| line.holds(run)).cloned());
        }
        runs.extend(upright.clone().cloned());
        let tables = (tables.as_slice(), tags);
        let text = quietly(|| pdf.ordered_markdown(page, &Default::default(), runs, tables))
            .ok()?
            .ok()?;
        let mut text = links::joined(&text).unwrap_or(text);
        crate::pdf_numbers::restore(spans, &mut text);
        // The conversion takes one or two signs on a line of their own for an ornament.
        if !whole(&text) {
            text = pdf_signs::restore(spans, &text).unwrap_or(text);
        }
        let text = crate::pdf_spaces::restore(pdf, page, spans, &text).unwrap_or(text);
        let (now, links) = links::apart(&text);
        let new = grade(columns, &Read::new(&now));
        let good = whole(&text) && lead(&known, &links) && new.better(was, joins.len());
        (good && from_right(&now) == right).then_some((text, new.joins))
    };
    // The tags of the page can put the lines into another order again. That stays unless it tears them.
    let tagged = spans.iter().any(|run| run.mcid.is_some());
    let compose = |columns: &Columns, found: &(Vec<usize>, Grade)| {
        let by_tags = composed(columns, found, true);
        let held = by_tags.as_ref().map_or(0, |text| text.1);
        let own = (tagged && 20 * held < 19 * joins.len() && columns.texts())
            .then(|| composed(columns, found, false))
            .flatten();
        let text = own.filter(|text| text.1 > held).or(by_tags);
        text.map(|text| text.0)
    };
    let mut found = plan(&columns);
    // Rows that do not fit into the order of the page are none of a table.
    if columns.cells.contains(&true)
        && !found
            .as_ref()
            .is_some_and(|(order, _)| !columns.raises(order))
    {
        columns.cells.fill(false);
        found = plan(&columns);
    }
    let mut text = found.as_ref().and_then(|found| compose(&columns, found));
    // Or white across the page parts the columns above it from others below it.
    if text.is_none() {
        columns.apart = true;
        let other =
            plan(&columns).filter(|(order, _)| !found.is_some_and(|found| found.0 == *order));
        text = other.and_then(|found| compose(&columns, &found));
    }
    let shapes = painted.unwrap_or_default().iter().filter_map(shape);
    Some((text?, shapes.collect()))
}

/// A line with letters that are written from the right.
struct Turned {
    y: f32,
    em: f32,
}

impl Turned {
    fn holds(&self, run: &TextSpan) -> bool {
        run.wmode == 0 && (run.bbox.y - self.y).abs() <= 0.3 * self.em
    }
}

/// The lines with letters that are written from the right. None if there are more than a few: such a page has its
/// columns from the right as well.
fn turned(runs: &[TextSpan]) -> Option<Vec<Turned>> {
    let mut lines: Vec<Turned> = Vec::new();
    let from_right = |run: &&TextSpan| {
        run.wmode == 0 && !run.text.is_ascii() && run.text.chars().any(right_to_left)
    };
    for run in runs.iter().filter(from_right) {
        if !lines.iter().any(|line| line.holds(run)) {
            if lines.len() == NEAR {
                return None;
            }
            let em = run.font_size.abs().clamp(1.0, 200.0);
            lines.push(Turned { y: run.bbox.y, em });
        }
    }
    Some(lines)
}

/// Whether all addresses of a reading stand in another one. An address can have lost its last sign.
fn lead(old: &HashSet<&str>, new: &HashSet<&str>) -> bool {
    old.iter().all(|old| {
        let ends = |new: &&str| {
            (new.strip_prefix(old)).is_some_and(|rest| !rest.contains(char::is_alphanumeric))
        };
        new.contains(old) || new.iter().any(ends)
    })
}

/// The table of a page as it was painted.
fn table(part: &Part) -> Option<Table> {
    match &part.body {
        Body::Table(rows, _) => Some(grid(part.rect, rows)),
        _ => None,
    }
}

fn grid(rect: Rect, rows: &[Vec<String>]) -> Table {
    let mut table = Table::new();
    table.bbox = Some(rect);
    for fields in rows {
        let mut row = TableRow::new(false);
        for field in fields {
            row.add_cell(TableCell::new(field.clone(), false));
        }
        table.add_row(row);
    }
    table
}

/// The tables of a view that are not `known`: other steps write some of them. Each stands where the page has the
/// letters of its rows.
fn shown(view: &str, (pieces, rows): (&[Piece], &[Row]), known: &[Table]) -> Vec<Table> {
    let bar = |line: &&str| line.trim_start().starts_with('|');
    let lines: Vec<&str> = view.lines().collect();
    let tables = lines.chunk_by(|a, b| bar(a) == bar(b));
    let tables = tables.filter(|table| table.len() > 3 && bar(&table[0]));
    let tables: Vec<Vec<Vec<String>>> = tables.map(|t| merged::fields(&t.join("\n"))).collect();
    let letters = |row: &Vec<String>| side_by_side::key(&row.concat());
    let mut places: HashMap<String, Vec<Rect>> = tables
        .iter()
        .flatten()
        .map(|row| (letters(row), Vec::new()))
        .collect();
    places.remove("");
    if places.is_empty() {
        return Vec::new();
    }
    let long = places.keys().map(String::len).max().unwrap_or(0);
    for row in rows {
        let row: Vec<&Piece> = row.pieces.iter().map(|&i| &pieces[i]).collect();
        let keys: Vec<String> = row.iter().map(|p| side_by_side::key(&p.text())).collect();
        for from in 0..row.len() {
            let mut key = String::new();
            for to in from..row.len().min(from + MAX_OPEN) {
                key.push_str(&keys[to]);
                if key.len() > long {
                    break;
                }
                if let Some(places) = places.get_mut(&key) {
                    let (a, b) = (row[from], row[to]);
                    places.push(Rect::new(a.x0, a.y, b.x1 - a.x0, a.em));
                }
            }
        }
    }
    let near = |a: &Rect, b: &Rect, room: f32| {
        let level = a.x < b.right() && b.x < a.right();
        level && a.y < b.bottom() + room && b.y < a.bottom() + room
    };
    let mut out = Vec::new();
    for rows in tables {
        let keys: Vec<String> = rows
            .iter()
            .map(letters)
            .filter(|key| !key.is_empty())
            .collect();
        let places: Vec<&Vec<Rect>> = keys.iter().map(|key| &places[key]).collect();
        let sole: Vec<Rect> = (places.iter().filter(|p| p.len() == 1))
            .map(|p| p[0])
            .collect();
        let Some(mut rect) = sole.iter().copied().reduce(|a, b| a.union(&b)) else {
            continue;
        };
        // Its first row can stand above another table as well, and a row can be there more than once.
        for place in places.iter().filter(|p| p.len() > 1).copied().flatten() {
            if near(place, &rect, 3.0 * place.height) {
                rect = rect.union(place);
            }
        }
        let inside = |places: &&&Vec<Rect>| places.iter().any(|place| near(place, &rect, 0.0));
        let held = |table: &Table| table.bbox.is_some_and(|other| near(&rect, &other, 0.0));
        let found = 2 * places.iter().filter(inside).count() >= keys.len();
        if found && !known.iter().any(held) {
            out.push(grid(rect, &rows));
        }
    }
    out
}

/// The grid of such a table, if it has merged cells.
fn shape(part: &Part) -> Option<TableShape> {
    let Body::Table(rows, merges) = &part.body else {
        return None;
    };
    let merge = |m: &Merge| {
        Some([
            m.row.checked_sub(1)?,
            m.column.checked_sub(1)?,
            m.rowspan,
            m.colspan,
        ])
    };
    (!merges.is_empty()).then(|| TableShape {
        rows: rows.len(),
        columns: rows.first().map_or(0, Vec::len),
        header_rows: 0,
        merges: merges.iter().filter_map(merge).collect(),
    })
}

/// How well a reading follows the lines of a page.
struct Grade {
    /// Lines whose text goes on in the next one.
    joins: usize,
    /// Parts of a line that it tears, ends of parts that it joins over the white, and how often it goes from one
    /// side of a gutter to the other.
    torn: usize,
    crossed: usize,
    jumps: usize,
    /// Lines that it brings too late.
    raised: usize,
}

impl Grade {
    /// More of the lines go on, and next to nothing else is worse.
    fn better(&self, old: &Self, joins: usize) -> bool {
        let Some(won) = self.joins.checked_sub(old.joins) else {
            return false;
        };
        won > joins / 50
            && self.torn <= old.torn + won / 20
            && self.crossed <= old.crossed + won / 4
            && self.jumps <= old.jumps + won / 4
            && self.raised <= old.raised + won / 20
    }
}

/// Whether some lines of a page have white in the same place, as a gutter needs it. This asks only for the places
/// of the runs, and most pages end here.
fn open(spans: &[TextSpan]) -> bool {
    let mut parts: Vec<(f32, f32, f32, f32)> = Vec::with_capacity(spans.len());
    // From a word to the next one on its line.
    let step = |pair: &[TextSpan]| {
        let (a, b) = (&pair[0].bbox, &pair[1].bbox);
        let near = (b.x - a.right()).abs() <= pair[0].font_size.abs();
        if near {
            (b.x - a.x, b.y - a.y)
        } else {
            (0.0, 0.0)
        }
    };
    let lean = climb(spans.windows(2).map(step));
    for span in spans {
        let em = span.font_size.abs().clamp(1.0, 200.0);
        let y = span.bbox.y - lean * span.bbox.x;
        let right = span.bbox.x + span.bbox.width;
        let count = span.char_x_offsets.len();
        if count == 0 || count != span.char_widths.len() {
            parts.push((y, span.bbox.x, right, em));
            continue;
        }
        let mut part: Option<(f32, f32)> = None;
        for ((c, x), width) in span
            .text
            .chars()
            .zip(&span.char_x_offsets)
            .zip(&span.char_widths)
        {
            if c.is_whitespace() {
                continue;
            }
            part = match part {
                Some((from, to)) if x - to < 0.5 * em => Some((from, to.max(x + width))),
                last => {
                    parts.extend(last.map(|(from, to)| (y, from, to, em)));
                    Some((*x, x + width))
                }
            };
        }
        parts.extend(part.map(|(from, to)| (y, from, to, em)));
    }
    parts.sort_by(|a, b| b.0.total_cmp(&a.0));
    // Where white begins and where it ends.
    let mut ends: Vec<(f32, i32)> = Vec::new();
    // The row above, for the lines of two columns need not stand on the same baselines.
    let mut last: Option<(f32, f32, f32)> = None;
    for row in parts.chunk_by_mut(|a, b| a.0 - b.0 <= 0.3 * a.3.min(b.3)) {
        row.sort_by(|a, b| a.1.total_cmp(&b.1));
        let mut right = f32::MAX;
        for part in row.iter() {
            if part.1 - right >= 0.5 * part.3 {
                ends.extend([(right, 1), (part.1, -1)]);
            }
            right = if right == f32::MAX {
                part.2
            } else {
                right.max(part.2)
            };
        }
        let (y, left, _, em) = row[0];
        if let Some((_, from, to)) = last.filter(|last| last.0 - y <= 0.6 * em) {
            let (from, to) = if to < left { (to, left) } else { (right, from) };
            if to - from >= 0.5 * em {
                ends.extend([(from, 1), (to, -1)]);
            }
        }
        last = Some((y, left, right));
    }
    ends.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut lines = 0;
    ends.iter().any(|end| {
        lines += end.1;
        lines >= ROWS as i32
    })
}

/// The letters of a reading, and where each eight bytes of them stand.
struct Read {
    key: String,
    first: Vec<u32>,
    next: Vec<u32>,
}

impl Read {
    fn new(text: &str) -> Self {
        Self::of(side_by_side::key(text))
    }

    fn of(key: String) -> Self {
        let mut read = Self {
            first: vec![u32::MAX; (2 * key.len()).next_power_of_two()],
            next: Vec::with_capacity(key.len()),
            key,
        };
        for (at, bytes) in read.key.as_bytes().windows(8).enumerate() {
            let slot = Self::slot(bytes, read.first.len());
            read.next
                .push(std::mem::replace(&mut read.first[slot], at as u32));
        }
        read
    }

    fn slot(bytes: &[u8], count: usize) -> usize {
        let bytes = bytes.first_chunk::<8>().copied().unwrap_or_default();
        let mixed = u64::from_le_bytes(bytes).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        (mixed >> 32) as usize & (count - 1)
    }

    /// The places of some letters, the last one first. A page that repeats one letter has no place for a line.
    fn places<'r>(&'r self, letters: &'r str) -> impl Iterator<Item = usize> + 'r {
        let start = (letters.len() >= 8)
            .then(|| self.first[Self::slot(letters.as_bytes(), self.first.len())]);
        std::iter::successors(start, |&at| self.next.get(at as usize).copied())
            .take_while(|&at| at != u32::MAX)
            .take(MAX_OPEN)
            .map(|at| at as usize)
            .filter(move |&at| self.key.as_bytes()[at..].starts_with(letters.as_bytes()))
    }

    fn holds(&self, letters: &str) -> bool {
        if letters.len() < 8 {
            self.key.contains(letters)
        } else {
            self.places(letters).next().is_some()
        }
    }
}

/// A place without ink on a line, between two words or beside the text.
#[derive(Clone, Copy)]
struct White {
    from: f32,
    to: f32,
    /// More than a word space of its line.
    wide: bool,
    /// Wide enough for the first line of a gutter.
    open: bool,
}

/// How much the lines of a scan climb on their way to the right, from the ways to the right and up along them. A line
/// that climbs more than this is set aslant.
fn climb(ways: impl Iterator<Item = (f32, f32)>) -> f32 {
    let (along, up) = ways
        .filter(|(along, up)| up.abs() <= 0.05 * along)
        .fold((0.0, 0.0), |all, way| (all.0 + way.0, all.1 + way.1));
    if along > 0.0 { up / along } else { 0.0 }
}

fn lean(pieces: &[Piece]) -> f32 {
    let way = |piece: &Piece| {
        let add = |all: (f32, f32), way: (f32, f32)| (all.0 + way.0, all.1 + way.1);
        piece.steps().fold((0.0, 0.0), add)
    };
    climb(pieces.iter().map(way))
}

/// The white between the words of a piece.
type Gaps = Rc<[(f32, f32)]>;

/// Pieces on one baseline.
struct Row {
    /// Where the baseline would meet the left side of the page.
    y: f32,
    em: f32,
    pieces: Vec<usize>,
    gaps: Vec<Gaps>,
    white: Vec<White>,
    /// Where the ink of the row begins and ends.
    ink: (f32, f32),
}

/// White that goes down from line to line.
#[derive(Clone)]
struct Gutter {
    recent: VecDeque<(f32, f32)>,
    /// The rows with text on both sides, and the white of each.
    rows: Vec<(usize, f32, f32)>,
    wide: usize,
    /// The smallest text beside it.
    em: f32,
}

impl Gutter {
    fn window(&self) -> (f32, f32) {
        let all = (f32::MIN, f32::MAX);
        self.recent
            .iter()
            .fold(all, |w, r| (w.0.max(r.0), w.1.min(r.1)))
    }

    /// Goes on through the white of the next line, if the last ones and this one have enough of it in common: a
    /// gutter goes straight down. The lines of a scan can lean, so that only the last ones count.
    fn pass(&mut self, white: (f32, f32), least: f32) -> bool {
        self.recent.push_back(white);
        if self.recent.len() > STRAIGHT {
            self.recent.pop_front();
        }
        let window = self.window();
        window.1 - window.0 >= least
    }

    /// Its first and its last baseline. A few lines far above or below the others are none of its columns: the
    /// white in a running head is as wide as the page. But cells can stand far apart, as names do beside long texts.
    fn ends(&self, rows: &[Row], cells: bool) -> (f32, f32) {
        let lines: Vec<&Row> = self.rows.iter().map(|row| &rows[row.0]).collect();
        let most = if cells { 0 } else { ROWS - 1 };
        let few = lines.len().saturating_sub(ROWS).min(most);
        let apart = |n: &usize| lines[n - 1].y - lines[*n].y > NEXT * lines[*n].em;
        let first = (1..=few).rev().find(apart).unwrap_or(0);
        let last = (lines.len() - few..lines.len())
            .find(apart)
            .unwrap_or(lines.len());
        let at = |n: usize| lines.get(n).map_or(0.0, |row| row.y);
        (at(first), at(last.saturating_sub(1)))
    }

    /// How wide it is on most lines.
    fn width(&self) -> f32 {
        let mut widths: Vec<f32> = self.rows.iter().map(|row| row.2 - row.1).collect();
        let middle = widths.len() / 2;
        *widths.select_nth_unstable_by(middle, f32::total_cmp).1
    }

    /// Enough lines show it. Where the spaces of the lines are as wide, the lines on its right start one below
    /// the other, as the words behind spaces do not.
    fn proved(&self) -> bool {
        let lines = self.rows.len();
        let level = |pair: &&[(usize, f32, f32)]| (pair[0].2 - pair[1].2).abs() <= 0.5;
        lines >= ROWS
            && (2 * self.wide >= lines
                || lines >= 2 * ROWS && 2 * self.rows.windows(2).filter(level).count() >= lines)
    }
}

/// Whether pieces have about the same size, so that they can stand on one line.
fn alike(a: f32, b: f32) -> bool {
    a <= 1.5 * b && b <= 1.5 * a
}

/// The level pieces of a page by their baselines, from the top.
fn rows(pieces: &[Piece], lean: f32) -> Vec<Row> {
    let foot = |p: &Piece| p.y - lean * p.x0;
    let mut order: Vec<usize> = (0..pieces.len()).filter(|&i| pieces[i].level()).collect();
    order.sort_by(|&a, &b| foot(&pieces[b]).total_cmp(&foot(&pieces[a])));
    let mut rows: Vec<Row> = Vec::new();
    for i in order {
        let p = &pieces[i];
        let y = foot(p);
        let mut last = rows.iter_mut().rev().take(3);
        match last.find(|row| row.y - y <= 0.25 * row.em.min(p.em) && alike(row.em, p.em)) {
            Some(row) => {
                row.em = row.em.max(p.em);
                row.pieces.push(i);
            }
            None => rows.push(Row {
                y,
                em: p.em,
                pieces: vec![i],
                gaps: Vec::new(),
                white: Vec::new(),
                ink: (p.x0, p.x1),
            }),
        }
    }
    let gaps: Vec<Gaps> = pieces.iter().map(|p| p.gaps().into()).collect();
    for r in 0..rows.len() {
        rows[r]
            .pieces
            .sort_by(|&a, &b| pieces[a].x0.total_cmp(&pieces[b].x0));
        rows[r].gaps = rows[r].pieces.iter().map(|&i| gaps[i].clone()).collect();
        let mut seen = rows[r].pieces.clone();
        let own = seen.len();
        // The lines of two columns need not stand on the same baselines.
        let (y, reach) = (rows[r].y, 0.6 * rows[r].em);
        let above = (0..r).rev().take(NEAR);
        let near = above.take_while(|&n| rows[n].y - y <= reach);
        let below = (r + 1..rows.len()).take(NEAR);
        for n in near.chain(below.take_while(|&n| y - rows[n].y <= reach)) {
            let beside = |&&i: &&usize| {
                let p = &pieces[i];
                (seen[..own].iter()).all(|&o| p.x0 >= pieces[o].x1 || p.x1 <= pieces[o].x0)
            };
            let more: Vec<usize> = rows[n].pieces.iter().filter(beside).copied().collect();
            seen.extend(more);
        }
        let mut words: Vec<f32> = (seen[..own].iter())
            .flat_map(|&i| gaps[i].iter().map(|g| g.1 - g.0))
            .collect();
        words.sort_by(f32::total_cmp);
        let space = words.get(words.len() / 2).copied().unwrap_or(0.0);
        let mut ink: Vec<(f32, f32)> = Vec::new();
        for &i in &seen {
            let (mut from, p) = (pieces[i].x0, &pieces[i]);
            for gap in gaps[i].iter() {
                ink.push((from, gap.0));
                from = gap.1;
            }
            ink.push((from, p.x1));
        }
        ink.sort_by(|a, b| a.0.total_cmp(&b.0));
        let em = rows[r].em;
        // A large title beside the text asks for no more white than the text.
        let least = NARROW * seen.iter().map(|&i| pieces[i].em).fold(em, f32::min);
        ink.dedup_by(|next, last| {
            let one = next.0 <= last.1;
            if one {
                last.1 = last.1.max(next.1);
            }
            one
        });
        let gap = |n: usize| ink.get(n + 1).map(|next| next.0 - ink[n].1);
        for n in 0..ink.len() {
            let Some(width) = gap(n).filter(|&width| width >= least) else {
                continue;
            };
            // A line set to both edges can have wider spaces than the one beside it in the other column.
            let beside = [n.checked_sub(1).and_then(gap), gap(n + 1)];
            let beside = beside.into_iter().flatten().reduce(f32::min);
            rows[r].white.push(White {
                from: ink[n].1,
                to: ink[n + 1].0,
                wide: width >= WIDE * em && width >= SPACES * space.max(beside.unwrap_or(0.0)),
                open: width >= WIDE * em,
            });
        }
        if let Some((first, last)) = ink.first().zip(ink.last()) {
            rows[r].ink = (first.0, last.1);
        }
    }
    rows
}

/// The white places that go on for some lines.
fn gutters(rows: &[Row]) -> Vec<Gutter> {
    let (mut open, mut out): (Vec<Gutter>, Vec<Gutter>) = (Vec::new(), Vec::new());
    for (r, row) in rows.iter().enumerate() {
        let mut used = vec![false; row.white.len()];
        let mut on = Vec::with_capacity(open.len());
        for mut g in open {
            let least = NARROW * row.em.min(g.em);
            let window = g.window();
            let share = |from: f32, to: f32| window.1.min(to) - window.0.max(from);
            let inner = (row.white.iter().enumerate())
                .map(|(n, w)| (n, share(w.from, w.to)))
                .max_by(|a, b| a.1.total_cmp(&b.1));
            let beside = [(f32::MIN, row.ink.0), (row.ink.1, f32::MAX)];
            let passed = match inner {
                Some((n, s)) if s >= least => {
                    let w = row.white[n];
                    let passed = g.pass((w.from, w.to), least);
                    if passed {
                        used[n] = true;
                        g.wide += usize::from(w.wide);
                        g.em = g.em.min(row.em);
                        g.rows.push((r, w.from, w.to));
                    }
                    passed
                }
                _ => beside
                    .into_iter()
                    .find(|w| share(w.0, w.1) >= least)
                    .is_some_and(|w| g.pass(w, least)),
            };
            if passed {
                on.push(g);
            } else if g.proved() {
                out.push(g);
            }
        }
        open = on;
        for (w, _) in (row.white.iter().zip(&used)).filter(|(w, used)| w.open && !**used) {
            if open.len() < MAX_OPEN {
                open.push(Gutter {
                    recent: VecDeque::from([(w.from, w.to)]),
                    rows: vec![(r, w.from, w.to)],
                    wide: usize::from(w.wide),
                    em: row.em,
                });
            }
        }
    }
    out.extend(open.into_iter().filter(Gutter::proved));
    out
}

/// Where a table of the page stands.
struct Frame {
    x: (f32, f32),
    y: (f32, f32),
}

impl Frame {
    fn of(table: &Table) -> Self {
        let cells = table.rows.iter().flat_map(|row| &row.cells);
        let words = cells.flat_map(|cell| cell.spans.iter().map(|word| word.bbox));
        let all = (f32::MAX, f32::MIN);
        let (x, y) = table
            .bbox
            .into_iter()
            .chain(words)
            .fold((all, all), |(x, y), b| {
                let (right, top) = (b.x + b.width, b.y + b.height);
                ((x.0.min(b.x), x.1.max(right)), (y.0.min(b.y), y.1.max(top)))
            });
        Self {
            x: (x.0 - 1.0, x.1 + 1.0),
            y,
        }
    }

    /// Whether a piece stands as high as the table.
    fn beside(&self, piece: &Piece) -> bool {
        let middle = piece.y + 0.3 * piece.em;
        self.y.0 <= middle && middle <= self.y.1
    }

    fn holds(&self, piece: &Piece) -> bool {
        let middle = 0.5 * (piece.x0 + piece.x1);
        self.beside(piece) && self.x.0 <= middle && middle <= self.x.1
    }
}

/// A place at which a row is parted, and the gutter that passes there. It has none beside a table.
type Cut = (f32, Option<usize>);

/// A printed line between two gutters.
struct Line<'a> {
    row: usize,
    /// The table that holds it.
    table: Option<usize>,
    x0: f32,
    x1: f32,
    y: f32,
    em: f32,
    parts: Vec<Piece<'a>>,
    key: String,
    /// The gutters at its ends.
    left: Option<usize>,
    right: Option<usize>,
    /// The room that its first word takes, and how many words it has.
    first: f32,
    words: usize,
    /// Its script puts no blanks between words.
    dense: bool,
    small: bool,
    /// The numbers of the first and of the last item in it, if it begins with one: "a)" and "b)".
    marks: Option<(String, String)>,
    /// It ends with a hyphen, with the sign that ends a sentence, or with a colon, as a name does.
    cut: bool,
    ended: bool,
    colon: bool,
    /// It has a sign that parts or ends sentences.
    signs: bool,
    letters: usize,
    lower: usize,
    upper: usize,
    digits: usize,
}

/// Whether a text has a sign that parts or ends sentences. The point of a number or of a time is none.
fn signs(text: &str) -> bool {
    // The last letter or sign before the ones that end a word.
    let (mut last, mut ends) = (' ', false);
    text.chars().chain([' ']).any(|c| {
        if matches!(c, '.' | ',' | ';' | ':') {
            ends = true;
            return false;
        }
        let before = std::mem::replace(&mut last, c);
        let ended = std::mem::take(&mut ends) && c.is_whitespace() && before.is_alphabetic();
        ended || matches!(c, '。' | '，' | '、' | '；' | '：' | '！' | '？')
    })
}

/// The numbers of the first and of the last item in a line that begins with one.
fn marks(text: &str) -> Option<(String, String)> {
    let first = text.split_whitespace().next();
    let first = first.filter(|word| compose::marker(word))?;
    let last = text.split_whitespace().rfind(|word| compose::marker(word));
    Some((first.to_owned(), last.unwrap_or(first).to_owned()))
}

/// What can stand before the small letter of a line in the middle of a sentence: the sign of an item, a quotation or
/// a bracket. The ";" of a remark in a program cannot.
fn opens(c: char) -> bool {
    c.is_whitespace() || c.is_control() || compose::bullet(c) || "-–—\"'“”„‘’«»‹›([{".contains(c)
}

impl<'a> Line<'a> {
    fn new(
        parts: Vec<(Piece<'a>, Gaps)>,
        (row, y): (usize, f32),
        table: Option<usize>,
        [left, right]: [Option<usize>; 2],
    ) -> Self {
        let (parts, gaps): (Vec<Piece>, Vec<Gaps>) = parts.into_iter().unzip();
        let text: Vec<String> = parts.iter().map(Piece::text).collect();
        let text = text.join(" ");
        let mut gaps: Vec<f32> = (gaps.iter())
            .flat_map(|gaps| gaps.iter().map(|gap| gap.0))
            .collect();
        let words = gaps.len() + parts.len();
        let between = parts.windows(2).filter(|pair| pair[1].x0 > pair[0].x1);
        gaps.extend(between.map(|pair| pair[0].x1));
        let gap = gaps.into_iter().reduce(f32::min);
        let x0 = parts.iter().map(|p| p.x0).fold(f32::MAX, f32::min);
        let x1 = parts.iter().map(|p| p.x1).fold(f32::MIN, f32::max);
        let em = parts.iter().map(|p| p.em).fold(0.0, f32::max);
        let tail =
            text.trim_end_matches(|c: char| c.is_whitespace() || "\"'”’»)]』」）*".contains(c));
        let start = text.chars().find(|c| c.is_alphanumeric());
        let key = side_by_side::key(&text);
        let dense = !text.is_ascii()
            && 2 * text.chars().filter(|&c| paint::cjk(c)).count() > text.chars().count();
        let [mut letters, mut lower, mut upper, mut digits] = [0; 4];
        for c in key.chars() {
            letters += 1;
            lower += usize::from(c.is_lowercase());
            upper += usize::from(c.is_uppercase());
            digits += usize::from(c.is_numeric());
        }
        Self {
            x0,
            x1,
            y,
            row,
            table,
            em,
            left,
            right,
            first: match gap {
                // A line of ideographs can end before any of them, but for the signs that start no line.
                _ if start.is_some_and(paint::cjk) => 1.8 * em,
                Some(gap) => gap - x0,
                None => x1 - x0,
            },
            words,
            dense,
            small: text
                .trim_start_matches(opens)
                .starts_with(char::is_lowercase),
            marks: marks(&text),
            cut: tail.ends_with(['-', '\u{ad}', '\u{2010}']),
            ended: tail.ends_with(['.', '!', '?', ':', '。', '！', '？', '：']),
            colon: tail.ends_with([':', '：']),
            signs: signs(&text),
            letters,
            lower,
            upper,
            digits,
            key,
            parts,
        }
    }

    /// Whether it begins with the sign or the number of an item.
    fn item(&self) -> bool {
        let sign = |p: &Piece| p.text().trim_start().starts_with(compose::bullet);
        self.marks.is_some() || self.parts.first().is_some_and(sign)
    }

    fn share(&self, other: &Self) -> f32 {
        self.x1.min(other.x1) - self.x0.max(other.x0)
    }

    fn above(&self, other: &Self) -> bool {
        let shared = self.share(other);
        shared > 0.0 && 2.0 * shared >= (self.x1 - self.x0).min(other.x1 - other.x0)
    }
}

/// The lines of a page, parted at its gutters.
struct Columns<'a> {
    rows: &'a [Row],
    lines: Vec<Line<'a>>,
    gutters: Vec<Gutter>,
    /// The next line of its column, if a line has one.
    below: Vec<Option<Next>>,
    /// Gutters between columns whose paragraphs start beside each other: the cells of a table.
    cells: Vec<bool>,
    /// Gutters behind the names of a form.
    forms: Vec<bool>,
    /// Whether white across the page parts the columns above it from the ones below it.
    apart: bool,
}

/// The line right below another one in its column.
#[derive(Clone, Copy)]
struct Next {
    line: usize,
    /// The text goes on there.
    goes: bool,
    /// The first word there had no room in the line above.
    full: bool,
}

/// Lines that stand directly below each other in one column.
fn chains(lines: &[Line]) -> Vec<Option<Next>> {
    let n = lines.len();
    let (mut down, mut up): (Vec<Vec<usize>>, Vec<Vec<usize>>) = (vec![vec![]; n], vec![vec![]; n]);
    let free = |(_, line): &(usize, &Line)| line.table.is_none();
    for (i, line) in lines.iter().enumerate().filter(free) {
        let mut row = None;
        let after = lines.iter().enumerate().skip(i + 1).take(MAX_OPEN * NEAR);
        for (j, next) in after.filter(free) {
            let step = line.y - next.y;
            if step > NEXT * line.em || row.is_some_and(|y: f32| y - next.y > 0.3 * line.em) {
                break;
            }
            if step > 0.4 * line.em && line.share(next) > 0.0 {
                row.get_or_insert(next.y);
                down[i].push(j);
            }
        }
    }
    for (i, all) in down.iter().enumerate() {
        for &j in all {
            // The nearest line above only.
            match up[j].first() {
                Some(&k) if lines[k].y - lines[i].y > 0.3 * lines[j].em => up[j] = vec![i],
                _ => up[j].push(i),
            }
        }
    }
    let mut below: Vec<Option<Next>> = (0..n)
        .map(|i| {
            match (
                down[i].as_slice(),
                down[i].first().map(|&j| up[j].as_slice()),
            ) {
                (&[j], Some(&[k])) if k == i && lines[i].above(&lines[j]) => {
                    let size = lines[i].em / lines[j].em;
                    let next = Next {
                        line: j,
                        goes: false,
                        full: false,
                    };
                    (0.85..1.18).contains(&size).then_some(next)
                }
                _ => None,
            }
        })
        .collect();
    // The edges of a column near a line: those of the lines around it.
    let mut first = vec![true; n];
    below
        .iter()
        .flatten()
        .for_each(|next| first[next.line] = false);
    for start in (0..n).filter(|&i| first[i]) {
        let mut chain = vec![start];
        while let Some(next) = chain.last().and_then(|&i| below[i]) {
            chain.push(next.line);
        }
        for (at, pair) in chain.windows(2).enumerate() {
            let around = &chain[at.saturating_sub(4)..(at + 6).min(chain.len())];
            let edge = around.iter().map(|&i| lines[i].x1).fold(f32::MIN, f32::max);
            let side = around.iter().map(|&i| lines[i].x0).fold(f32::MAX, f32::min);
            let (line, next) = (&lines[pair[0]], &lines[pair[1]]);
            // A paragraph starts further in.
            let starts = next.x0 - side > 0.7 * next.em && line.x0 - side < 0.3 * line.em;
            let full = line.cut || edge - line.x1 < next.first + 0.3 * next.em && !starts;
            below[pair[0]] = Some(Next {
                line: pair[1],
                goes: (full || next.small && !line.ended) && line.key != next.key,
                full,
            });
        }
    }
    below
}

impl<'a> Columns<'a> {
    /// `gutters` are the white places of the rows, `read` is the reading that was chosen, and `tables` are those of
    /// the page. The ones that are made of columns fall.
    fn find(
        pieces: &[Piece<'a>],
        (rows, mut gutters): (&'a [Row], Vec<Gutter>),
        read: &Read,
        tables: &mut Vec<Table>,
    ) -> Option<Self> {
        // Where the gutters part each row.
        let mut cuts: Vec<Vec<Cut>> = vec![Vec::new(); rows.len()];
        for (n, g) in gutters.iter().enumerate() {
            for &(r, from, to) in &g.rows {
                cuts[r].push((0.5 * (from + to), Some(n)));
            }
        }
        // The white beside a column and the one behind the marks of its items are the same on a line without a mark.
        // The first one ends the text on the left there.
        let places: Vec<f32> = (gutters.iter().map(Gutter::window))
            .map(|(from, to)| from + to)
            .collect();
        let place = |cut: &Cut| cut.1.map_or(0.0, |n| places[n]);
        for cuts in &mut cuts {
            cuts.sort_by(|a, b| a.0.total_cmp(&b.0).then(place(a).total_cmp(&place(b))));
        }
        let mut frames: Vec<Frame> = tables.iter().map(Frame::of).collect();
        if !tables.is_empty() {
            let part = |r: usize, cuts: &[Cut]| parted(pieces, (r, &rows[r]), cuts, (read, &[]));
            let mut lines = all(&cuts, part);
            if lines.len() > MAX_LINES {
                return None;
            }
            let hung = hang(&lines, gutters.len());
            without(&hung, &mut lines, (&mut cuts, &gutters), part);
            hung.iter().for_each(|&n| gutters[n].rows.clear());
            let torn = torn(&lines, &chains(&lines), (tables, &frames));
            let mut stays = torn.iter().map(|torn| !torn);
            frames.retain(|_| stays.next().unwrap_or(false));
            let mut stays = torn.iter().map(|torn| !torn);
            tables.retain(|_| stays.next().unwrap_or(false));
            // The other ones keep their rows.
            for (r, row) in rows.iter().enumerate() {
                for frame in &frames {
                    if row.pieces.iter().any(|&i| frame.beside(&pieces[i])) {
                        cuts[r].retain(|cut| cut.0 <= frame.x.0 || cut.0 >= frame.x.1);
                        cuts[r].extend([(frame.x.0, None), (frame.x.1, None)]);
                    }
                }
                cuts[r].sort_by(|a, b| a.0.total_cmp(&b.0));
            }
            for (n, g) in gutters.iter_mut().enumerate() {
                g.rows
                    .retain(|row| cuts[row.0].iter().any(|cut| cut.1 == Some(n)));
            }
        }
        let part = |r: usize, cuts: &[Cut]| parted(pieces, (r, &rows[r]), cuts, (read, &frames));
        let mut lines = all(&cuts, part);
        let mut stays: Vec<bool> = gutters.iter().map(|g| !g.rows.is_empty()).collect();
        let mut found = None;
        for _ in 0..ROUNDS {
            if lines.len() > MAX_LINES {
                return None;
            }
            let below = chains(&lines);
            let sides = Side::of(&lines, &below, gutters.len());
            let short = |n: usize| gutters[n].rows.len() < 2 * ROWS;
            // The spaces of some lines of a paragraph can stand below each other.
            let spaces = |n: usize| {
                let [a, b] = &sides[n];
                let few = a.lines.min(b.lines) < 2 * ROWS;
                few && gutters[n].width() < gutters[n].em && inside(&lines, n)
            };
            let strong = |n: usize| match &sides[n] {
                _ if gutters[n].rows.len() < ROWS || choices(&lines, n) || labels(&lines, n) => {
                    false
                }
                [a, b] if a.runs() && b.runs() => (!short(n) || level(&lines, n)) && !spaces(n),
                sides if apart(sides, &lines, n) => true,
                // A box beside the text, with a list or a poem in it. The names of its paragraphs are none.
                [a, b] if a.runs() && b.worded() || a.worded() && b.runs() => {
                    level(&lines, n) && !names(&lines, &below, n, a.runs())
                }
                _ => false,
            };
            let falls = |n: &usize| stays[*n] && !strong(*n);
            // The other ones are judged without the marks of lists between them.
            let mut fall = hang(&lines, gutters.len());
            if fall.is_empty() {
                fall = (0..gutters.len()).filter(falls).collect();
            }
            // The spaces of words that stand below each other part the lines beside a gutter too. It is judged again
            // without them.
            let narrow = fall
                .iter()
                .map(|&n| gutters[n].width())
                .fold(f32::MAX, f32::min);
            fall.retain(|&n| gutters[n].width() <= 1.5 * narrow);
            if fall.is_empty() {
                found = Some(below);
                break;
            }
            for &n in &fall {
                stays[n] = false;
            }
            if !stays.contains(&true) {
                return None;
            }
            without(&fall, &mut lines, (&mut cuts, &gutters), part);
        }
        let mut below = found?;
        // The numbers of the gutters that stay.
        let place: Vec<usize> = (stays.iter())
            .scan(0, |n, stays| {
                Some(std::mem::replace(n, *n + usize::from(*stays)))
            })
            .collect();
        for line in &mut lines {
            line.left = line.left.map(|n| place[n]);
            line.right = line.right.map(|n| place[n]);
        }
        let mut keep = stays.into_iter();
        gutters.retain(|_| keep.next().unwrap_or(false));
        for name in ended_names(&lines, &below, read) {
            below[name] = below[name].map(|next| Next {
                goes: false,
                ..next
            });
        }
        let sides = Side::of(&lines, &below, gutters.len());
        let forms: Vec<bool> = (0..gutters.len())
            .map(|n| form(&lines, &below, n))
            .collect();
        let cells = (sides.iter().enumerate())
            .map(|(n, sides)| {
                (forms[n] || cells(&lines, &below, n, read)) && !apart(sides, &lines, n)
            })
            .collect();
        Some(Self {
            rows,
            lines,
            gutters,
            below,
            cells,
            forms,
            apart: false,
        })
    }

    /// Each line with the one below it in which its text goes on.
    fn joins(&self) -> Vec<String> {
        let next = |(i, next): (usize, &Option<Next>)| {
            next.filter(|next| next.goes)
                .map(|next| (&self.lines[i], &self.lines[next.line]))
        };
        let pairs = self.below.iter().enumerate().filter_map(next);
        pairs
            .map(|(a, b)| (a.dense, format!("{}{}", a.key, b.key)))
            // A few letters do not tell a line.
            .filter(|(dense, join)| join.chars().count() >= if *dense { 6 } else { 12 })
            .map(|(_, join)| join)
            .collect()
    }

    /// Whether running text goes down both sides of each gutter.
    fn texts(&self) -> bool {
        let sides = Side::of(&self.lines, &self.below, self.gutters.len());
        sides.iter().flatten().all(Side::runs)
    }

    /// The words that stand on one line without a gutter or wide white between them, and the ends of two such
    /// parts beside each other. A reading that tears the first ones is wrong, and one that joins the others reads
    /// over the white.
    fn parts(&self, pieces: &[Piece]) -> (Vec<String>, Vec<String>) {
        let mut places: Vec<Vec<f32>> = (self.rows.iter())
            .map(|row| {
                row.white
                    .iter()
                    .filter(|w| w.wide)
                    .map(|w| 0.5 * (w.from + w.to))
                    .collect()
            })
            .collect();
        for &(r, from, to) in self.gutters.iter().flat_map(|g| &g.rows) {
            places[r].push(0.5 * (from + to));
        }
        let (mut parts, mut across) = (Vec::new(), Vec::new());
        for (row, mut places) in self.rows.iter().zip(places) {
            places.sort_by(f32::total_cmp);
            let mut last: Option<String> = None;
            for part in cut(pieces, row, places.iter().copied()) {
                let text: Vec<String> = part.iter().map(|(p, _)| p.text()).collect();
                let key = side_by_side::key(&text.concat());
                if key.is_empty() {
                    continue;
                }
                if let Some(last) = &last {
                    across.push(seam(last, &key));
                }
                if key.len() >= 8 {
                    parts.push(key.clone());
                }
                last = Some(key);
            }
        }
        (parts, across)
    }

    /// The lines in the order of a reading. A short line, or one that the page prints twice, has no place of its own.
    fn placed(&self, read: &Read) -> Vec<&Line<'a>> {
        let only = |line: &Line| {
            let mut places = read.places(&line.key);
            let at = places.next()?;
            places.next().is_none().then_some(at)
        };
        let long = self
            .lines
            .iter()
            .filter(|line| line.key.chars().count() >= 12);
        let mut placed: Vec<(usize, &Line)> =
            long.filter_map(|line| Some((only(line)?, line))).collect();
        placed.sort_by_key(|(at, _)| *at);
        placed.into_iter().map(|(_, line)| line).collect()
    }

    /// Lines that come before others above them in their column, or lines that come behind others below them, if these
    /// are fewer: one line at a wrong place stands in the way of many.
    fn raised(placed: &[&Line]) -> usize {
        let mut late = vec![false; placed.len()];
        let mut early = 0;
        for (n, line) in placed.iter().enumerate() {
            let mut raised = false;
            for (k, later) in placed.iter().enumerate().skip(n + 1) {
                if later.y > line.y + 0.5 * line.em && line.above(later) {
                    (late[k], raised) = (true, true);
                }
            }
            early += usize::from(raised);
        }
        early.min(late.into_iter().filter(|&late| late).count())
    }

    /// Whether an order brings a line before one that stands above it.
    fn raises(&self, order: &[usize]) -> bool {
        Self::raised(&order.iter().map(|&i| &self.lines[i]).collect::<Vec<_>>()) > 0
    }

    /// How often the lines go from one side of a gutter to the other. The rows of a table do.
    fn jumps(&self, placed: &[&Line]) -> usize {
        let mut last = vec![None; self.gutters.len()];
        let mut jumps = 0;
        for line in placed {
            for (gutter, side) in [(line.right, false), (line.left, true)] {
                if let Some(n) = gutter.filter(|&n| !self.cells[n]) {
                    jumps += usize::from(last[n].replace(side).is_some_and(|last| last != side));
                }
            }
        }
        jumps
    }

    /// The runs of the page in the order in which its lines are read.
    fn runs(&self, pieces: &[Piece], order: &[usize]) -> Vec<TextSpan> {
        let lines = order.iter().flat_map(|&i| {
            let own = self.lines[i].table.is_none().then_some(i);
            self.lines[i].parts.iter().map(move |part| (part, own))
        });
        let others = pieces.iter().filter(|p| !p.level()).map(|p| (p, None));
        let bits: Vec<(&Bit, Option<usize>)> = (lines.chain(others))
            .flat_map(|(piece, line)| piece.bits.iter().map(move |bit| (bit, line)))
            .collect();
        let gutters = self.whites();
        let mut runs: Vec<TextSpan> = Vec::with_capacity(bits.len());
        for (n, &(b, line)) in bits.iter().enumerate() {
            let run = b.part();
            let Some((held, (a, before))) = runs.last_mut().zip(n.checked_sub(1).map(|n| bits[n]))
            else {
                runs.push(run);
                continue;
            };
            // A blank that is painted by itself is no part of the runs beside it. And a line that runs over the
            // gutter ends in the first word of the next column.
            let next = |white: &(f32, f32)| a.x0 < white.0 && (b.x0 - white.1).abs() < 0.5 * b.em;
            let over = b.x0 < a.x1 - 0.3 * a.em && gutters.iter().any(next);
            let level = (a.y - b.y).abs() <= 0.3 * a.em && b.x0 > a.x0 + 0.5 * a.em;
            let blank = level && (over || a.spaced(b));
            // One or two signs in a run of their own would be left out as an ornament.
            if line.is_some() && line == before && (ornament(held) || ornament(&run)) {
                let blank = blank || paint::space(a, b) == " ";
                join(held, run, blank);
            } else {
                if blank {
                    end(held, &run);
                }
                runs.push(run);
            }
        }
        runs
    }

    /// Where the white of each gutter lies.
    fn whites(&self) -> Vec<(f32, f32)> {
        let white = |g: &Gutter| {
            let sum = g
                .rows
                .iter()
                .fold((0.0, 0.0), |s, r| (s.0 + r.1, s.1 + r.2));
            let count = g.rows.len() as f32;
            (sum.0 / count, sum.1 / count)
        };
        self.gutters.iter().map(white).collect()
    }

    /// The order of the lines, from the one of their paragraphs (T. M. Breuel, High Performance Document
    /// Layout Analysis, 2003): a paragraph comes before the ones below it, and before those on its right if no
    /// other one lies across both of their columns between them.
    fn order(&self) -> Option<Vec<usize>> {
        let lines = &self.lines;
        let (blocks, strips) = self.blocks();
        if blocks.len() > MAX_BLOCKS {
            return None;
        }
        let gutters = self.whites();
        let across: Vec<usize> = (0..blocks.len())
            .filter(|&b| {
                let b = &blocks[b];
                (gutters.iter()).any(|g| b.x0 < g.0 - 0.5 * b.em && b.x1 > g.1 + 0.5 * b.em)
            })
            .collect();
        let ends = self.gutters.iter().zip(&self.cells);
        let ends: Vec<(f32, f32)> = ends.map(|(g, &cells)| g.ends(self.rows, cells)).collect();
        // Both are cells beside one gutter, or one is and the other stands above or below all of them.
        let cells: Vec<_> = (ends.iter().zip(&gutters).zip(&self.cells))
            .filter_map(|(ends, cells)| cells.then_some(ends))
            .collect();
        let table = |a: &Block, b: &Block| {
            cells.iter().any(|((top, low), white)| {
                let level = |b: &Block| b.top <= top + b.em && b.low >= low - 0.5 * b.em;
                a.x1 <= white.1 && b.x0 >= white.0 && (level(a) || level(b))
            })
        };
        // What stands apart above or below all columns is no part of them.
        let top = ends.iter().map(|ends| ends.0).fold(f32::MIN, f32::max);
        let foot = ends.iter().map(|ends| ends.1).fold(f32::MAX, f32::min);
        let mut places = vec![1; strips.len()];
        for b in &blocks {
            let (first, last) = strips[b.strip];
            if last > top + 0.5 * b.em {
                places[b.strip] = 0;
            } else if first < foot - 0.5 * b.em {
                places[b.strip] = 2;
            }
        }
        // But one with the text of a column beside it is.
        let beside: Vec<(f32, f32)> = (blocks.iter())
            .filter(|b| places[b.strip] == 1)
            .map(|b| (b.top, b.low))
            .collect();
        for b in &blocks {
            let level =
                |&(top, low): &(f32, f32)| top > b.top - 0.3 * b.em && low < b.low + 0.3 * b.em;
            if beside.iter().any(level) {
                places[b.strip] = 1;
            }
        }
        // And so is a title right above one column.
        let mut last: Vec<usize> = (0..blocks.len())
            .filter(|&n| places[blocks[n].strip] == 0 && blocks[n].low <= strips[blocks[n].strip].1)
            .collect();
        last.sort_by(|&a, &b| blocks[a].low.total_cmp(&blocks[b].low));
        for n in last.into_iter().filter(|n| !across.contains(n)) {
            let b = &blocks[n];
            let titles = |(k, next): (usize, &Block)| {
                let step = b.low - (next.top - 0.7 * next.em);
                let near = step > 0.0 && step <= NEXT * b.em.max(next.em);
                let shared = b.x1.min(next.x1) - b.x0.max(next.x0);
                near && shared > 0.0 && places[next.strip] == 1 && !across.contains(&k)
            };
            if blocks.iter().enumerate().any(titles) {
                places[b.strip] = 1;
            }
        }
        let crosses: Vec<bool> = (0..blocks.len()).map(|n| across.contains(&n)).collect();
        let bands = if self.apart {
            bands(&blocks, &gutters)
        } else {
            Vec::new()
        };
        // Those that go on to the right of the end of each one.
        let over: Vec<Vec<&Block>> = (blocks.iter())
            .map(|a| {
                let on = |c: &&Block| c.x0 < a.x1 && c.x1 > a.x1;
                blocks.iter().filter(on).collect()
            })
            .collect();
        let before = |m: usize, n: usize| -> Option<Before> {
            let (a, b) = (&blocks[m], &blocks[n]);
            let (pa, pb) = (places[a.strip], places[b.strip]);
            if pa != pb {
                return (pa < pb).then_some(Before::Always);
            }
            let shared = a.x1.min(b.x1) - a.x0.max(b.x0);
            // A line that reaches into the next column stands above it or below it.
            let least = 0.2 * (a.x1 - a.x0).min(b.x1 - b.x0);
            let wide = crosses[m] || crosses[n];
            if shared
                > if wide {
                    least.min(a.em.max(b.em))
                } else {
                    least
                }
            {
                return (a.top > b.top).then_some(Before::Always);
            }
            let left = a.x0 < b.x0;
            let (first, second) = if left { (a, b) } else { (b, a) };
            if table(first, second) {
                let level = 0.5 * a.em;
                let before = if left {
                    a.top >= b.top - level
                } else {
                    a.top > b.top + level
                };
                return before.then_some(Before::Always);
            }
            // White across both columns parts them as a title does.
            let (upper, lower) = if a.low > b.low { (a, b) } else { (b, a) };
            let parted = |&(x0, x1, y): &(f32, f32, f32)| {
                lower.top <= y && y < upper.low && x0 <= a.x0.min(b.x0) && a.x1.max(b.x1) <= x1
            };
            if bands.iter().any(parted) {
                return (a.low > b.low).then_some(Before::Rather);
            }
            let between = |c: &&Block| {
                let level = c.low < a.top.max(b.top) && c.top > a.low.min(b.low);
                level && c.x1 > b.x0 && !std::ptr::eq(*c, b)
            };
            (left && !over[m].iter().any(between)).then_some(Before::Rather)
        };
        // For each paragraph how many lines always come before it, and how many rather do.
        let mut open = vec![[0; 2]; blocks.len()];
        let mut after: Vec<Vec<(usize, Before)>> = vec![Vec::new(); blocks.len()];
        for (m, after) in after.iter_mut().enumerate() {
            for n in (0..blocks.len()).filter(|&n| n != m) {
                if let Some(rule) = before(m, n) {
                    open[n][rule as usize] += blocks[m].lines.len();
                    after.push((n, rule));
                }
            }
        }
        let mut rest: Vec<usize> = (0..blocks.len()).collect();
        rest.sort_by(|&a, &b| {
            let (a, b) = (&blocks[a], &blocks[b]);
            b.top.total_cmp(&a.top).then(a.x0.total_cmp(&b.x0))
        });
        let mut out = Vec::with_capacity(lines.len());
        // Where the columns of several articles stand in the way of each other, the one that the fewest lines hold up.
        while let Some(at) = (0..rest.len()).min_by_key(|&at| open[rest[at]]) {
            let next = rest.remove(at);
            for &(n, rule) in &after[next] {
                open[n][rule as usize] -= blocks[next].lines.len();
            }
            out.extend(&blocks[next].lines);
        }
        Some(out)
    }

    /// The lines at which a text beside the names of a form starts: each one starts where its name does.
    fn beside_names(&self) -> Vec<bool> {
        let lines = &self.lines;
        let mut above = vec![None; lines.len()];
        for (i, next) in self
            .below
            .iter()
            .enumerate()
            .filter(|(i, _)| !lines[*i].colon)
        {
            if let Some(next) = next.filter(|next| next.goes) {
                above[next.line] = Some(i);
            }
        }
        let mut starts = vec![false; lines.len()];
        for i in (0..lines.len()).filter(|&i| lines[i].colon) {
            let name = std::iter::successors(Some(i), |&i| above[i])
                .last()
                .unwrap_or(i);
            let gutter = lines[name].right;
            if gutter.is_some_and(|n| self.cells[n] && self.forms[n]) {
                for beside in name.saturating_sub(NEAR)..(name + NEAR).min(lines.len()) {
                    let level = (lines[beside].y - lines[name].y).abs() <= 0.35 * lines[name].em;
                    starts[beside] |= level && lines[beside].left == gutter;
                }
            }
        }
        starts
    }

    /// The paragraphs of the page, and the top and the foot of each strip of lines that stand below each other.
    fn blocks(&self) -> (Vec<Block>, Vec<(f32, f32)>) {
        let lines = &self.lines;
        let mut first = vec![true; lines.len()];
        for next in self.below.iter().flatten() {
            first[next.line] = false;
        }
        let starts = self.beside_names();
        let (mut blocks, mut strips): (Vec<Block>, Vec<(f32, f32)>) = (Vec::new(), Vec::new());
        let mut tables: HashMap<usize, usize> = HashMap::new();
        for start in (0..lines.len()).filter(|&i| first[i]) {
            // A table is one block.
            if let Some(&block) = lines[start].table.and_then(|table| tables.get(&table)) {
                blocks[block].add(start, &lines[start]);
                strips[blocks[block].strip].1 = lines[start].y;
                continue;
            }
            tables.extend(lines[start].table.map(|table| (table, blocks.len())));
            let strip = strips.len();
            strips.push((lines[start].y, lines[start].y));
            let (mut at, mut joined) = (Some(start), false);
            while let Some(i) = at {
                let line = &lines[i];
                strips[strip].1 = line.y;
                match blocks.last_mut().filter(|_| joined) {
                    Some(block) => block.add(i, line),
                    None => blocks.push(Block {
                        x0: line.x0,
                        x1: line.x1,
                        top: line.y + 0.7 * line.em,
                        low: line.y,
                        em: line.em,
                        strip,
                        lines: vec![i],
                    }),
                }
                // Beside cells a colon ends a name.
                let name = line.colon && self.cells.contains(&true);
                joined = self.below[i].is_some_and(|next| next.goes && !starts[next.line]) && !name;
                at = self.below[i].map(|next| next.line);
            }
        }
        (blocks, strips)
    }
}

/// White right above a paragraph that goes over a gutter and is higher than the one between the paragraphs of a column:
/// where it begins and ends, and its foot.
fn bands(blocks: &[Block], gutters: &[(f32, f32)]) -> Vec<(f32, f32, f32)> {
    let band = |b: &Block| {
        let (mut x0, mut x1) = (f32::MIN, f32::MAX);
        for c in blocks {
            if c.top > b.top && c.low < b.top + NEXT * b.em.max(c.em) {
                if c.x1 <= b.x0 {
                    x0 = x0.max(c.x1);
                } else if c.x0 >= b.x1 {
                    x1 = x1.min(c.x0);
                } else {
                    return None;
                }
            }
        }
        let over = |g: &(f32, f32)| x0 < g.0 - b.em && x1 > g.1 + b.em;
        gutters.iter().any(over).then_some((x0, x1, b.top))
    };
    blocks.iter().filter_map(band).take(MAX_OPEN).collect()
}

/// Whether a paragraph comes before another one wherever the page allows it, or always.
#[derive(Clone, Copy)]
enum Before {
    Always,
    Rather,
}

/// A paragraph, or a line on its own.
struct Block {
    x0: f32,
    x1: f32,
    top: f32,
    low: f32,
    em: f32,
    strip: usize,
    lines: Vec<usize>,
}

impl Block {
    /// Takes up a line below its others.
    fn add(&mut self, i: usize, line: &Line) {
        self.x0 = self.x0.min(line.x0);
        self.x1 = self.x1.max(line.x1);
        self.low = line.y;
        self.lines.push(i);
    }
}

/// Whether a run is one or two signs that tell a reader something. The mark of a list has a form of its own.
fn ornament(run: &TextSpan) -> bool {
    let text = run.text.trim();
    let sign = |c: char| !c.is_alphanumeric() && readable(c) && !marker(c);
    text.chars().count() <= 2 && text.chars().all(sign)
}

/// Ends a run with a blank, if there is none before the next one.
fn end(run: &mut TextSpan, next: &TextSpan) {
    if !run.text.ends_with(char::is_whitespace) && !next.text.starts_with(char::is_whitespace) {
        run.text.push(' ');
        run.char_widths.clear();
        run.char_x_offsets.clear();
    }
}

/// Adds the next run of the line to a run. The one that is more than signs tells the type of both.
fn join(run: &mut TextSpan, mut next: TextSpan, blank: bool) {
    if blank {
        end(run, &next);
    }
    let text = format!("{}{}", run.text, next.text);
    let right = (run.bbox.x + run.bbox.width).max(next.bbox.x + next.bbox.width);
    let left = run.bbox.x.min(next.bbox.x);
    if ornament(run) {
        std::mem::swap(run, &mut next);
    }
    run.text = text;
    (run.bbox.x, run.bbox.width) = (left, right - left);
    run.char_widths.clear();
    run.char_x_offsets.clear();
}

/// The lines on one side of a gutter.
#[derive(Clone, Default)]
struct Side {
    lines: usize,
    words: usize,
    /// Lines with a next one, those of them whose text goes on there, those where the next word had no room, and those
    /// where a word or a small letter tells it.
    pairs: usize,
    goes: usize,
    full: usize,
    inside: usize,
    signs: usize,
    letters: usize,
    small: usize,
    large: usize,
    digits: usize,
}

impl Side {
    /// The lines on both sides of each gutter.
    fn of(lines: &[Line], below: &[Option<Next>], gutters: usize) -> Vec<[Self; 2]> {
        let mut sides = vec![[Self::default(), Self::default()]; gutters];
        for (line, next) in lines.iter().zip(below) {
            for (n, side) in [(line.right, 0), (line.left, 1)] {
                if let Some(n) = n {
                    sides[n][side].add(line, next.map(|next| (&lines[next.line], next)));
                }
            }
        }
        sides
    }

    /// Whether running text goes down this side.
    fn runs(&self) -> bool {
        self.pairs >= 3 && self.text()
    }

    /// Whether its lines are more than numbers, signs or single words.
    fn worded(&self) -> bool {
        self.lines >= ROWS && self.words >= 2 * self.lines && 2 * self.digits <= self.letters
    }

    /// Takes up a line, with the next one below it.
    fn add(&mut self, line: &Line, next: Option<(&Line, Next)>) {
        self.lines += 1;
        self.words += if line.dense {
            line.letters / 3
        } else {
            line.words
        };
        self.signs += usize::from(line.signs);
        self.letters += line.letters;
        self.small += line.lower;
        self.large += line.upper;
        self.digits += line.digits;
        if let Some((below, next)) = next {
            self.pairs += 1;
            self.goes += usize::from(next.goes);
            self.full += usize::from(next.goes && next.full);
            self.inside += usize::from(next.goes && (line.cut || below.small));
        }
    }

    /// Whether text goes down the lines: most of them are full, and they hold some words. The entries of a list
    /// can be as long as each other. But they start with a capital, and where all letters are capitals, or there are
    /// none, they have no signs between sentences. Numbers are no text.
    fn text(&self) -> bool {
        let cased = self.small + self.large;
        let others = self.letters.saturating_sub(cased + self.digits);
        // Capitals can have the odd small letter among them.
        let tells = if cased > others && 30 * self.small > cased {
            // All nouns of a German text have capitals.
            3 * self.inside >= self.pairs
                || 5 * self.inside >= self.pairs && 2 * self.signs >= self.lines
        } else {
            8 * self.signs >= self.lines
        };
        tells
            && 5 * self.goes >= 3 * self.pairs
            && self.words >= 2 * self.lines
            && 2 * self.digits <= self.letters
    }
}

/// Whether the rows of each table tear the lines of running text on both sides of a gutter: it is made of columns.
/// The lines of a cell go on inside of it.
fn torn(
    lines: &[Line],
    below: &[Option<Next>],
    (tables, frames): (&[Table], &[Frame]),
) -> Vec<bool> {
    let cells = tables.iter().flat_map(|t| &t.rows).flat_map(|r| &r.cells);
    let cells: Vec<String> = cells.map(|cell| side_by_side::key(&cell.text)).collect();
    let cells = Read::of(cells.join("\n"));
    let holds = |line: &Line| {
        let piece = line.parts.first()?;
        frames.iter().position(|frame| frame.holds(piece))
    };
    let held: Vec<Option<usize>> = lines.iter().map(holds).collect();
    let mut sides: HashMap<(usize, usize), [Side; 2]> = HashMap::new();
    for (i, line) in lines.iter().enumerate() {
        let Some(table) = held[i] else { continue };
        let next = below[i].filter(|next| held[next.line] == held[i]);
        let next = next.map(|next| {
            let below = &lines[next.line];
            let inside = cells.holds(&format!("{}{}", line.key, below.key));
            (
                below,
                Next {
                    goes: next.goes && !inside,
                    ..next
                },
            )
        });
        for (n, side) in [(line.right, 0), (line.left, 1)] {
            if let Some(n) = n {
                sides.entry((table, n)).or_default()[side].add(line, next);
            }
        }
    }
    let mut torn = vec![false; tables.len()];
    for ((table, _), sides) in sides {
        // The words of a list can all begin with small letters. In a column the next one had no room. And where every
        // fourth letter is a digit, a table holds values.
        let column = |side: &Side| {
            let values = 4 * side.digits > side.letters;
            side.pairs > 0 && side.text() && 2 * side.full >= side.pairs && !values
        };
        torn[table] |= sides.iter().all(column);
    }
    torn
}

/// Whether the lines beside a gutter stand one below the other: they start at one place on its right, or end so on
/// its left, or they have one middle on both sides. Words that a scan lacks leave white too, and there they do not.
fn level(lines: &[Line], gutter: usize) -> bool {
    let same = |places: Vec<(f32, f32)>| {
        let near = |a: &(f32, f32)| {
            places
                .iter()
                .filter(|b| (a.0 - b.0).abs() <= 0.25 * a.1)
                .count()
        };
        2 * places.iter().map(near).max().unwrap_or(0) >= places.len()
    };
    let left = || lines.iter().filter(|line| line.right == Some(gutter));
    let right = || lines.iter().filter(|line| line.left == Some(gutter));
    let middle = |line: &Line| (0.5 * (line.x0 + line.x1), line.em);
    same(right().map(|line| (line.x0, line.em)).collect())
        || same(left().map(|line| (line.x1, line.em)).collect())
        || same(left().map(middle).collect()) && same(right().map(middle).collect())
}

/// Whether a line right above a gutter, or right below it, goes over the white from the outer side of the one column to
/// that of the other: a text does not part into columns inside a paragraph.
fn inside(lines: &[Line], gutter: usize) -> bool {
    let left = || lines.iter().filter(|line| line.right == Some(gutter));
    let right = || lines.iter().filter(|line| line.left == Some(gutter));
    let x0 = left().map(|line| line.x0).fold(f32::MAX, f32::min);
    let x1 = right().map(|line| line.x1).fold(f32::MIN, f32::max);
    let ends = left().next().zip(left().next_back());
    let Some((top, low)) = ends.filter(|(top, low)| top.y > low.y) else {
        return false;
    };
    let step = (top.y - low.y) / (left().count() - 1) as f32;
    lines.iter().any(|line| {
        let near = |step_to: f32| (0.7 * step..=1.3 * step).contains(&step_to);
        let same = |a: f32, b: f32| (a - b).abs() <= line.em;
        (near(line.y - top.y) || near(low.y - line.y)) && same(line.x0, x0) && same(line.x1, x1)
    })
}

/// Whether running text stands on one side of a gutter, and lines that have nothing to do with it on the other one, as
/// the words of a drawing: what belongs to a line of the text stands level with it, and most of these do not. The small
/// number of a verse stands higher, and all of them do so by as much.
fn apart([a, b]: &[Side; 2], lines: &[Line], gutter: usize) -> bool {
    if a.runs() == b.runs() || a.lines.min(b.lines) < ROWS {
        return false;
    }
    let (mut text, mut others) = (Vec::new(), Vec::new());
    for line in lines {
        for (own, runs) in [(line.right, a.runs()), (line.left, b.runs())] {
            let side = if runs { &mut text } else { &mut others };
            side.extend((own == Some(gutter)).then_some((line.y, line.em)));
        }
    }
    let (few, many) = if others.len() < text.len() {
        (&others, &text)
    } else {
        (&text, &others)
    };
    let level = |(y, em): &&(f32, f32)| many.iter().any(|other| (other.0 - y).abs() <= 0.1 * em);
    if 2 * few.iter().filter(level).count() >= few.len() {
        return false;
    }
    let raised = |&(y, em): &(f32, f32)| {
        let above = |&(line, size): &(f32, f32)| ((y - line) / em, size);
        let ways = text.iter().map(above).filter(|way| way.0 >= 0.0);
        let (way, size) = ways.min_by(|a, b| a.0.total_cmp(&b.0))?;
        (way < 1.0 && em < 0.9 * size).then_some(way)
    };
    let raised: Vec<f32> = others.iter().filter_map(raised).collect();
    let alike = |a: &f32| raised.iter().filter(|b| (a - *b).abs() <= 0.1).count();
    2 * raised.iter().map(alike).max().unwrap_or(0) < others.len()
}

/// Whether the items on both sides of a gutter count along the rows: "a)" and "b)" are the choices of one question.
fn choices(lines: &[Line], gutter: usize) -> bool {
    let left = lines.iter().filter(|line| line.right == Some(gutter));
    let left: HashMap<usize, &str> = left
        .filter_map(|line| Some((line.row, line.marks.as_ref()?.1.as_str())))
        .collect();
    let (mut all, mut count) = (0, 0);
    for line in lines.iter().filter(|line| line.left == Some(gutter)) {
        let marks = left.get(&line.row).zip(line.marks.as_ref());
        all += 1;
        count += usize::from(marks.is_some_and(|(last, (next, _))| compose::follows(last, next)));
    }
    2 * count > all
}

/// Whether the lines on the left of a gutter are the labels of the texts on its right, as "ITEM 1A." and "ITEM 1B." are
/// in contents: one word that is counted. They can be as long as each other, as the lines of a text are.
fn labels(lines: &[Line], gutter: usize) -> bool {
    let (mut all, mut names): (usize, HashMap<String, Vec<usize>>) = Default::default();
    for line in lines.iter().filter(|line| line.right == Some(gutter)) {
        all += 1;
        if line.words > 1 && line.letters <= contents::LABEL {
            let text: Vec<String> = line.parts.iter().map(Piece::text).collect();
            let text = text.join(" ");
            let name = contents::label(&text).filter(|name| !name.is_empty());
            if let Some(name) = name {
                names.entry(name.to_owned()).or_default().push(line.row);
            }
        }
    }
    let Some(own) = names.into_values().find(|rows| 2 * rows.len() > all) else {
        return false;
    };
    let right = lines.iter().filter(|line| line.left == Some(gutter));
    let right: HashSet<usize> = right.map(|line| line.row).collect();
    2 * own.iter().filter(|row| right.contains(row)).count() > all
}

/// The gutters with nothing but the marks of a list, or numbers that are nearer to the text behind them, between them
/// and the one on their left: they belong to that text.
fn hang(lines: &[Line], gutters: usize) -> Vec<usize> {
    let near = |i: usize| {
        let line = &lines[i];
        let before = i.checked_sub(1).map(|i| &lines[i]);
        let before = before.filter(|before| before.row == line.row);
        let after = lines.get(i + 1).filter(|after| after.row == line.row);
        (before.zip(after)).is_some_and(|(a, b)| b.x0 - line.x1 < line.x0 - a.x1)
    };
    let mut between = vec![(0, 0); gutters];
    for (i, line) in lines.iter().enumerate() {
        if let Some(n) = line.right.filter(|_| line.left.is_some()) {
            let mark = line.marks.is_some() || line.digits == line.letters && near(i);
            between[n].0 += 1;
            between[n].1 += usize::from(line.words == 1 && mark);
        }
    }
    let marks = |&n: &usize| between[n].0 > 0 && between[n].0 == between[n].1;
    (0..gutters).filter(marks).collect()
}

/// The lines of all rows.
fn all<'a>(cuts: &[Vec<Cut>], part: impl Fn(usize, &[Cut]) -> Vec<Line<'a>>) -> Vec<Line<'a>> {
    let rows = cuts.iter().enumerate();
    rows.flat_map(|(r, cuts)| part(r, cuts)).collect()
}

/// Parts the rows of some gutters again without these. The other rows keep their lines.
fn without<'a>(
    fall: &[usize],
    lines: &mut Vec<Line<'a>>,
    (cuts, gutters): (&mut [Vec<Cut>], &[Gutter]),
    part: impl Fn(usize, &[Cut]) -> Vec<Line<'a>>,
) {
    let mut again = vec![false; cuts.len()];
    for &n in fall {
        for &(r, ..) in &gutters[n].rows {
            cuts[r].retain(|cut| cut.1 != Some(n));
            again[r] = true;
        }
    }
    lines.retain(|line| !again[line.row]);
    let rows = (0..cuts.len()).filter(|&r| again[r]);
    lines.extend(rows.flat_map(|r| part(r, &cuts[r])));
    lines.sort_by_key(|line| line.row);
}

/// The lines at which a paragraph starts.
fn starts(below: &[Option<Next>]) -> Vec<bool> {
    let mut starts = vec![true; below.len()];
    for next in below.iter().flatten() {
        starts[next.line] = !next.goes;
    }
    starts
}

/// Whether the texts beside the running text on one side of a gutter start where its paragraphs start: they are the
/// names of these. The first lines of two columns always stand beside each other.
fn names(lines: &[Line], below: &[Option<Next>], gutter: usize, left: bool) -> bool {
    let starts = starts(below);
    let (mut text, mut others): (Vec<f32>, Vec<(f32, f32)>) = (Vec::new(), Vec::new());
    for (line, _) in lines.iter().zip(starts).filter(|(_, starts)| *starts) {
        let (own, other) = if left {
            (line.right, line.left)
        } else {
            (line.left, line.right)
        };
        text.extend((own == Some(gutter)).then_some(line.y));
        others.extend((other == Some(gutter)).then_some((line.y, line.em)));
    }
    let level =
        |&(y, em): &(f32, f32), text: &[f32]| text.iter().any(|t| (t - y).abs() <= 0.35 * em);
    let top = others
        .first()
        .is_some_and(|first| level(first, text.get(..1).unwrap_or_default()));
    let rest = &others[usize::from(top)..];
    !rest.is_empty() && 2 * rest.iter().filter(|other| level(other, &text)).count() >= rest.len()
}

/// The lines in which a name beside its text ends, though no sign there says so. The reading that was chosen goes
/// from them to a paragraph that starts beside the name, and comes to the next name from the end of one.
fn ended_names(lines: &[Line], below: &[Option<Next>], read: &Read) -> Vec<usize> {
    let starts = starts(below);
    let goes = |i: usize| below[i].filter(|next| next.goes).map(|next| next.line);
    let mut above = vec![None; lines.len()];
    for i in 0..lines.len() {
        if let Some(next) = goes(i) {
            above[next] = Some(i);
        }
    }
    let follows = |a: usize, b: usize| {
        let seam = seam(&lines[a].key, &lines[b].key);
        read.places(&seam).next().is_some()
    };
    // The paragraph that starts on the right of a line.
    let beside = |i: usize| {
        let level = |&a: &usize| {
            let level = (lines[a].y - lines[i].y).abs() <= 0.35 * lines[i].em;
            level && starts[a] && lines[a].left.is_some() && lines[a].left == lines[i].right
        };
        (i.saturating_sub(NEAR)..(i + NEAR).min(lines.len())).find(level)
    };
    let name = |i: usize| std::iter::successors(Some(i), |&i| above[i]).take(ROWS);
    let ends = |i: usize, next: usize| {
        let Some(text) = name(i).find_map(beside).filter(|&text| follows(i, text)) else {
            return false;
        };
        std::iter::successors(Some(text), |&i| below[i].map(|next| next.line))
            .take_while(|&i| lines[i].y > lines[next].y + 0.35 * lines[next].em)
            .any(|i| goes(i).is_none() && follows(i, next))
    };
    // For each gutter, how often the reading leaves the text on its left, and the names there.
    let mut left: HashMap<usize, (usize, Vec<usize>)> = HashMap::new();
    for i in 0..lines.len() {
        let Some(next) = goes(i).filter(|&next| !follows(i, next)) else {
            continue;
        };
        if let Some(gutter) = name(i).find_map(|i| lines[i].right) {
            let (torn, names) = left.entry(gutter).or_default();
            *torn += 1;
            names.extend(ends(i, next).then_some(i));
        }
    }
    // One that weaves two columns leaves them at other places too.
    let names = left
        .into_values()
        .filter(|(torn, names)| 2 * names.len() >= *torn);
    names.flat_map(|(_, names)| names).collect()
}

/// Whether the texts on the left of a gutter are the names of a form: they are short, and they end with a colon.
fn form(lines: &[Line], below: &[Option<Next>], gutter: usize) -> bool {
    let (mut count, mut names, mut all) = (0, 0, 0);
    for (line, next) in lines
        .iter()
        .zip(below)
        .filter(|(line, _)| line.right == Some(gutter))
    {
        count += 1;
        names += usize::from(line.colon);
        all += usize::from(line.colon || !next.is_some_and(|next| next.goes));
    }
    names >= 3 && 4 * names >= 3 * all && 3 * names >= count
}

/// Whether the paragraphs on both sides of a gutter start beside each other, as the cells of a table do. Below the
/// shorter cell of a row is white, or each cell has one line. The lines of two columns go on beside each other. And
/// two lists beside each other are read one after the other, wherever their items start.
fn cells(lines: &[Line], below: &[Option<Next>], gutter: usize, read: &Read) -> bool {
    let starts = starts(below);
    let (mut left, mut right, mut both, mut items) = (0, 0, 0, 0);
    // The lines on both sides: where they stand, how far below the one before, and whether a paragraph or even an
    // item starts there.
    let mut sides: Vec<(f32, f32, bool, [bool; 2])> = Vec::new();
    let mut last: [Option<f32>; 2] = [None; 2];
    let mut step = f32::MAX;
    let mut em = 0.0;
    for (i, line) in lines.iter().enumerate() {
        let a = line.right == Some(gutter);
        if !a && line.left != Some(gutter) {
            continue;
        }
        if a {
            em = line.em;
        }
        let down = last[usize::from(a)].replace(line.y).map(|y| y - line.y);
        if let Some(down) = down.filter(|down| !starts[i] && *down > 0.4 * line.em) {
            step = step.min(down);
        }
        let start = [starts[i], starts[i] && line.item()];
        sides.push((line.y, down.unwrap_or(0.0), a, start));
    }
    let (mut level, mut white) = (0, 0);
    // The first lines of two columns always stand beside each other.
    let mut top = true;
    for pair in sides.windows(2) {
        let ((y, c, a, [s, m]), (z, d, b, [t, n])) = (pair[0], pair[1]);
        if a == b || y - z > 0.35 * em {
            continue;
        }
        if !std::mem::replace(&mut top, false) {
            let (l, r) = if a { (s, t) } else { (t, s) };
            left += usize::from(l);
            right += usize::from(r);
            both += usize::from(l && r);
            items += usize::from(m && n);
            level += 1;
            white += usize::from(l && r && c.max(d) > 1.4 * step);
        }
    }
    let fewer = left.min(right);
    if both < 2 || 4 * both < 3 * fewer {
        return false;
    }
    if 2 * white < both && 2 * both < level || 2 * items >= both {
        return false;
    }
    // Verses start beside each other too. There the first reading goes down the lines.
    let beside = |l: &Line| l.left == Some(gutter) || l.right == Some(gutter);
    let ends = (lines.iter().zip(below)).filter_map(|(l, next)| Some((l, (*next)?)));
    let (mut kept, mut all) = (0, 0);
    for (line, next) in ends.filter(|(l, next)| !next.goes && beside(l)) {
        all += 1;
        kept += usize::from(read.holds(&format!("{}{}", line.key, lines[next.line].key)));
    }
    2 * kept < all.max(1)
}

/// The pieces of a row between the given places.
fn cut<'a>(
    pieces: &[Piece<'a>],
    row: &Row,
    places: impl Iterator<Item = f32>,
) -> Vec<Vec<(Piece<'a>, Gaps)>> {
    let of = |(&i, gaps): (&usize, &Gaps)| (pieces[i].clone(), gaps.clone());
    let mut rest: Vec<(Piece, Gaps)> = row.pieces.iter().zip(&row.gaps).map(of).collect();
    let mut out = Vec::new();
    for x in places {
        let (mut here, mut on) = (Vec::new(), Vec::new());
        for (piece, gaps) in rest {
            match piece.cut(x) {
                (Some(a), Some(b)) => {
                    here.push(with_gaps(a));
                    on.push(with_gaps(b));
                }
                (a, b) => {
                    here.extend(a.map(|a| (a, gaps.clone())));
                    on.extend(b.map(|b| (b, gaps)));
                }
            }
        }
        out.push(here);
        rest = on;
    }
    out.push(rest);
    out
}

fn with_gaps(piece: Piece) -> (Piece, Gaps) {
    let gaps = piece.gaps().into();
    (piece, gaps)
}

/// The lines of a row, parted where its gutters pass and beside its tables.
fn parted<'a>(
    pieces: &[Piece<'a>],
    (r, row): (usize, &Row),
    cuts: &[Cut],
    (read, tables): (&Read, &[Frame]),
) -> Vec<Line<'a>> {
    let mut out = Vec::new();
    let mut left = None;
    let parts = cut(pieces, row, cuts.iter().map(|cut| cut.0));
    for (part, right) in parts
        .into_iter()
        .zip(cuts.iter().map(|cut| cut.1).chain([None]))
    {
        let table = part.first();
        let table = table.and_then(|(p, _)| tables.iter().position(|t| t.holds(p)));
        let lines = match table {
            Some(_) => vec![part],
            None => whole(part, read),
        };
        let last = lines.len().saturating_sub(1);
        for (n, line) in lines.into_iter().enumerate() {
            let sides = [left.filter(|_| n == 0), right.filter(|_| n == last)];
            out.push(Line::new(line, (r, row.y), table, sides));
        }
        left = right;
    }
    out
}

/// The end of a text and the start of the next one.
fn seam(before: &str, after: &str) -> String {
    let tail = before.char_indices().rev().nth(11).map_or(0, |(at, _)| at);
    let head = after
        .char_indices()
        .nth(12)
        .map_or(after.len(), |(at, _)| at);
    format!("{}{}", &before[tail..], &after[..head])
}

/// The lines that pieces on a baseline make. A space that is wider than the other ones, and no gutter, can lie
/// between the fields of a row, or between two texts that have nothing to do with each other: the chosen reading
/// tells.
fn whole<'a>(pieces: Vec<(Piece<'a>, Gaps)>, read: &Read) -> Vec<Vec<(Piece<'a>, Gaps)>> {
    let between = pieces
        .windows(2)
        .map(|pair| (pair[1].0.x0 - pair[0].0.x1, pair[1].0.em));
    let inside = pieces
        .iter()
        .flat_map(|(piece, gaps)| gaps.iter().map(|gap| (gap.1 - gap.0, piece.em)));
    let mut spaces: Vec<(f32, f32)> = between.chain(inside).collect();
    if !spaces.iter().any(|(gap, em)| *gap >= WIDE * em) {
        return if pieces.is_empty() {
            Vec::new()
        } else {
            vec![pieces]
        };
    }
    // The space in the middle, if there are some more.
    spaces.sort_by(|a, b| a.0.total_cmp(&b.0));
    let space = if spaces.len() < 3 {
        0.0
    } else {
        spaces[(spaces.len() - 1) / 2].0
    };
    let least = |em: f32| (WIDE * em).max(SPACES * space);
    let held = |a: &Piece, b: &Piece| {
        read.holds(&seam(
            &side_by_side::key(&a.text()),
            &side_by_side::key(&b.text()),
        ))
    };
    let mut lines: Vec<Vec<(Piece, Gaps)>> = Vec::new();
    for (piece, gaps) in pieces {
        let mut parts = Vec::new();
        let least_here = least(piece.em);
        let mut rest = (piece, gaps.clone());
        // The white can also lie inside a run.
        let wide = gaps.iter().filter(|gap| gap.1 - gap.0 >= least_here);
        for (from, to) in wide.take(MAX_OPEN) {
            if let (Some(a), Some(b)) = rest.0.clone().cut(0.5 * (from + to))
                && !held(&a, &b)
            {
                parts.push(with_gaps(a));
                rest = with_gaps(b);
            }
        }
        parts.push(rest);
        for (n, piece) in parts.into_iter().enumerate() {
            match lines.last_mut() {
                Some(line)
                    if n == 0
                        && line.last().is_some_and(|(last, _)| {
                            let (next, _) = &piece;
                            next.x0 - last.x1 < least(next.em) || held(last, next)
                        }) =>
                {
                    line.push(piece)
                }
                _ => lines.push(vec![piece]),
            }
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The printed line `n` on the left or the right side of the only gutter.
    fn line(side: usize, n: usize) -> Line<'static> {
        let x0 = 50. + 250. * side as f32;
        let ends = [[None, Some(0)], [Some(0), None]][side];
        Line {
            x0,
            x1: x0 + 200.,
            y: 700. - 12. * n as f32,
            em: 10.,
            key: format!("line{side}{n}"),
            ..Line::new(Vec::new(), (n, 0.), None, ends)
        }
    }

    /// The lines on both sides of a gutter, each with the one below it, where its text goes on if `goes` says so.
    fn sides(
        count: usize,
        own: impl Fn(Line<'static>, usize, usize) -> Line<'static>,
        goes: impl Fn(usize, usize) -> bool,
    ) -> (Vec<Line<'static>>, Vec<Option<Next>>) {
        let places = (0..count).flat_map(|n| [(0, n), (1, n)]);
        let next = |(side, n)| Next {
            line: 2 * (n + 1) + side,
            goes: goes(side, n),
            full: false,
        };
        let below = places
            .clone()
            .map(|at| (at.1 + 1 < count).then(|| next(at)));
        let lines = places.clone().map(|(side, n)| own(line(side, n), side, n));
        (lines.collect(), below.collect())
    }

    /// Items of one line or two start beside each other, as the rows of a table do.
    #[test]
    fn two_lists_beside_each_other_are_no_cells() {
        let cells = |listed: usize| {
            let own = |line, _, n| Line {
                marks: (n % 4 != 1 && n < listed).then(|| ("1.".into(), "1.".into())),
                ..line
            };
            let (lines, below) = sides(16, own, |_, n| n % 4 == 0);
            cells(&lines, &below, 0, &Read::new(""))
        };
        assert!(cells(0));
        assert!(cells(6));
        assert!(!cells(16));
    }

    #[test]
    fn short_texts_that_end_with_a_colon_are_the_names_of_a_form() {
        // Six texts of two lines on each side.
        let form = |names: usize| {
            let own = |line, side, n| Line {
                colon: side == 0 && n % 2 == 1 && n < 2 * names,
                ..line
            };
            let (lines, below) = sides(12, own, |_, n| n % 2 == 0);
            form(&lines, &below, 0)
        };
        assert!(form(6));
        assert!(form(5));
        assert!(!form(4));
    }

    #[test]
    fn white_above_a_paragraph_and_the_column_beside_it_is_a_band() {
        let block = |x0: f32, top: f32, low: f32| Block {
            x0,
            x1: x0 + 200.,
            top,
            low,
            em: 10.,
            strip: 0,
            lines: Vec::new(),
        };
        let gutters = [(250., 270.)];
        // Two columns, 40 points of white, and the next two.
        let page = |right: f32| {
            [
                block(50., 700., 500.),
                block(270., 700., right),
                block(50., 460., 300.),
                block(270., 460., 300.),
            ]
        };
        let feet = |right| {
            bands(&page(right), &gutters)
                .iter()
                .map(|b| b.2)
                .collect::<Vec<_>>()
        };
        assert_eq!(feet(500.), [700., 700., 460., 460.]);
        // The column on the right goes on almost to the next one.
        assert_eq!(feet(470.), [700., 700.]);
    }

    #[test]
    fn an_address_can_get_its_last_sign_back() {
        let old = ["http://a.org/win"].into();
        assert!(lead(&old, &["http://a.org/win-"].into()));
        assert!(!lead(&old, &["http://a.org/winter"].into()));
        assert!(!lead(&old, &[].into()));
    }
}
