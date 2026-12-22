//! Put captions together again that the page text tears apart.
//!
//! The page text is read column by column. A change of the font inside a line
//! can look like the gap between two columns, and the rest of the line then
//! stands somewhere else on the page: "Figure 5. Groups of plants. (" here and
//! "A) healthy plants" there. The printed lines still show what belongs
//! together.
//!
//! A caption is touched only when all of its words are found in text that no
//! other printed line accounts for. Words are moved, never added or lost.
use super::pdf_caption::label;
use super::pdf_divided::{Divided, HYPHENS};
use super::pdf_sheet::{Area, Cell, Frame, Sheet};
use doctwill_core::{Builder, Kind, Result};
use serde_json::{Map, Value};
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
};

/// Pages with more letters or more captions are indexes or damaged.
const MAX_TEXT: usize = 60_000;
const MAX_CAPTIONS: usize = 40;
/// Letters to compare on one page.
const MAX_WORK: usize = 8_000_000;
/// Captions to repair on one page.
const MAX_TORN: usize = 12;
const MAX_LINES: usize = 40;
const MAX_PIECES: usize = 24;
/// Places to compare that begin with the same letters.
const MAX_PLACES: usize = 64;
/// Shorter pieces also occur by chance and have to stand alone.
const GRAM: usize = 6;

/// Frame, line and cell.
type Id = (usize, usize, usize);

/// "two- to threefold" is not a divided word.
const JOINTS: [&str; 11] = [
    "and", "or", "to", "und", "oder", "bis", "et", "ou", "y", "o", "e",
];

/// The hyphen before this line stands for the end of a later word. That of
/// "face-to-face" stands inside the word.
pub fn shared(next: &str) -> bool {
    let word = next.split(|c: char| !c.is_alphabetic()).next();
    word.is_some_and(|w| JOINTS.contains(&w) && !next[w.len()..].starts_with(HYPHENS))
}

/// The letters and digits of a caption as printed, with the space and the
/// signs before each of them.
struct Caption {
    chars: Vec<char>,
    gaps: Vec<String>,
    tail: String,
    /// All of its signs.
    signs: HashSet<char>,
    /// Letters and digits of its name and number.
    label: usize,
    /// Its lines end where the next word did not fit.
    wrapped: bool,
    /// Its name stands alone on the first line, over a sentence.
    named: bool,
    /// Where each of its lines ends in the letters.
    ends: Vec<usize>,
    /// Lines that begin behind a hyphen.
    divided: Vec<usize>,
    /// The first letters of the line below.
    next: Vec<char>,
    cells: HashSet<Id>,
    /// Its box on the page.
    place: Value,
}

/// A printed line or cell.
struct Printed {
    chars: Vec<char>,
    cells: Vec<Id>,
}

fn letters(text: &str) -> Vec<char> {
    text.chars().filter(|c| c.is_alphanumeric()).collect()
}

fn signs(text: &str) -> Vec<char> {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

/// Chinese and Japanese words follow each other without a space.
fn ideograph(c: char) -> bool {
    c >= '\u{2e80}'
}

/// The code of a character that a font leaves without a meaning.
fn hidden(c: char) -> bool {
    c.is_control() && !c.is_whitespace()
}

/// Nothing that the print shows: a space or the marks of a style.
fn blank(c: char) -> bool {
    matches!(c, '*' | ' ') || hidden(c)
}

/// The dots of an index between a title and its page.
fn leader(text: &str) -> bool {
    ["....", ". . . .", "……"]
        .iter()
        .any(|dots| text.contains(dots))
}

/// Marks of bold (2) and slanted (1) text without a counterpart, or the stars
/// of footnotes.
fn odd(text: &str) -> usize {
    let runs = text.split(|c| c != '*').map(str::len);
    runs.fold(0, |odd, run| odd ^ run & 3)
}

impl Caption {
    fn new(sheet: &Sheet, frame: usize, extent: Extent) -> Self {
        let lines = &sheet.frames[frame];
        let mut out = Self {
            chars: Vec::new(),
            gaps: Vec::new(),
            tail: String::new(),
            signs: HashSet::new(),
            cells: extent.cells.iter().map(|&(i, k)| (frame, i, k)).collect(),
            label: extent.label,
            wrapped: extent.wrapped,
            named: false,
            ends: Vec::new(),
            divided: Vec::new(),
            next: extent.next,
            place: sheet.place(lines, extent.area),
        };
        let mut line = extent.cells[0].0;
        for &(i, k) in &extent.cells {
            if i != line {
                out.ends.push(out.chars.len());
                line = i;
            }
            let text = &lines.lines[i].cells[k].text;
            let divided = !out.chars.is_empty()
                && HYPHENS.iter().any(|h| out.tail.chars().eq([*h]))
                && !shared(text);
            let last = out.tail.chars().last().or(out.chars.last().copied());
            let joined = last.is_some_and(ideograph) && text.starts_with(ideograph);
            if divided {
                out.divided.push(out.chars.len());
            } else if !out.chars.is_empty() && !joined {
                out.tail.push(' ');
            }
            for c in text.chars() {
                if c.is_alphanumeric() {
                    out.chars.push(c);
                    out.gaps.push(std::mem::take(&mut out.tail));
                } else if !hidden(c) {
                    out.tail.push(c);
                    out.signs.insert(c);
                }
            }
        }
        out.named = out.ends.first() == Some(&out.label) && out.tail.starts_with(['.', '。']);
        out.ends.push(out.chars.len());
        out
    }

    /// All of its lines are whole and nothing stands between them. Lines that
    /// end on purpose can stay apart.
    fn together(&self, text: &str) -> bool {
        let (mut from, mut to, mut start) = (text.len(), 0, 0);
        for &end in &self.ends {
            let line = String::from_iter(&self.chars[start..end]);
            let Some(at) = text.find(&line) else {
                return false;
            };
            (from, to, start) = (from.min(at), to.max(at + line.len()), end);
        }
        text[from..to].chars().filter(|c| *c != '\n').count() == self.chars.len()
    }

    /// The number from here on is glued to a word or a bracket.
    fn footnote(&self, at: usize) -> bool {
        let gap = &self.gaps[at];
        !gap.contains(char::is_whitespace)
            && (gap.ends_with([')', ']', '”', '"'])
                || at > 0 && self.chars[at - 1].is_alphabetic() && !gap.contains(['-', '–']))
    }
}

/// The first line of something that has a number and a caption.
struct Head {
    line: usize,
    text: String,
    /// The end of "Figure 2" in the text.
    end: usize,
    cells: Vec<(usize, usize)>,
}

fn head(frame: &Frame, line: usize, cell: usize) -> Option<Head> {
    let cells = &frame.lines[line].cells;
    let first = &cells[cell];
    let mut text = first.text.clone();
    let mut out = vec![(line, cell)];
    let mut right = first.x1;
    // "Table 1" and its title can be set apart.
    for (k, c) in cells.iter().enumerate().skip(cell + 1).take(2) {
        if text.len() > 12 || c.x0 - right > 4. * first.size {
            break;
        }
        text.push(' ');
        text.push_str(&c.text);
        right = c.x1;
        out.push((line, k));
    }
    Some(Head {
        line,
        end: label(&text)?,
        text,
        cells: out,
    })
}

struct Extent {
    cells: Vec<(usize, usize)>,
    label: usize,
    wrapped: bool,
    area: Area,
    /// The first letters of the line below.
    next: Vec<char>,
}

/// Whether the first word of a line has room behind the line above.
fn fits(line: &Cell, room: f32) -> bool {
    let word = if line.text.starts_with(ideograph) {
        1
    } else {
        line.text
            .split_whitespace()
            .next()
            .map_or(0, |word| word.chars().count())
    };
    let letter = (line.x1 - line.x0) / line.text.chars().count().max(1) as f32;
    room >= (word + 1) as f32 * letter
}

/// Whether each line ends because the next word did not fit. The widest line
/// of a title always seems to, so a sentence has to go on behind one of them.
fn wrapped(rows: &[(f32, &Cell)]) -> bool {
    let widest = rows.iter().fold(0., |w, (width, _)| width.max(w));
    let pairs = || rows.iter().zip(rows.iter().skip(1));
    let full =
        |((width, _), (_, next)): (&(f32, &Cell), &(f32, &Cell))| !fits(next, widest - width);
    let goes_on = |((_, line), (_, next)): (&(f32, &Cell), &(f32, &Cell))| {
        let open = |c| ",(=<>±+/&–-\u{2010}\u{ad}".contains(c);
        let inside = |c: char| c.is_lowercase() || "()=<>±+/&–".contains(c);
        line.text.ends_with(open) || next.text.starts_with(inside)
    };
    pairs().all(full) && pairs().any(goes_on)
}

/// Lines of one size and distance that begin at the same place or share their
/// middle.
fn extent(frame: &Frame, head: Head) -> Option<Extent> {
    let Head {
        line,
        mut text,
        end,
        cells: mut out,
    } = head;
    let first = &frame.lines[line];
    let (head, last) = (&first.cells[out[0].1], &first.cells[out[out.len() - 1].1]);
    let (mut x0, mut x1, mut size) = (head.x0, last.x1, last.size);
    // "... are listed in" above "Table 3. The plants" begins the sentence.
    let mut above = frame.lines[..line].iter().rev();
    let above = above.find_map(|l| {
        let cell = l.cells.iter().find(|c| c.x0 < x1 && c.x1 > x0)?;
        let near = l.y - first.y <= 1.7 * size && (cell.size - size).abs() <= 0.6;
        near.then_some(cell)
    });
    let sentence = above.is_some_and(|c| {
        c.x1 > x1 - 4. * size
            && !c.text.ends_with(['.', ':', ')', '。'])
            && label(&c.text).is_none()
    });
    if sentence || leader(&text) {
        return None;
    }
    let place = |y: f32, c: &Cell| Area {
        x0: c.x0,
        y0: y,
        x1: c.x1,
        y1: y + c.size,
    };
    let mut area = place(first.y, head);
    area.x1 = x1;
    let name = letters(&text[..end]).len();
    let bare = letters(&text).len() == name;
    let mut rows = vec![(x1 - x0, last)];
    let (mut y, mut width, mut widest) = (first.y, x1 - x0, x1 - x0);
    let (mut step, mut most, mut next) = (None, 1.7 * size, Vec::new());
    for (i, l) in frame.lines.iter().enumerate().skip(line + 1) {
        let gap = y - l.y;
        if gap > most || out.len() >= MAX_LINES {
            break;
        }
        let cells = l.cells.iter().enumerate();
        let mut under = cells.filter(|(_, c)| c.x0 < x1 && c.x1 > x0);
        let Some((k, c)) = under.next() else {
            continue;
        };
        let left = (c.x0 - head.x0).abs() <= 3.;
        let middle = (c.x0 + c.x1 - x0 - x1).abs() <= 8.;
        let title = bare && i == line + 1;
        // A short line with a full stop is the last one, unless the next word
        // had no room behind it.
        widest = widest.max(c.x1 - c.x0);
        let room = widest - width;
        let closed = text.ends_with(['.', '。'])
            && !title
            && !c.text.starts_with('(')
            && room > 0.15 * widest
            && fits(c, room);
        // A name alone on its line can be smaller than the title below.
        let same = if title {
            (0.7..=1.7).contains(&(c.size / size))
        } else {
            (c.size - size).abs() <= 0.6
        };
        if under.next().is_some()
            || !same
            || step.is_some_and(|s: f32| (gap - s).abs() > 0.2 * s)
            || !(left || middle)
            || closed
            || label(&c.text).is_some()
        {
            next = letters(&c.text).into_iter().take(GRAM).collect();
            break;
        }
        // Two texts printed on top of each other.
        if leader(&c.text) || gap < 0.7 * size {
            return None;
        }
        out.push((i, k));
        rows.push((c.x1 - c.x0, c));
        area = area.join(place(l.y, c));
        if title {
            most = 1.7 * c.size;
        } else {
            step.get_or_insert(gap);
        }
        (x0, x1) = (x0.min(c.x0), x1.max(c.x1));
        (y, width, size) = (l.y, c.x1 - c.x0, c.size);
        text.clone_from(&c.text);
    }
    Some(Extent {
        cells: out,
        label: name,
        wrapped: wrapped(&rows[usize::from(bare)..]),
        area,
        next,
    })
}

/// A paragraph and the block that it comes from.
#[derive(Clone)]
struct Part {
    text: String,
    block: usize,
    /// Cells of a table stay where they are.
    fixed: bool,
    /// The box of a repaired caption.
    place: Option<Value>,
}

/// The letters and digits of the page text and where they stand.
#[derive(Default)]
struct Page {
    parts: Vec<Part>,
    /// All parts with a blank line between them.
    text: String,
    chars: Vec<char>,
    at: Vec<usize>,
    /// 2 for bold and 1 for slanted text, like the number of their stars.
    styles: Vec<usize>,
    fixed: Vec<bool>,
    links: Vec<Range<usize>>,
    places: HashMap<[char; GRAM], Vec<usize>>,
    /// Letters that may still be compared.
    work: std::cell::Cell<usize>,
}

/// Text that no other printed line accounts for.
struct Free {
    letters: Vec<bool>,
    /// How often a short word stands there, less the printed labels that
    /// consist of such words.
    words: HashMap<Vec<char>, isize>,
}

impl Page {
    fn new(parts: Vec<Part>) -> Option<Self> {
        let mut page = Self::default();
        for (i, part) in parts.iter().enumerate() {
            if i > 0 {
                page.text.push_str("\n\n");
            }
            let (start, part, fixed) = (page.text.len(), part.text.as_str(), part.fixed);
            page.text.push_str(part);
            let marked = odd(part) == 0;
            let (mut stars, mut style) = (0, 0);
            let (mut from, mut closed, mut skip) = (None, true, 0);
            for (i, c) in part.char_indices() {
                if c == '*' {
                    stars += 1;
                    continue;
                }
                style ^= std::mem::take(&mut stars) & 3;
                if c == '[' {
                    from = Some(i);
                }
                if closed && i >= skip && part[i..].starts_with("](") {
                    // The address of a link is not printed.
                    let end = part[i..].find([')', ' ', '\n']);
                    closed = end.is_some();
                    if let Some(end) = end {
                        skip = i + end;
                        page.links.push(start + from.unwrap_or(i)..start + skip + 1);
                    }
                }
                if i >= skip && c.is_alphanumeric() {
                    page.chars.push(c);
                    page.at.push(start + i);
                    page.styles.push(if marked { style } else { 0 });
                    page.fixed.push(fixed);
                }
            }
        }
        page.parts = parts;
        (page.chars.len() <= MAX_TEXT).then_some(page)
    }

    /// Prepare to look for words.
    fn index(&mut self, work: usize) {
        for (i, w) in self.chars.windows(GRAM).enumerate() {
            let gram = *w.first_chunk().unwrap();
            self.places.entry(gram).or_default().push(i);
        }
        self.work.set(work);
    }

    fn spend(&self, count: usize) -> bool {
        self.work.set(self.work.get().saturating_sub(count));
        self.work.get() > 0
    }

    fn end(&self, i: usize) -> usize {
        self.at[i] + self.chars[i].len_utf8()
    }

    /// The text between a letter and the one before it.
    fn gap(&self, i: usize) -> &str {
        &self.text[if i == 0 { 0 } else { self.end(i - 1) }..self.at[i]]
    }

    /// A word ends before this letter.
    fn border(&self, i: usize) -> bool {
        i == 0
            || i == self.chars.len()
            || !self.gap(i).is_empty()
            || ideograph(self.chars[i - 1])
            || ideograph(self.chars[i])
    }

    /// A line ends before this letter.
    fn line(&self, i: usize) -> bool {
        i == 0 || i == self.chars.len() || self.gap(i).contains('\n')
    }

    fn word(&self, at: usize) -> usize {
        (at + 1..self.chars.len())
            .position(|i| self.border(i))
            .map_or(self.chars.len() - at, |n| n + 1)
    }

    /// How many letters from here on are those of the text.
    fn same(&self, at: usize, text: &[char], free: &[bool]) -> usize {
        let pairs = text.iter().zip(&self.chars[at..]).zip(&free[at..]);
        let same = pairs.take_while(|((a, b), free)| a == b && **free).count();
        if self.spend(same + 1) { same } else { 0 }
    }

    /// The places where the most words of this text stand together, and their
    /// letters.
    fn run(&self, rest: &[char], free: &[bool]) -> (Vec<usize>, usize) {
        let (mut best, mut count) = (Vec::new(), GRAM);
        let places = rest.first_chunk().and_then(|gram| self.places.get(gram));
        for &p in places.into_iter().flatten().take(MAX_PLACES) {
            let mut same = self.same(p, rest, free);
            // "view, long" does not begin in "view left".
            while same >= count && !self.border(p + same) {
                same -= 1;
            }
            if same > count {
                (best, count) = (Vec::new(), same);
            }
            if same == count && self.border(p) {
                best.push(p);
            }
        }
        (best, count)
    }

    /// Give every printed line its own text, the longest ones first. The
    /// caption takes part with its longest pieces, so that the word "health"
    /// of a table cell cannot come out of its middle.
    fn claim(&self, caption: &Caption, printed: &[Printed], short: &[(Id, Vec<char>)]) -> Free {
        let mut free = Free {
            letters: self.fixed.iter().map(|fixed| !fixed).collect(),
            words: HashMap::new(),
        };
        let own = |line: &&Printed| !line.cells.iter().any(|c| caption.cells.contains(c));
        let mut lines: Vec<(&[char], &[Id])> = printed
            .iter()
            .filter(own)
            .map(|line| (line.chars.as_slice(), line.cells.as_slice()))
            .collect();
        let mut at = 0;
        while at < caption.chars.len() {
            let rest = &caption.chars[at..];
            let (places, count) = self.run(rest, &free.letters);
            if places.is_empty() {
                at += 1;
            } else {
                lines.push((&rest[..count], &[]));
                at += count;
            }
        }
        lines.sort_by_key(|(text, _)| std::cmp::Reverse(text.len()));
        let mut open = free.letters.clone();
        let mut done: HashSet<Id> = HashSet::new();
        for (text, cells) in lines {
            let own = cells.is_empty();
            if !own && cells.iter().all(|c| done.contains(c)) {
                continue;
            }
            let Some(gram) = text.first_chunk() else {
                break;
            };
            let count = text.len();
            let places = self.places.get(gram).into_iter().flatten().copied();
            let fits = |p: &usize| {
                self.border(*p) && self.same(*p, text, &open) == count && self.border(p + count)
            };
            let found: Vec<usize> = places.take(MAX_PLACES).filter(fits).collect();
            let edge = found
                .iter()
                .find(|&&p| self.line(p) || self.line(p + count));
            if let Some(&p) = edge.or(found.first()) {
                done.extend(cells);
                open[p..p + count].fill(false);
                free.letters[p..p + count].fill(own);
            }
        }
        let mut at = 0;
        while at < self.chars.len() {
            let count = self.word(at);
            if count < GRAM && free.letters[at] {
                let word = self.chars[at..at + count].to_vec();
                *free.words.entry(word).or_default() += 1;
            }
            at += count;
        }
        for (id, word) in short {
            if !caption.cells.contains(id) {
                *free.words.entry(word.clone()).or_default() -= 1;
            }
        }
        free
    }

    /// The longest beginning of this text, down to a single letter that
    /// stands alone.
    fn longest(&self, rest: &[char], free: &[bool]) -> (Vec<usize>, usize) {
        let (mut best, mut count) = self.run(rest, free);
        while best.is_empty() && count > 1 && self.spend(self.chars.len()) {
            count = (count - 1).min(rest.len());
            let last = (self.chars.len() + 1).saturating_sub(count);
            let fits = |p: &usize| {
                self.chars[*p..p + count] == rest[..count]
                    && free[*p..p + count].iter().all(|f| *f)
                    && self.border(*p)
                    && self.border(p + count)
            };
            best = (0..last).filter(fits).take(MAX_PLACES).collect();
        }
        (best, count)
    }

    /// The places of all the words of a caption, or nothing if one is missing
    /// or uncertain.
    fn pieces(&self, caption: &Caption, all: &Free) -> Option<Vec<Range<usize>>> {
        let mut free = all.letters.clone();
        let mut out: Vec<Range<usize>> = Vec::new();
        let mut done = 0;
        while done < caption.chars.len() {
            let rest = &caption.chars[done..];
            let (places, count) = self.longest(rest, &free);
            let next = out.last().map_or(0, |p| p.end);
            // A raised number behind the last word is the mark of a footnote.
            if rest.len() < 4
                && rest.iter().all(char::is_ascii_digit)
                && !places.contains(&next)
                && caption.footnote(done)
            {
                break;
            }
            // The same word on two lines: either serves, so take the one behind.
            let line = |p: &&usize| self.line(**p) && self.line(**p + count);
            let lines = || {
                let mut lines = places.iter().filter(line);
                let first = lines.next()?;
                Some(*lines.find(|p| **p > next).unwrap_or(first))
            };
            let beside = || {
                let used = |p: &&usize| out.iter().any(|o| o.start == **p + count || o.end == **p);
                let mut beside = places.iter().filter(used);
                beside.next().copied().filter(|_| beside.next().is_none())
            };
            // A single number or sign can belong to anything.
            let sure = |count: usize| {
                count >= GRAM || count >= 3 && rest[..count].iter().all(|c| c.is_alphabetic())
            };
            let place = if !out.is_empty() && places.contains(&next) {
                next
            } else if count >= 2 * GRAM || places.len() == 1 && sure(count) {
                *places.first()?
            } else {
                lines().or_else(beside)?
            };
            free[place..place + count].fill(false);
            match out.last_mut() {
                Some(last) if last.end == place => last.end += count,
                _ => out.push(place..place + count),
            }
            if out.len() > MAX_PIECES {
                return None;
            }
            done += count;
        }
        // The paragraph goes on with the line below, and so may the caption.
        let end = out.last()?.end;
        if !caption.next.is_empty()
            && self.chars[end..].starts_with(&caption.next)
            && !self.gap(end).contains('\n')
        {
            return None;
        }
        // Panel letters and other labels keep their own copy of a short word.
        let mut used: HashMap<&[char], isize> = HashMap::new();
        for p in out.iter().filter(|p| p.len() < GRAM) {
            let mut at = p.start;
            while at < p.end {
                let count = self.word(at).min(p.end - at);
                if count < GRAM {
                    *used.entry(&self.chars[at..at + count]).or_default() += 1;
                }
                at += count;
            }
        }
        let spare = |word: &[char]| all.words.get(word).copied().unwrap_or(0);
        // One piece without the mark of its footnote is as it should be.
        let inside = || &self.text[self.at[out[0].start]..self.at[end - 1]];
        let torn = out.len() > 1 || done == caption.chars.len() || inside().contains("\n\n");
        let sure = torn && used.iter().all(|(w, n)| spare(w) >= *n);
        (sure && self.work.get() > 0).then_some(out)
    }

    /// The bytes of each piece with the signs that belong to it.
    fn cuts(&self, caption: &Caption, pieces: &[Range<usize>]) -> Vec<Range<usize>> {
        let mut out = Vec::new();
        let (mut done, mut taken) = (0, 0);
        for p in pieces {
            let ahead = signs(&caption.gaps[done]);
            let mut left = ahead.len();
            let (mut from, mut to) = (self.at[p.start], self.end(p.end - 1));
            for (i, c) in self.text[..from].char_indices().rev() {
                if left > taken && ahead[left - 1] == c {
                    left -= 1;
                    from = i;
                } else if !blank(c) {
                    break;
                }
            }
            done += p.len();
            let behind = signs(caption.gaps.get(done).unwrap_or(&caption.tail));
            taken = 0;
            for (i, c) in self.text[to..].char_indices() {
                if behind.get(taken) == Some(&c) {
                    taken += 1;
                    to = self.end(p.end - 1) + i + c.len_utf8();
                } else if !blank(c) {
                    break;
                }
            }
            from = self.text[..from].trim_end_matches('*').len();
            to = self.text.len() - self.text[to..].trim_start_matches('*').len();
            out.push(from..to);
        }
        out
    }

    /// The signs that the page text has between a letter and the end of its
    /// style, like the full stop of "**Table 2.**".
    fn closed(&self, i: usize) -> &str {
        let to = self.at.get(i + 1).copied().unwrap_or(self.text.len());
        let (signs, _) = self.text[self.end(i)..to]
            .split_once('*')
            .unwrap_or_default();
        signs.trim_end()
    }

    /// The signs between the begin of a style and its first letter.
    fn opened(&self, i: usize) -> &str {
        let (_, signs) = self.gap(i).rsplit_once('*').unwrap_or_default();
        signs.trim_start()
    }

    /// The caption as printed, with the marks of the page text.
    fn written(&self, caption: &Caption, pieces: &[Range<usize>]) -> String {
        // The stars of a footnote cannot be told from marks.
        let plain = caption.signs.contains(&'*');
        let mut out = String::new();
        let mut style = 0;
        let mut last: Option<usize> = None;
        let letters = pieces.iter().cloned().flatten().map(Some);
        let gaps = caption.gaps.iter().chain([&caption.tail]);
        for (i, gap) in letters.chain([None]).zip(gaps) {
            let next = i.map_or(0, |i| if plain { 0 } else { self.styles[i] });
            let (mut from, mut to) = (0, gap.len());
            if next != style {
                let signs = last.map_or("", |i| self.closed(i));
                from = if style != 0 && gap.starts_with(signs) {
                    signs.len()
                } else {
                    0
                };
                let signs = i.map_or("", |i| self.opened(i));
                if next != 0 && gap[from..].ends_with(signs) {
                    to -= signs.len();
                }
            }
            out.push_str(&gap[..from]);
            if next != style {
                out.push_str(&"***"[..style]);
            }
            // Two numbers never become one.
            let number = |i: usize| self.chars[i].is_numeric();
            if let (Some(last), Some(i)) = (last, i)
                && gap.is_empty()
                && number(last)
                && number(i)
                && !(last + 1 == i && self.gap(i).is_empty())
            {
                out.push(' ');
            }
            out.push_str(&gap[from..to]);
            if next != style {
                out.push_str(&"***"[..next]);
            }
            out.push_str(&gap[to..]);
            out.extend(i.map(|i| self.chars[i]));
            (style, last) = (next, i);
        }
        out.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// What the cuts leave of a paragraph.
    fn rest(&self, all: Range<usize>, cuts: &[Range<usize>], caption: &Caption) -> String {
        let mut out: Vec<&str> = Vec::new();
        let mut at = all.start;
        for cut in cuts.iter().chain([&(all.end..all.end)]) {
            out.push(self.text[at.min(cut.start)..cut.start].trim());
            at = at.max(cut.end);
        }
        out.retain(|t| !t.is_empty());
        let out = out.join(" ");
        // A bracket whose word is gone goes with it.
        let known = |c: char| c.is_whitespace() || blank(c) || caption.signs.contains(&c);
        if out.chars().all(known) {
            return String::new();
        }
        out
    }

    /// The page text with the caption in one piece, where its number stands.
    fn joined(&self, caption: &Caption, pieces: &[Range<usize>]) -> Option<Self> {
        let mut cuts = self.cuts(caption, pieces);
        // The address of a link would be lost.
        let crosses = |c: &Range<usize>| {
            let mut links = self.links.iter();
            links.any(|l| l.start < c.end && c.start < l.end)
        };
        if cuts.iter().any(crosses) {
            return None;
        }
        let home = if pieces[0].len() > caption.label {
            0
        } else {
            (0..pieces.len()).max_by_key(|&i| pieces[i].len())?
        };
        let home = cuts[home].start;
        cuts.sort_by_key(|c| c.start);
        let mut out: Vec<Part> = Vec::new();
        let mut start = 0;
        for part in &self.parts {
            let all = start..start + part.text.len();
            start = all.end + 2;
            let inner: Vec<_> = cuts
                .iter()
                .filter(|c| c.start < all.end && c.end > all.start)
                .map(|c| c.start.max(all.start)..c.end.min(all.end))
                .collect();
            if inner.is_empty() {
                out.push(part.clone());
                continue;
            }
            let mut push = |text: String, place: Option<&Value>| {
                if !text.is_empty() {
                    out.push(Part {
                        text,
                        place: place.cloned(),
                        ..*part
                    });
                }
            };
            // No mark may lose its counterpart.
            let sound = |text: &str| [0, odd(&part.text)].contains(&odd(text));
            let Some(i) = inner.iter().position(|c| c.contains(&home)) else {
                let rest = self.rest(all, &inner, caption);
                if !sound(&rest) {
                    return None;
                }
                if rest.contains(|c| c != '#') {
                    push(rest, None);
                }
                continue;
            };
            let before = self.rest(all.start..inner[i].start, &inner[..i], caption);
            let after = self.rest(inner[i].end..all.end, &inner[i + 1..], caption);
            if !sound(&before) || !sound(&after) || odd(&before).min(odd(&after)) != 0 {
                return None;
            }
            let text = self.written(caption, pieces);
            if !before.is_empty() && before.chars().all(|c| c == '#') {
                push(format!("{before} {text}"), Some(&caption.place));
            } else {
                push(before, None);
                push(text, Some(&caption.place));
            }
            push(after, None);
        }
        let mut page = Self::new(out)?;
        let mut letters = page.chars.clone();
        let mut known = self.chars.clone();
        letters.sort_unstable();
        known.sort_unstable();
        page.index(self.work.get());
        (letters == known).then_some(page)
    }

    /// The letters and digits of each paragraph on a line of their own.
    fn paragraphs(&self) -> String {
        let mut out = String::new();
        for (i, c) in self.chars.iter().enumerate() {
            if self.gap(i).contains("\n\n") {
                out.push('\n');
            }
            out.push(*c);
        }
        out
    }

    /// Put the torn captions together. Says whether the text has changed.
    fn repair(&mut self, sheet: &Sheet, found: &[Caption]) -> bool {
        let paragraphs = self.paragraphs();
        let torn = |c: &&Caption| {
            let all = String::from_iter(&c.chars);
            !paragraphs.contains(&all) && (c.wrapped || c.named || !c.together(&paragraphs))
        };
        let mut torn: Vec<&Caption> = found.iter().filter(torn).take(MAX_TORN).collect();
        if torn.is_empty() {
            return false;
        }
        // A caption in one piece has a claim to all of its text.
        let mut printed: Vec<Printed> = found
            .iter()
            .map(|c| Printed {
                chars: c.chars.clone(),
                cells: c.cells.iter().copied().collect(),
            })
            .collect();
        let mut short = Vec::new();
        for (f, frame) in sheet.frames.iter().enumerate() {
            for (i, line) in frame.lines.iter().enumerate() {
                let mut all = Printed {
                    chars: Vec::new(),
                    cells: Vec::new(),
                };
                for (k, cell) in line.cells.iter().enumerate() {
                    let (id, chars) = ((f, i, k), letters(&cell.text));
                    all.chars.extend(&chars);
                    all.cells.push(id);
                    if chars.len() < GRAM {
                        let words = cell.text.split(|c: char| !c.is_alphanumeric());
                        for word in words.filter(|w| !w.is_empty()) {
                            let word: Vec<char> = word.chars().collect();
                            let words = word.chunk_by(|a, b| !ideograph(*a) && !ideograph(*b));
                            short.extend(words.map(|w| (id, w.to_vec())));
                        }
                    }
                    printed.push(Printed {
                        chars,
                        cells: vec![id],
                    });
                }
                printed.push(all);
            }
        }
        self.index(MAX_WORK);
        let all = torn.len();
        // A repaired caption can set free what another one needs.
        for _ in 0..2 {
            let count = torn.len();
            torn.retain(|caption| {
                let free = self.claim(caption, &printed, &short);
                let pieces = self.pieces(caption, &free);
                let Some(next) = pieces.and_then(|pieces| self.joined(caption, &pieces)) else {
                    return true;
                };
                *self = next;
                false
            });
            if torn.is_empty() || torn.len() == count {
                break;
            }
        }
        torn.len() < all
    }

    /// Where the lines of captions end with a hyphen. The first block is that
    /// of the first paragraph.
    fn hyphens(&self, found: &[Caption], first: usize, words: &mut Divided) {
        if found.iter().all(|c| c.divided.is_empty()) {
            return;
        }
        let text = self.paragraphs();
        let letters = text.char_indices().filter(|(_, c)| *c != '\n');
        let letters: Vec<usize> = letters.map(|(i, _)| i).collect();
        let mut parts = Vec::new();
        let mut end = 0;
        for part in &self.parts {
            parts.push(end);
            end += part.text.len() + 2;
        }
        for caption in found {
            for line in &caption.divided {
                // The line and the next one stand in one paragraph.
                let before = caption.ends.iter().rev().find(|end| *end < line);
                let after = caption.ends.iter().find(|end| *end > line);
                let (from, Some(to)) = (*before.unwrap_or(&0), after) else {
                    continue;
                };
                let both = String::from_iter(&caption.chars[from..*to]);
                for (at, _) in text.match_indices(&both).take(MAX_TORN) {
                    let next = letters.partition_point(|i| *i < at) + line - from;
                    let (left, right) = (self.end(next - 1), self.at[next]);
                    let i = parts.partition_point(|start| *start <= left) - 1;
                    if !self.parts[i].fixed {
                        let gap = left - parts[i]..right - parts[i];
                        words.note(first + i, &self.parts[i].text, gap);
                    }
                }
            }
        }
    }
}

/// The captions of a page as printed.
fn captions(sheet: &Sheet) -> Vec<Caption> {
    let mut heads = Vec::new();
    for (f, frame) in sheet.frames.iter().enumerate() {
        for (i, line) in frame.lines.iter().enumerate() {
            for k in 0..line.cells.len() {
                heads.extend(head(frame, i, k).map(|head| (f, head)));
                if heads.len() > MAX_CAPTIONS {
                    return Vec::new();
                }
            }
        }
    }
    let captions = heads.into_iter().filter_map(|(f, head)| {
        let extent = extent(&sheet.frames[f], head)?;
        Some(Caption::new(sheet, f, extent))
    });
    captions.collect()
}

/// Whether the parts put other words between two words of a printed line
/// which the parts before kept side by side. A line is divided only where a
/// gap sets its cells apart that other lines share, as a column or a table
/// beside it does.
fn interrupts(sheet: &Sheet, before: &[String], after: &[Part]) -> bool {
    let mut lines = Vec::new();
    for frame in &sheet.frames {
        for (i, line) in frame.lines.iter().enumerate() {
            let mut printed = crate::pdf_lines::Line::default();
            for (c, cell) in line.cells.iter().enumerate() {
                let divided = c > 0 && column_gap(&frame.lines, i, c);
                for (k, word) in cell.text.split_whitespace().enumerate() {
                    printed.push(word, k == 0 && divided, false, 0);
                }
            }
            lines.push(printed);
        }
    }
    let after: Vec<String> = after.iter().map(|p| p.text.clone()).collect();
    crate::pdf_lines::kept(&lines, before, &after).lost > 0
}

/// Lines looked at above and below a gap for the nearest one that reaches
/// across it: the lines of other columns stand between.
const MAX_NEAR: usize = 8;

/// Whether the gap before cell `c` of line `i` is one that the nearest line
/// above or below that reaches across both cells leaves open too, as the
/// lines of a column or the rows of a table beside it do. A wide space in a
/// line, at a change of font for one, has the lines around it printed across
/// it.
fn column_gap(lines: &[super::pdf_sheet::Line], i: usize, c: usize) -> bool {
    let (a, b) = (&lines[i].cells[c - 1], &lines[i].cells[c]);
    let middle = (a.x1 + b.x0) / 2.;
    let reaches = |l: &&super::pdf_sheet::Line| l.cells.iter().any(|k| k.x0 < b.x1 && k.x1 > a.x0);
    let open = |l: &super::pdf_sheet::Line| !l.cells.iter().any(|k| k.x0 < middle && middle < k.x1);
    let above = lines[..i].iter().rev().take(MAX_NEAR).find(reaches);
    let below = lines[i + 1..].iter().take(MAX_NEAR).find(reaches);
    above.into_iter().chain(below).any(open)
}

/// Give each torn caption of a page a block of its own. The text of the page
/// are the blocks from the first one given here to the last of the document.
pub fn mend(
    out: &mut Builder,
    first: usize,
    sheet: &Sheet,
    boxes: &mut Map<String, Value>,
    words: &mut Divided,
) -> Result<bool> {
    let found = captions(sheet);
    if found.is_empty() {
        return Ok(false);
    }
    let doc = &mut out.doc;
    let blocks = doc.blocks[first..].iter().enumerate();
    let parts = blocks.map(|(block, b)| {
        let text = &doc.content[b.start..b.end];
        let movable = matches!(b.kind, Kind::Text | Kind::Heading);
        Part {
            text: text.to_owned(),
            block,
            fixed: !movable || text.trim_start().starts_with('|'),
            place: None,
        }
    });
    let Some(mut page) = Page::new(parts.collect()) else {
        return Ok(false);
    };
    let before: Vec<String> = page.parts.iter().map(|p| p.text.clone()).collect();
    let changed = page.repair(sheet, &found);
    if changed && interrupts(sheet, &before, &page.parts) {
        return Ok(false);
    }
    // Only now is it certain which text the places below belong to.
    page.hyphens(&found, first, words);
    if !changed {
        return Ok(false);
    }
    let parts = page.parts;
    let blocks = doc.blocks.split_off(first);
    let base = blocks[0].start;
    let text = doc.content.split_off(base);
    let places: Vec<_> = (first..first + blocks.len())
        .map(|i| boxes.remove(&i.to_string()))
        .collect();
    for table in doc.tables.iter_mut().filter(|t| t.start_block >= first) {
        for at in [&mut table.start_block, &mut table.end_block] {
            *at = first + parts.partition_point(|p| p.block + first < *at);
        }
    }
    let mut last = None;
    for part in parts {
        let block = &blocks[part.block];
        if let Some(last) = last {
            // Rows of a table follow each other without a blank line.
            let between = if part.block == last {
                "\n\n"
            } else {
                &text[blocks[part.block - 1].end - base..block.start - base]
            };
            out.append(between)?;
        }
        last = Some(part.block);
        let start = out.doc.content.len();
        out.append(&part.text)?;
        let level = block.level.filter(|_| part.text.starts_with('#'));
        let kind = match block.kind {
            Kind::Heading if level.is_none() => Kind::Text,
            kind => kind,
        };
        if let Some(place) = part.place.or_else(|| places[part.block].clone()) {
            boxes.insert(out.doc.blocks.len().to_string(), place);
        }
        out.finish_block(start, kind, block.source.clone(), level)?;
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use doctwill_pdf::{geometry::Rect, layout::TextSpan};

    /// Printed lines as (x, y, size, text), with letters half as wide as high.
    fn sheet(print: &[(f32, f32, f32, &str)]) -> Sheet {
        let span = |&(x, y, size, text): &(f32, f32, f32, &str)| TextSpan {
            text: text.into(),
            bbox: Rect::new(x, y, 0.5 * size * text.chars().count() as f32, size),
            font_size: size,
            ..Default::default()
        };
        let spans: Vec<_> = print.iter().map(span).collect();
        Sheet::new(1, (612., 792.), &spans, &[], &[], false)
    }

    /// The paragraphs of a page after the repair. No letter may come or go.
    fn mended(print: &[(f32, f32, f32, &str)], text: &[&str]) -> Vec<String> {
        let sheet = sheet(print);
        let parts = text.iter().enumerate().map(|(block, text)| Part {
            text: (*text).into(),
            block,
            fixed: text.starts_with('|'),
            place: None,
        });
        let mut page = Page::new(parts.collect()).unwrap();
        let count = |page: &Page| {
            let mut letters = page.chars.clone();
            letters.sort_unstable();
            letters
        };
        let before = count(&page);
        let changed = page.repair(&sheet, &captions(&sheet));
        assert_eq!(before, count(&page));
        let out: Vec<_> = page.parts.into_iter().map(|p| p.text).collect();
        assert_eq!(changed, out != text);
        out
    }

    fn untouched(print: &[(f32, f32, f32, &str)], text: &[&str]) {
        assert_eq!(mended(print, text), text);
    }

    const FIRST: (f32, f32, f32, &str) =
        (50., 500., 10., "Figure 2. Growth of the plants (A) in the");
    const SECOND: (f32, f32, f32, &str) = (50., 488., 10., "first year of the trial and in");
    const THIRD: (f32, f32, f32, &str) = (50., 476., 10., "both plots.");
    const WHOLE: &str = "**Figure 2.** Growth of the plants (**A**) in the first year of the trial and in both plots.";

    #[test]
    fn pieces_become_one_caption() {
        let text = [
            "**Figure 2.** Growth of the plants (",
            "Other words first year of the trial and in both plots.",
            "**A**) in the",
        ];
        assert_eq!(
            mended(&[FIRST, SECOND, THIRD], &text),
            [WHOLE, "Other words"]
        );
        // The code of a character without a meaning is not written.
        let odd = (
            50.,
            500.,
            10.,
            "Figure 2. Growth \u{81}of the plants (A) in the",
        );
        assert_eq!(mended(&[odd, SECOND, THIRD], &text)[0], WHOLE);
    }

    #[test]
    fn pieces_can_stand_in_any_order_and_behind_an_empty_block() {
        let text = [
            "",
            "Other words first year of the trial and in both plots.",
            "**Figure 2.** Growth of the plants (",
            "**A**) in the",
        ];
        let out = mended(&[FIRST, SECOND, THIRD], &text);
        assert_eq!(out, ["", "Other words", WHOLE]);
    }

    #[test]
    fn a_hyphen_can_stand_for_the_end_of_a_later_word() {
        for next in ["to threefold", "and/or right-hand", "und Blattzahl", "or"] {
            assert!(shared(next), "{next}");
        }
        for next in ["to-face", "to\u{2010}face", "tothe", "ing to", "5 to", ""] {
            assert!(!shared(next), "{next}");
        }
    }

    #[test]
    fn divided_words_are_found_by_their_place_in_the_document() {
        let rule = "We weighed them according to the rule.";
        let print = |sign: &'static str| {
            [
                (30., 500., 10., sign),
                (50., 500., 10., "Figure 2. Growth accord-"),
                (50., 488., 10., "ing to the plan"),
                (50., 300., 10., rule),
            ]
        };
        let joined = |sign, blocks: [&str; 3]| {
            let path = std::path::Path::new("plants.pdf");
            let format = doctwill_core::Format::Pdf;
            let mut out = Builder::new(path, format, &[], Default::default()).unwrap();
            for text in blocks {
                let source = doctwill_core::Source::Page { page: 1 };
                out.block(text, Kind::Text, source, None).unwrap();
            }
            let (sheet, mut words) = (sheet(&print(sign)), Divided::default());
            mend(&mut out, 0, &sheet, &mut Map::new(), &mut words).unwrap();
            words.join(&mut out.doc);
            out.doc.content
        };
        let [torn, whole] =
            ["accord- ing", "according"].map(|w| format!("Figure 2. Growth {w} to the plan"));
        for (sign, before) in [
            ("", "Other words"),
            ("", ""),
            ("-", "Other words"),
            ("-", "-"),
        ] {
            let out = joined(sign, [before, &torn, rule]);
            assert_eq!(out.trim(), format!("{before}\n\n{whole}\n\n{rule}").trim());
        }
    }

    #[test]
    fn heading_marks_stay_before_the_caption() {
        let text = [
            "### **Figure 2.** Growth of the plants (",
            "**A**) in the first year of the trial and in both plots.",
        ];
        let out = mended(&[FIRST, SECOND, THIRD], &text);
        assert_eq!(out, [format!("### {WHOLE}")]);
    }

    #[test]
    fn label_of_a_picture_is_not_the_letter_of_the_caption() {
        let label = (300., 700., 10., "A");
        let print = [label, FIRST, SECOND, THIRD];
        let rest = "in the first year of the trial and in both plots.";
        // The page text has lost one of the two letters.
        untouched(&print, &["A", "Figure 2. Growth of the plants (", rest]);
        let both = [
            "A",
            "Figure 2. Growth of the plants (",
            &format!("A) {rest}"),
        ];
        let out = mended(&print, &both);
        assert_eq!(out, ["A", &WHOLE.replace('*', "")]);
    }

    #[test]
    fn number_inside_another_sentence_stays_there() {
        let print = [
            (50., 500., 10., "Figure 2. Growth of the plants in 12"),
            (50., 488., 10., "plots of the house."),
            (50., 300., 10., "We saw 12 in all of the other houses."),
        ];
        // The other line is torn as well and cannot claim its number.
        untouched(
            &print,
            &[
                "Figure 2. Growth of the plants in",
                "We saw 12 in",
                "plots of the house.",
                "all of the other houses.",
            ],
        );
        // Alone on its line it is the missing one.
        let out = mended(
            &print,
            &[
                "Figure 2. Growth of the plants in",
                "12",
                "plots of the house.",
                "We saw in all of the other houses.",
            ],
        );
        assert_eq!(
            out[0],
            "Figure 2. Growth of the plants in 12 plots of the house."
        );
    }

    #[test]
    fn mark_of_a_footnote_stays_where_it_is() {
        let print = [
            (50., 500., 10., "Table 2. Growth of the plants in the first"),
            (50., 488., 10., "year of the trial12"),
        ];
        let parts = [
            "Table 2. Growth of the plants in the first",
            "year of the trial",
        ];
        let caption = parts.join(" ");
        assert_eq!(
            mended(&print, &[parts[0], parts[1], "Other words", "12"]),
            [caption.as_str(), "Other words", "12"]
        );
    }

    #[test]
    fn paragraph_that_goes_on_is_not_cut_in_two() {
        // The last line is too far away for the caption, but not for the text.
        let last = (50., 472., 10., "both plots of the house.");
        untouched(
            &[FIRST, SECOND, last],
            &[
                "Figure 2. Growth of the plants (",
                "A) in the first year of the trial and in both plots of the house.",
            ],
        );
    }

    #[test]
    fn text_printed_over_the_caption_is_no_part_of_it() {
        let other = (50., 494., 10., "The plants had water in each of the weeks");
        untouched(
            &[FIRST, other, SECOND],
            &[
                "Figure 2. Growth of the plants (",
                "A) in the first year of the trial and in",
                "The plants had water in each of the weeks",
            ],
        );
    }

    #[test]
    fn address_of_a_link_is_kept() {
        untouched(
            &[FIRST, SECOND, THIRD],
            &[
                "Figure 2. Growth of the [plants (](https://www.example.org/a)",
                "A) in the first year of the trial and in both plots.",
            ],
        );
    }

    #[test]
    fn no_mark_loses_its_counterpart() {
        untouched(
            &[FIRST, SECOND, THIRD],
            &[
                "Figure 2. Growth of the plants (",
                "**Other words A) in the first year of the trial and in** both plots.",
            ],
        );
    }

    #[test]
    fn lines_of_an_index_stay_apart() {
        let line = |n: usize, title: &str| {
            let text = format!("{title} {} {n}", ".".repeat(50 - title.len()));
            (50., 500. - 12. * n as f32, 10., text)
        };
        let lines = [
            line(1, "Figure 1. Growth of the plants"),
            line(2, "Section 1. The first year"),
            line(3, "Section 2. The second year"),
            line(4, "and the years behind it"),
        ];
        let print: Vec<_> = lines
            .iter()
            .map(|l| (l.0, l.1, l.2, l.3.as_str()))
            .collect();
        let text: Vec<_> = print.iter().map(|l| l.3).collect();
        untouched(&print, &text);
    }

    #[test]
    fn size_can_change_a_little_inside_a_caption() {
        let print = |size| {
            [
                (
                    50.,
                    500.,
                    10.,
                    "Figure 2. Growth of the plants in both groups",
                ),
                (
                    50.,
                    489.,
                    size,
                    "(A) in the first year and (B) in the second year of the trial",
                ),
            ]
        };
        let text = [
            "**Figure 2. Growth of the plants in both groups**",
            "(A) in the first year and (",
            "B) in the second year of the trial",
        ];
        assert_eq!(
            mended(&print(9.5), &text),
            [
                "**Figure 2. Growth of the plants in both groups** (A) in the first year and (B) in the second year of the trial"
            ]
        );
        untouched(&print(9.), &text);
    }

    #[test]
    fn full_stop_ends_a_caption_if_the_next_word_had_room() {
        let first = (
            50.,
            500.,
            10.,
            "Figure 2. Growth of the plants in the first year (A) and",
        );
        let second = (50., 488., 10., "in the second year of the trial.");
        let text = |last: &'static str| {
            [
                "Figure 2. Growth of the plants in the first year (",
                "A) and in the second year of the trial.",
                last,
            ]
        };
        let out =
            |last: &'static str| mended(&[first, second, (50., 476., 10., last)], &text(last));
        let caption = "Figure 2. Growth of the plants in the first year (A) and in the second year of the trial.";
        assert_eq!(out("The house was dry."), [caption, "The house was dry."]);
        let word = "Photosynthetically-active-light was low.";
        assert_eq!(out(word), [format!("{caption} {word}")]);
    }

    #[test]
    fn numbers_that_stood_apart_do_not_become_one() {
        let print = [
            (
                50.,
                500.,
                10.,
                "Figure 2. Plants (A) with a weight of more than 102",
            ),
            (50., 488., 10., "grams in both years of the trial."),
        ];
        let out = mended(
            &print,
            &[
                "Figure 2. Plants (",
                "A) with a weight of more than 10 2 grams in both years of the trial.",
            ],
        );
        assert!(out[0].contains("more than 10 2 grams"), "{out:?}");
    }

    #[test]
    fn the_sentence_below_the_name_of_a_figure_is_its_caption() {
        let print = [
            (50., 500., 8., "FIGURE 2"),
            (50., 490., 8., "Growth of the plants in both years."),
            (50., 450., 10., "The house was dry."),
        ];
        let text = [
            "**FIGURE 2**",
            "Growth of the plants in both years.",
            "The house was dry.",
        ];
        let whole = "**FIGURE 2** Growth of the plants in both years.";
        assert_eq!(mended(&print, &text), [whole, text[2]]);
    }

    #[test]
    fn titles_that_end_on_purpose_stay_apart() {
        untouched(
            &[
                (280., 500., 10., "Table 3"),
                (255., 488., 10., "Income by region"),
                (235., 476., 10., "Years ended 31 December"),
            ],
            &["Table 3", "Income by region", "Years ended 31 December"],
        );
    }
}
