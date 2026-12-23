//! Read a page in the order its producer painted it.
//!
//! Typesetters paint prose column by column, and a table row by row and cell
//! by cell. Box inference can still cut such a line at an accidental gutter,
//! or read a page-wide table one column at a time. Follow the paint order only
//! while every step is also the natural next position on the page, and leave
//! the first view alone unless it separates text which both witnesses join.
use crate::pdf_sheet::Blank;
use doctwill_core::letters::Letter;
use doctwill_core::{Shown, is_currency};
use doctwill_pdf::{
    QuickMap,
    extractors::forms::parted_by_box,
    geometry::{Point, Rect},
    layout::{TextChar, TextSpan, begins, had_room, line_runs_on, runs_on},
    pipeline::converters::{Run, list_sign},
};
use std::{borrow::Cow, collections::HashSet, rc::Rc};

#[path = "pdf_beside.rs"]
mod beside;

/// Visible glyphs on one baseline, in a frame where the text runs upright.
#[derive(Clone)]
pub(crate) struct Bit<'a> {
    pub x0: f32,
    pub x1: f32,
    pub y: f32,
    pub em: f32,
    axis: i8,
    pub span: &'a TextSpan,
    pub text: &'a str,
    /// The number of the first character within the span.
    at: usize,
    before: bool,
    after: bool,
    /// Left and right edges of all characters of the span, if known.
    edges: Option<Rc<[(f32, f32)]>>,
}

/// Bits with ordinary word gaps. Superscripts stay with their base.
#[derive(Clone)]
pub(crate) struct Piece<'a> {
    pub x0: f32,
    pub x1: f32,
    pub y: f32,
    pub em: f32,
    axis: i8,
    pub joint: Joint,
    pub bits: Vec<Bit<'a>>,
}

/// How a piece goes on with the one before it.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Joint {
    /// As it was painted after it.
    Painted,
    /// It is the name of a row whose figures went behind it.
    Name,
    /// It went behind the name of its row.
    Behind,
    /// It has no name, and is no line of the field before it.
    Row,
}

/// One field of a row. Its lines were painted directly below each other.
#[derive(Clone)]
pub(crate) struct Cell<'a> {
    pub x0: f32,
    pub x1: f32,
    pub lines: Vec<Piece<'a>>,
    /// How many rows it covers by the lines around it, from its own down.
    pub rows: usize,
}

#[derive(Clone)]
pub(crate) struct Row<'a> {
    pub cells: Vec<Cell<'a>>,
}

#[derive(Clone)]
pub(crate) struct Group<'a> {
    pub axis: i8,
    pub x0: f32,
    pub x1: f32,
    pub rows: Vec<Row<'a>>,
    /// How many of the first rows are known to be the head of a table.
    pub head: usize,
}

impl<'a> Group<'a> {
    /// A group of these rows, as wide as their fields.
    pub fn of(axis: i8, rows: Vec<Row<'a>>) -> Self {
        let cells = rows.iter().flat_map(|r| &r.cells);
        let x0 = cells.clone().map(|c| c.x0).fold(f32::MAX, f32::min);
        let x1 = cells.map(|c| c.x1).fold(f32::MIN, f32::max);
        Self {
            axis,
            x0,
            x1,
            rows,
            head: 0,
        }
    }
}

fn blank(text: &str) -> bool {
    text.chars().all(|c| c.is_whitespace() || c == '\u{200b}')
}

fn frame(s: &TextSpan) -> (f32, f32, i8) {
    let b = s.bbox;
    match s.rotation_degrees.round() as i32 {
        0 => (b.x, b.y, 0),
        90 => (b.y, -b.x, 1),
        -90 | 270 => (-b.y, b.x, -1),
        180 | -180 => (-b.x, -b.y, 2),
        _ => (b.x, b.y, 3),
    }
}

fn ink(c: char) -> bool {
    !c.is_whitespace() && c != '\u{200b}'
}

// Left and right edges of the characters. The PDF library looks them up by
// character. A blank which it put in itself can take the place of a later one
// and shift the text up to the next match, and a short run can be found in
// another column. The character before a merged run can be as wide as the gap:
// it counts as a common letter then, or as the square of a Chinese character.
pub(crate) fn edges(span: &TextSpan, next: Option<&TextSpan>) -> Option<Rc<[(f32, f32)]>> {
    let n = span.char_x_offsets.len();
    if n == 0
        || span.rotation_degrees != 0.
        || span.char_widths.len() != n
        || span.text.chars().count() != n
    {
        return None;
    }
    let em = size(span);
    let mut wide = false;
    let places = span.char_x_offsets.iter().zip(&span.char_widths);
    let mut kept: Rc<[(f32, f32)]> = places
        .map(|(x, w)| {
            wide |= *w > 1.3 * em;
            (*x, x + w)
        })
        .collect();
    let out = Rc::get_mut(&mut kept)?;
    if wide {
        for ((e, w), c) in out.iter_mut().zip(&span.char_widths).zip(span.text.chars()) {
            if *w > 1.3 * em {
                e.1 = e.0 + if cjk(c) { em } else { 0.6 * em };
            }
        }
    }
    // The first word starts with the box, and no word ends behind it. The box
    // can be too wide, unless the next run starts exactly where it ends. Its
    // first letter with a width starts the word: a soft hyphen in front of it
    // has none, and can stand anywhere.
    let (left, right) = (span.bbox.x, span.bbox.x + span.bbox.width);
    let first = span.text.chars().take_while(|c| ink(*c)).count();
    let last = span.text.chars().rev().take_while(|c| ink(*c)).count();
    let shift = |word: &mut [(f32, f32)], by: f32| {
        word.iter_mut().for_each(|e| *e = (e.0 + by, e.1 + by));
    };
    let anchor = (0..first).find(|&i| out[i].1 > out[i].0).unwrap_or(0);
    let miss = left - out[anchor].0;
    if miss.abs() > 0.5 * em {
        shift(&mut out[..first], miss);
    }
    let next = next.filter(|t| (t.bbox.y - span.bbox.y).abs() < 0.2 * em);
    let miss = right - out[n - 1].1;
    let exact = next.is_some_and(|t| (t.bbox.x - right).abs() < 0.35 * em);
    if last < n && (miss < -0.5 * em || miss > 0.5 * em && exact) {
        shift(&mut out[n - last..], miss);
    }
    // The pen goes on by the space between letters behind the last letter too, and a letter for which the
    // font gives no width has that of a whole square. The run that is painted next can stand there, and
    // the letter ends where it begins.
    let end = span.text.chars().rev().position(ink).map(|i| n - 1 - i);
    if let (Some(next), Some(last)) = (next, end)
        && (span.char_spacing > 0. || out[last].1 - out[last].0 > 0.95 * em)
        && (out[last].0 + 0.2 * em..out[last].1).contains(&next.bbox.x)
    {
        out[last].1 = next.bbox.x;
    }
    // Where the previous character has to end.
    let mut next = f32::MAX;
    for (i, c) in (0..n).rev().zip(span.text.chars().rev()) {
        let (x0, x1) = out[i];
        if !ink(c) {
            let step = out.get(i + 1).map_or(0., |e| e.0 - x0);
            next -= if step > 0. {
                step.min(x1 - x0)
            } else {
                x1 - x0
            };
            continue;
        }
        if x1 > next {
            // Kerning takes a part of the width away, a wrong place all of it.
            let part = next - x0 > 0.4 * (x1 - x0);
            out[i] = (if part { x0 } else { next - x1 + x0 }, next);
        }
        next = out[i].0;
    }
    let start = span.text.chars().position(ink).map_or(left, |i| out[i].0);
    let end = span.text.chars().rev().position(ink);
    let end = end.map_or(right, |i| out[n - 1 - i].1);
    (start > left - em && end < right + em).then_some(kept)
}

/// Where each word of a run begins and ends, if the places of its letters are known.
pub(crate) fn words(span: &TextSpan) -> Option<Vec<(f32, f32)>> {
    let edges = edges(span, None)?;
    let letters: Vec<(char, (f32, f32))> = (span.text.chars().zip(edges.iter().copied())).collect();
    let words = letters
        .split(|letter| !ink(letter.0))
        .filter(|w| !w.is_empty());
    Some(words.map(|w| (w[0].1.0, w[w.len() - 1].1.1)).collect())
}

/// The size of the letters. A tiny sign can be joined with the large letters behind it, and the box has
/// the height of the larger ones.
pub(crate) fn size(span: &TextSpan) -> f32 {
    let (size, height) = (span.font_size.abs(), span.bbox.height);
    let joined = height > 2. * size && span.rotation_degrees == 0.;
    (if joined { height } else { size }).clamp(1., 200.)
}

// A run can hold several fields of a monospaced report, or end in blanks that
// reach into the next column. Measure the ink, and cut at a column gap.
fn bits<'a>(span: &'a TextSpan, next: Option<&TextSpan>, out: &mut Vec<Bit<'a>>) {
    let (x, y, axis) = frame(span);
    let em = size(span);
    let text = span.text.as_str();
    let edges = edges(span, next);
    let mut push = |from: usize, to: usize, at: usize, x0: f32, x1: f32| {
        out.push(Bit {
            x0,
            x1: x1.max(x0),
            y,
            em,
            axis,
            span,
            text: &text[from..to],
            at,
            before: text[..from].ends_with(char::is_whitespace),
            after: text[to..].starts_with(char::is_whitespace),
            edges: edges.clone(),
        });
    };
    if let Some(edges) = &edges {
        let mut open: Option<(usize, usize, f32)> = None;
        let (mut end, mut right, mut word) = (0, 0., false);
        for (n, ((at, c), (x0, x1))) in text.char_indices().zip(edges.iter()).enumerate() {
            if !ink(c) {
                continue;
            }
            if let Some((from, first, start)) = open
                && x0 - right > 1.05 * em
                && word
            {
                push(from, end, first, start, right);
                open = None;
            }
            if open.is_none() {
                (open, word) = (Some((at, n, *x0)), false);
            }
            word |= c.is_letter_or_digit();
            end = at + c.len_utf8();
            right = *x1;
        }
        if let Some((from, first, start)) = open {
            push(from, end, first, start, right);
        }
        return;
    }
    let first = text.find(ink).unwrap_or(0);
    let last = text.rfind(ink).map_or(text.len(), |i| {
        i + text[i..].chars().next().map_or(0, char::len_utf8)
    });
    let width = |s: &str| 0.25 * em * s.chars().count() as f32;
    let room = span.bbox.width.clamp(0., 4.8 * width(text));
    let (lead, trail) = (width(&text[..first]), width(&text[last..]));
    let scale = if lead + trail > room * 0.8 { 0. } else { 1. };
    let at = text[..first].chars().count();
    let (start, mut end) = (x + lead * scale, x + room - trail * scale);
    // The blank behind a sign can be as wide as any sign of its font, and reach over the words.
    let mut ink = text[first..last].chars();
    if last < text.len()
        && ink.next().is_some_and(list_sign)
        && ink.next().is_none()
        && let Some((x, below, turned)) = next.map(frame)
        && turned == axis
        && (below - y).abs() < 0.2 * em
        && x > start
    {
        end = end.min(x);
    }
    push(first, last, at, start, end);
}

// Moves of the pen on one line that are narrower than most of a common blank.
// In narrow type they part words. They can space the letters of a word too, but
// then most of them stand beside a single letter.
fn part_words(bits: &mut [Bit], moves: &mut Vec<usize>) {
    let word = |part: Option<&str>| {
        part.is_some_and(|w| {
            w.chars()
                .filter(|c| c.is_letter_or_digit())
                .nth(1)
                .is_some()
        })
    };
    let between = moves.iter().filter(|&&i| {
        word(bits[i - 1].text.split_whitespace().next_back())
            && word(bits[i].text.split_whitespace().next())
    });
    if 2 * between.count() > moves.len() {
        moves.iter().for_each(|&i| bits[i].before = true);
    }
    moves.clear();
}

// Bits of all runs in paint order. A blank run painted between two others on
// their line parts them if the next one starts behind most of it: a run
// painted over the start of a blank is no new word. Where the positions of
// the characters are unknown, the blank alone parts them. Next to ideographs,
// which need no blanks between words, it parts nothing.
fn painted<'a>(spans: &[&'a TextSpan]) -> Vec<Bit<'a>> {
    let mut out: Vec<Bit> = Vec::with_capacity(spans.len());
    let mut space: Option<(f32, f32, bool)> = None;
    let mut moves: Vec<usize> = Vec::new();
    for (i, s) in spans.iter().enumerate() {
        if blank(&s.text) {
            let (x, y, _) = frame(s);
            space = Some((x + s.bbox.width * 2. / 3., y, s.offset_semantic));
            continue;
        }
        let next = spans[i + 1..].iter().find(|t| !blank(&t.text)).copied();
        let from = out.len();
        let last = out
            .last()
            .map(|b| (b.edges.is_none(), b.text.chars().next_back()));
        bits(s, next, &mut out);
        if let [.., a, b] = &out[..out.len().min(from + 1)]
            && (a.axis != b.axis || (a.y - b.y).abs() > 0.5 * b.em)
        {
            part_words(&mut out, &mut moves);
        }
        if let (Some((at, y, moved)), Some((guessed, end)), Some(b)) =
            (space.take(), last, out.get_mut(from))
            && (y - b.y).abs() <= 0.5 * b.em
            && !(end.is_some_and(cjk) || b.text.starts_with(cjk))
        {
            b.before |= guessed || b.edges.is_none() || b.x0 >= at;
            if moved && !b.before {
                moves.push(from);
            }
        }
    }
    part_words(&mut out, &mut moves);
    out
}

impl<'a> Bit<'a> {
    fn rect(&self) -> Rect {
        let r = self.span.bbox;
        match self.axis {
            0 => Rect {
                x: self.x0,
                width: self.x1 - self.x0,
                ..r
            },
            1 => Rect {
                x: r.x - r.height,
                y: r.y,
                width: r.height,
                height: r.width,
            },
            -1 => Rect {
                x: r.x,
                y: r.y - r.width,
                width: r.height,
                height: r.width,
            },
            _ => r,
        }
    }

    fn centre(&self) -> Point {
        self.rect().center()
    }

    /// Whether a blank or a gap parts the first character from the next one
    /// of the bit, if there is one.
    pub(crate) fn apart(&self) -> Option<bool> {
        if self.text.chars().nth(1)?.is_whitespace() {
            return Some(true);
        }
        let Some(edges) = self.edges.as_ref() else {
            return Some(false);
        };
        let pair = edges.get(self.at..self.at + 2);
        Some(matches!(pair, Some([a, b]) if b.0 - a.1 > 0.15 * self.em))
    }

    /// The bit as the lines of its column see it.
    pub(crate) fn run(&self) -> Run<'a> {
        let count = self.text.chars().count();
        let width = |from: usize, n: usize| {
            let edges = self.edges.as_ref();
            match edges.and_then(|edges| edges.get(self.at + from..self.at + from + n)) {
                Some([a, .., b]) => (b.1 - a.0).max(a.1 - b.0),
                Some([a]) => a.1 - a.0,
                Some([]) => 0.,
                None => (self.x1 - self.x0) * n as f32 / count.max(1) as f32,
            }
        };
        let bold = self.span.font_weight.is_bold();
        Run::new(self.text, (self.x0, self.x1), self.y, self.em, bold, width)
    }

    /// Its words, if the places of the letters are known.
    fn words(&self) -> Option<Vec<Self>> {
        let edges = self.edges.as_ref()?.get(self.at..)?;
        let mut out: Vec<Self> = Vec::new();
        let mut from = None;
        for (n, ((at, c), &(x0, x1))) in self.text.char_indices().zip(edges).enumerate() {
            if !ink(c) {
                from = None;
                continue;
            }
            if from.is_none() {
                out.push(Self {
                    x0,
                    at: self.at + n,
                    before: at > 0 || self.before,
                    after: true,
                    ..self.clone()
                });
            }
            let word = out.last_mut()?;
            word.text = &self.text[*from.get_or_insert(at)..at + c.len_utf8()];
            word.x1 = x1.max(word.x0);
        }
        out.last_mut()?.after = self.after;
        Some(out)
    }

    /// What stands before one of its characters, if anything does, and what begins there.
    fn parted(&self, byte: usize) -> Option<(Option<Self>, Self)> {
        let head = self.text[..byte].trim_end();
        if head.is_empty() {
            return Some((None, self.clone()));
        }
        let edges = self.edges.as_ref()?.get(self.at..)?;
        let from = self.text[..byte].chars().count();
        let left = Self {
            x1: edges.get(head.chars().count() - 1)?.1,
            text: head,
            after: true,
            ..self.clone()
        };
        let right = Self {
            x0: edges.get(from)?.0,
            text: &self.text[byte..],
            at: self.at + from,
            before: true,
            ..self.clone()
        };
        Some((Some(left), right))
    }

    /// Cut at a blank which covers the range from `x0` to `x1`, and with `apart` also between two
    /// letters without one that are set apart there.
    fn cut(&self, x0: f32, x1: f32, apart: bool) -> Option<(Self, Self)> {
        let edges = self.edges.as_ref()?.get(self.at..)?;
        let near = 0.2 * self.em;
        // Where the last letter ends in the text and on the page, and where it ends if the space
        // that is set behind each letter does not count.
        let mut left: Option<(usize, f32, f32)> = None;
        for (n, ((at, c), &(from, to))) in self.text.char_indices().zip(edges).enumerate() {
            if !ink(c) {
                continue;
            }
            let right = left.and_then(|(end, right, own)| {
                let wide = apart && from - own >= 0.15 * self.em;
                (end < at).then_some(right).or(wide.then_some(own))
            });
            if let (Some((end, ..)), Some(right)) = (left, right)
                && right <= x0 + near
                && from >= x1 - near
            {
                let (mut a, mut b) = (self.clone(), self.clone());
                a.text = &self.text[..end];
                a.x1 = right.max(a.x0);
                b.text = &self.text[at..];
                b.x0 = from.min(b.x1);
                b.at += n;
                (a.after, b.before) = (false, false);
                return Some((a, b));
            }
            left = Some((at + c.len_utf8(), to, to.min(from + widest(c) * self.em)));
        }
        None
    }

    /// Cut between two letters at a white place, whether or not the producer put a blank there.
    fn split(&self, x: f32) -> Option<(Self, Self)> {
        let edges = self.edges.as_ref()?.get(self.at..)?;
        let mut left: Option<(usize, f32)> = None;
        for (n, ((at, c), &(from, to))) in self.text.char_indices().zip(edges).enumerate() {
            if !ink(c) {
                continue;
            }
            if let Some((end, right)) = left
                && from >= x
            {
                let (mut a, mut b) = (self.clone(), self.clone());
                a.text = &self.text[..end];
                a.x1 = right.max(a.x0);
                b.text = &self.text[at..];
                b.x0 = from.min(b.x1);
                b.at += n;
                (a.after, b.before) = (true, true);
                return Some((a, b));
            }
            left = Some((at + c.len_utf8(), to));
        }
        None
    }

    /// Whether the producer painted a blank between the bit and the next one on its line.
    pub fn spaced(&self, next: &Self) -> bool {
        (self.after || next.before) && space(self, next) == " "
    }

    /// The part of its run that the bit holds, as a run of its own.
    pub fn part(&self) -> TextSpan {
        let mut run = self.span.clone();
        if self.text.trim().len() == run.text.trim().len() {
            return run;
        }
        let all = run.text.chars().count();
        let held = self.at..self.at + self.text.chars().count();
        for places in [&mut run.char_widths, &mut run.char_x_offsets] {
            *places = match places.get(held.clone()) {
                Some(part) if places.len() == all => part.to_vec(),
                _ => Vec::new(),
            };
        }
        run.text = self.text.to_owned();
        (run.bbox.x, run.bbox.width) = (self.x0, self.x1 - self.x0);
        run
    }
}

/// How wide a letter can be in ems.
fn widest(c: char) -> f32 {
    if cjk(c) || !c.is_letter_or_digit() || matches!(c, 'm' | 'w' | 'M' | 'W') {
        1.
    } else {
        0.8
    }
}

// Smaller than its neighbour, or a few digits of the same size off the line, as in "[31]".
const SMALL: f32 = 0.88;

fn marked(b: &Bit, em: f32, rise: f32) -> bool {
    let number = |text: &str| {
        let inside = text.strip_prefix('[').and_then(|t| t.strip_suffix(']'));
        let digits = inside.unwrap_or(text);
        digits.len() <= 3 && digits.bytes().all(|c| c.is_ascii_digit())
    };
    b.em < SMALL * em
        || b.span.text_rise.abs() >= 0.1
        || rise.abs() >= 0.2 && b.em < 1.05 * em && number(b.text)
}

// A producer can paint the scripts of a line before or after its text. The
// text then has a hole exactly where the script stands.
fn nest(bits: Vec<Bit>) -> Vec<Bit> {
    let fits = |s: &Bit, b: &Bit| {
        let rise = (s.y - b.y) / b.em;
        s.axis == b.axis
            && marked(s, b.em, rise)
            && (-0.5..0.85).contains(&rise)
            && s.x0 > b.x0
            && s.x1 < b.x1
            && s.text.len() <= 16
            && b.span.text.len() <= 600
    };
    let mut out: Vec<Bit> = Vec::with_capacity(bits.len());
    for b in bits {
        let mut held = Vec::new();
        while held.len() < 64
            && let Some(s) = out.pop_if(|s| fits(s, &b) && b.cut(s.x0, s.x1, false).is_some())
        {
            held.push(s);
        }
        held.push(b);
        for b in held.into_iter().rev() {
            let from = out.len().saturating_sub(6);
            let hole = (from..out.len())
                .rev()
                .filter(|&i| fits(&b, &out[i]))
                .find_map(|i| Some((i, out[i].cut(b.x0, b.x1, false)?)));
            match hole {
                Some((i, (left, right))) => {
                    out.splice(i..=i, [left, b, right]);
                }
                None => out.push(b),
            }
        }
    }
    out
}

impl<'a> Piece<'a> {
    /// Whether the piece runs from left to right.
    pub fn level(&self) -> bool {
        self.axis == 0
    }

    /// The text of the piece as a reading writes it.
    pub fn text(&self) -> String {
        let mut out = String::new();
        for (i, b) in self.bits.iter().enumerate() {
            if i > 0 {
                out.push_str(space(&self.bits[i - 1], b));
            }
            bit_text(self, b, &mut out);
        }
        out
    }

    /// Its words, if the places of the letters are known.
    pub fn words(&self) -> Option<Vec<Self>> {
        let mut out: Vec<Self> = Vec::new();
        for bit in &self.bits {
            for word in bit.words()? {
                match out.last_mut() {
                    Some(last) if space(&last.bits[last.bits.len() - 1], &word).is_empty() => {
                        last.x1 = last.x1.max(word.x1);
                        last.bits.push(word);
                    }
                    _ => out.push(self.with(vec![word])),
                }
            }
        }
        Some(out)
    }

    /// The piece before a character of one of its bits, and the piece from there on.
    pub fn parted(&self, bit: usize, byte: usize) -> Option<(Self, Self)> {
        let (head, tail) = self.bits[bit].parted(byte)?;
        let left: Vec<_> = self.bits[..bit].iter().cloned().chain(head).collect();
        let right = std::iter::once(tail).chain(self.bits[bit + 1..].iter().cloned());
        (!left.is_empty()).then(|| (self.with(left), self.with(right.collect())))
    }

    /// A drop cap is as high as some lines, so that whole lines beside it pass for its marks. Here they stand on
    /// their own.
    pub fn freed(self) -> Vec<Self> {
        let small = |b: &Bit| 2.0 * b.em < self.em;
        let beside = self.bits.iter().filter(|b| small(b));
        if beside.map(|b| b.text.len()).sum::<usize>() <= 16 {
            return vec![self];
        }
        let (lines, letter): (Vec<Bit>, Vec<Bit>) = self.bits.into_iter().partition(small);
        join(letter).into_iter().chain(join(lines)).collect()
    }

    /// The white between its words: where a word ends and where the next one starts.
    pub fn gaps(&self) -> Vec<(f32, f32)> {
        let (mut out, mut last) = (Vec::new(), None::<f32>);
        let mut word = |x0: f32, x1: f32, apart: bool| {
            if let Some(right) = last
                && x0 > right
                && (apart || x0 - right > 0.45 * self.em)
            {
                out.push((right, x0));
            }
            last = Some(last.map_or(x1, |right| right.max(x1)));
        };
        for bit in &self.bits {
            let mut apart = bit.before;
            let Some(edges) = bit.edges.as_ref().and_then(|e| e.get(bit.at..)) else {
                word(bit.x0, bit.x1, apart);
                continue;
            };
            for (c, &(x0, x1)) in bit.text.chars().zip(edges) {
                if ink(c) {
                    word(x0, x1, apart);
                }
                apart = !ink(c);
            }
        }
        out
    }

    /// The way from each bit to the next one on its line, to the right and up. Raised marks do not count.
    pub fn steps(&self) -> impl Iterator<Item = (f32, f32)> {
        // The words of a scan can have sizes of their own.
        let same = |pair: &&[Bit]| {
            let (a, b) = (pair[0].em, pair[1].em);
            a <= 1.2 * b && b <= 1.2 * a && pair[1].x0 > pair[0].x0
        };
        let level = |pair: &&[Bit]| (pair[1].y - pair[0].y).abs() <= 0.35 * pair[0].em;
        let pairs = self.bits.windows(2).filter(|_| self.axis == 0);
        pairs
            .filter(same)
            .filter(level)
            .map(|pair| (pair[1].x0 - pair[0].x0, pair[1].y - pair[0].y))
    }

    /// Its parts on the left and on the right of a white place.
    pub fn cut(self, x: f32) -> (Option<Self>, Option<Self>) {
        if self.x1 <= x {
            return (Some(self), None);
        }
        if self.x0 >= x {
            return (None, Some(self));
        }
        let (mut left, mut right) = (Vec::new(), Vec::new());
        for bit in &self.bits {
            let inside = bit.x0 < x && bit.x1 > x;
            match inside.then(|| bit.split(x)).flatten() {
                Some((a, b)) => {
                    left.push(a);
                    right.push(b);
                }
                None if bit.x0 + bit.x1 < 2.0 * x => left.push(bit.clone()),
                None => right.push(bit.clone()),
            }
        }
        let part = |bits: Vec<Bit<'a>>| (!bits.is_empty()).then(|| self.with(bits));
        (part(left), part(right))
    }

    /// A piece of these bits on the same line.
    pub fn with(&self, bits: Vec<Bit<'a>>) -> Self {
        Self {
            x0: bits.iter().map(|b| b.x0).fold(f32::MAX, f32::min),
            x1: bits.iter().map(|b| b.x1).fold(f32::MIN, f32::max),
            bits,
            ..*self
        }
    }

    /// Whether its first word or its last one begins like a number and another one does not.
    pub fn names_value(&self) -> bool {
        let mut words = self.bits.iter().flat_map(|b| b.text.split_whitespace());
        let digit = |w: &str| w.starts_with(|c: char| c.is_ascii_digit() || "$€£¥".contains(c));
        let (Some(first), Some(last)) = (words.next(), words.next_back()) else {
            return false;
        };
        digit(first) != digit(last)
    }

    /// Whether at least two of its words begin like a number or are a dash in the place of one.
    pub fn counts(&self) -> bool {
        let words = |b: &'_ Bit<'a>| b.text.split_whitespace();
        let number = |w: &&str| {
            let digit = |c: char| c.is_ascii_digit();
            w.starts_with(digit)
                || w.starts_with(['(', '-', '−', '–', '$', '.']) && w.contains(digit)
                || matches!(*w, "-" | "−" | "–" | "—")
        };
        self.bits
            .iter()
            .flat_map(words)
            .filter(number)
            .nth(1)
            .is_some()
    }

    /// Where the paint order starts and ends this piece.
    pub fn painted(&self) -> (usize, usize) {
        let at = || self.bits.iter().map(|b| b.span.sequence);
        (at().min().unwrap_or(0), at().max().unwrap_or(0))
    }

    fn new(b: Bit<'a>) -> Self {
        Self {
            x0: b.x0,
            x1: b.x1,
            y: b.y,
            em: b.em,
            axis: b.axis,
            joint: Joint::Painted,
            bits: vec![b],
        }
    }

    fn add(&mut self, b: Bit<'a>) -> Option<Bit<'a>> {
        let Some(mark) = End::of(self).next(&b) else {
            return Some(b);
        };
        if mark {
            self.em = b.em;
            self.y = b.y;
        }
        self.x1 = self.x1.max(b.x1);
        self.x0 = self.x0.min(b.x0);
        self.bits.push(b);
        None
    }

    /// Take the bits of a piece that goes on from this one, as if they had
    /// been painted next.
    fn extend(&mut self, q: Piece<'a>) {
        if End::of(self).next(&q.bits[0]) == Some(true) {
            self.em = q.em;
            self.y = q.y;
        }
        self.x0 = self.x0.min(q.x0);
        self.x1 = self.x1.max(q.x1);
        self.bits.extend(q.bits);
    }

    /// Where the bits of a short piece fill a place that this piece leaves
    /// for them: a hole in one of its bits, the space between two of them,
    /// or the space between its last bit and the glyphs without text that it
    /// goes on over. The index of the bit before the place, and whether the
    /// place is a hole.
    fn place(&self, q: &Piece) -> Option<(usize, bool)> {
        if q.axis != self.axis || !(self.x0 < q.x0 && q.x1 < self.x1) {
            return None;
        }
        let next = self.bits.partition_point(|b| b.x0 < q.x0);
        let before = next.checked_sub(1)?;
        let b = &self.bits[before];
        if q.x1 < b.x1 {
            // A hole in a run, as `nest` fills one for a script painted
            // next to it.
            let s = &q.bits[0];
            let rise = (s.y - b.y) / b.em;
            let fits = q.bits.len() == 1
                && marked(s, b.em, rise)
                && (-0.5..0.85).contains(&rise)
                && s.text.len() <= 16
                && b.span.text.len() <= 600;
            return (fits && b.cut(q.x0, q.x1, false).is_some()).then_some((before, true));
        }
        let left = End {
            x1: b.x1,
            ..End::of(self)
        };
        // Behind the last bit, the place is the one before the glyphs without
        // text that the piece goes on over.
        let fits = left.next(&q.bits[0]).is_some()
            && (self.bits.get(next)).is_none_or(|after| End::of(q).next(after).is_some());
        fits.then_some((before, false))
    }

    fn put(&mut self, at: usize, hole: bool, q: Piece<'a>) {
        if hole {
            let s = q.bits.into_iter().next();
            if let Some(s) = s
                && let Some((left, right)) = self.bits[at].cut(s.x0, s.x1, false)
            {
                self.bits.splice(at..=at, [left, s, right]);
            }
        } else {
            self.bits.splice(at + 1..at + 1, q.bits);
        }
    }
}

/// The end of the text of a line so far, as the next bit on the line sees it.
#[derive(Clone, Copy)]
struct End {
    x0: f32,
    x1: f32,
    y: f32,
    em: f32,
    axis: i8,
}

impl End {
    fn of(p: &Piece) -> Self {
        Self {
            x0: p.x0,
            x1: p.x1,
            y: p.y,
            em: p.em,
            axis: p.axis,
        }
    }

    /// Whether `b` goes on from here on the line, and if so whether the line
    /// so far is only a raised mark, e.g. a footnote number, so that `b`
    /// gives it its baseline.
    fn next(&self, b: &Bit) -> Option<bool> {
        // The recognised text of a scan gives a dash the size that fits its length.
        let dash = b.em > 1.3 * self.em && b.text.chars().all(|c| "-–—".contains(c));
        let em = if dash { self.em } else { self.em.max(b.em) };
        let gap = b.x0 - self.x1;
        let rise = (b.y - self.y) / em;
        if b.axis != self.axis || self.axis == 3 || gap < -0.35 * em || b.x1 < self.x0 {
            return None;
        }
        let script = marked(b, self.em, rise);
        let mark = !script && self.em < SMALL * b.em;
        let joined = if rise.abs() <= 0.17 {
            gap < 0.8 * em
        } else if script {
            gap < 0.45 * em && (-0.5..0.85).contains(&rise)
        } else {
            mark && gap < 0.45 * em && (-0.85..0.5).contains(&rise)
        };
        joined.then_some(mark)
    }
}

impl<'a> Cell<'a> {
    pub fn of(lines: Vec<Piece<'a>>) -> Self {
        Self {
            x0: lines.iter().map(|l| l.x0).fold(f32::MAX, f32::min),
            x1: lines.iter().map(|l| l.x1).fold(f32::MIN, f32::max),
            lines,
            rows: 1,
        }
    }
    fn push(&mut self, p: Piece<'a>) {
        self.x0 = self.x0.min(p.x0);
        self.x1 = self.x1.max(p.x1);
        self.lines.push(p);
    }
    // All lines of a field can have gone to the ones beside it. It counts for no row then.
    pub fn top(&self) -> f32 {
        self.lines.first().map_or(f32::MIN, |line| line.y)
    }
    pub fn low(&self) -> f32 {
        self.lines.iter().map(|l| l.y).fold(f32::MAX, f32::min)
    }
    pub fn em(&self) -> f32 {
        self.lines.first().map_or(0., |line| line.em)
    }
    /// Characters in the field, wherever they are.
    pub fn length(&self) -> usize {
        let bits = self.lines.iter().flat_map(|l| &l.bits);
        bits.map(|b| b.text.chars().count()).sum()
    }
}

impl Row<'_> {
    pub fn top(&self) -> f32 {
        self.cells.iter().map(Cell::top).fold(f32::MIN, f32::max)
    }
    pub fn low(&self) -> f32 {
        self.cells.iter().map(Cell::low).fold(f32::MAX, f32::min)
    }
    pub fn em(&self) -> f32 {
        self.cells.iter().map(Cell::em).fold(0., f32::max)
    }
    pub fn x0(&self) -> f32 {
        self.cells.iter().map(|c| c.x0).fold(f32::MAX, f32::min)
    }
    pub fn x1(&self) -> f32 {
        self.cells.iter().map(|c| c.x1).fold(f32::MIN, f32::max)
    }
}

impl<'a> Group<'a> {
    fn new(p: Piece<'a>) -> Self {
        Self {
            axis: p.axis,
            x0: p.x0,
            x1: p.x1,
            rows: vec![Row {
                cells: vec![Cell::of(vec![p])],
            }],
            head: 0,
        }
    }

    // Return the piece if the producer moved on to another part of the page.
    fn add(&mut self, p: Piece<'a>) -> Option<Piece<'a>> {
        if p.axis != self.axis || p.axis == 3 {
            return Some(p);
        }
        let (gx0, gx1) = (self.x0, self.x1);
        let row = self.rows.last_mut().unwrap();
        let (top, low) = (row.top(), row.low());
        let em = row.em().max(p.em);
        let n = row.cells.len();
        let left = if n > 1 { row.cells[n - 2].x1 } else { f32::MAX };
        // A bullet above a row that begins with one is in the next column of a list.
        let listed = n > 1
            && p.y > top + 0.45 * em
            && lone_bullet(&p.text())
            && lone_bullet(&row.cells[0].lines[0].text());
        // A line far above the first row of a table that also begins far to the left of it, in sizes of its
        // letters, is the title of the page and not one of the table.
        let joined = |row: &Row| {
            let mut lines = row.cells.iter().flat_map(|cell| &cell.lines);
            lines.any(|line| line.joint == Joint::Behind)
        };
        let far = low - p.y > 4.5 * p.em && row.x0() < p.x0 - 3. * p.em;
        if p.joint == Joint::Name && far && !joined(row) {
            return Some(p);
        }
        let cell = row.cells.last_mut().unwrap();
        if n.max(cell.lines.len()) > 400 {
            return Some(p);
        }
        let shared = |x0: f32, x1: f32| p.x1.min(x1) - p.x0.max(x0);
        let narrow = (p.x1 - p.x0).min(cell.x1 - cell.x0).max(0.1);
        let last = cell.lines.last().unwrap();
        let drop = last.y - p.y;
        // The sign of an item stands alone below a sentence of the field, and `p` is its text.
        let item = drop.abs() < 0.3 * em
            && (-0.1 * em..4. * em).contains(&(p.x0 - last.x1))
            && names_item(&last.text());
        // The rest of a line that is set to the width of its field, whose blanks can be as wide as the
        // gap between two fields. Another line of the field ends where it does. A number that stands
        // apart can be a value. The raised sign of a note stands close to the word before it.
        let gap = p.x0 - last.x1;
        let wide = || {
            if p.text().contains(char::is_alphabetic) {
                4.
            } else {
                1.2
            }
        };
        let rest = cell.lines.len() > 1
            && p.x1 <= cell.x1 + 0.3 * em
            && (drop.abs() < 0.2 * em && gap >= 0. && gap < wide() * em
                || (-0.85 * em..=-0.2 * em).contains(&drop)
                    && gap.abs() < 0.5 * em
                    && names_note(&p.text()));
        let level = p.y <= top + 3.2 * em && p.y >= low - 0.6 * em;
        if p.joint == Joint::Row {
            // Nothing above it goes on with it.
            if low - p.y < 0.45 * em || low - p.y > 9. * em {
                return Some(p);
            }
            self.rows.push(Row {
                cells: vec![Cell::of(vec![p.clone()])],
            });
        } else if !listed && p.x0 >= cell.x1 - 0.3 * em && level {
            // Next field of the row. Centred fields may start higher.
            row.cells.push(Cell::of(vec![p.clone()]));
        } else if item {
            let mut line = cell.lines.pop().unwrap();
            line.x1 = p.x1;
            line.em = p.em;
            line.bits.extend(p.bits.iter().cloned());
            cell.push(line);
        } else if rest {
            let line = cell.lines.last_mut().unwrap();
            line.x1 = p.x1;
            line.em = line.em.max(p.em);
            line.bits.extend(p.bits.iter().cloned());
        } else if p.x0 > left - 0.3 * em
            && drop > 0.45 * em
            && drop < 3.3 * em
            && shared(cell.x0, cell.x1) >= 0.5 * narrow
            // An entry of contents ends with the number of its page: "4.1" below it begins the next one.
            && !super::contents::entry(&[last])
        {
            row.cells.last_mut().unwrap().push(p.clone());
        } else if low - p.y > 0.45 * em
            && low - p.y < 4.5 * em
            && shared(gx0, gx1) >= 0.5 * (p.x1 - p.x0).min(gx1 - gx0)
        {
            self.rows.push(Row {
                cells: vec![Cell::of(vec![p.clone()])],
            });
        } else {
            return Some(p);
        }
        self.x0 = self.x0.min(p.x0);
        self.x1 = self.x1.max(p.x1);
        None
    }
}

/// Whether a text can be the sign of a note: "2", "[27]", "*".
pub(super) fn names_note(text: &str) -> bool {
    text.chars().count() <= 5 && !text.contains(char::is_alphabetic)
}

/// Whether a text is the bullet of an item and nothing else.
fn lone_bullet(text: &str) -> bool {
    let mut signs = text.trim().chars();
    signs.next().is_some_and(super::compose::bullet) && signs.next().is_none()
}

/// Whether a text is the sign or the number of an item. Digits alone can be a value.
fn names_item(text: &str) -> bool {
    let digits = |c: char| c.is_ascii_digit() || c.is_whitespace();
    super::columns::enumerator(text) && !text.chars().all(digits)
}

/// Visible pieces of a page in paint order, or none if the page needs a
/// different treatment (right-to-left or vertical scripts, broken geometry).
pub(crate) fn pieces(spans: &[TextSpan]) -> Option<Vec<Piece<'_>>> {
    pieces_over(spans, &[], false)
}

/// The pieces of a page on which `blanks`, glyphs that pdf_oxide reads as no
/// letter, take their room as the first view gives it to them. `ordered`: each run holds a whole
/// stretch of a line, also one that is read from the right.
pub(crate) fn pieces_over<'a>(
    spans: &'a [TextSpan],
    blanks: &[Blank],
    ordered: bool,
) -> Option<Vec<Piece<'a>>> {
    if spans.len() > 20_000 {
        return None;
    }
    let mut items: Vec<_> = spans.iter().collect();
    items.sort_by_key(|s| s.sequence);
    for s in items.iter().filter(|s| !blank(&s.text)) {
        let b = s.bbox;
        if s.wmode != 0
            || !ordered
                && !s.text.is_ascii()
                && (s.text.chars())
                    .any(|c| matches!(c, '\u{0590}'..='\u{08ff}' | '\u{fb1d}'..='\u{fefc}'))
            || ![b.x, b.y, b.width, b.height, s.font_size]
                .iter()
                .all(|v| v.is_finite() && v.abs() < 1e6)
        {
            return None;
        }
    }
    let pieces = join(nest(painted(&items)));
    let lines = beside::Lines::of(&pieces);
    let mut pieces = lines.part(pieces);
    fill(&mut pieces, blanks);
    let mut pieces = mend(pieces, &lines);
    signs_first(&mut pieces);
    Some(pieces)
}

/// Puts the sign of a currency before its amount. Some producers paint the amount first and then
/// the sign to the left of it, and the next amount seems to follow the sign.
fn signs_first(pieces: &mut [Piece]) {
    let sign =
        |p: &Piece| matches!(&p.bits[..], [bit] if bit.text.len() < 8 && is_currency(bit.text));
    for i in 1..pieces.len() {
        let [amount, piece] = &pieces[i - 1..=i] else {
            continue;
        };
        if !sign(piece) || sign(amount) {
            continue;
        }
        let em = amount.em.max(piece.em);
        let level = |p: &Piece| p.axis == piece.axis && (p.y - piece.y).abs() < 0.25 * em;
        let before = level(amount) && piece.x1 <= amount.x0 + 0.1 * em;
        // Nothing that is painted next stands between the two.
        let between = |next: &Piece| level(next) && (piece.x0..amount.x0).contains(&next.x0);
        if before
            && !pieces.get(i + 1).is_some_and(between)
            && Shown::of(&pieces[i - 1].text()) != Shown::Text
        {
            pieces.swap(i - 1, i);
        }
    }
}

/// Glyphs without text looked at for the end of one bit.
const MAX_SCAN: usize = 4_096;

/// A glyph that pdf_oxide reads as no letter, one that the font lacks or that
/// the file gives no text for, is printed like any other: a piece goes on over
/// a run of them that starts at most a word space behind it, so that they
/// divide its line no more than they do in the first view. The piece, and not
/// its last bit, as a raised mark at its end stands on the baseline of the
/// line, where the glyphs behind it are.
fn fill(pieces: &mut [Piece], blanks: &[Blank]) {
    if blanks.is_empty() {
        return;
    }
    for p in pieces.iter_mut().filter(|p| p.axis == 0) {
        let (band, most) = (0.35 * p.em, 0.75 * p.em.max(5.));
        let start = blanks.partition_point(|k| k.y < p.y - band);
        let mut near: Vec<(f32, f32)> = blanks[start..]
            .iter()
            .take_while(|k| k.y <= p.y + band)
            .take(MAX_SCAN)
            .filter(|k| k.x1 > p.x1)
            .map(|k| (k.x0, k.x1))
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut at = p.x1;
        for (x0, x1) in near {
            if x0 > at + most {
                break;
            }
            at = at.max(x1);
        }
        p.x1 = at;
    }
}

// Pieces of one line which touch belong together, whatever order the producer
// painted them in: a run painted after the rest of its line, a note mark
// painted at the end of the page, a line painted from right to left, the runs
// of a form that pdf_oxide numbers as on the page where it read them first. A
// short piece goes into the place that a piece of its line leaves for it;
// pieces that touch end to end become one. The piece goes where the paint
// order puts the first of them.
fn mend<'a>(pieces: Vec<Piece<'a>>, lines: &beside::Lines) -> Vec<Piece<'a>> {
    let mut rising: Vec<usize> = (0..pieces.len()).filter(|&i| pieces[i].axis == 0).collect();
    rising.sort_by(|&a, &b| pieces[a].y.total_cmp(&pieces[b].y));
    // The pieces whose baselines a raised mark of the line of `p` can reach.
    let line = |p: &Piece| -> Vec<usize> {
        let reach = 1.7 * p.em;
        let from = rising.partition_point(|&j| pieces[j].y < p.y - reach);
        let near = rising[from..].iter().copied();
        near.take_while(|&j| pieces[j].y <= p.y + reach)
            .take(64)
            .collect()
    };
    // Short pieces into the places left for them.
    let mut into: Vec<Option<(usize, usize, bool)>> = vec![None; pieces.len()];
    for (i, q) in pieces.iter().enumerate() {
        let short = q.bits.len() <= 3 && q.bits.iter().map(|b| b.text.len()).sum::<usize>() <= 16;
        if q.axis != 0 || !short {
            continue;
        }
        into[i] = line(q)
            .into_iter()
            .filter(|&j| j != i)
            .find_map(|j| pieces[j].place(q).map(|(at, hole)| (j, at, hole)));
    }
    // Hosts take no part in another place, so that each one is filled once.
    let hosts: HashSet<usize> = into.iter().flatten().map(|h| h.0).collect();
    for (i, slot) in into.iter_mut().enumerate() {
        if hosts.contains(&i) {
            *slot = None;
        }
    }
    // Then pieces that continue one another.
    let goes_on = |a: &Piece, b: &Piece| {
        let next = End::of(a).next(&b.bits[0]).is_some() && b.x0 > a.x0 && b.x1 > a.x1;
        (next && !lines.apart(a, b)).then(|| (b.x0 - a.x1) / a.em.max(b.em))
    };
    let (mut left, mut right) = (vec![None; pieces.len()], vec![None; pieces.len()]);
    for (i, p) in pieces.iter().enumerate() {
        if p.axis != 0 || into[i].is_some() {
            continue;
        }
        let (mut after, mut before) = (None, None);
        for j in line(p).into_iter().filter(|&j| j != i && into[j].is_none()) {
            let q = &pieces[j];
            if let Some(g) = goes_on(p, q).filter(|_| left[j].is_none())
                && after.is_none_or(|(_, h)| g < h)
            {
                after = Some((j, g));
            }
            if let Some(g) = goes_on(q, p).filter(|_| right[j].is_none())
                && before.is_none_or(|(_, h)| g < h)
            {
                before = Some((j, g));
            }
        }
        if let Some((j, _)) = after.filter(|_| right[i].is_none()) {
            (right[i], left[j]) = (Some(j), Some(i));
        }
        if let Some((j, _)) = before.filter(|_| left[i].is_none()) {
            (left[i], right[j]) = (Some(j), Some(i));
        }
    }
    // A line that ends in a raised mark goes on from the baseline of the
    // line, not from that of the mark, as it does when the producer paints
    // its pieces in their order.
    let mut head: Vec<usize> = (0..pieces.len()).collect();
    for i in (0..pieces.len()).filter(|&i| left[i].is_none()) {
        let mut at = i;
        while let Some(j) = right[at] {
            head[j] = i;
            at = j;
        }
    }
    for i in 0..pieces.len() {
        let (h, p) = (head[i], &pieces[i]);
        if h == i || right[i].is_some() || p.axis != 0 {
            continue;
        }
        let end = End {
            x1: p.x1,
            ..End::of(&pieces[h])
        };
        let mut after: Option<(usize, f32)> = None;
        for j in line(p) {
            let q = &pieces[j];
            let free = head[j] == j && j != h && left[j].is_none() && into[j].is_none();
            let next = free && end.next(&q.bits[0]).is_some() && q.x0 > end.x0 && q.x1 > p.x1;
            if next && !lines.apart(&pieces[h], q) {
                let g = (q.x0 - p.x1) / end.em.max(q.em);
                if after.is_none_or(|(_, best)| g < best) {
                    after = Some((j, g));
                }
            }
        }
        if let Some((j, _)) = after {
            (right[i], left[j]) = (Some(j), Some(i));
        }
    }
    let mut slots: Vec<Option<Piece>> = pieces.into_iter().map(Some).collect();
    // Fill the places from the right, so that the bits before them stay put.
    let mut filled: Vec<(usize, usize, bool, usize)> = (0..slots.len())
        .filter_map(|i| into[i].map(|(j, at, hole)| (j, at, hole, i)))
        .collect();
    filled.sort_by(|a, b| (b.0, b.1).cmp(&(a.0, a.1)).then(b.3.cmp(&a.3)));
    let mut first: Vec<usize> = (0..slots.len()).collect();
    for (j, at, hole, i) in filled {
        if let Some(q) = slots[i].take()
            && let Some(p) = slots[j].as_mut()
        {
            p.put(at, hole, q);
            first[j] = first[j].min(i);
        }
    }
    // Each piece continues at most one other, and a piece starts right of the
    // one it continues, so every chain starts at a piece that continues none.
    let mut out: Vec<(usize, Piece)> = Vec::with_capacity(slots.len());
    for i in 0..slots.len() {
        if left[i].is_some() {
            continue;
        }
        let Some(mut p) = slots[i].take() else {
            continue;
        };
        let mut at = first[i];
        let mut next = right[i];
        while let Some(j) = next {
            if let Some(q) = slots[j].take() {
                at = at.min(first[j]);
                p.extend(q);
            }
            next = right[j];
        }
        out.push((at, p));
    }
    out.sort_by_key(|o| o.0);
    out.into_iter().map(|o| o.1).collect()
}

fn join(bits: Vec<Bit>) -> Vec<Piece> {
    let mut pieces: Vec<Piece> = Vec::new();
    for b in bits {
        let rest = match pieces.last_mut() {
            Some(p) => p.add(b),
            None => Some(b),
        };
        if let Some(b) = rest {
            pieces.push(Piece::new(b));
        }
    }
    pieces
}

/// Whether a piece is a number or a sign in the margin behind a block, such as the number of a line.
/// One before it can be the number of an item.
fn margin(g: &Group, p: &Piece) -> bool {
    p.x0 > g.x1 + 0.5 * p.em && names_note(&p.text())
}

/// Whether a piece is the next line of the text that a block ends with, or the text of its last item.
fn goes_on_below(g: &Group, p: &Piece) -> bool {
    let row = g.rows.last().filter(|row| row.cells.len() == 1);
    let Some((cell, last)) = row.and_then(|row| Some((&row.cells[0], row.cells[0].lines.last()?)))
    else {
        return false;
    };
    let drop = (last.y - p.y) / p.em;
    let edge = |a: f32, b: f32| (a - b).abs() < 0.5 * p.em;
    let (above, text) = (last.text(), p.text());
    let below = (0.45..1.7).contains(&drop) && (edge(cell.x0, p.x0) || edge(cell.x1, p.x1));
    let beside = drop.abs() < 0.2 && (0. ..4. * p.em).contains(&(p.x0 - last.x1));
    !names_note(&text) && (below && !names_note(&above) || beside && names_item(&above))
}

pub(crate) fn groups<'a>(pieces: Vec<Piece<'a>>) -> Vec<Group<'a>> {
    let mut groups: Vec<Group> = Vec::new();
    // The groups of signs in the margin that are painted since the last block of text, which goes on
    // behind them.
    let mut signs = 0;
    for mut p in pieces {
        let text = groups.len().checked_sub(signs + 1);
        let sign = text.is_some_and(|at| margin(&groups[at], &p));
        let goes_on = |at: &usize| signs > 0 && !sign && goes_on_below(&groups[*at], &p);
        if let Some(at) = text.filter(goes_on) {
            match groups[at].add(p) {
                Some(rest) => p = rest,
                None => continue,
            }
        }
        let rest = match groups.last_mut() {
            Some(g) => g.add(p),
            None => Some(p),
        };
        // Several numbers side by side are the row of a table, which can be painted before its name.
        let row = groups.last().and_then(|g| g.rows.last());
        signs = match &rest {
            Some(_) if sign => signs + 1,
            None if sign && row.is_some_and(|row| row.cells.len() == 1) => signs,
            _ => 0,
        };
        if let Some(p) = rest {
            groups.push(Group::new(p));
        }
    }
    groups
}

pub(crate) fn cjk(c: char) -> bool {
    matches!(c, '\u{2e80}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{ff00}'..='\u{ffef}')
}

/// Whether the text of one run goes on in the next one without a blank, as their whole
/// line tells for Chinese and Japanese. None for other text.
pub(crate) fn goes_on(a: &Bit, b: &Bit) -> Option<bool> {
    if a.after || b.before {
        return None;
    }
    if std::ptr::eq(a.span, b.span) {
        // The text of a run has a blank where one is meant, however wide its letters are set.
        let next = a.at + a.text.chars().count() == b.at;
        let letter = |c: char| cjk(c) && c.is_alphanumeric();
        return (next && a.text.ends_with(letter) && b.text.starts_with(letter)).then_some(true);
    }
    let (end, start) = (a.x1 - a.span.bbox.right(), b.x0 - b.span.bbox.x);
    if end.abs().max(start.abs()) >= 0.1 * a.em {
        return None;
    }
    runs_on(a.span, b.span)
}

/// Use the producer's blanks, otherwise the gap on the page.
pub(crate) fn space(a: &Bit, b: &Bit) -> &'static str {
    let (left, right) = (a.text.chars().next_back(), b.text.chars().next());
    let gap = (b.x0 - a.x1) / a.em.max(b.em);
    let ideographs = left.is_some_and(cjk) && right.is_some_and(cjk);
    if parted_by_box(left, right) {
        return " ";
    }
    if let Some(on) = goes_on(a, b) {
        return if on { "" } else { " " };
    }
    // The letter or number in front of a note is not part of its first word.
    // The letters behind the number of an isotope, as in ¹³C, are fewer.
    let word = |b: &Bit| {
        let letter = |c: &char| c.is_alphabetic() && !cjk(*c);
        b.text.chars().take(3).filter(letter).count() == 3
    };
    let mark = a.em < SMALL * b.em
        && a.y > b.y + 0.17 * b.em
        && (left.is_some_and(char::is_alphabetic) && right.is_some_and(char::is_alphabetic)
            || left.is_some_and(|c| c.is_ascii_digit()) && word(b));
    if mark || a.after || b.before || gap > if ideographs { 0.5 } else { 0.15 } {
        " "
    } else {
        ""
    }
}

/// The separator between two lines. A hyphen at the end is not a word
/// boundary, nor is a soft hyphen, which stays: some producers write one
/// for a hard hyphen at the end of a line. A unit in parentheses can be cut
/// before its last letter. In "left- and right-hand" the hyphen stands for a
/// word that follows, so the blank stays.
pub(crate) fn wrap(last: &str, next: &str) -> &'static str {
    let mut end = last.chars().rev();
    let c = end.next().unwrap_or(' ');
    let unit = || {
        let open = last.rsplit_once('(').map_or("", |(_, t)| t);
        let mut rest = next.chars();
        open.contains('/')
            && !open.contains(')')
            && c.is_alphabetic()
            && rest.next().is_some_and(|c| c.is_ascii_lowercase())
            && rest.next() == Some(')')
    };
    if c == '\u{ad}'
        || matches!(c, '-' | '\u{2010}')
            && end.next().is_some_and(char::is_alphabetic)
            && !crate::pdf_torn::shared(next)
        || cjk(c) && next.chars().next().is_some_and(cjk) && !begins(last, next)
        || unit()
    {
        ""
    } else {
        " "
    }
}

fn raised(c: char) -> Option<char> {
    Some(match c {
        '0' => '⁰',
        '1' => '¹',
        '2' => '²',
        '3' => '³',
        '4'..='9' => char::from_u32('⁴' as u32 + (c as u32 - '4' as u32))?,
        '+' => '⁺',
        '-' | '−' => '⁻',
        // An en dash between raised numbers is a range of notes, no minus,
        // and Unicode has no raised form of it.
        '–' => '–',
        _ => return None,
    })
}

fn lowered(c: char) -> Option<char> {
    Some(match c {
        '0'..='9' => char::from_u32('₀' as u32 + (c as u32 - '0' as u32))?,
        '+' => '₊',
        '-' | '−' => '₋',
        _ => return None,
    })
}

#[cfg(test)]
pub(crate) fn rebase<'a>(
    spans: &'a [TextSpan],
    glyphs: impl FnOnce() -> Option<Vec<TextChar>>,
) -> Cow<'a, [TextSpan]> {
    rebase_shared(spans, || glyphs().map(std::sync::Arc::new))
}

/// pdf_oxide puts a smaller run which stands raised just behind a larger one
/// on the baseline of the larger run, so that sorting keeps them on one line.
/// The digits of a note or an exponent then read as more digits of their
/// number: 2019 with note 2 as 20192, 10 to the 19th as 1019. The glyphs of
/// the page keep their own baseline, and such a run of digits gets its own
/// back. The glyphs are read only for a page with such a run.
pub(crate) fn rebase_shared<'a>(
    spans: &'a [TextSpan],
    glyphs: impl FnOnce() -> Option<std::sync::Arc<Vec<TextChar>>>,
) -> Cow<'a, [TextSpan]> {
    // The runs on each baseline, by their right ends, and the largest size.
    let mut ends: QuickMap<u32, Vec<(f32, &TextSpan)>> = QuickMap::default();
    for s in spans {
        let line = ends.entry(s.bbox.y.to_bits()).or_default();
        line.push((s.bbox.x + s.bbox.width, s));
    }
    let mut largest: QuickMap<u32, f32> = QuickMap::default();
    for (y, line) in ends.iter_mut() {
        line.sort_by(|a, b| a.0.total_cmp(&b.0));
        largest.insert(*y, line.iter().map(|e| e.1.font_size).fold(0., f32::max));
    }
    // What a script can be written as: digits, a comma between them, signs.
    let figures = |s: &str| {
        s.chars().all(|c| c.is_ascii_digit() || ",+-−–".contains(c))
            && (s.bytes().any(|c| c.is_ascii_digit()) || s.chars().count() == 1)
    };
    // A number 1.15 times larger which ends at most its size in
    // front of such a run, or a quarter of it behind, where pdf_oxide looks
    // for the base of a script. Behind a word the run is no digit of a
    // number.
    let base = |s: &TextSpan| {
        let (line, most) = (&ends[&s.bbox.y.to_bits()], largest[&s.bbox.y.to_bits()]);
        let from = line.partition_point(|e| e.0 < s.bbox.x - most);
        line[from..]
            .iter()
            .take_while(|e| e.0 <= s.bbox.x + 0.25 * most)
            .take(16)
            .find(|(end, b)| {
                let (dx, size) = (s.bbox.x - end, b.font_size);
                size > 1.15 * s.font_size
                    && (-0.25 * size..=size).contains(&dx)
                    && b.text.ends_with(|c: char| c.is_ascii_digit())
            })
            .map(|e| e.1)
    };
    let moved: Vec<(usize, &TextSpan)> = (spans.iter().enumerate())
        .filter(|(_, s)| figures(s.text.trim_end()))
        .filter_map(|(i, s)| Some((i, base(s)?)))
        .collect();
    if moved.is_empty() {
        return Cow::Borrowed(spans);
    }
    let Some(glyphs) = glyphs() else {
        return Cow::Borrowed(spans);
    };
    // The baselines of the glyphs of each character at each place.
    let key = |c: char, x: f32| (c, (x * 8.).round() as i64);
    let mut at: QuickMap<(char, i64), Vec<f32>> = QuickMap::default();
    for g in glyphs.iter() {
        if doctwill_pdf::layout::is_slanted(g.rotation_degrees) {
            continue;
        }
        at.entry(key(g.char, g.origin_x))
            .or_default()
            .push(g.origin_y);
    }
    for ys in at.values_mut() {
        ys.sort_by(f32::total_cmp);
    }
    // The baseline of a glyph at `x` that was drawn above its run.
    let own = |s: &TextSpan, c: Option<char>, x: f32, size: f32| {
        let (c, n) = key(c.unwrap_or(' '), x);
        // The reader moves a script down by at most this share of its base.
        let most = doctwill_pdf::extractors::text::SCRIPT_RISE * size + 0.01;
        let (low, high) = (s.bbox.y + 0.01 * size, s.bbox.y + most);
        (n.saturating_sub(1)..=n.saturating_add(1))
            .filter_map(|n| at.get(&(c, n)))
            .find_map(|ys| {
                let y = ys[ys.partition_point(|y| *y < low)..].first()?;
                (*y <= high).then_some(*y)
            })
    };
    let mut out = spans.to_vec();
    for (i, base) in moved {
        let (s, size) = (&spans[i], base.font_size);
        let x = s.char_x_offsets.first().copied().unwrap_or(s.bbox.x);
        let Some(y) = own(s, s.text.chars().next(), x, size) else {
            continue;
        };
        // A number that stands as high itself has the sign as its next digit.
        let last = base.text.chars().next_back();
        let end = base.char_x_offsets.last();
        let high = end.and_then(|x| own(base, last, *x, size));
        if high.is_none_or(|high| y - high > 0.1 * size) {
            out[i].bbox.y = y;
        }
    }
    Cow::Owned(out)
}

// Whether a word beside `b` stands as high as it does and is as large. The lines of a scan climb or
// fall, so a number can be far above the first word of its line and still stand on it. Runs on exactly
// one baseline were set together, and a phrase can be raised as a whole.
fn beside_word(p: &Piece, b: &Bit) -> bool {
    let at = p.bits.partition_point(|w| w.x0 < b.x0);
    let near = &p.bits[at.saturating_sub(2)..(at + 3).min(p.bits.len())];
    near.iter().any(|w| {
        let (off, gap) = ((w.y - b.y).abs(), (w.x0 - b.x1).max(b.x0 - w.x1));
        off > 0.
            && off <= 0.1 * b.em
            && (0.88 * b.em..1.15 * b.em).contains(&w.em)
            && (-0.3 * b.em..b.em).contains(&gap)
            && w.text.chars().filter(|c| c.is_letter()).take(2).count() == 2
    })
}

// 10⁷ is neither 107 nor 10 7. A smaller digit off the baseline keeps its
// meaning only if it stays off the baseline in the text.
fn script(p: &Piece, b: &Bit) -> Option<String> {
    let rise = (b.y - p.y) / p.em;
    // The words under a scan have guessed sizes and heights. Only a short number that stands clearly
    // higher is a note or an exponent there, no year and no hyphen.
    let text = b.text.trim();
    let short = text.len() <= 3 && text.contains(|c: char| c.is_ascii_digit());
    let guessed = b.span.is_invisible && !(rise >= 0.2 && short);
    if guessed || rise.abs() <= 0.1 || !marked(b, p.em, rise) || beside_word(p, b) {
        return None;
    }
    let map = if rise > 0. { raised } else { lowered };
    let mut digits = false;
    let text: Option<String> = b
        .text
        .chars()
        .map(|c| {
            digits |= c.is_ascii_digit();
            map(c).or((c == ',').then_some(c))
        })
        .collect();
    text.filter(|_| digits || b.text.chars().count() == 1)
}

/// The parts of a bit whose words have different owners, such as the links
/// which cover them, found by the middle of each word. A blank stays with the
/// part in front of it.
pub(crate) fn parts<'a>(
    b: &Bit<'a>,
    owner: impl Fn(f32) -> Option<usize>,
) -> Vec<(Bit<'a>, Option<usize>)> {
    let whole = |who| vec![(b.clone(), who)];
    let Some(edges) = b.edges.as_ref().and_then(|e| e.get(b.at..)) else {
        return whole(owner((b.x0 + b.x1) * 0.5));
    };
    // Each word in bytes and in characters, and the ends of its ink.
    let mut words: Vec<(usize, usize, f32, f32)> = Vec::new();
    let mut open = false;
    for (n, ((at, c), &(x0, x1))) in b.text.char_indices().zip(edges).enumerate() {
        if !ink(c) {
            open = false;
        } else if let Some(w) = words.last_mut().filter(|_| open) {
            w.3 = x1;
        } else {
            words.push((at, n, x0, x1));
            open = true;
        }
    }
    // Where each part starts, in bytes and in characters, and its owner.
    let mut starts: Vec<(usize, usize, Option<usize>)> = Vec::new();
    for (at, n, x0, x1) in words {
        let who = owner((x0 + x1) * 0.5);
        if starts.last().is_none_or(|s| s.2 != who) {
            starts.push((at, n, who));
        }
    }
    match starts[..] {
        [] => return whole(owner((b.x0 + b.x1) * 0.5)),
        [(_, _, who)] => return whole(who),
        _ => (),
    }
    let ends = starts.iter().skip(1).map(|s| s.0).chain([b.text.len()]);
    let mut out = Vec::with_capacity(starts.len());
    for (i, (&(from, n, who), to)) in starts.iter().zip(ends).enumerate() {
        let mut part = b.clone();
        part.text = &b.text[from..to];
        part.at = b.at + n;
        part.before &= i == 0;
        part.after &= to == b.text.len();
        out.push((part, who));
    }
    out
}

pub(crate) fn bit_text(p: &Piece, b: &Bit, out: &mut String) {
    if let Some(text) = script(p, b) {
        out.push_str(&text);
        return;
    }
    for (i, w) in b.text.split_whitespace().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        out.push_str(w);
    }
}

/// The bits of a field in order, each with its text and the separator in
/// front of it.
pub(crate) fn each<'a>(c: &Cell<'a>, mut put: impl FnMut(&Piece<'a>, &Bit<'a>, &str, &str)) {
    let mut out = String::new();
    let mut texts: Vec<String> = Vec::new();
    for (n, l) in c.lines.iter().enumerate() {
        let mut line = String::new();
        texts.clear();
        for (i, b) in l.bits.iter().enumerate() {
            if i > 0 {
                line.push_str(space(&l.bits[i - 1], b));
            }
            let mut text = String::new();
            bit_text(l, b, &mut text);
            line.push_str(&text);
            texts.push(text);
        }
        let sep = if n == 0 {
            ""
        } else if (l.y - c.lines[n - 1].y).abs() <= 0.3 * l.em {
            // The letters of a short word can stand far apart in a field.
            let ends = c.lines[n - 1].bits.last().zip(l.bits.first());
            match ends.and_then(|(a, b)| goes_on(a, b)) {
                Some(true) => "",
                _ => " ",
            }
        } else if line_runs_on(&out, &line)
            && had_room(&line, (c.x1 - c.lines[n - 1].x1) / l.em.max(1.))
        {
            " "
        } else {
            wrap(&out, &line)
        };
        out.push_str(sep);
        out.push_str(&line);
        for (i, (b, text)) in l.bits.iter().zip(&texts).enumerate() {
            put(
                l,
                b,
                text,
                if i > 0 { space(&l.bits[i - 1], b) } else { sep },
            );
        }
    }
}

pub(crate) fn cell_text(c: &Cell) -> String {
    let mut out = String::new();
    each(c, |_, _, text, sep| {
        out.push_str(sep);
        out.push_str(text);
    });
    out
}

/// The middle of a run, which can be turned.
pub(crate) fn centre(s: &TextSpan) -> Point {
    bounds(painted(&[s]).iter()).map_or(s.bbox.center(), |r| r.center())
}

/// Lines of the fields of a ruled grid. `field` names the field at a point.
/// A run can cross the vertical rules, also one whose letters stand in a field each. A rule that
/// ends above or below a merged field does not cut its text.
pub(crate) fn fields<'a>(
    spans: impl Iterator<Item = &'a TextSpan>,
    rules: &[f32],
    count: usize,
    field: impl Fn(Point) -> usize,
) -> Vec<Vec<Piece<'a>>> {
    let mut spans: Vec<_> = spans.collect();
    spans.sort_by_key(|s| s.sequence);
    let mut cells: Vec<Vec<Bit>> = vec![Vec::new(); count];
    for mut b in nest(painted(&spans)) {
        // The rules are sorted, and a cut keeps the right end.
        let (from, end) = (rules.partition_point(|x| *x <= b.x0), b.x1);
        let y = b.centre().y;
        let parts = |x: f32| {
            let left = x.next_down();
            field(Point { x: left, y }) != field(Point { x, y })
        };
        for x in rules[from..].iter().take_while(|x| **x < end) {
            if b.axis == 0
                && b.x0 < *x
                && parts(*x)
                && let Some((left, right)) = b.cut(*x, *x, true)
            {
                cells[field(left.centre())].push(left);
                b = right;
            }
        }
        cells[field(b.centre())].push(b);
    }
    cells.into_iter().map(|bits| flow(join(bits))).collect()
}

/// The text of the lines of one field.
pub(crate) fn lines_text(lines: Vec<Piece>) -> String {
    if lines.is_empty() {
        return String::new();
    }
    cell_text(&Cell::of(lines))
}

// Lines of one field. The paint order only counts if it leads down the field.
fn flow(mut lines: Vec<Piece>) -> Vec<Piece> {
    // The library has put the words of right-to-left text in order.
    let place = |p: &Piece| p.bits[0].span.rtl_place;
    let down = |a: &Piece, b: &Piece| {
        let drop = (a.y - b.y) / a.em.max(b.em);
        let after = match place(a).zip(place(b)) {
            Some((a, b)) => b >= a,
            None => b.x0 > a.x0,
        };
        drop > 0.4 || drop > -0.4 && after
    };
    if !lines.windows(2).all(|w| down(&w[0], &w[1])) {
        lines.sort_by(|a, b| b.y.total_cmp(&a.y));
        let mut from = 0;
        for i in 1..=lines.len() {
            if i == lines.len() || lines[from].y - lines[i].y > 0.4 * lines[from].em {
                let line = &mut lines[from..i];
                if line.iter().all(|p| place(p).is_some()) {
                    line.sort_by_key(place);
                } else {
                    line.sort_by(|a, b| a.x0.total_cmp(&b.x0));
                }
                from = i;
            }
        }
    }
    lines
}

/// Text painted in layers, e.g. font by font, leaves holes for a later layer. A field that covers rows
/// below its own was painted before them and fills none of their holes, if fields `join` these rows.
pub(crate) fn layered(groups: &[Group], join: bool) -> bool {
    let mut all: Vec<(i8, f32, f32)> = Vec::new();
    for g in groups {
        for (r, beside) in g.rows.iter().zip(super::weave::beside(&g.rows, join)) {
            let lines = r.cells.iter().flat_map(|c| &c.lines);
            let own = lines.filter(|l| !beside.contains(&l.y));
            all.extend(own.map(|l| (l.axis, l.y, (l.x0 + l.x1) * 0.5)));
        }
    }
    all.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let mut filled = 0;
    for g in groups {
        for pair in g.rows.iter().flat_map(|r| r.cells.windows(2)) {
            let (a, b) = (&pair[0].lines[0], &pair[1].lines[0]);
            let near = 0.25 * a.em;
            if (a.y - b.y).abs() > near {
                continue;
            }
            let from = all.partition_point(|p| (p.0, p.1) < (a.axis, a.y - near));
            filled += all[from..]
                .iter()
                .take(400)
                .take_while(|p| p.0 == a.axis && p.1 <= a.y + near)
                .filter(|p| a.x1 < p.2 && p.2 < b.x0)
                .take(1)
                .count();
        }
    }
    filled > 2
}

/// Positions where the next characters certainly continue the previous ones.
#[derive(Default)]
pub(crate) struct Joints {
    text: Vec<char>,
    /// The places, each with whether it stands between two fields of a grid of boxes.
    cuts: Vec<(usize, bool)>,
    start: usize,
    windows: Vec<(usize, usize, bool)>,
}

pub(crate) const WINDOW: usize = 8;

impl Joints {
    pub fn piece(&mut self, p: &Piece, linked: bool) {
        if linked {
            self.link(false);
        } else {
            self.close();
        }
        self.write(p);
    }

    /// The first line of a field in a grid of boxes, which follows the field before it.
    pub fn answer(&mut self, p: &Piece) {
        self.link(true);
        self.write(p);
    }

    fn link(&mut self, grid: bool) {
        if self.text.len() > self.start {
            self.cuts.push((self.text.len(), grid));
        }
    }

    fn write(&mut self, p: &Piece) {
        for b in &p.bits {
            self.text
                .extend(b.text.chars().filter(|c| c.is_letter_or_digit()));
        }
    }

    pub fn is_empty(&self) -> bool {
        self.windows.is_empty() && self.cuts.is_empty()
    }

    /// The place between two texts.
    pub fn between(&mut self, before: &str, after: &str) {
        self.close();
        let letters = |c: &char| c.is_letter_or_digit();
        let last = before.chars().rev().filter(letters).take(WINDOW);
        let last: Vec<char> = last.collect();
        if last.is_empty() {
            return;
        }
        self.text.extend(last.iter().rev());
        self.cuts.push((self.text.len(), false));
        self.text.extend(after.chars().filter(letters).take(WINDOW));
        self.close();
    }

    fn close(&mut self) {
        let end = self.text.len();
        for (cut, grid) in self.cuts.drain(..) {
            let from = cut.saturating_sub(WINDOW / 2).max(self.start);
            let to = (from + WINDOW).min(end);
            let from = to.saturating_sub(WINDOW).max(self.start);
            if cut < to && to - from == WINDOW {
                self.windows.push((from, to, grid));
            }
        }
        self.start = end;
    }

    /// How many of these places the other reading separates, and how many
    /// exist. A line break separates the fields of a row, but not a sentence.
    pub fn broken(&mut self, text: &str, rows: bool) -> (usize, usize) {
        let found = self.found(text, rows, true);
        let lost = found
            .values()
            .map(|(want, have)| want.saturating_sub(*have));
        (lost.sum(), self.windows.len())
    }

    /// How many of the places of sentences the other reading does not have at all. Those near the end of a
    /// line can have the same letters around them, and it has these letters once. In a grid of boxes no
    /// sentence goes on from one field into the next one: these are a question and the names of its answers,
    /// and another reading can put other lines of the head between them.
    pub fn absent(&mut self, text: &str) -> usize {
        let found = self.found(text, false, false);
        found.values().filter(|(_, have)| *have == 0).count()
    }

    /// How often the letters around each place stand on the page, and in the other reading.
    fn found(&mut self, text: &str, rows: bool, grids: bool) -> QuickMap<&[char], (usize, usize)> {
        self.close();
        if self.windows.is_empty() {
            return QuickMap::default();
        }
        let page: Vec<char> = text
            .chars()
            .filter(|c| c.is_letter_or_digit() || rows && *c == '\n')
            .collect();
        // A key of the last eight characters tells most places on the page
        // apart from the few that count.
        const { assert!(WINDOW == 8) };
        let next =
            |key: u64, c: &char| key << 8 ^ u64::from(*c).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        let mut keys = vec![false; 1 << 16];
        let mut left: QuickMap<&[char], (usize, usize)> = QuickMap::default();
        for &(from, to, _) in self.windows.iter().filter(|w| grids || !w.2) {
            let window = &self.text[from..to];
            keys[(window.iter().fold(0, next) >> 48) as usize] = true;
            left.entry(window).or_default().0 += 1;
        }
        let mut key = 0;
        for (at, c) in page.iter().enumerate() {
            key = next(key, c);
            if at + 1 >= WINDOW
                && keys[(key >> 48) as usize]
                && let Some((_, have)) = left.get_mut(&page[at + 1 - WINDOW..=at])
            {
                *have += 1;
            }
        }
        left
    }
}

/// Where some texts begin in a view of the page, by their first letters, if no other text begins with
/// these and the view has them once.
pub(crate) fn beginnings(texts: &[String], view: &str) -> Vec<Option<usize>> {
    const { assert!(WINDOW == 8) };
    let next = |key: u64, c: char| key << 8 ^ u64::from(c).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let letters = |text: &str| -> Vec<char> {
        let letters = text.chars().filter(|c| c.is_letter_or_digit());
        letters.take(WINDOW).collect()
    };
    let first = |text: &String| {
        let letters = letters(text);
        (letters.len() == WINDOW).then(|| letters.into_iter().fold(0, next))
    };
    let firsts: Vec<Option<u64>> = texts.iter().map(first).collect();
    // How often the view has each of them, and where. A second text with the same ones counts as well.
    let mut found: QuickMap<u64, (usize, usize)> = QuickMap::default();
    let mut keys = vec![false; 1 << 16];
    for key in firsts.iter().flatten() {
        keys[(key >> 48) as usize] = true;
        let same = found.entry(*key);
        same.and_modify(|(count, _)| *count = 2).or_default();
    }
    let mut key = 0;
    let letters = view.chars().filter(|c| c.is_letter_or_digit());
    for (at, c) in letters.enumerate() {
        key = next(key, c);
        if keys[(key >> 48) as usize]
            && let Some((count, place)) = found.get_mut(&key)
        {
            (*count, *place) = (*count + 1, at);
        }
    }
    let once = |key: &Option<u64>| {
        let (count, place) = found.get(&(*key)?)?;
        (*count == 1).then_some(*place)
    };
    firsts.iter().map(once).collect()
}

pub(crate) fn bounds<'a>(bits: impl Iterator<Item = &'a Bit<'a>>) -> Option<Rect> {
    bits.map(Bit::rect).reduce(|a, b| a.union(&b))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A run whose characters are `w` points wide and stand side by side.
    pub(crate) fn run(text: &str, x: f32, y: f32, w: f32, sequence: usize) -> TextSpan {
        let n = text.chars().count();
        TextSpan {
            text: text.into(),
            bbox: Rect {
                x,
                y,
                width: w * n as f32,
                height: 10.,
            },
            font_size: 10.,
            sequence,
            char_x_offsets: (0..n).map(|i| x + w * i as f32).collect(),
            char_widths: vec![w; n],
            ..Default::default()
        }
    }

    #[test]
    fn a_field_without_lines_counts_for_no_row() {
        let spans = [run("Area", 50., 700., 5., 0), run("Size", 50., 688., 5., 1)];
        let pieces = pieces(&spans).unwrap();
        let row = |n: usize| Row {
            cells: vec![Cell::of(vec![pieces[n].clone()]), Cell::of(Vec::new())],
        };
        let rows = [row(0), row(1)];
        assert_eq!(
            (rows[0].top(), rows[0].low(), rows[0].em()),
            (700., 700., 10.)
        );
        let beside = super::super::weave::beside(&rows, true);
        assert_eq!(beside, [695.5..695.5, 683.5..683.5]);
    }

    /// The places of the letters, with a list of those that are no blanks.
    fn edges_by_a_list(span: &TextSpan, next: Option<&TextSpan>) -> Option<Vec<(f32, f32)>> {
        let n = span.char_x_offsets.len();
        if n == 0 || span.char_widths.len() != n || span.text.chars().count() != n {
            return None;
        }
        let em = size(span);
        let seen: Vec<bool> = span.text.chars().map(ink).collect();
        let mut out = Vec::new();
        for (i, c) in span.text.chars().enumerate() {
            let (x, w) = (span.char_x_offsets[i], span.char_widths[i]);
            let common = if cjk(c) { em } else { 0.6 * em };
            out.push((x, x + if w > 1.3 * em { common } else { w }));
        }
        let (left, right) = (span.bbox.x, span.bbox.x + span.bbox.width);
        let first = seen.iter().take_while(|s| **s).count();
        let last = seen.iter().rev().take_while(|s| **s).count();
        let anchor = (0..first).find(|&i| out[i].1 > out[i].0).unwrap_or(0);
        let miss = left - out[anchor].0;
        if miss.abs() > 0.5 * em {
            (out[..first].iter_mut()).for_each(|e| *e = (e.0 + miss, e.1 + miss));
        }
        let miss = right - out[n - 1].1;
        let exact = next.is_some_and(|t| {
            (t.bbox.y - span.bbox.y).abs() < 0.2 * em && (t.bbox.x - right).abs() < 0.35 * em
        });
        if last < n && (miss < -0.5 * em || miss > 0.5 * em && exact) {
            (out[n - last..].iter_mut()).for_each(|e| *e = (e.0 + miss, e.1 + miss));
        }
        let level = next.filter(|t| (t.bbox.y - span.bbox.y).abs() < 0.2 * em);
        if let (Some(t), Some(i)) = (level, seen.iter().rposition(|s| *s))
            && (span.char_spacing > 0. || out[i].1 - out[i].0 > 0.95 * em)
            && (out[i].0 + 0.2 * em..out[i].1).contains(&t.bbox.x)
        {
            out[i].1 = t.bbox.x;
        }
        let mut next = f32::MAX;
        for i in (0..n).rev() {
            let (x0, x1) = out[i];
            if !seen[i] {
                let step = out.get(i + 1).map_or(0., |e| e.0 - x0);
                next -= if step > 0. {
                    step.min(x1 - x0)
                } else {
                    x1 - x0
                };
                continue;
            }
            if x1 > next {
                let part = next - x0 > 0.4 * (x1 - x0);
                out[i] = (if part { x0 } else { next - x1 + x0 }, next);
            }
            next = out[i].0;
        }
        let start = seen.iter().position(|s| *s).map_or(left, |i| out[i].0);
        let end = seen.iter().rposition(|s| *s).map_or(right, |i| out[i].1);
        (start > left - em && end < right + em).then_some(out)
    }

    #[test]
    fn the_letters_of_a_run_are_placed_without_a_list_of_its_blanks() {
        let mut state = 9_u64;
        let mut below = |n: u64| {
            state = (state.wrapping_mul(6364136223846793005)).wrapping_add(1442695040888963407);
            (state >> 33) % n
        };
        let letters: Vec<char> = "abc,é字漢\u{ad} \u{a0}\u{200b}".chars().collect();
        let mut known = [0; 2];
        for round in 0..20_000 {
            let n = below(9);
            let few = 1 + below(letters.len() as u64);
            let text: String = (0..n).map(|_| letters[below(few) as usize]).collect();
            let mut s = run(&text, 50., 100., 5., 0);
            for (x, w) in s.char_x_offsets.iter_mut().zip(&mut s.char_widths) {
                *x += [0., 0., 0., 1.7, -2.3, 30.][below(6) as usize];
                *w = [5., 5., 5., 0., 9., 14., 40., f32::NAN][below(8 - round % 2) as usize];
            }
            s.bbox.width += [0., 0., 3., 12., -4.][below(5) as usize];
            s.bbox.x += [0., 0., 6., -6.][below(4) as usize];
            let next = run("x", s.bbox.x + s.bbox.width + below(5) as f32, 100., 5., 1);
            let next = (below(2) == 0).then_some(&next);
            let bits = |places: &[(f32, f32)]| -> Vec<(u32, u32)> {
                places
                    .iter()
                    .map(|e| (e.0.to_bits(), e.1.to_bits()))
                    .collect()
            };
            let (new, old) = (edges(&s, next), edges_by_a_list(&s, next));
            assert_eq!(
                new.as_deref().map(bits),
                old.as_deref().map(bits),
                "{text:?}"
            );
            known[usize::from(new.is_some())] += 1;
        }
        assert!(known.iter().all(|n| *n > 1000), "{known:?}");
    }

    // The text of runs on one line.
    fn line(spans: &[TextSpan]) -> String {
        let bits: Vec<Bit> = pieces(spans)
            .unwrap()
            .into_iter()
            .flat_map(|p| p.bits)
            .collect();
        let mut out = String::new();
        for (i, b) in bits.iter().enumerate() {
            if i > 0 {
                out.push_str(space(&bits[i - 1], b));
            }
            out.push_str(b.text);
        }
        out
    }

    /// The last values of a row are short, so that the letters around their places are the same.
    #[test]
    fn places_near_the_end_of_a_line_are_not_torn() {
        let spans: Vec<_> = (["Group", "54", "57", "60", "66"].iter().enumerate())
            .map(|(i, text)| run(text, 50. + 60. * i as f32, 700., 5., i))
            .collect();
        let mut joints = Joints::default();
        for (i, p) in pieces(&spans).unwrap().iter().enumerate() {
            joints.piece(p, i > 0);
        }
        let whole = "| Group | 54 | 57 | 60 | | 66 |";
        assert_eq!(joints.broken(whole, false), (1, 4));
        assert_eq!(joints.absent(whole), 0);
        assert_eq!(joints.absent("| Group | 54 |\nTown | 57 | 60 | 66 |"), 3);
    }

    #[test]
    fn the_beginning_of_a_text_is_found_where_it_is_the_only_one() {
        let texts = [
            "The river rises",
            "In spring, the town",
            "In spring, they said",
            "Short",
            "Not there at all",
        ];
        let view = "In spring the town. Short! **The river** rises, THE river falls.";
        let found = beginnings(&texts.map(String::from), view);
        // Two texts begin with the same letters, one is too short to be known, and one is not there.
        assert_eq!(found, [Some(27), None, None, None, None]);
        assert_eq!(beginnings(&["The river".into()], &view.repeat(2)), [None]);
        assert_eq!(beginnings(&["In spring".into()], view), [Some(7)]);
    }

    /// The places that another reading separates, counted one after the other.
    #[test]
    fn only_wanted_places_are_counted() {
        let mut seed = 5u64;
        let mut draw = |count: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 8) as usize % count
        };
        for size in 0..200 {
            let mut text = |size: usize| -> Vec<char> {
                let letters: Vec<_> = "abé字\n ".chars().collect();
                (0..size).map(|_| letters[draw(4 + size % 3)]).collect()
            };
            let (text, other) = (text(40 + size % 7), text(size));
            let windows: Vec<_> = (0..size % 33).map(|n| (n, n + WINDOW)).collect();
            let other = String::from_iter(other);
            for rows in [false, true] {
                let kept = |c: &char| c.is_letter_or_digit() || rows && *c == '\n';
                let page: Vec<_> = other.chars().filter(kept).collect();
                let mut left: Vec<_> = page.windows(WINDOW).collect();
                let mut lost = 0;
                for &(from, to) in &windows {
                    match left.iter().position(|w| **w == text[from..to]) {
                        Some(at) => drop(left.swap_remove(at)),
                        None => lost += 1,
                    }
                }
                let mut joints = Joints {
                    text: text.clone(),
                    windows: windows.iter().map(|&(a, b)| (a, b, false)).collect(),
                    ..Default::default()
                };
                assert_eq!(joints.broken(&other, rows), (lost, windows.len()));
            }
        }
    }

    /// A soft hyphen in front of a word has no width, and the library can put
    /// it, and the word behind it, some points to the right. The word still
    /// ends where its box ends, so that a raised note behind it stays with it.
    #[test]
    fn a_soft_hyphen_does_not_push_its_word_over_the_note_behind_it() {
        let sized = |mut span: TextSpan, size: f32| {
            (span.font_size, span.bbox.height) = (size, size);
            span
        };
        let mut word = sized(run("\u{ad}drugs", 155.91, 212.05, 4.1, 87), 9.);
        word.bbox.width = 20.52;
        word.char_x_offsets = vec![162.1, 165.4, 170.1, 173.6, 178.3, 182.6];
        word.char_widths = vec![0., 4.8, 3.4, 4.8, 4.2, 3.3];
        let note = sized(run("3", 176.43, 212.05, 2.81, 89), 5.85);
        let rest = sized(run(", induces", 179.24, 212.05, 4.2, 90), 9.);
        let count = |spans: &[TextSpan]| pieces(spans).map(|p| p.len());
        assert_eq!(count(&[word.clone(), note.clone(), rest.clone()]), Some(1));
        // Near misses: a word whose first letter has a width keeps its place,
        // and a note printed over the word stays apart from it.
        let mut plain = sized(run("drugs", 155.91, 212.05, 4.1, 87), 9.);
        plain.bbox.width = 20.5;
        assert_eq!(count(&[plain.clone(), note.clone(), rest.clone()]), Some(1));
        let mut over = note;
        (over.bbox.x, over.char_x_offsets) = (168., vec![168.]);
        let alone = |spans: &[TextSpan]| {
            let pieces = pieces(spans).unwrap();
            let holds = |p: &Piece| p.bits.iter().any(|b| b.text == "3");
            pieces
                .iter()
                .filter(|p| holds(p))
                .all(|p| p.bits.len() == 1)
        };
        assert!(alone(&[word, over, rest]));
    }

    #[test]
    fn a_blank_run_parts_words_where_the_next_starts_behind_it() {
        // Narrow blank runs, as in "Risien and P. Ted": the gaps alone are too small.
        let parted = [
            run("and", 0., 0., 5., 0),
            run("\u{a0}", 15., 0., 1.5, 1),
            run("P.", 16.2, 0., 5., 2),
        ];
        assert_eq!(line(&parted), "and P.");
        // A run painted over the start of a blank is no new word.
        let over = [
            run("20", 0., 0., 5., 0),
            run("\u{a0}", 10., 0., 5., 1),
            run("th", 10.5, 0., 5., 2),
        ];
        assert_eq!(line(&over), "20th");
        // A blank on another line parts nothing here.
        let away = [
            run("and", 0., 0., 5., 0),
            run(" ", 15., 40., 1.5, 1),
            run("P.", 16.2, 0., 5., 2),
        ];
        assert_eq!(line(&away), "andP.");
        // Ideographs need no blanks between words.
        let han = [
            run("美國", 0., 0., 10., 0),
            run(" ", 20., 0., 5., 1),
            run("於", 20.5, 0., 10., 2),
        ];
        assert_eq!(line(&han), "美國於");
        // Where the positions of the characters are unknown, the blank alone parts them.
        let mut guessed = [
            run("and", 0., 0., 5., 0),
            run(" ", 15., 0., 1.5, 1),
            run("P.", 15., 0., 5., 2),
        ];
        guessed[2].char_x_offsets.clear();
        assert_eq!(line(&guessed), "and P.");
    }

    /// The blank that stands for a move of the pen is wider than the moves of narrow type.
    #[test]
    fn narrow_moves_part_words_but_not_letters() {
        let moved = |parts: &str, y: f32| {
            let mut x = 0.;
            let mut spans: Vec<TextSpan> = Vec::new();
            for part in parts.split('|') {
                if !spans.is_empty() {
                    let mut blank = run(" ", x, y, 2.5, spans.len());
                    blank.offset_semantic = true;
                    spans.push(blank);
                    x += 1.3;
                }
                spans.push(run(part, x, y, 5., spans.len()));
                x += 5. * part.chars().count() as f32;
            }
            spans
        };
        let read = |parts| line(&moved(parts, 0.));
        assert_eq!(
            read("y|se|proclama|en|la|capital"),
            "y se proclama en la capital"
        );
        assert_eq!(read("Part 1: O|p|e|n|ing"), "Part 1: Opening");
        assert_eq!(read("HOME COMING D|AY"), "HOME COMING DAY");
        // Each line is judged by itself, and a drawn blank by its place.
        let mut both = moved("O|p|e|n|ing", 20.);
        both.extend(moved("in|the|capital", 0.));
        (both.iter_mut().enumerate()).for_each(|(i, s)| s.sequence = i);
        let read = pieces(&both).unwrap();
        let parted: Vec<_> = read.iter().map(|p| p.bits[1].before).collect();
        assert_eq!(parted, [false, true]);
        let mut drawn = moved("in|the|capital", 0.);
        drawn.iter_mut().for_each(|s| s.offset_semantic = false);
        assert_eq!(line(&drawn), "inthecapital");
    }

    #[test]
    fn lines_join_without_a_blank_only_inside_words() {
        assert_eq!(wrap("https://example.org/wp\u{ad}", "content"), "");
        assert_eq!(wrap("a well-", "known"), "");
        assert_eq!(wrap("face-", "to-face"), "");
        assert_eq!(wrap("left-", "and right-hand"), " ");
        assert_eq!(wrap("pages 10-", "12"), " ");
        assert_eq!(wrap("(mg/k", "g)"), "");
        assert_eq!(wrap("(mg/kg", "daily)"), " ");
        assert_eq!(wrap("中文", "字"), "");
        assert_eq!(wrap("中文", "（二）字"), " ");
        assert_eq!(wrap("the", "next"), " ");
        // Some producers write a soft hyphen for a hard one: it stays.
        let spans = [
            run("wp\u{ad}", 0., 20., 5., 0),
            run("content", 0., 8., 5., 1),
        ];
        assert_eq!(lines_text(pieces(&spans).unwrap()), "wp\u{ad}content");
    }

    #[test]
    fn a_link_covers_whole_words() {
        let spans = [run("see https://x.org now", 0., 0., 5., 0)];
        let bits: Vec<Bit> = pieces(&spans)
            .unwrap()
            .into_iter()
            .flat_map(|p| p.bits)
            .collect();
        // The area reaches the middle of the address only.
        let owner = |x: f32| (22. ..=70.).contains(&x).then_some(7);
        let found: Vec<_> = parts(&bits[0], owner)
            .iter()
            .map(|(b, link)| (b.text, *link))
            .collect();
        assert_eq!(
            found,
            [("see ", None), ("https://x.org ", Some(7)), ("now", None)]
        );
        // A word whose middle is outside stays out.
        let owner = |x: f32| (40. ..=150.).contains(&x).then_some(7);
        let found: Vec<_> = parts(&bits[0], owner)
            .iter()
            .map(|(b, link)| (b.text, *link))
            .collect();
        assert_eq!(found, [("see ", None), ("https://x.org now", Some(7))]);
    }

    /// A digit gets its baseline back from as high as the reader takes it for
    /// a script; a glyph that stands higher belongs to the line above.
    #[test]
    fn a_digit_behind_a_number_gets_its_baseline_back() {
        for (rise, back) in [(0.35, true), (0.65, true), (0.7, false)] {
            let mut script = run("2", 15., 100., 3.5, 1);
            script.font_size = 6.;
            let spans = [run("126", 0., 100., 5., 0), script];
            let y = 100. + rise * spans[0].font_size;
            let glyph = TextChar {
                char: '2',
                origin_x: 15.,
                origin_y: y,
                font_size: 6.,
                ..TextChar::default()
            };
            let found = rebase(&spans, || Some(vec![glyph]))[1].bbox.y;
            assert_eq!(found, if back { y } else { 100. }, "{rise}");
        }
    }

    // Many scripts behind numbers at one place on one baseline, and as many
    // glyphs of one digit there, cost about as much as there are of them.
    #[test]
    fn scripts_are_given_their_baselines_in_linear_time() {
        let took = |n: usize| {
            let mut spans = Vec::with_capacity(2 * n);
            for i in 0..n {
                spans.push(run("10", 0., 100., 5., 2 * i));
                let mut script = run("2", 10., 100., 3.5, 2 * i + 1);
                script.font_size = 7.;
                spans.push(script);
            }
            let glyphs = (0..n)
                .map(|i| TextChar {
                    char: '2',
                    origin_x: 10.,
                    origin_y: 101. + 0.001 * i as f32,
                    font_size: 7.,
                    ..TextChar::default()
                })
                .collect();
            let start = std::time::Instant::now();
            let out = rebase(&spans, || Some(glyphs));
            assert!(out.iter().skip(1).step_by(2).all(|s| s.bbox.y == 101.));
            start.elapsed().as_secs_f64()
        };
        // The best of three, as other work can share the machine.
        let best = |n| (0..3).map(|_| took(n)).fold(f64::MAX, f64::min);
        let (small, large) = (best(10_000), best(100_000));
        assert!(
            large < 5. && large < 40. * small.max(0.001),
            "{small} {large}"
        );
    }

    // The texts of the bits of each piece, from the left.
    fn texts<'a>(pieces: &[Piece<'a>]) -> Vec<Vec<&'a str>> {
        pieces
            .iter()
            .map(|p| p.bits.iter().map(|b| b.text).collect())
            .collect()
    }

    fn raised(text: &str, x: f32, sequence: usize) -> TextSpan {
        let mut mark = run(text, x, 3.5, 3., sequence);
        (mark.font_size, mark.bbox.height) = (6., 6.);
        mark
    }

    /// A note mark that the producer painted at the end of the page goes into
    /// the place its line leaves for it, between two runs or in a hole of
    /// one run. A mark over the letters of a word has no place there.
    #[test]
    fn a_mark_painted_last_goes_into_its_place() {
        let line = [run("survey", 0., 0., 5., 0), run("rate", 33., 0., 5., 1)];
        let other = run("other words", 0., -20., 5., 2);
        let mut spans = vec![line[0].clone(), line[1].clone(), other.clone()];
        spans.push(raised("4", 30.5, 3));
        let read = pieces(&spans).unwrap();
        assert_eq!(
            texts(&read),
            [vec!["survey", "4", "rate"], vec!["other words"]]
        );
        // One run with a blank where the mark stands, and more lines painted
        // before the mark than a script painted next to its line.
        let mut gap = run("survey   rate", 0., 0., 5., 0);
        let at = |i: usize| match i {
            0..6 => 5. * i as f32,
            6..9 => 30. + (i - 6) as f32,
            _ => 33. + 5. * (i - 9) as f32,
        };
        gap.char_x_offsets = (0..13).map(at).collect();
        gap.char_widths = (0..13)
            .map(|i| if (6..9).contains(&i) { 1. } else { 5. })
            .collect();
        gap.bbox.width = 53.;
        let mut spans = vec![gap];
        spans.extend((1..9).map(|i| run("words", 0., -12. * i as f32, 5., i)));
        spans.push(raised("4", 30.5, 9));
        let read = pieces(&spans).unwrap();
        assert_eq!(texts(&read)[0], ["survey", "4", "rate"]);
        // Near miss: a mark printed over a word stays apart.
        let spans = [line[0].clone(), line[1].clone(), other, raised("4", 12., 3)];
        let read = pieces(&spans).unwrap();
        assert_eq!(texts(&read).len(), 3);
    }

    /// Words that a producer paints from the right end of their line to the
    /// left one are one piece, from the left, wherever the line is painted.
    #[test]
    fn a_line_painted_from_the_right_is_one_piece() {
        let words = ["the", "growth", "rate", "rose"];
        let mut x = 0.;
        let mut spans: Vec<TextSpan> = Vec::new();
        for (i, w) in words.iter().enumerate() {
            spans.push(run(w, x, 0., 5., 10 - i));
            x += 5. * (w.len() + 1) as f32;
        }
        spans.reverse();
        spans.push(run("below", 0., -20., 5., 11));
        let read = pieces(&spans).unwrap();
        assert_eq!(texts(&read), [words.to_vec(), vec!["below"]]);
        // Near miss: words that leave a column gap between them stay apart.
        let far = [run("left", 0., 0., 5., 1), run("right", 200., 0., 5., 0)];
        assert_eq!(pieces(&far).unwrap().len(), 2);
    }

    #[test]
    fn a_word_painted_after_the_next_one_goes_back_into_its_line() {
        // A justified line whose "on" the producer paints after "resolving",
        // in a text object of its own a little lower, into the wide gap
        // that it leaves between the words around it.
        let line = |far: f32| {
            let spans = [
                run("we focus here", 0., 0., 5., 0),
                run(" resolving variability", 80., 0., 5., 1),
                run(" on", far, -0.02, 5., 2),
                run("in zonal and meridional", 0., -14., 5., 3),
            ];
            let read = pieces(&spans).unwrap();
            let owned = |p: Vec<&str>| p.into_iter().map(String::from).collect::<Vec<_>>();
            texts(&read).into_iter().map(owned).collect::<Vec<_>>()
        };
        assert_eq!(
            line(65.),
            [
                vec!["we focus here", "on", "resolving variability"],
                vec!["in zonal and meridional"]
            ]
        );
        // Near miss: a word further right on the baseline stays apart.
        assert_eq!(line(300.).len(), 4);
    }

    #[test]
    fn a_mark_painted_in_two_runs_stays_with_its_word() {
        // A label whose note marks the producer paints after the table, the
        // second half of them a little higher than the first.
        let small = |mut span: TextSpan| {
            (span.font_size, span.bbox.height) = (6., 6.);
            span
        };
        let read = |gap: f32, late: bool| {
            let mut spans = vec![
                run("Operating profit", 0., 0., 5., 0),
                small(run("(a)(b", 80., 0., 3., 1)),
                small(run(")(c)(d)", 95. + gap, 3., 3., 2)),
                run("Net earnings", 0., -14., 5., 3),
            ];
            if late {
                // The next line before the marks.
                spans[3].sequence = 1;
                (spans[1].sequence, spans[2].sequence) = (2, 3);
            }
            let owned = |p: Vec<&str>| p.into_iter().map(String::from).collect::<Vec<_>>();
            let read = pieces(&spans).unwrap();
            texts(&read).into_iter().map(owned).collect::<Vec<_>>()
        };
        for late in [false, true] {
            assert_eq!(
                read(0., late),
                [
                    vec!["Operating profit", "(a)(b", ")(c)(d)"],
                    vec!["Net earnings"]
                ]
            );
            // Near miss: marks that stand apart from the word stay apart.
            assert_eq!(read(20., late).len(), 3);
        }
    }

    #[test]
    fn glyphs_without_text_divide_a_line_no_more_than_a_word_space() {
        // "45%", two glyphs that the font lacks, then "quarter": the words
        // around the glyphs stand a word space from them.
        let spans = [run("45%", 50., 0., 5., 0), run("quarter", 85., 0., 5., 1)];
        let blank = |x0: f32, x1: f32| Blank { x0, x1, y: 0. };
        let count = |blanks: &[Blank]| pieces_over(&spans, blanks, false).unwrap().len();
        assert_eq!(count(&[]), 2);
        assert_eq!(count(&[blank(68., 75.), blank(75., 82.)]), 1);
        // Near miss: glyphs far behind the first word leave the gap open.
        assert_eq!(count(&[blank(75., 82.)]), 2);
    }

    #[test]
    fn a_sign_with_a_wide_blank_stays_on_the_line_of_its_words() {
        // The blank is as wide as a sign of its font, and the words begin over it.
        let read = |sign: &str| {
            let mut sign = run(sign, 50., 0., 9., 0);
            (sign.char_x_offsets, sign.char_widths) = (Vec::new(), Vec::new());
            let spans = [sign, run("Return the unit", 59., 0., 5., 1)];
            pieces(&spans).unwrap().len()
        };
        assert_eq!(read("• "), 1);
        // Near miss: an amount and its blank are painted over other words.
        assert_eq!(read("9,668,758 "), 2);
    }

    #[test]
    fn a_raised_mark_before_glyphs_without_text_stays_with_its_word() {
        // "2,045,000", a raised note mark, a glyph that the font lacks, then
        // "growth dose" a word space behind it.
        let small = |mut span: TextSpan| {
            (span.font_size, span.bbox.height) = (6., 6.);
            span
        };
        let read = |from: f32, late: bool| {
            let mut spans = vec![
                run("2,045,000", 0., 0., 5., 0),
                small(run("1", 45., 3., 3., 1)),
                run("growth dose", from + 13., 0., 5., 2),
            ];
            if late {
                // The mark painted after the rest of the line.
                (spans[1].sequence, spans[2].sequence) = (2, 1);
            }
            let blanks = [Blank {
                x0: from,
                x1: from + 10.,
                y: 0.,
            }];
            let owned = |p: Vec<&str>| p.into_iter().map(String::from).collect::<Vec<_>>();
            let read = pieces_over(&spans, &blanks, false).unwrap();
            texts(&read).into_iter().map(owned).collect::<Vec<_>>()
        };
        for late in [false, true] {
            assert_eq!(read(48., late), [vec!["2,045,000", "1", "growth dose"]]);
            // Near miss: a glyph far behind the mark leaves the gap open.
            assert_eq!(read(60., late).len(), 2);
        }
    }

    #[test]
    fn touching_pieces_are_mended_in_linear_time() {
        // Lines of touching runs painted from the right: each run is a piece,
        // and the pieces of a line become one.
        let took = |n: usize| {
            let spans: Vec<TextSpan> = (0..n)
                .map(|i| {
                    run(
                        "ab",
                        (49 - i % 50) as f32 * 10.,
                        (i / 50) as f32 * 20.,
                        5.,
                        0,
                    )
                })
                .collect();
            let start = std::time::Instant::now();
            let lines = pieces(&spans).unwrap();
            assert_eq!(lines.len(), n / 50);
            assert!(lines.iter().all(|l| l.bits.len() == 50 && l.x0 == 0.));
            start.elapsed().as_secs_f64()
        };
        // The best of three, as other work can share the machine.
        let best = |n| (0..3).map(|_| took(n)).fold(f64::MAX, f64::min);
        let (small, large) = (best(2_000), best(20_000));
        assert!(
            large < 5. && large < 40. * small.max(0.001),
            "{small} {large}"
        );
    }

    #[test]
    fn pages_beyond_the_limits_are_left_alone() {
        let many: Vec<TextSpan> = (0..20_001).map(|i| run("x", 0., i as f32, 5., i)).collect();
        assert!(pieces(&many).is_none());
        assert!(pieces(&[run("far", 2e6, 0., 5., 0)]).is_none());
        let mut broken = run("nan", 0., 0., 5., 0);
        broken.bbox.y = f32::NAN;
        assert!(pieces(&[broken]).is_none());
        assert!(pieces(&[run("שלום", 0., 0., 5., 0)]).is_none());
        assert!(pieces(&[run("fine", 0., 0., 5., 0)]).is_some());
    }

    #[test]
    fn a_letter_without_a_width_does_not_part_its_word() {
        // The font gives no width for the first letter, which counts as wide as a square then.
        let mut mu = run("µ", 50., 0., 10., 0);
        mu.bbox.width = 10.;
        let rest = run("έσα", 55.5, 0., 5., 1);
        assert_eq!(pieces(&[mu.clone(), rest]).unwrap().len(), 1);
        // The next run stands on the line below: the letter is as wide as it says.
        let below = run("έσα", 55.5, -12., 5., 1);
        assert_eq!(pieces(&[mu, below]).unwrap().len(), 2);
    }

    #[test]
    fn the_space_between_letters_is_no_part_of_the_last_one() {
        // Each letter is followed by four points, also the last one of a run.
        let mut first = run("lette", 50., 0., 9., 0);
        first.char_spacing = 4.;
        let rest = run("rs", 90.5, 0., 5., 1);
        assert_eq!(pieces(&[first, rest]).unwrap().len(), 1);
    }

    #[test]
    fn a_tiny_sign_does_not_make_the_letters_behind_it_small() {
        let mut span = run(".The harbour", 50., 0., 5., 0);
        span.font_size = 1.;
        assert_eq!(size(&span), 10.);
        // The box of turned type is as high as the text is long.
        span.rotation_degrees = 90.;
        assert_eq!(size(&span), 1.);
    }

    #[test]
    fn a_dash_as_large_as_it_is_long_does_not_join_two_columns() {
        // The recognised text of a scan gives a dash the size that fits its length.
        let mut dash = run("—", 112., 0., 18., 1);
        (dash.font_size, dash.bbox.height) = (20., 20.);
        let word = |x| run("with the", x, 0., 5., 0);
        assert_eq!(pieces(&[word(60.), dash.clone()]).unwrap().len(), 2);
        // Close behind a word it belongs to it.
        dash.bbox.x = 104.;
        dash.char_x_offsets = vec![104.];
        assert_eq!(pieces(&[word(60.), dash]).unwrap().len(), 1);
    }

    #[test]
    fn numbers_apart_from_each_other_are_no_rest_of_a_line() {
        // The days of a calendar below a text that is wider than all of them, beside another field.
        let lines = |step: f32| {
            let mut spans = vec![
                run("March", 0., 0., 5., 0),
                run("The pilots work on all of these days", 100., 0., 5., 1),
                run("and on no other one of the month:", 100., -13., 5., 2),
            ];
            for i in 0..4 {
                spans.push(run(
                    &(12 + i).to_string(),
                    100. + step * i as f32,
                    -26.,
                    5.,
                    i + 3,
                ));
            }
            let groups = groups(pieces(&spans).unwrap());
            let cells = groups.iter().flat_map(|g| &g.rows).flat_map(|r| &r.cells);
            cells
                .flat_map(|c| &c.lines)
                .map(Piece::text)
                .skip(3)
                .collect::<Vec<_>>()
        };
        assert_eq!(lines(32.), ["12", "13", "14", "15"]);
    }
}
