//! Cells of a table that hold the texts of two columns.
//!
//! Neighbours in a crowded row can stand as close together as two words. The row is then read with one
//! cell over both columns, or with an empty one beside it. The printed line still has the gap between
//! them, just where the other rows have the edge of a column: the words behind it begin or end where
//! the cells of the next column do. In a title over the columns, or in a sentence, they do not.
use super::{
    compose::{Body, Part},
    paint,
};
use crate::pdf_evidence::right_to_left;
use doctwill_core::{Merge, Shown, is_currency};
use doctwill_pdf::layout::TextSpan;
use std::{
    cell::OnceCell,
    collections::{HashMap, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    ops::{Range, RangeInclusive},
};

/// The narrowest gap between two cells, in the size of the type.
const GAP: f32 = 0.45;
/// How much wider than a blank of its font, and than the other blanks of its text, it is.
const WIDER: f32 = 1.5;
/// The widest blank between two words in the size of the type, the one of a typewriter, whose letters
/// all have the same width, and the one between ideographs.
const BLANK: f32 = 0.35;
const TYPED: f32 = 0.6;
const SQUARE: f32 = 1.;
/// A gap that is no blank, wherever the words behind it begin.
const CLEAR: f32 = 0.9;
/// Letters of one word that lie so far from each other were not found where they stand.
const APART: f32 = 0.5;
/// The narrowest room between the letters of a text that is spaced out.
const SPACED: f32 = 0.1;
/// How far the edges of a column lie apart at most, in the size of the type.
const NEAR: f32 = 0.1;
/// Lines from one row of a table to the next one.
const REACH: usize = 40;
/// Places of the same word that are looked at for one row, and lines where the table can begin.
const PLACES: usize = 64;
const STARTS: usize = 8;
/// Columns that one text can cover.
const COLUMNS: usize = 64;

/// A printed word.
struct Word {
    x0: f32,
    x1: f32,
    /// Where its last letter or digit ends: numbers in brackets stand out over the others.
    end: f32,
    em: f32,
    /// Where its letters begin in those of the line.
    at: usize,
    /// The number of its font, and the usual blank before it, in the size of the type.
    face: usize,
    blank: f32,
    /// The room between its letters, all together, and how many they are.
    spaced: f32,
    letters: usize,
}

impl Word {
    /// The room behind each letter, if they are spaced out. The blank beside the word is as much wider.
    fn space(&self) -> f32 {
        let space = self.spaced / (self.letters.max(2) - 1) as f32;
        if space > SPACED * self.em { space } else { 0. }
    }
}

/// A word on its way into a line: its baseline, its letters, and whether a blank stands before and
/// behind it.
type Loose = (f32, Word, String, bool, bool);

/// The letters of a font that were seen, a bit for each one, and the narrowest and the widest of them.
#[derive(Default)]
struct Widths {
    seen: u64,
    least: f32,
    most: f32,
}

impl Widths {
    fn add(&mut self, c: char, width: f32) {
        // Ideographs are as wide as a square in every font.
        if !c.is_alphabetic() || width > 0.8 {
            return;
        }
        let first = self.seen == 0;
        self.least = if first { width } else { width.min(self.least) };
        self.most = if first { width } else { width.max(self.most) };
        self.seen |= 1 << (c as u32 % 64);
    }

    /// Whether all letters have one width, as those of a typewriter.
    fn typed(&self) -> bool {
        self.seen.count_ones() > 4 && self.most - self.least < 0.03
    }
}

/// A printed line.
#[derive(Default)]
struct Line {
    y: f32,
    letters: String,
    words: Vec<Word>,
}

/// The printed lines of a page, from the top, with the places of each word in them.
#[derive(Default)]
struct Lines {
    lines: Vec<Line>,
    words: HashMap<u64, Vec<(usize, usize)>>,
}

/// The text of a page as it is printed. Few pages have a table that asks for it.
pub(super) struct Printed<'a> {
    spans: &'a [TextSpan],
    lines: OnceCell<Lines>,
    bands: &'a [crate::pdf_sheet::Area],
    markers: &'a [crate::pdf_sheet::Marker],
}

/// A row of a table on the page: its line, and the words of its first cells, by their columns.
struct Placed {
    line: usize,
    cells: Vec<(usize, Range<usize>)>,
}

/// Where the cells of a column stand: their left ends, their right ends and their middles, and the
/// ends of the cells before them with their left ends, each in order.
#[derive(Default)]
struct Column {
    from: Vec<f32>,
    to: Vec<f32>,
    middle: Vec<f32>,
    before: Vec<f32>,
    behind: Vec<f32>,
    /// Whether most of them are only a sign.
    signs: bool,
}

/// A sign that belongs to the letters of a text. The marks of a style do not, and neither do dots,
/// which lead from a label to its value.
fn counts(c: char) -> bool {
    !c.is_whitespace() && !matches!(c, '*' | '\\' | '`' | '.' | '…' | '·')
}

fn hashed(word: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    word.hash(&mut hasher);
    hasher.finish()
}

/// The places of the letters of a run, if they are known. The library looks them up by their signs, and
/// can find some letters of the last word in the column before. That word ends with the box of its run.
fn places(span: &TextSpan, em: f32) -> Option<Vec<(f32, f32)>> {
    let mut places = paint::edges(span, None)?.to_vec();
    let letters = span.text.chars().rev().take_while(|c| !c.is_whitespace());
    let word = letters.count();
    let from = places.len() - word;
    let word = &mut places[from..];
    // The letters of a word that is spaced out all stand apart.
    let apart = |w: &&[(f32, f32)]| (w[1].0 - w[0].1).abs() > APART * em;
    let jumps = word.windows(2).filter(apart).count();
    let end = word.last().map_or(f32::MAX, |p| p.1);
    let whole = (end - span.bbox.x - span.bbox.width).abs() < APART * em;
    if whole && jumps > 0 && 2 * jumps < word.len() {
        let mut right = end;
        for place in word.iter_mut().rev() {
            let left = right - (place.1 - place.0);
            *place = (left, right);
            right = left;
        }
    }
    Some(places)
}

/// The words of a cell without the signs that do not count.
fn words(text: &str) -> Vec<String> {
    let words = text.split_whitespace().flat_map(|w| w.split("<br>"));
    let words = words.map(|word| word.chars().filter(|&c| counts(c)).collect::<String>());
    words.filter(|word| !word.is_empty()).collect()
}

impl Lines {
    fn of(spans: &[TextSpan]) -> Self {
        let mut words: Vec<Loose> = Vec::new();
        let mut faces: HashMap<&str, usize> = HashMap::new();
        let mut widths: Vec<Widths> = Vec::new();
        for span in spans
            .iter()
            .filter(|s| s.rotation_degrees == 0. && s.wmode == 0)
        {
            let em = paint::size(span);
            let face = faces.len();
            let face = *faces.entry(&span.font_name).or_insert(face);
            widths.resize_with(faces.len(), Widths::default);
            let edges = places(span, em);
            let count = span.text.chars().count().max(1) as f32;
            let place = |n: usize| match edges.as_ref().and_then(|edges| edges.get(n)) {
                Some(&edge) => edge,
                None => {
                    let step = span.bbox.width / count;
                    (
                        span.bbox.x + step * n as f32,
                        span.bbox.x + step * (n + 1) as f32,
                    )
                }
            };
            let (mut open, mut blank) = (false, 0.);
            for (n, c) in span.text.chars().enumerate() {
                if c.is_whitespace() {
                    blank = if c == '\u{3000}' { SQUARE } else { blank };
                    if let Some(word) = words.last_mut().filter(|_| open) {
                        word.4 = true;
                    }
                    open = false;
                    continue;
                }
                let (x0, x1) = place(n);
                if edges.is_some() {
                    widths[face].add(c, (x1 - x0) / em);
                }
                if !open {
                    let word = Word {
                        x0,
                        x1,
                        end: x1,
                        em,
                        at: 0,
                        face,
                        blank,
                        spaced: 0.,
                        letters: 0,
                    };
                    words.push((span.bbox.y, word, String::new(), n > 0, false));
                    (open, blank) = (true, 0.);
                }
                if let Some((_, word, letters, ..)) = words.last_mut() {
                    word.spaced += (x0 - word.x1).max(0.);
                    word.letters += 1;
                    word.x1 = word.x1.max(x1);
                    if c.is_alphanumeric() {
                        word.end = x1;
                    }
                    letters.extend(Some(c).filter(|&c| counts(c)));
                }
            }
        }
        words.retain(|(y, word, letters, ..)| {
            !letters.is_empty() && [*y, word.x0, word.x1].iter().all(|v| v.is_finite())
        });
        words.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut out = Self::default();
        let mut line: Vec<Loose> = Vec::new();
        for word in words {
            if (line.first()).is_some_and(|first| first.0 - word.0 > 0.35 * first.1.em) {
                out.line(std::mem::take(&mut line));
            }
            line.push(word);
        }
        out.line(line);
        out.blanks(&widths);
        out
    }

    /// Finds out how wide the blanks of each font are on this page.
    fn blanks(&mut self, widths: &[Widths]) {
        let mut all: Vec<Vec<f32>> = vec![Vec::new(); widths.len()];
        for line in &self.lines {
            for pair in line.words.windows(2).filter(|w| w[0].face == w[1].face) {
                all[pair[1].face].push((pair[1].x0 - pair[0].x1) / pair[1].em);
            }
        }
        // The gaps between the cells of tables are among them, so that the lower quarter tells.
        let usual = all.iter_mut().zip(widths).map(|(gaps, widths)| {
            if widths.typed() {
                return TYPED;
            }
            let at = gaps.len() / 4;
            let known = gaps.len() >= 8;
            let own = known.then(|| *gaps.select_nth_unstable_by(at, f32::total_cmp).1);
            own.unwrap_or(0.).min(BLANK)
        });
        let usual: Vec<f32> = usual.collect();
        for word in self.lines.iter_mut().flat_map(|line| &mut line.words) {
            word.blank = word.blank.max(usual[word.face]);
        }
    }

    /// Adds a line with these words. Runs that touch each other are one word.
    fn line(&mut self, mut words: Vec<Loose>) {
        words.sort_by(|a, b| a.1.x0.total_cmp(&b.1.x0));
        let mut line = Line {
            y: words.first().map_or(0., |w| w.0),
            ..Line::default()
        };
        let mut blank = true;
        for (_, mut word, letters, before, behind) in words {
            match line.words.last_mut() {
                Some(last) if !blank && !before && word.x0 - last.x1 <= 0.15 * word.em => {
                    last.x1 = last.x1.max(word.x1);
                    last.end = word.end;
                    last.spaced += word.spaced;
                    last.letters += word.letters;
                }
                _ => {
                    word.at = line.letters.len();
                    line.words.push(word);
                }
            }
            line.letters.push_str(&letters);
            blank = behind;
        }
        let at = self.lines.len();
        for (n, word) in line.words.iter().enumerate() {
            let end = line.words.get(n + 1).map_or(line.letters.len(), |w| w.at);
            let key = hashed(&line.letters[word.at..end]);
            self.words.entry(key).or_default().push((at, n));
        }
        self.lines.push(line);
    }

    /// The letters of a word.
    fn letters(&self, line: usize, word: usize) -> &str {
        let line = &self.lines[line];
        let end = line
            .words
            .get(word + 1)
            .map_or(line.letters.len(), |w| w.at);
        &line.letters[line.words[word].at..end]
    }

    /// The words from the one at `from` on whose letters are these.
    fn cell(&self, line: usize, from: usize, cell: &[String]) -> Option<Range<usize>> {
        let line = &self.lines[line];
        let mut at = line.words.get(from)?.at;
        for word in cell {
            at = line.letters[at..]
                .starts_with(word.as_str())
                .then(|| at + word.len())?;
        }
        let to = from + line.words[from..].partition_point(|w| w.at < at);
        let end = line.words.get(to).map_or(line.letters.len(), |w| w.at);
        (end == at).then_some(from..to)
    }

    /// The first line from `from` on that has a row, or as many of its first cells as any has.
    fn row(&self, row: &[(usize, Vec<String>)], lines: Range<usize>) -> Option<Placed> {
        let places = self.words.get(&hashed(row.first()?.1.first()?))?;
        let from = places.partition_point(|p| p.0 < lines.start);
        let near = places[from..].iter().take_while(|p| p.0 < lines.end);
        let mut best: Option<Placed> = None;
        for &(line, word) in near.take(PLACES) {
            let mut at = word;
            let mut cells = Vec::with_capacity(row.len());
            for (column, cell) in row {
                let Some(found) = self.cell(line, at, cell) else {
                    break;
                };
                at = found.end;
                cells.push((*column, found));
            }
            if cells.len() == row.len() {
                return Some(Placed { line, cells });
            }
            if cells.len() > best.as_ref().map_or(1, |b| b.cells.len()) {
                best = Some(Placed { line, cells });
            }
        }
        best
    }

    /// The rows of a table on the page, where they stand one below the other.
    fn rows(&self, rows: &[Vec<(usize, Vec<String>)>]) -> Vec<Option<Placed>> {
        let mut best: (usize, Vec<Option<Placed>>) = (0, Vec::new());
        let mut from = 0;
        for _ in 0..STARTS {
            let (mut found, mut count) = (Vec::with_capacity(rows.len()), 0);
            let (mut next, mut first) = (from, None);
            for row in rows {
                let end = first.map_or(self.lines.len(), |_| next + REACH);
                // The first cell can go over several lines, or have a raised mark.
                let rest = || self.row(row.get(1..).filter(|rest| rest.len() > 1)?, next..end);
                let placed = self.row(row, next..end).or_else(rest);
                if let Some(placed) = &placed {
                    next = placed.line + 1;
                    first.get_or_insert(placed.line);
                    count += 1;
                }
                found.push(placed);
            }
            if count > best.0 {
                best = (count, found);
            }
            let wanted = rows.iter().filter(|row| !row.is_empty()).count();
            let Some(first) = first.filter(|_| 2 * best.0 < wanted) else {
                break;
            };
            from = first + 1;
        }
        best.1
    }
}

impl Column {
    fn sort(&mut self) {
        let all = [
            &mut self.from,
            &mut self.to,
            &mut self.middle,
            &mut self.before,
            &mut self.behind,
        ];
        all.into_iter().for_each(|v| v.sort_by(f32::total_cmp));
    }

    /// How many rows have a cell that begins at a place, or ends there, or has its middle there, if they
    /// are most.
    fn begins(&self, x: f32, near: f32) -> usize {
        most(&self.from, x, near)
    }

    fn ends(&self, x: f32, near: f32) -> usize {
        most(&self.to, x, near)
    }

    fn centred(&self, (from, to): (f32, f32), near: f32) -> usize {
        most(&self.middle, (from + to) / 2., near)
    }

    fn stands(&self, place: (f32, f32), near: f32) -> usize {
        (self.begins(place.0, near))
            .max(self.ends(place.1, near))
            .max(self.centred(place, near))
    }

    /// How many rows have nothing in a part of this gap before their cells, if they are most, two at least.
    fn opens(&self, (from, to): (f32, f32)) -> usize {
        // A cell that begins before the gap opens has its neighbour before it too, so that no row
        // counts twice.
        let early = self.behind.partition_point(|&x| x <= from + 1.);
        let late = self.before.len() - self.before.partition_point(|&x| x < to - 1.);
        let own = self.behind.len().saturating_sub(early + late);
        let most = own >= 2 && 2 * own >= 3 * (self.behind.len() - own);
        if most { own } else { 0 }
    }

    /// Whether the cells of most rows begin before a place.
    fn begins_before(&self, x: f32) -> bool {
        2 * self.from.partition_point(|&p| p < x) > self.from.len()
    }
}

/// How many of these places are the same as this one, if they are most of them, three at least.
fn most(places: &[f32], x: f32, near: f32) -> usize {
    let first = places.partition_point(|&p| p < x - near);
    let own = places[first..].partition_point(|&p| p <= x + near);
    let most = own >= 3 && 2 * own >= 3 * (places.len() - own);
    if most { own } else { 0 }
}

/// The two parts of the text of a cell, the first one with so many of its letters.
fn cut(text: &str, letters: usize) -> Option<(String, String)> {
    // A text that is bold as a whole has bold parts.
    let stars = text.len() - text.trim_start_matches('*').len();
    let (mark, inner) = text.split_at(stars);
    let whole = (1..=3).contains(&stars)
        && (inner.strip_suffix(mark)).is_some_and(|inner| !inner.contains('*'));
    let inner = if whole {
        &inner[..inner.len() - stars]
    } else {
        text
    };
    let mark = if whole { mark } else { "" };
    let mut count = 0;
    let next = inner.char_indices().find(|&(_, c)| {
        count += if counts(c) { c.len_utf8() } else { 0 };
        count > letters
    });
    let (front, back) = inner.split_at(next?.0);
    let at = front.rfind(char::is_whitespace)?;
    let (front, rest) = front.split_at(at);
    let back = format!("{}{back}", rest.trim_start());
    let same = front
        .chars()
        .filter(|&c| counts(c))
        .map(char::len_utf8)
        .sum::<usize>()
        == letters;
    // A mark that is open where the text is cut would stay open.
    let even = |part: &str| {
        let runs = part.split(|c| c != '*').map(str::len);
        runs.fold(0, |odd, run| odd ^ run & 3) == 0
    };
    let (front, back) = (front.trim(), back.trim());
    (same && !front.is_empty() && even(front)).then(|| {
        (
            format!("{mark}{front}{mark}"),
            format!("{mark}{back}{mark}"),
        )
    })
}

/// A cell that can hold several texts: its row, its columns without a text of their own, and the one
/// where its own text stands now.
struct Wide {
    row: usize,
    free: RangeInclusive<usize>,
    own: usize,
    merge: Option<usize>,
}

/// The cells with some words and a place without text beside them.
fn wide(rows: &[Vec<String>], merges: &[Merge]) -> Vec<Wide> {
    // The places that merged cells cover. The first one has the text of the cell.
    let mut covered: HashMap<(usize, usize), usize> = HashMap::new();
    let mut heads: HashMap<(usize, usize), usize> = HashMap::new();
    for (n, m) in merges.iter().enumerate() {
        heads.insert((m.row - 1, m.column - 1), n);
        for row in m.row - 1..m.row - 1 + m.rowspan {
            for column in m.column - 1..m.column - 1 + m.colspan {
                if (row, column) != (m.row - 1, m.column - 1) {
                    covered.insert((row, column), n);
                }
            }
        }
    }
    let mut out = Vec::new();
    for (n, row) in rows.iter().enumerate() {
        for (own, text) in row.iter().enumerate() {
            // The first word of a text that is written from the right stands last on its line.
            if text.split_whitespace().nth(1).is_none() || text.contains(right_to_left) {
                continue;
            }
            let merge = heads.get(&(n, own)).copied();
            if merge.is_some_and(|m| merges[m].rowspan > 1) {
                continue;
            }
            let open = |&column: &usize| {
                let by = covered.get(&(n, column));
                row[column].trim().is_empty() && by.is_none_or(|by| Some(*by) == merge)
            };
            let after = (own + 1..row.len()).take(COLUMNS).take_while(open).count();
            let before = (0..own).rev().take(COLUMNS).take_while(open).count();
            if after + before > 0 {
                out.push(Wide {
                    row: n,
                    free: own - before..=own + after,
                    own,
                    merge,
                });
            }
        }
    }
    out
}

/// A count with its share or a lot with its price. A range, a parenthesized
/// note and groups of digits that form one number all stay together.
fn pair(text: &str) -> Option<usize> {
    if text.len() > 64 || !text.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let at = text.find(char::is_whitespace)?;
    let (left, right) = (&text[..at], text[at..].trim_start());
    let digit = |c: char| c.is_ascii_digit();
    let prefix = right.trim_end_matches(|c: char| digit(c) || matches!(c, '.' | ','));
    let decimal = right
        .rsplit_once(['.', ','])
        .is_some_and(|(_, digits)| digits.len() == 2);
    let amount =
        right.starts_with(digit) && (right.ends_with('%') || decimal) || is_currency(prefix);
    (amount
        && left.chars().all(digit)
        && !right.contains(char::is_whitespace)
        && Shown::of(right) == Shown::Number
        && Shown::of(text) == Shown::Text)
        .then_some(at)
}

/// Words by column for each row, with the empty cells left out.
fn spelled(rows: &[Vec<String>]) -> Vec<Vec<(usize, Vec<String>)>> {
    rows.iter()
        .map(|row| {
            let cells = row.iter().enumerate().map(|(n, text)| (n, words(text)));
            cells.filter(|(_, words)| !words.is_empty()).collect()
        })
        .collect()
}

impl<'a> Printed<'a> {
    /// A two-column list of descriptions followed by a wider table with
    /// its own dates. Different column sets alone can be tiers of one
    /// header. Require a break in the printed row spacing as well.
    pub fn descriptions(&self, rows: &mut Vec<Vec<String>>) -> Option<(Vec<Vec<String>>, f32)> {
        if rows.len() < 5 || !(3..=COLUMNS).contains(&rows[0].len()) {
            return None;
        }
        let filled = |r: &[String]| {
            r.iter()
                .enumerate()
                .filter(|(_, s)| !s.is_empty())
                .map(|(i, _)| i)
                .collect::<Vec<_>>()
        };
        let leading = filled(&rows[0]);
        let words = |s: &str| s.contains(char::is_alphabetic) && !s.ends_with(['.', '!', '?']);
        if leading.len() != 2 || leading[0] != 0 || !leading.iter().all(|&i| words(&rows[0][i])) {
            return None;
        }
        let labels =
            |r: &&Vec<String>| filled(r) == leading && leading.iter().all(|&i| words(&r[i]));
        let at = rows.iter().take_while(labels).count();
        if at < 2 || at + 2 >= rows.len() {
            return None;
        }
        let names = filled(&rows[at]);
        if names.len() < 3
            || names[0] != 0
            || !words(&rows[at][0])
            || !super::several::years(names[1..].iter().map(|&i| rows[at][i].as_str()))
        {
            return None;
        }
        let data = |r: &Vec<String>| {
            filled(r) == names
                && words(&r[0])
                && names[1..]
                    .iter()
                    .all(|&i| matches!(Shown::of(&r[i]), Shown::Number | Shown::Nothing))
        };
        if !rows[at + 1..].iter().all(data) {
            return None;
        }
        let lines = self.lines.get_or_init(|| Lines::of(self.spans));
        let placed = lines.rows(&spelled(&rows[..at + 3]));
        let line = |i: usize| {
            let row = placed.get(i)?.as_ref()?;
            let expected = if i < at { leading.len() } else { names.len() };
            (row.cells.len() == expected).then_some(&lines.lines[row.line])
        };
        let (above, last, header, first) = (line(at - 2)?, line(at - 1)?, line(at)?, line(at + 1)?);
        let gap = last.y - header.y;
        let pitch = (above.y - last.y).max(header.y - first.y);
        if gap < 1.25 * pitch || gap > 3. * pitch || pitch <= 0. {
            return None;
        }
        let cut = (last.y + header.y) * 0.5;
        let mut prefix: Vec<_> = rows.drain(..at).collect();
        for row in prefix.iter_mut().chain(rows) {
            row.retain(|s| !s.is_empty());
        }
        Some((prefix, cut))
    }

    /// The entire head may have one background, including a title above
    /// the column names. The title can be split across cells of its own.
    /// Require a single printed run centered on the full strip.
    pub fn strip(&self, rows: &mut Vec<Vec<String>>, merges: &mut Vec<Merge>) -> Option<String> {
        let first = rows.first()?;
        let count = first.len();
        if self.bands.is_empty()
            || rows.len() < 5
            || !(4..=COLUMNS).contains(&count)
            || !first.first()?.is_empty()
            || !first.last()?.is_empty()
            || rows.iter().any(|r| r.len() != count)
            || rows[1].iter().any(|s| !s.contains(char::is_alphabetic))
            || merges.iter().any(|m| m.row != 1 || m.rowspan != 1)
            || !rows[2..].iter().all(|r| {
                r[0].contains(char::is_alphabetic)
                    && r[1..].iter().all(|s| Shown::of(s) == Shown::Number)
            })
        {
            return None;
        }
        let title = first
            .iter()
            .filter(|s| !s.is_empty())
            .map(|s| s.trim_matches('*'))
            .collect::<Vec<_>>()
            .join(" ");
        if title.len() > 240
            || title.split_whitespace().count() < 3
            || !title.contains(char::is_alphabetic)
            || title.contains(char::is_numeric)
        {
            return None;
        }
        let mut exact = self.spans.iter().filter(|s| s.text.trim() == title);
        let span = exact.next()?;
        if span.mcid.is_some() || span.is_invisible || exact.next().is_some() {
            return None;
        }
        let lines = self.lines.get_or_init(|| Lines::of(self.spans));
        let placed = lines.rows(&spelled(&rows[..3]));
        let names = placed.get(1)?.as_ref()?;
        let header = &lines.lines[names.line];
        let below = &lines.lines[placed.get(2)?.as_ref()?.line];
        let (left, right) = (header.words.first()?, header.words.last()?);
        let em = left.em;
        if names.cells.len() != count || !(0.7 * em..2.5 * em).contains(&(span.bbox.y - header.y)) {
            return None;
        }
        let centered = self.bands.iter().any(|b| {
            b.x0 <= left.x0
                && b.x1 >= right.x1
                && b.y0 < header.y
                && b.y0 > below.y + 0.4 * em
                && b.y1 > span.bbox.y
                && b.y1 < span.bbox.y + 2.0 * span.font_size
                && (b.x0 + b.x1 - 2. * span.bbox.center().x).abs() < em
        });
        if !centered {
            return None;
        }
        rows.remove(0);
        merges.clear();
        // A pipe table may already have Markdown emphasis on the names.
        // Only remove the markers that were absent on the printed line.
        for name in &mut rows[0] {
            if let Some(plain) = name.strip_prefix("**").and_then(|s| s.strip_suffix("**"))
                && self.spans.iter().any(|s| {
                    !s.is_invisible
                        && (s.bbox.y - header.y).abs() < 0.25 * em
                        && s.text.trim() == plain
                })
            {
                *name = plain.to_string();
            }
        }
        Some(title)
    }

    /// A title on the same baseline as period names can occupy a column
    /// that is empty in every other row. It must center on the whole
    /// table, with the row labels entirely to its left.
    pub fn centered(&self, rows: &mut [Vec<String>]) -> Option<String> {
        let first = rows.first()?;
        if rows.len() < 4 || !(3..=COLUMNS).contains(&first.len()) {
            return None;
        }
        let at = first.iter().position(|s| !s.is_empty())?;
        let title = &first[at];
        if at > 1
            || title.split_whitespace().count() < 3
            || title.contains(char::is_numeric)
            || !super::several::years(first[at + 1..].iter().map(String::as_str))
            || rows[1..].iter().any(|r| {
                r.len() != first.len()
                    || r[0].is_empty()
                    || at == 1 && !r[at].is_empty()
                    || r[at + 1..].iter().any(|s| Shown::of(s) != Shown::Number)
            })
        {
            return None;
        }
        let lines = self.lines.get_or_init(|| Lines::of(self.spans));
        let placed = lines.rows(&spelled(rows));
        if placed.len() != rows.len() {
            return None;
        }
        let words = |row: &Placed, n: usize| {
            let (_, range) = row.cells.get(n)?;
            let words = &lines.lines[row.line].words[range.clone()];
            Some((words.first()?.x0, words.last()?.x1, words.first()?.em))
        };
        let head = placed[0].as_ref()?;
        let (x0, x1, em) = words(head, 0)?;
        let (mut left, mut right) = (f32::MAX, f32::MIN);
        for row in &placed[1..] {
            let row = row.as_ref()?;
            let (l, end, _) = words(row, 0)?;
            if row.cells.len() != first.len() - at || end + em > x0 || words(row, 1)?.0 < x1 {
                return None;
            }
            left = left.min(l);
            right = right.max(words(row, row.cells.len() - 1)?.1);
        }
        if (x0 + x1 - left - right).abs() > 2. * em {
            return None;
        }
        let caption = std::mem::take(&mut rows[0][at]);
        if at == 1 {
            for row in rows {
                row.remove(at);
            }
        }
        Some(caption)
    }

    /// A single ordinary typewriter space between two parts of a name
    /// is not a column separator just because it repeats in every row.
    pub fn compound_names(&self, rows: &mut [Vec<String>]) -> bool {
        let Some(first) = rows.first() else {
            return false;
        };
        if rows.len() < 4 || !(3..=COLUMNS).contains(&first.len()) {
            return false;
        }
        let word = |s: &String| s.chars().count() >= 2 && s.chars().all(char::is_uppercase);
        let mixed = |r: &Vec<String>| {
            r.len() == first.len()
                && word(&r[0])
                && word(&r[1])
                && r[2..].iter().all(|s| Shown::of(s) == Shown::Number)
        };
        // Two columns of short day and month abbreviations can have
        // exactly the same spacing.
        if !rows.iter().all(mixed)
            || !rows
                .iter()
                .any(|r| r[..2].iter().any(|v| v.chars().count() > 3))
        {
            return false;
        }
        if self
            .spans
            .iter()
            .any(|s| s.mcid.is_some() || s.is_invisible)
        {
            return false;
        }
        let lines = self.lines.get_or_init(|| Lines::of(self.spans));
        let placed = lines.rows(&spelled(rows));
        let aligned = |p: &Option<Placed>| {
            let row = p.as_ref()?;
            let [(0, a), (1, b), (2, c), ..] = row.cells.as_slice() else {
                return None;
            };
            let words = &lines.lines[row.line].words;
            if a.len() != 1 || b.len() != 1 {
                return None;
            }
            let (x, y, z) = (&words[a.start], &words[b.start], &words[c.start]);
            let pitch = (x.x1 - x.x0) / x.letters.max(1) as f32;
            let typed = x.blank >= TYPED && x.face == y.face && pitch > 0.;
            let one = (y.x0 - x.x1 - pitch).abs() < 0.12 * pitch;
            (typed && one && z.x0 - y.x1 > 1.5 * pitch).then_some(())
        };
        if placed.len() != rows.len() || !placed.iter().all(|p| aligned(p).is_some()) {
            return false;
        }
        for r in rows {
            let last = r.remove(1);
            r[0].push(' ');
            r[0].push_str(&last);
        }
        true
    }

    /// A short lowercase continuation can finish a heading, or a label
    /// alongside two amounts. A group title usually has more room above it.
    pub fn wrapped(&self, rows: &mut Vec<Vec<String>>, merges: &[Merge]) -> bool {
        if !merges.is_empty() || rows.len() < 4 {
            return false;
        }
        let filled = |r: &[String]| {
            r.iter()
                .skip(1)
                .filter(|s| Shown::of(s) == Shown::Number)
                .nth(1)
                .is_some()
        };
        let probable = |n: usize| {
            let (above, row) = (&rows[n - 1], &rows[n]);
            let mut cells = row.iter().enumerate().filter(|(_, s)| !s.is_empty());
            let (column, tail) = cells.next()?;
            let top = above.get(column)?;
            let heading = n == 1 && above.iter().all(|s| s.contains(char::is_alphabetic));
            (cells.next().is_none()
                && tail.starts_with(char::is_lowercase)
                && top.contains(char::is_whitespace)
                && top.ends_with(char::is_alphabetic)
                && (heading || column == 0 && filled(above))
                && filled(&rows[n + 1]))
            .then_some((n, column, heading))
        };
        let mut candidates = (1..rows.len() - 1).filter_map(probable).peekable();
        if candidates.peek().is_none() {
            return false;
        }
        let lines = self.lines.get_or_init(|| Lines::of(self.spans));
        let places = lines.rows(&spelled(rows));
        let placed = |n: usize, column: usize| {
            let p = places.get(n)?.as_ref()?;
            let index = p.cells.binary_search_by_key(&column, |(c, _)| *c).ok()?;
            let range = &p.cells[index].1;
            let line = &lines.lines[p.line];
            Some((line, &line.words[range.clone()]))
        };
        let closes = |(n, column, heading): (usize, usize, bool)| {
            let (a, label) = placed(n - 1, column)?;
            let (b, tail) = placed(n, column)?;
            let (c, _) = placed(n + 1, column)?;
            let (first, next) = (label.first()?, tail.first()?);
            let em = first.em;
            let step = a.y - b.y;
            let aligned = (next.x0 - first.x0).abs() < 0.4 * em
                && first.face == next.face
                && (next.em - em).abs() < 0.15 * em;
            let full = if heading {
                let cells = &places[n - 1].as_ref()?.cells;
                cells.len() == rows[n - 1].len()
                    && cells.iter().all(|(k, range)| {
                        placed(n + 1, *k).is_some_and(|(_, word)| {
                            (a.words[range.start].x0 - word[0].x0).abs() < 0.5 * em
                        })
                    })
            } else {
                let (_, second) = placed(n - 1, 1)?;
                second.first()?.x0 - label.last()?.x1 <= 3.0 * em
            };
            let short = (0.7 * em..1.6 * em).contains(&step) && b.y - c.y >= 1.25 * step;
            (aligned && full && short).then_some((n, column))
        };
        let joins: Vec<_> = candidates.filter_map(closes).collect();
        if joins.is_empty() {
            return false;
        }
        let mut joins = joins.into_iter().peekable();
        let mut out: Vec<Vec<String>> = Vec::new();
        for (n, row) in std::mem::take(rows).into_iter().enumerate() {
            if let Some((_, col)) = joins.next_if(|(i, _)| *i == n)
                && let Some(previous) = out.last_mut()
            {
                previous[col].push(' ');
                previous[col].push_str(&row[col]);
            } else {
                out.push(row);
            }
        }
        *rows = out;
        true
    }

    /// Where two sparse columns are filled in only one record, their
    /// names may be the sole independent evidence of the edges. Require
    /// each printed word of that record to align with its own heading.
    pub fn sparse(&self, rows: &mut [Vec<String>], merges: &mut Vec<Merge>) -> bool {
        if rows.len() < 5
            || !(4..=COLUMNS).contains(&rows[0].len())
            || rows.iter().any(|r| r.len() != rows[0].len())
            || !rows.iter().skip(1).any(|r| {
                r.iter()
                    .skip(1)
                    .any(|s| s.contains(char::is_numeric) && s.split_whitespace().nth(2).is_some())
            })
        {
            return false;
        }
        let value = |s: &str| matches!(Shown::of(s), Shown::Number | Shown::Year);
        let term = |s: &str| s.chars().all(char::is_alphabetic);
        let mut requests = Vec::new();
        for c in 1..rows[0].len() {
            let mut records = Vec::new();
            let mut count = 0;
            let mut singles = 0;
            for (n, r) in rows.iter().enumerate().skip(1) {
                let text = &r[c];
                if text.is_empty() {
                    continue;
                }
                if value(text) {
                    singles += 1;
                    continue;
                }
                let fields: Vec<_> = text.split_whitespace().take(7).collect();
                if !(3..=6).contains(&fields.len())
                    || !value(fields[0])
                    || !value(fields[fields.len() - 1])
                    || !fields[1..fields.len() - 1]
                        .iter()
                        .all(|s| term(s) && s.chars().count() > 1)
                    || count > 0 && count != fields.len()
                {
                    records.clear();
                    break;
                }
                count = fields.len();
                records.push(n);
            }
            if records.is_empty() || singles < 3 || records.len() >= singles {
                continue;
            }
            let heading = &rows[0][c];
            let expand = heading.split_whitespace().count() == count;
            let names = if expand {
                heading.split_whitespace().all(term) && merges.is_empty()
            } else {
                c + count <= rows[0].len()
                    && rows[0][c..c + count]
                        .iter()
                        .all(|s| !s.is_empty() && term(s))
                    && rows[1..]
                        .iter()
                        .all(|r| r[c + 1..c + count].iter().all(String::is_empty))
                    && merges.iter().all(|m| {
                        m.column == c + 1
                            && m.colspan == count
                            && m.rowspan == 1
                            && records.binary_search(&(m.row - 1)).is_ok()
                    })
            };
            if names {
                requests.push((c, count, records, expand));
            }
        }
        // The spans stated by a tagged page take precedence.
        if requests.is_empty() || self.spans.iter().any(|s| s.mcid.is_some()) {
            return false;
        }
        let lines = self.lines.get_or_init(|| Lines::of(self.spans));
        let placed = lines.rows(&spelled(rows));
        let mut changed = false;
        for (c, count, records, expand) in requests.into_iter().rev() {
            let locate = |n: usize| {
                let p = placed.get(n)?.as_ref()?;
                let from = p.cells.iter().position(|(k, _)| *k == c)?;
                let last = if n == 0 && !expand {
                    from + count - 1
                } else {
                    from
                };
                let words = p.cells[from].1.start..p.cells.get(last)?.1.end;
                (words.len() == count).then_some(&lines.lines[p.line].words[words])
            };
            let Some(names) = locate(0) else {
                continue;
            };
            let fits = |&n: &usize| {
                let Some(words) = locate(n) else {
                    return false;
                };
                let edges = names.iter().zip(words).all(|(a, b)| {
                    let em = a.em.max(b.em);
                    (a.x0 - b.x0).abs() <= 0.25 * em || (a.x1 - b.x1).abs() <= 0.25 * em
                });
                edges
                    && names.windows(2).zip(words.windows(2)).all(|(h, w)| {
                        let head = (h[1].x0 - h[0].x1) / h[1].em;
                        let body = (w[1].x0 - w[0].x1) / w[1].em;
                        head.min(body) > 0.15 && head.max(body) > 0.5
                    })
            };
            if !records.iter().all(fits) {
                continue;
            }
            let mut next = records.into_iter().peekable();
            for (n, row) in rows.iter_mut().enumerate() {
                let replace = if expand { 1 } else { count };
                if n == 0 && expand || next.next_if_eq(&n).is_some() {
                    let fields: Vec<_> = row[c].split_whitespace().map(str::to_owned).collect();
                    row.splice(c..c + replace, fields);
                } else if expand {
                    row.splice(c + 1..c + 1, (1..count).map(|_| String::new()));
                }
            }
            if !expand {
                merges.clear();
            }
            changed = true;
        }
        changed
    }

    /// Two values under one name, with no wider gap on any row. Require
    /// both edges to repeat down the column and every data row to agree.
    pub fn paired(&self, rows: &mut [Vec<String>], merges: &mut Vec<Merge>) -> bool {
        let Some(first) = rows.first() else {
            return false;
        };
        if !merges.is_empty()
            || rows.len() < 3
            || first.len() > COLUMNS
            || rows.iter().any(|r| r.len() != first.len())
        {
            return false;
        }
        let mut pairs = vec![];
        for (c, text) in first.iter().enumerate().skip(1) {
            let head = usize::from(pair(text).is_none() && super::grow::label(text));
            if rows.len() - head >= 3
                && let Some(cuts) = rows[head..]
                    .iter()
                    .map(|r| pair(&r[c]))
                    .collect::<Option<Vec<_>>>()
            {
                pairs.push((c, head, cuts));
            }
        }
        if pairs.is_empty() {
            return false;
        }
        let lines = self.lines.get_or_init(|| Lines::of(self.spans));
        let placed = lines.rows(&spelled(rows));
        if placed.len() != rows.len() {
            return false;
        }
        let mut added = 0;
        for (column, head, cuts) in pairs {
            let locate = |row: &Option<Placed>| {
                let row = row.as_ref()?;
                let (_, own) = row.cells.iter().find(|(c, _)| *c == column)?;
                let [left, right] = &lines.lines[row.line].words[own.clone()] else {
                    return None;
                };
                (right.x0 - left.x1 >= 0.25 * left.em).then_some([left, right])
            };
            let Some(positions) = placed[head..]
                .iter()
                .map(locate)
                .collect::<Option<Vec<_>>>()
            else {
                continue;
            };
            let aligned = |k: usize, edge: fn(&Word) -> f32| {
                let x = edge(positions[0][k]);
                positions
                    .iter()
                    .all(|p| (edge(p[k]) - x).abs() < 0.2 * p[k].em)
            };
            if !(0..2).all(|k| aligned(k, |w| w.x0) || aligned(k, |w| w.x1)) {
                continue;
            }
            let c = column + added;
            if head == 1 {
                rows[0].insert(c + 1, String::new());
                merges.push(Merge {
                    row: 1,
                    column: c + 1,
                    rowspan: 1,
                    colspan: 2,
                });
            }
            for (row, cut) in rows[head..].iter_mut().zip(cuts) {
                let right = row[c][cut..].trim_start().to_string();
                row[c].truncate(cut);
                row.insert(c + 1, right);
            }
            added += 1;
        }
        added > 0
    }

    pub fn of(spans: &'a [TextSpan]) -> Self {
        let lines = OnceCell::new();
        Self {
            spans,
            lines,
            bands: &[],
            markers: &[],
        }
    }

    pub fn with_sheet(mut self, sheet: Option<&'a crate::pdf_sheet::Sheet>) -> Self {
        if let Some(sheet) = sheet {
            self.bands = sheet.boxes();
            self.markers = &sheet.markers;
        }
        self
    }

    /// A row of words next to route markers can resemble table cells.
    /// Require a distinct marker for every name, and actual connections
    /// between the markers before giving up the inferred columns.
    pub fn diagram(
        &self,
        rows: &[Vec<String>],
    ) -> Option<Vec<(doctwill_pdf::geometry::Rect, String)>> {
        if self.markers.is_empty()
            || !(3..=128).contains(&rows.len())
            || rows
                .iter()
                .any(|r| r.iter().filter(|v| !v.is_empty()).nth(1).is_none())
        {
            return None;
        }
        let cells = rows.iter().flatten().filter(|s| !s.is_empty());
        let n = cells.clone().count();
        if n > self.markers.len() || self.spans.len() * n > 250_000 {
            return None;
        }
        let mut seen = vec![false; self.markers.len()];
        let mut marked = 0;
        let mut names = Vec::new();
        for name in cells {
            if name.len() > 120
                || !name.contains(char::is_alphabetic)
                || name.contains(char::is_numeric)
            {
                return None;
            }
            let mut exact = self.spans.iter().filter(|s| s.text.trim() == name);
            let span = exact.next()?;
            if exact.next().is_some()
                || span.mcid.is_some()
                || span.is_invisible
                || span.rotation_degrees != 0.
            {
                return None;
            }
            let b = span.bbox;
            let em = span.font_size;
            let i = self.markers.iter().position(|m| {
                let p = m.place;
                (0.2 * em..0.9 * em).contains(&p.height)
                    && (0.0..1.5 * em).contains(&(b.x - p.right()))
                    && (p.center().y - b.y - 0.3 * em).abs() < 0.32 * em
            })?;
            if std::mem::replace(&mut seen[i], true) {
                return None;
            }
            marked += usize::from(self.markers[i].linked);
            names.push((b, name.clone()));
        }
        (marked >= 4).then_some(names)
    }

    pub fn with_bands(mut self, bands: &'a [crate::pdf_sheet::Area]) -> Self {
        self.bands = bands;
        self
    }

    /// Gives each column its own text where the rows of a table have two in one cell. Whether there
    /// was such a cell.
    pub fn part(&self, rows: &mut [Vec<String>], merges: &mut Vec<Merge>) -> bool {
        self.given(rows, merges, false)
    }

    /// The same for a table whose walls are drawn. Where one is missing the cell can be meant so.
    pub fn drawn(&self, rows: &mut [Vec<String>], merges: &mut Vec<Merge>) -> bool {
        self.given(rows, merges, true)
    }

    fn given(&self, rows: &mut [Vec<String>], merges: &mut Vec<Merge>, walls: bool) -> bool {
        let wide = wide(rows, merges);
        if wide.is_empty() {
            return false;
        }
        let lines = self.lines.get_or_init(|| Lines::of(self.spans));
        let cells = spelled(rows);
        // A form can have cells of dots to write on and nothing else.
        if cells.iter().all(Vec::is_empty) {
            return false;
        }
        let placed = lines.rows(&cells);
        let columns = columns(lines, &placed, rows, merges, &wide);
        // The next row that stands on the page, for each one.
        let mut next = vec![lines.lines.len(); placed.len() + 1];
        for n in (0..placed.len()).rev() {
            next[n] = placed[n].as_ref().map_or(next[n + 1], |p| p.line);
        }
        // How many texts most rows have.
        let mut filled: Vec<usize> = cells.iter().map(Vec::len).filter(|&n| n > 0).collect();
        let middle = filled.len() / 2;
        let usual = *filled.select_nth_unstable(middle).1;
        let mut done: Vec<usize> = Vec::new();
        let mut last = 0;
        let mut seen = 0;
        let mut parted = false;
        for wide in wide {
            // The line before the row, if its own is not known.
            while seen < wide.row {
                last = placed
                    .get(seen)
                    .and_then(Option::as_ref)
                    .map_or(last, |p| p.line + 1);
                seen += 1;
            }
            let own = placed.get(wide.row).and_then(Option::as_ref);
            let own = own.and_then(|p| {
                let cell = p.cells.iter().find(|c| c.0 == wide.own)?;
                Some((p.line, cell.1.clone()))
            });
            let own = own.or_else(|| {
                let (_, words) = cells[wide.row].iter().find(|c| c.0 == wide.own)?;
                let between = last..*next.get(wide.row + 1)?;
                let row = [(wide.own, words.clone())];
                let found =
                    lines.row(&row, between.start..between.end.min(between.start + REACH))?;
                Some((found.line, found.cells.into_iter().next()?.1))
            });
            let Some((line, own)) = own else {
                continue;
            };
            let text = Text {
                lines,
                line,
                words: own,
            };
            if text.spread() {
                continue;
            }
            let clear = if walls && wide.merge.is_some() {
                2.
            } else {
                1.
            } * CLEAR;
            let parts = text.parts(&wide, &columns, clear);
            // A title over many columns can have a gap at one of their edges, but not at half of them.
            // Names over two columns each stand far from each other.
            let covered = wide.merge.map_or(0, |m| merges[m].colspan);
            let clear = || (parts[1..].iter()).all(|&(_, n)| text.gap(n) > CLEAR * text.em(n));
            let few = 2 * parts.len() < covered || 2 * parts.len() == covered && !clear();
            // A title stands alone in its row, from the first column on. A row that is only crowded has as
            // many texts as the others.
            let alone = wide.own == 0 && cells[wide.row].len() == 1;
            if parts.len() < 2 || few || alone && parts.len() < usual && !clear() {
                continue;
            }
            let start = text.word(text.words.start).at;
            let places: Vec<_> = (parts.iter())
                .map(|&(column, n)| (column, text.word(n).at - start))
                .collect();
            if give(&mut rows[wide.row], wide.own, &places) {
                parted = true;
                done.extend(wide.merge);
            }
        }
        done.sort_unstable();
        for merge in done.into_iter().rev() {
            merges.remove(merge);
        }
        parted
    }

    /// The same for the tables of a page that was read as it is painted.
    pub fn parts(&self, parts: &mut Vec<Part>) {
        if !self.markers.is_empty() {
            for i in (0..parts.len()).rev() {
                if let Body::Table(rows, merges) = &parts[i].body
                    && merges.is_empty()
                    && let Some(names) = self.diagram(rows)
                {
                    let labels = names.into_iter().map(|(rect, text)| Part {
                        rect,
                        body: Body::Text(text),
                    });
                    parts.splice(i..=i, labels);
                }
            }
        }
        let mut extra = Vec::new();
        for (n, part) in parts.iter_mut().enumerate() {
            if let Body::Table(rows, merges) = &mut part.body {
                let strip = self.strip(rows, merges);
                self.sparse(rows, merges);
                self.part(rows, merges);
                if merges.is_empty() {
                    self.compound_names(rows);
                }
                self.wrapped(rows, merges);
                if merges.is_empty()
                    && let Some(title) = strip.or_else(|| self.centered(rows))
                {
                    extra.push((
                        n,
                        Part {
                            rect: part.rect,
                            body: Body::Text(title),
                        },
                    ));
                } else if merges.is_empty()
                    && let Some((prefix, cut)) = self.descriptions(rows)
                {
                    let mut rect = part.rect;
                    if cut > rect.y && cut < rect.y + rect.height {
                        let top = rect.y + rect.height;
                        part.rect.height = cut - rect.y;
                        rect.y = cut;
                        rect.height = top - cut;
                    }
                    extra.push((
                        n,
                        Part {
                            rect,
                            body: Body::Table(prefix, vec![]),
                        },
                    ));
                }
                self.paired(rows, merges);
            }
        }
        if !extra.is_empty() {
            let mut extra = extra.into_iter().peekable();
            for (i, part) in std::mem::take(parts).into_iter().enumerate() {
                if let Some((_, before)) = extra.next_if(|(n, _)| *n == i) {
                    parts.push(before);
                }
                parts.push(part);
            }
        }
    }

    /// The same for a table in Markdown.
    pub fn text(&self, table: &str) -> Option<String> {
        let mut rows = super::merged::fields(table);
        let before = rows.clone();
        if !self.part(&mut rows, &mut Vec::new()) {
            return None;
        }
        let mut changed = before.iter().zip(&rows);
        let mut out = String::with_capacity(table.len() + 16);
        for (n, line) in table.lines().enumerate() {
            if n > 0 {
                out.push('\n');
            }
            let own = if n == 1 && super::merged::rule(line) {
                None
            } else {
                changed.next().filter(|(old, new)| old != new)
            };
            match own {
                Some((_, row)) => {
                    let cells: Vec<String> = row.iter().map(|c| c.replace('|', "\\|")).collect();
                    out.push_str(&format!("| {} |", cells.join(" | ")));
                }
                None => out.push_str(line),
            }
        }
        Some(out)
    }
}

/// Where the cells of each column stand. A cell that can hold two texts tells nothing.
fn columns(
    lines: &Lines,
    placed: &[Option<Placed>],
    rows: &[Vec<String>],
    merges: &[Merge],
    wide: &[Wide],
) -> Vec<Column> {
    let count = rows.iter().map(Vec::len).max().unwrap_or(0);
    let mut out: Vec<Column> = std::iter::repeat_with(Column::default)
        .take(count)
        .collect();
    let mut no: std::collections::HashSet<(usize, usize)> =
        wide.iter().map(|w| (w.row, w.own)).collect();
    no.extend(
        merges
            .iter()
            .filter(|m| m.colspan > 1)
            .map(|m| (m.row - 1, m.column - 1)),
    );
    for (n, placed) in placed.iter().enumerate() {
        let Some(placed) = placed else {
            continue;
        };
        let line = &lines.lines[placed.line].words;
        let mut before = None;
        for (column, words) in &placed.cells {
            let (from, to) = (line[words.start].x0, line[words.end - 1].end);
            if no.contains(&(n, *column)) {
                before = None;
                continue;
            }
            let own = &mut out[*column];
            own.from.push(from);
            own.to.push(to);
            own.middle.push((from + to) / 2.);
            if let Some(end) = before {
                own.before.push(end);
                own.behind.push(from);
            }
            before = Some(line[words.end - 1].x1);
        }
    }
    for (n, column) in out.iter_mut().enumerate() {
        column.sort();
        let cells = rows.iter().filter_map(|row| row.get(n));
        let (mut signs, mut all) = (0, 0);
        for cell in cells.filter(|cell| !cell.trim().is_empty()) {
            all += 1;
            signs += usize::from(!cell.contains(char::is_alphanumeric));
        }
        column.signs = signs > 1 && 2 * signs >= all;
    }
    out
}

/// The words of a cell on their line.
struct Text<'a> {
    lines: &'a Lines,
    line: usize,
    words: Range<usize>,
}

impl Text<'_> {
    fn word(&self, n: usize) -> &Word {
        &self.lines.lines[self.line].words[n]
    }

    fn letters(&self, words: Range<usize>) -> impl Iterator<Item = char> {
        let letters = move |n| self.lines.letters(self.line, n).chars();
        words.flat_map(letters)
    }

    /// Whether some words are only signs, as the sign of an item, of a currency or a minus.
    fn sign(&self, words: Range<usize>) -> bool {
        !self.letters(words).any(char::is_alphanumeric)
    }

    /// Whether some words are a number, perhaps with a unit.
    fn number(&self, words: Range<usize>) -> bool {
        let (mut digits, mut letters) = (0, 0);
        for c in self.letters(words) {
            digits += usize::from(c.is_numeric());
            letters += usize::from(c.is_alphabetic());
        }
        digits > 0 && digits >= letters
    }

    /// Whether a word is one of a sentence, not a number or a sign.
    fn spelt(&self, n: usize) -> bool {
        self.letters(n..n + 1).any(char::is_alphabetic) && !self.number(n..n + 1)
    }

    /// Whether a word is a single letter. A word can be set letter by letter.
    fn single(&self, n: usize) -> bool {
        let mut letters = self.letters(n..n + 1);
        letters.next().is_some_and(char::is_alphabetic) && letters.next().is_none()
    }

    /// Whether this is one word whose few ideographs are spread over the cell. The days of a week are more.
    fn spread(&self) -> bool {
        let ideograph = |n: usize| {
            let mut letters = self.letters(n..n + 1);
            letters
                .next()
                .is_some_and(|c| c.is_alphabetic() && c as u32 > 0x2e80)
                && letters.next().is_none()
        };
        self.words.len() < 5 && self.words.clone().all(ideograph)
    }

    /// Whether there is a choice of boxes to tick.
    fn choice(&self) -> bool {
        let boxes = |c: &char| matches!(c, '□' | '☐' | '☑' | '☒' | '▢' | '◻');
        self.letters(self.words.clone())
            .filter(boxes)
            .nth(1)
            .is_some()
    }

    /// The gaps before its words, from the second one on, that are wider than blanks: inside brackets a
    /// blank can be there to be filled in.
    fn gaps(&self) -> Vec<(usize, f32)> {
        let start = self.words.start;
        let mut inside = vec![0i32; self.words.len() + 1];
        let mut open = Vec::new();
        for n in self.words.clone() {
            for c in self.letters(n..n + 1) {
                match c {
                    '(' | '[' | '（' | '【' | '〈' => open.push(n - start),
                    ')' | ']' | '）' | '】' | '〉' => {
                        if let Some(from) = open.pop() {
                            inside[from + 1] += 1;
                            inside[n - start + 1] -= 1;
                        }
                    }
                    _ => (),
                }
            }
        }
        // The blanks of a sentence that is set to a measure can all be wide.
        let mut widths: Vec<f32> = (start + 1..self.words.end)
            .filter(|&n| self.spelt(n - 1) && self.spelt(n))
            .map(|n| self.gap(n))
            .collect();
        let own = if widths.len() > 3 {
            let middle = (widths.len() - 1) / 2;
            let own = *widths.select_nth_unstable_by(middle, f32::total_cmp).1;
            own.min(CLEAR * self.word(start).em)
        } else {
            0.
        };
        let mut out = Vec::new();
        let mut depth = 0;
        for n in self.words.clone() {
            depth += inside[n - start];
            if n > start && depth == 0 {
                let em = self.em(n);
                let blank = own.max(self.word(n).blank * em);
                let width = self.gap(n);
                if width > (GAP * em).max(WIDER * blank) {
                    out.push((n, width));
                }
            }
        }
        out
    }

    /// The gap before a word, without the room that its letters and those before it have between them.
    fn gap(&self, n: usize) -> f32 {
        let (before, own) = (self.word(n - 1), self.word(n));
        own.x0 - before.x1 - before.space() - own.space()
    }

    /// The size of the type at a gap.
    fn em(&self, n: usize) -> f32 {
        self.word(n).em.max(self.word(n - 1).em)
    }

    /// The columns of the texts in a cell, from the left, and the first word of each. One is left if
    /// the cell has no gap at the edge of a column. A gap wider than `wall` is one wherever the others are
    /// empty.
    fn parts(&self, wide: &Wide, columns: &[Column], wall: f32) -> Vec<(usize, usize)> {
        let mut out: Vec<(usize, usize)> = Vec::new();
        let (mut limit, mut end) = (*wide.free.end() + 1, self.words.end);
        // What begins where the cells of its column do has no text of the column before it.
        let start = self.words.start;
        let near = NEAR * self.word(start).em;
        let home = columns[wide.own].begins(self.word(start).x0, near) > 0;
        let from = if home { wide.own } else { *wide.free.start() };
        let choice = OnceCell::new();
        for (n, gap) in self.gaps().into_iter().rev() {
            let em = self.em(n);
            let near = NEAR * em;
            let (before, own) = (self.word(n - 1), self.word(n));
            let place = (own.x0, self.word(end - 1).end);
            // A text goes on behind such a sign and before it, unless the sign is a value of its own.
            let joins = |c: char| "/&,".contains(c);
            let goes_on = self.letters(n - 1..n).last().is_some_and(joins)
                || self.letters(n..n + 1).next().is_some_and(joins);
            // The sign of a currency can stand far before its amount.
            if gap <= CLEAR * em && goes_on || is_currency(self.lines.letters(self.line, n - 1)) {
                continue;
            }
            // The lines of a text that is set to a measure all end at one place.
            let ends = self.number(n..end)
                || (columns[from..limit].iter()).any(|c| c.ends(before.end, near) > 0);
            // No part of a word that is set letter by letter, or of a choice, ends at such a gap.
            // Two amounts side by side are never one text, whatever stands around them.
            let amounts = self.number(n - 1..n) && self.number(n..end) && end - n < 3;
            let wall = if amounts { CLEAR } else { wall };
            let clear = gap > wall * em && !self.single(n - 1) && !self.single(n);
            let rows = |column: usize| {
                let own = &columns[column];
                let next = columns.get(column + 1);
                let edge = (own.begins(place.0, near)).max(own.centred(place, near));
                let edge = if ends {
                    edge.max(own.ends(place.1, near))
                } else {
                    edge
                };
                // A text that ends before the cells of a column begin stands in front of it.
                let open = clear
                    && edge == 0
                    && own.from.first().is_some_and(|&x| x < place.1)
                    && !next.is_some_and(|next| next.begins_before(place.1 - near))
                    && !choice.get_or_init(|| self.choice());
                if open {
                    own.opens((before.x1, place.0))
                } else {
                    edge
                }
            };
            // The column in which most rows have it, and of two like these the first one.
            let best = (from..limit)
                .map(|column| (rows(column), column))
                .filter(|(rows, _)| *rows > 0)
                .max_by_key(|&(rows, column)| (rows, std::cmp::Reverse(column)));
            if let Some((_, column)) = best {
                out.push((column, n));
                (limit, end) = (column, n);
            }
        }
        // Before the first text there has to be a column for the one that is left.
        if out.last().is_some_and(|&(column, _)| column == from) {
            out.pop();
        }
        out.reverse();
        let home = out.first().map_or(wide.own, |&(first, n)| {
            let em = self.em(n);
            let place = (self.word(start).x0, self.word(n - 1).end);
            let stands = |&c: &usize| columns[c].stands(place, NEAR * em) > 0;
            let before = || (from..first).rev().find(stands);
            if wide.own < first {
                wide.own
            } else {
                before().unwrap_or(first - 1)
            }
        });
        out.insert(0, (home, start));
        self.signed(out, columns)
    }

    /// Puts a sign alone back before its text, unless the rows have a column for such signs. A dash can be
    /// a value of its own.
    fn signed(&self, mut parts: Vec<(usize, usize)>, columns: &[Column]) -> Vec<(usize, usize)> {
        let mut n = 0;
        while n + 1 < parts.len() {
            let ((column, from), (next, to)) = (parts[n], parts[n + 1]);
            let end = parts.get(n + 2).map_or(self.words.end, |p| p.1);
            if !self.sign(from..to) || self.sign(to..end) || columns[column].signs {
                n += 1;
                continue;
            }
            parts[n] = (next, from);
            parts.remove(n + 1);
        }
        parts
    }
}

/// Writes the texts of a cell into their columns: the column of each one, from the left, and how many
/// letters of the cell stand before it.
fn give(row: &mut [String], own: usize, parts: &[(usize, usize)]) -> bool {
    // The cell before it can have given a text to the empty column between them.
    let taken = |&(column, _): &(usize, usize)| column != own && !row[column].trim().is_empty();
    let Some(((home, _), parts)) = parts.split_first().filter(|_| !parts.iter().any(taken)) else {
        return false;
    };
    let mut rest = row[own].replace("<br>", " ");
    let mut texts = Vec::with_capacity(parts.len());
    for &(column, letters) in parts.iter().rev() {
        let Some((front, back)) = cut(&rest, letters) else {
            return false;
        };
        texts.push((column, back));
        rest = front;
    }
    row[own].clear();
    row[*home] = rest;
    for (column, text) in texts {
        row[column] = text;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use doctwill_pdf::geometry::Rect;

    /// A run in type of 10 points whose letters have these widths, with some room between them.
    fn set(text: &str, x: f32, y: f32, width: impl Fn(char) -> f32, room: f32) -> TextSpan {
        let widths: Vec<f32> = text.chars().map(width).collect();
        let mut at = x - room;
        let places = widths.iter().map(|w| {
            at += w + room;
            at - w
        });
        TextSpan {
            text: text.into(),
            char_x_offsets: places.collect(),
            bbox: Rect {
                x,
                y,
                width: widths.iter().sum::<f32>() + room * (widths.len() - 1) as f32,
                height: 10.,
            },
            font_size: 10.,
            font_name: "Text".into(),
            char_widths: widths,
            ..Default::default()
        }
    }

    /// Letters that differ in width, as in most fonts. A blank has 2.8 points.
    fn width(c: char) -> f32 {
        match c {
            ' ' | 'i' | 'l' | 'j' | 't' | 'f' | ',' | '.' | '(' | ')' | '/' | '|' => 2.8,
            'm' | 'w' | 'M' | 'W' => 8.,
            _ => 5.,
        }
    }

    fn run(text: &str, x: f32, y: f32) -> TextSpan {
        set(text, x, y, width, 0.)
    }

    /// The same, where the run ends at a place.
    fn ending(text: &str, right: f32, y: f32) -> TextSpan {
        run(text, right - text.chars().map(width).sum::<f32>(), y)
    }

    fn rows(rows: &[&[&str]]) -> Vec<Vec<String>> {
        let row = |row: &&[&str]| row.iter().map(|cell| cell.to_string()).collect();
        rows.iter().map(row).collect()
    }

    fn over(row: usize, column: usize, colspan: usize) -> Merge {
        Merge {
            row,
            column,
            rowspan: 1,
            colspan,
        }
    }

    /// A row of a table that is read with these merged cells, parted by the runs of its page, and how
    /// many merged cells are left.
    fn part(
        spans: &[TextSpan],
        table: &[&[&str]],
        merges: &[Merge],
        row: usize,
    ) -> (Vec<String>, usize) {
        let (mut table, mut merges) = (rows(table), merges.to_vec());
        Printed::of(spans).part(&mut table, &mut merges);
        (table.swap_remove(row), merges.len())
    }

    /// Three names with two amounts each that end below each other, on the lines from 700 down.
    fn amounts() -> Vec<TextSpan> {
        let lines = [
            ("Boats", "1,200", "900"),
            ("Oars", "96", "88"),
            ("Lamps", "5,150", "6,020"),
        ];
        let line = |(n, (name, a, b)): (usize, (&str, &str, &str))| {
            let y = 700. - 14. * n as f32;
            [run(name, 72., y), ending(a, 250., y), ending(b, 302., y)]
        };
        lines.into_iter().enumerate().flat_map(line).collect()
    }

    /// These rows with another one below them, and the runs of that one.
    fn below(own: &[TextSpan], row: &[&str], merges: &[Merge]) -> (Vec<String>, usize) {
        let table: [&[&str]; 4] = [
            &["Boats", "1,200", "900"],
            &["Oars", "96", "88"],
            &["Lamps", "5,150", "6,020"],
            row,
        ];
        part(&[&amounts(), own].concat(), &table, merges, 3)
    }

    const Y: f32 = 658.;

    #[test]
    fn each_amount_of_a_crowded_row_stands_in_its_column() {
        let own = |gap: f32| {
            let last = ending("29,250,000", 302., Y);
            let first = ending("7,418,220", last.bbox.x - gap, Y);
            [run("Ropes and nets", 72., Y), first, last]
        };
        let glued = ["Ropes and nets", "7,418,220 29,250,000", ""];
        let apart = ["Ropes and nets", "7,418,220", "29,250,000"];
        assert_eq!(
            below(&own(5.5), &glued, &[]),
            (rows(&[&apart]).remove(0), 0)
        );
        // The same in one cell over both columns, which is none after that.
        assert_eq!(below(&own(5.5), &glued, &[over(4, 2, 2)]).1, 0);
        assert_eq!(below(&own(5.5), &glued, &[over(4, 2, 2)]).0, apart);
        // An ordinary blank is no edge, and a cell over several rows is none of one row.
        assert_eq!(below(&own(2.8), &glued, &[]).0, glued);
        let tall = Merge {
            rowspan: 2,
            ..over(4, 2, 2)
        };
        assert_eq!(
            below(&own(5.5), &glued, &[tall]),
            (rows(&[&glued]).remove(0), 1)
        );
        // A second amount that ends elsewhere is not the one of the next column.
        let mut moved = own(5.5);
        moved[1..]
            .iter_mut()
            .for_each(|span| *span = run(&span.text, span.bbox.x + 9., Y));
        assert_eq!(below(&moved, &glued, &[]).0, glued);
    }

    /// The runs of these rows from 700 down. A text begins at its place, or ends there if that is negative.
    fn page(rows: &[&[(&str, f32)]]) -> Vec<TextSpan> {
        let line = |(n, texts): (usize, &&[(&str, f32)])| {
            let y = 700. - 14. * n as f32;
            let place = move |&(text, x): &(&str, f32)| match x {
                ..0. => ending(text, -x, y),
                _ => run(text, x, y),
            };
            texts.iter().map(place).collect::<Vec<_>>()
        };
        rows.iter().enumerate().flat_map(line).collect()
    }

    /// The last row of a table on such a page.
    fn last(rows: &[&[(&str, f32)]], table: &[&[&str]]) -> Vec<String> {
        part(&page(rows), table, &[], table.len() - 1).0
    }

    #[test]
    fn a_title_over_the_columns_stays_whole() {
        let cells = [
            ["a1", "b2", "c3", "d4", "e5"],
            ["f6", "g7", "h8", "i9", "j1"],
            ["k2", "l3", "n4", "o5", "p6"],
        ];
        let places = [72., 150., 250., 330., 410.];
        let read = |title: &[(&str, f32)], text: &str, colspan: usize| {
            let body = cells.map(|row| -> Vec<_> { row.into_iter().zip(places).collect() });
            let first: &[&str] = &[text, "", "", "", ""];
            let table = [first, &cells[0], &cells[1], &cells[2]];
            let spans = page(&[title, &body[0], &body[1], &body[2]]);
            part(&spans, &table, &[over(1, 1, colspan)], 0)
        };
        let whole = |text: &str| (rows(&[&[text, "", "", "", ""]]).remove(0), 1);
        // A word of it begins where the second column does, behind a blank that is a bit wide.
        let (text, title) = (
            "The boats and their harbours",
            [("The boats and their", -144.), ("harbours", 150.)],
        );
        assert_eq!(read(&title, text, 4), whole(text));
        assert_eq!(read(&title, text, 2), whole(text));
        // Beside another cell it is one as well.
        let own = [("a1", 72.), ("The boats and", -244.), ("their", 250.)];
        let body = cells.map(|row| -> Vec<_> { row.into_iter().zip(places).collect() });
        let table: [&[&str]; 4] = [
            &["a1", "The boats and their", "", "", ""],
            &cells[0],
            &cells[1],
            &cells[2],
        ];
        let spans = page(&[&own, &body[0], &body[1], &body[2]]);
        assert_eq!(
            part(&spans, &table, &[over(1, 2, 4)], 0).0[1],
            "The boats and their"
        );
        // The same words behind an empty first cell are a row of the table.
        let own = [("The boats", -194.), ("and", 200.)];
        let row = |a, b, c| [(a, 72.), (b, 150.), (c, 200.)];
        let lines = [
            row("Boats", "red", "of"),
            row("Oars", "blue", "on"),
            row("Lamps", "old", "at"),
        ];
        let table = lines.map(|row| row.map(|cell| cell.0));
        let table: [&[&str]; 4] = [&table[0], &table[1], &table[2], &["", "The boats and", ""]];
        assert_eq!(
            last(&[&lines[0], &lines[1], &lines[2], &own], &table),
            ["", "The boats", "and"]
        );
        // Two names, each over two columns, stand far from each other. Two of five columns are not enough.
        let names = [("Lakes", 105.), ("Rivers", 275.)];
        assert_eq!(
            read(&names, "Lakes Rivers", 4).0,
            ["Lakes", "", "Rivers", "", ""]
        );
        let names = [("Lakes", 72.), ("Rivers", 150.)];
        assert_eq!(read(&names, "Lakes Rivers", 5), whole("Lakes Rivers"));
        let few = [("Lakes", 72.), ("Rivers", 150.), ("Seas", 250.)];
        assert_eq!(
            read(&few, "Lakes Rivers Seas", 4).0,
            ["Lakes", "Rivers", "Seas", "", ""]
        );
    }

    #[test]
    fn most_rows_show_where_a_column_stands() {
        let names = ["Boats", "Oars", "Lamps", "Sails", "Clocks", "Quay"];
        // Rows whose last amounts end at these places, above a crowded one.
        let read = |ends: &[f32]| {
            let body: Vec<_> = (names.iter().zip(ends))
                .map(|(name, end)| [(*name, 72.), ("96", -250.), ("88", -end)])
                .collect();
            let mut lines: Vec<&[(&str, f32)]> = body.iter().map(|row| &row[..]).collect();
            lines.push(&[("Ropes", 72.), ("7,418,220", -250.9), ("29,250,000", -302.)]);
            let table: Vec<_> = names[..ends.len()]
                .iter()
                .map(|name| [*name, "96", "88"])
                .collect();
            let mut table: Vec<&[&str]> = table.iter().map(|row| &row[..]).collect();
            table.push(&["Ropes", "7,418,220 29,250,000", ""]);
            last(&lines, &table)[2] == "29,250,000"
        };
        assert!(read(&[302.; 3]) && !read(&[302.; 2]));
        assert!(!read(&[302., 302., 302., 290., 290., 290.]));
        // Behind a gap that no blank has, the other rows only have to be empty there.
        let read = |rows: &[[(&'static str, f32); 2]]| {
            let own = [("Nets", 72.), ("grey", 188.)];
            let mut lines: Vec<&[(&str, f32)]> = rows.iter().map(|row| &row[..]).collect();
            lines.push(&own);
            let table: Vec<_> = rows.iter().map(|row| row.map(|cell| cell.0)).collect();
            let mut table: Vec<&[&str]> = table.iter().map(|row| &row[..]).collect();
            table.push(&["Nets grey", ""]);
            last(&lines, &table) == ["Nets", "grey"]
        };
        let open = [
            [("Boats", 72.), ("red", 200.)],
            [("Oars", 72.), ("blue", 207.)],
        ];
        let long = [
            [("Lamps", -195.), ("green", 213.)],
            [("Sails", -195.), ("old", 221.)],
        ];
        assert!(read(&open) && !read(&open[..1]));
        assert!(!read(&[open, long].concat()));
        // Between the two columns it stands in none of them.
        let lines: [&[(&str, f32)]; 4] = [
            &[("Boats", 72.), ("236", 300.)],
            &[("Oars", 72.), ("14", 306.)],
            &[("Lamps", 72.), ("6,680", 288.)],
            &[("Nets", 72.), ("grey", 188.)],
        ];
        let table: [&[&str]; 4] = [
            &["Boats", "236"],
            &["Oars", "14"],
            &["Lamps", "6,680"],
            &["Nets grey", ""],
        ];
        assert_eq!(last(&lines, &table), ["Nets grey", ""]);
    }

    #[test]
    fn a_column_shows_its_place_in_several_ways() {
        // Texts in the middle of their columns, without a common left or right end.
        let middle =
            |text: &'static str, x: f32| (text, x - text.chars().map(width).sum::<f32>() / 2.);
        let cells = [
            ["Sea", "Rivers"],
            ["Oars", "Boat"],
            ["A pier", "Quays"],
            ["Harbour town", "Lakes"],
        ];
        let lines = cells.map(|[a, b]| [middle(a, 150.), middle(b, 200.)]);
        let lines: Vec<&[(&str, f32)]> = lines.iter().map(|row| &row[..]).collect();
        let table: [&[&str]; 4] = [&cells[0], &cells[1], &cells[2], &["Harbour town Lakes", ""]];
        assert_eq!(last(&lines, &table), ["Harbour town", "Lakes"]);
        // Words that end below each other, as those before them do.
        let row = |a, b, c| [(a, 72.), (b, -250.), (c, -302.)];
        let lines = [
            row("Boats", "red", "blue"),
            row("Oars", "green", "dark red"),
            row("Lamps", "old gold", "red"),
            row("Nets", "dark brown", "light green"),
        ];
        let table = lines.map(|row| row.map(|cell| cell.0));
        let table: [&[&str]; 4] = [
            &table[0],
            &table[1],
            &table[2],
            &["Nets", "dark brown light green", ""],
        ];
        let lines: Vec<&[(&str, f32)]> = lines.iter().map(|row| &row[..]).collect();
        assert_eq!(last(&lines, &table), ["Nets", "dark brown", "light green"]);
        // A sentence that is set to the width of the table ends there too.
        let sentence = [("The boats of the harbour are", -263.7), ("counted", -302.)];
        let lines: [&[(&str, f32)]; 4] = [
            &[("Boats", 72.), ("900", -302.)],
            &[("Oars", 72.), ("88", -302.)],
            &[("Lamps", 72.), ("6,020", -302.)],
            &sentence,
        ];
        let text = "The boats of the harbour are counted";
        let table: [&[&str]; 4] = [
            &["Boats", "900"],
            &["Oars", "88"],
            &["Lamps", "6,020"],
            &[text, ""],
        ];
        assert_eq!(last(&lines, &table), [text, ""]);
    }

    #[test]
    fn a_text_goes_to_the_column_of_most_rows() {
        let mut lines: Vec<Vec<(&str, f32)>> = Vec::new();
        let mut table: Vec<[&str; 3]> = Vec::new();
        for name in ["Boats", "Oars", "Lamps", "Sails", "Clocks"] {
            lines.push(vec![(name, 72.), ("12", -250.)]);
            table.push([name, "", "12"]);
        }
        for name in ["Quay", "Paint", "Ink"] {
            lines.push(vec![(name, 72.), ("9", -250.)]);
            table.push([name, "9", ""]);
        }
        lines.push(vec![("Harbour of the lakes", -234.), ("88", -250.)]);
        table.push(["Harbour of the lakes 88", "", ""]);
        let lines: Vec<&[(&str, f32)]> = lines.iter().map(|row| &row[..]).collect();
        let table: Vec<&[&str]> = table.iter().map(|row| &row[..]).collect();
        assert_eq!(last(&lines, &table), ["Harbour of the lakes", "", "88"]);
        // The first text of a cell stands in its own column too, not in the one beside the second.
        let row = |a, b, c, d| [(a, 72.), (b, 130.), (c, 200.), (d, -302.)];
        let lines = [
            row("Boats", "a1", "b2", "1,200"),
            row("Oars", "c3", "d4", "96"),
            row("Lamps", "e5", "f6", "5"),
        ];
        let table = lines.map(|row| row.map(|cell| cell.0));
        let table: [&[&str]; 4] = [&table[0], &table[1], &table[2], &["", "", "", "g7 88"]];
        let lines: [&[(&str, f32)]; 4] = [
            &lines[0],
            &lines[1],
            &lines[2],
            &[("g7", 130.), ("88", -302.)],
        ];
        assert_eq!(last(&lines, &table), ["", "g7", "", "88"]);
        // Only the words of a text tell how wide its blanks are, not the amounts behind it.
        let row = |a, b, c, d| [(a, 72.), (b, -160.), (c, -180.), (d, -200.)];
        let lines = [
            row("Agree", "14", "25", "19"),
            row("Neither", "13", "12", "38"),
            row("Disagree", "12", "10", "40"),
        ];
        let table = lines.map(|row| row.map(|cell| cell.0));
        let table: [&[&str]; 4] = [
            &table[0],
            &table[1],
            &table[2],
            &["Strongly agree 15 21 80", "", "", ""],
        ];
        let own = row("Strongly agree", "15", "21", "80");
        let lines: [&[(&str, f32)]; 4] = [&lines[0], &lines[1], &lines[2], &own];
        assert_eq!(last(&lines, &table), ["Strongly agree", "15", "21", "80"]);
    }

    #[test]
    fn an_edge_is_wider_than_the_blanks_of_the_font() {
        let read = |blank: f32, gap: f32| {
            let width = |c: char| if c == ' ' { blank } else { width(c) };
            let ends = |text: &str, right: f32, y: f32| {
                set(
                    text,
                    right - text.chars().map(width).sum::<f32>(),
                    y,
                    width,
                    0.,
                )
            };
            let name = "The boats of the town";
            let line = |n: usize, a: &str, b: &str| {
                let y = 700. - 14. * n as f32;
                [
                    set(name, 72., y, width, 0.),
                    ends(a, 250., y),
                    ends(b, 302., y),
                ]
            };
            let mut spans = [
                line(0, "1,200", "900"),
                line(1, "96", "88"),
                line(2, "5", "6,020"),
            ]
            .concat();
            let second = ends("29,250,000", 302., Y);
            let first = ends("7,418,220", second.bbox.x - gap, Y);
            spans.extend([set(name, 72., Y, width, 0.), first, second]);
            let glued = [name, "7,418,220 29,250,000", ""];
            let table: [&[&str]; 4] = [
                &[name, "1,200", "900"],
                &[name, "96", "88"],
                &[name, "5", "6,020"],
                &glued,
            ];
            part(&spans, &table, &[], 3).0[2] == "29,250,000"
        };
        assert!(read(2.8, 4.9) && !read(2.8, 4.4));
        assert!(read(3.4, 5.4) && !read(3.4, 4.9));
    }

    #[test]
    fn the_blanks_of_a_text_are_no_edges() {
        // A second text of a row that begins at 200 in the others, and the words of one cell.
        let read = |own: Vec<TextSpan>, text: &str| {
            let names = ["Boats", "Oars", "Lamps", "Sails"];
            let line = |(n, name): (usize, &&str)| {
                let y = 700. - 14. * n as f32;
                [run(name, 72., y), run("of the harbour", 200., y)]
            };
            let spans: Vec<_> = names.iter().enumerate().flat_map(line).collect();
            let rest = |n: usize| [names[n], "of the harbour"];
            let table = [&rest(0)[..], &rest(1), &rest(2), &rest(3), &[text, ""]];
            part(&[spans, own].concat(), &table, &[], 4).0.concat()
        };
        let y = 644.;
        let words = |words: &[(&str, f32)]| words.iter().map(|&(t, x)| run(t, x, y)).collect();
        let apart = words(&[("Ropes", 72.), ("and", 100.), ("of", 200.)]);
        assert_eq!(read(apart, "Ropes and of"), "Ropes andof");
        // A sentence that is set to a measure has wide blanks everywhere.
        let wide = words(&[
            ("Nets", 142.),
            ("and", 169.),
            ("a", 191.),
            ("of", 200.),
            ("sea", 214.),
        ]);
        assert_eq!(read(wide, "Nets and a of sea"), "Nets and a of sea");
        // Letters that are spaced out have wide blanks between their words.
        for room in [3., 6.] {
            let before = "Nets ".chars().map(|c| width(c) + room).sum::<f32>();
            let spaced = vec![set("Nets of", 200. - before, y, width, room)];
            assert_eq!(read(spaced, "Nets of"), "Nets of");
        }
        // A word can be set letter by letter, a blank in brackets is there to be filled in, and a
        // fraction and a choice of boxes are one text.
        let letters = words(&[("N", 140.), ("E", 170.), ("T", 205.)]);
        assert_eq!(read(letters, "N E T"), "N E T");
        let filled = words(&[("Nets", 72.), ("(", 93.), (")", 200.)]);
        assert_eq!(read(filled, "Nets ( )"), "Nets ( )");
        let fraction = words(&[("5", 183.), ("/", 192.), ("8", 200.)]);
        assert_eq!(read(fraction, "5 / 8"), "5 / 8");
        let choice = words(&[("☐", 72.), ("yes", 80.), ("☐", 188.), ("no", 196.)]);
        assert_eq!(read(choice, "☐ yes ☐ no"), "☐ yes ☐ no");
    }

    #[test]
    fn a_text_that_is_written_from_the_right_stays_whole() {
        let words =
            |a: &str, b: &str| [run("Ropes", 72., Y), ending(a, 250., Y), ending(b, 302., Y)];
        let read = |a: &str, b: &str| {
            below(&words(a, b), &["Ropes", &format!("{a} {b}"), ""], &[]).0[1..].join("|")
        };
        assert_eq!(read("12", "of 1,957"), "12|of 1,957");
        assert_eq!(read("12", "נמל 1,957"), "12 נמל 1,957|");
    }

    #[test]
    fn two_blanks_of_a_typewriter_are_an_edge() {
        let typed = |text: &str, x: f32, y: f32| set(text, x, y, |_| 6., 0.);
        let read = |name: &str, names: [&str; 3]| {
            let line = |(n, name): (usize, &&str)| {
                let y = 700. - 14. * n as f32;
                [typed(name, 72., y), typed("12", 180., y)]
            };
            let mut spans: Vec<_> = names.iter().enumerate().flat_map(line).collect();
            spans.push(typed(&format!("{name}12"), 72., Y));
            let glued = format!("{} 12", name.trim());
            let table: [&[&str]; 4] = [
                &[names[0], "12"],
                &[names[1], "12"],
                &[names[2], "12"],
                &[&glued, ""],
            ];
            part(&spans, &table, &[], 3).0
        };
        let names = ["Care of boats", "Lamps", "Quay money"];
        assert_eq!(
            read("Lighthouse guards ", names),
            ["Lighthouse guards 12", ""]
        );
        assert_eq!(
            read("Lighthouse guard  ", names),
            ["Lighthouse guard", "12"]
        );
        // Letters of every script tell it.
        let names = ["Уход за лодками", "Лампы", "Деньги"];
        assert_eq!(
            read("Смотрители маяков ", names),
            ["Смотрители маяков 12", ""]
        );
        assert_eq!(
            read("Смотрители маяка  ", names),
            ["Смотрители маяка", "12"]
        );
    }

    #[test]
    fn a_cell_without_a_wall_can_be_meant_so() {
        // Two texts over the last two columns of a table with drawn walls.
        let row = |a, b, c| [(a, 72.), (b, 150.), (c, 210.)];
        let lines = [
            row("Boats", "red", "of"),
            row("Oars", "blue one", "on"),
            row("Lamps", "old", "at"),
        ];
        let table = lines.map(|row| row.map(|cell| cell.0));
        let read = |own: &[(&str, f32)], text: &str, walls: bool| {
            let spans = page(&[&lines[0], &lines[1], &lines[2], own]);
            let mut table = rows(&[&table[0], &table[1], &table[2], &["Ropes", text, ""]]);
            let mut merges = vec![over(4, 2, 2)];
            let printed = Printed::of(&spans);
            match walls {
                true => printed.drawn(&mut table, &mut merges),
                false => printed.part(&mut table, &mut merges),
            };
            table[3][1..].join("|")
        };
        // The gap has 1.5 letters, and the other rows are only empty there.
        let own = [("Ropes", 72.), ("Tuesday", -190.), ("9:00", 205.)];
        assert_eq!(read(&own, "Tuesday 9:00", false), "Tuesday|9:00");
        assert_eq!(read(&own, "Tuesday 9:00", true), "Tuesday 9:00|");
        // One of three letters is wide enough, and so is the place where the others begin.
        let own = [("Ropes", 72.), ("Tuesday", -175.), ("9:00", 205.)];
        assert_eq!(read(&own, "Tuesday 9:00", true), "Tuesday|9:00");
        let own = [("Ropes", 72.), ("Tuesday", -200.), ("9:00", 210.)];
        assert_eq!(read(&own, "Tuesday 9:00", true), "Tuesday|9:00");
        // Two amounts are never one text, but a span of them is.
        let own = [("Ropes", 72.), ("1,957", -190.), ("$", 203.), ("88", 212.)];
        assert_eq!(read(&own, "1,957 $ 88", true), "1,957|$ 88");
        let own = [
            ("Ropes", 72.),
            ("25", -190.),
            ("55", 205.),
            ("to", 217.),
            ("75", 229.),
        ];
        assert_eq!(read(&own, "25 55 to 75", true), "25 55 to 75|");
        // An empty cell beside a crowded one is no cell without a wall.
        let table: [&[&str]; 4] = [
            &table[0],
            &table[1],
            &table[2],
            &["Ropes", "Tuesday 9:00", ""],
        ];
        let (mut table, own) = (
            rows(&table),
            [("Ropes", 72.), ("Tuesday", -190.), ("9:00", 205.)],
        );
        Printed::of(&page(&[&lines[0], &lines[1], &lines[2], &own]))
            .drawn(&mut table, &mut Vec::new());
        assert_eq!(table[3], ["Ropes", "Tuesday", "9:00"]);
    }

    #[test]
    fn a_table_of_dots_stays_as_it_is() {
        let lines = [
            [("..........", 72.), ("..........", 150.)],
            [("* * *", 72.), ("..........", 150.)],
        ];
        let spans = page(&[&lines[0], &lines[1]]);
        for table in [
            rows(&[&[".......... ..........", ""], &["* * *", ".........."]]),
            rows(&[&["", ""], &["", ""]]),
            rows(&[&["", ".......... .........."]]),
        ] {
            let mut read = table.clone();
            assert!(!Printed::of(&spans).part(&mut read, &mut Vec::new()));
            assert!(!Printed::of(&spans).drawn(&mut read, &mut vec![over(1, 1, 2)]));
            assert_eq!(read, table);
        }
    }

    #[test]
    fn the_ideographs_of_one_word_stay_together() {
        // Two of them stand far apart, each where a column begins. The days of a week are words.
        let places = [72., 110., 150., 190., 230., 270.];
        let lines = [
            ["1", "2", "3", "4", "5", "6"],
            ["7", "8", "9", "10", "11", "12"],
            ["13", "14", "15", "16", "17", "18"],
        ];
        let body = lines.map(|row| -> Vec<_> { row.into_iter().zip(places).collect() });
        let read = |words: &[&'static str]| {
            let own: Vec<_> = words
                .iter()
                .copied()
                .zip(places[1..].iter().copied())
                .collect();
            let mut row = vec![String::new(); 6];
            row[1] = words.join(" ");
            let row: Vec<&str> = row.iter().map(|cell| &**cell).collect();
            let table: [&[&str]; 4] = [&lines[0], &lines[1], &lines[2], &row];
            last(&[&body[0], &body[1], &body[2], &own], &table)[1..].join("|")
        };
        assert_eq!(read(&["総", "数"]), "総 数||||");
        assert_eq!(read(&["月", "火", "水", "木", "金"]), "月|火|水|木|金");
        assert_eq!(read(&["a", "b"]), "a|b|||");
    }

    #[test]
    fn ideographs_are_no_letters_of_a_typewriter() {
        // They all have the same width in every font.
        let square = |c: char| if c as u32 > 0x2e80 { 10. } else { width(c) };
        let dishes = [
            ("101", "鐵板三鮮"),
            ("102", "宮保雞丁"),
            ("103", "蝦仁炒飯"),
            ("1071", "酸辣湯麵"),
        ];
        let line = |(n, (code, name)): (usize, &(&str, &str))| {
            let y = 700. - 14. * n as f32;
            [set(code, 72., y, square, 0.), set(name, 98., y, square, 0.)]
        };
        let spans: Vec<_> = dishes.iter().enumerate().flat_map(line).collect();
        let table = dishes.map(|(code, name)| [code, name]);
        let table: [&[&str]; 4] = [&table[0], &table[1], &table[2], &["1071 酸辣湯麵", ""]];
        assert_eq!(part(&spans, &table, &[], 3).0, ["1071", "酸辣湯麵"]);
    }

    #[test]
    fn a_sign_stays_before_its_amount() {
        let own = |sign: &str, x: f32| {
            [
                run("Ropes", 72., Y),
                run(sign, x, Y),
                ending("4,100", 302., Y),
            ]
        };
        // The sign of a currency at the left edge of its column.
        let read = below(&own("$", 226.), &["Ropes", "$ 4,100", ""], &[]);
        assert_eq!(read.0, ["Ropes", "$ 4,100", ""]);
        // Two amounts with their signs.
        let two = [
            &own("$", 262.)[..],
            &[run("$", 205., Y), ending("310", 250., Y)],
        ];
        let read = below(&two.concat(), &["Ropes", "$ 310 $ 4,100", ""], &[]);
        assert_eq!(read.0, ["Ropes", "$ 310", "$ 4,100"]);
        // A minus stands before its number, also where another column could have it. Two dashes are two values.
        let row = |a, b, c, d| [(a, 72.), (b, 150.), (c, -250.), (d, -302.)];
        let lines = [
            row("Boats", "red", "1,200", "900"),
            row("Oars", "blue", "96", "88"),
            row("Lamps", "old", "5", "6,020"),
        ];
        let table = lines.map(|row| row.map(|cell| cell.0));
        let read = |own: &[(&str, f32)], text: &str| {
            let table: [&[&str]; 4] = [&table[0], &table[1], &table[2], &["Ropes", text, "", ""]];
            last(&[&lines[0], &lines[1], &lines[2], own], &table)[1..].join("|")
        };
        let own = [
            ("Ropes", 72.),
            ("–", 205.),
            ("310", -250.),
            ("4,100", -302.),
        ];
        assert_eq!(read(&own, "– 310 4,100"), "|– 310|4,100");
        let own = [
            run("Ropes", 72., Y),
            ending("–", 250., Y),
            ending("–", 302., Y),
        ];
        assert_eq!(
            below(&own, &["Ropes", "– –", ""], &[]).0,
            ["Ropes", "–", "–"]
        );
        // A column of signs has them alone.
        let line = |n: usize, sign: &str, value: &str| {
            let y = 700. - 14. * n as f32;
            [run(sign, 72., y), ending(value, 120., y)]
        };
        let spans = [
            line(0, "▲", "310"),
            line(1, "▼", "96"),
            line(2, "▲", "88"),
            line(3, "▼", "150"),
        ];
        let table: [&[&str]; 4] = [&["▲", "310"], &["▼", "96"], &["▲", "88"], &["▼ 150", ""]];
        assert_eq!(part(&spans.concat(), &table, &[], 3).0, ["▼", "150"]);
    }

    #[test]
    fn two_crowded_cells_do_not_share_the_column_between_them() {
        let line = |n: usize, cells: [&str; 4]| {
            let y = 700. - 14. * n as f32;
            let place = |(cell, right): (&str, f32)| ending(cell, right, y);
            cells
                .into_iter()
                .zip([90., 115., 140., 165.])
                .map(place)
                .collect::<Vec<_>>()
        };
        let cells = [
            ["108", "15", "48", "18"],
            ["130", "24", "26", "3"],
            ["114", "9", "33", "17"],
        ];
        let body: Vec<_> = (0..)
            .zip(cells)
            .flat_map(|(n, cells)| line(n, cells))
            .collect();
        let table: [&[&str]; 4] = [
            &cells[0],
            &cells[1],
            &cells[2],
            &["120 16", "", "", "47 10"],
        ];
        let spans = [body, line(3, ["120", "16", "47", "10"])].concat();
        assert_eq!(part(&spans, &table, &[], 3).0, ["120", "16", "47", "10"]);
        // With three columns both cells could fill the empty one. No text takes the place of another.
        let line = |n: usize, cells: [&str; 3]| {
            let y = 700. - 14. * n as f32;
            let place = |(cell, right): (&str, f32)| ending(cell, right, y);
            cells
                .into_iter()
                .zip([90., 115., 165.])
                .map(place)
                .collect::<Vec<_>>()
        };
        let cells = [["108", "15", "18"], ["130", "24", "3"], ["114", "9", "17"]];
        let body: Vec<_> = (0..)
            .zip(cells)
            .flat_map(|(n, cells)| line(n, cells))
            .collect();
        let table: [&[&str]; 4] = [&cells[0], &cells[1], &cells[2], &["120 16", "", "47 10"]];
        let spans = [
            body,
            line(3, ["120", "16", "10"]),
            vec![ending("47", 140., Y)],
        ]
        .concat();
        assert_eq!(part(&spans, &table, &[], 3).0, ["120", "16", "47 10"]);
    }

    #[test]
    fn a_text_goes_back_only_to_a_column_that_is_not_its_own() {
        let line = |n: usize, cells: [&str; 3]| {
            let y = 700. - 14. * n as f32;
            [
                run(cells[0], 72., y),
                run(cells[1], 130., y),
                run(cells[2], 200., y),
            ]
        };
        let cells = [
            ["Boats", "a1", "MT 10 UN"],
            ["Oars", "b2", "MT 32 UN"],
            ["Lamps", "c3", "MT 40 UN"],
        ];
        let body: Vec<_> = (0..)
            .zip(cells)
            .flat_map(|(n, cells)| line(n, cells))
            .collect();
        let read = |own: &[TextSpan], row: &[&str]| {
            part(
                &[&body, own].concat(),
                &[&cells[0], &cells[1], &cells[2], row],
                &[],
                3,
            )
            .0
        };
        // The code begins where the others do, though its last word ends behind a wide gap.
        let whole = run("MT 10 UN", 200., Y).bbox.width;
        let code = [
            run("Ropes", 72., Y),
            run("M", 200., Y),
            ending("10 UN", 200. + whole, Y),
        ];
        assert_eq!(
            read(&code, &["Ropes", "", "M 10 UN"]),
            ["Ropes", "", "M 10 UN"]
        );
        // This one begins with the text of the column before.
        let two = [
            run("Ropes", 72., Y),
            run("d4", 130., Y),
            run("MT 16 UN", 200., Y),
        ];
        assert_eq!(
            read(&two, &["Ropes", "", "d4 MT 16 UN"]),
            ["Ropes", "d4", "MT 16 UN"]
        );
    }

    #[test]
    fn the_letters_of_an_amount_are_laid_before_its_end() {
        // The library found three letters of the second amount in the first one.
        let mut last = ending("29,250", 302., Y);
        last.text = " 29,250".into();
        last.char_x_offsets = vec![226., 230., 235., 240., 282., 292., 297.];
        last.char_widths.insert(0, 47.);
        last.bbox.width = 302. - 226.;
        last.bbox.x = 226.;
        let read = |last: TextSpan| {
            let own = [run("Ropes", 72., Y), ending("4,650", 250., Y), last];
            below(&own, &["Ropes", "4,650 29,250", ""], &[]).0[1..].join("|")
        };
        assert_eq!(read(last.clone()), "4,650|29,250");
        // If the box ends elsewhere, nobody knows where the last letter stands.
        last.bbox.width += 20.;
        assert_eq!(read(last), "4,650 29,250|");
    }

    #[test]
    fn a_row_is_found_by_its_other_cells() {
        // The name of the row goes over two lines.
        let amounts = [ending("7,418,220", 250., Y), ending("29,250,000", 302., Y)];
        let name = [run("Ropes for", 72., Y + 12.), run("the boats", 72., Y)];
        let row: &[&str] = &["Ropes for the boats", "7,418,220 29,250,000", ""];
        let read = |own: &[&[TextSpan]]| below(&own.concat(), row, &[]).0[1..].join("|");
        assert_eq!(read(&[&name, &amounts]), "7,418,220|29,250,000");
        // Turned text between them has no part in the line.
        let mut turned = run("Seal", 251., Y);
        turned.rotation_degrees = 90.;
        assert_eq!(read(&[&name, &amounts, &[turned]]), "7,418,220|29,250,000");
        // Runs that touch each other are one word, wherever the program cut it.
        let first = amounts[0].bbox.x;
        let pieces = [
            run("7,418,", first, Y),
            run("220", first + 25.6, Y),
            amounts[1].clone(),
        ];
        assert_eq!(read(&[&name, &pieces]), "7,418,220|29,250,000");
    }

    #[test]
    fn a_table_can_begin_far_below_its_first_words() {
        // The first row stands above as well, and many lines part the two.
        let mut spans = vec![
            run("Boats", 72., 1300.),
            ending("1,200", 250., 1300.),
            ending("900", 302., 1300.),
        ];
        spans.extend((1..46).map(|n| run("The pilots of the lakes", 72., 1300. - 12. * n as f32)));
        spans.extend([
            run("Ropes", 72., Y),
            ending("7,418,220", 250., Y),
            ending("29,250,000", 302., Y),
        ]);
        assert_eq!(
            below(&spans, &["Ropes", "7,418,220 29,250,000", ""], &[]).0[2],
            "29,250,000"
        );
    }

    #[test]
    fn the_place_of_another_cell_is_not_free() {
        let own = [
            run("Ropes", 72., Y),
            ending("7,418,220", 250., Y),
            ending("29,250,000", 302., Y),
        ];
        let glued = ["Ropes", "7,418,220 29,250,000", ""];
        // The cell of the row above goes on beside it.
        let above = Merge {
            row: 3,
            column: 3,
            rowspan: 2,
            colspan: 1,
        };
        assert_eq!(
            below(&own, &glued, &[above]),
            (rows(&[&glued]).remove(0), 1)
        );
        assert_eq!(below(&own, &glued, &[]).0[2], "29,250,000");
    }

    #[test]
    fn a_table_in_markdown_keeps_its_signs() {
        let own = [
            run("Ropes | nets", 72., Y),
            ending("7,418,220", 250., Y),
            ending("29,250,000", 302., Y),
        ];
        let spans = [amounts(), own.to_vec()].concat();
        let table = "| Boats | 1,200 | 900 |\n| --- | --- | --- |\n| Oars | 96 | 88 |\n| Lamps | 5,150 | 6,020 |\n| Ropes \\| nets | **7,418,220 29,250,000** |  |";
        let whole = table.replace(
            "7,418,220 29,250,000** |  |",
            "7,418,220** | **29,250,000** |",
        );
        assert_eq!(Printed::of(&spans).text(table), Some(whole));
        // A bold word in the text would be left open, and a table without such a cell is not written again.
        let open = table.replace("**7,418,220 29,250,000**", "7,418,220 **29,250,000 x**");
        assert_eq!(Printed::of(&spans).text(&open), None);
        let done = table.replace("**7,418,220 29,250,000** |  |", "7,418,220 | 29,250,000 |");
        assert_eq!(Printed::of(&spans).text(&done), None);
    }

    #[test]
    fn a_text_is_cut_at_its_blanks_only() {
        let cut = |text: &str, letters: usize| cut(text, letters);
        let two = |a: &str, b: &str| Some((a.to_string(), b.to_string()));
        assert_eq!(cut("The boats of 1957", 8), two("The boats", "of 1957"));
        assert_eq!(cut("***The boats***", 3), two("***The***", "***boats***"));
        assert_eq!(cut("The **boats** of", 8), two("The **boats**", "of"));
        assert_eq!(cut("The **boats of** 1957", 8), None);
        assert_eq!(cut("The boats", 5), None);
        assert_eq!(cut("The boats", 8), None);
        // Dots that lead to a value do not count.
        assert_eq!(cut("Boats . . . . 12", 5), two("Boats . . . .", "12"));
    }
}
