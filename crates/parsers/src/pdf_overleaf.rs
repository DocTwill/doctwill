//! Paragraphs that go on behind the end of a page.
//!
//! In the text of the document the two halves of such a paragraph are one, with a blank between them.
//! They stay two blocks, so that each has its own page and its place there. Notes, tables and pictures
//! with their captions can stand below the first half and above the second one. They stay on their page,
//! but the first half goes behind them and the second one before them.
use super::{compose::ends_sentence, links::shown, paint::cjk};
use crate::{
    pdf_accents::key, pdf_caption::label, pdf_evidence::right_to_left, pdf_furniture::same_line,
};
use doctwill_core::{Block, Document, Kind, Source};
use doctwill_pdf::geometry::Rect;
use doctwill_pdf::layout::TextSpan;
use doctwill_pdf::pipeline::converters::{Run, Text};
use serde_json::{Map, Value};
use std::collections::{HashMap, VecDeque};
use std::ops::Range;

/// The lines that show the edges of a column.
const LINES: usize = 12;
/// The bytes of the letters by which a line is found, without its blanks and signs.
const FOUND: usize = 24;
/// The blank between two columns, in sizes of the letters.
const GUTTER: f32 = 1.;
/// The texts at one end of a page that are looked at.
const MOST: usize = 8;
/// Letters from here on are more than a word in a picture or the number of a page.
const LABEL: usize = 24;

/// The last text of a page, or a larger one above its notes, if its sentence is open.
struct Foot {
    block: usize,
    /// Its lines, with those of the texts above it in its column.
    text: Text,
}

#[derive(Default)]
pub(super) struct Overleaf {
    feet: Vec<Foot>,
    /// The blocks that hold the two halves of a paragraph.
    halves: Vec<(usize, usize)>,
}

/// The blocks of a page with its runs. The places of the blocks are told from the top of the page.
pub(super) struct Page<'a> {
    pub doc: &'a Document,
    pub blocks: Range<usize>,
    pub spans: &'a [TextSpan],
    pub boxes: &'a Map<String, Value>,
    pub height: f32,
}

impl<'a> Page<'a> {
    fn text(&self, i: usize) -> Option<&str> {
        let words = text(self.doc, i)?;
        // A short, bold name in the body type can introduce a new speaker.
        // Small print, isolated marks and values can instead label a figure.
        if let Some(name) = words.strip_prefix("**").and_then(|s| s.strip_suffix("**"))
            && !long(name)
            && name.split_whitespace().nth(1).is_some()
            && name
                .split_whitespace()
                .all(|w| w.chars().all(char::is_alphabetic))
            && self.size(i) > 0.93 * self.body()
        {
            return None;
        }
        Some(words)
    }

    /// The place of a block, from the foot of the page.
    fn place(&self, i: usize) -> Option<Rect> {
        let place = self.boxes.get(&i.to_string())?;
        let edge = |i: usize| place.get(i)?.as_f64().map(|v| v as f32);
        let (x0, y0, x1, y1) = (edge(0)?, edge(1)?, edge(2)?, edge(3)?);
        Some(Rect::new(x0, self.height - y1, x1 - x0, y1 - y0))
    }

    /// The last line of a text, with those above it in its column. It is found by its words: the place of
    /// a paragraph that began in another column is there.
    fn end(&self, lines: &[Line<'a>], text: &str) -> Option<Text> {
        let text = &*shown(text);
        let (all, most) = (key(text), key(before_last_word(text)));
        let ends = |at: &usize| {
            let line = words(&lines[*at]);
            let own = key(&line);
            // The word that the page cuts can stand in the text as a whole.
            let cut = line.trim_end().ends_with(['-', '\u{2010}', '\u{ad}']);
            let whole = (!own.is_empty()).then(|| all.strip_suffix(&*own))?;
            let rest = whole.or_else(|| {
                let own = key(before_last_word(&line));
                most.strip_suffix(&*own).filter(|_| cut && !own.is_empty())
            })?;
            Some((*at, rest))
        };
        let found = (0..lines.len()).rev().filter_map(|at| ends(&at));
        found.take(MOST).find_map(|(at, mut rest)| {
            let mut lines = column(lines[..at].iter().rev(), lines[at].clone());
            // A short line is found together with those above it.
            for line in &lines[1..] {
                let own = key(&words(line));
                if all.len() - rest.len() >= FOUND || own.is_empty() {
                    break;
                }
                let Some(before) = rest.strip_suffix(&*own) else {
                    break;
                };
                rest = before;
            }
            let found = rest.is_empty() || all.len() - rest.len() >= FOUND;
            lines.reverse();
            found.then(|| lined(&lines))
        })
    }

    /// The first line of a block, with those below it in its column.
    fn start(&self, lines: &[Line<'a>], i: usize) -> Option<Text> {
        let place = self.place(i)?;
        let at = (lines.iter()).position(|line| line.iter().any(|s| inside(s, &place)))?;
        Some(lined(&column(lines[at + 1..].iter(), lines[at].clone())))
    }
}

impl Overleaf {
    /// Looks at the texts at both ends of a page.
    pub fn read(&mut self, page: &Page) {
        let feet = std::mem::take(&mut self.feet);
        if !feet.is_empty() {
            let lines = printed(page.spans);
            let halves = feet
                .iter()
                .map(|foot| (foot.block, page.head(&lines, foot)));
            let halves = halves.filter_map(|(foot, head)| Some((foot, head?))).next();
            self.halves.extend(halves);
        }
        self.feet = page.feet();
    }

    /// Writes the halves of each paragraph as one.
    pub fn join(self, doc: &mut Document) {
        let mut edits = Vec::new();
        for i in gather(doc, self.halves) {
            let [a, b] = &doc.blocks[i..i + 2] else {
                continue;
            };
            // The mark of a page can stand between them.
            if doc.content.get(a.end..b.start) == Some("\n\n") {
                let sign = |c: &char| !"*_".contains(*c);
                let last = doc.content[a.start..a.end].chars().rev().find(sign);
                let next = doc.content[b.start..b.end].chars().find(sign);
                // The word repair pass already joined proven divisions. An
                // unresolved hyphen can precede a word used independently.
                let cut = last.is_some_and(cjk) && next.is_some_and(cjk);
                edits.push((a.end..b.start, if cut { "" } else { " " }));
            }
        }
        crate::pdf_divided::replace(doc, edits);
    }
}

impl<'a> Page<'a> {
    /// The size of most letters of the page.
    fn body(&self) -> f32 {
        // By quarters of a point
        let mut sizes = [0; 256];
        for s in self.spans {
            sizes[((4. * s.font_size) as usize).min(255)] += s.text.len();
        }
        let most = sizes
            .iter()
            .enumerate()
            .max_by_key(|(_, letters)| **letters);
        most.map_or(0., |(size, _)| size as f32 / 4.)
    }

    /// The size of the first letters of a block.
    fn size(&self, i: usize) -> f32 {
        let place = self.place(i);
        let first = |place: Rect| self.spans.iter().find(|s| inside(s, &place));
        place.and_then(first).map_or(0., |s| s.font_size)
    }

    /// The texts with an open sentence at the end of the page: the last one, and the last one in letters
    /// as large as those of the page, if nothing but notes, captions, tables and pictures stand below it.
    fn feet(&self) -> Vec<Foot> {
        let (mut feet, mut body, mut lines) = (Vec::new(), None, None);
        let texts = self.blocks.clone().rev().filter(|&i| !beside(self, i));
        for i in texts.take(MOST) {
            let Some(words) = self.text(i) else {
                break;
            };
            let body = *body.get_or_insert_with(|| self.body());
            let size = if ends_sentence(words) {
                self.size(i)
            } else {
                let lines: &Vec<_> = lines.get_or_insert_with(|| printed(self.spans));
                let Some(text) = self.end(lines, words) else {
                    // What is said of a note does not end the look.
                    if self.size(i) > 0.93 * body {
                        break;
                    }
                    continue;
                };
                let size = text.size();
                if size > 0.93 * body || feet.is_empty() {
                    feet.push(Foot { block: i, text });
                }
                size
            };
            if size > 0.93 * body {
                break;
            }
        }
        feet
    }

    /// A grid spanning both columns establishes the reading order at
    /// the top of the page. Don't pull the start of just one column
    /// above the grid and leave its neighbour behind.
    fn spans_columns(&self, head: usize) -> bool {
        let Some(column) = self.place(head) else {
            return false;
        };
        let table = |i: usize| matches!(self.doc.blocks[i].kind, Kind::Table | Kind::TableHeader);
        let Some(grid) = (self.blocks.start..head).find_map(|i| {
            if !table(i) {
                return None;
            }
            let rect = self.place(i)?;
            (rect.width > 1.5 * column.width && rect.x < column.right() && rect.right() > column.x)
                .then_some(rect)
        }) else {
            return false;
        };
        (head + 1..self.blocks.end).take(MOST).any(|i| {
            self.text(i).is_some_and(long)
                && self.place(i).is_some_and(|other| {
                    let beside = other.x >= column.right() || other.right() <= column.x;
                    beside
                        && other.x < grid.right()
                        && other.right() > grid.x
                        && other.y < column.y + column.height
                        && column.y < other.y + other.height
                })
        })
    }

    /// The text at the head of the page in which the open sentence of another page goes on.
    fn head(&self, lines: &[Line<'a>], foot: &Foot) -> Option<usize> {
        let texts = self.blocks.clone().filter(|&i| !beside(self, i));
        for i in texts.take(MOST) {
            let words = self.text(i).filter(|words| !words.starts_with("- "))?;
            let text = self.start(lines, i)?;
            if text.size() > 0.93 * foot.text.size() {
                return (label(words).is_none()
                    && foot.text.turns_over(&text)
                    && !self.spans_columns(i))
                .then_some(i);
            }
        }
        None
    }
}

/// The words of a line, which can be read from the right.
fn words(spans: &[&TextSpan]) -> String {
    let mut line = String::new();
    let mut last: Option<Rect> = None;
    let mut add = |s: &TextSpan| {
        let gap = |a: Rect| (s.bbox.x - a.right()).max(a.x - s.bbox.right());
        if last.is_some_and(|last| gap(last) > 0.15 * s.font_size) {
            line.push(' ');
        }
        line.push_str(&s.text);
        last = Some(s.bbox);
    };
    if spans.iter().any(|s| s.text.contains(right_to_left)) {
        spans.iter().rev().for_each(|s| add(s));
    } else {
        spans.iter().for_each(|s| add(s));
    }
    line
}

fn before_last_word(text: &str) -> &str {
    let text = text.trim_end();
    text.rsplit_once(char::is_whitespace)
        .map_or("", |(before, _)| before)
}

/// The runs of a line of one column, from left to right.
type Line<'a> = Vec<&'a TextSpan>;

/// The printed lines of a page, from the top. The columns of a page can stand at other heights, so a run
/// goes on with the line that ends right before it, and the blank between two columns parts two lines.
fn printed(spans: &[TextSpan]) -> Vec<Line<'_>> {
    // The height of the shelves on which the ends of the lines lie, and how many of them are looked at.
    const SHELF: f32 = 4.;
    const SHELVES: usize = 32;
    const ENDS: usize = 16;
    let ink = |s: &&TextSpan| {
        let b = &s.bbox;
        let numbers = [b.x, b.y, b.width, b.height, s.font_size];
        !s.text.trim().is_empty()
            && (s.rotation_degrees == 0. && s.wmode == 0)
            && numbers.iter().all(|v| v.is_finite())
            && (b.height > 0. && s.font_size > 0.)
    };
    let mut runs: Line = spans.iter().filter(ink).collect();
    runs.sort_by(|a, b| a.bbox.x.total_cmp(&b.bbox.x));
    let mut lines: Vec<Line> = Vec::new();
    let mut ends: HashMap<i64, VecDeque<usize>> = HashMap::new();
    for run in runs {
        let place = &run.bbox;
        let shelves = || {
            let (from, to) = (place.y / SHELF, (place.y + place.height) / SHELF);
            (from as i64..=to as i64).take(SHELVES)
        };
        let begin = sides(run).0;
        let goes_on = |line: &usize| {
            let last = lines[*line][lines[*line].len() - 1];
            let gutter = GUTTER * last.font_size.max(run.font_size);
            same_line(&last.bbox, place) && begin - sides(last).1 < gutter
        };
        let near = shelves().filter_map(|shelf| ends.get(&shelf)).flatten();
        let line = near.copied().find(goes_on).unwrap_or_else(|| {
            lines.push(Vec::new());
            lines.len() - 1
        });
        lines[line].push(run);
        for shelf in shelves() {
            let ends = ends.entry(shelf).or_default();
            if !ends.contains(&line) {
                ends.push_front(line);
                ends.truncate(ENDS);
            }
        }
    }
    let height = |line: &Line| longest(line).map_or(0., |s| s.bbox.y);
    lines.sort_by(|a, b| height(b).total_cmp(&height(a)));
    lines
}

/// The left and the right end of the letters of a run. Its blanks can reach into the next column.
fn sides(run: &TextSpan) -> (f32, f32) {
    let (left, right) = (run.bbox.x, run.bbox.right());
    let blank = |c: &char| c.is_whitespace();
    let count = run.text.chars().count();
    let (before, behind) = (
        run.text.chars().take_while(blank).count(),
        run.text.chars().rev().take_while(blank).count(),
    );
    if before + behind == 0 || before + behind >= count {
        return (left, right);
    }
    // Without the places of its letters each of them has the same width.
    let known = run.char_x_offsets.len() == count;
    let place = |at: usize| match known {
        true => run.char_x_offsets[at],
        false => left + (right - left) * at as f32 / count as f32,
    };
    let end = if behind > 0 {
        place(count - behind)
    } else {
        right
    };
    (place(before).max(left), end.min(right))
}

fn longest<'a>(line: &[&'a TextSpan]) -> Option<&'a TextSpan> {
    line.iter().copied().max_by_key(|s| s.text.len())
}

/// A line of a column with the next ones in it, of those in letters as large as its own.
fn column<'r, 'a: 'r>(next: impl Iterator<Item = &'r Line<'a>>, line: Line<'a>) -> Vec<Line<'a>> {
    let sides = |line: &Line| {
        let left = line.iter().map(|s| sides(s).0).fold(f32::MAX, f32::min);
        let right = line.iter().map(|s| sides(s).1);
        (left, right.fold(f32::MIN, f32::max))
    };
    let size = |line: &Line| longest(line).map_or(0., |s| s.font_size);
    let ((from, to), em) = (sides(&line), size(&line));
    let below = |line: &&Line| {
        let (left, right) = sides(line);
        let shared = right.min(to) - left.max(from);
        shared > 0.5 * (right - left).min(to - from) && (size(line) - em).abs() < 0.07 * em
    };
    let next: Vec<_> = next.filter(below).take(LINES).cloned().collect();
    std::iter::once(line).chain(next).collect()
}

fn lined(lines: &[Line]) -> Text {
    Text::of(lines.iter().map(|line| line.iter().map(|s| Run::of(s))))
}

/// The words of a block that a sentence can run through: a text, and no program or table.
fn text(doc: &Document, i: usize) -> Option<&str> {
    let block = doc.blocks.get(i)?;
    let text = doc.content.get(block.start..block.end)?;
    let plain = block.kind == Kind::Text && block.reading.is_none();
    (plain && !text.is_empty() && !text.starts_with(['`', '|', '<', '#'])).then_some(text)
}

fn long(text: &str) -> bool {
    text.chars()
        .filter(|c| c.is_alphabetic())
        .nth(LABEL)
        .is_some()
}

/// Whether a block is none of the running text: a table, a picture, a caption or the words of a picture.
fn beside(page: &Page, i: usize) -> bool {
    use Kind::{Caption, Image, Table, TableHeader, TableRow};
    let kind = page.doc.blocks[i].kind;
    let words = |text: &str| !long(text) && !ends_sentence(text) || label(text).is_some();
    matches!(kind, Caption | Image | Table | TableHeader | TableRow)
        || page.text(i).is_some_and(words)
}

/// Whether the middle of a run stands in this place.
fn inside(s: &TextSpan, place: &Rect) -> bool {
    let (x, y) = (
        s.bbox.x + 0.5 * s.bbox.width,
        s.bbox.y + 0.5 * s.bbox.height,
    );
    (place.x..=place.right()).contains(&x) && (place.y..=place.y + place.height).contains(&y)
}

/// Brings the halves of each paragraph together, and tells where the first ones stand then.
fn gather(doc: &mut Document, halves: Vec<(usize, usize)>) -> Vec<usize> {
    let page = |block: Option<&Block>| match block?.source {
        Source::Page { page } => Some(page),
        _ => None,
    };
    if halves.is_empty() {
        return Vec::new();
    }
    let mut order: Vec<usize> = (0..doc.blocks.len()).collect();
    // The number of the block that has had these signs behind it.
    let mut gaps = order.clone();
    let (mut open, mut head) = (Vec::new(), None);
    for (a, b) in halves {
        let own = page(doc.blocks.get(a));
        let first = (a..=b).find(|&i| page(doc.blocks.get(i)) != own);
        let Some(first) = first.filter(|_| b < order.len()) else {
            continue;
        };
        let next = page(doc.blocks.get(first));
        let follows = own.zip(next).is_some_and(|(a, b)| a + 1 == b);
        // A half that stands at the head of its page for another paragraph cannot go to its foot.
        let taken = head.is_some_and(|(half, at)| half == a && at + 1 != first);
        if !follows || taken || text(doc, a).is_none() || text(doc, b).is_none() {
            continue;
        }
        // A run of numbered footnotes below the first half belongs
        // after the sentence. Move only the continuation, leaving each
        // note's source page and box intact. A third page needs its own edge.
        let footnote = |i| {
            let Some(mark) = text(doc, i).and_then(|s| s.split_whitespace().next()) else {
                return false;
            };
            let n = mark.trim_matches(['(', ')', '.', '[', ']']);
            (1..=3).contains(&n.len()) && n.bytes().all(|c| c.is_ascii_digit())
        };
        if first > a + 1 && first == b && (a + 1..first).all(footnote) {
            order[a + 1..=b].rotate_right(1);
            open.push(a);
            head = Some((b, a + 1));
            continue;
        }
        if head.is_none_or(|(half, _)| half != a) {
            for list in [&mut order, &mut gaps] {
                list[a..first].rotate_left(1);
            }
            if first - a > 1 {
                gaps.swap(first - 2, first - 1);
            }
        }
        for list in [&mut order, &mut gaps] {
            list[first..=b].rotate_right(1);
        }
        gaps.swap(first, b);
        head = Some((b, first));
        open.push(first - 1);
    }
    if order.iter().enumerate().any(|(new, &old)| new != old) {
        arrange(doc, &order, &gaps);
    }
    open
}

/// Writes the blocks in another order, with the signs behind each that `gaps` tells by the number of a
/// block. A table stays in one piece.
fn arrange(doc: &mut Document, order: &[usize], gaps: &[usize]) {
    let content = std::mem::take(&mut doc.content);
    let blocks = std::mem::take(&mut doc.blocks);
    let starts: Vec<usize> = blocks.iter().map(|b| b.start).collect();
    let ends: Vec<usize> = blocks.iter().map(|b| b.end).collect();
    let mut blocks: Vec<Option<Block>> = blocks.into_iter().map(Some).collect();
    let mut places = vec![0; order.len()];
    doc.content.reserve(content.len());
    doc.content.push_str(&content[..starts[0]]);
    for (new, (&old, &gap)) in order.iter().zip(gaps).enumerate() {
        places[old] = new;
        if let Some(mut block) = blocks[old].take() {
            let start = doc.content.len();
            doc.content.push_str(&content[block.start..block.end]);
            (block.start, block.end) = (start, doc.content.len());
            doc.blocks.push(block);
        }
        let end = starts.get(gap + 1).copied().unwrap_or(content.len());
        doc.content.push_str(&content[ends[gap]..end]);
    }
    let move_range = |start: &mut usize, end: &mut usize| {
        if let Some(&place) = places.get(*start) {
            (*start, *end) = (place, place + (*end - *start));
        }
    };
    for table in &mut doc.tables {
        move_range(&mut table.start_block, &mut table.end_block);
    }
    for reading in &mut doc.readings {
        move_range(&mut reading.start_block, &mut reading.end_block);
    }
    let place = |old: usize| places.get(old).copied().unwrap_or(old);
    let texts = std::mem::take(&mut doc.unescaped).into_iter();
    doc.unescaped = texts.map(|(old, text)| (place(old), text)).collect();
    let fields = &mut doc.metadata.fields;
    if let Some(Value::Object(boxes)) = fields.get_mut("block_boxes") {
        let moved = places.iter().enumerate().filter(|(old, new)| old != *new);
        let moved: Vec<_> = moved
            .map(|(old, new)| (new, boxes.remove(&old.to_string())))
            .collect();
        for (new, value) in moved {
            boxes.extend(value.map(|value| (new.to_string(), value)));
        }
    }
    if let Some(Value::Array(figures)) = fields.get_mut("figure_text") {
        for figure in figures {
            let index = figure.get_mut("block_index");
            if let Some((index, old)) = index.and_then(|i| i.as_u64().map(|old| (i, old))) {
                *index = place(old as usize).into();
            }
        }
    }
}
