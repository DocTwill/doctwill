//! Tables of boxes to tick that no line divides: a question in each row, an answer above each
//! column.
//!
//! A box in such a table has no words beside it. Without its column it says that something was
//! ticked and not what. Two rows of boxes that stand below each other show the columns better than
//! words can, which begin wherever they like.
use super::beside::letters;
use super::{is_box, is_lone_box, EMPTY, TICKED};
use crate::elements::PathContent;
use crate::geometry::Rect;
use crate::layout::TextSpan;
use crate::structure::table_extractor::{Table, TableCell, TableRow};
use crate::utils::safe_float_cmp;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

/// Words of a page that are looked at, at most.
const MAX_WORDS: usize = 50_000;
/// Boxes in one row, at most.
const MAX_COLUMNS: usize = 50;
/// Lines above the first row that can name its columns.
const MAX_HEADS: usize = 5;
/// The lines of one text are not farther apart, in letter sizes.
const LEADING: f32 = 1.5;
/// Two words with less between them belong together, in letter sizes.
const BLANK: f32 = 0.6;
/// The next row is not farther away, in letter sizes.
const FAR: f32 = 8.0;

/// Take the frames of the boxes to tick out of the lines that can rule a table. They cross each other like
/// the lines of cells, and a box stood in a cell of its own and once more in that of the table around it.
pub(crate) fn drop_frames(paths: &mut Vec<PathContent>, spans: &[TextSpan]) {
    /// Boxes are looked up by squares of the page with sides of this length, in points.
    const PLACE: f32 = 16.0;
    /// Boxes in one such square, at most.
    const CROWD: usize = 8;
    /// How far the frame can reach beyond the box, in points.
    const EDGE: f32 = 1.0;
    let at = |x: f32| (x / PLACE).floor() as i32;
    let mut boxes: HashMap<(i32, i32), Vec<Area>> = HashMap::new();
    for run in spans
        .iter()
        .filter(|run| run.text.contains([EMPTY, TICKED]))
    {
        let edges = letters(run);
        // In a resolved right-to-left run the first character can
        // occupy the rightmost position. Use the measured origin to
        // keep the frame and its tick out of table detection.
        let glyphs = run.glyphs_as_read();
        for (i, (sign, edge)) in run.text.chars().zip(edges.windows(2)).enumerate() {
            let (x, wide) = glyphs.map_or((edge[0], edge[1] - edge[0]), |glyphs| glyphs[i]);
            if !matches!(sign, EMPTY | TICKED) || !(0.0..PLACE * 2.0).contains(&wide) {
                continue;
            }
            // The run tells the line that the box stands on, and a box reaches somewhat below or above it.
            let (low, high) = (run.bbox.y - wide * 0.6, run.bbox.y + wide * 1.6);
            let place = [x - EDGE, low, x + wide + EDGE, high];
            for column in at(place[0])..=at(place[2]) {
                for row in at(low)..=at(high) {
                    let near = boxes.entry((column, row)).or_default();
                    if near.len() < CROWD {
                        near.push(place);
                    }
                }
            }
        }
    }
    if boxes.is_empty() {
        return;
    }
    paths.retain(|path| {
        let b = &path.bbox;
        // A box is as high as it is wide, and the side of a cell is longer.
        let within = |&[left, low, right, high]: &Area| {
            let over = b.x >= left && b.y >= low && b.right() <= right && b.y + b.height <= high;
            over && b.height <= right - left
        };
        let near = boxes.get(&(at(b.x), at(b.y)));
        !near.is_some_and(|near| near.iter().any(within))
    });
}

/// Left, lower, right and upper edge of a place on the page.
type Area = [f32; 4];

/// The words on one line, from the left.
struct Line {
    y: f32,
    size: f32,
    words: Vec<usize>,
}

/// Some words that belong together, and where they begin and end.
struct Phrase {
    words: Vec<usize>,
    from: f32,
    to: f32,
}

/// Rows of boxes that stand below each other.
struct Grid {
    /// Where the boxes of each column begin and end.
    columns: Vec<(f32, f32)>,
    /// The lines with its boxes, from the top.
    rows: Vec<usize>,
}

impl Grid {
    fn left(&self) -> f32 {
        self.columns[0].0
    }

    fn right(&self) -> f32 {
        self.columns[self.columns.len() - 1].1
    }

    /// The column whose boxes stand at this place.
    fn column(&self, (from, to): (f32, f32)) -> Option<usize> {
        let near = |&(a, b): &(f32, f32)| ((a + b) - (from + to)).abs() < b - a;
        self.columns.iter().position(near)
    }
}

/// The words of a page, with its lines.
struct Page<'a> {
    words: &'a [TextSpan],
    lines: Vec<Line>,
}

/// The tables that the boxes among the words of a page show.
pub(crate) fn tables(words: &[TextSpan]) -> Vec<Table> {
    if words.len() > MAX_WORDS {
        return Vec::new();
    }
    let page = Page::of(words);
    let grids = page.grids();
    grids.iter().filter_map(|grid| page.table(grid)).collect()
}

impl<'a> Page<'a> {
    fn of(words: &'a [TextSpan]) -> Self {
        let shown =
            |&i: &usize| words[i].rotation_degrees == 0.0 && !words[i].text.trim().is_empty();
        let mut order: Vec<usize> = (0..words.len()).filter(shown).collect();
        order.sort_by(|&a, &b| safe_float_cmp(words[b].bbox.y, words[a].bbox.y));
        let mut lines: Vec<Line> = Vec::new();
        for i in order {
            let (y, size) = (words[i].bbox.y, words[i].font_size);
            match lines.last_mut() {
                Some(line) if line.y - y <= 0.5 * line.size.max(size) => {
                    line.words.push(i);
                    line.size = line.size.max(size);
                }
                _ => lines.push(Line {
                    y,
                    size,
                    words: vec![i],
                }),
            }
        }
        for line in &mut lines {
            line.words
                .sort_by(|&a, &b| safe_float_cmp(words[a].bbox.x, words[b].bbox.x));
        }
        Self { words, lines }
    }

    fn is_box(&self, word: usize) -> bool {
        is_lone_box(self.words[word].text.trim())
    }

    fn edges(&self, word: usize) -> (f32, f32) {
        let b = &self.words[word].bbox;
        (b.x, b.right())
    }

    /// The words of a line that are no boxes, joined where only a blank is between them.
    fn phrases(&self, line: &Line) -> Vec<Phrase> {
        let mut all: Vec<Phrase> = Vec::new();
        for &i in line.words.iter().filter(|&&i| !self.is_box(i)) {
            let (from, to) = self.edges(i);
            match all.last_mut() {
                Some(last) if from - last.to < BLANK * line.size => {
                    last.words.push(i);
                    last.to = last.to.max(to);
                }
                _ => all.push(Phrase {
                    words: vec![i],
                    from,
                    to,
                }),
            }
        }
        all
    }

    /// The rows of boxes that stand below each other, without words between the boxes of a row.
    fn grids(&self) -> Vec<Grid> {
        let mut grids: Vec<Grid> = Vec::new();
        let mut open = false;
        for (at, line) in self.lines.iter().enumerate() {
            let boxes = line.words.iter().filter(|&&i| self.is_box(i));
            let boxes: Vec<(f32, f32)> = boxes.map(|&i| self.edges(i)).collect();
            let phrases = self.phrases(line);
            let between = |left: f32, right: f32| {
                let inside = |p: &Phrase| p.from >= left && p.from < right;
                phrases.iter().any(inside)
            };
            if let Some(grid) = grids.last_mut().filter(|_| open) {
                let last = &self.lines[grid.rows[grid.rows.len() - 1]];
                let far = last.y - line.y > FAR * line.size.max(last.size);
                let fits = boxes.iter().all(|edges| grid.column(*edges).is_some());
                open = !far && fits && !between(grid.left(), grid.right());
                if open {
                    if !boxes.is_empty() {
                        grid.rows.push(at);
                    }
                    continue;
                }
            }
            if let [(left, _), .., (_, right)] = boxes[..] {
                if boxes.len() <= MAX_COLUMNS && !between(left, right) {
                    open = true;
                    grids.push(Grid {
                        columns: boxes,
                        rows: vec![at],
                    });
                }
            }
        }
        grids.retain(|grid| grid.rows.len() > 1);
        grids
    }

    /// The words beside the boxes of a grid, before them or behind them.
    fn beside(&self, grid: &Grid, before: bool, line: &Line) -> Vec<usize> {
        let phrases = self.phrases(line).into_iter();
        let own = phrases.filter(|phrase| {
            if before {
                phrase.from < grid.left()
            } else {
                phrase.from >= grid.right() - BLANK * line.size
            }
        });
        own.flat_map(|phrase| phrase.words).collect()
    }

    /// The table around some rows of boxes, with the words beside each row and above each column.
    fn table(&self, grid: &Grid) -> Option<Table> {
        // The questions stand before the boxes or behind them.
        let named = |before: bool| {
            let own = |&&at: &&usize| !self.beside(grid, before, &self.lines[at]).is_empty();
            grid.rows.iter().filter(own).count()
        };
        let before = named(true) >= named(false);
        let (top, heads, corner) = self.heads(grid, before)?;
        let labels = self.labels(grid, before, top)?;

        let cell = |own: Vec<usize>, is_header: bool| {
            let spans: Vec<TextSpan> = own.iter().map(|&i| self.words[i].clone()).collect();
            let text: Vec<_> = spans.iter().map(|word| word.text.trim()).collect();
            TableCell {
                text: text.join(" "),
                bbox: around(&spans),
                spans,
                colspan: 1,
                rowspan: 1,
                mcids: Vec::new(),
                is_header,
            }
        };
        let mut taken: HashSet<usize> = HashSet::new();
        let mut row = |label: Vec<usize>, columns: Vec<Vec<usize>>, is_header: bool| {
            taken.extend(columns.iter().flatten().chain(&label));
            let mut cells: Vec<TableCell> = Vec::with_capacity(columns.len() + 1);
            cells.extend(columns.into_iter().map(|own| cell(own, is_header)));
            let at = if before { 0 } else { cells.len() };
            cells.insert(at, cell(label, is_header));
            TableRow { cells, is_header }
        };
        let mut rows = vec![row(corner, heads, true)];
        for (at, label) in labels {
            let mut columns = vec![Vec::new(); grid.columns.len()];
            for &i in at.iter().flat_map(|&at| &self.lines[at].words) {
                if self.is_box(i) {
                    columns[grid.column(self.edges(i))?].push(i);
                }
            }
            rows.push(row(label, columns, false));
        }
        let spans = rows
            .iter()
            .flat_map(|row| &row.cells)
            .flat_map(|cell| &cell.spans);
        let place = around(spans)?;
        // What stands inside the table and has no cell would be lost.
        let lost =
            |&i: &usize| !taken.contains(&i) && place.contains_point(&self.words[i].bbox.center());
        let top = place.y + place.height;
        let from = self.lines.partition_point(|line| line.y > top);
        let near = self.lines[from.saturating_sub(1)..].iter();
        let mut near = near.take_while(|line| line.y + line.size >= place.y);
        if near.any(|line| line.words.iter().any(lost)) {
            return None;
        }
        Some(Table {
            col_count: grid.columns.len() + 1,
            rows,
            has_header: true,
            bbox: Some(place),
        })
    }

    /// The last line of the words above the boxes, those of each column, and those above the
    /// questions.
    fn heads(&self, grid: &Grid, before: bool) -> Option<Heads> {
        let pitch = grid.columns.windows(2).map(|c| c[1].0 - c[0].0);
        let pitch = pitch.fold(f32::INFINITY, f32::min);
        let steps = grid.rows.windows(2);
        let steps = steps.map(|r| self.lines[r[0]].y - self.lines[r[1]].y);
        let step = steps.fold(f32::INFINITY, f32::min);
        // A name lies over its boxes, or nearer to them than to those of the next column.
        let column = |phrase: &Phrase| {
            let over =
                |&(_, &(from, to)): &(usize, &(f32, f32))| phrase.from < to && phrase.to > from;
            let mut own = grid.columns.iter().enumerate().filter(over);
            match (own.next(), own.next()) {
                (Some((at, _)), None) => Some(at),
                (Some(_), Some(_)) => None,
                _ => {
                    let off = |(a, b): (f32, f32)| (a + b - phrase.from - phrase.to).abs() / 2.0;
                    let near = |&edges: &(f32, f32)| off(edges) < 0.5 * pitch;
                    grid.columns.iter().position(near)
                }
            }
        };
        let first = grid.rows[0];
        let mut heads: Vec<Vec<usize>> = vec![Vec::new(); grid.columns.len()];
        let (mut corner, mut lowest, mut below) = (Vec::new(), None, &self.lines[first]);
        for at in (first.saturating_sub(MAX_HEADS)..first).rev() {
            let line = &self.lines[at];
            let room = match lowest {
                Some(_) => LEADING * line.size.max(below.size),
                None => (1.5 * step).max(2.5 * line.size),
            };
            if line.y - below.y > room {
                break;
            }
            below = line;
            let (mut names, mut beside, mut across) = (Vec::new(), Vec::new(), false);
            for phrase in self.phrases(line) {
                let own = column(&phrase);
                let boxed = |&i: &usize| self.words[i].text.contains(is_box);
                across |= own.is_some() && phrase.words.iter().any(boxed);
                match own {
                    Some(own) => names.push((own, phrase.words)),
                    None if phrase.to <= grid.left() && before => beside.extend(phrase.words),
                    None if phrase.from >= grid.right() && !before => beside.extend(phrase.words),
                    None => across |= phrase.to > grid.left() && phrase.from < grid.right(),
                }
            }
            let named = heads.iter().all(|head| !head.is_empty());
            if across || named && 2 * names.len() < heads.len() {
                break;
            }
            if names.is_empty() {
                // The first question can begin above its boxes, and a title can stand above it.
                if lowest.is_some() {
                    break;
                }
                continue;
            }
            lowest = lowest.or(Some(at));
            for (own, words) in names.into_iter().rev() {
                heads[own].splice(0..0, words);
            }
            corner.splice(0..0, beside);
        }
        let named = heads.iter().all(|head| !head.is_empty());
        lowest.filter(|_| named).map(|top| (top, heads, corner))
    }

    /// The rows of the table below its heads: the line with the boxes, if it has one, and the words
    /// beside them. A question can have more lines than its boxes, and a title has none.
    fn labels(&self, grid: &Grid, before: bool, top: usize) -> Option<Vec<Label>> {
        let beside = |at: usize| self.beside(grid, before, &self.lines[at]);
        let joined = |upper: usize| {
            let (a, b) = (&self.lines[upper], &self.lines[upper + 1]);
            a.y - b.y <= LEADING * a.size.max(b.size)
        };
        // Whether the text of a line goes on in the next one.
        let goes_on = |upper: usize| {
            let (above, own) = (beside(upper), beside(upper + 1));
            let word = |i: Option<&usize>| i.map_or("", |&i| self.words[i].text.trim());
            let small = word(own.first()).starts_with(char::is_lowercase);
            small
                || !word(above.last()).ends_with(['?', '!', '.', ':', ';', '。', '？', '！', '：'])
        };
        let mut rows: Vec<Label> = Vec::new();
        let titles = |rows: &mut Vec<Label>, lines: Range<usize>| {
            rows.extend(lines.map(|at| (None, beside(at))));
        };
        let mut begin = grid.rows[0];
        while begin > top + 1 && joined(begin - 1) {
            begin -= 1;
        }
        titles(&mut rows, top + 1..begin);
        for (n, &at) in grid.rows.iter().enumerate() {
            let mut end = at + 1;
            let mut next = None;
            if let Some(&lower) = grid.rows.get(n + 1) {
                let mut above = lower;
                while end < lower && joined(end - 1) {
                    end += 1;
                }
                while above > at + 1 && joined(above - 1) {
                    above -= 1;
                }
                if above < end || end == lower && joined(end - 1) {
                    // No white parts the two rows. The widest gap does, or else the text does.
                    let gap = |at: usize| self.lines[at - 1].y - self.lines[at].y;
                    let gaps = || (at + 1..=lower).map(|at| (at, gap(at)));
                    let widest = gaps().max_by(|a, b| safe_float_cmp(a.1, b.1));
                    let least = gaps().map(|(_, gap)| gap).fold(f32::INFINITY, f32::min);
                    match widest.filter(|(_, gap)| *gap > 1.2 * least) {
                        Some((at, _)) => (end, above) = (at, at),
                        None => {
                            (end, above) = (at + 1, lower);
                            while end < lower && goes_on(end - 1) {
                                end += 1;
                            }
                        }
                    }
                }
                next = Some(above);
            } else {
                // Behind the last row the text of the page goes on.
                let own = |at: usize| beside(at).len() == self.lines[at].words.len();
                while end < self.lines.len() && joined(end - 1) && own(end) && goes_on(end - 1) {
                    end += 1;
                }
            }
            let label: Vec<usize> = (begin..end).flat_map(beside).collect();
            if label.is_empty() {
                return None;
            }
            rows.push((Some(at), label));
            if let Some(above) = next {
                titles(&mut rows, end..above);
                begin = above;
            }
        }
        Some(rows)
    }
}

/// The line with the boxes of a row, if it has any, and the words beside them.
type Label = (Option<usize>, Vec<usize>);

/// The last line of the heads, the words of each column, and those above the questions.
type Heads = (usize, Vec<Vec<usize>>, Vec<usize>);

fn around<'a>(spans: impl IntoIterator<Item = &'a TextSpan>) -> Option<Rect> {
    let mut boxes = spans.into_iter().map(|span| span.bbox);
    let first = boxes.next()?;
    let (mut x0, mut y0) = (first.x, first.y);
    let (mut x1, mut y1) = (first.right(), first.y + first.height);
    for b in boxes {
        (x0, y0) = (x0.min(b.x), y0.min(b.y));
        (x1, y1) = (x1.max(b.right()), y1.max(b.y + b.height));
    }
    Some(Rect::new(x0, y0, x1 - x0, y1 - y0))
}
