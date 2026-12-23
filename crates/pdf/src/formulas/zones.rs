//! Where the formulas of a page begin and end.
//!
//! A line of text has words. The signs of mathematical fonts in it, and what
//! belongs to them (digits, brackets, names of functions), are formulas in the
//! line. What stands between two lines of text, in no line itself, is a
//! formula of its own.
use super::near::Near;
use super::signs::{Alphabet, Class, Sign, FUNCTIONS, GREEK};
use super::walk::{join, Box4, Glyph, Page};
use std::collections::HashMap;

/// A formula on the page.
#[derive(Debug, Default)]
pub(super) struct Zone {
    pub glyphs: Vec<usize>,
    pub rules: Vec<usize>,
    pub display: bool,
    /// The glyphs of the number of an equation.
    pub number: Vec<usize>,
    /// The baseline and the size of its line.
    pub base: f32,
    pub size: f32,
    /// Whether the formula goes on in the next zone, on the next line.
    pub goes_on: bool,
    /// Whether a word or a number stands close beside it that is no part of it.
    pub touches: bool,
    /// Whether something was left beside it that looks like a part of it.
    pub left: bool,
}

/// What a page shows, in the order in which it is read.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Seen {
    Glyph(usize),
    /// A formula by its first zone.
    Zone(usize),
}

impl Zone {
    fn end(&mut self) {
        self.goes_on = false;
    }
}

/// Glyphs of one size on one baseline.
#[derive(Debug, Clone)]
struct Line {
    column: usize,
    y: f32,
    size: f32,
    glyphs: Vec<usize>,
    x0: f32,
    x1: f32,
    /// Letters in words of a text font, and signs of formulas.
    words: usize,
    maths: usize,
}

const WIDE: usize = usize::MAX;

struct Read<'a> {
    page: &'a Page,
    /// The size of most of the text.
    body: f32,
    columns: Vec<[f32; 2]>,
    /// Fonts for text that write no word on this page, only the brackets and
    /// signs of formulas whose letters come from the text's own fonts.
    signs: Vec<bool>,
}

pub(super) fn sign(glyph: &Glyph) -> Option<&Sign> {
    glyph.form.sign.as_ref()
}

/// The radical signs at one height that a rule is compared with.
const ROOTS: usize = 64;

fn class(glyph: &Glyph) -> Option<Class> {
    sign(glyph).map(|sign| sign.class)
}

/// Whether a rule begins where this sign ends, at its upper edge: the bar of a
/// root.
fn roof(sign: &Glyph, rule: &Box4) -> bool {
    let (across, up) = (sign.end.max(sign.ink[2]) - rule[0], sign.ink[3] - rule[3]);
    across.abs() < 0.2 * sign.size && up.abs() < 0.2 * sign.size && class(sign) == Some(Class::Root)
}

impl Read<'_> {
    fn math(&self, at: usize) -> bool {
        let glyph = &self.page.glyphs[at];
        glyph.form.math || self.signs[glyph.face]
    }

    /// A Greek letter of a font for text, as the capitals of TeX are.
    fn greek(&self, at: usize) -> bool {
        let sign = sign(&self.page.glyphs[at]);
        let greek = |s: &Sign| s.class == Class::Ordinary && GREEK.contains(&s.latex.as_str());
        !self.math(at) && sign.is_some_and(greek)
    }

    /// Whether it is a letter of a font for text.
    fn letter(&self, at: usize) -> bool {
        let glyph = &self.page.glyphs[at];
        (class(glyph) == Some(Class::Letter) || self.greek(at)) && !self.math(at)
    }

    /// A glyph of a font that has the large signs and the tall brackets. They
    /// hang from their baseline.
    fn hangs(&self, at: usize) -> bool {
        let glyph = &self.page.glyphs[at];
        let set = self.page.faces[glyph.face].set;
        set.is_some_and(is_extension) || class(glyph) == Some(Class::Root)
    }

    /// The letters that stand together from here on.
    fn word(&self, glyphs: &[usize]) -> usize {
        let mut count = 0;
        while count < glyphs.len() && self.letter(glyphs[count]) {
            if count > 0 {
                let (a, b) = (glyphs[count - 1], glyphs[count]);
                let (a, b) = (&self.page.glyphs[a], &self.page.glyphs[b]);
                if b.x - a.end > 0.14 * b.size {
                    break;
                }
            }
            count += 1;
        }
        count
    }

    /// Whether the word at the beginning is the name of an operator: one that
    /// is known, or one with a bracket close behind it.
    fn operator(&self, glyphs: &[usize], count: usize) -> bool {
        let opens = glyphs.get(count).is_some_and(|&next| {
            let (last, next) = (
                &self.page.glyphs[glyphs[count - 1]],
                &self.page.glyphs[next],
            );
            class(next) == Some(Class::Open) && next.x - last.end < 0.12 * next.size
        });
        (opens && count < 9) || is_function(&self.text(&glyphs[..count]))
    }

    fn text(&self, glyphs: &[usize]) -> String {
        let signs = glyphs.iter().filter_map(|&at| sign(&self.page.glyphs[at]));
        signs.map(|sign| sign.latex.as_str()).collect()
    }

    fn count(&self, line: &mut Line) {
        (line.words, line.maths) = (0, 0);
        let mut at = 0;
        while at < line.glyphs.len() {
            let count = self.word(&line.glyphs[at..]);
            if count > 1 && !self.operator(&line.glyphs[at..], count) {
                line.words += count;
            }
            let glyph = line.glyphs[at];
            let equal = matches!(sign(&self.page.glyphs[glyph]), Some(s) if matches!(s.latex.as_str(), "=" | "+"));
            let alone = count == 1 && self.greek(glyph);
            line.maths += usize::from(alone || (count == 0 && (self.math(glyph) || equal)));
            at += count.max(1);
        }
    }
}

/// Whether a font has the large signs, which hang from their baseline.
pub(super) fn is_extension(font: &str) -> bool {
    const FONTS: [&str; 11] = [
        "cmex",
        "cmexb",
        "lmmathextension",
        "mlmmathextension",
        "euex",
        "txex",
        "pxex",
        "txexs",
        "txexas",
        "txexa",
        "pxexa",
    ];
    // The fonts of Fourier and of the Math Design project end in this word.
    FONTS.contains(&font) || font.ends_with("extension")
}

fn is_function(name: &str) -> bool {
    FUNCTIONS.contains(&name)
}

pub(super) fn zones(page: &Page) -> (Vec<Zone>, Vec<Seen>) {
    let mut read = Read {
        page,
        body: 0.0,
        columns: Vec::new(),
        signs: vec![false; page.faces.len()],
    };
    if !page.faces.iter().any(|face| face.set.is_some()) {
        return Default::default();
    }
    let mut sizes: HashMap<i32, usize> = Default::default();
    for (at, glyph) in page.glyphs.iter().enumerate() {
        if read.letter(at) {
            *sizes.entry((glyph.size * 10.0) as i32).or_default() += 1;
        }
    }
    let most = sizes.iter().max_by_key(|(size, count)| (**count, **size));
    let Some((size, _)) = most else {
        return Default::default();
    };
    read.body = *size as f32 / 10.0;
    read.signs = only_signs(&read);
    let segments = segments(&read);
    read.columns = columns(&segments, read.body);
    let lines = lines(&read, segments);
    compose(&read, lines)
}

/// Which fonts for text have brackets and signs on a page, and no word.
fn only_signs(read: &Read) -> Vec<bool> {
    let page = read.page;
    let mut found: Vec<(usize, usize)> = vec![(0, 0); page.faces.len()];
    for (at, glyph) in page.glyphs.iter().enumerate() {
        let next = page
            .glyphs
            .get(at + 1)
            .filter(|next| next.face == glyph.face && next.y == glyph.y);
        let (letters, signs) = &mut found[glyph.face];
        *letters += usize::from(read.letter(at) && next.is_some() && read.letter(at + 1));
        let sign = matches!(
            class(glyph),
            Some(Class::Open | Class::Close | Class::Relation | Class::Binary)
        );
        *signs += usize::from(sign && glyph.size > 0.9 * read.body);
    }
    let sets = page.faces.iter().map(|face| face.set.is_some());
    found
        .iter()
        .zip(sets)
        .map(|((letters, signs), set)| !set && *letters == 0 && *signs > 3)
        .collect()
}

/// The glyphs of each size on each baseline, cut at wide gaps.
fn segments(read: &Read) -> Vec<Line> {
    let glyphs = &read.page.glyphs;
    let mut order: Vec<usize> = (0..glyphs.len())
        .filter(|&at| !read.hangs(at) && class(&glyphs[at]) != Some(Class::Accent))
        .collect();
    order.sort_by(|&a, &b| glyphs[b].y.total_cmp(&glyphs[a].y));
    let mut out: Vec<Line> = Vec::new();
    let mut at = 0;
    while at < order.len() {
        let y = glyphs[order[at]].y;
        let mut end = at + 1;
        while end < order.len() && y - glyphs[order[end]].y < 0.3 {
            end += 1;
        }
        let mut group = order[at..end].to_vec();
        group.sort_by(|&a, &b| {
            let (a, b) = (&glyphs[a], &glyphs[b]);
            let size = |g: &Glyph| (g.size * 4.0).round();
            size(a).total_cmp(&size(b)).then(a.x.total_cmp(&b.x))
        });
        for &g in &group {
            let glyph = &glyphs[g];
            let last = out.last_mut().filter(|line| {
                (line.y - y).abs() < 1e-6
                    && (line.size / glyph.size - 1.0).abs() < 0.07
                    && glyph.x >= line.x0 - 0.01
                    && glyph.x - line.x1 < 1.15 * glyph.size
            });
            match last {
                Some(line) => {
                    line.glyphs.push(g);
                    line.x1 = line.x1.max(glyph.end);
                }
                None => out.push(Line {
                    column: WIDE,
                    y,
                    size: glyph.size,
                    glyphs: vec![g],
                    x0: glyph.x,
                    x1: glyph.end,
                    words: 0,
                    maths: 0,
                }),
            }
        }
        at = end;
    }
    out.iter_mut().for_each(|line| read.count(line));
    out
}

/// The columns of the text: where many lines begin at one place, up to where
/// most of them end. A line over the whole page may begin there as well.
fn columns(segments: &[Line], body: f32) -> Vec<[f32; 2]> {
    let mut found: Vec<(f32, Vec<f32>)> = Vec::new();
    for line in segments {
        if line.words < 12 || line.x1 - line.x0 < 9.0 * body || line.size < 0.75 * body {
            continue;
        }
        match found
            .iter_mut()
            .find(|(left, _)| (left - line.x0).abs() < 2.0)
        {
            Some((_, ends)) => ends.push(line.x1),
            None => found.push((line.x0, vec![line.x1])),
        }
    }
    found.sort_by_key(|(_, ends)| std::cmp::Reverse(ends.len()));
    let mut out: Vec<[f32; 2]> = Vec::new();
    for (left, mut ends) in found {
        ends.sort_by(f32::total_cmp);
        let count = ends.len();
        let last = ends[count - 1];
        // The end that most lines share, if several do.
        let share = |end: f32| {
            let from = ends.partition_point(|other| *other < end - 1.0);
            ends[from..]
                .iter()
                .take_while(|other| **other < end + 1.0)
                .count()
        };
        let most = ends
            .iter()
            .map(|end| (share(*end), *end))
            .max_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        let right = most
            .filter(|(share, _)| *share > 2 && 5 * share > count)
            .map_or(last, |(_, end)| end);
        let column = [left, right];
        let wide = right - left;
        let shared = |other: &[f32; 2]| {
            let common = column[1].min(other[1]) - column[0].max(other[0]);
            common > 0.4 * wide.min(other[1] - other[0])
        };
        if (count >= 3 || out.is_empty()) && !out.iter().any(shared) {
            out.push(column);
        }
    }
    out.sort_by(|a, b| a[0].total_cmp(&b[0]));
    out
}

/// The pieces of each line in each column, put together again.
fn lines(read: &Read, segments: Vec<Line>) -> Vec<Line> {
    let mut out: Vec<Line> = Vec::new();
    for mut line in segments {
        let slack = 1.2 * read.body;
        line.column = read
            .columns
            .iter()
            .position(|[left, right]| line.x0 > left - slack && line.x1 < right + slack)
            .unwrap_or(WIDE);
        let near = out.iter_mut().rev().take(12).find(|other| {
            other.column == line.column
                && (other.y - line.y).abs() < 1e-6
                && (other.size / line.size - 1.0).abs() < 0.07
        });
        match near {
            Some(other) => {
                other.glyphs.append(&mut line.glyphs);
                other.x0 = other.x0.min(line.x0);
                other.x1 = other.x1.max(line.x1);
                other.words += line.words;
                other.maths += line.maths;
            }
            None => out.push(line),
        }
    }
    let glyphs = &read.page.glyphs;
    for line in &mut out {
        line.glyphs
            .sort_by(|&a, &b| glyphs[a].x.total_cmp(&glyphs[b].x));
    }
    out
}

/// The number of an equation at the end of a line, or at its beginning: where
/// it starts or ends among the glyphs.
fn number(read: &Read, line: &Line, column: [f32; 2]) -> Option<(usize, usize)> {
    let glyphs = &read.page.glyphs;
    let at = |i: usize| &glyphs[line.glyphs[i]];
    let is = |i: usize, latex: &str| sign(at(i)).is_some_and(|sign| sign.latex == latex);
    let count = line.glyphs.len();
    let inside = |from: usize, to: usize| {
        let short = to - from < 12 && to > from + 1;
        short
            && (from + 1..to).all(|i| {
                let digit = class(at(i)) == Some(Class::Digit);
                let other =
                    [".", "'", "-", "*"].iter().any(|s| is(i, s)) || read.letter(line.glyphs[i]);
                digit || other || is(i, "\\prime") || is(i, "\\ast")
            })
    };
    if count >= 3 && is(count - 1, ")") && (column[1] - at(count - 1).end).abs() < 0.4 * line.size {
        let open = (0..count - 1).rev().take(12).find(|&i| is(i, "("))?;
        let alone = open == 0 || at(open).x - at(open - 1).end > 0.8 * line.size;
        if alone && inside(open, count - 1) {
            return Some((open, count));
        }
    }
    if count >= 3 && is(0, "(") && (at(0).x - column[0]).abs() < 0.4 * line.size {
        let close = (1..count).take(12).find(|&i| is(i, ")"))?;
        let alone = close + 1 == count || at(close + 1).x - at(close).end > 1.5 * line.size;
        if alone && inside(0, close) {
            return Some((0, close + 1));
        }
    }
    None
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Text,
    Display,
}

/// Whether a line belongs to the running text or to a formula of its own.
fn kinds(read: &Read, lines: &[Line]) -> Vec<Option<Kind>> {
    let of = |line: &Line| read.columns.get(line.column).copied();
    // The way from one line of text to the next.
    let mut ways: Vec<f32> = Vec::new();
    for pair in lines.windows(2) {
        let same = pair[0].column == pair[1].column && pair[0].words > 5 && pair[1].words > 5;
        let way = pair[0].y - pair[1].y;
        if same && way > 0.8 * read.body && way < 2.2 * read.body {
            ways.push(way);
        }
    }
    ways.sort_by(f32::total_cmp);
    let step = ways.get(ways.len() / 2).copied().unwrap_or(1.2 * read.body);
    // Where lines of text begin: at the margin, or at a place that they share.
    let mut starts: Vec<(usize, f32)> = lines
        .iter()
        .filter(|l| l.words > 9)
        .map(|l| (l.column, l.x0))
        .collect();
    starts.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let shared = |line: &Line| {
        let from = starts.partition_point(|(column, x)| {
            *column < line.column || (*column == line.column && *x < line.x0 - 1.0)
        });
        starts[from..]
            .iter()
            .take_while(|(column, x)| *column == line.column && *x < line.x0 + 1.0)
            .count()
    };
    let built = Built::new(read);
    let mut out = Vec::new();
    for (at, line) in lines.iter().enumerate() {
        let [left, right] = of(line).unwrap_or([line.x0, line.x1]);
        // Smaller signs beside a line are its scripts, unless they are a line
        // of small text that comes near another one.
        let hosted = line.words < 40 && line.size < 0.85 * read.body && {
            let near = lines[..at]
                .iter()
                .rev()
                .take(24)
                .chain(lines[at + 1..].iter().take(24));
            near.filter(|other| other.size > 1.18 * line.size)
                .any(|other| {
                    let (off, slack) = (line.y - other.y, 0.3 * other.size);
                    let beside = line.x0 < other.x1 + slack && line.x1 > other.x0 - slack;
                    beside && off > -0.5 * other.size && off < 0.8 * other.size
                })
        };
        if hosted || (line.size < 0.72 * read.body && line.words < 8) || built.limit(read, line) {
            out.push(None);
            continue;
        }
        if line.words < 24 && built.part(line) {
            out.push(Some(Kind::Display));
            continue;
        }
        if line.maths == 0 {
            out.push((line.words > 0).then_some(Kind::Text));
            continue;
        }
        let number = number(read, line, [left, right]);
        let ends = match number {
            Some((0, end)) if end < line.glyphs.len() => {
                (read.page.glyphs[line.glyphs[end]].x, line.x1)
            }
            Some((start, _)) if start > 0 => {
                (line.x0, read.page.glyphs[line.glyphs[start - 1]].end)
            }
            _ => (line.x0, line.x1),
        };
        let (before, after) = (ends.0 - left, right - ends.1);
        let centred = (before - after).abs() < 2.0 * line.size && before > 1.0 * line.size;
        let share = line.maths as f32 / (line.maths + line.words) as f32;
        let above = lines[..at].iter().rev().take(40).find(|other| {
            other.column == line.column && other.words > 3 && other.y > line.y + 0.3 * read.body
        });
        let kind = if line.words == 0 {
            // The last line of a paragraph may be a formula alone.
            let follows = above.is_some_and(|above| {
                let way = above.y - line.y;
                way < 1.2 * step && right - above.x1 < 1.5 * line.size
            });
            match number.is_none() && before < 0.5 * line.size && follows {
                true => Kind::Text,
                false => Kind::Display,
            }
        } else {
            let far = above.is_none_or(|above| above.y - line.y > 1.12 * step);
            let first = read.word(&line.glyphs);
            let first = first > 1 && !read.operator(&line.glyphs, first);
            // A line of words begins where others do.
            let own = usize::from(line.words > 9);
            let edge = before < 2.2 * line.size || shared(line) > own;
            let own = match edge {
                true => far && share > if centred { 0.5 } else { 0.7 } && !first,
                false => {
                    share > if first { 0.6 } else { 0.35 }
                        || (centred && far && share > 0.22 && !first)
                }
            };
            match own || (number.is_some() && before > 0.8 * line.size && share > 0.12) {
                true => Kind::Display,
                false => Kind::Text,
            }
        };
        out.push(Some(kind));
    }
    out
}

/// What a display is built with, and what stands beside it: the bars of its
/// fractions, its large signs and the open braces of its cases.
struct Built {
    /// Bars with a sign of a formula on their axis, close beside them.
    bars: Vec<Box4>,
    large: Vec<Box4>,
    braces: Vec<Box4>,
}

impl Built {
    fn new(read: &Read) -> Self {
        let glyphs = &read.page.glyphs;
        let mut large = Vec::new();
        let mut braces: Vec<Box4> = Vec::new();
        for (at, glyph) in glyphs.iter().enumerate() {
            let sign = sign(glyph);
            match class(glyph) {
                Some(Class::Large) if read.hangs(at) => large.push(glyph.ink),
                Some(Class::Open) if read.hangs(at) && sign.is_some_and(|s| s.latex == "\\{") => {
                    // It comes whole or in pieces.
                    let piece = glyph.ink;
                    let near = |b: &&mut Box4| {
                        (b[0] - piece[0]).abs() < 0.3 * glyph.size
                            && b[1] < piece[3] + 0.3 * glyph.size
                            && b[3] > piece[1] - 0.3 * glyph.size
                    };
                    match braces.iter_mut().rev().take(6).find(near) {
                        Some(brace) => *brace = join(*brace, piece),
                        None => braces.push(piece),
                    }
                }
                _ => {}
            }
        }
        let mut axis: Vec<(f32, f32, f32)> = Vec::new();
        for (at, glyph) in glyphs.iter().enumerate() {
            let relation = matches!(class(glyph), Some(Class::Relation | Class::Binary));
            if (relation || read.math(at)) && !read.hangs(at) && glyph.size > 0.9 * read.body {
                axis.push((glyph.y + 0.25 * glyph.size, glyph.x, glyph.end));
            }
        }
        axis.sort_by(|a, b| a.0.total_cmp(&b.0));
        let body = read.body;
        let bars = read.page.rules.iter().copied().filter(|bar| {
            let y = (bar[1] + bar[3]) / 2.0;
            let from = axis.partition_point(|sign| sign.0 < y - 0.08 * body);
            let level = axis[from..]
                .iter()
                .take_while(|sign| sign.0 < y + 0.08 * body);
            let beside = |sign: &(f32, f32, f32)| {
                (sign.2 <= bar[0] + 0.1 * body && bar[0] - sign.2 < 1.2 * body)
                    || (sign.1 >= bar[2] - 0.1 * body && sign.1 - bar[2] < 1.2 * body)
            };
            level.take(400).any(beside)
        });
        Self {
            bars: bars.collect(),
            large,
            braces,
        }
    }

    /// Whether a line is a part of a fraction or of cases.
    fn part(&self, line: &Line) -> bool {
        let size = line.size;
        let middle = (line.x0 + line.x1) / 2.0;
        let bar = |bar: &Box4| {
            let centred = ((bar[0] + bar[2]) / 2.0 - middle).abs() < 0.3 * size;
            let way = line.y - (bar[1] + bar[3]) / 2.0;
            centred
                && line.x1 - line.x0 < bar[2] - bar[0] + 0.3 * size
                && way > -1.25 * size
                && way < 0.75 * size
        };
        let brace = |brace: &Box4| {
            let inside = line.y + 0.3 * size > brace[1] && line.y + 0.3 * size < brace[3];
            inside
                && line.x0 > brace[2] - 0.1 * size
                && line.x0 - brace[2] < 2.0 * size
                && brace[3] - brace[1] > 1.8 * size
        };
        self.bars.iter().any(bar) || self.braces.iter().any(brace)
    }

    /// Whether a line of small signs stands under or over a large sign.
    fn limit(&self, read: &Read, line: &Line) -> bool {
        let size = read.body;
        let middle = (line.x0 + line.x1) / 2.0;
        line.size < 0.85 * size
            && line.words < 40
            && self.large.iter().any(|sign| {
                let centred = ((sign[0] + sign[2]) / 2.0 - middle).abs() < 0.5 * size;
                let under = sign[1] - line.y;
                let over = line.y - sign[3];
                centred
                    && ((under > 0.0 && under < 1.3 * size) || (over > 0.0 && over < 0.8 * size))
            })
    }
}

fn compose(read: &Read, lines: Vec<Line>) -> (Vec<Zone>, Vec<Seen>) {
    let page = read.page;
    let kinds = kinds(read, &lines);
    let text: Vec<&Line> = lines
        .iter()
        .zip(&kinds)
        .filter(|(_, kind)| **kind == Some(Kind::Text))
        .map(|(line, _)| line)
        .collect();
    let mut taken = vec![false; page.glyphs.len()];
    text.iter()
        .flat_map(|line| &line.glyphs)
        .for_each(|&g| taken[g] = true);
    // The text lines of each column from the top down.
    let count = read.columns.len() + 1;
    let slot = |column: usize| if column == WIDE { count - 1 } else { column };
    let mut columns: Vec<Vec<usize>> = vec![Vec::new(); count];
    for (at, line) in text.iter().enumerate() {
        columns[slot(line.column)].push(at);
    }
    let mut extras: Vec<(Vec<usize>, Vec<usize>)> =
        text.iter().map(|_| Default::default()).collect();
    let mut areas: std::collections::BTreeMap<(usize, usize), (Vec<usize>, Vec<usize>)> =
        Default::default();
    let place = |x: f32| {
        let slack = 1.2 * read.body;
        let found = read
            .columns
            .iter()
            .position(|[l, r]| x > l - slack && x < r + slack);
        let off = |at: &usize| {
            let [l, r] = read.columns[*at];
            (l - x).max(x - r)
        };
        let nearest = || (0..read.columns.len()).min_by(|a, b| off(a).total_cmp(&off(b)));
        found.or_else(nearest).unwrap_or(count - 1)
    };
    // The line of text that something small or tall at this place belongs to.
    let host = |ink: Box4, y: f32, level: f32, hangs: bool, accent: bool| -> Home {
        let x = (ink[0] + ink[2]) / 2.0;
        let column = place(x);
        let mut best: Option<(f32, usize)> = None;
        for column in [column, count - 1] {
            let near = &columns[column];
            let after = near.partition_point(|&at| text[at].y > y);
            for &at in &near[after.saturating_sub(2)..(after + 2).min(near.len())] {
                let line = text[at];
                let size = line.size;
                let within = if hangs && accent {
                    // Over the letter of an index, over a letter, over another
                    // accent.
                    let low = ink[1] - line.y;
                    low > -0.15 * size && low < 1.25 * size
                } else if hangs {
                    let middle = (ink[1] + ink[3]) / 2.0 - line.y;
                    middle > -0.4 * size && middle < 0.85 * size
                } else {
                    let off = y - line.y;
                    off > -0.72 * size && off < 0.8 * size
                };
                let beside = x > line.x0 - 1.5 * size && x < line.x1 + 3.0 * size;
                let off = (y - line.y - 0.05 * size).abs();
                if within && beside && best.is_none_or(|(other, _)| off < other) {
                    best = Some((off, at));
                }
            }
        }
        let after = columns[column].partition_point(|&at| text[at].y > level);
        (best.map(|(_, at)| at), column, after)
    };
    let mut roots: Vec<(usize, Option<usize>, (usize, usize))> = Vec::new();
    let mut homes: Vec<Option<Home>> = vec![None; page.glyphs.len()];
    for (at, glyph) in page.glyphs.iter().enumerate() {
        if !taken[at] {
            let accent = class(glyph) == Some(Class::Accent);
            let hangs = read.hangs(at);
            let level = match hangs || accent {
                true => (glyph.ink[1] + glyph.ink[3]) / 2.0,
                false => glyph.y + 0.25 * glyph.size,
            };
            homes[at] = Some(host(glyph.ink, glyph.y, level, hangs, accent));
        }
    }
    for (at, line) in text.iter().enumerate() {
        line.glyphs
            .iter()
            .for_each(|&g| homes[g] = Some((Some(at), 0, 0)));
    }
    let near_by = Near::new(page, read.body);
    follow(read, &near_by, &lines, &mut homes, &taken);
    for (at, glyph) in page.glyphs.iter().enumerate() {
        let Some((line, column, after)) = homes[at].filter(|_| !taken[at]) else {
            continue;
        };
        if class(glyph) == Some(Class::Root) {
            roots.push((at, line, (column, after)));
        }
        match line {
            Some(line) => extras[line].0.push(at),
            None => areas.entry((column, after)).or_default().0.push(at),
        }
    }
    let top = |root: &(usize, Option<usize>, (usize, usize))| page.glyphs[root.0].ink[3];
    roots.sort_by(|a, b| top(a).total_cmp(&top(b)));
    for (at, rule) in page.rules.iter().enumerate() {
        // The bar of a root stands with its sign, however near the line above.
        let from = roots.partition_point(|root| top(root) < rule[3] - 0.5 * read.body);
        let near = roots[from..]
            .iter()
            .take(ROOTS)
            .find(|root| roof(&page.glyphs[root.0], rule));
        if let Some((_, line, area)) = near {
            match line {
                Some(line) => extras[*line].1.push(at),
                None => areas.entry(*area).or_default().1.push(at),
            }
            continue;
        }
        let (mut line, mut column, mut after) = host(*rule, rule[1], rule[1], true, false);
        // The bar of a fraction is on the axis of its line. Another one
        // belongs to the signs that it nearly touches.
        let axis =
            |at: usize| (rule[1] - text[at].y - 0.25 * text[at].size).abs() < 0.13 * text[at].size;
        if !line.is_some_and(axis) {
            match near_by.touched(rule).and_then(|sign| homes[sign]) {
                Some(home @ (None, ..)) => (line, column, after) = home,
                Some((home, ..)) => line = home,
                None => {}
            }
        }
        let wide = rule[2] - rule[0];
        match line {
            Some(line) if wide < 25.0 * read.body => extras[line].1.push(at),
            _ => areas.entry((column, after)).or_default().1.push(at),
        }
    }
    // Line after line, and what stands between them.
    let mut order: Vec<(Vec<usize>, bool)> = Vec::new();
    for (at, column) in columns.iter().enumerate() {
        for place in 0..=column.len() {
            if let Some((glyphs, _)) = areas.get(&(at, place)) {
                order.push((glyphs.clone(), false));
            }
            if let Some(&line) = column.get(place) {
                order.push(([&text[line].glyphs[..], &extras[line].0[..]].concat(), true));
            }
        }
    }
    let mut out = Vec::new();
    for column in &columns {
        let mut last: Option<&Line> = None;
        for &at in column {
            let line = text[at];
            let (glyphs, rules) = std::mem::take(&mut extras[at]);
            // TeX breaks a line after a relation or an operator.
            let goes_on = last.is_some_and(|last| {
                last.y - line.y < 2.4 * line.size && line.x0 < last.x0 + 3.0 * line.size
            });
            if let (false, Some(zone)) = (goes_on, out.last_mut()) {
                Zone::end(zone);
            }
            inline(
                read,
                &line.glyphs,
                glyphs,
                rules,
                line.y,
                line.size,
                &mut out,
            );
            last = Some(line);
        }
        out.last_mut().into_iter().for_each(Zone::end);
    }
    for ((column, _), (glyphs, rules)) in areas {
        let column = read.columns.get(column).copied();
        display(read, glyphs, rules, column, &mut out);
    }
    let left = near_by.left(&out);
    out.iter_mut()
        .zip(left)
        .for_each(|(zone, left)| zone.left = left);
    let seen = seen(page, order, &out);
    (out, seen)
}

/// Where a sign that is in no line of text itself goes: to a line of text, or
/// to the place in a column before one.
type Home = (Option<usize>, usize, usize);

/// A small sign goes where the sign goes that it is a script of, or that it
/// stands over or under, and an accent goes where its letter goes.
fn follow(read: &Read, near_by: &Near, lines: &[Line], homes: &mut [Option<Home>], taken: &[bool]) {
    let glyphs = &read.page.glyphs;
    let body = read.body;
    let mut large: Vec<(Box4, Home)> = Vec::new();
    for (at, glyph) in glyphs.iter().enumerate() {
        let sign = class(glyph) == Some(Class::Large) && read.hangs(at);
        large.extend(homes[at].filter(|_| sign).map(|home| (glyph.ink, home)));
    }
    large.sort_by(|a, b| a.0[1].total_cmp(&b.0[1]));
    let tall = large
        .iter()
        .map(|(ink, _)| ink[3] - ink[1])
        .fold(0.0, f32::max)
        .min(4.0 * body);
    // The small signs that stand together at one height. The scripts of small
    // signs are smaller still.
    let mut small: Vec<&Line> = lines
        .iter()
        .filter(|line| line.size < 0.85 * body)
        .collect();
    small.sort_by(|a, b| b.size.total_cmp(&a.size));
    for line in small {
        let near = |a: &usize, b: &usize| glyphs[*b].x - glyphs[*a].end < 0.8 * line.size;
        for run in line.glyphs.chunk_by(near).filter(|run| !taken[run[0]]) {
            let base = near_by
                .base(run[0], |g| read.hangs(g))
                .and_then(|base| homes[base]);
            let middle = (glyphs[run[0]].x + glyphs[run[run.len() - 1]].end) / 2.0;
            let limit = || {
                let from = large.partition_point(|(ink, _)| ink[1] < line.y - tall - 0.8 * body);
                let near = large[from..]
                    .iter()
                    .take_while(|(ink, _)| ink[1] < line.y + 1.3 * body);
                let sign = near.take(SIGNS).find(|(sign, _)| {
                    let (under, over) = (sign[1] - line.y, line.y - sign[3]);
                    let centred = ((sign[0] + sign[2]) / 2.0 - middle).abs() < 0.5 * body;
                    centred
                        && ((under > 0.0 && under < 1.3 * body)
                            || (over > 0.0 && over < 0.8 * body))
                });
                sign.map(|(_, home)| *home)
            };
            if let Some(home) = base.or_else(limit) {
                run.iter().for_each(|&g| homes[g] = Some(home));
            }
        }
    }
    for (at, glyph) in glyphs.iter().enumerate() {
        if class(glyph) == Some(Class::Accent) && !taken[at] {
            if let Some(home) = near_by.below(at).and_then(|letter| homes[letter]) {
                homes[at] = Some(home);
            }
        }
    }
}

/// How many large signs are compared with one run of small signs.
const SIGNS: usize = 400;

/// All that a page shows, line by line, with one mark for each formula.
fn seen(page: &Page, order: Vec<(Vec<usize>, bool)>, zones: &[Zone]) -> Vec<Seen> {
    let mut owner = vec![usize::MAX; page.glyphs.len()];
    let (mut head, mut goes_on) = (0, false);
    for (at, zone) in zones.iter().enumerate() {
        head = if goes_on { head } else { at };
        goes_on = zone.goes_on;
        zone.glyphs
            .iter()
            .chain(&zone.number)
            .for_each(|&g| owner[g] = head);
    }
    let mut told = vec![false; zones.len()];
    let mut out = Vec::new();
    for (mut glyphs, line) in order {
        let at = |g: usize| &page.glyphs[g];
        match line {
            true => glyphs.sort_by(|&a, &b| at(a).x.total_cmp(&at(b).x)),
            // Rows of glyphs of one height, from the top down.
            false => glyphs.sort_by(|&a, &b| {
                let row = |g: usize| (at(g).y / 3.0).round();
                row(b).total_cmp(&row(a)).then(at(a).x.total_cmp(&at(b).x))
            }),
        }
        for g in glyphs {
            match owner[g] {
                usize::MAX => out.push(Seen::Glyph(g)),
                zone if !told[zone] => {
                    told[zone] = true;
                    out.push(Seen::Zone(zone));
                }
                _ => {}
            }
        }
    }
    out
}

/// What stands between two lines of text, cut into rows.
fn display(
    read: &Read,
    mut glyphs: Vec<usize>,
    rules: Vec<usize>,
    column: Option<[f32; 2]>,
    out: &mut Vec<Zone>,
) {
    let page = read.page;
    if !glyphs.iter().any(|&g| read.math(g)) || glyphs.len() > 4000 {
        return;
    }
    // Some fonts have only one sum and one bracket, which are set larger.
    let set_larger = |g: usize| {
        matches!(
            class(&page.glyphs[g]),
            Some(Class::Large | Class::Open | Class::Close | Class::Root)
        )
    };
    let largest = |of: &dyn Fn(usize) -> bool| {
        let sizes = glyphs
            .iter()
            .filter(|&&g| !read.hangs(g) && of(g))
            .map(|&g| page.glyphs[g].size);
        sizes.reduce(f32::max)
    };
    let size = largest(&|g| !set_larger(g))
        .or_else(|| largest(&|_| true))
        .unwrap_or(0.0);
    // The number of an equation may stand between two of its rows.
    let mut numbers = column.map_or_else(Vec::new, |column| numbers(read, &glyphs, column, size));
    glyphs.retain(|g| !numbers.iter().any(|(_, number)| number.contains(g)));
    let mut items: Vec<(Box4, Option<usize>, Option<usize>)> = Vec::new();
    items.extend(glyphs.iter().map(|&g| (page.glyphs[g].ink, Some(g), None)));
    for &r in &rules {
        let area = page.rules[r];
        let mut ink = area;
        // A bar joins what is over it to what is under it, where neither goes
        // on beside it.
        let (mut over, mut under) = (false, false);
        let mut clean = true;
        for &g in &glyphs {
            let glyph = &page.glyphs[g].ink;
            let x = (glyph[0] + glyph[2]) / 2.0;
            let up = glyph[1] - area[3];
            let down = area[1] - glyph[3];
            let near_up = up > -0.1 * size && up < 0.52 * size;
            let near_down = down > -0.1 * size && down < 0.65 * size;
            let slack = 0.15 * size;
            if x > area[0] - slack && x < area[2] + slack {
                over |= near_up;
                under |= near_down;
            } else if near_up && x > area[0] - 0.7 * size && x < area[2] + 0.7 * size {
                let main = page.glyphs[g].size > 0.9 * size && !read.hangs(g);
                clean &= !main || glyph[1] < area[3] + 0.05 * size;
            }
        }
        if over && under && clean {
            (ink[1], ink[3]) = (area[1] - 0.66 * size, area[3] + 0.53 * size);
        }
        if let Some(&root) = glyphs.iter().find(|&&g| roof(&page.glyphs[g], &area)) {
            ink = page.glyphs[root].ink;
        }
        items.push((ink, None, Some(r)));
    }
    items.sort_by(|a, b| b.0[3].total_cmp(&a.0[3]));
    let mut bands: Vec<(Box4, Vec<usize>, Vec<usize>)> = Vec::new();
    for (ink, glyph, rule) in items {
        match bands.last_mut() {
            Some((area, glyphs, rules)) if ink[3] > area[1] => {
                *area = join(*area, ink);
                glyphs.extend(glyph);
                rules.extend(rule);
            }
            _ => bands.push((ink, glyph.into_iter().collect(), rule.into_iter().collect())),
        }
    }
    // A row of small signs alone holds limits of the row next to it.
    // So does a row of accents, or of the parts of a brace.
    let small = |band: &(Box4, Vec<usize>, Vec<usize>)| {
        let script = |&g: &usize| {
            let glyph = &page.glyphs[g];
            let brace = sign(glyph).is_some_and(|sign| sign.latex.starts_with("\\brace"));
            glyph.size < 0.86 * size || class(glyph) == Some(Class::Accent) || brace
        };
        band.1.iter().all(script)
    };
    // An accent over the tallest letter of its row belongs to what is below.
    // A line does too, unless it is much closer to what is above.
    let accent = |band: &(Box4, Vec<usize>, Vec<usize>)| {
        band.1
            .iter()
            .any(|&g| class(&page.glyphs[g]) == Some(Class::Accent))
    };
    let mut at = 0;
    while at < bands.len() {
        if !small(&bands[at]) {
            at += 1;
            continue;
        }
        let up = at.checked_sub(1).map(|i| bands[i].0[1] - bands[at].0[3]);
        let down = bands.get(at + 1).map(|next| bands[at].0[1] - next.0[3]);
        let up = up.filter(|gap| *gap < 0.45 * size && !(accent(&bands[at]) && down.is_some()));
        let down = down.filter(|gap| *gap < 0.45 * size);
        let to = match (up, down) {
            (Some(a), Some(b)) if a <= b => Some(at - 1),
            (_, Some(_)) => Some(at + 1),
            (Some(_), None) => Some(at - 1),
            (None, None) => None,
        };
        let Some(to) = to else {
            at += 1;
            continue;
        };
        let (area, mut glyphs, mut rules) = bands.remove(at);
        let to = if to > at { at } else { to };
        let band = &mut bands[to];
        band.0 = join(band.0, area);
        band.1.append(&mut glyphs);
        band.2.append(&mut rules);
        at = to;
    }
    let mut own: Vec<Vec<usize>> = vec![Vec::new(); bands.len()];
    for (y, number) in numbers.drain(..) {
        let off = |band: &Box4| (band[1] - y).max(y - band[3]).max(0.0);
        let near = (0..bands.len()).min_by(|&a, &b| off(&bands[a].0).total_cmp(&off(&bands[b].0)));
        near.into_iter().for_each(|at| own[at].extend(&number));
    }
    for ((_, glyphs, rules), number) in bands.into_iter().zip(own) {
        equation(read, glyphs, rules, number, size, out);
    }
}

/// The numbers of equations at the edge of a column, with their baselines.
fn numbers(read: &Read, glyphs: &[usize], column: [f32; 2], size: f32) -> Vec<(f32, Vec<usize>)> {
    let at = |g: usize| &read.page.glyphs[g];
    let mut order: Vec<usize> = glyphs.iter().copied().filter(|&g| !read.hangs(g)).collect();
    order.sort_by(|&a, &b| at(b).y.total_cmp(&at(a).y));
    let mut found = Vec::new();
    for row in order.chunk_by(|&a, &b| at(a).y - at(b).y < 0.3) {
        let mut row = row.to_vec();
        row.sort_by(|&a, &b| at(a).x.total_cmp(&at(b).x));
        let y = at(row[0]).y;
        let line = Line {
            column: 0,
            y,
            size,
            x0: 0.0,
            x1: 0.0,
            words: 0,
            maths: 0,
            glyphs: row,
        };
        if let Some((from, to)) = number(read, &line, column) {
            found.push((y, line.glyphs[from..to].to_vec()));
        }
    }
    found
}

/// One row of a display.
fn equation(
    read: &Read,
    mut glyphs: Vec<usize>,
    rules: Vec<usize>,
    number: Vec<usize>,
    size: f32,
    out: &mut Vec<Zone>,
) {
    let page = read.page;
    let at = |g: usize| &page.glyphs[g];
    if !glyphs.iter().any(|&g| read.math(g)) {
        return;
    }
    glyphs.sort_by(|&a, &b| at(a).x.total_cmp(&at(b).x));
    // The baseline that most of the row stands on.
    let mut bases: Vec<(f32, f32)> = Vec::new();
    for &g in &glyphs {
        let glyph = at(g);
        if read.hangs(g) || glyph.size < 0.9 * size {
            continue;
        }
        // The large signs of some fonts stand on a line of their own.
        let wide = if class(glyph) == Some(Class::Large) {
            0.0
        } else {
            glyph.end - glyph.x
        };
        match bases.iter_mut().find(|(y, _)| (*y - glyph.y).abs() < 0.3) {
            Some((_, sum)) => *sum += wide,
            None => bases.push((glyph.y, wide)),
        }
    }
    let Some(&(base, _)) = bases.iter().max_by(|a, b| a.1.total_cmp(&b.1)) else {
        return;
    };
    let mut line = Line {
        column: 0,
        y: base,
        size,
        glyphs: glyphs.clone(),
        x0: at(glyphs[0]).x,
        x1: glyphs.iter().map(|&g| at(g).end).fold(f32::MIN, f32::max),
        words: 0,
        maths: 0,
    };
    read.count(&mut line);
    if line.maths == 0 && !glyphs.iter().any(|&g| read.math(g)) {
        return;
    }
    // Cells of a table and labels of a drawing stand far apart.
    let mut reach = at(glyphs[0]).end;
    let mut gaps = 0;
    for &g in &glyphs {
        gaps += usize::from(at(g).ink[0] - reach > 2.6 * size);
        reach = reach.max(at(g).ink[2]).max(at(g).end);
    }
    let wide = |r: &usize| {
        let area = page.rules[*r];
        area[2] - area[0] > 0.9 * (reach - at(glyphs[0]).x) && glyphs.len() > 12
    };
    if gaps > 1 || (gaps > 0 && line.words > 0) || (rules.iter().any(wide) && line.words > 0) {
        let (own, extra): (Vec<usize>, Vec<usize>) = glyphs.iter().partition(|&&g| {
            !read.hangs(g) && (at(g).y - base).abs() < 0.3 && at(g).size > 0.9 * size
        });
        return inline(read, &own, extra, rules, base, size, out);
    }
    out.push(Zone {
        glyphs,
        rules,
        display: true,
        number,
        base,
        size,
        goes_on: false,
        touches: false,
        left: false,
    });
}

/// What a part of a line of text is to a formula.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Part {
    /// It is mathematics by itself.
    Core,
    Digit,
    Open,
    Close,
    /// Signs that text has as well.
    Other,
    Function,
    /// Letters of a font for text, and how many.
    Word(usize),
    Text,
}

#[derive(Debug)]
struct Atom {
    part: Part,
    class: Class,
    x0: f32,
    x1: f32,
    /// Where its ink ends, if that is further: slanted letters lean over.
    reach: f32,
    glyphs: Vec<usize>,
    rules: Vec<usize>,
    /// Raised or lowered signs after it that a text has as well: they are
    /// scripts if it is a part of a formula, else marks of a note.
    marks: Vec<usize>,
}

/// The formulas in a line of text.
fn inline(
    read: &Read,
    own: &[usize],
    mut extra: Vec<usize>,
    rules: Vec<usize>,
    base: f32,
    size: f32,
    out: &mut Vec<Zone>,
) {
    let page = read.page;
    let at = |g: usize| &page.glyphs[g];
    let maths = |&g: &usize| {
        let equal = sign(at(g)).is_some_and(|sign| matches!(sign.latex.as_str(), "=" | "+"));
        read.math(g) || read.greek(g) || equal
    };
    // The last formula may go on here with a mere number.
    let goes_on = out.last().is_some_and(|zone| zone.goes_on);
    if !goes_on && !own.iter().chain(&extra).any(maths) {
        return;
    }
    // Some signs of the line stand a little higher, as the colon of ":=".
    let level = |g: usize| {
        let glyph = at(g);
        let near = glyph.size > 0.93 * size && (glyph.y - base).abs() < 0.12 * size;
        near && !read.hangs(g) && class(glyph) != Some(Class::Accent)
    };
    let mut own = own.to_vec();
    if extra.iter().any(|&g| level(g)) {
        own.extend(extra.iter().copied().filter(|&g| level(g)));
        own.sort_by(|&a, &b| at(a).x.total_cmp(&at(b).x));
        extra.retain(|&g| !level(g));
    }
    let own = own.as_slice();
    // The point or the comma within a number: "0.5".
    let decimal = |i: usize| {
        let digit = |i: usize| class(at(own[i])) == Some(Class::Digit);
        let close = |i: usize| at(own[i + 1]).x - at(own[i]).end < 0.12 * size;
        let around = i > 0 && i + 1 < own.len() && digit(i - 1) && digit(i + 1);
        around && close(i - 1) && close(i)
    };
    let mut atoms: Vec<Atom> = Vec::new();
    let mut i = 0;
    while i < own.len() {
        let g = own[i];
        let glyph = at(g);
        let count = read.word(&own[i..]);
        let math = read.math(g);
        let class = class(glyph).unwrap_or(Class::Ordinary);
        let latex = sign(glyph).map_or("", |s| s.latex.as_str());
        let (part, count) = if count > 0 {
            match is_function(&read.text(&own[i..i + count])) {
                _ if count == 1 && read.greek(g) => (Part::Core, 1),
                true => (Part::Function, count),
                false => (Part::Word(count), count),
            }
        } else if math {
            // The mark of an item of a list.
            let mark = matches!(
                latex,
                "\\bullet"
                    | "\\cdot"
                    | "*"
                    | "\\circ"
                    | "\\diamond"
                    | "-"
                    | "\\triangleright"
                    | "\\star"
            );
            let next = own.get(1).map_or(f32::MAX, |&n| at(n).x - glyph.end);
            let mark = i == 0 && mark && next > 0.3 * size;
            (
                if mark || sign(glyph).is_none() {
                    Part::Text
                } else {
                    Part::Core
                },
                1,
            )
        } else {
            let part = match class {
                _ if sign(glyph).is_none() => Part::Text,
                Class::Digit => Part::Digit,
                _ if matches!(latex, "." | ",") && decimal(i) => Part::Digit,
                Class::Open => Part::Open,
                Class::Close if latex == "!" => Part::Other,
                Class::Close => Part::Close,
                Class::Relation | Class::Binary if matches!(latex, "=" | "+") => Part::Core,
                _ if latex == ":" => Part::Other,
                Class::Punctuation => Part::Text,
                Class::Relation | Class::Binary => Part::Other,
                _ if matches!(latex, "/" | "|" | "!" | "'") => Part::Other,
                _ => Part::Text,
            };
            (part, 1)
        };
        let glyphs = own[i..i + count].to_vec();
        let last = at(glyphs[count - 1]);
        atoms.push(Atom {
            part,
            class,
            x0: glyph.x,
            x1: last.end,
            reach: last.end.max(last.ink[2]),
            glyphs,
            rules: Vec::new(),
            marks: Vec::new(),
        });
        i += count;
    }
    struck(&mut atoms, &latex_of(read));
    // Rules make all that they cover a part of a formula.
    let mut loose: Vec<Atom> = Vec::new();
    for &r in &rules {
        let area = page.rules[r];
        loose.push(Atom {
            part: Part::Core,
            class: Class::Ordinary,
            x0: area[0],
            x1: area[2],
            reach: area[2],
            glyphs: Vec::new(),
            rules: vec![r],
            marks: Vec::new(),
        });
    }
    extra.sort_by(|&a, &b| at(a).x.total_cmp(&at(b).x));
    for g in extra {
        let glyph = at(g);
        let class = class(glyph).unwrap_or(Class::Ordinary);
        let ink = glyph.ink;
        if class == Class::Accent {
            // Over the sign whose middle is nearest.
            let middle = (ink[0] + ink[2]) / 2.0;
            let off = |atom: &Atom| ((atom.x0 + atom.reach) / 2.0 - middle).abs();
            let under = atoms
                .iter_mut()
                .filter(|atom| middle > atom.x0 - 0.1 * size && middle < atom.reach + 0.1 * size);
            let under = under.min_by(|a, b| off(a).total_cmp(&off(b)));
            if let Some(atom) = under {
                // An accent on a letter of a word is a part of the word, but
                // no word has one that comes from a font for formulas.
                let few = matches!(atom.part, Part::Word(1..4) | Part::Digit) && read.math(g);
                if atom.part == Part::Core
                    || few
                    || (atom.part == Part::Word(1) && glyph.y >= base - 0.1 * size)
                {
                    atom.part = Part::Core;
                    atom.glyphs.push(g);
                }
                continue;
            }
        }
        let (x0, x1) = match class {
            Class::Accent => (ink[0], ink[2]),
            _ => (glyph.x, glyph.end.max(glyph.x)),
        };
        // Together with the rule or the glyph that it touches.
        let near = loose
            .iter_mut()
            .rev()
            .take(24)
            .find(|other| x0 < other.x1 + 0.12 * size && x1 > other.x0 - 0.12 * size);
        match near {
            Some(other) => {
                other.glyphs.push(g);
                (other.x0, other.x1) = (other.x0.min(x0), other.x1.max(x1));
                other.reach = other.reach.max(x1);
            }
            None => loose.push(Atom {
                part: Part::Core,
                class,
                x0,
                x1,
                reach: x1,
                glyphs: vec![g],
                rules: Vec::new(),
                marks: Vec::new(),
            }),
        }
    }
    join_loose(&mut loose);
    for part in loose {
        let math = part.glyphs.iter().any(|&g| read.math(g)) || !part.rules.is_empty();
        let over: Vec<usize> = (0..atoms.len())
            .filter(|&i| {
                let middle = (atoms[i].x0 + atoms[i].x1) / 2.0;
                let accent =
                    part.glyphs.len() == 1 && class(at(part.glyphs[0])) == Some(Class::Accent);
                let slack = if accent { 0.15 * size } else { 0.0 };
                middle > part.x0 - slack && middle < part.x1 + slack
            })
            .collect();
        if !over.is_empty() {
            // Over or under signs of the line: an accent, a root, limits.
            let math = math || over.iter().any(|&i| atoms[i].part == Part::Core);
            if part.rules.is_empty() && !math {
                continue;
            }
            // A line under words is no part of a formula.
            let words = over.iter().any(|&i| {
                matches!(atoms[i].part, Part::Word(n) if n > 2) || atoms[i].part == Part::Text
            });
            if words {
                continue;
            }
            let first = over[0];
            for &i in &over {
                atoms[i].part = Part::Core;
            }
            // The scripts under one bar fill the room between its signs.
            for &g in &part.glyphs {
                if let Some(&i) = over.iter().rfind(|&&i| atoms[i].x0 <= at(g).x) {
                    atoms[i].reach = atoms[i].reach.max(at(g).end + 0.05 * size);
                }
            }
            let atom = &mut atoms[first];
            atom.glyphs.extend(part.glyphs);
            atom.rules.extend(part.rules);
            atom.x0 = atom.x0.min(part.x0);
            if over.len() == 1 {
                atom.x1 = atom.x1.max(part.x1);
                atom.reach = atom.reach.max(part.x1);
            }
            continue;
        }
        // A script after the sign that it hangs on.
        let before = atoms
            .iter()
            .rposition(|atom| atom.x0 < part.x0 && atom.x1 < part.x0 + 0.3 * size);
        // A slanted capital leans over the room behind it.
        let lean = |atom: &Atom| (atom.reach - atom.x1).clamp(0.0, 0.12 * size);
        let near = before.filter(|&i| part.x0 - atoms[i].x1 - lean(&atoms[i]) < 0.22 * size);
        let tiny = |&g: &usize| at(g).size < 0.88 * size || class(at(g)) == Some(Class::Accent);
        let small = part.glyphs.iter().all(tiny) && part.rules.is_empty();
        if let (Some(i), true) = (near, small) {
            // A number that marks a note is raised. What is lowered beside a
            // word is its script, as in the formulas of chemistry; so is what
            // hangs on a single letter that is slanted or bold.
            let low = part.glyphs.iter().all(|&g| at(g).y < base - 0.06 * size);
            let marked = atoms[i].part == Part::Word(1) && {
                let first = atoms[i].glyphs.first().and_then(|&g| sign(at(g)));
                first.is_some_and(|sign| !matches!(sign.alphabet, Alphabet::Roman | Alphabet::Sans))
            };
            let script = matches!(atoms[i].part, Part::Word(count) if count < 9) && (low || marked);
            let letters = |atom: &Atom| matches!(atom.part, Part::Word(count) if count > 6) && !low;
            let foot = !script
                && matches!(
                    atoms[i].part,
                    Part::Text | Part::Word(_) | Part::Close | Part::Digit
                )
                && part.glyphs.iter().all(|&g| {
                    let mark = sign(at(g)).map_or("", |s| s.latex.as_str());
                    !read.math(g)
                        || matches!(
                            mark,
                            "*" | "\\star" | "\\dagger" | "\\ddagger" | "\\P" | "\\S" | "," | "\\|"
                        )
                });
            let power = atoms[i].part == Part::Digit && math;
            if foot && !power {
                if !matches!(atoms[i].part, Part::Text) {
                    atoms[i].x1 = atoms[i].x1.max(part.x1);
                    atoms[i].reach = atoms[i].reach.max(part.x1);
                    atoms[i].marks.extend(part.glyphs);
                }
                continue;
            }
            // The scripts of an operator that is written with "@".
            let text = atoms[i].part == Part::Text && atoms[i].class != Class::Ordinary;
            if text || letters(&atoms[i]) {
                continue;
            }
            let atom = &mut atoms[i];
            // The digits of 10 to the third stand together.
            atom.part = Part::Core;
            atom.glyphs.extend(part.glyphs);
            // TeX leaves half a point behind each script.
            let end = part.x1 + 0.05 * size;
            atom.x1 = atom.x1.max(end);
            atom.reach = atom.reach.max(end);
            continue;
        }
        if !math {
            continue;
        }
        let place = atoms.partition_point(|atom| atom.x0 < part.x0);
        atoms.insert(place, part);
    }
    grow(read, atoms, base, size, out);
}

fn latex_of<'a>(read: &'a Read) -> impl Fn(&Atom) -> &'a str {
    let page = read.page;
    move |atom| {
        let first = atom.glyphs.first().and_then(|&g| sign(&page.glyphs[g]));
        first.map_or("", |sign| sign.latex.as_str())
    }
}

/// A slash inside the room of a relation strikes it out.
fn struck<'a>(atoms: &mut Vec<Atom>, latex: &impl Fn(&Atom) -> &'a str) {
    let mut i = 1;
    while i < atoms.len() {
        let (a, b) = (&atoms[i - 1], &atoms[i]);
        let over = b.class != Class::Relation
            && a.class == Class::Relation
            && a.part == Part::Core
            && matches!(latex(b), "/" | "\\not")
            && b.x0 >= a.x0
            && b.x1 <= a.x1 + 0.1 * (a.x1 - a.x0);
        if over {
            let slash = atoms.remove(i);
            let last = &mut atoms[i - 1];
            last.glyphs.extend(slash.glyphs);
            last.reach = last.reach.max(slash.reach);
        } else {
            i += 1;
        }
    }
}

/// Parts that lie over each other are one.
fn join_loose(loose: &mut Vec<Atom>) {
    loose.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    let mut out: Vec<Atom> = Vec::new();
    for mut atom in loose.drain(..) {
        match out.last_mut() {
            Some(last) if atom.x0 < last.x1 - 0.01 => {
                last.glyphs.append(&mut atom.glyphs);
                last.rules.append(&mut atom.rules);
                last.x1 = last.x1.max(atom.x1);
                last.reach = last.reach.max(atom.reach);
            }
            _ => out.push(atom),
        }
    }
    *loose = out;
}

/// The space between two words of a line.
fn space(atoms: &[Atom], size: f32) -> Option<f32> {
    let word = |atom: &Atom| matches!(atom.part, Part::Word(_) | Part::Text | Part::Function);
    let pairs = atoms
        .windows(2)
        .filter(|pair| word(&pair[0]) && word(&pair[1]));
    let gaps = pairs.map(|pair| pair[1].x0 - pair[0].x1);
    let mut gaps: Vec<f32> = gaps
        .filter(|gap| *gap > 0.18 * size && *gap < 1.2 * size)
        .collect();
    gaps.sort_by(f32::total_cmp);
    gaps.get(gaps.len() / 2).copied()
}

/// From the signs of a formula to all that belongs to it.
fn grow(read: &Read, mut atoms: Vec<Atom>, base: f32, size: f32, out: &mut Vec<Zone>) {
    let space = space(&atoms, size);
    // The room beside a relation. A line that is stretched to the width of its
    // column stretches it as well, nearly twice as much as the space of words.
    // Behind a script there is a little more.
    let wide = 0.48 * size + 1.75 * (space.unwrap_or(0.4 * size) - 0.28 * size).max(0.0);
    // Two parts of one formula stand closer together than two words.
    let words = (0.85 * space.unwrap_or(size)).clamp(0.23 * size, 0.36 * size);
    // The formula at the end of the last line ended with a relation or an
    // operator: it goes on here, as if this sign stood here again.
    let goes_on = out.last().is_some_and(|zone| zone.goes_on);
    if let (true, Some(first)) = (goes_on, atoms.first()) {
        let x = first.x0 - 0.28 * size;
        let sign = Atom {
            part: Part::Core,
            class: Class::Relation,
            x0: x,
            x1: x,
            reach: x,
            glyphs: Vec::new(),
            rules: Vec::new(),
            marks: Vec::new(),
        };
        atoms.insert(0, sign);
    }
    let count = atoms.len();
    let gap = |i: usize| atoms[i].x0 - atoms[i - 1].reach;
    let latex = |i: usize| {
        let first = atoms[i]
            .glyphs
            .first()
            .and_then(|&g| sign(&read.page.glyphs[g]));
        first.map_or("", |sign| sign.latex.as_str())
    };
    let core = |i: usize| atoms[i].part == Part::Core;
    // A bar between two parts, with the same room on both sides, or the bar of
    // a sign for "models" that is made of a bar and an equals sign.
    let bar = |i: usize| {
        let bar = matches!(latex(i), "|" | "\\|") && i > 0 && i + 1 < count;
        let double = bar && latex(i + 1) == "=" && gap(i + 1) < 0.0;
        double || (bar && gap(i) > 0.15 * size && gap(i + 1) > 0.15 * size)
    };
    let relates = |i: usize| {
        let sign = matches!(atoms[i].class, Class::Relation | Class::Binary);
        (sign && matches!(atoms[i].part, Part::Core | Part::Other)) || (core(i) && bar(i))
    };
    // How far a part of a formula may stand from the one before it.
    let near = |i: usize| {
        let sign = |i: usize| relates(i) || (core(i) && atoms[i].class == Class::Punctuation);
        let large = |i: usize| atoms[i].class == Class::Large || latex(i).ends_with("int");
        let built = |i: usize| core(i) && (!atoms[i].rules.is_empty() || large(i));
        let most = match () {
            _ if sign(i) || sign(i - 1) => wide,
            // It leans to the right, and something follows it always.
            _ if core(i) && core(i - 1) && large(i - 1) => 0.6 * size,
            _ if built(i) || built(i - 1) => 0.42 * size,
            _ if core(i) && core(i - 1) => words,
            _ => 0.24 * size,
        };
        gap(i) < most
    };
    let tight = |i: usize| gap(i) < 0.12 * size;
    // The room that TeX leaves around the name of an operator. No space
    // between two words is as small.
    let thin = |i: usize| {
        let most = space.map_or(0.2 * size, |space| (0.8 * space).min(0.2 * size));
        atoms[i].x0 - atoms[i - 1].x1 < most
    };
    // A word of the text has the same room on both sides.
    let even = |i: usize| {
        let (a, b) = (atoms[i].x0 - atoms[i - 1].x1, atoms[i + 1].x0 - atoms[i].x1);
        a > 0.8 * b && b > 0.8 * a
    };
    // A sign that a text has as well, between two parts of formulas. The
    // colon of a text stands close to the word before it.
    let between = |i: usize| match latex(i) {
        ":" => atoms[i].x0 - atoms[i - 1].x1 > 0.07 * size && gap(i) < wide,
        _ => tight(i) || matches!(atoms[i].class, Class::Relation | Class::Binary),
    };
    let word = |i: usize| read.text(&atoms[i].glyphs);
    // A single letter of a text font. "a" is a word.
    let single = |i: usize| {
        atoms[i].part == Part::Word(1) && {
            let roman = |g: &usize| {
                sign(&read.page.glyphs[*g]).is_some_and(|s| s.alphabet == Alphabet::Roman)
            };
            !(latex(i) == "a" && atoms[i].glyphs.first().is_some_and(roman))
        }
    };
    // A name in another shape than the words of the line have.
    let shape = |i: usize| {
        let first = atoms[i]
            .glyphs
            .first()
            .and_then(|&g| sign(&read.page.glyphs[g]));
        first.map(|sign| sign.alphabet)
    };
    let long = |i: &usize| matches!(atoms[*i].part, Part::Word(letters) if letters > 3);
    let common = (0..count).filter(long).filter_map(shape);
    let common = common.fold(HashMap::new(), |mut all, shape| {
        *all.entry(shape).or_insert(0usize) += 1;
        all
    });
    let common = common
        .into_iter()
        .max_by_key(|(shape, words)| (*words, *shape == Alphabet::Roman));
    let foreign =
        |i: usize| common.is_some_and(|(common, _)| shape(i).is_some_and(|own| own != common));
    let mut zone = vec![0usize; count];
    let mut next = 0;
    for i in 0..count {
        if !core(i) {
            continue;
        }
        if i > 0 && zone[i - 1] > 0 && near(i) {
            zone[i] = zone[i - 1];
        } else {
            next += 1;
            zone[i] = next;
        }
    }
    // The bracket that closes one, or opens it, with nothing but signs of a
    // formula between them.
    let partner = |i: usize, step: isize| -> Option<usize> {
        let mut depth = 0;
        let mut j = i as isize;
        for _ in 0..80 {
            let atom = atoms.get(usize::try_from(j).ok()?)?;
            match (atom.part, atom.class) {
                (Part::Word(letters), _) if letters > 4 => return None,
                (Part::Text, class) if class != Class::Punctuation => return None,
                // With a script it is a part of the formula already.
                (_, Class::Open) => depth += step,
                (_, Class::Close) => depth -= step,
                _ => {}
            }
            if depth == 0 {
                return Some(j as usize);
            }
            j += step;
            let border = if step > 0 { j } else { j + 1 };
            let border = usize::try_from(border).ok()?;
            if border >= count || border == 0 || gap(border) > wide {
                return None;
            }
        }
        None
    };
    // "(mod n)" after a formula.
    let modulo = |n: usize| -> Option<usize> {
        let word = n + 2 < count && latex(n) == "(" && word(n + 1) == "mod" && gap(n) < 1.3 * size;
        (n + 2..count.min(n + 24))
            .take_while(|_| word)
            .find(|&j| atoms[j].class == Class::Close)
    };
    for _ in 0..12 {
        let before = zone.clone();
        let mut i = 0;
        while i < count {
            if zone[i] == 0 {
                i += 1;
                continue;
            }
            let id = zone[i];
            let mut end = i;
            while end + 1 < count && zone[end + 1] == id {
                end += 1;
            }
            // A bracket of a font for formulas has its partner in the formula.
            for j in i..=end {
                let step = match atoms[j].class {
                    Class::Open if core(j) => 1,
                    Class::Close if core(j) => -1,
                    _ => continue,
                };
                match partner(j, step) {
                    Some(close) if close > end => zone[end + 1..=close].fill(id),
                    Some(open) if open < i => zone[open..i].fill(id),
                    _ => {}
                }
            }
            while end + 1 < count && zone[end + 1] == id {
                end += 1;
            }
            while i > 0 && zone[i - 1] == id {
                i -= 1;
            }
            // To the right.
            if end + 1 < count {
                let n = end + 1;
                let wants = relates(end);
                let letter = core(end) && atoms[end].class == Class::Letter;
                let comma = core(end) && atoms[end].class == Class::Punctuation;
                let congruent = || (i..=end).any(|j| latex(j) == "\\equiv");
                let joins = match atoms[n].part {
                    Part::Core if atoms[n].class == Class::Open && !near(n) => {
                        if let Some(close) = modulo(n) {
                            zone[n..=close].fill(id);
                        }
                        false
                    }
                    Part::Core => near(n),
                    Part::Function if word(n) == "mod" && gap(n) < 1.3 * size && congruent() => {
                        true
                    }
                    Part::Digit => {
                        (wants && gap(n) < wide)
                            || (tight(n) && !letter)
                            || (comma && gap(n) < 0.3 * size)
                    }
                    Part::Open => {
                        let close = partner(n, 1);
                        let after = gap(n) < if wants { wide } else { 0.2 * size };
                        if let Some(close) = close.filter(|_| after).or_else(|| modulo(n)) {
                            zone[n..=close].fill(id);
                        }
                        false
                    }
                    Part::Close => {
                        let open = partner(n, -1).filter(|open| tight(n) && *open >= i);
                        open.is_some()
                    }
                    Part::Function => near(n) || (wants && gap(n) < wide),
                    Part::Word(1) if single(n) => {
                        // Not the "s" of a plural.
                        let differential = n + 1 < count && core(n + 1) && tight(n + 1) && thin(n);
                        (wants && gap(n) < wide)
                            || (tight(n) && !comma && latex(n) != "s")
                            || differential
                    }
                    Part::Word(letters) => {
                        // The name of an operator stands before a bracket, or a
                        // little apart before a letter.
                        let next = n + 1 < count && gap(n + 1) < 0.2 * size;
                        let opens = next && atoms[n + 1].class == Class::Open;
                        let bears = next && letters < 6 && core(n + 1) && !tight(n + 1);
                        let digit = atoms[end].part == Part::Digit;
                        let apart = gap(n) > if digit { 0.06 * size } else { 0.12 * size };
                        let unit = letters < 7
                            && thin(n)
                            && apart
                            && !comma
                            && !(n + 1 < count && even(n));
                        let bracket = core(end) && atoms[end].class == Class::Open && opens;
                        let named = wants && gap(n) < wide && !tight(n) && (opens || bears);
                        // What follows a relation belongs to it, if it looks
                        // like no word of the text.
                        let name = wants && end > i && gap(n) < wide && letters < 9 && foreign(n);
                        unit || name || (letters < 9 && (bracket || named))
                    }
                    Part::Text if latex(n) == "\\%" => {
                        tight(n) && matches!(atoms[end].class, Class::Digit)
                    }
                    Part::Other if latex(n) == "!" => tight(n),
                    Part::Other => {
                        n + 1 < count && between(n) && zone[n + 1] > 0 && gap(n + 1) < wide
                    }
                    Part::Text => false,
                };
                if joins {
                    zone[n] = id;
                }
            }
            // To the left.
            if i > 0 {
                let p = i - 1;
                let wants = relates(i);
                let room = gap(i) < if wants { wide } else { 0.12 * size };
                let joins = match atoms[p].part {
                    Part::Core => near(i),
                    Part::Digit => room || (atoms[i].part == Part::Function && thin(i)),
                    Part::Open => {
                        let close = partner(p, 1).filter(|_| tight(i));
                        close.is_some_and(|close| {
                            // A bracket around a whole formula is of the text,
                            // unless the formula is a list or belongs to more.
                            let list = (p + 1..close)
                                .any(|j| core(j) && atoms[j].class == Class::Punctuation);
                            let square = latex(p) == "[";
                            let after = close + 1 < count
                                && tight(close + 1)
                                && (zone[close + 1] > 0 || latex(close + 1) == "!");
                            let ahead = p > 0
                                && gap(p) < 0.1 * size
                                && matches!(
                                    atoms[p - 1].part,
                                    Part::Word(_) | Part::Digit | Part::Function
                                );
                            let hangs =
                                atoms[close].part == Part::Core || !atoms[close].marks.is_empty();
                            if list || square || close < end || after || ahead || hangs {
                                zone[p..=close].fill(id);
                            }
                            false
                        })
                    }
                    Part::Close => {
                        if let Some(open) = partner(p, -1).filter(|_| room || tight(i)) {
                            zone[open..=p].fill(id);
                        }
                        false
                    }
                    Part::Function => gap(i) < 0.3 * size,
                    Part::Word(1) if single(p) => {
                        let sign = p > 0
                            && !matches!(
                                atoms[p - 1].part,
                                Part::Word(_) | Part::Text | Part::Digit
                            );
                        let apart = p == 0 || gap(p) > 0.05 * size || sign;
                        apart && (tight(i) || (wants && gap(i) < wide))
                    }
                    Part::Word(letters) => {
                        let bracket = atoms[i].class == Class::Open && tight(i) && letters < 9;
                        // "tr A": an operator that is not in the list.
                        let letter =
                            core(i) && matches!(atoms[i].class, Class::Letter | Class::Ordinary);
                        let operator =
                            letter && letters < 6 && thin(i) && !tight(i) && !(p > 0 && even(p));
                        // The name before a relation, as in "Re = 100".
                        let capital =
                            letters < 5 && word(p).contains(|c: char| c.is_ascii_uppercase());
                        let relation = core(i) && atoms[i].class == Class::Relation && end > i;
                        let name =
                            relation && gap(i) < wide && letters < 9 && (capital || foreign(p));
                        bracket || operator || name
                    }
                    Part::Other if latex(p) == "!" => false,
                    Part::Other => p > 0 && between(p) && zone[p - 1] > 0 && gap(i) < wide,
                    Part::Text => {
                        // A list of single letters, with less room after its
                        // commas than a text has.
                        let comma = latex(p) == ","
                            && !tight(i)
                            && thin(i)
                            && p > 0
                            && gap(p) < 0.08 * size;
                        let ahead = comma
                            && (single(p - 1)
                                || zone[p - 1] > 0
                                || atoms[p - 1].part == Part::Digit);
                        if ahead && zone[p - 1] == 0 {
                            zone[p - 1] = id;
                        }
                        ahead
                    }
                };
                if joins {
                    zone[p] = id;
                }
            }
            i = end + 1;
        }
        // Zones that touch are one.
        for i in 1..count {
            if zone[i] > 0 && zone[i - 1] > 0 && zone[i] != zone[i - 1] && near(i) {
                let (old, new) = (zone[i], zone[i - 1]);
                zone.iter_mut()
                    .filter(|z| **z == old)
                    .for_each(|z| *z = new);
            }
        }
        if zone == before {
            break;
        }
    }
    if goes_on && (count < 2 || zone[1] != zone[0]) {
        // Nothing follows: the last formula ended with its sign.
        out.last_mut().into_iter().for_each(Zone::end);
        zone[0] = 0;
    }
    let mut i = 0;
    while i < count {
        let id = zone[i];
        if id == 0 {
            i += 1;
            continue;
        }
        let first = i;
        let mut found = Zone {
            base,
            size,
            ..Zone::default()
        };
        while i < count && zone[i] == id {
            found.glyphs.extend(&atoms[i].glyphs);
            found.glyphs.extend(&atoms[i].marks);
            found.rules.extend(&atoms[i].rules);
            i += 1;
        }
        found.goes_on = i == count && relates(count - 1) && atoms[count - 1].marks.is_empty();
        let word = |i: usize| {
            matches!(
                atoms[i].part,
                Part::Core | Part::Word(_) | Part::Digit | Part::Function
            )
        };
        let near = |i: usize| atoms[i].x0 - atoms[i - 1].x1 < 0.1 * size;
        found.touches =
            (first > 0 && word(first - 1) && near(first)) || (i < count && word(i) && near(i));
        out.push(found);
    }
}
