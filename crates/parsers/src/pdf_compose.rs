//! Compose a page from its painted groups: paragraphs, headings and tables.
use super::{
    arrange, clean_key, columns, contents, gaps, grow,
    heads::{self, Rules},
    labels, level,
    listed::{Listed, Shown},
    paint, scattered, several, stacks, turned, weave,
};
use crate::pdf_evidence::right_to_left;
use crate::pdf_lines::Index;
use doctwill_core::Merge;
use doctwill_core::letters::Letter;
use doctwill_pdf::{
    emphasis,
    extractors::forms::{begins_with_box, ends_in_box, has_box, is_field, is_labels},
    geometry::Rect,
    layout::{TextSpan, had_room, line_runs_on},
    pipeline::{
        HeadingMarks,
        converters::{
            Items, Look, Run, Text, Turn, adorned, clause, clauses, depth, ends_clause,
            heads_nothing, list_sign, may_mark, mostly_caseless, no_title, numbered_title, speaks,
            tick_box, unmarked,
        },
    },
};
use paint::{Bit, Cell, Group, Joints, Piece, Row};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;

#[path = "pdf_diagrams.rs"]
mod diagrams;
#[path = "pdf_from_right.rs"]
mod from_right;
#[path = "pdf_regions.rs"]
mod regions;

pub(super) enum Body {
    Text(String),
    Heading(String, u8),
    Table(Vec<Vec<String>>, Vec<Merge>),
    Region(usize),
}

pub(super) struct Part {
    pub rect: Rect,
    pub body: Body,
}

impl Part {
    /// The text of a paragraph or a heading.
    pub fn text(&self) -> Option<&str> {
        match &self.body {
            Body::Text(text) | Body::Heading(text, _) => Some(text),
            _ => None,
        }
    }

    /// The rows of a table that was painted without rules.
    pub fn table(&self) -> Option<&[Vec<String>]> {
        match &self.body {
            Body::Table(rows, _) => Some(rows),
            _ => None,
        }
    }
}

/// A wide table separates the text above from columns below. When nothing
/// stands beside the table, the lower columns give no evidence for reading
/// the introduction in paint order.
pub(super) fn across_page(parts: &mut [Part]) {
    if !(5..=128).contains(&parts.len()) {
        return;
    }
    let mut tables = parts
        .iter()
        .filter(|p| matches!(p.body, Body::Table(..) | Body::Region(_)));
    let Some(table) = tables.next() else {
        return;
    };
    if tables.next().is_some()
        || table
            .table()
            .is_none_or(|rows| rows.len() < 3 || rows[0].len() < 3)
    {
        return;
    }
    let rect = table.rect;
    let mut above = Vec::new();
    let mut below = Vec::new();
    let mut misplaced = false;
    let mut last = 0;
    let band = |p: &Part| {
        if matches!(p.body, Body::Table(..)) {
            1
        } else if p.rect.y >= rect.bottom() - 1. {
            0
        } else {
            2
        }
    };
    for p in parts.iter() {
        let b = p.rect;
        if b.x < rect.x - 0.12 * rect.width || b.right() > rect.right() + 0.12 * rect.width {
            return;
        }
        let rank = band(p);
        misplaced |= rank < last;
        last = rank;
        match rank {
            0 => above.push(p),
            1 => (),
            _ if b.bottom() <= rect.y + 1. => below.push(p),
            _ => return,
        }
    }
    if !misplaced
        || above.len() < 2
        || below.len() < 2
        || !above.iter().any(|p| {
            matches!(p.body, Body::Heading(..)) || p.text().is_some_and(super::titled::numbered)
        })
    {
        return;
    }
    // An independent column above the table also has its own order.
    above.sort_by(|a, b| b.rect.bottom().total_cmp(&a.rect.bottom()));
    if above
        .windows(2)
        .any(|p| p[1].rect.bottom() > p[0].rect.y + 1.)
    {
        return;
    }
    let parallel = below.iter().any(|a| {
        below.iter().any(|b| {
            let (a, b) = (a.rect, b.rect);
            let common = a.bottom().min(b.bottom()) - a.y.max(b.y);
            a.right() < b.x && common > 0.5 * a.height.min(b.height)
        })
    });
    if !parallel {
        return;
    }
    // Keep all columns below the table in their original relative order.
    parts.sort_by(|a, b| {
        band(a).cmp(&band(b)).then_with(|| {
            if band(a) == 0 {
                b.rect.bottom().total_cmp(&a.rect.bottom())
            } else {
                std::cmp::Ordering::Equal
            }
        })
    });
}

/// Addresses of a page, and the areas which lead to them.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Links {
    areas: Vec<(Rect, usize)>,
    addresses: Vec<String>,
    known: HashMap<String, usize>,
}

impl Links {
    /// An address has one area per line.
    pub fn add(&mut self, area: Rect, address: String) {
        if self.areas.len() >= 2000 {
            return;
        }
        let next = self.addresses.len();
        let at = *self.known.entry(address).or_insert_with_key(|address| {
            self.addresses.push(address.clone());
            next
        });
        self.areas.push((area, at));
    }

    pub fn addresses(&self) -> &[String] {
        &self.addresses
    }

    /// Addresses of links whose rectangles intersect the visible part of a page.
    pub fn visible(&self, (x0, y0, x1, y1): (f32, f32, f32, f32)) -> impl Iterator<Item = &str> {
        self.areas.iter().filter_map(move |(area, id)| {
            let visible = area.width > 0.0
                && area.height > 0.0
                && area.x < x0.max(x1)
                && area.x + area.width > x0.min(x1)
                && area.y < y0.max(y1)
                && area.y + area.height > y0.min(y1);
            visible.then(|| self.address(*id))
        })
    }

    /// The address of an area.
    pub fn address(&self, at: usize) -> &str {
        &self.addresses[at]
    }

    /// The areas on the line at `y` which reach into the range from `x0` to `x1`.
    pub fn near(&self, x0: f32, x1: f32, y: f32) -> Vec<(Rect, usize)> {
        let here = |r: &Rect| {
            r.x - 1. <= x1 && x0 <= r.x + r.width + 1. && r.y - 1. <= y && y <= r.y + r.height + 1.
        };
        self.areas
            .iter()
            .filter(|(r, _)| here(r))
            .copied()
            .collect()
    }
}

/// What the page offers besides its text.
#[derive(Clone, Copy)]
pub(super) struct Context<'a> {
    pub regions: &'a [Rect],
    pub links: &'a Links,
    /// The first view of the page, if there is one. Its headings are reused.
    pub view: Option<&'a str>,
    /// The items of that view as it was before any line of it was written again.
    pub listed: &'a Listed,
    /// The headings that the tags of the page name.
    pub marks: Option<&'a HeadingMarks>,
    /// The height of the page, which places its margins.
    pub height: f32,
    /// The glyphs without text of the page.
    pub blanks: &'a [crate::pdf_sheet::Blank],
    /// The lines and boxes that the page draws.
    pub boxes: &'a [crate::pdf_sheet::Area],
    /// How many pages the file has.
    pub pages: &'a dyn Fn() -> usize,
    /// Whether the page is known to have contents.
    pub contents: bool,
    /// Whether columns that are painted by themselves go behind the names of their rows.
    pub paired: bool,
    /// Whether the tags of the page part the numbers of clauses from their texts: a table keeps them together.
    pub parted: bool,
}

struct Line<'a, 'b> {
    pieces: Vec<&'b Piece<'a>>,
    x0: f32,
    x1: f32,
    y: f32,
    em: f32,
    bold: bool,
    chars: usize,
    /// Whether it begins with the sign of an item that can also be a part of a text.
    sign: bool,
    /// The item of the first view that begins with it.
    shown: Option<Shown>,
    /// Whether the number or the sign of an item stands before it in a field of its own.
    item: bool,
    /// Whether it ends an entry of a table of contents.
    entry: bool,
    /// Whether it is the number of a page that a gap parts from its title.
    number: bool,
    /// Text in the type of a typewriter, whose letters look larger than others of its size.
    typed: bool,
    /// How many of its pieces are the label beside a field of several lines. The others are the first line of
    /// that field, and the line has their place and type.
    label: usize,
}

impl contents::Printed for Line<'_, '_> {
    fn place(&self) -> contents::Place {
        contents::Place {
            x0: self.x0,
            x1: self.x1,
            y: self.y,
            em: self.em,
            bold: self.pieces[0].bits[0].span.font_weight.is_bold(),
            entry: self.entry,
        }
    }
}

impl<'a, 'b> Line<'a, 'b> {
    fn new(pieces: Vec<&'b Piece<'a>>) -> Self {
        let mut count = [0, 0];
        for b in pieces.iter().flat_map(|p| &p.bits) {
            let n = b.text.chars().filter(|c| c.is_letter_or_digit()).count();
            count[usize::from(b.span.font_weight.is_bold())] += n;
        }
        // The sign of an item can be larger than its text.
        let text = match &pieces[..] {
            [sign, text @ ..] if !text.is_empty() && columns::enumerator(&sign.text()) => text,
            all => all,
        };
        Self {
            em: text.iter().map(|p| p.em).fold(0., f32::max),
            x0: pieces.iter().map(|p| p.x0).fold(f32::MAX, f32::min),
            x1: pieces.iter().map(|p| p.x1).fold(f32::MIN, f32::max),
            y: pieces[0].y,
            bold: count[1] > 0 && count[0] == 0,
            chars: count[0] + count[1],
            sign: false,
            shown: None,
            item: false,
            entry: contents::entry(&pieces),
            number: false,
            typed: false,
            label: 0,
            pieces,
        }
    }
    fn runs(&self) -> impl Iterator<Item = Run<'a>> {
        (self.pieces[self.label..].iter().flat_map(|p| &p.bits)).map(Bit::run)
    }
    /// Where the text behind the first colon of the line begins, and whether a wide blank stands before it.
    fn value(&self) -> Option<(f32, bool)> {
        if self.label > 0 {
            return Some((self.x0, true));
        }
        let mut bits = self.pieces.iter().flat_map(|p| &p.bits);
        let label = bits.find(|b| b.text.trim_end().ends_with([':', '：']))?;
        let text = bits.find(|b| !b.text.trim().is_empty())?;
        Some((text.x0, text.x0 - label.x1 >= WIDE * self.em))
    }
    /// Looks for the line among the items of the first view. Only the lines around it tell whether a
    /// dash or the letter "o" is the sign of an item, and that view has looked at them.
    fn look_up(&mut self, listed: &Listed) {
        let first = self.first();
        let sign = first == "o" || first.starts_with(may_mark);
        if !sign && !marker(first) {
            return;
        }
        let text: Vec<String> = self.pieces.iter().map(|p| p.text()).collect();
        let text = text.join(" ");
        let mut words = text.trim_start().chars();
        words.by_ref().take(usize::from(sign)).for_each(drop);
        self.shown = listed.find(words.as_str());
        self.sign |= sign && self.shown.is_some();
    }
    /// How many long texts it holds that stand further apart than words do, and how many of them go
    /// on from a line above: they begin with a small letter, or with one that has a single form. The
    /// first letter of a column can be larger than its line.
    fn texts(&self) -> (usize, usize) {
        let mut texts: Vec<(usize, bool)> = Vec::new();
        let mut last: Option<&Bit> = None;
        for bit in self.pieces.iter().flat_map(|p| &p.bits) {
            if last.is_none_or(|last| bit.x0 - last.x1 > bit.em.min(last.em)) {
                let small = |c: char| c.is_alphabetic() && !c.is_uppercase();
                texts.push((0, bit.text.trim_start().starts_with(small)));
            }
            let letters = bit.text.trim().chars().count();
            texts
                .last_mut()
                .iter_mut()
                .for_each(|text| text.0 += letters);
            last = Some(bit);
        }
        texts.retain(|(letters, _)| *letters >= 16);
        (
            texts.len(),
            texts.iter().filter(|(_, small)| *small).count(),
        )
    }
    /// Where the text behind the widest gap begins if it has fields side by side: two of them stand far
    /// apart, and the words of a field do not. The sign or the number of an item is no field.
    fn fields(&self) -> Option<f32> {
        let pieces = &self.pieces[self.label..];
        let bits: Vec<&Bit> = pieces.iter().flat_map(|p| &p.bits).collect();
        let sign =
            |b: &Bit| columns::enumerator(b.text) || label(b.text) || b.text.starts_with(bullet);
        let from = usize::from(bits.first().is_some_and(|b| sign(b)));
        let gap = |w: &[&Bit]| ((w[1].x0 - w[0].x1) / w[0].em.max(w[1].em), w[1].x0);
        let gaps = || bits[from..].windows(2).map(gap);
        let (widest, x) = gaps().fold((0., 0.), |a: (f32, f32), b| if b.0 > a.0 { b } else { a });
        let near = gaps().fold(f32::MAX, |least, gap| least.min(gap.0));
        (widest > 3. && (gaps().count() == 1 || widest > 1.5 * near)).then_some(x)
    }
    fn first(&self) -> &str {
        let text = self.pieces[0].bits[0].text;
        text.split_whitespace().next().unwrap_or("")
    }
    // A bullet stands apart from the word after it: in ◦C the circle is a degree. The lists of Word
    // have the "o" of a typewriter for one.
    fn bullet(&self) -> bool {
        let bits = &self.pieces[0].bits;
        let letter = || {
            let mut bits = self.pieces.iter().flat_map(|p| &p.bits);
            (bits.next().zip(bits.next())).is_some_and(|(sign, text)| circle(sign, text))
        };
        let apart = || {
            let next = bits.get(1);
            let apart = || next.is_none_or(|next| paint::space(&bits[0], next) == " ");
            bits[0].apart().unwrap_or_else(apart)
        };
        let adorned = || {
            let text: Vec<String> = self.pieces.iter().map(|p| p.text()).collect();
            adorned(&text.join(" "))
        };
        self.sign || bits[0].text.starts_with(bullet) && apart() && !adorned() || letter()
    }
    fn last(&self) -> &str {
        self.pieces
            .last()
            .and_then(|p| p.bits.last())
            .map_or("", |b| b.text.trim_end())
    }
}

/// Whether a letter is the small circle of a list in Word, an "o" in the type of a typewriter.
fn circle(sign: &Bit, text: &Bit) -> bool {
    sign.text.trim() == "o" && sign.span.is_monospace && !text.span.is_monospace
}

// Running text, one line at a time. Fields on one baseline form one line.
fn lines<'a, 'b>(rows: &'b [Row<'a>]) -> Vec<Line<'a, 'b>> {
    // A field with a number or a dash alone is the sign of an item where another row has one too.
    let sign = |r: &Row| {
        let text = (r.cells.len() > 1).then(|| paint::cell_text(&r.cells[0]));
        // A longer number is a year or an amount.
        let short = |text: &str| text.bytes().filter(u8::is_ascii_digit).count() <= 3;
        text.filter(|text| columns::enumerator(text) && short(text))
    };
    let items = rows.iter().filter_map(sign).nth(1).is_some() && !numbered_lines(rows);
    let sole = |text: &String| text.chars().count() == 1 && text.starts_with(dash);
    let dashes = rows.iter().filter_map(sign).filter(sole).nth(1).is_some();
    let mut out: Vec<Line> = Vec::new();
    for r in rows {
        let from = out.len();
        if on_line(r) || noted(r) {
            let pieces = r.cells.iter().flat_map(|c| &c.lines).collect();
            let mut parts = contents::split(pieces);
            match parts.len() {
                1 => put(&mut out, parts.remove(0)),
                _ => out.extend(parts.into_iter().map(Line::new)),
            }
        } else if let Some(lines) = contents::printed(r) {
            lines.into_iter().for_each(|line| put(&mut out, line));
        } else {
            let mut cells = &r.cells[..];
            // The sign of an item or the number of a section stands beside the first line of its text.
            if let [mark, text, rest @ ..] = cells
                && let ([mark], [first, next @ ..]) = (&mark.lines[..], &text.lines[..])
                && (mark.y - first.y).abs() < 0.4 * r.em()
                && (sign(r).is_some() || label(&mark.text()))
            {
                put(&mut out, vec![mark, first]);
                next.iter().for_each(|l| put(&mut out, vec![l]));
                cells = rest;
            }
            // A label stands before the first line of its value.
            while labels::before(cells)
                && let [name, text, rest @ ..] = cells
            {
                let from = out.len();
                out.extend(text.lines.iter().map(|l| Line::new(vec![l])));
                out[from].label = name.lines.len();
                out[from].pieces.splice(..0, &name.lines);
                cells = rest;
            }
            for l in cells.iter().flat_map(|c| &c.lines) {
                put(&mut out, vec![l]);
            }
        }
        if let Some(line) = out.get_mut(from)
            && let Some(sign) = sign(r)
        {
            line.item = items;
            line.sign = dashes && sole(&sign);
        }
    }
    out
}

/// Whether the fields of a row stand on one line. That of a scan can run up or down a little.
fn on_line(r: &Row) -> bool {
    let near = 0.4 * r.em();
    let beside = |w: &[Cell]| (w[0].top() - w[1].top()).abs() < near;
    r.top() - r.low() < near
        || r.cells.iter().all(|c| c.lines.len() == 1) && r.cells.windows(2).all(beside)
}

/// Whether the fields of a row are one printed line but for the raised signs of notes, as in a line
/// whose words stand far apart.
fn noted(r: &Row) -> bool {
    let single = r.cells.iter().all(|c| c.lines.len() == 1);
    let Some(base) = (r.cells.iter().max_by_key(|c| c.length())).filter(|_| single) else {
        return false;
    };
    let (em, base) = (r.em(), base.lines[0].y);
    let raised = |c: &Cell| {
        let note = paint::names_note(&paint::cell_text(c));
        note && (0. ..0.85 * em).contains(&(c.lines[0].y - base))
    };
    let apart = r
        .cells
        .iter()
        .filter(|c| (c.lines[0].y - base).abs() >= 0.4 * em);
    let (all, notes) = apart.fold((0, 0), |(all, notes), c| {
        (all + 1, notes + usize::from(raised(c)))
    });
    all == notes && 3 * all <= r.cells.len()
}

/// The letters of a first view outside of its programs, line by line. None if it has no program, and if
/// most letters of the page are as wide as each other, which says nothing of its lines then.
fn beside_code(view: &str, pieces: &[Piece]) -> Option<String> {
    if !view.contains("```") {
        return None;
    }
    /// Letters of the view that are looked through for all lines of a page together.
    const MAX_LOOKS: usize = 100_000_000;
    let bits = || pieces.iter().flat_map(|p| &p.bits);
    let (all, typed) = bits().fold((0, 0), |(all, typed), b| {
        let n = b.text.len();
        (all + n, typed + if b.span.is_monospace { n } else { 0 })
    });
    let lines = bits().filter(|b| b.span.is_monospace).count();
    if 4 * typed > 3 * all || lines.saturating_mul(view.len()) > MAX_LOOKS {
        return None;
    }
    let mut code = 0;
    let mut out = String::from("\n");
    for line in view.lines() {
        let fence = crate::markup::code_line(line, &mut code);
        if code == 0 && !fence {
            out.push_str(&clean_key(line));
            out.push('\n');
        }
    }
    Some(out)
}

/// Whether the lines of a page have a size of their own each, as in the recognised text of a scan: the
/// page has eight sizes or more, and at least half of the lines that stand right below another one are a
/// little larger or smaller than that one. Where few lines tell, no size is that of half of all lines.
fn uneven(pieces: &[Piece]) -> bool {
    const TELL: usize = 8;
    let long = |p: &&Piece| p.bits.iter().map(|b| b.text.chars().count()).sum::<usize>() >= 8;
    let below = |a: &Piece, b: &Piece| {
        let edge = |a: f32, b: f32, em: f32| (a - b).abs() < 2. * em;
        (0.7..2.2).contains(&((a.y - b.y) / a.em))
            && (edge(a.x0, b.x0, a.em) || edge(a.x1, b.x1, a.em))
    };
    let (mut pairs, mut other) = (0, 0);
    let (mut lines, mut sizes): (usize, HashMap<i32, usize>) = (0, HashMap::new());
    let mut last: Option<&Piece> = None;
    for piece in pieces {
        let own = Some(piece).filter(long);
        if let (Some(a), Some(b)) = (last, own)
            && below(a, b)
        {
            pairs += 1;
            other += usize::from((0.01..0.3).contains(&((a.em - b.em).abs() / a.em)));
        }
        if let Some(piece) = own {
            *sizes.entry((4. * piece.em).round() as i32).or_default() += 1;
            lines += 1;
        }
        last = own;
    }
    let most = sizes.values().copied().max().unwrap_or(0);
    sizes.len() >= TELL
        && match pairs {
            TELL.. => 2 * other >= pairs,
            _ => 2 * most < lines,
        }
}

/// Whether lines in the type of a typewriter are a program and no text: one of four at least has a sign
/// that stands in no sentence.
fn coded(lines: &[Line]) -> bool {
    let signs = lines.iter().filter(|line| {
        let text: Vec<String> = line.pieces.iter().map(|p| p.text()).collect();
        signed(text.join(" ").trim())
    });
    4 * signs.count() >= lines.len()
}

/// Whether a line has a sign of a program: a brace, the call of a function, a field of a list, an equals
/// sign, a tag, an option or a prompt.
fn signed(line: &str) -> bool {
    let mut before = None;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        let after = chars.peek().copied();
        let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
        let named = |c: Option<char>| c.is_some_and(char::is_alphabetic);
        let found = match c {
            '{' | '}' | '\\' => true,
            '(' | '[' => word(before) || before == Some('_'),
            '=' => before != Some('=') && after.is_some_and(|c| c != '='),
            '<' => named(after) || matches!(after, Some('/' | '!' | '?')),
            '>' => matches!(before, Some('-' | '=' | '>')),
            '_' => word(before) && word(after),
            '-' => matches!(before, Some('-' | '[')) && named(after),
            '$' => before.is_none() && after == Some(' '),
            '#' => before.is_none() && (named(after) || after == Some('!')),
            _ => false,
        };
        if found {
            return true;
        }
        before = Some(c);
    }
    false
}

/// The lines of a program as they are printed, each with the blanks before it and between its parts.
fn program(lines: &[Line]) -> String {
    let left = lines.iter().map(|line| line.x0).fold(f32::MAX, f32::min);
    let bits = || lines.iter().flat_map(|l| &l.pieces).flat_map(|p| &p.bits);
    let (wide, signs) = bits().fold((0., 0), |(wide, signs), b| {
        (wide + b.x1 - b.x0, signs + b.text.chars().count())
    });
    let step = (wide / signs.max(1) as f32).max(1.);
    let mut out = String::new();
    for line in lines {
        let mut end = left;
        for (i, piece) in line.pieces.iter().enumerate() {
            let least = usize::from(i > 0);
            let blanks = ((piece.x0 - end) / step).round().clamp(0., 200.) as usize;
            out.extend(std::iter::repeat_n(' ', blanks.max(least)));
            out.push_str(piece.text().trim_end());
            end = piece.x1;
        }
        out.push('\n');
    }
    let fence = crate::markup::fence(&out);
    format!("{fence}\n{out}{fence}")
}

/// The pieces that raised numbers and formulas make of a line, at most.
const PIECES: usize = 128;

/// Adds the pieces of a line. If they go on right where the line before ends, they are a part of it, as
/// a raised number is in the letters of the text and as the words behind it are.
fn put<'a, 'b>(out: &mut Vec<Line<'a, 'b>>, pieces: Vec<&'b Piece<'a>>) {
    let line = Line::new(pieces);
    let goes_on = |a: &mut Line| {
        let em = a.em.max(line.em);
        a.pieces.len() < PIECES
            && (a.y - line.y).abs() < 0.65 * em
            && (-0.3 * em..em).contains(&(line.x0 - a.x1))
    };
    let Some(before) = out.pop_if(goes_on) else {
        return out.push(line);
    };
    // The longer part stands on the base line of both.
    let y = if before.chars < line.chars {
        line.y
    } else {
        before.y
    };
    let pieces = before.pieces.into_iter().chain(line.pieces).collect();
    out.push(Line {
        y,
        ..Line::new(pieces)
    });
}

/// Whether the numbers before these rows count the printed lines, as at the margin of a court paper,
/// and not items: sentences go on from one of them to the next.
fn numbered_lines(rows: &[Row]) -> bool {
    let counts = |c: &Cell| paint::cell_text(c).bytes().all(|b| b.is_ascii_digit());
    let (mut all, mut on) = (0, 0);
    for w in rows.windows(2) {
        let (Some(last), [number, text, ..]) = (w[0].cells.last(), &w[1].cells[..]) else {
            continue;
        };
        if counts(number) {
            all += 1;
            let small = paint::cell_text(text).starts_with(char::is_lowercase);
            on += usize::from(small && !ends_sentence(&paint::cell_text(last)));
        }
    }
    on >= 2 && on * 4 >= all
}

fn dash(c: char) -> bool {
    matches!(c, '-' | '–' | '—' | '−')
}

/// The sign before an item of a list. The signs of many symbol fonts have a code for private use.
pub(super) fn bullet(c: char) -> bool {
    list_sign(c) || matches!(c, '\u{e000}'..='\u{f8ff}')
}

// "1.", "(a)", "iv)" at the start of a line.
pub(super) fn marker(text: &str) -> bool {
    let t = text.strip_prefix('(').unwrap_or(text);
    let Some(t) = t.strip_suffix(['.', ')', '、']) else {
        return false;
    };
    !t.is_empty()
        && (t.len() <= 3 && t.bytes().all(|b| b.is_ascii_digit())
            || t.len() == 1 && t.bytes().all(|b| b.is_ascii_alphabetic())
            || t.len() <= 5 && t.bytes().all(|b| b"ivxIVX".contains(&b)))
}

pub(super) fn ends_sentence(text: &str) -> bool {
    let t = text.trim_end_matches(['"', '”', '’', ')', ']', '」', '）']);
    t.ends_with(['.', '!', '?', ':', '。', '！', '？', '：', '；', ';'])
}

/// Whether a marker comes right after another one in small letters: "(b)" after "(a)", "iv." after "iii.".
pub(super) fn follows(a: &str, b: &str) -> bool {
    const ROMAN: [&str; 10] = ["i", "ii", "iii", "iv", "v", "vi", "vii", "viii", "ix", "x"];
    let core = |t: &str| t.trim_matches(['(', ')', '.', '、']).to_owned();
    let letter = |t: &String| (t.len() == 1).then(|| t.as_bytes()[0].wrapping_sub(b'a'));
    let roman = |t: &String| ROMAN.iter().position(|r| r == t);
    let (a, b) = (core(a), core(b));
    (letter(&a).zip(letter(&b))).is_some_and(|(a, b)| a < 26 && b == a + 1)
        || (roman(&a).zip(roman(&b))).is_some_and(|(a, b)| b == a + 1)
}

fn lower(word: &str) -> bool {
    let letter = word.chars().find(|c| c.is_letter_or_digit());
    letter.is_some_and(char::is_lowercase)
}

/// Whether line `b` begins an entry of a list. `top` is the first line of the paragraph before it,
/// and `item` is the same line if an entry begins with it.
fn begins_item(a: &Line, b: &Line, top: &Line, item: Option<&Line>) -> bool {
    let em = a.em.max(b.em);
    let first = b.first();
    // "- one" and "- two"
    let mut signs = first.chars();
    let sign = signs.next().is_some_and(|c| !c.is_letter_or_digit()) && signs.next().is_none();
    let alike = sign && top.first() == first && (top.x0 - b.x0).abs() < em;
    let next = item.is_some_and(|item| {
        (item.x0 - b.x0).abs() < em && marker(item.first()) && follows(item.first(), first)
    });
    // "b)" stands in no sentence, "v." can.
    let named = !lower(first) || first.ends_with(')');
    let begins = ends_sentence(a.last()) && named || item.is_some() && !lower(first) || next;
    b.bullet() || b.item || alike || marker(first) && begins
}

// Where the lines around it say nothing: a wrapped line ends because the next word does not fit. If
// it would have fitted, the writer ended the line. `item` is the first line of a list entry.
fn continues(a: &Line, b: &Line, right: f32, pitch: f32, item: Option<&Line>) -> bool {
    let em = a.em.max(b.em);
    let drop = a.y - b.y;
    if drop < 0.45 * em || drop > 1.38 * pitch || drop > 2.2 * em || (a.em - b.em).abs() > 0.08 * em
    {
        return false;
    }
    let (last, first) = (a.last(), b.first());
    if a.bold != b.bold || a.entry && (b.entry || !lower(first)) {
        return false;
    }
    let word = 0.5 * em * first.chars().count() as f32;
    let room = right - a.x1 - 0.3 * em - word;
    if room > 4. * em || room > em && !lower(first) {
        return false;
    }
    // A first-line indent after a full stop starts a paragraph.
    !(b.x0 > a.x0 + 0.8 * em && b.x0 < a.x0 + 4. * em && ends_sentence(last) && item.is_none())
}

/// Whether two lines can be of one title: all of it is slanted or none, and all of it is in capitals or
/// none. A few of these can be a short form.
fn one_type(a: &Line, b: &Line) -> bool {
    let slanted = |line: &Line| {
        let mut bits = line.pieces.iter().flat_map(|p| &p.bits);
        bits.all(|b| b.span.is_italic)
    };
    let letters = |line: &Line, small: bool| {
        let bits = line.pieces.iter().flat_map(|p| &p.bits);
        let letters = bits.flat_map(|b| b.text.chars());
        letters
            .filter(|c| {
                if small {
                    c.is_lowercase()
                } else {
                    c.is_uppercase()
                }
            })
            .count()
    };
    let capitals = |line: &Line| letters(line, true) == 0 && letters(line, false) >= CAPITALS;
    let parted = capitals(a) && letters(b, true) > 0 || capitals(b) && letters(a, true) > 0;
    slanted(a) == slanted(b) && !parted
}

/// The edges of the first line of the running text that follows the rest of a title, if the title stands
/// between them and the line is wide enough to show the margins of the column. A title has larger letters
/// than its text, or bold ones. Names above the columns of a table can be smaller than its rows, and stand
/// beside the first of them.
fn column_below(lines: &[Line], body: f32) -> Option<(f32, f32)> {
    let title = &lines[0];
    let alike =
        |line: &&Line| line.bold == title.bold && (line.em - title.em).abs() < 0.05 * title.em;
    let below = lines.iter().take(TITLE_LINES).find(|line| !alike(line))?;
    let text = !below.bold && (below.em - body).abs() < 0.05 * body;
    let shows = title.bold || title.em > below.em;
    let over = title.x0 > below.x0 - title.em && title.x1 < below.x1 + title.em;
    let wide = below.x1 - below.x0 >= 14. * body;
    (text && shows && over && wide).then_some((below.x0, below.x1))
}

/// Whether a short field ends line `a` or begins line `b`, as in the lines of an address with its
/// telephone number or of a form. No sentence goes on from such a field, and into one only with a
/// small letter: the boxes for the answer can stand behind the end of a question.
fn fields_part(a: &Line, b: &Line) -> bool {
    // A picture beside a sentence parts the last word of a line from the others, and a formula that has
    // no letters parts the words around it: ". Furthermore, | each". But a row of dots parts fields.
    let dots = |text: &str| {
        let signs = text.chars().filter(|c| !c.is_whitespace());
        signs.take(2).eq("..".chars())
    };
    let goes_on =
        |text: &str| !dots(text) && (lower(text) || text.starts_with(['.', ',', ';', ')']));
    let word =
        |piece: &Piece| (goes_on(&piece.text()) || a.last().ends_with(',')) && lower(b.first());
    // One letter in a field of its own can be the sign of an item, such as the "o" of Word.
    let sign = || match &b.pieces[..] {
        [sign, text, ..] => text.x0 - sign.x1 > 0.8 * b.em && single(sign),
        _ => false,
    };
    let gutter = gutter(a, b);
    short(a, true, gutter).is_some_and(|field| !word(field))
        || !lower(b.first()) && short(b, false, gutter).is_some()
        || a.last().ends_with(':') && sign()
        || labelled(a, b)
}

/// Whether line `b` begins with a label and its value. A word before a colon can stand at the start of a line
/// of running text as well, with a wide blank behind it: a label with a small letter has its value right below
/// that of the line above.
fn labelled(a: &Line, b: &Line) -> bool {
    let Some((x, wide)) = b.value() else {
        return false;
    };
    let below = |(y, far): (f32, bool)| (far || wide) && (x - y).abs() < 0.25 * b.em;
    let field = || field(b, false, gutter(a, b)).is_some_and(|(_, to)| labels::named(to));
    b.label > 0 || a.value().is_some_and(below) || wide && !lower(b.first()) && field()
}

fn single(piece: &Piece) -> bool {
    piece.text().chars().nth(1).is_none()
}

/// Whether a sentence ends with this piece of a line.
fn stops(piece: &Piece) -> bool {
    let text = piece.text();
    let end = text.trim_end_matches(['"', '”', '’', ')', ']']);
    end.ends_with(['.', '!', '?'])
}

/// Whether two lines have a wide blank at the same place, as those of two columns have that are read
/// across. The blanks that a typist sets behind a stop can stand there by chance.
fn gutter(a: &Line, b: &Line) -> bool {
    let gaps = |line: &Line| -> Vec<(f32, f32, bool)> {
        let gaps = line.pieces[line.label..].windows(2).filter_map(|w| {
            let wide = w[1].x0 - w[0].x1 >= WIDE * line.em;
            wide.then(|| (w[0].x1, w[1].x0, stops(w[0])))
        });
        gaps.collect()
    };
    let (a, b, em) = (gaps(a), gaps(b), a.em.min(b.em));
    let same = |a: &(f32, f32, bool), b: &(f32, f32, bool)| {
        a.1.min(b.1) - a.0.max(b.0) > 0.5 * em && !(a.2 && b.2)
    };
    a.iter().any(|a| b.iter().any(|b| same(a, b)))
}

/// The first piece of the last or the first field of a line, if that is less than half of the line.
fn short<'a, 'b>(line: &Line<'a, 'b>, last: bool, gutter: bool) -> Option<&'b Piece<'a>> {
    let (from, to) = field(line, last, gutter)?;
    (2. * (to.x1 - from.x0) < line.x1 - line.x0).then_some(from)
}

/// The least blank between two fields of a line, in type sizes.
const WIDE: f32 = 1.3;

/// The first and the last piece of the last or the first field of a line whose blanks part it into
/// fields. None for another line: one that is set to the width of its column has blanks of one width.
fn field<'a, 'b>(
    line: &Line<'a, 'b>,
    last: bool,
    gutter: bool,
) -> Option<(&'b Piece<'a>, &'b Piece<'a>)> {
    let mut pieces = &line.pieces[line.label..];
    // The number or the sign of an item stands apart from its text.
    if let [sign, text @ ..] = pieces
        && (single(sign) || columns::enumerator(&sign.text()))
    {
        pieces = text;
    }
    let gaps = || (pieces.windows(2)).map(|w| (w[1].x0 - w[0].x1) / line.em);
    let (least, most) = gaps().fold((f32::MAX, 0.), |(a, b), gap| (gap.min(a), gap.max(b)));
    if most < WIDE {
        return None;
    }
    let words = |p: &&Piece| p.text().split_whitespace().nth(1).is_some();
    if most < 2. * least && most < 6. && !pieces.iter().any(words) || even(pieces, gutter) {
        return None;
    }
    let mut wide = gaps().enumerate().filter(|g| g.1 >= WIDE).map(|g| g.0);
    if last {
        Some((pieces[wide.next_back()? + 1], pieces.last()?))
    } else {
        Some((pieces[0], pieces[wide.next()?]))
    }
}

/// Whether the blanks between all words of a line are about as wide as the widest one. A typist sets
/// two between a sentence and the next one, but a `gutter` parts two columns.
fn even(pieces: &[&Piece], gutter: bool) -> bool {
    let mut words: Vec<Piece> = vec![];
    for &piece in pieces {
        match piece.words() {
            Some(known) => words.extend(known),
            // The blanks inside it are not known.
            None if piece.text().split_whitespace().nth(1).is_some() => return false,
            None => words.push(piece.clone()),
        }
    }
    let blank = |a: &Piece, b: &Piece| {
        let next = b.text().chars().find(|c| c.is_letter_or_digit());
        let begins = next.is_some_and(|c| c.is_letter() && !c.is_lowercase());
        let two = !gutter && begins && stops(a);
        (b.x0 - a.x1) / if two { 2. } else { 1. }
    };
    let mut gaps: Vec<f32> = words.windows(2).map(|w| blank(&w[0], &w[1])).collect();
    gaps.sort_by(f32::total_cmp);
    (gaps.last()).is_some_and(|most| gaps.len() > 2 && *most < 2. * gaps[gaps.len() / 2])
}

/// Whether line `b` holds the rest of a word that a hyphen cuts at the end of line `a`. No line ends
/// inside a word on purpose, whatever its type and the room behind it: the recognised text of a scan
/// gives each word a size of its own, and the caption of a picture is as narrow as that.
fn cut(a: &Line, b: &Line) -> bool {
    let em = a.em.min(b.em);
    let mut end = a.last().chars().rev();
    let hyphen = end
        .next()
        .is_some_and(|c| matches!(c, '-' | '\u{2010}' | '\u{ad}'));
    let (last, first) = (end.next(), b.first().chars().next());
    let small = first.is_some_and(char::is_lowercase);
    // A number alone below a line is the number of a page.
    let number = || {
        let letters =
            (b.pieces.iter().flat_map(|p| &p.bits)).any(|b| b.text.contains(char::is_alphabetic));
        first.is_some_and(|c| c.is_ascii_digit()) && letters && !marker(b.first())
    };
    let word = last.is_some_and(char::is_alphanumeric) && small
        || last.is_some_and(char::is_alphabetic) && number();
    let centred = (a.x0 + a.x1 - b.x0 - b.x1).abs() < em;
    let column = (b.x0 < a.x0 + 6. * em || centred) && b.x0 < a.x1 && a.x0 < b.x1;
    hyphen && word && column && (0.45 * em..2.2 * em).contains(&(a.y - b.y))
}

// Left and right end of some lines.
fn ends(lines: &[Line]) -> (f32, f32) {
    (
        lines.iter().map(|l| l.x0).fold(f32::MAX, f32::min),
        lines.iter().map(|l| l.x1).fold(f32::MIN, f32::max),
    )
}

// The margins where line `at` follows the line before it. A caption or a note
// above or below a column can be wider than its lines.
fn margins(lines: &[Line], at: usize, all: (f32, f32)) -> (f32, f32) {
    let before = at.checked_sub(5).map(|from| &lines[from..=at]);
    let after = lines.get(at - 1..at + 5);
    [before, after]
        .into_iter()
        .flatten()
        .map(ends)
        .fold(all, |a, b| if b.1 < a.1 { b } else { a })
}

struct Writer<'c> {
    out: String,
    style: (bool, bool),
    link: Option<usize>,
    /// None for plain text.
    links: Option<&'c Links>,
    emphasis: bool,
}

/// The marks of bold and of slanted text.
fn stars(style: (bool, bool)) -> &'static str {
    match style {
        (true, true) => "***",
        (true, false) => "**",
        (false, true) => "*",
        _ => "",
    }
}

impl Writer<'_> {
    /// `next` is the sign that follows.
    fn close(&mut self, next: Option<char>) {
        let link = self.links.zip(self.link.take());
        let next = if link.is_some() { Some(']') } else { next };
        let mark = stars(self.style);
        if !mark.is_empty() {
            let at = emphasis::closes(&self.out, next);
            self.out.insert_str(at, mark);
        }
        self.style = (false, false);
        if let Some((links, i)) = link {
            self.out.push_str("](");
            self.out.push_str(&links.addresses[i]);
            self.out.push(')');
        }
    }

    fn put(&mut self, text: &str, sep: &str, style: (bool, bool), link: Option<usize>) {
        // No language has a blank between a link and the sign that ends the
        // clause behind it, or the bracket that opens before it.
        let tight = match (self.link, link) {
            (None, Some(_)) => self.out.ends_with(['(', '[']),
            (Some(_), None) => ends_clause(text),
            _ => false,
        };
        let sep = if tight { "" } else { sep };
        let mut text = text;
        if link != self.link || style != self.style {
            let bracket = link.map(|_| '[');
            self.close(sep.chars().next().or(bracket).or(text.chars().next()));
            self.out.push_str(sep);
            self.out.extend(bracket);
            self.link = link;
            // Signs alone have no weight that anyone could see.
            if style != (false, false)
                && text.contains(char::is_alphanumeric)
                && let Some(at) = emphasis::opens(&self.out, text)
            {
                let (signs, words) = text.split_at(at);
                self.out.push_str(signs);
                self.out.push_str(stars(style));
                self.style = style;
                text = words;
            }
        } else {
            self.out.push_str(sep);
        }
        self.out.push_str(text);
    }

    fn bit(&mut self, p: &Piece, b: &Bit, text: &str, sep: &str) {
        let plain = !text.chars().any(char::is_letter_or_digit);
        let style = if self.links.is_none() || !self.emphasis {
            (false, false)
        } else if plain {
            self.style
        } else {
            (b.span.font_weight.is_bold(), b.span.is_italic)
        };
        let r = b.span.bbox;
        let near = self
            .links
            .map(|links| links.near(b.x0, b.x1, r.y + r.height * 0.3))
            .unwrap_or_default();
        if near.is_empty() {
            self.put(text, sep, style, None);
            return;
        }
        // A link can cover a part of a run, such as an address in a sentence.
        let link = |x: f32| {
            let here = |r: &Rect| r.x - 1. <= x && x <= r.x + r.width + 1.;
            near.iter().find(|(r, _)| here(r)).map(|(_, at)| *at)
        };
        let mut sep = sep;
        for (part, link) in paint::parts(b, link) {
            let mut text = String::new();
            paint::bit_text(p, &part, &mut text);
            self.put(&text, sep, style, link);
            sep = if part.text.ends_with(char::is_whitespace) {
                " "
            } else {
                ""
            };
        }
    }
}

fn paragraph(lines: &[Line], links: Option<&Links>) -> String {
    let mut w = Writer {
        out: String::new(),
        style: (false, false),
        link: None,
        links,
        emphasis: true,
    };
    let mut text = String::new();
    let edge = lines.iter().map(|line| line.x1).fold(f32::MIN, f32::max);
    // In Chinese and Japanese a full line goes on in the next one without a blank.
    let joint = |above: &Piece, p: &Piece, text: &str, other: &'static str| {
        let last = above.bits.last().map_or("", |b| b.text);
        if above.y - p.y <= 0.6 * p.em || !line_runs_on(last, text) {
            other
        } else if had_room(text, (edge - above.x1) / p.em.max(1.)) {
            " "
        } else {
            ""
        }
    };
    for (n, line) in lines.iter().enumerate() {
        for (i, p) in line.pieces.iter().enumerate() {
            for (j, b) in p.bits.iter().enumerate() {
                text.clear();
                paint::bit_text(p, b, &mut text);
                let sep = if n == 0 && i == 0 && j == 0 {
                    ""
                } else if j > 0 {
                    paint::space(&p.bits[j - 1], b)
                } else if i > 0 {
                    // A field beside a label can have several lines. The sign of a note stands close to
                    // its word.
                    let before = line.pieces[i - 1];
                    let level = (before.y - p.y).abs() < 0.85 * p.em.max(before.em);
                    let near = level && (p.x0 - before.x1).abs() < 0.15 * p.em.max(before.em);
                    let other = match before.bits.last().filter(|_| near) {
                        Some(last) => paint::space(last, b),
                        None => " ",
                    };
                    joint(before, p, &text, other)
                } else if line.number {
                    w.out.truncate(contents::unled(&w.out).len());
                    "\t"
                } else {
                    let above = &lines[n - 1];
                    let other = paint::wrap(above.last(), &text);
                    (above.pieces.last()).map_or(other, |a| joint(a, p, &text, other))
                };
                w.bit(p, b, &text, sep);
            }
        }
    }
    w.close(None);
    w.out
}

/// Adds the second half of a paragraph to the first one. Stressed words can go on from one to the
/// other.
fn go_on(text: &mut String, more: &str) {
    let words = text.trim_end_matches('*');
    let (rest, stars) = (more.trim_start_matches('*'), text.len() - words.len());
    let sep = paint::wrap(words, rest);
    let stressed = stars > 0 && stars == more.len() - rest.len() && words.contains('*');
    if stressed {
        text.truncate(text.len() - stars);
    }
    text.push_str(sep);
    text.push_str(if stressed { rest } else { more });
}

/// How much of a page is in letters of each size, in half points, light and bold.
fn amounts(pieces: &[Piece]) -> BTreeMap<(i32, bool), usize> {
    let mut looks = BTreeMap::new();
    for b in pieces.iter().flat_map(|p| &p.bits) {
        let look = ((b.em * 2.).round() as i32, b.span.font_weight.is_bold());
        *looks.entry(look).or_default() += b.text.len();
    }
    looks
}

/// A document's body size, as far as this page shows it.
fn body_size(looks: &BTreeMap<(i32, bool), usize>) -> f32 {
    let mut sizes: BTreeMap<i32, usize> = BTreeMap::new();
    for ((size, _), count) in looks {
        *sizes.entry(*size).or_default() += count;
    }
    let total: usize = sizes.values().sum();
    let large: usize = sizes.range(18..).map(|s| s.1).sum();
    let from = if large * 8 >= total { 18 } else { 0 };
    let mode = sizes.range(from..).max_by_key(|s| s.1).map_or(20, |s| *s.0);
    (mode as f32 * 0.5).min(12.)
}

/// Whether most of the letters in the size of the text are those of a typewriter.
fn typed_text(pieces: &[Piece], body: f32) -> bool {
    let bits = pieces.iter().flat_map(|p| &p.bits);
    let own = bits.filter(|b| (b.em * 2.).round() * 0.5 == body);
    let (all, typed) = own.fold((0, 0), |(all, typed), b| {
        let n = b.text.len();
        (all + n, typed + if b.span.is_monospace { n } else { 0 })
    });
    2 * typed >= all
}

/// The size of the letters that more than half of the page has, and whether they are bold. Without such
/// letters the size is none.
fn letters_of_text(looks: &BTreeMap<(i32, bool), usize>) -> (f32, bool) {
    let all: usize = looks.values().sum();
    let most = looks.iter().find(|(_, count)| 2 * **count > all);
    most.map_or((f32::NAN, false), |((size, bold), _)| {
        (*size as f32 * 0.5, *bold)
    })
}

/// The colour that most letters of a page have.
fn ink(pieces: &[Piece]) -> Option<[u8; 3]> {
    let mut counts = BTreeMap::<_, usize>::new();
    for bit in pieces.iter().flat_map(|p| &p.bits) {
        *counts.entry(shade(bit.span)).or_default() += bit.text.len();
    }
    let most = counts.into_iter().max_by_key(|(_, count)| *count);
    most.map(|(shade, _)| shade)
}

fn shade(run: &TextSpan) -> [u8; 3] {
    let color = &run.color;
    [color.r, color.g, color.b].map(|part| (part * 255.) as u8)
}

/// The full stops of scripts that have one of their own. It is nothing but the end of a sentence.
const STOPS: [char; 6] = ['。', '｡', '।', '॥', '۔', '։'];

fn title(text: &str, large: bool) -> bool {
    // The number of a section is neither a value nor the end of a sentence.
    let text = numbered_title(text).unwrap_or(text);
    let words = text.split_whitespace().count();
    let n = text.chars().count();
    // Papers can have long titles. They are no sentences.
    let long = large && words <= 40 && n <= 12 * words && !ends_sentence(text);
    let letters = text.chars().filter(|c| c.is_letter()).count();
    let first = text.chars().find(|c| c.is_letter());
    (long || words <= 20 && (2..=200).contains(&n))
        && letters >= 2
        && letters * 10 >= n * 3
        && !heads_nothing(text)
        && !text.starts_with(|c: char| c.is_ascii_digit() || "+-$€£¥%<>=".contains(c))
        && !text.ends_with(['-', ',', ';'])
        && !(text.contains(STOPS) || pauses(text))
        && !goes_on(text)
        && !text.contains("....")
        && !(has_box(text) || is_labels(text))
        && !(words >= 5 && first.is_some_and(char::is_lowercase))
        && !text
            .as_bytes()
            .windows(3)
            .any(|w| w[0] == b'.' && w[1] == b' ' && w[2].is_ascii_alphabetic())
}

/// Whether a line closes a bracket that it has not opened, in the middle of its sentence: "eds. 2002),
/// see". The sign of an entry, "a)", and that of a note, "Fees1)", close none.
fn goes_on(text: &str) -> bool {
    text.split_once(')').is_some_and(|(before, after)| {
        before.contains(' ') && !before.contains('(') && after.starts_with([',', ';', ':', '.'])
    })
}

/// Whether a heading of the first view is one beside a ruled table. Tags often make a heading of the
/// caption or the source of the table there, and the text after it would stand under that.
fn heads(text: &str) -> bool {
    let text = text.trim();
    !ends_sentence(text) && !text.ends_with(['-', ',']) && crate::pdf_caption::label(text).is_none()
}

/// Whether a paragraph ends with a comma, also with a quotation mark behind it.
fn pauses(text: &str) -> bool {
    text.trim_end_matches(['*', '"', '\'', '”', '’', '»', ')', '」', '』', '）'])
        .ends_with([',', '،', '，', '、'])
}

/// Whether two texts of a line stand on each other, as where the running title of a page is painted over
/// its text. Neither of them is a title of that text.
fn overlaid(line: &Line) -> bool {
    line.pieces.windows(2).any(|w| {
        let shared = w[0].x1.min(w[1].x1) - w[0].x0.max(w[1].x0);
        shared > 0.5 * (w[0].x1 - w[0].x0).min(w[1].x1 - w[1].x0)
    })
}

/// How much larger the letters of a typewriter are set to look as large as those of another type: their
/// small letters are 0.43 of the size high, and those of Helvetica 0.52.
const TYPED: f32 = 1.2;

/// How large the letters of a line look beside text in other letters. If most of them are those of a
/// typewriter, the size that most of these have tells it: a scan gives each word a size of its own.
fn seen(line: &Line) -> f32 {
    let mut sizes: BTreeMap<i32, usize> = BTreeMap::new();
    let mut other = 0;
    // A run can have many pieces.
    let mut last = (std::ptr::null(), false);
    for b in line.pieces.iter().flat_map(|p| &p.bits) {
        let span = std::ptr::from_ref(b.span);
        if last.0 != span {
            last = (span, b.span.typewritten());
        }
        let letters = match last.1 {
            true => sizes.entry((4. * b.em).round() as i32).or_default(),
            false => &mut other,
        };
        *letters += b.text.len();
    }
    let most = sizes.iter().max_by_key(|(_, letters)| **letters);
    let typed = most.filter(|_| sizes.values().sum::<usize>() > other);
    typed.map_or(line.em, |(size, _)| *size as f32 / 4. / TYPED)
}

fn level(line: &Line, text: &str, ratio: f32) -> Option<u8> {
    let mut bits = line.pieces.iter().flat_map(|p| &p.bits);
    // What somebody wrote into a form is no title of it.
    if !title(text, ratio >= 1.4) || bits.all(|b| is_field(b.span)) || line.typed {
        return None;
    }
    if ratio >= 1.8 {
        Some(1)
    } else if ratio >= 1.4 {
        Some(2)
    } else if ratio >= 1.2 {
        Some(3)
    } else {
        (line.bold && ratio >= 1.05).then_some(4)
    }
}

/// Whether a line in the type of a title begins with the number of a section, so that it goes on
/// from no line above it.
fn section(line: &Line, body: f32) -> bool {
    let ratio = line.em / body;
    let first = line.first();
    if !(ratio >= 1.2 || line.bold) || !first.starts_with(|c: char| c.is_ascii_alphanumeric()) {
        return false;
    }
    let deep = |n| ratio >= 1.05 || n > 1;
    depth(&paragraph(std::slice::from_ref(line), None)).is_some_and(deep)
}

/// The lines of a title that are asked for the text below it.
const TITLE_LINES: usize = 4;
/// The letters of a line in capitals that is more than a short form.
const CAPITALS: usize = 8;

/// The first line of a page with its number is a running header from here up, as a part of the height.
const HANG: f32 = 0.85;

/// Whether a row has a number of up to three digits at one end and words in all other fields.
fn counts_page(row: &Row) -> bool {
    let texts: Vec<String> = row.cells.iter().map(paint::cell_text).collect();
    let number = |f: &String| f.len() <= 3 && f.parse::<u32>().is_ok();
    let words = |rest: &[String]| rest.iter().all(|f| f.contains(char::is_alphabetic));
    texts.len() > 1
        && (texts.split_first()).zip(texts.split_last()).is_some_and(
            |((first, behind), (last, before))| {
                number(first) && words(behind) || number(last) && words(before)
            },
        )
}

struct Composer<'c> {
    links: &'c Links,
    marks: Option<&'c HeadingMarks>,
    headings: HashMap<String, u8>,
    /// Whether the page has drawn tables, and the colour of most of its letters then.
    drawn: bool,
    ink: Option<[u8; 3]>,
    listed: &'c Listed,
    body: f32,
    /// The size of the letters that most of the page has, and whether they are bold.
    text: (f32, bool),
    height: f32,
    boxes: &'c [crate::pdf_sheet::Area],
    /// What the page draws, for each writing direction with a table.
    rules: HashMap<i8, Rules>,
    page: gaps::Page<'c>,
    parts: Vec<Part>,
    /// The last text with its last piece, and how many parts there were behind it.
    before: Option<(Text, String, usize)>,
    /// The parts that go on with the one before them, from the foot of another column, and whether
    /// the lines of that one are set to the width of their column.
    over: Vec<(usize, bool)>,
    /// Where the fields of the first titles stand. Two titles beside each other can be one line.
    titles: Vec<Rect>,
    /// How the texts among the parts look, with their first letters.
    looks: HashMap<usize, (Look, String)>,
    /// The lines that only their type makes headings, as the paragraphs that they are in a list or in
    /// a table, and whether they begin with a number.
    typed: Vec<(usize, String, bool)>,
    /// Headings that only their type makes ones, as the paragraphs that they are otherwise, and whether
    /// they are lines of the text.
    unknown: Vec<(usize, String, bool)>,
    /// Whether the text of the page is in the letters of a typewriter.
    typewriter: bool,
    /// Whether the tags of the page part the numbers of clauses from their texts.
    parted: bool,
    /// The letters of what the first view shows outside of its programs, if it has some.
    prose: Option<String>,
    evidence: Evidence,
}

/// Places where the text of a sentence, and of a table row, belongs together,
/// places where an item of a list begins, places where this reading begins a
/// block in small letters, the items whose signs stand in a column of their
/// own, the printed lines of the page, and how many lines of text stand beside
/// another column of text.
#[derive(Default)]
pub(super) struct Evidence {
    text: Joints,
    rows: Joints,
    /// Where the title of an entry of contents meets the number of its page.
    entries: Joints,
    /// The letters of the entries that have a gap there.
    gaps: Vec<String>,
    /// The letters of those whose number stands in front of the title.
    front: Vec<String>,
    items: Joints,
    small: Joints,
    listed: usize,
    /// How many items of lists stand behind a label, on its line.
    behind: usize,
    lines: Vec<crate::pdf_lines::Line>,
    beside: usize,
    /// The size of its text.
    body: f32,
    /// Whether the text was painted in layers, which says little about its order.
    layered: bool,
    /// Whether the page has the index of a book whose pages stand in fields of their own.
    index: bool,
    /// Whether columns that are painted by themselves went behind the names of their rows.
    paired: bool,
    /// Whether fields that cover rows of two blocks have joined them.
    covers: bool,
}

/// A piece of a printed line, and the block of the page that holds it with
/// its row and field there.
struct Placed {
    x0: f32,
    x1: f32,
    y: f32,
    em: f32,
    unit: usize,
    row: usize,
    cell: usize,
    /// Its field has several lines.
    tall: bool,
    /// It is a label of a form, and the field behind it has its value.
    label: bool,
    /// Where the field begins and ends that holds the piece, and in the head of a table the
    /// narrowest gap between two fields of its row.
    field: (f32, f32),
    gap: f32,
    /// Whether it stands beside a lower row that its field covers.
    beside: bool,
    text: String,
}

impl Placed {
    /// Whether a piece stands as far from this one's field as the fields of its row from each other.
    fn apart(&self, other: &Placed) -> bool {
        (other.x0 - self.field.1).max(self.field.0 - other.x1) >= self.gap
    }
}

// "2", "2a", "(b)", "iv.", "3.1" at the start of a line.
fn label(text: &str) -> bool {
    let t = text.trim();
    let t = t.strip_prefix(['(', '[']).unwrap_or(t);
    let t = t.strip_suffix([')', ']', '.', ':']).unwrap_or(t);
    let digits = t.bytes().take_while(u8::is_ascii_digit).count();
    let rest = &t[digits..];
    let letter = |s: &str| s.len() == 1 && s.bytes().all(|b| b.is_ascii_alphabetic());
    let section = |s: &str| {
        s.split('.')
            .skip(1)
            .all(|n| (1..=3).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit()))
            && s.starts_with('.')
            && s.len() <= 6
    };
    if digits > 0 {
        digits <= 3 && (rest.is_empty() || letter(rest) || section(rest))
    } else {
        letter(t) || (1..=5).contains(&t.len()) && t.bytes().all(|b| b"ivxIVX".contains(&b))
    }
}

/// The printed lines of the page, from the pieces of its blocks. A column
/// beside another one divides a line, and so do the fields of a table row,
/// whose gaps the other rows share, but never a label from the words behind
/// it: a form can paint its numbers apart from their lines. The fields of a
/// running header or footer stand apart.
fn printed(
    mut pieces: Vec<Placed>,
    units: &[arrange::Unit],
    height: f32,
) -> Vec<crate::pdf_lines::Line> {
    // A field alone can hold several lines, as the caption of a picture does.
    let mut ends = vec![(f32::MAX, f32::MIN); units.len()];
    for p in &pieces {
        let (low, high) = &mut ends[p.unit];
        (*low, *high) = (low.min(p.y + 0.5 * p.em), high.max(p.y));
    }
    let several = |unit: usize| units[unit].lines >= 2 || ends[unit].0 < ends[unit].1;
    pieces.sort_by(|a, b| b.y.total_cmp(&a.y));
    let mut out = Vec::new();
    let mut from = 0;
    while from < pieces.len() {
        let top = pieces[from].y;
        let n = pieces[from..]
            .iter()
            .take_while(|p| top - p.y <= 0.2 * p.em)
            .count()
            .max(1);
        let line = &mut pieces[from..from + n];
        from += n;
        line.sort_by(|a, b| a.x0.total_cmp(&b.x0));
        // The fields of a running header or footer stand apart.
        let furniture = super::margin(top, height);
        let mut out_line = crate::pdf_lines::Line::default();
        for (i, b) in line.iter().enumerate() {
            out_line.at(b.y, b.em);
            let Some(a) = i.checked_sub(1).map(|j| &line[j]) else {
                out_line.push(&b.text, false, false, b.unit);
                continue;
            };
            let em = a.em.max(b.em);
            // The piece before the label ends a block of its own.
            let starts = i == 1 || {
                let before = &line[i - 2];
                before.unit != a.unit && a.x0 - before.x1 >= em
            };
            // A word in small letters goes on with a sentence that wrapped.
            let words = (b.text.trim_start().chars().next())
                .is_some_and(|c| c.is_alphabetic() && !c.is_lowercase());
            let labelled = starts && words && label(&a.text);
            // Blocks beside each other, of which one at least has more lines.
            let (ua, ub) = (&units[a.unit], &units[b.unit]);
            let column = a.unit != b.unit
                && (several(a.unit) || several(b.unit))
                && ua.rect.x + ua.rect.width <= ub.rect.x + 0.3 * em;
            // Fields of one row of a table, a field that covers rows and one of these, or a name in the
            // head of a table and a text painted on its own beside it: the page sets them apart by the
            // same gap.
            let fields = if a.unit == b.unit {
                // The line of a label goes on in the value behind it.
                let tall = ua.lines >= 2 || a.tall && b.tall;
                let own = a.row == b.row && a.cell == b.cell;
                tall && !a.label && !own && (a.row == b.row || a.beside || b.beside)
            } else {
                ua.lines >= 2 && a.apart(b) || ub.lines >= 2 && b.apart(a)
            };
            let divided = furniture || (column || fields) && !labelled;
            out_line.push(&b.text, divided, labelled && !furniture, b.unit);
        }
        out.push(out_line);
    }
    out
}

/// The lines of the tables of a view, or its other lines, as they are displayed.
fn lines_of(view: &str, tables: bool) -> String {
    view.lines()
        .filter(|l| l.trim_start().starts_with(['|', '<']) == tables)
        .map(|l| displayed(l) + "\n")
        .collect()
}

/// Whether a view separates several places of all.
fn lost((lost, all): (usize, usize)) -> bool {
    lost >= 3 && lost * 50 >= all
}

/// What the first view of a page makes of the entries of its contents.
enum Entries {
    /// Several run on, share a line with those of another column, or are separated from the numbers
    /// of their pages.
    Torn,
    /// They are rows of a table.
    Rows,
    /// One or two are not whole.
    Few,
}

impl Evidence {
    /// How many of them a view of the page separates, if they are several.
    pub fn against(&mut self, view: &str) -> usize {
        let text = self.text.broken(&displayed(view), false);
        let rows = self.rows.broken(&lines_of(view, true), true);
        let several = [text, rows].into_iter().filter(|places| lost(*places));
        several.map(|(lost, _)| lost).max().unwrap_or(0)
    }

    /// How many entries of contents stand by themselves in this reading, if they do not all in the
    /// first view as it will be written, and what becomes of them there.
    fn listed(&mut self, first: impl FnOnce() -> String, this: &str) -> Option<(usize, Entries)> {
        if self.entries.is_empty() {
            return None;
        }
        let first = first();
        let shown = displayed(&first);
        let (mut old, mut new) = (contents::alone(&shown), contents::alone(this));
        let mut rows = 0;
        if !self.gaps.is_empty() {
            let row = |line: &&str| line.starts_with(['|', '<']);
            let whole = first.lines().filter(|l| row(l) || contents::written(l));
            let (table, lines): (Vec<_>, Vec<_>) = whole.partition(row);
            let count = |lines: Vec<&str>| {
                let keys = lines.iter().map(|line| clean_key(&displayed(line)));
                let keys: HashSet<String> = keys.collect();
                self.gaps.iter().filter(|g| keys.contains(*g)).count()
            };
            (old, rows) = (old + count(lines), count(table));
            new += self.gaps.len();
        }
        if !self.front.is_empty() {
            let lines: HashSet<String> = shown.lines().map(clean_key).collect();
            old += self.front.iter().filter(|g| lines.contains(*g)).count();
            new += self.front.len();
        }
        let lacks = new.checked_sub(old)?;
        let torn = (lacks.saturating_sub(rows), new);
        let places = self.entries.broken(&shown, true);
        let several = lost(torn) || lost(places);
        let kind = match lost((lacks, new)) {
            _ if several => Entries::Torn,
            true => Entries::Rows,
            false => Entries::Few,
        };
        // One title of two lines is worth it where nothing else changes.
        let joins = || places.0 > 0 && contents::joined(&shown, this);
        (several || lacks > 0 || joins()).then_some((new, kind))
    }

    /// Whether a view of the page runs most items of the lists on behind other words, as it does
    /// where it does not know the signs before them. The numbers of the lines at the margin of a
    /// page tear this reading instead: then the view runs on where a block begins in small letters.
    fn glued(&mut self, view: &str) -> bool {
        if self.items.is_empty() {
            return false;
        }
        let text = lines_of(view, false);
        let runs_on = |places: &mut Joints| {
            let (apart, all) = places.broken(&text, true);
            (all - apart, all)
        };
        let (items, all) = runs_on(&mut self.items);
        items >= 3 && items * 2 >= all && runs_on(&mut self.small).0 < items
    }

    /// Whether a view of the page shows fewer than half of the items of its lists with a column of
    /// signs, which the producer paints item by item.
    fn unlisted(&self, view: &str) -> bool {
        self.listed >= 3 && items_of(view) * 2 < self.listed
    }
}

/// Letters of a line that is not short, and the lines of a paragraph in a narrow column with the letters
/// that one of them has at least.
const SHORT: usize = 16;
const NARROW: (usize, usize) = (4, 8);
/// The lines that a title with the number of its page in front of it can have.
const TITLE: usize = 4;
/// Entries with a gap before their numbers that show contents on a page with tags.
const FOUND: usize = 6;

/// Whether a line and the one before it have so many letters.
fn near(lines: &[Line], at: usize, least: usize) -> bool {
    at > 0 && lines[at].chars.min(lines[at - 1].chars) >= least
}

/// Whether the lines that hold long texts side by side run over the columns of a text. There every text
/// goes on in the next line, and one in four begins with a small letter. The fields of a list begin
/// anew in each line, and belong together.
fn across(lines: &[Line]) -> bool {
    let beside = lines
        .iter()
        .map(Line::texts)
        .filter(|(texts, _)| *texts > 1);
    let (all, on) = beside.fold((0, 0), |sum, (texts, on)| (sum.0 + texts, sum.1 + on));
    all > 0 && 4 * on >= all
}

/// The letters of a text that is longer than most labels in the rows of a table.
const LABEL: usize = 24;

/// Whether two lines are rows of a table that is not known as one, and stay lines. But a word goes on
/// in the next line, and so does the text behind a label below itself.
fn in_rows(a: &Line, b: &Line) -> bool {
    let word = b
        .first()
        .trim_start_matches(|c| "\"'“”„‘’‚‹›«»(".contains(c));
    let small = word.starts_with(char::is_lowercase);
    let cut = a.last().ends_with(['-', '\u{ad}', '\u{2010}']);
    match (a.fields(), b.fields()) {
        (None, None) => false,
        (Some(x), None) => {
            let below = (b.x0 - x).abs() < 0.5 * b.em && !ends_sentence(a.last());
            !(small && (cut || below))
        }
        (None, Some(_)) => {
            // A line that is too long for a label is one of the text beside another column.
            let text = a.chars >= LABEL && !ends_sentence(a.last());
            !(small && (cut || text))
        }
        _ => true,
    }
}

/// The titles of a page.
struct Titles {
    /// Each title with the sides of the parts that stand beside it.
    beside: Vec<(Rect, Vec<(f32, f32)>)>,
    /// The fields of the lines of titles, each with the top of what stands below it. Two titles beside
    /// each other are the fields of one line, if they were painted one after the other.
    fields: Vec<(Rect, f32)>,
}

impl Titles {
    /// The most titles of a page, and parts beside each of them, that are looked at.
    const MOST: usize = 64;

    fn of(parts: &[Part], fields: &[Rect]) -> Self {
        let titles = parts.iter().filter(|part| match &part.body {
            Body::Heading(text, _) => {
                let text = text.trim_end_matches(['*', '_', '"', '”', '’', '“', '»', '«', ')']);
                !text.ends_with(['.', '…', '。'])
            }
            _ => false,
        });
        let titles = titles.take(Self::MOST).map(|title| {
            let middle = title.rect.y + 0.5 * title.rect.height;
            let level = |part: &&Part| {
                !std::ptr::eq(*part, title)
                    && (part.rect.y..part.rect.y + part.rect.height).contains(&middle)
            };
            let beside = parts.iter().filter(level).take(Self::MOST);
            let beside = beside.map(|part| (part.rect.x, part.rect.right()));
            (title.rect, beside.collect())
        });
        let fields = fields.iter().map(|title| {
            let below = parts.iter().map(|part| &part.rect).filter(|rect| {
                rect.y + 0.5 * rect.height < title.y
                    && rect.x < title.right()
                    && rect.right() > title.x
            });
            let top = below.map(|rect| rect.y + rect.height);
            (*title, top.fold(f32::MIN, f32::max))
        });
        Self {
            beside: titles.collect(),
            fields: fields.collect(),
        }
    }

    /// Whether the title of another text stands between the foot of one column and the head of the
    /// next one. It reaches over both, so the columns below it are none of those above it. The words
    /// that a page shows in large letters in the middle of its text have lines of the text beside them,
    /// or they end as a sentence does.
    fn part(&self, above: &Rect, below: &Rect) -> bool {
        self.beside.iter().any(|(title, beside)| {
            title.y > above.y
                && title.y + title.height < below.y + below.height
                && title.x < above.right() - title.height
                && title.right() > below.x + title.height
                && !(beside.iter()).any(|(x0, x1)| *x0 < below.right() && *x1 > above.x)
        })
    }

    /// Whether each of two columns stands below a title of its own, as two lists beside each other do.
    /// The two titles are level, each begins where its column does, and no other title stands between
    /// them and the text, as one does below two heads of a page.
    fn head(&self, above: &Rect, below: &Rect) -> bool {
        let begins =
            |title: &Rect, text: &Rect| title.y > text.y && (title.x - text.x).abs() < title.height;
        let own = self.fields.iter().filter(|(title, _)| {
            title.y > above.y && title.x < above.right() && title.right() > above.x
        });
        let own = own.min_by(|a, b| a.0.y.total_cmp(&b.0.y));
        own.is_some_and(|(own, _)| {
            begins(own, above)
                && self.fields.iter().any(|(right, top)| {
                    begins(right, below)
                        && *top < below.y + below.height + 0.5 * right.height
                        && own.right() < right.x
                        && (own.y - right.y).abs() < 0.3 * right.height
                })
        })
    }
}

impl Composer<'_> {
    /// Whether each field of a row is a heading of the first view, and they stand far apart: the titles of
    /// tables beside each other, painted in one line. Elsewhere such a line can be the names of columns or
    /// the marks of a chart.
    fn titles(&self, row: &Row) -> bool {
        let known = |c| self.headings.contains_key(&clean_key(&paint::cell_text(c)));
        let mut pairs = row.cells.windows(2);
        (2..=4).contains(&row.cells.len())
            && pairs.all(|pair| pair[1].x0 - pair[0].x1 > 2.5 * row.em())
            && (self.evidence.paired && row.cells.iter().all(known)
                || row
                    .cells
                    .iter()
                    .all(|cell| super::titled::numbered(&paint::cell_text(cell))))
    }

    fn text(&mut self, rows: &[Row]) {
        if rows.is_empty() {
            return;
        }
        if let [row] = rows
            && self.titles(row)
        {
            for cell in &row.cells {
                let cells = vec![cell.clone()];
                self.text(&[Row { cells }]);
            }
            return;
        }
        // The lines of captions side by side belong together, however short they are.
        let captions = |r: &&Row| r.cells.len() > 2 && r.cells.iter().all(|c| c.lines.len() > 1);
        for cell in rows.iter().filter(captions).flat_map(|r| &r.cells) {
            for (i, line) in cell.lines.iter().enumerate() {
                self.evidence.text.piece(line, i > 0);
            }
        }
        let mut lines = lines(rows);
        for line in &mut lines {
            line.look_up(self.listed);
        }
        let item = |line: &&Line| {
            let behind = |x: f32| line.pieces.iter().filter(move |p| p.x0 >= x);
            let text = |x: f32| behind(x).map(|p| p.text()).collect::<Vec<_>>().join(" ");
            let value = line.value().filter(|(_, wide)| *wide);
            value.is_some_and(|(x, _)| begins_with_sign(&text(x)))
        };
        self.evidence.behind += lines.iter().filter(item).count();
        let text = Text::of(lines.iter().map(Line::runs));
        let turns = text.turns();
        let first = self.parts.len();
        let before = self.before.take().filter(|(.., parts)| *parts == first);
        if let Some((before, last, _)) = before
            && before.runs_over(&text)
        {
            self.over.push((first, before.runs()));
            self.evidence
                .text
                .between(&last, &lines[0].pieces[0].text());
        }
        let mut drops: Vec<f32> = lines
            .windows(2)
            .filter(|w| (w[0].em - w[1].em).abs() < 0.1 * w[0].em)
            .map(|w| w[0].y - w[1].y)
            .filter(|d| *d > 0.)
            .collect();
        drops.sort_by(f32::total_cmp);
        let all = ends(&lines);
        let columns = across(&lines);
        let mut at = 0;
        let mut close = false;
        // Where the lines end that are typed like a program and are none.
        let mut typed = 0;
        while at < lines.len() {
            let code = match at < typed {
                true => 0,
                false => lines[at..]
                    .iter()
                    .take_while(|line| self.code(line))
                    .count(),
            };
            if code > 0 && !coded(&lines[at..at + code]) {
                typed = at + code;
                lines[at..typed]
                    .iter_mut()
                    .for_each(|line| line.typed = true);
            } else if code > 0 {
                for i in at..at + code {
                    self.joints(&lines, i, false, columns);
                }
                self.program(&lines[at..at + code]);
                (at, close) = (at + code, false);
                continue;
            }
            let em = lines[at].em;
            let pitch = drops
                .get(drops.len() / 3)
                .copied()
                .unwrap_or(1.3 * em)
                .clamp(em, 2. * em);
            let item = lines[at].bullet() || marker(lines[at].first());
            let item = item.then_some(&lines[at]);
            let mut closed = vec![close];
            close = false;
            let mut end = at + 1;
            while end < lines.len() {
                let (a, b) = (&lines[end - 1], &lines[end]);
                // No line goes on behind a box to tick, whatever the lines around it say.
                let begins = section(b, self.body)
                    || ends_in_box(a.last())
                    || begins_item(a, b, &lines[at], item);
                // Few leaders do not show an entry, but its number and that of the next one do. A colon
                // stands before a list, and the name of the contents above its first entry.
                let apart = || {
                    let closed = a.last().ends_with([':', '：']) || !contents::open(&a.pieces);
                    begins && closed || gaps::name(&paragraph(std::slice::from_ref(a), None))
                };
                let entry = contents::goes_on(&lines, end) && !apart();
                if !entry && begins {
                    break;
                }
                let cut = cut(a, b) && !labelled(a, b);
                let (left, right) = margins(&lines, end, all);
                // Lists of short entries have no right margin to wrap at. A title in large type wraps in
                // a narrow column too, and so does one in letters a little larger than the text below it.
                let wide = right - left >= 14. * em
                    || em >= 1.2 * self.body
                    || (b.first()).starts_with(|c: char| c.is_lowercase() || paint::cjk(c))
                    || a.last().ends_with('-');
                // Its next word has no room there. A line in the middle of the column has it on both sides.
                let title = || {
                    let edge = column_below(&lines[end..], self.body)
                        .map(|(x0, x1)| x1.max(right) + (a.x0 - x0.min(left)).max(0.) + em);
                    edge.is_some_and(|edge| one_type(a, b) && continues(a, b, edge, pitch, item))
                };
                close =
                    entry || cut || wide && continues(a, b, right, pitch, item) || !wide && title();
                // The next clause begins a paragraph. It is the next line to read as well: that shows a
                // view that goes from one column to the other at each of them.
                let clause = clauses(lines[at].first(), b.first());
                let goes_on = match turns[end] {
                    _ if entry || cut => true,
                    _ if clause || fields_part(a, b) => false,
                    Turn::Far | Turn::Edge | Turn::Entry | Turn::Next => false,
                    Turn::Sure => true,
                    Turn::On => !in_rows(a, b),
                    Turn::Open => close && !in_rows(a, b),
                };
                if !goes_on {
                    break;
                }
                closed.push(close || turns[end] == Turn::Sure);
                close = false;
                end += 1;
            }
            // What stands beside a short line can have been painted elsewhere. Those of a paragraph of
            // several lines fill a narrow column.
            let least = if closed.len() >= NARROW.0 {
                NARROW.1
            } else {
                SHORT
            };
            for (i, close) in closed.into_iter().enumerate() {
                let least = if i > 0 { least } else { SHORT };
                let close = close && near(&lines, at + i, least);
                self.joints(&lines, at + i, close, columns);
            }
            self.emit(&lines[at..end]);
            at = end;
        }
        let last = lines.last().and_then(|line| line.pieces.last());
        self.before = last.map(|piece| (text, piece.text(), self.parts.len()));
    }

    /// Whether a line belongs to a program: all its letters have one width, and the first view does not
    /// show it among its text.
    fn code(&self, line: &Line) -> bool {
        let Some(prose) = &self.prose else {
            return false;
        };
        let mut bits = line.pieces.iter().flat_map(|p| &p.bits);
        if !bits.all(|b| b.span.is_monospace) {
            return false;
        }
        let text: String = line.pieces.iter().map(|p| p.text()).collect();
        let key = clean_key(&text);
        let shown = match key.len() {
            0 => false,
            1..25 => prose.contains(&format!("\n{key}\n")),
            _ => prose.contains(&key),
        };
        !shown
    }

    fn program(&mut self, lines: &[Line]) {
        let bits = lines.iter().flat_map(|l| &l.pieces).flat_map(|p| &p.bits);
        if let Some(rect) = paint::bounds(bits) {
            let body = Body::Text(program(lines));
            self.parts.push(Part { rect, body });
        }
    }

    /// Notes the pieces of a line for the evidence. A line that stands `close` below another one is
    /// the next one to read, also where a paragraph begins, but not a line that runs over `columns`.
    fn joints(&mut self, lines: &[Line], at: usize, close: bool, columns: bool) {
        let alone = |line: &Line| !(columns && line.texts().0 > 1);
        let close = close && at > 0 && alone(&lines[at - 1]) && alone(&lines[at]);
        for (i, piece) in lines[at].pieces.iter().enumerate() {
            self.evidence.text.piece(piece, close && i == 0);
        }
    }

    fn emit(&mut self, lines: &[Line]) {
        for line in lines.iter().filter(|line| line.entry) {
            let title = contents::parts(&line.pieces);
            for (a, b) in title.into_iter().chain(contents::labelled(&line.pieces)) {
                self.evidence.entries.between(&a, &b);
            }
        }
        // The lines of a title belong together as well, and its label to the first of them.
        if let [first, .., last] = lines
            && last.entry
            && contents::parts(&last.pieces).is_some()
        {
            for pair in lines
                .windows(2)
                .filter(|pair| contents::open(&pair[0].pieces))
            {
                let ends = pair[0].pieces.last().zip(pair[1].pieces.first());
                if let Some((a, b)) = ends {
                    self.evidence.entries.between(&a.text(), &b.text());
                }
            }
            if let Some((label, title)) = contents::labelled(&first.pieces) {
                self.evidence.entries.between(&label, &title);
            }
        }
        let plain = paragraph(lines, None);
        if let [.., title, number] = lines
            && number.number
        {
            let text = |line: &Line| paragraph(std::slice::from_ref(line), None);
            self.evidence.entries.between(&text(title), &text(number));
            if let Some((label, title)) = contents::labelled(&lines[0].pieces) {
                self.evidence.entries.between(&label, &title);
            }
            self.evidence.gaps.push(clean_key(&plain));
        }
        let Some(rect) = paint::bounds(
            lines
                .iter()
                .flat_map(|l| &l.pieces)
                .flat_map(|p| p.bits.iter()),
        ) else {
            return;
        };
        let mut signs = plain.trim().chars();
        if let (Some(sign), None) = (signs.next(), signs.next())
            && list_sign(sign)
            && !speaks(sign)
        {
            return;
        }
        let known = self.headings.get(&clean_key(&plain)).copied();
        let (item, shown) = (lines[0].bullet(), lines[0].shown);
        let paragraph = || {
            let text = paragraph(lines, Some(self.links));
            // The sign can be as bold as its text.
            let (marks, rest) = text.split_at(text.len() - text.trim_start_matches('*').len());
            let sign = rest.chars().next().filter(|c| *c == 'o' || may_mark(*c));
            let Some(sign) = sign.filter(|_| item) else {
                return text;
            };
            let words = rest[sign.len_utf8()..].trim_start_matches(|c| c == sign && list_sign(c));
            // Without words it is no item.
            if words.trim().is_empty() {
                return text;
            }
            if shown.map_or(tick_box(sign), |shown| shown.sign) {
                return format!("- {marks}{rest}");
            }
            format!("- {marks}{}", words.trim_start())
        };
        let place = self.parts.len();
        let tagged = || {
            let runs = lines.iter().flat_map(|l| &l.pieces).flat_map(|p| &p.bits);
            (self.marks).and_then(|marks| marks.level(runs.map(|b| b.span)))
        };
        // An item of a list is no title, however large its letters are, and no entry of contents.
        let sign = plain.strip_prefix(|c| bullet(c) || dash(c) || "*·".contains(c));
        let signed = item || sign.is_some_and(|rest| rest.starts_with(char::is_whitespace));
        // What stands right below a comma in letters of that size goes on with the sentence.
        let amid = || {
            let look = place.checked_sub(1).and_then(|at| self.looks.get(&at));
            self.parts
                .last()
                .zip(look)
                .is_some_and(|(last, (look, _))| {
                    let (last, text) = (&last.rect, last.text().filter(|_| look.plain));
                    let em = lines[0].em;
                    let below = (last.y - rect.y - rect.height) / em;
                    let beside = rect.x < last.x + last.width && last.x < rect.x + rect.width;
                    text.is_some_and(pauses)
                        && (0.8..1.25).contains(&(look.size / em))
                        && beside
                        && (-0.5..1.).contains(&below)
                })
        };
        // Words without capitals tell little. Several lines of them in the letters of the text are text,
        // unless they are set around one middle. They count among the titles of their look until all
        // of these are known.
        let own = || {
            let (size, bold) = self.text;
            let alike = (0.93..1.08).contains(&(lines[0].em / size)) && lines[0].bold == bold;
            let set = |two: &[Line]| {
                let [a, b] = [&two[0], &two[1]];
                (a.x0 + a.x1 - b.x0 - b.x1).abs() < a.em && (a.x0 - b.x0).abs() > a.em
            };
            alike && lines.len() > 1 && mostly_caseless(&plain) && !lines.windows(2).all(set)
        };
        let size = if self.typewriter {
            lines[0].em
        } else {
            seen(&lines[0])
        };
        // The first view of a page with drawn tables is empty, so it knows no title that only the tags name.
        // Some programs give the tag to notes and to text, too, so its letters tell it from those as well.
        let named = || {
            let short = self.drawn && lines.len() < TITLE_LINES && !lines[0].typed;
            let ratio = lines[0].em / self.body;
            let other = || {
                let first = lines[0].pieces.first().and_then(|p| p.bits.first());
                let far = |(a, b): (u8, u8)| a.abs_diff(b) > 25;
                let own = first.map(|bit| shade(bit.span));
                (self.ink.zip(own)).is_some_and(|(ink, own)| ink.into_iter().zip(own).any(far))
            };
            let apart =
                ratio >= 1.05 || ratio >= 0.95 && (lines[0].bold && !self.text.1 || other());
            (short && apart && title(&plain, false) && heads(&plain))
                .then(tagged)
                .flatten()
        };
        let level = known
            .or_else(|| level(&lines[0], &plain, size / self.body).filter(|_| !amid()))
            .or_else(named)
            .filter(|_| !signed && !lines.iter().any(|l| l.entry) && !overlaid(&lines[0]));
        let own = known.is_none() && level.is_some() && own();
        let look = Look {
            size: lines[0].em,
            bold: lines[0].bold,
            x: lines[0].x0,
            plain: level.is_none() || own,
        };
        let start = plain.chars().take(24).collect();
        self.looks.insert(place, (look, start));
        let body = match level {
            Some(n) => {
                let fields = lines[0].pieces.iter();
                let fields = fields.filter_map(|p| paint::bounds(p.bits.iter()));
                let room = Titles::MOST.saturating_sub(self.titles.len());
                self.titles.extend(fields.take(room));
                let tagged = tagged();
                if known.is_none() {
                    let numbered = numbered_title(&plain).is_some();
                    self.typed.push((place, paragraph(), numbered));
                }
                if known.is_none() && tagged.is_none() {
                    self.unknown.push((place, paragraph(), own));
                }
                // The size of a title shows that it is one, but not what it stands under.
                Body::Heading(plain, tagged.unwrap_or(n))
            }
            None => {
                let mut text = paragraph();
                let small = text.starts_with(char::is_lowercase);
                let indent = shown.map_or(0, |shown| shown.indent).min(self.inside());
                text.insert_str(0, &" ".repeat(indent));
                if let Some(last) = self.parts.last().and_then(Part::text)
                    && (item || small)
                {
                    let places = match item {
                        true => &mut self.evidence.items,
                        false => &mut self.evidence.small,
                    };
                    places.between(last, &text);
                }
                Body::Text(no_title(&text).into_owned())
            }
        };
        self.parts.push(Part { rect, body });
    }

    /// How far an item can be indented here: up to the words of the item right before it.
    fn inside(&self) -> usize {
        let last = self.parts.last().and_then(Part::text).unwrap_or("");
        let text = last.trim_start_matches(' ');
        match text.split(' ').next() {
            Some(sign) if sign == "-" || marker(sign) => last.len() - text.len() + sign.len() + 1,
            _ => 0,
        }
    }

    /// Titles do not stand in rows of four. Texts in large type that do are the cells of a table, with
    /// their further lines.
    fn cells(&mut self) {
        let size = |at: usize| self.looks.get(&at).map_or(0., |(look, _)| look.size);
        let place = |at: usize| (self.parts[at].rect, size(at));
        let mut lines: Vec<_> = self
            .typed
            .iter()
            .map(|line| (place(line.0), line))
            .collect();
        let top = |r: &Rect| r.y + r.height;
        lines.sort_by(|a, b| top(&b.0.0).total_cmp(&top(&a.0.0)));
        let rows = lines.chunk_by(|(a, _), (b, _)| top(&a.0) - top(&b.0) < 0.25 * a.1);
        let mut cells: Vec<bool> = rows
            .flat_map(|row| std::iter::repeat_n(row.len() >= 4, row.len()))
            .collect();
        for i in 0..lines.len() {
            let (rect, size) = lines[i].0;
            let below = |k: usize| {
                let (above, same) = lines[k].0;
                cells[k]
                    && (same - size).abs() < 0.1 * size
                    && above.y - top(&rect) < 0.6 * size
                    && above.x < rect.x + rect.width
                    && rect.x < above.x + above.width
            };
            if cells[i] || (0..i).rev().take(32).any(below) {
                cells[i] = true;
                let (at, text, _) = lines[i].1;
                self.parts[*at].body = Body::Text(no_title(text).into_owned());
            }
        }
    }

    /// The items of a list in large type are no headings.
    fn lists(&mut self) {
        // A title stands above something. Lines of one look that follow each other do not.
        let look = |line: &(usize, String, bool)| self.looks.get(&line.0).map(|(look, _)| *look);
        let alike = self.typed.chunk_by(|a, b| {
            let same = look(a).zip(look(b)).is_some_and(|(a, b)| {
                (a.size - b.size).abs() < 0.1 * a.size
                    && a.bold == b.bold
                    && (a.x - b.x).abs() < 0.5 * a.size
            });
            b.0 == a.0 + 1 && !a.2 && !b.2 && same
        });
        for (at, text, _) in alike.filter(|lines| lines.len() >= 3).flatten() {
            self.parts[*at].body = Body::Text(no_title(text).into_owned());
        }
        if !self.typed.iter().any(|(_, _, numbered)| *numbered) {
            return;
        }
        let mut items = Items::default();
        for at in 0..self.parts.len() {
            match self.looks.get(&at) {
                Some((look, text)) => items.line(at, *look, text),
                None => items.end(),
            }
        }
        let numbered = self.typed.drain(..).filter(|(_, _, numbered)| *numbered);
        for (at, text, _) in numbered.filter(|(at, ..)| items.contains(*at)) {
            self.parts[at].body = Body::Text(text);
        }
    }

    /// Headings that nothing but their type makes ones, where type says nothing: on a page whose lines
    /// have a size of their own each, as in the recognised text of a scan, and in a row of four and more
    /// of one look without a text below any of them, as labels in a drawing are and the lines of a card.
    /// Lines of the text are none either.
    fn crowds(&mut self, uneven: bool) {
        const ROW: usize = 4;
        let look = |at: usize| {
            let look = self.looks.get(&at).map(|(look, _)| look)?;
            Some(((4. * look.size).round() as i32, look.bold))
        };
        let mut row = 0;
        let rows: Vec<usize> = (self.parts.iter())
            .map(|part| {
                row += usize::from(!matches!(part.body, Body::Heading(..)));
                row
            })
            .collect();
        let mut alike: HashMap<_, usize> = HashMap::new();
        for &(at, ..) in &self.unknown {
            *alike.entry((rows[at], look(at))).or_default() += 1;
        }
        let crowd = |at: usize| uneven || alike[&(rows[at], look(at))] >= ROW;
        let crowded: Vec<_> = (self.unknown.iter())
            .map(|(at, _, own)| *own || crowd(*at))
            .collect();
        for ((at, text, _), crowded) in self.unknown.drain(..).zip(crowded) {
            if crowded && matches!(self.parts[at].body, Body::Heading(..)) {
                self.parts[at].body = Body::Text(text);
            }
        }
    }

    /// Writes the number of an item outside its bold words, as the first view does.
    fn numbers(&mut self) {
        let line = |part: &Part| match &part.body {
            Body::Text(text) if !text.contains('\n') => Some(text.clone()),
            _ => None,
        };
        let texts: Vec<String> = self.parts.iter().filter_map(line).collect();
        if !texts.iter().any(|text| text.trim_start().starts_with('*')) {
            return;
        }
        let texts = unmarked(&texts.join("\n"));
        let parts = self.parts.iter_mut().filter(|part| line(part).is_some());
        for (part, text) in parts.zip(texts.split('\n')) {
            part.body = Body::Text(text.to_owned());
        }
    }

    /// Puts the halves of the paragraphs together that the edge of a column divides. The place of
    /// such a paragraph is where it begins: a box around both halves covers what stands beside them.
    fn halves(&mut self) {
        let mut over = std::mem::take(&mut self.over);
        if over.is_empty() {
            return;
        }
        let titles = Titles::of(&self.parts, &self.titles);
        over.retain(|&(at, runs)| {
            let halves = at.checked_sub(1).and_then(|last| self.parts.get(last..=at));
            !halves.is_some_and(|halves| {
                let (above, below) = (&halves[0].rect, &halves[1].rect);
                titles.part(above, below) || !runs && titles.head(above, below)
            })
        });
        let mut over = over.into_iter().map(|(at, _)| at).peekable();
        for (at, part) in std::mem::take(&mut self.parts).into_iter().enumerate() {
            let second = over.next_if(|&over| over <= at) == Some(at);
            let first = self.parts.last_mut().filter(|_| second);
            match (first.map(|first| &mut first.body), &part.body) {
                (Some(Body::Text(text)), Body::Text(more)) => go_on(text, more),
                _ => self.parts.push(part),
            }
        }
    }

    fn rules(&mut self, axis: i8) -> &Rules {
        let rules = self.rules.entry(axis);
        rules.or_insert_with(|| Rules::of(self.boxes, axis))
    }

    /// Keeps where the fields of each row belong together.
    fn fields(&mut self, rows: &[Row]) {
        // A sentence beside a sentence is no evidence: another reading can
        // take them for lines of two columns.
        let sentences = |a: &Cell, b: &Cell| {
            let end = a.lines.last().and_then(|l| l.bits.last());
            let start = b.lines[0].bits[0]
                .text
                .chars()
                .find(|c| c.is_letter_or_digit());
            end.is_some_and(|b| {
                let t = b.text.trim_end().trim_end_matches(['"', '”', '’', ')']);
                t.ends_with(['.', '!', '?', '。', '！', '？'])
            }) && start.is_some_and(char::is_uppercase)
        };
        let boxed = |c: &Cell| begins_with_box(c.lines[0].bits[0].text);
        let boxes = rows.iter().flat_map(|r| &r.cells).any(boxed);
        for r in rows {
            for (i, c) in r.cells.iter().enumerate() {
                let joined = i > 0 && !sentences(&r.cells[i - 1], c);
                for (j, l) in c.lines.iter().enumerate() {
                    if boxes && joined && j == 0 {
                        self.evidence.text.answer(l);
                    } else {
                        self.evidence.text.piece(l, joined || j > 0);
                    }
                    self.evidence.rows.piece(l, joined || j > 0);
                }
            }
        }
    }

    /// Writes some rows as a table, the first ones as its `head`, behind the text `above` them. None if
    /// they are no table, and false if they are the lines of a paragraph, which are left to the text
    /// around them.
    fn table(&mut self, above: &[Row], rows: &[Row], head: usize, axis: i8) -> Option<bool> {
        let divided = columns::divided(rows);
        let rows = divided.as_deref().unwrap_or(rows);
        let clauses = !self.parted;
        let edges = &self.rules(axis).edges;
        // Fields are plain text, as in the tables of the first view.
        let Some(grid) = columns::grid(rows, head, edges, (&[], clauses), paint::cell_text) else {
            self.evidence.listed += columns::items(rows);
            return None;
        };
        let fields = rows.iter().flat_map(|r| &r.cells).flat_map(|c| &c.lines);
        let rect = paint::bounds(fields.flat_map(|l| l.bits.iter()))?;
        let runs_on = match grid {
            columns::Grid::Text => true,
            columns::Grid::Lines => running(rows) && !columns::equation(&rows[head..]),
            columns::Grid::Table(_) => false,
        };
        if runs_on {
            self.fields(rows);
            return Some(false);
        }
        self.text(above);
        self.fields(rows);
        let fields = match grid {
            columns::Grid::Table(mut body) => {
                if let Body::Table(fields, merges) = &mut body {
                    crate::ruled::subrows::painted(rows, fields, merges);
                }
                body
            }
            // Plain text, as the fields of a table are.
            columns::Grid::Lines | columns::Grid::Text => {
                for r in rows {
                    let line = Line::new(r.cells.iter().flat_map(|c| &c.lines).collect());
                    let bits = line.pieces.iter().flat_map(|p| p.bits.iter());
                    if let Some(rect) = paint::bounds(bits) {
                        let text = paragraph(std::slice::from_ref(&line), None);
                        self.parts.push(Part {
                            rect,
                            body: Body::Text(text),
                        });
                    }
                }
                return Some(true);
            }
        };
        self.parts.push(Part { rect, body: fields });
        Some(true)
    }

    /// The rows with several fields and those between them, without a running header or footer.
    fn fielded(&self, rows: &[Row]) -> Option<Range<usize>> {
        let ends = |from: usize, to: usize| {
            let many = |r: &Row| r.cells.len() > 1;
            let rows = &rows[from..to];
            let (first, last) = (rows.iter().position(many)?, rows.iter().rposition(many)?);
            Some((from + first, from + last + 1))
        };
        let (mut from, mut to) = ends(0, rows.len())?;
        if self.margin(&rows[from..to], false) {
            (from, to) = ends(from, to - 1)?;
        }
        if self.margin(&rows[from..to], true) {
            (from, to) = ends(from + 1, to)?;
        }
        Some(from..to)
    }

    /// Writes contents whose rows look like those of a table, a line for each entry, and the rows
    /// above them. `own` are the rows with several fields. How many rows this takes, if they are
    /// contents.
    fn contents(&mut self, rows: &[Row], own: Range<usize>, axis: i8) -> Option<usize> {
        let (own, entries) = gaps::entries(rows, own, &self.page, axis == 0)?;
        if own.start > 0 {
            self.rows(&rows[..own.start], 0, axis, false);
        }
        for entry in entries {
            let mut lines: Vec<Line> = entry.title.into_iter().map(Line::new).collect();
            if let Some(number) = entry.number {
                let numbers = std::iter::once(number).chain(entry.more);
                let mut line = Line::new(numbers.collect());
                line.number = true;
                lines.push(line);
            }
            // The title of a part without a page is no heading, but the name of the contents is.
            let name = || gaps::name(&paragraph(&lines, None));
            let entry = lines.last().is_some_and(|l| l.number) || !name();
            if let Some(line) = lines.last_mut() {
                line.entry = entry;
            }
            self.emit(&lines);
        }
        Some(own.end)
    }

    // A running header or footer can join the rows of a table below or above
    // it. It stands in the margin of the page, apart from the rows, and its
    // fields do not keep to their columns. A page number is no evidence: the
    // entries of a table of contents end with one. Only the first line of a
    // page can hang lower with it.
    fn margin(&self, rows: &[Row], first: bool) -> bool {
        let (row, others) = if first {
            rows.split_first()
        } else {
            rows.split_last()
        }
        .expect("a band has rows");
        let hangs = || row.low() > HANG * self.height && counts_page(row);
        (super::margin(row.low(), self.height) || first && self.parts.is_empty() && hangs())
            && columns::apart(rows, first)
            && !columns::shares(row, others)
    }

    /// The lower end of the last part, if it stands above a row.
    fn low(&self, row: &Row, axis: i8) -> f32 {
        let last = self.parts.last().map(|p| p.rect).filter(|_| axis == 0);
        let above = last.filter(|r| {
            let cells = &row.cells;
            r.y > row.top() && r.x < cells[cells.len() - 1].x1 && r.x + r.width > cells[0].x0
        });
        above.map_or(f32::MAX, |r| r.y)
    }

    fn group(&mut self, mut g: Group) {
        let axis = g.axis;
        // Entries whose numbers stand in front of their titles.
        let ahead = |row: &Row| row.cells.len() > 1 && self.page.counts(&row.cells[0].lines[0]);
        if g.rows.iter().any(ahead) {
            let front: Vec<bool> = g.rows.iter().map(ahead).collect();
            let mut at = 0;
            for run in front.chunk_by(|a, b| a == b) {
                let rows = &g.rows[at..at + run.len()];
                match run[0] {
                    true => rows.iter().for_each(|row| self.ahead(row, axis)),
                    false => self.rows(rows, 0, axis, true),
                }
                at += run.len();
            }
            return;
        }
        let body = g.rows.split_off(g.head);
        let mut rows = columns::settle(g.rows);
        // The rows before the next table that are known to be its head.
        let known = rows.len();
        rows.extend(columns::settle(body));
        self.rows(&rows, known, axis, true);
    }

    /// Writes an entry whose number stands in front of its title.
    fn ahead(&mut self, row: &Row, axis: i8) {
        let mut lines = gaps::lines(&row.cells[1..]);
        let Some(first) = (!lines.is_empty()).then(|| lines.remove(0)) else {
            return;
        };
        // The next lines of the title have its size and stand right below it. A text has more of them.
        let (em, mut last) = (first[0].em, first[0].y);
        let below = |line: &&Vec<&Piece>| {
            let near = last - line[0].y < 1.9 * em;
            last = line[0].y;
            near && (line[0].em - em).abs() < 0.2 * em
        };
        let more = lines.iter().take_while(below).count();
        let rest = lines.split_off(if more < TITLE { more } else { 0 });
        let number = row.cells[0].lines.iter();
        let first = Line::new(number.chain(first).collect());
        let mut title: Vec<Line> = std::iter::once(first)
            .chain(lines.into_iter().map(Line::new))
            .collect();
        for line in &mut title {
            line.entry = true;
        }
        self.evidence
            .front
            .push(clean_key(&paragraph(&title, None)));
        self.emit(&title);
        let rest = rest.into_iter().map(|line| {
            let cells = line.into_iter().map(|piece| Cell::of(vec![piece.clone()]));
            Row {
                cells: cells.collect(),
            }
        });
        let rest: Vec<Row> = rest.collect();
        if !rest.is_empty() {
            self.rows(&rest, 0, axis, true);
        }
    }

    /// Writes some rows, the first ones of which are `known` to be the head of a table. `contents` tells
    /// whether to look for contents among them.
    fn rows(&mut self, rows: &[Row], mut known: usize, axis: i8, contents: bool) {
        if let Some(columns) = prose(rows) {
            for column in &columns {
                self.text(column);
            }
            return;
        }
        let mut at = 0;
        // The first of the rows that wait to be written as text. Those of a band that is no table are
        // lines of the text around it: the words of a line can stand as far apart as fields.
        let mut text = 0;
        // A title of several lines makes rows of one field, which end the rows of a table. With leaders
        // such a row is an entry by itself.
        let led = |own: &Range<usize>| {
            let counted =
                |row: &Row| (row.cells.last()).is_some_and(|c| self.page.counts(&c.lines[0]));
            let rows = &rows[own.clone()];
            rows.iter().any(columns::leader) && !rows.iter().any(counted)
        };
        let whole = self.fielded(rows).filter(|own| contents && !led(own));
        if let Some(end) = (whole.clone()).and_then(|own| self.contents(rows, own, axis)) {
            (at, known, text) = (end, 0, end);
        }
        while let Some((from, to)) = columns::band(&rows[at + known..]) {
            let first = at + known;
            let (from, to) = (first + from, first + to);
            if self.margin(&rows[from..to], true) {
                self.text(&rows[text..=from]);
                (at, known, text) = (from + 1, 0, from + 1);
                continue;
            }
            // The rows above a running footer are read again without it.
            let footer = self.margin(&rows[from..to], false);
            let band = if footer {
                columns::band(&rows[first..to - 1]).map(|(f, t)| (first + f, first + t))
            } else {
                Some((from, to))
            };
            if let Some((from, end)) = band {
                let own = Some(from..end).filter(|own| contents && whole.as_ref() != Some(own));
                let own = own.map(|own| own.start - text..own.end - text);
                if let Some(end) = own.and_then(|own| self.contents(&rows[text..], own, axis)) {
                    text += end;
                    (at, known) = (text, 0);
                    continue;
                }
                let core = grow::core(&rows[from..end]);
                let (begin, stop) = (from + core.start, from + core.end);
                // The prose around the values can part them from a table of words.
                let above = columns::band(&rows[from..begin]).map(|(f, t)| (from + f, from + t));
                let parts = several::tables(&rows[begin..stop]).into_iter();
                let parts = parts.map(|part| (begin + part.start, begin + part.end));
                for (from, end) in above.into_iter().chain(parts) {
                    let limit = match at.checked_sub(1) {
                        Some(last) => rows[last].low(),
                        None => self.low(&rows[at], axis),
                    };
                    let head = match &rows[at..from] {
                        [] => 0,
                        above if known == above.len() => known,
                        above => {
                            columns::head(above, &rows[from..end], limit, self.rules(axis), false)
                        }
                    };
                    if self.band(&rows[text..end], from - head - text, head, limit, axis) {
                        text = end;
                    }
                    (at, known) = (end, 0);
                }
                if stop < end {
                    continue;
                }
            }
            if footer && text < to {
                self.text(&rows[text..to - 1]);
                self.text(&rows[to - 1..to]);
                text = to;
            }
            (at, known) = (to, 0);
        }
        self.text(&rows[text..]);
    }

    /// Writes rows of several fields as a table, if they are one, and the `text` rows above them. The
    /// first of them are the `head` that is known. `limit` is the baseline of the text above them.
    fn band(&mut self, rows: &[Row], text: usize, head: usize, limit: f32, axis: i8) -> bool {
        // A caption goes to the text where the rows are a table only without it.
        let caption = match head {
            0 => columns::captioned(&rows[text..]),
            _ => 0,
        };
        let text = text + caption;
        let (above, body) = rows.split_at(text);
        if let Some(written) = self.table(above, body, head, axis) {
            return written;
        }
        // A row of headings has fields too, which are wider than the columns. A list has none.
        let most = if columns::marked(&body[head..], !self.parted) {
            0
        } else {
            4
        };
        for more in head + 1..body.len().min(head + most) {
            let (top, rest) = body.split_at(more);
            if columns::head(top, rest, limit, self.rules(axis), false) == more
                && self.table(above, body, more, axis) == Some(true)
            {
                return true;
            }
        }
        head > 0 && {
            let (above, body) = rows.split_at(text + head);
            self.table(above, body, 0, axis) == Some(true)
        }
    }
}

/// The characters in a line of a script without capitals that shows the right edge of its column.
pub(super) const LONG: usize = 12;

/// A letter of a script that has no capitals and is written from left to right.
fn uncased(c: char) -> bool {
    c.is_letter() && !c.is_lowercase() && !c.is_uppercase() && !right_to_left(c)
}

/// The signs that stand before the first word of a line.
const OPENING: [char; 11] = ['(', '[', '"', '“', '‘', '（', '「', '『', '《', '〈', '【'];

/// Whether the first word of the next line would not have fit behind this one before the right edge of
/// the column, a word space apart. Chinese and Japanese lines break behind any letter.
pub(super) fn wraps(a: &Piece, b: &Piece, right: f32) -> bool {
    let text = b.text();
    let next = text.trim_start();
    let begin = next.trim_start_matches(OPENING);
    let word = if begin.starts_with(paint::cjk) {
        next.chars().count() - begin.chars().count() + 1
    } else {
        next.split_whitespace()
            .next()
            .map_or(0, |word| word.chars().count())
    };
    let share = word as f32 / text.chars().count().max(1) as f32;
    a.x1 + 0.25 * a.em + share * (b.x1 - b.x0) > right
}

// A line of a paragraph runs on into the line below: the first word of the
// next line would not have fit behind it, and it ends in a hyphen, or inside
// a sentence with the next line going on in small letters. The fields of a
// table end where their text ends. A line of one word shows nothing of the
// right edge: in a column of single words the widest of them sets it, and no
// word fits behind another. A script without capitals does not tell how the
// next line begins, so that the line has to be long.
pub(super) fn runs_on(a: &Piece, b: &Piece, right: f32) -> bool {
    let (line, next) = (a.text(), b.text());
    let begin = next.trim_start().trim_start_matches(OPENING);
    if begin.starts_with(uncased) {
        let line = line.trim();
        let long = line.chars().nth(LONG - 1).is_some();
        return long && (line.ends_with('-') || !ends_sentence(line)) && wraps(a, b, right);
    }
    if line.split_whitespace().nth(1).is_none() {
        return false;
    }
    let last = a.bits.last().map_or("", |b| b.text.trim_end());
    let first = b.bits.first().map_or("", |b| b.text.trim_start());
    let first = first.chars().find(|c| c.is_letter_or_digit());
    let lower = first.is_some_and(char::is_lowercase);
    (last.ends_with('-') || !ends_sentence(last) && lower) && wraps(a, b, right)
}

/// Whether the rows are the lines of a paragraph whose words stand far apart, as in the recognised text of
/// a scan: most of them run on into the next one.
fn running(rows: &[Row]) -> bool {
    let right = rows.iter().filter_map(|r| r.cells.last()).map(|c| c.x1);
    let right = right.fold(f32::MIN, f32::max);
    let on = rows.windows(2).filter(|w| {
        let last = w[0].cells.last().and_then(|c| c.lines.last());
        let next = w[1].cells.first().and_then(|c| c.lines.first());
        last.zip(next).is_some_and(|(a, b)| reads_on(a, b, right))
    });
    rows.len() > 2 && 2 * on.count() > rows.len() - 1
}

/// Whether the text of a line that ends with `a` goes on in the line below, which begins with `b`.
fn reads_on(a: &Piece, b: &Piece, right: f32) -> bool {
    let (line, next) = (a.text(), b.text());
    let last = line.trim_end();
    let first = next.chars().find(|c| c.is_letter_or_digit());
    let lower = first.is_some_and(char::is_lowercase);
    (last.ends_with('-') || !ends_sentence(last) && lower) && wraps(a, b, right)
}

/// Columns of prose that the producer painted line by line across the page
/// make rows of fields side by side. In each column the text runs on into
/// the field below in most places, as the lines of a paragraph do, which the
/// fields of a table do not. The rows of each column, one column after the
/// other, if they are such columns.
fn prose<'a>(rows: &[Row<'a>]) -> Option<Vec<Vec<Row<'a>>>> {
    let n = rows.iter().map(|r| r.cells.len()).max()?;
    if n < 2 || rows.len() < 3 {
        return None;
    }
    let full: Vec<&Row> = rows.iter().filter(|r| r.cells.len() == n).collect();
    let spans: Vec<(f32, f32)> = (0..n)
        .map(|c| {
            let cells = full.iter().map(|r| &r.cells[c]);
            let x0 = cells.clone().map(|c| c.x0).fold(f32::MAX, f32::min);
            (x0, cells.map(|c| c.x1).fold(f32::MIN, f32::max))
        })
        .collect();
    let mut out: Vec<Vec<Row>> = vec![Vec::new(); n];
    for r in rows {
        for cell in &r.cells {
            let shared = |&(x0, x1): &(f32, f32)| cell.x1.min(x1) - cell.x0.max(x0);
            let c = (0..n).max_by(|&a, &b| shared(&spans[a]).total_cmp(&shared(&spans[b])))?;
            if shared(&spans[c]) <= 0. {
                return None;
            }
            out[c].push(Row {
                cells: vec![cell.clone()],
            });
        }
    }
    let runs = |column: &Vec<Row>| {
        let lines: Vec<&Piece> = column.iter().flat_map(|r| &r.cells[0].lines).collect();
        if lines.len() < 3 {
            return false;
        }
        let right = lines.iter().map(|p| p.x1).fold(f32::MIN, f32::max);
        let on = lines
            .windows(2)
            .filter(|w| runs_on(w[0], w[1], right))
            .count();
        if 2 * on > lines.len() - 1 {
            return true;
        }
        if lines[0].em > lines[1].em * 1.05 {
            let body_on = lines[1..]
                .windows(2)
                .filter(|w| runs_on(w[0], w[1], right))
                .count();
            return 2 * body_on > lines.len() - 2;
        }
        false
    };
    out.iter().all(runs).then_some(out)
}

fn inside(span: &TextSpan, regions: &[Rect]) -> Option<usize> {
    if regions.is_empty() {
        return None;
    }
    let at = paint::centre(span);
    regions.iter().position(|r| r.contains_point(&at))
}

/// Read the whole page, and collect the places where pieces belong together.
pub(super) fn read(spans: &[TextSpan], ctx: &Context) -> Option<(Vec<Part>, Evidence)> {
    compose(spans, ctx, &Plain::default())
}

/// Read the page, with the lines of each band in `plain` read one after the
/// other from the top, and the rest of their blocks as before.
fn compose(spans: &[TextSpan], ctx: &Context, plain: &Plain) -> Option<(Vec<Part>, Evidence)> {
    compose_as(spans, ctx, plain, false)
}

/// The same for a page that is known to have the `index` of a book.
fn compose_as<'a>(
    spans: &'a [TextSpan],
    ctx: &Context,
    plain: &Plain,
    index: bool,
) -> Option<(Vec<Part>, Evidence)> {
    let pieces = grow::leaders(paint::pieces_over(spans, ctx.blanks, plain.ordered)?);
    let mut headings = HashMap::new();
    for line in ctx.view.unwrap_or("").lines() {
        let title = line.trim_start_matches('#');
        let depth = line.len() - title.len();
        if (1..=6).contains(&depth)
            && title.starts_with(' ')
            && (ctx.regions.is_empty() || heads(title))
        {
            headings.insert(clean_key(title), depth as u8);
        }
    }
    let (uneven, looks) = (uneven(&pieces), amounts(&pieces));
    let body = body_size(&looks);
    let page = gaps::Page::new(ctx.view.unwrap_or(""), ctx.pages, ctx.boxes);
    let mut composer = Composer {
        links: ctx.links,
        marks: ctx.marks,
        headings,
        drawn: !ctx.regions.is_empty(),
        ink: (!ctx.regions.is_empty()).then(|| ink(&pieces)).flatten(),
        listed: ctx.listed,
        body,
        text: letters_of_text(&looks),
        height: ctx.height,
        boxes: ctx.boxes,
        rules: HashMap::new(),
        page: match ctx.contents {
            true => page.known(index),
            false => page.with(index),
        },
        parts: Vec::new(),
        before: None,
        over: Vec::new(),
        titles: Vec::new(),
        looks: HashMap::new(),
        typed: Vec::new(),
        unknown: Vec::new(),
        typewriter: typed_text(&pieces, body),
        parted: ctx.parted,
        prose: ctx.view.and_then(|view| beside_code(view, &pieces)),
        evidence: Evidence::default(),
    };
    let pieces = if ctx.paired {
        let free = |p: &Piece| inside(p.bits[0].span, ctx.regions).is_none();
        let pages = |texts: &[String]| gaps::numbers(texts, &composer.page);
        let (pieces, paired) = stacks::paired(pieces, free, pages);
        composer.evidence.paired = paired;
        pieces
    } else {
        pieces
    };
    let level = pieces.iter().filter(|p| p.level());
    let mut heights: Vec<f32> = level.map(|p| p.y).collect();
    heights.sort_by(f32::total_cmp);
    // Text around a ruled table can continue after it in the paint order.
    let mut placed = vec![false; ctx.regions.len()];
    let mut blocks: Vec<(Option<usize>, Vec<Piece>)> = vec![(None, Vec::new())];
    // A run can have many pieces. Its middle decides for all of them.
    let mut region = HashMap::new();
    for p in pieces {
        let span = p.bits[0].span;
        let at = *region
            .entry(std::ptr::from_ref(span))
            .or_insert_with(|| inside(span, ctx.regions));
        match at {
            Some(i) if placed[i] => (),
            Some(i) => {
                placed[i] = true;
                blocks.push((Some(i), Vec::new()));
                blocks.push((None, Vec::new()));
            }
            None => blocks.last_mut()?.1.push(p),
        }
    }
    for (i, _) in placed.iter().enumerate().filter(|(_, p)| !**p) {
        blocks.push((Some(i), Vec::new()));
    }
    regions::split(&mut blocks, ctx.regions);
    let mut units = Vec::new();
    let mut slots: Vec<(Option<usize>, Option<Group>)> = Vec::new();
    let mut lines = Vec::new();
    // The number of each block in a reading without bands, and the pieces of
    // each band.
    let mut first = 0;
    let mut bands: Vec<Vec<(Piece, usize)>> = vec![Vec::new(); plain.bands.len()];
    // A number for each row of the reading whose pieces go into a band.
    let mut taken = 0;
    let mut add = |g: Group<'a>, units: &mut Vec<arrange::Unit>, slots: &mut Vec<_>| {
        let cells = || g.rows.iter().flat_map(|r| &r.cells);
        let Some(rect) = paint::bounds(cells().flat_map(|c| &c.lines).flat_map(|l| l.bits.iter()))
        else {
            return;
        };
        let form = labels::form(&g);
        for (r, (row, beside)) in g
            .rows
            .iter()
            .zip(weave::beside(&g.rows, !plain.apart))
            .enumerate()
        {
            let gaps = row.cells.windows(2).map(|w| w[1].x0 - w[0].x1);
            let gap = gaps
                .take(if r < g.head { usize::MAX } else { 0 })
                .fold(f32::MAX, f32::min);
            for (c, cell) in row.cells.iter().enumerate() {
                // The circle before an item is written as a sign, and no letter of the line then.
                let circled = |p: &Piece| {
                    let text = || {
                        let lines = &row.cells.get(c + 1)?.lines;
                        let above = |line: &Piece| line.y - p.y >= 0.4 * p.em;
                        let line = lines.get(lines.partition_point(above))?;
                        (p.y - line.y < 0.4 * p.em).then(|| &line.bits[0])
                    };
                    p.bits.len() == 1
                        && p.bits[0].text.trim() == "o"
                        && text().is_some_and(|text| circle(&p.bits[0], text))
                };
                let label = (cell.lines.len() > 1 || form && c == 0)
                    && cell.lines.iter().all(labels::named);
                for p in (cell.lines.iter()).filter(|p| p.level() && !circled(p)) {
                    lines.push(Placed {
                        field: (cell.x0, cell.x1),
                        gap,
                        beside: beside.contains(&p.y),
                        x0: p.x0,
                        x1: p.x1,
                        y: p.y,
                        em: p.em,
                        unit: units.len(),
                        row: r,
                        cell: c,
                        tall: cell.lines.len() > 1,
                        label,
                        text: displayed(&p.text()),
                    });
                }
            }
        }
        units.push(arrange::Unit::of(&g, rect));
        slots.push((None, Some(g)));
    };
    for (region, pieces) in blocks {
        if let Some(i) = region {
            units.push(arrange::Unit {
                rect: ctx.regions[i],
                lines: usize::MAX,
                chars: 0,
                item: false,
                table: false,
            });
            slots.push((region, None));
            first += 1;
            continue;
        }
        let mut ordinary = |pieces| match plain.ordered {
            true => gaps::beside(from_right::titled(paint::groups(pieces)), &composer.page),
            false => scattered::groups(pieces, &mut composer.page),
        };
        let groups = stacks::timetables(&pieces, &mut ordinary).unwrap_or_else(|| ordinary(pieces));
        let groups = gaps::ahead(groups, &composer.page);
        let groups = arrange::spread(arrange::threaded(groups));
        let (groups, covers) = weave::rows(groups, !plain.apart);
        composer.evidence.covers |= covers;
        let groups = columns::headed(groups);
        // Beside a ruled table there may be nothing but the reading from the top then, which tears
        // every sentence of two lines. It is better only for the columns of a table, whose rows it keeps.
        let ruled = !ctx.regions.is_empty();
        let layered = paint::layered(&groups, !plain.apart);
        if layered && !ruled || columns::stacked(&groups, ruled) {
            return None;
        }
        composer.evidence.layered |= layered;
        let groups = heads::topped(groups, ctx.boxes);
        for g in labels::beside(arrange::filled(groups, &heights)) {
            let cells = || g.rows.iter().flat_map(|r| &r.cells);
            if paint::bounds(cells().flat_map(|c| &c.lines).flat_map(|l| l.bits.iter())).is_none() {
                continue;
            }
            let band = plain.region.get(&first).filter(|_| g.axis == 0);
            first += 1;
            let Some(&b) = band else {
                add(g, &mut units, &mut slots);
                continue;
            };
            let (low, high) = plain.bands[b];
            let (mut above, mut below) = (Vec::new(), Vec::new());
            for row in g.rows {
                let mut ys = row.cells.iter().flat_map(|c| &c.lines).map(|p| p.y);
                if ys.clone().all(|y| y > high) {
                    above.push(row);
                } else if ys.all(|y| y < low) {
                    below.push(row);
                } else {
                    let lines = row.cells.into_iter().flat_map(|c| c.lines);
                    bands[b].extend(lines.map(|p| (p, taken)));
                    taken += 1;
                }
            }
            for rows in [above, below].into_iter().filter(|r| !r.is_empty()) {
                add(paint::Group::of(g.axis, rows), &mut units, &mut slots);
            }
        }
    }
    let view = Index::of(&plain.first);
    for rows in bands.into_iter().flat_map(|band| in_view(band, &view)) {
        add(paint::Group::of(0, rows), &mut units, &mut slots);
    }
    composer.evidence.covers |= lines.iter().any(|p| p.beside);
    composer.evidence.lines = printed(lines, &units, ctx.height);
    composer.evidence.beside = arrange::beside(&units);
    composer.evidence.body = composer.body;
    for at in arrange::order(&units) {
        match std::mem::take(&mut slots[at]) {
            (Some(i), _) => composer.parts.push(Part {
                rect: ctx.regions[i],
                body: Body::Region(i),
            }),
            (None, Some(g)) => composer.group(g),
            _ => (),
        }
    }
    composer.cells();
    composer.lists();
    composer.crowds(uneven);
    // Where a page has contents, a few titles with numbers above them are the rest of the last page.
    if composer.page.doubt() && !composer.evidence.gaps.is_empty() {
        let contents = true;
        return compose_as(spans, &Context { contents, ..*ctx }, plain, index);
    }
    // Where one column of a page is an index, the others are as well.
    if !index && composer.page.index() == Some(false) {
        return compose_as(spans, ctx, plain, true);
    }
    composer.numbers();
    composer.halves();
    composer.evidence.index = composer.page.index().is_some();
    Some((composer.parts, composer.evidence))
}

/// Letters on each side of a piece that the first view shows, in which a
/// short piece of its baseline is looked for: a few words.
const NEAR: usize = 16;

/// The pieces of a band in the order of the first view of the page: each
/// piece where the first view has its letters, the others behind the piece
/// before them on the page. A short piece, which the first view does not show
/// by itself, stands where its letters are next to the nearest piece of its
/// baseline that it shows. Pieces that follow each other on one baseline
/// make a row when the first view prints them on one line or, where it does
/// not show one of them, when the reading put them in one row. A row that
/// does not stand below the one before starts a group of its own, as the next
/// column or a label beside another does.
fn in_view<'a>(pieces: Vec<(Piece<'a>, usize)>, first: &Index) -> Vec<Vec<Row<'a>>> {
    use crate::pdf_lines::{WINDOW, letters};
    let mut pieces = pieces;
    pieces.sort_by(|a, b| b.0.y.total_cmp(&a.0.y));
    // The pieces by their baselines from the top, each from the left.
    let (mut seq, mut rows_of, mut baselines) = (Vec::new(), Vec::new(), Vec::new());
    let mut rest = pieces.into_iter().peekable();
    while let Some(head) = rest.next() {
        let top = head.0.y;
        let mut line = vec![head];
        while let Some(p) = rest.next_if(|p| top - p.0.y <= 0.2 * p.0.em) {
            line.push(p);
        }
        line.sort_by(|a, b| a.0.x0.total_cmp(&b.0.x0));
        let from = seq.len();
        for (p, row) in line {
            seq.push(p);
            rows_of.push(row);
        }
        baselines.push(from..seq.len());
    }
    let texts: Vec<String> = seq.iter().map(|p| displayed(&p.text())).collect();
    // The line of the first view that holds each piece, and where.
    let place = |text: &String| first.place(text).map(|at| (first.row(at), at));
    let mut found: Vec<Option<(usize, usize)>> = texts.iter().map(place).collect();
    for range in baselines {
        let shown: Vec<usize> = range.clone().filter(|&i| found[i].is_some()).collect();
        let hidden: Vec<usize> = range.filter(|&i| found[i].is_none()).collect();
        for i in hidden {
            let k = shown.partition_point(|&j| j < i);
            let apart = |j: &usize| (seq[*j].x0 - seq[i].x0).abs();
            let beside = [k.checked_sub(1), Some(k)].into_iter().flatten();
            let near = beside
                .filter_map(|k| shown.get(k))
                .min_by(|a, b| apart(a).total_cmp(&apart(b)));
            let piece: Vec<char> = letters(&texts[i]).collect();
            let (Some(&j), true) = (near, piece.len() < WINDOW) else {
                continue;
            };
            let Some((line, at)) = found[j] else {
                continue;
            };
            let (start, chars) = first.line(line);
            let from = (at - start).saturating_sub(NEAR);
            let to = (at - start + letters(&texts[j]).count() + NEAR).min(chars.len());
            let hit = if piece.is_empty() {
                Some(at - start)
            } else {
                (chars[from..to].windows(piece.len()))
                    .position(|w| w == piece.as_slice())
                    .map(|p| from + p)
            };
            found[i] = hit.map(|p| (line, start + p));
        }
    }
    let mut last = None;
    let mut keys = Vec::with_capacity(seq.len());
    for (i, f) in found.iter().enumerate() {
        keys.push(match f {
            Some((_, at)) => (Some(*at), 0, i),
            None => (last, 1, i),
        });
        last = f.map(|f| f.1).or(last);
    }
    keys.sort_unstable();
    let mut slots: Vec<Option<Piece>> = seq.into_iter().map(Some).collect();
    let (mut groups, mut rows, mut line) = (Vec::new(), Vec::new(), Vec::<Piece>::new());
    let row = |line: Vec<Piece<'a>>| Row {
        cells: line.into_iter().map(|p| paint::Cell::of(vec![p])).collect(),
    };
    let mut before: Option<usize> = None;
    for (_, _, i) in keys {
        let Some(p) = slots[i].take() else {
            continue;
        };
        if let (Some(q), Some(b)) = (line.last(), before) {
            let em = q.em.max(p.em);
            let printed = match (found[b], found[i]) {
                (Some(a), Some(c)) => a.0 == c.0,
                _ => rows_of[b] == rows_of[i],
            };
            if !printed || (q.y - p.y).abs() > 0.2 * em || p.x0 < q.x0 {
                let below = p.y < q.y - 0.2 * em;
                rows.push(row(std::mem::take(&mut line)));
                if !below {
                    groups.push(std::mem::take(&mut rows));
                }
            }
        }
        line.push(p);
        before = Some(i);
    }
    if !line.is_empty() {
        rows.push(row(line));
    }
    if !rows.is_empty() {
        groups.push(rows);
    }
    groups
}

/// Bands of the page to read line by line: the blocks of each band, and the
/// lowest and highest baselines that it covers.
#[derive(Default)]
struct Plain {
    region: HashMap<usize, usize>,
    bands: Vec<(f32, f32)>,
    /// The rows of the first view of the page, whose order the bands take.
    first: Vec<String>,
    /// Whether each run holds a whole stretch of a line, in the order in which it is read.
    ordered: bool,
    /// Whether fields that cover rows of two blocks leave them apart.
    apart: bool,
}

/// The bands of the places that a reading breaks: blocks that share a broken
/// place share a band, which covers the lines of all of its places.
fn regions(breaks: &[crate::pdf_lines::Break], first: &[String]) -> Plain {
    let mut parent: HashMap<usize, usize> = HashMap::new();
    fn root(parent: &HashMap<usize, usize>, mut u: usize) -> usize {
        while let Some(&p) = parent.get(&u).filter(|&&p| p != u) {
            u = p;
        }
        u
    }
    for b in breaks {
        let (a, b) = b.blocks;
        parent.entry(a).or_insert(a);
        parent.entry(b).or_insert(b);
        let (ra, rb) = (root(&parent, a), root(&parent, b));
        if ra != rb {
            parent.insert(ra.max(rb), ra.min(rb));
        }
    }
    let mut roots: Vec<usize> = parent.keys().map(|&u| root(&parent, u)).collect();
    roots.sort_unstable();
    roots.dedup();
    let mut bands = vec![(f32::MAX, f32::MIN); roots.len()];
    for b in breaks {
        let at = roots.binary_search(&root(&parent, b.blocks.0)).ok();
        if let Some(band) = at.and_then(|i| bands.get_mut(i)) {
            *band = (band.0.min(b.low), band.1.max(b.high));
        }
    }
    let region = parent.keys().map(|&u| (u, root(&parent, u)));
    let region = region.filter_map(|(u, r)| Some((u, roots.binary_search(&r).ok()?)));
    Plain {
        region: region.collect(),
        bands,
        first: first.to_vec(),
        ordered: false,
        apart: false,
    }
}

/// A reading of a page and how it keeps the lines of the first view.
struct Reading {
    parts: Vec<Part>,
    evidence: Evidence,
    kept: crate::pdf_lines::Kept,
}

impl Reading {
    fn of(spans: &[TextSpan], ctx: &Context, plain: &Plain) -> Option<Reading> {
        let (parts, evidence) = compose(spans, ctx, plain)?;
        let kept = crate::pdf_lines::kept(&evidence.lines, &plain.first, &rows_of(&parts));
        Some(Reading {
            parts,
            evidence,
            kept,
        })
    }

    /// The reading with the blocks that break these printed lines read line by line.
    fn by_line(
        spans: &[TextSpan],
        ctx: &Context,
        plain: &Plain,
        breaks: &[crate::pdf_lines::Break],
    ) -> Option<Reading> {
        let plain = Plain {
            apart: plain.apart,
            ..regions(breaks, &plain.first)
        };
        Reading::of(spans, ctx, &plain)
    }
}

/// What is better than a view of a page.
pub(super) enum Better {
    /// The page as it was painted.
    Page(Vec<Part>),
    /// The view with each title before its text, if that changes it, and tables that the view may
    /// show as lines.
    View(Option<String>, Vec<Part>),
}

impl Better {
    /// The paragraphs, the headings and the rows of the tables of a page that is better as it was painted.
    pub fn lines(&self) -> Option<String> {
        let Self::Page(parts) = self else {
            return None;
        };
        Some(Self::written(parts))
    }

    pub fn written(parts: &[Part]) -> String {
        let row = |cells: &Vec<String>| format!("| {} |", cells.join(" | ").replace('\n', " "));
        let text = |part: &Part| match &part.body {
            Body::Text(text) | Body::Heading(text, 0) => Some(text.clone()),
            Body::Heading(text, level) => Some(format!("{} {text}", "#".repeat((*level).into()))),
            Body::Table(rows, _) => Some(rows.iter().map(row).collect::<Vec<_>>().join("\n")),
            Body::Region(_) => None,
        };
        let texts: Vec<_> = parts.iter().filter_map(text).collect();
        texts.join("\n\n")
    }

    /// Its tables.
    pub fn tables(self) -> Vec<Part> {
        let (Self::Page(mut parts) | Self::View(_, mut parts)) = self;
        parts.retain(|part| matches!(part.body, Body::Table(..)));
        parts
    }

    /// The painted page with the text that `restore` makes of its own, if that only adds spaces.
    pub fn spaced(mut self, restore: impl FnOnce(&str) -> Option<String>) -> Self {
        // Between two texts, where no letter follows another.
        const END: &str = "\n\u{1e}\n";
        let Self::Page(parts) = &mut self else {
            return self;
        };
        let mut texts: Vec<&mut String> = Vec::new();
        for part in parts {
            match &mut part.body {
                Body::Text(text) | Body::Heading(text, _) => texts.push(text),
                Body::Table(rows, _) => texts.extend(rows.iter_mut().flatten()),
                Body::Region(_) => {}
            }
        }
        let whole: Vec<&str> = texts.iter().map(|text| text.as_str()).collect();
        if let Some(new) = restore(&whole.join(END))
            && new.split(END).count() == texts.len()
        {
            for (text, new) in texts.into_iter().zip(new.split(END)) {
                new.clone_into(text);
            }
        }
        self
    }
}

/// Whether two texts begin alike. One of them can be a part of the other.
fn alike(a: &str, b: &str) -> bool {
    let length = |text: &str| text.chars().take(40).count();
    let common = a
        .chars()
        .zip(b.chars())
        .take(40)
        .take_while(|(a, b)| a == b)
        .count();
    a == b || (common >= 12 && common == length(a).min(length(b)))
}

/// A view with each title before the text that stands below it on the page. A column cut gives each line to
/// a column by its left edge. Where lines start at the margin and run across the page, a title in the middle
/// is alone in the second column, and the text stands under the title of the page before.
fn titles_first(view: &str, parts: &[Part]) -> Option<String> {
    let mut blocks: Vec<_> = view.split("\n\n").map(|b| (b, clean_key(b))).collect();
    let only = |blocks: &[(&str, String)], fits: &dyn Fn(&str) -> bool| {
        let mut at = (0..blocks.len()).filter(|&n| fits(&blocks[n].1));
        at.next().filter(|_| at.next().is_none())
    };
    let key = |part: &Part| match &part.body {
        Body::Text(t) | Body::Heading(t, _) => Some(clean_key(t)),
        Body::Table(rows, _) => Some(clean_key(&rows.concat().concat())),
        Body::Region(_) => None,
    };
    let start = |key: &str| key.chars().take(12).collect::<String>();
    let mut places: Option<HashMap<String, Rect>> = None;
    let mut moved = false;
    for (i, title) in parts.iter().enumerate() {
        let Body::Heading(text, _) = &title.body else {
            continue;
        };
        let name = clean_key(text);
        // A list of contents can have the words of the title too.
        let from = only(&blocks, &|key| key == name);
        let Some(from) = from.filter(|&n| blocks[n].0.trim_start().starts_with('#')) else {
            continue;
        };
        let (left, right) = (title.rect.x, title.rect.x + title.rect.width);
        // The text of another column can begin just below the title too. Then it stands beside the text
        // of the title. The title of a page stands clear of all of its text. A single line above or
        // beside a title, as the number of a page, tells nothing.
        let free = |rect: &Rect| {
            let shared = right.min(rect.x + rect.width) > left.max(rect.x);
            let top = rect.y + rect.height;
            rect.height < 2. * title.rect.height
                || top < title.rect.y - title.rect.height
                || shared && top < title.rect.y + title.rect.height
        };
        // Lines in the middle below the title are in its column too.
        let mut end = from + 1;
        for part in &parts[i + 1..] {
            let shared = right.min(part.rect.x + part.rect.width) - left.max(part.rect.x);
            // The text in the column beside a heading does not stand below it.
            if shared <= title.rect.height || part.rect.y >= title.rect.y {
                continue;
            }
            let Some(text) = key(part) else {
                continue;
            };
            if blocks.get(end).is_some_and(|b| alike(&b.1, &text)) {
                end += 1;
                continue;
            }
            // A few characters do not tell which text it is.
            if text.chars().take(12).count() < 12 {
                continue;
            }
            if let Some(at) = only(&blocks, &|key| alike(key, &text)).filter(|&at| at < from) {
                let places = places.get_or_insert_with(|| {
                    let named = |part: &Part| Some((start(&key(part)?), part.rect));
                    parts.iter().rev().filter_map(named).collect()
                });
                let passed = blocks[at..from].iter().filter(|b| !b.1.is_empty());
                let mut passed = passed.filter_map(|b| places.get(&start(&b.1)));
                if passed.all(free) {
                    blocks[at..end].rotate_right(end - from);
                    moved = true;
                }
            }
            break;
        }
    }
    moved.then(|| {
        let blocks: Vec<_> = blocks.into_iter().map(|b| b.0).collect();
        blocks.join("\n\n")
    })
}

/// The tables of a page that was read line by line, without a first or a last row that was cut: the rest of
/// its line stands as another text over the columns of the table.
fn uncut(parts: Vec<Part>) -> Vec<Part> {
    let all: Vec<Rect> = parts.iter().map(|part| part.rect).collect();
    let whole = |(n, part): (usize, Part)| {
        let (rect, Body::Table(mut rows, merges)) = (part.rect, part.body) else {
            return None;
        };
        let count = rows.len();
        let line = rect.height / count.max(1) as f32;
        let cut = |y: f32| {
            all.iter().enumerate().any(|(m, other)| {
                let shared = (other.y + other.height).min(y + line) - other.y.max(y);
                let over = other.x < rect.x + rect.width && other.x + other.width > rect.x;
                m != n && over && shared > 0.5 * line.min(other.height)
            })
        };
        if cut(rect.y) {
            rows.pop();
        }
        if cut(rect.y + rect.height - line) && !rows.is_empty() {
            rows.remove(0);
        }
        // A table with fields over several places is not cut.
        let kept = rows.len() == count || rows.len() > 1 && merges.is_empty();
        let body = Body::Table(rows, merges);
        kept.then_some(Part { rect, body })
    };
    parts.into_iter().enumerate().filter_map(whole).collect()
}

/// Replace a view of the page which separates what was painted together. A view that follows the tags
/// of the page, `tagged`, has the right order: only contents speak against it, where they are most of
/// the page.
pub(super) fn recover(
    spans: &[TextSpan],
    seen: (&str, &Listed, bool, bool),
    marks: &HeadingMarks,
    links: &Links,
    values: &super::pdf_numbers::Values,
    (height, sheet): (f32, Option<&crate::pdf_sheet::Sheet>),
    pages: &dyn Fn() -> usize,
) -> Option<Better> {
    let mut better = chosen(spans, seen, marks, links, values, (height, sheet), pages);
    let (view, _, tagged, _) = seen;
    if !tagged
        && links.known.is_empty()
        && sheet.is_none_or(|s| s.boxes().is_empty())
        && let Some(forms) = labels::forms(spans, view, better.as_ref())
    {
        better = Some(Better::Page(forms));
    }
    let mut better = better?;
    if let Better::Page(parts) = &mut better {
        addressed(parts, seen.0, links, height);
    }
    Some(better)
}

/// Writes links at the addresses which a page shows in its text and to which the file gives no area, as
/// its view does. "[f](x)" can be a formula, and a running line with a link would not leave the page.
fn addressed(parts: &mut [Part], view: &str, links: &Links, height: f32) {
    let (_, mut known) = super::links::apart(view);
    known.retain(|address| address.contains(':') && !links.known.contains_key(*address));
    if known.is_empty() {
        return;
    }
    let inside = |part: &&mut Part| !super::margin(part.rect.y, height);
    for part in parts.iter_mut().filter(inside) {
        if let Body::Text(text) | Body::Heading(text, _) = &mut part.body
            && !text.starts_with("```")
            && let Some(linked) = super::links::again(text, &known)
        {
            *text = linked;
        }
    }
}

/// Keep the text around a verified contents column in the hands of the
/// ordinary composer. Only exchange readings when every printed letter
/// and digit is accounted for, including repetitions.
fn beside_contents(spans: &[TextSpan], ctx: &Context) -> Option<Vec<Part>> {
    let view = ctx.view?;
    let (rest, entries) = scattered::separate(spans, ctx)?;
    let current: HashSet<_> = view.lines().map(str::trim).collect();
    if entries
        .iter()
        .all(|entry| entry.text().is_some_and(|s| current.contains(s)))
    {
        return None;
    }
    let plain = Plain {
        ordered: true,
        ..Default::default()
    };
    let mut parts = compose(&rest, ctx, &plain)?.0;
    let head = parts
        .iter()
        .position(|part| part.text().is_some_and(gaps::name))?;
    parts.splice(head + 1..head + 1, entries);
    let letters = |text: &str| {
        let mut all: Vec<_> = clean_key(&displayed(text)).chars().collect();
        all.sort_unstable();
        all
    };
    (letters(view) == letters(&text_of(&parts))).then_some(parts)
}

/// The page as it was painted or its view, whichever is better; see `recover`.
fn chosen(
    spans: &[TextSpan],
    (view, listed, tagged, by_rows): (&str, &Listed, bool, bool),
    marks: &HeadingMarks,
    links: &Links,
    values: &super::pdf_numbers::Values,
    (height, sheet): (f32, Option<&crate::pdf_sheet::Sheet>),
    pages: &dyn Fn() -> usize,
) -> Option<Better> {
    let ctx = Context {
        regions: &[],
        links,
        view: Some(view),
        listed,
        marks: Some(marks),
        height,
        blanks: sheet.map_or(&[], |s| &s.blanks),
        boxes: sheet.map_or(&[], |s| s.boxes()),
        pages,
        contents: false,
        paired: !tagged,
        parted: tagged && parts_clauses(view),
    };
    let mut paired = false;
    if !tagged
        && links.known.is_empty()
        && let Some(parts) = beside_contents(spans, &ctx)
    {
        return Some(Better::Page(parts));
    }
    let seen = (view, tagged, by_rows);
    let better = weigh(spans, &ctx, seen, values, sheet, &mut paired);
    if !tagged
        && links.known.is_empty()
        && let Some(parts) = super::outside::instructions(spans, &ctx, better.as_ref())
            .or_else(|| diagrams::read(spans, &ctx, better.as_ref()))
    {
        return Some(Better::Page(parts));
    }
    if !paired {
        return better;
    }
    // Columns went behind the names of their rows. The page has to win by it, or only its tables count.
    let ctx = Context {
        paired: false,
        ..ctx
    };
    let plain = weigh(spans, &ctx, seen, values, sheet, &mut paired);
    let tables = match better {
        Some(Better::Page(parts)) => {
            // Without it some tables can be whole, and others without their figures.
            let wins = |plain: &Vec<Part>| {
                let (own, fields) = (fields_of(&parts), fields_of(plain));
                own * 10 >= fields * 9
                    || own * 2 >= fields && nameless(&parts) + 3 <= nameless(plain)
            };
            // Where the page was no better without it, the paragraphs of the view stay whole and in order.
            let kept =
                |view: &str| !disturbs(view, &parts) && alone(&parts) <= alone_shown(view) + 3;
            let sound = match &plain {
                Some(Better::Page(plain)) => wins(plain),
                Some(Better::View(Some(view), _)) => kept(view),
                _ => kept(view),
            };
            if sound {
                return Some(Better::Page(parts));
            }
            Better::Page(parts).tables()
        }
        Some(better) => better.tables(),
        None => vec![],
    };
    match plain {
        Some(Better::View(titled, others)) => {
            let tables = tables.into_iter().chain(others);
            Some(Better::View(titled, tables.collect()))
        }
        None if !tables.is_empty() => Some(Better::View(None, tables)),
        plain => plain,
    }
}

/// A rejected reading may still recognize a title. Take only its level,
/// and only when the same complete line and the start of the paragraph
/// below it are intact in both readings, with a peer in the same type.
fn agreed_levels(view: &str, parts: &[Part]) -> Option<String> {
    if parts.len() > 512 || !view.contains("# ") {
        return None;
    }
    let known: HashSet<_> = view
        .lines()
        .filter_map(|s| Some(&s[super::depth(s)? + 1..]))
        .collect();
    let heights: Vec<_> = parts
        .iter()
        .filter_map(|p| match &p.body {
            Body::Heading(text, _) if known.contains(text.as_str()) => Some(p.rect.height),
            _ => None,
        })
        .collect();
    if heights.is_empty() {
        return None;
    }
    let mut levels = HashMap::new();
    for pair in parts.windows(2) {
        let (Body::Heading(name, level @ 1..=3), Body::Text(body)) = (&pair[0].body, &pair[1].body)
        else {
            continue;
        };
        let (a, b) = (pair[0].rect, pair[1].rect);
        let em = a.height;
        let drop = a.y - b.y - b.height;
        if known.contains(name.as_str())
            || !name.starts_with(char::is_uppercase)
            || !heads(name)
            || !title(name, true)
            || body.split_whitespace().nth(5).is_none()
            || (a.x - b.x).abs() > em
            || !(-0.25 * em..3. * em).contains(&drop)
            || !heights.iter().any(|h| (h - em).abs() < 0.1 * em)
        {
            continue;
        }
        levels.insert(name.as_str(), (*level, body));
    }
    if levels.is_empty() {
        return None;
    }
    let mut changed = false;
    let mut blocks = view.split("\n\n").peekable();
    let mut out = String::with_capacity(view.len());
    while let Some(block) = blocks.next() {
        if let Some(&(level, body)) = levels.get(block)
            && blocks.peek().is_some_and(|s| {
                s.split_whitespace()
                    .take(6)
                    .eq(body.split_whitespace().take(6))
            })
        {
            out.push_str(&"#".repeat(level.into()));
            out.push(' ');
            changed = true;
        }
        out.push_str(block);
        if blocks.peek().is_some() {
            out.push_str("\n\n");
        }
    }
    changed.then_some(out)
}

/// The first view knows the exact extent of a title. When a reading
/// with better rows changes that extent, keep the rows and recover the
/// title from its own printed area.
fn keep_titles(view: &str, parts: Vec<Part>, spans: &[TextSpan]) -> Vec<Part> {
    if parts.len() > 512 || spans.len() > 2048 || !view.contains("# ") {
        return parts;
    }
    let mut known = HashMap::new();
    let mut blocks = view.split("\n\n").peekable();
    while let Some(block) = blocks.next() {
        if let Some(level) = super::depth(block) {
            let text = &block[level + 1..];
            if text.len() <= 200 && heads(text) {
                known.insert(text, (level as u8, blocks.peek().copied()));
            }
        }
    }
    if known.is_empty() {
        return parts;
    }
    let beside = |text: &str, rect: Rect| {
        let (name, side) = text.strip_prefix("**")?.split_once("** ")?;
        let &(level, note) = known.get(name)?;
        if side != note?.trim() || side.len() > 48 {
            return None;
        }
        let printed = |word: &str| {
            spans.iter().find(|s| {
                s.rotation_degrees == 0.
                    && (s.bbox.y - rect.y).abs() < 0.3 * rect.height
                    && s.text.trim() == word
            })
        };
        let (a, b) = (printed(name)?, printed(side)?);
        if a.bbox.right() + 3. * a.font_size > b.bbox.x || b.font_size >= 0.95 * a.font_size {
            return None;
        }
        let heading = Part {
            rect: a.bbox,
            body: Body::Heading(name.to_owned(), level),
        };
        let side = Part {
            rect: b.bbox,
            body: Body::Text(side.to_owned()),
        };
        Some([heading, side])
    };
    let mut out: Vec<Part> = Vec::with_capacity(parts.len());
    for part in parts {
        if let Body::Text(text) = &part.body
            && let Some(pair) = beside(text, part.rect)
        {
            out.extend(pair);
            continue;
        }
        // A lowercase continuation in the same type can start a new
        // painted block even where the view already kept the title whole.
        if let Body::Heading(tail, _) = &part.body
            && tail.starts_with(char::is_lowercase)
            && let Some(last) = out.last_mut()
            && let Body::Heading(first, _) = &last.body
            && (last.rect.x - part.rect.x).abs() < last.rect.height
            && (last.rect.height - part.rect.height).abs() < 0.1 * last.rect.height
            && (0.8..1.8).contains(&((last.rect.y - part.rect.y) / last.rect.height))
        {
            let text = format!("{first} {tail}");
            if let Some(&(level, _)) = known.get(text.as_str()) {
                last.rect = last.rect.union(&part.rect);
                last.body = Body::Heading(text, level);
                continue;
            }
        }
        out.push(part);
    }
    out
}

/// The first view puts a title or name over each of two columns of prose. A
/// second reading can join both titles on their common baseline, then count
/// that join as a repair of a broken line. Check both title and body before
/// trusting the column boundaries of the first view.
fn joined_titles(view: &str, parts: &[Part], em: f32) -> bool {
    fn bold(text: &str) -> Option<&str> {
        let words = text.trim().strip_prefix("**")?.strip_suffix("**")?;
        (words.len() <= 240 && !words.contains("**")).then_some(words)
    }
    // A title in larger letters is already a heading in the first
    // view. The late pass can paint several at once and lose their type.
    fn heading(text: &str) -> Option<&str> {
        let title = text.trim_start_matches('#');
        let depth = text.len() - title.len();
        (1..=6).contains(&depth).then_some(())?;
        title.strip_prefix(' ').filter(|s| s.len() <= 120)
    }
    // The name of a portrait can have the same type as the prose under
    // it. The name can recur there, or the story can consist of several
    // complete sentences in its own column.
    fn portrait(name: &str, story: &str) -> bool {
        if name.len() > 120 || !ends_sentence(story.trim_end()) {
            return false;
        }
        let mut parts = name.split_whitespace();
        let first = parts.clone().next();
        let capital = |word: &str| {
            word.starts_with(char::is_uppercase) && word.chars().all(char::is_alphabetic)
        };
        let own = story.split_whitespace().next() == first
            || story.starts_with(char::is_uppercase) && crate::looks::sentence_inside(story);
        own && (2..=4).contains(&parts.clone().count()) && parts.all(capital)
    }
    let mut following: HashMap<String, HashSet<String>> = HashMap::new();
    let mut names = HashSet::new();
    let mut blocks = view.split("\n\n").peekable();
    while let Some(block) = blocks.next() {
        if let Some(words) = blocks.peek().filter(|line| line.len() >= 40) {
            let known = heading(block);
            let styled = known.or_else(|| bold(block));
            let title = styled.unwrap_or(block);
            let story = styled.is_some()
                && ends_sentence(words.trim_end())
                && crate::looks::sentence_inside(words);
            if known.is_some() || story || portrait(title, words) {
                names.insert(clean_key(title));
            } else if styled.is_none() {
                continue;
            }
            following
                .entry(clean_key(title))
                .or_default()
                .insert(clean_key(words));
        }
    }
    if following.len() < 2 {
        return false;
    }
    parts.windows(3).any(|row| {
        let [
            Body::Text(title) | Body::Heading(title, _),
            Body::Text(left),
            Body::Text(right),
        ] = [&row[0].body, &row[1].body, &row[2].body]
        else {
            return false;
        };
        let styled = bold(title);
        if title.len() > 240 || styled.is_none() && names.len() < 2 {
            return false;
        }
        let (head, a, b) = (row[0].rect, row[1].rect, row[2].rect);
        let below = |r: Rect| {
            let drop = head.y - (r.y + r.height);
            let reach = (4. * em).max(2. * r.height);
            r.height > 2. * em && (-em..reach).contains(&drop)
        };
        if !below(a)
            || !below(b)
            || (head.x - a.x).abs() > em
            || a.right() > b.x + 0.2 * em
            || b.x >= head.right()
        {
            return false;
        }
        let (left, right) = (clean_key(left), clean_key(right));
        let near = head.y - (a.y + a.height).min(b.y + b.height) < 4. * em;
        let owns = |title: &str, text: &str| {
            (styled.is_some() && near || names.contains(title))
                && following.get(title).is_some_and(|s| s.contains(text))
        };
        let name = clean_key(styled.unwrap_or(title));
        name.char_indices()
            .skip(1)
            .any(|(at, _)| owns(&name[..at], &left) && owns(&name[at..], &right))
    })
}

/// The better one of a view and the page as it was painted, and whether columns went behind the names of
/// their rows in that one.
fn weigh(
    spans: &[TextSpan],
    ctx: &Context,
    (view, tagged, by_rows): (&str, bool, bool),
    values: &super::pdf_numbers::Values,
    sheet: Option<&crate::pdf_sheet::Sheet>,
    paired: &mut bool,
) -> Option<Better> {
    let before = displayed(view);
    let mut plain = Plain {
        first: rows_of_view(&before),
        ..Plain::default()
    };
    // Blocks that break a printed line are read line by line, so that the
    // rest of the page keeps its repair. A page that follows its tags keeps its
    // lines and gets only the tables, so its blocks stay whole.
    let stays = tagged && !contents::shown(view);
    let mut read = |plain: &Plain| {
        let reading = Reading::of(spans, ctx, plain)?;
        *paired = reading.evidence.paired;
        let (covers, cut) = (reading.evidence.covers, reading.kept.broken() && !stays);
        let reading = match cut {
            true => Reading::by_line(spans, ctx, plain, &reading.kept.breaks)?,
            false => reading,
        };
        Some((reading, covers, cut))
    };
    let Some((mut reading, covers, mut cut)) = read(&plain) else {
        let tables = from_right::tables(spans, ctx);
        return (!tables.is_empty()).then_some(Better::View(None, tables));
    };
    // Where a line stays broken, blocks with fields that cover rows of the next one stay apart.
    if covers && reading.kept.broken() {
        plain.apart = true;
        if let Some(apart) = read(&plain).filter(|r| !r.0.kept.broken()) {
            (reading, _, cut) = apart;
        }
    }
    let Reading {
        parts,
        mut evidence,
        kept,
    } = reading;
    // The tables of a reading that is refused are still tables. Each of them goes only where the view
    // has its words and no others.
    let tables = |parts: Vec<Part>, titled: Option<String>| {
        Some(Better::View(titled, Better::Page(parts).tables()))
    };
    if kept.broken() {
        let levels = (!tagged).then(|| agreed_levels(view, &parts)).flatten();
        // A label in the margin can be a field of the whole table that the view has elsewhere.
        let lines = || Reading::by_line(spans, ctx, &plain, &kept.breaks);
        let pieces = stays.then(lines).flatten().map(|page| uncut(page.parts));
        let parts = parts.into_iter().chain(pieces.into_iter().flatten());
        return tables(parts.collect(), levels);
    }
    let parts = grow::add(parts, view);
    if !tagged && kept.mended > 0 && joined_titles(view, &parts, evidence.body) {
        return tables(parts, None);
    }
    let behind = evidence.behind;
    let keeps_tables = || {
        let tables = parts.iter().filter_map(|p| match &p.body {
            Body::Table(rows, _) => Some(rows),
            _ => None,
        });
        let filled = |row: &&Vec<String>| row.iter().filter(|c| !c.trim().is_empty()).count() > 1;
        tables.clone().count() >= tables_of(view)
            && tables.flatten().filter(filled).count() * 2 >= table_rows_of(view)
    };
    let whole = || {
        let text = text_of(&parts);
        keeps_tables()
            && (items_of(&text) + numbers_of(&text) + behind) * 10 >= items_of(view) * 9
            && turned::in_order(&turned::places_of(&parts))
    };
    if *paired {
        // Figures on a line of their own are no item, and items can stand in the rows now.
        let rows = rows_of(&parts).join("\n");
        let lost = worded_items(view).saturating_sub(worded_items(&rows));
        // The rows of a view that was read by rows are whole.
        let share = if by_rows { 10 } else { 9 };
        let sound = keeps_tables()
            && (lost < 2 || lost * 10 <= worded_items(view))
            && fields_of(&parts) * 10 >= fields_shown(view) * share
            && !level::tears(spans, &rows);
        if !sound {
            return tables(parts, None);
        }
    }
    let torn = kept.mended + evidence.text.absent(&before);
    let worse = !tagged && (torn > 0 || evidence.unlisted(view) || evidence.glued(view));
    let places = if tagged { 0 } else { evidence.against(view) };
    // So many entries whose numbers rise are contents without their name as well, as on a second page.
    let listed = evidence.index || evidence.gaps.len() >= FOUND;
    // Whether contents need this reading, `share` of all its parts at least.
    let mut entries = |share: usize| {
        let known = gaps::Page::new(view, ctx.pages, ctx.boxes).placed(spans);
        let first = || gaps::settle(view, &known);
        let alone = evidence.listed(first, &displayed(&text_of(&parts)));
        let needs = |entries| match entries {
            Entries::Torn => true,
            // They are found in a table as well, and the headings are worth more than that.
            Entries::Rows => {
                headings(&parts) >= view.lines().filter(|l| l.starts_with('#')).count()
            }
            // A few are worth it where the text around them stays as it is.
            Entries::Few => contents::spares(&before, &parts),
        };
        alone.is_some_and(|(alone, entries)| alone >= share && needs(entries))
    };
    if tagged {
        if !(listed || contents::shown(view)) || !entries(parts.len().div_ceil(2)) {
            return tables(parts, None);
        }
    } else if places == 0 && !(worse && whole()) && !entries(0) {
        let page = turned::Page {
            body: evidence.body,
            height: ctx.height,
            sides: &|| sheet.map_or_else(Vec::new, |s| s.columns(2.)),
        };
        let better = turned::better(&parts, &before, &page);
        let text = (better.as_ref())
            .and_then(|order| turned::reordered(view, &parts, &order.places, evidence.body));
        let text = text.filter(|text| text != view);
        // Items that count up tell the order better than any place.
        let against = better.is_some()
            && match &text {
                Some(text) => turned::tears_items(view, text),
                None => turned::tears_items(view, &text_of(&parts)),
            };
        if let Some(text) = text.filter(|_| !against) {
            let titled = titles_first(&text, &parts);
            return tables(parts, titled.or(Some(text)));
        }
        // The view cannot be brought into that order: the page as it was painted has it, if nothing else is worse.
        let painted = better.is_some_and(|order| order.painted)
            && !against
            && !turned::parts_labels(&parts, &before, evidence.body);
        if !painted || turned::shattered(&parts, &before) || !whole() {
            let titled = titles_first(view, &parts);
            return tables(parts, titled);
        }
    }
    // A column of names that is painted by itself is a paragraph here, and the rows have only values.
    let rows = view
        .lines()
        .filter(|line| line.trim_start().starts_with('|'));
    let old = names(rows.map(super::merged::cells));
    let new = names(parts.iter().flat_map(|part| match &part.body {
        Body::Table(rows, _) => rows.clone(),
        _ => vec![],
    }));
    let nameless = old.0.saturating_sub(new.0).min(new.1.saturating_sub(old.1));
    // A table that was cut where it broke a line lacks rows that the reading by rows has.
    let cut = by_rows && cut && old.0 > new.0 + torn;
    if !tagged && (cut || nameless >= 3 && nameless > places.max(torn)) {
        return tables(parts, None);
    }
    let text = text_of(&parts);
    let after = displayed(&text);
    let keeps = super::pdf_evidence::keeps_words(&before, &after)
        && keeps_values(values, &before, &text, &after)
        && keeps_numbers(&before, &after);
    match keeps {
        true if !tagged => Some(Better::Page(keep_titles(view, parts, spans))),
        true => Some(Better::Page(parts)),
        false => tables(parts, None),
    }
}

/// How many letters a row of a table has. One with a single field has none.
fn letters(row: &[String]) -> usize {
    let fields = row.iter().filter(|field| !field.trim().is_empty());
    match fields.clone().count() {
        0 | 1 => 0,
        _ => fields.map(|field| clean_key(field).len()).sum(),
    }
}

/// How many letters stand in the rows of the tables of a reading.
fn fields_of(parts: &[Part]) -> usize {
    let tables = parts.iter().filter_map(|part| match &part.body {
        Body::Table(rows, _) => Some(rows),
        _ => None,
    });
    tables.flatten().map(|row| letters(row)).sum()
}

/// Whether a reading tears paragraphs of a view, so that some letters that go on in it stand nowhere so, or
/// gives them in another order.
fn disturbs(view: &str, parts: &[Part]) -> bool {
    const RUN: usize = 24;
    const LONG: usize = 80;
    let letters = |text: &str| {
        let text = displayed(text);
        let letters = text.chars().filter(|c| c.is_alphabetic());
        letters.flat_map(char::to_lowercase).collect::<Vec<char>>()
    };
    let shown = letters(&text_of(parts));
    // Where each run of letters stands, if it stands there once.
    let mut places: HashMap<&[char], Option<usize>> = HashMap::new();
    for (at, run) in shown.windows(RUN).enumerate() {
        let place = places.entry(run).or_insert(Some(at));
        place.take_if(|first| *first != at);
    }
    let mut last = 0;
    view.lines().any(|line| {
        let text = letters(line);
        if line.starts_with(['|', '<']) || text.len() < LONG {
            return false;
        }
        let place = places.get(&text[..RUN]).copied().flatten();
        let back = place.is_some_and(|place| place < last);
        last = place.unwrap_or(last);
        // A line of figures can have become rows.
        let digits = line.chars().filter(char::is_ascii_digit).count();
        let torn = || text.windows(RUN).any(|run| !places.contains_key(run));
        back || digits * 10 <= text.len() && torn()
    })
}

/// How many lines and rows of a reading have figures without any word.
fn nameless(parts: &[Part]) -> usize {
    let count = |part: &Part| match &part.body {
        Body::Text(text) | Body::Heading(text, _) => text.lines().filter(|line| bare(line)).count(),
        Body::Table(rows, _) => rows.iter().filter(|row| bare(&row.join(" "))).count(),
        Body::Region(_) => 0,
    };
    parts.iter().map(count).sum()
}

/// Whether a line has figures and no word.
fn bare(line: &str) -> bool {
    let text = displayed(line);
    text.contains(|c: char| c.is_ascii_digit()) && !worded(&text)
}

/// How many lines outside of the tables of a reading have figures and no word.
fn alone(parts: &[Part]) -> usize {
    let lines = parts.iter().filter_map(|part| match &part.body {
        Body::Text(text) | Body::Heading(text, _) => Some(text.lines()),
        _ => None,
    });
    lines.flatten().filter(|line| bare(line)).count()
}

/// How many lines outside of the tables of a view have figures and no word.
fn alone_shown(view: &str) -> usize {
    let lines = view
        .lines()
        .filter(|line| !line.trim_start().starts_with(['|', '<']));
    lines.filter(|line| bare(line)).count()
}

/// How many letters stand in the rows of the tables of a view.
fn fields_shown(view: &str) -> usize {
    let rows = view.lines().map(str::trim_start);
    rows.map(|line| match line {
        _ if line.starts_with('|') => letters(&super::merged::cells(line)),
        _ if line.starts_with("<tr") => {
            let fields = line.split("</t").map(displayed);
            letters(&fields.collect::<Vec<_>>())
        }
        _ => 0,
    })
    .sum()
}

/// A page with ruled tables as it was painted.
pub(super) struct Ruled {
    parts: Vec<Part>,
    /// The printed lines that it breaks, if they are more than stand in columns, and the runs that it joins.
    torn: usize,
    joined: usize,
    /// Whether it was painted in layers that do not go down the page, or has a number behind the name
    /// of another row.
    doubt: bool,
    /// Whether it tears rows of names and values that the reading by place keeps.
    rows: bool,
    /// Whether columns that are painted by themselves went behind the names of their rows.
    paired: bool,
    /// The page without that, if it breaks fewer lines.
    plain: Option<Box<Ruled>>,
    text: Joints,
}

impl Ruled {
    /// The page, unless another reading of the text around its tables is better: one that separates fewer
    /// places than this one breaks lines, or any if this one is in doubt. Without another one the page
    /// would be read from the top, each run as a paragraph: that keeps the rows which both readings tear.
    pub fn unless(mut self, other: impl Fn() -> Option<String>) -> Option<Vec<Part>> {
        if self.torn == 0 && !self.doubt && !self.rows {
            return Some(self.parts);
        }
        let better = match other() {
            Some(other) => self.doubt || self.text.broken(&displayed(&other), false).0 < self.torn,
            None => self.rows || self.torn > 0 && self.torn >= self.joined,
        };
        match better {
            true => self.plain.and_then(|plain| plain.unless(other)),
            false => Some(self.parts),
        }
    }
}

/// A reading of a page with ruled tables, checked against the first view of
/// the text around them. If it breaks a printed line, the blocks there are
/// read line by line, which can run columns of text into each other: of the
/// two readings the one that tears more places is dropped. Also the lines that it breaks, if they are more
/// than stand in columns.
fn painted(spans: &[TextSpan], ctx: &Context, plain: &Plain) -> Option<(Reading, usize)> {
    let mut reading = Reading::of(spans, ctx, plain)?;
    if !reading.kept.broken() {
        return Some((reading, 0));
    }
    let torn = reading.kept.lost + reading.kept.merged;
    let by_line = |breaks: &[crate::pdf_lines::Break]| Reading::by_line(spans, ctx, plain, breaks);
    let breaks = std::mem::take(&mut reading.kept.breaks);
    if let Some(whole) = by_line(&breaks).filter(|r| !r.kept.broken()) {
        let mut parted = |other: &Reading| {
            let shown = rows_of(&other.parts).join("\n");
            reading.evidence.text.broken(&shown, false).0
        };
        let across = parted(&whole);
        // A line of a text and a row of the table beside it can stand on one height by chance. The
        // lines within a block are its own.
        let own = breaks.iter().copied();
        let own: Vec<_> = own.filter(|b| b.blocks.0 == b.blocks.1).collect();
        let some = across > 0 && !own.is_empty() && own.len() < breaks.len();
        let some = some.then(|| by_line(&own)).flatten();
        if let Some(some) = some.filter(|r| parted(r) == 0) {
            reading.parts = some.parts;
        } else if across <= torn {
            reading.parts = whole.parts;
        }
        return Some((reading, 0));
    }
    let columns = torn <= reading.evidence.beside;
    Some((reading, if columns { 0 } else { torn }))
}

/// The reading of a page with ruled tables. Where columns went behind the names of their rows, the page
/// can break more lines by that.
pub(super) fn ruled(spans: &[TextSpan], ctx: &Context, first: &[String]) -> Option<Ruled> {
    let first: Vec<String> = first.iter().map(|r| displayed(r)).collect();
    let mut page = laid(spans, ctx, &first)?;
    let sound = |page: &Ruled| page.torn == 0 && !page.doubt && !page.rows;
    if !page.paired || sound(&page) {
        return Some(page);
    }
    let paired = false;
    let plain = laid(spans, &Context { paired, ..*ctx }, &first);
    let better = |plain: &Ruled| {
        plain.torn < page.torn || !plain.doubt && page.doubt || !plain.rows && page.rows
    };
    match plain {
        Some(plain) if better(&plain) => Some(plain),
        plain => {
            page.plain = plain.map(Box::new);
            Some(page)
        }
    }
}

/// One reading of a page with ruled tables. Where it breaks printed lines, blocks with fields that
/// cover rows of the next one stay apart, if that breaks fewer.
fn laid(spans: &[TextSpan], ctx: &Context, first: &[String]) -> Option<Ruled> {
    let mut plain = Plain {
        first: first.to_vec(),
        ..Plain::default()
    };
    let (mut reading, mut torn) = painted(spans, ctx, &plain)?;
    if torn > 0 && reading.evidence.covers {
        plain.apart = true;
        if let Some(apart) = painted(spans, ctx, &plain).filter(|r| r.1 < torn) {
            (reading, torn) = apart;
        }
    }
    let Reading {
        mut parts,
        evidence,
        ..
    } = reading;
    if let [region] = ctx.regions
        && ctx.links.known.is_empty()
        && !spans.iter().any(|s| s.mcid.is_some())
    {
        super::outside::order_notes(&mut parts, *region);
    }
    let paired = evidence.paired;
    let joined = (first.len() + ctx.regions.len()).saturating_sub(parts.len());
    let around: Vec<TextSpan> = spans
        .iter()
        .filter(|s| {
            let at = paint::centre(s);
            !ctx.regions.iter().any(|r| r.contains_point(&at))
        })
        .cloned()
        .collect();
    let shown = rows_of(&parts).join("\n");
    let doubt = evidence.layered && !turned::in_order(&turned::places_of(&parts))
        || level::mispaired(&around, &shown);
    Some(Ruled {
        parts,
        torn,
        joined,
        doubt,
        rows: level::tears(&around, &shown),
        paired,
        plain: None,
        text: evidence.text,
    })
}

/// Whether a reading of a page keeps each place of its printed lines that a
/// first view keeps, and the order of its pieces. A page without lines to
/// compare keeps them.
pub(super) fn keeps_lines(
    spans: &[TextSpan],
    view: &str,
    reading: &str,
    (height, blanks): (f32, &[crate::pdf_sheet::Blank]),
) -> bool {
    let links = Links::default();
    let ctx = Context {
        regions: &[],
        links: &links,
        view: Some(view),
        listed: &Listed::of(view),
        marks: None,
        height,
        blanks,
        boxes: &[],
        pages: &|| 0,
        contents: false,
        paired: false,
        parted: false,
    };
    let rows = |text: &str| rows_of_view(&displayed(text));
    let (before, after) = (rows(view), rows(reading));
    let pieces: Vec<String> = paint::pieces_over(spans, blanks, false)
        .into_iter()
        .flatten()
        .map(|p| displayed(&p.text()))
        .collect();
    if crate::pdf_lines::moved(&pieces, &before, &after) > 0 {
        return false;
    }
    // Another reading knows nothing of fields that cover rows, so it has to keep the lines beside them too.
    let apart = Plain {
        apart: true,
        ..Plain::default()
    };
    let Some((_, evidence)) = compose(spans, &ctx, &apart) else {
        return true;
    };
    !crate::pdf_lines::kept(&evidence.lines, &before, &after).broken()
}

/// The rows of a first view: its lines.
fn rows_of_view(view: &str) -> Vec<String> {
    view.lines().map(str::to_owned).collect()
}

/// The rows of a reading: paragraphs, headings and the rows of its tables. A
/// field over several rows belongs to each of them.
fn rows_of(parts: &[Part]) -> Vec<String> {
    let mut out = Vec::new();
    for p in parts {
        match &p.body {
            Body::Text(t) | Body::Heading(t, _) => out.push(displayed(t)),
            Body::Table(rows, merges) => {
                let mut rows = rows.clone();
                for m in merges.iter().filter(|m| m.rowspan > 1) {
                    let (Some(row), Some(column)) = (m.row.checked_sub(1), m.column.checked_sub(1))
                    else {
                        continue;
                    };
                    let Some(text) = rows.get(row).and_then(|r| r.get(column)).cloned() else {
                        continue;
                    };
                    for r in rows.iter_mut().skip(row + 1).take(m.rowspan - 1) {
                        if let Some(field) = r.get_mut(column).filter(|f| f.trim().is_empty()) {
                            field.clone_from(&text);
                        }
                    }
                }
                out.extend(rows.iter().map(|r| displayed(&r.join(" "))));
            }
            Body::Region(_) => (),
        }
    }
    out
}

fn headings(parts: &[Part]) -> usize {
    let heading = |p: &&Part| matches!(p.body, Body::Heading(_, 1..));
    parts.iter().filter(heading).count()
}

pub(super) fn text_of(parts: &[Part]) -> String {
    let mut text = String::new();
    for p in parts {
        match &p.body {
            Body::Text(t) | Body::Heading(t, _) => text.push_str(t),
            Body::Table(rows, _) => {
                for v in rows.iter().flatten() {
                    text.push_str(v);
                    text.push(' ');
                }
            }
            Body::Region(_) => (),
        }
        text.push('\n');
    }
    text
}

/// The items of lists in a view and the headings with a number.
fn items_of(view: &str) -> usize {
    view.lines().filter(|line| begins_with_sign(line)).count()
}

/// Whether a text has a word of three letters or more.
fn worded(text: &str) -> bool {
    text.split(|c: char| !c.is_alphabetic())
        .any(|word| word.chars().nth(2).is_some())
}

/// Those of them that go on with a word and have more than the number before it, as in "1." or "2)".
fn worded_items(view: &str) -> usize {
    let item = |line: &&str| {
        let parts = line.trim_start_matches([' ', '#']).split_once(' ');
        let digits = |sign: &str| sign.trim_matches('*').bytes().all(|b| b.is_ascii_digit());
        parts.is_some_and(|(sign, text)| !digits(sign) && worded(text)) && begins_with_sign(line)
    };
    view.lines().filter(item).count()
}

/// Whether a view has more numbers of clauses alone on a line than before their texts.
fn parts_clauses(view: &str) -> bool {
    let (mut alone, mut before) = (0, 0);
    for line in view.lines() {
        let line = line.trim_matches(['#', '*', '-', ' ']);
        let (number, text) = line.split_once(' ').unwrap_or((line, ""));
        if clause(number.trim_matches('*')).is_some_and(|parts| parts.len() > 1) {
            match text.trim().is_empty() {
                true => alone += 1,
                false => before += 1,
            }
        }
    }
    alone > before
}

/// The numbers of clauses that stand alone on a line, before texts that have values beside them. One of
/// two parts can be a value itself, as "1.5" at the side of a chart.
fn numbers_of(text: &str) -> usize {
    let several = |line: &&str| clause(line.trim()).is_some_and(|parts| parts.len() > 2);
    text.lines().filter(several).count()
}

/// Whether a line begins with a sign or a number and goes on behind it.
fn begins_with_sign(line: &str) -> bool {
    let line = line.trim_start_matches([' ', '#']);
    let Some((sign, text)) = line.split_once(' ') else {
        return false;
    };
    let sign = sign.trim_matches('*');
    !text.trim().is_empty()
        && !line.starts_with(['|', '<', '`'])
        && !sign.starts_with(char::is_alphabetic)
        && (columns::enumerator(sign) || label(sign) || clause(sign).is_some())
}

/// The number of tables in a view: runs of lines that begin with a bar, and tags.
fn tables_of(view: &str) -> usize {
    let mut inside = false;
    let begins = |line: &&str| {
        let line = line.trim_start();
        let before = std::mem::replace(&mut inside, line.starts_with('|'));
        inside && !before || line.starts_with("<table")
    };
    view.lines().filter(begins).count()
}

/// How many rows of these tables begin with a name before a value, and how many have only values.
fn names(rows: impl Iterator<Item = Vec<String>>) -> (usize, usize) {
    rows.fold((0, 0), |(named, bare), row| {
        let mut fields = row.iter().filter(|field| !field.trim().is_empty());
        let first = fields.next().map_or("", String::as_str);
        let name = first.chars().filter(|c| c.is_alphabetic()).count() > 2;
        let values = fields.clone().filter(|field| grow::value(field)).count();
        let figures = first.contains(char::is_numeric)
            || fields.clone().any(|f| f.contains(char::is_numeric));
        let all = figures && values > 0 && values == fields.count() && grow::value(first);
        (
            named + usize::from(name && values > 0),
            bare + usize::from(all),
        )
    })
}

/// The number of rows in the tables of a view that have two fields or more.
fn table_rows_of(view: &str) -> usize {
    let field = |c: &&str| c.contains(|c: char| !" -:".contains(c));
    let rows = |line: &str| {
        let line = line.trim_start();
        if line.starts_with('|') {
            usize::from(line.split('|').filter(field).count() > 1)
        } else {
            line.matches("<tr").count()
        }
    };
    view.lines().map(rows).sum()
}

// A long value can be the end of an identifier, which the first view cut.
fn keeps_values(
    values: &super::pdf_numbers::Values,
    before: &str,
    text: &str,
    after: &str,
) -> bool {
    let allowed = values.missing(before);
    let lost: Vec<_> = values.absent(text).take(allowed + 33).collect();
    let known = |value: &str| {
        after
            .split(|c: char| !c.is_alphanumeric())
            .any(|t| t.ends_with(value) && t.starts_with(char::is_alphabetic))
    };
    let missing = |n: usize| n <= allowed;
    missing(lost.iter().map(|(_, n)| n).sum())
        || lost.len() <= 32 && missing(lost.iter().filter(|(v, _)| !known(v)).map(|(_, n)| n).sum())
}

/// The displayed text of a reading: no emphasis, link targets or tags, and
/// scripts on the baseline.
pub(super) fn displayed(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    // Without an end of a link in the rest, none is searched again.
    let mut links = true;
    // All other letters are taken as they are. The last two bytes begin the raised and lowered digits.
    let stop = |b: u8| matches!(b, b']' | b'<' | b'*' | 0xc2 | 0xe2);
    while let Some(at) = rest.bytes().position(stop) {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let Some(c) = rest.chars().next() else {
            break;
        };
        let tag = |r: &str| r.starts_with(|c: char| c.is_ascii_alphabetic() || "/!".contains(c));
        let skip = if links && rest.starts_with("](") {
            let end = rest.find(')');
            links = end.is_some();
            end
        } else if c == '<' && tag(&rest[1..]) {
            rest.bytes().take(200).position(|b| b == b'>')
        } else {
            None
        };
        if let Some(n) = skip {
            out.push(' ');
            rest = &rest[n + 1..];
            continue;
        }
        match c {
            '*' => (),
            '⁰' | '⁴'..='⁹' => out.push((b'0' + (c as u32 - '⁰' as u32) as u8) as char),
            '₀'..='₉' => out.push((b'0' + (c as u32 - '₀' as u32) as u8) as char),
            '¹' => out.push('1'),
            '²' => out.push('2'),
            '³' => out.push('3'),
            _ => out.push(c),
        }
        rest = &rest[c.len_utf8()..];
    }
    out.push_str(rest);
    out
}

// Every number of the first view has to survive. The view may repeat a row,
// so compare distinct numbers. Fields run together there can be apart here,
// as long as no digit is gone.
fn keeps_numbers(before: &str, after: &str) -> bool {
    let digits = |text: &str| {
        let mut count = [0usize; 10];
        for b in text.bytes().filter(u8::is_ascii_digit) {
            count[usize::from(b - b'0')] += 1;
        }
        count
    };
    let (old, new) = (digits(before), digits(after));
    if old.iter().zip(new).all(|(old, new)| new >= *old) {
        return true;
    }
    let runs = |text| {
        str::split(text, |c: char| !c.is_ascii_digit())
            .filter(|n| !n.is_empty())
            .collect::<HashSet<&str>>()
    };
    let lost: Vec<_> = runs(before).difference(&runs(after)).copied().collect();
    if lost.is_empty() {
        return true;
    }
    let joined: String = after.chars().filter(|c| c.is_alphanumeric()).collect();
    lost.len() <= 32 && lost.iter().all(|n| joined.contains(n))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::pdf_sheet::Area;
    use doctwill_pdf::layout::{FontWeight, TextChar};
    use paint::tests::run;

    #[test]
    fn the_numbers_of_clauses_can_stand_apart_from_their_texts() {
        let apart = "### 1.15\n\n### Papers\n\n- 1.15.1\n\nThe buyer keeps the papers.\n\n**1.16**";
        assert!(parts_clauses(apart));
        assert!(!parts_clauses(
            "### 1.15 Papers\n\n1.15.1 The buyer keeps the papers.\n\n1.6"
        ));
        assert!(!parts_clauses("12\n\nThe buyer pays 1.5 per cent."));
        // Those of three parts and more are no values, wherever they stand.
        assert_eq!(
            numbers_of("15.4.1\nMinimum width\n5 m\n1.5\n15.4.2 All other rules"),
            1
        );
    }

    #[test]
    fn a_reading_disturbs_a_view_if_it_tears_its_paragraphs_or_changes_their_order() {
        let first = "The harbour of the northern town was built in the years after the great flood, and \
            its walls have been repaired twice since then.";
        let second = "Grain, timber and salt were the goods of the first ships, in 1804, 1805, 1806, 1807, \
            1808, 1809, 1810, 1811, 1812, 1813, 1814, 1815, 1816 and 1817, as the books that the office of the harbour has kept since then tell.";
        let third = "Nobody knows today who drew the plan of the oldest pier, for the papers of the council \
            were lost in a fire.";
        let part = |text: &str| Part {
            rect: Rect::new(0., 0., 1., 1.),
            body: Body::Text(text.into()),
        };
        let view = [first, second, third].join("\n\n");
        let read = |texts: &[&str]| -> Vec<Part> { texts.iter().map(|text| part(text)).collect() };
        assert!(!disturbs(&view, &read(&[first, "A plan", second, third])));
        assert!(disturbs(&view, &read(&[second, first, third])));
        assert!(disturbs(&view, &read(&[first, third, second])));
        let (one, two) = first.split_at(first.find("great").unwrap());
        assert!(disturbs(&view, &read(&[one, "A plan", two, second, third])));
        // A line of figures can have become rows.
        let (one, two) = second.split_at(second.find("1810").unwrap());
        assert!(!disturbs(
            &view,
            &read(&[first, one, "7 ships", two, third])
        ));
    }

    #[test]
    fn the_blanks_of_a_typist_are_wide_but_no_columns() {
        let parted = |above: &[(f32, &str)], below: &[(f32, &str)]| {
            let spans = |words: &[(f32, &str)], y: f32| -> Vec<TextSpan> {
                let words = words.iter().enumerate();
                words
                    .map(|(i, (x, text))| run(text, *x, y, 5., i))
                    .collect()
            };
            let (above, below) = (spans(above, 712.), spans(below, 700.));
            let (above, below) = (
                paint::pieces(&above).unwrap(),
                paint::pieces(&below).unwrap(),
            );
            fields_part(
                &Line::new(above.iter().collect()),
                &Line::new(below.iter().collect()),
            )
        };
        // Each blank between two words is 0.75 of the size of the letters, and twice that behind a stop.
        let above = [
            (50., "The"),
            (72.5, "ice"),
            (95., "broke."),
            (140., "The"),
            (162.5, "miller"),
        ];
        let below = [
            (50., "went"),
            (77.5, "down"),
            (105., "to"),
            (122.5, "the"),
            (145., "gate"),
        ];
        assert!(!parted(&above, &below));
        // Two blanks behind a stop can stand one below the other by chance, also before a number.
        let stops = [
            (50., "They"),
            (77.5, "ran"),
            (100., "home."),
            (140., "13"),
            (157.5, "men"),
        ];
        assert!(!parted(&above, &stops));
        // Two columns read across have their blank at one place in both lines.
        let columns = [
            (50., "in"),
            (67.5, "the"),
            (90., "night"),
            (140., "of"),
            (157.5, "the"),
        ];
        assert!(parted(&above, &columns));
        // The blanks between the cells of a row are of one width. Those inside a cell are not known.
        let row = [
            (50., "Laser"),
            (90., "2nd week"),
            (145., "2.8 to 3.1"),
            (210., "3.5 to 4.2"),
        ];
        let next = [
            (90., "6th week"),
            (145., "2.4 to 2.9"),
            (210., "2.7 to 3.0"),
        ];
        assert!(parted(&row, &next));
        // Two entries whose dots a scan has in pieces.
        let entry = [
            (50., "Doors"),
            (80., "..."),
            (150., "."),
            (160., "....."),
            (190., "oak"),
        ];
        let next = [(50., "roof"), (80., "..."), (150., "...."), (190., "slate")];
        assert!(parted(&entry, &next));
    }

    #[test]
    fn a_band_takes_the_order_of_the_first_view() {
        let read = |spans: &[TextSpan], first: &[&str]| {
            let first: Vec<String> = first.iter().map(|r| r.to_string()).collect();
            // Each piece in a row of its own in the reading.
            let pieces = paint::pieces(spans).unwrap().into_iter().enumerate();
            let groups = in_view(pieces.map(|(i, p)| (p, i)).collect(), &Index::of(&first));
            let cells = |r: &Row| {
                r.cells
                    .iter()
                    .map(|c| c.lines[0].text())
                    .collect::<Vec<_>>()
            };
            (groups.iter())
                .map(|g| g.iter().map(cells).collect::<Vec<_>>())
                .collect::<Vec<_>>()
        };
        // Two captions side by side, whose first lines share a baseline.
        let captions = [
            run("Tableau 27 staff growth", 50., 700., 5., 0),
            run("total income résumé", 50., 690., 5., 1),
            run("share 11 result staff growth", 300., 700., 5., 2),
        ];
        let first = [
            "Tableau 27 staff growth total income résumé",
            "share 11 result staff growth",
        ];
        assert_eq!(
            read(&captions, &first),
            [
                vec![vec!["Tableau 27 staff growth"], vec!["total income résumé"]],
                vec![vec!["share 11 result staff growth"]],
            ]
        );
        // The numbers of a list, too short to be found, stay before their
        // items.
        let list = [
            run("Annual report of the board", 60., 700., 5., 0),
            run("Accounts of the year", 60., 686., 5., 1),
            run("1.", 36., 700., 5., 2),
            run("2.", 36., 686., 5., 3),
        ];
        let first = ["1. Annual report of the board", "2. Accounts of the year"];
        assert_eq!(
            read(&list, &first),
            [vec![
                vec!["1.", "Annual report of the board"],
                vec!["2.", "Accounts of the year"]
            ]]
        );
        // Labels under two pictures, which the first view shows apart, stay
        // apart.
        let labels = [
            run("left", 90., 500., 5., 0),
            run("right", 270., 500., 5., 1),
        ];
        assert_eq!(
            read(&labels, &["left", "right"]),
            [vec![vec!["left"]], vec![vec!["right"]]]
        );
        // Near miss: a first view without these words leaves the lines of
        // the page, pieces beside each other in their order.
        assert_eq!(
            read(&captions, &[]),
            [
                vec![vec!["Tableau 27 staff growth"]],
                vec![
                    vec!["share 11 result staff growth"],
                    vec!["total income résumé"]
                ]
            ]
        );
    }

    /// All bands of a page look for their pieces in one first view, so its
    /// letters are read once, and not again for each band.
    #[test]
    fn many_bands_read_the_first_view_once() {
        const ROWS: usize = 400;
        let y = |i: usize| 40. * (ROWS - i) as f32;
        let first: Vec<String> = (0..ROWS)
            .map(|i| format!("{i} entry of the register for {}", 7 * i))
            .collect();
        let spans: Vec<TextSpan> = (first.iter().enumerate())
            .map(|(i, text)| run(text, 72., y(i), 5., i))
            .collect();
        let links = Links::default();
        let ctx = Context {
            regions: &[],
            links: &links,
            view: None,
            listed: &Listed::default(),
            marks: None,
            height: 40. * ROWS as f32,
            blanks: &[],
            boxes: &[],
            pages: &|| 0,
            contents: false,
            paired: true,
            parted: false,
        };
        let read = |plain: &Plain| {
            let took = || {
                let start = std::time::Instant::now();
                let (parts, _) = compose(&spans, &ctx, plain).unwrap();
                (start.elapsed(), rows_of(&parts))
            };
            let (a, b, c) = (took(), took(), took());
            assert_eq!(a.1, first);
            a.0.min(b.0).min(c.0)
        };
        // Each line of the page in a band of its own, and no bands.
        let breaks: Vec<_> = (0..ROWS)
            .map(|i| crate::pdf_lines::Break {
                blocks: (i, i),
                low: y(i) - 5.,
                high: y(i) + 5.,
            })
            .collect();
        let bands = regions(&breaks, &first);
        assert_eq!(bands.bands.len(), ROWS);
        let (with, without) = (read(&bands), read(&Plain::default()));
        assert!(
            with < 8 * without,
            "{with:?} with bands, {without:?} without"
        );
    }

    /// Another reading of a page may bring letters that the first view
    /// lacks, but it may not take the end of a printed line away from it.
    #[test]
    fn a_reading_keeps_the_lines_that_the_first_view_keeps() {
        let rules = [
            ("Taylor rule", "R = r + 0.5 y"),
            ("Inertial rule", "R = 0.85 R + 0.15 y"),
            ("Balanced rule", "R = r + gap"),
        ];
        let mut spans = Vec::new();
        for (i, (name, formula)) in rules.iter().enumerate() {
            let y = 700. - 14. * i as f32;
            spans.push(run(name, 72., y, 5., 2 * i));
            spans.push(run(formula, 200., y, 5., 2 * i + 1));
        }
        let view = rules.map(|(n, f)| format!("{n} {f}")).join("\n");
        let lines = |reading: &str| keeps_lines(&spans, &view, reading, (792., &[]));
        assert!(lines(&view));
        // More letters on each line, the order of the page.
        let richer = rules.map(|(n, f)| format!("{n} {f} (y - y*)")).join("\n");
        assert!(lines(&richer));
        // The formulas behind all names.
        let moved = rules.map(|r| r.0).join("\n") + "\n" + &rules.map(|r| r.1).join("\n");
        assert!(!lines(&moved));
    }

    /// A field that covers rows joins the blocks beside it. Another reading of the page still has to
    /// keep the lines there.
    #[test]
    fn a_reading_keeps_the_lines_beside_a_field_that_covers_rows() {
        let groups = [
            ("The old harbour", "stays open"),
            ("Boats may land", "by day only"),
            ("No lamp burns", "at the pier"),
        ];
        let (mut spans, mut view, mut moved) = (Vec::new(), String::new(), String::new());
        for (i, (first, second)) in groups.iter().enumerate() {
            let y = 700. - 32. * i as f32;
            let (north, south) = (format!("9{i}.1"), format!("9{i}.2"));
            let painted = [
                (*first, 72., y),
                (*second, 72., y - 12.),
                ("North", 200., y),
                (&*north, 260., y),
                ("South", 200., y - 12.),
                (&*south, 260., y - 12.),
            ];
            for (text, x, y) in painted {
                spans.push(run(text, x, y, 5., spans.len()));
            }
            view += &format!("{first} North {north}\n{second} South {south}\n");
            moved += &format!("{first} {second}\nNorth {north}\nSouth {south}\n");
        }
        let lines = |reading: &str| keeps_lines(&spans, &view, reading, (792., &[]));
        assert!(lines(&view));
        assert!(!lines(&moved));
    }

    // Text can look like the start of a link or a tag again and again.
    #[test]
    fn displayed_reads_open_links_and_tags_in_linear_time() {
        let took = |unit: &str, tail: &str| {
            let text = unit.repeat(400_000) + tail;
            let start = std::time::Instant::now();
            assert!(displayed(&text).len() > text.len() / 4);
            start.elapsed().as_secs_f64()
        };
        for (unit, tail) in [("](", ""), ("<a", ""), ("<a", ">"), ("](<a ", ">")] {
            // About two seconds without optimization on a busy machine. Quadratic work would take minutes.
            let time = took(unit, tail);
            assert!(time < 30., "{unit} {tail} {time}");
        }
        assert_eq!(
            displayed("[a](b) <i>c</i> **d** 10\u{2077}"),
            "[a   c  d 107"
        );
        for (text, shown) in [
            (
                "m² ¹³ x₀₉ ⁰⁴⁹ ⁿ ₊ ‰ Âµ é 字 a] <3 (*) end",
                "m2 13 x09 049 ⁿ ₊ ‰ Âµ é 字 a] <3 () end",
            ),
            ("[a](b", "[a](b"),
            ("", ""),
        ] {
            assert_eq!(displayed(text), shown);
        }
    }

    const TABLE: [[&str; 4]; 5] = [
        ["Region", "Programme", "Budget", "Status"],
        ["North coast", "Water supply", "1,200,000", "Open"],
        ["Inland", "School meals", "830,500", "Closed"],
        ["Southern", "Road repairs", "2,045,000", "Open"],
        ["Western", "Harbour works", "975,250", "Open"],
    ];

    // Tables and lines of text on a page of 612 by 792 points.
    /// What a page is read as. A letter is 5 points wide.
    pub(in super::super) fn parts(texts: &[(&str, f32, f32)], boxes: &[Area]) -> Vec<Part> {
        let links = Links::default();
        let ctx = Context {
            regions: &[],
            links: &links,
            view: None,
            listed: &Listed::default(),
            marks: None,
            height: 792.,
            blanks: &[],
            boxes,
            pages: &|| 0,
            contents: false,
            paired: true,
            parted: false,
        };
        let spans = texts.iter().enumerate();
        let spans: Vec<_> = spans.map(|(i, (t, x, y))| run(t, *x, *y, 5., i)).collect();
        read(&spans, &ctx).unwrap().0
    }

    fn bodies(spans: &[TextSpan]) -> (Vec<Vec<Vec<String>>>, Vec<String>) {
        let links = Links::default();
        let ctx = Context {
            regions: &[],
            links: &links,
            view: None,
            listed: &Listed::default(),
            marks: None,
            height: 792.,
            blanks: &[],
            boxes: &[],
            pages: &|| 0,
            contents: false,
            paired: true,
            parted: false,
        };
        let (mut tables, mut text) = (Vec::new(), Vec::new());
        for part in read(spans, &ctx).unwrap().0 {
            match part.body {
                Body::Table(rows, _) => tables.push(rows),
                Body::Text(t) | Body::Heading(t, _) => text.push(t),
                _ => {}
            }
        }
        (tables, text)
    }

    // The rows of the table stand 22 points apart, from `top` down.
    fn table(spans: &mut Vec<TextSpan>, top: f32, first_gap: f32) {
        for (i, row) in TABLE.iter().enumerate() {
            let y = top - 22. * i as f32 - if i > 0 { first_gap - 22. } else { 0. };
            for (x, value) in [72., 200., 330., 460.].into_iter().zip(row) {
                spans.push(run(value, x, y, 4., spans.len()));
            }
        }
    }

    fn want() -> Vec<Vec<String>> {
        let row = |r: &[&str; 4]| r.iter().map(|f| f.to_string()).collect();
        TABLE.iter().map(row).collect()
    }

    #[test]
    fn a_row_that_another_text_goes_on_with_is_cut_from_its_table() {
        let row = |fields: [&str; 2]| fields.map(String::from).to_vec();
        let part = |x: f32, y: f32, width: f32, height: f32, body: Body| Part {
            rect: Rect::new(x, y, width, height),
            body,
        };
        // Three rows of ten points each.
        let table = |merges: Vec<Merge>| {
            let rows = vec![row(["Dover", "5"]), row(["Ely", "7"]), row(["Hull", "9"])];
            part(200., 100., 100., 30., Body::Table(rows, merges))
        };
        // The number of rows that are left of the table, if any, beside a text `y` points up the page.
        let left = |y: f32, merges: Vec<Merge>| {
            let text = part(50., y, 180., 10., Body::Text("4 May".into()));
            let parts = uncut(vec![text, table(merges)]);
            parts.iter().filter_map(Part::table).map(<[_]>::len).next()
        };
        assert_eq!(left(150., vec![]), Some(3));
        assert_eq!(left(120., vec![]), Some(2));
        assert_eq!(left(100., vec![]), Some(2));
        let over = Merge {
            row: 2,
            column: 1,
            rowspan: 1,
            colspan: 2,
        };
        assert_eq!(left(150., vec![over]), Some(3));
        assert_eq!(left(120., vec![over]), None);
    }

    /// The lines of a page whose first view is known, with their marks.
    fn beside(spans: &[TextSpan], view: Option<&str>) -> Vec<String> {
        let links = Links::default();
        let listed = view.map(Listed::of).unwrap_or_default();
        let ctx = Context {
            regions: &[],
            links: &links,
            view,
            listed: &listed,
            marks: None,
            height: 792.,
            blanks: &[],
            boxes: &[],
            pages: &|| 0,
            contents: false,
            paired: true,
            parted: false,
        };
        let line = |part: Part| match part.body {
            Body::Heading(text, level) => format!("{} {text}", "#".repeat(level.into())),
            Body::Text(text) => text,
            _ => String::new(),
        };
        let (parts, _) = read(spans, &ctx).unwrap();
        parts.into_iter().map(line).collect()
    }

    #[test]
    fn items_that_the_first_view_knows_begin_here_too() {
        let rows = [
            (72., "", "The board keeps these records of the past year:"),
            (90., "o", "accounts with all their receipts"),
            (108., "−", "from the shop and the workshop"),
            (108., "−", "from the hall"),
            (90., "o", "minutes of the meetings"),
            (90., "☑", "letters that need an answer"),
            (90., "☛", "photographs"),
        ];
        let mut spans = Vec::new();
        for (i, (x, sign, text)) in rows.into_iter().enumerate() {
            let y = 700. - 14. * i as f32;
            if !sign.is_empty() {
                spans.push(run(sign, x, y, 5., spans.len()));
            }
            spans.push(run(text, x + 18., y, 5., spans.len()));
        }
        let view = "The board keeps these records of the past year:

- accounts with all their receipts
  - from the shop and the workshop
  - from the hall
- minutes of the meetings
- ☑ letters that need an answer

☛ photographs";
        let lines: Vec<&str> = view.lines().filter(|line| !line.is_empty()).collect();
        assert_eq!(beside(&spans, Some(view)), lines);
        // Without that view the letter and the dash can be parts of the text, which has these lines.
        let alone = beside(&spans, None);
        let signs = [
            "o accounts with all their receipts",
            "− from the shop and the workshop",
        ];
        assert_eq!(alone[1..3], signs);
        // A box begins an item in any case, and no title however large it is.
        assert!(alone.contains(&"- ☑ letters that need an answer".to_owned()));
        let mut large = spans.clone();
        for span in large.iter_mut().skip(9).take(2) {
            (span.font_size, span.bbox.height) = (18., 18.);
        }
        let large = beside(&large, None);
        assert!(
            large.contains(&"- ☑ letters that need an answer".to_owned()),
            "{large:?}"
        );
        // A row of boxes is no item.
        spans.push(run("☐ paid ☐ sent ☐ filed", 90., 588., 5., spans.len()));
        let row = beside(&spans, None);
        assert_eq!(
            row.last().map(String::as_str),
            Some("☐ paid ☐ sent ☐ filed")
        );
        // A sign without words is no item either, and a bullet says nothing then.
        spans.push(run("☑", 90., 560., 5., spans.len()));
        spans.push(run("•", 90., 530., 5., spans.len()));
        let lone = beside(&spans, None);
        assert_eq!(lone[lone.len() - 2..], ["☐ paid ☐ sent ☐ filed", "☑"]);
        // An item stands no deeper than the words of the item before it.
        let deep = view.replace("- accounts with all their receipts\n", "");
        assert_eq!(
            beside(&spans, Some(&deep))[1],
            "o accounts with all their receipts"
        );
        assert_eq!(
            beside(&spans, Some(&deep))[2],
            "- from the shop and the workshop"
        );
    }

    #[test]
    fn a_line_does_not_grow_without_end() {
        // Each word stands a little higher or lower than the one before it.
        let words: Vec<_> = (0..=PIECES)
            .map(|i| {
                let y = 700. + 5. * (i % 2) as f32;
                vec![run("ice", 72. + 18. * i as f32, y, 5., i)]
            })
            .collect();
        let pieces: Vec<Piece> = (words.iter())
            .flat_map(|word| paint::pieces(word).unwrap())
            .collect();
        let lines = |count: usize| {
            let mut out = Vec::new();
            (pieces[..count].iter()).for_each(|piece| put(&mut out, vec![piece]));
            out.len()
        };
        assert_eq!([PIECES, PIECES + 1].map(lines), [1, 2]);
    }

    #[test]
    fn a_text_below_a_title_shows_its_column() {
        // The left edge, the width and the size of a title above a text of 9 points from 72 to 272.
        let shown = |x: f32, width: f32, size: f32| {
            let mut title = run("Universities and colleges", x, 700., width / 25., 0);
            title.font_size = size;
            let mut text = run("In the year from the autumn on", 72., 680., 200. / 30., 1);
            text.font_size = 9.;
            let (title, text) = ([title], [text]);
            let pieces = [&title, &text].map(|runs| paint::pieces(runs).unwrap());
            let [title, text] = &pieces;
            let lines = [title, text].map(|pieces| Line::new(pieces.iter().collect()));
            column_below(&lines, 9.).is_some()
        };
        assert!(shown(72., 150., 11.));
        // The names above a table are smaller than its rows, or stand beside the first one.
        assert!(!shown(72., 150., 7.));
        assert!(!shown(300., 60., 11.));
    }

    #[test]
    fn a_text_goes_on_below_itself_beside_its_label() {
        let apart = |a: &[(&str, f32)], b: &[(&str, f32)]| {
            let spans = |runs: &[(&str, f32)], y: f32| -> Vec<_> {
                (runs.iter().enumerate())
                    .map(|(i, &(text, x))| run(text, x, y, 5., i))
                    .collect()
            };
            let (a, b) = (spans(a, 700.), spans(b, 688.));
            let [a, b] = [&a, &b].map(|spans| paint::pieces(spans).unwrap());
            let [a, b] = [&a, &b].map(|pieces| Line::new(pieces.iter().collect()));
            in_rows(&a, &b)
        };
        let sum = |text| [("120 silver", 72.), (text, 240.)];
        let (cut, whole) = (sum("taken from Axel Gun-"), sum("taken from the men"));
        assert!(!apart(&cut, &[("thersberg for the farm", 240.)]));
        assert!(!apart(&cut, &[("thersberg for the farm", 72.)]));
        assert!(!apart(&whole, &[("of the harbour", 240.)]));
        assert!(!apart(&whole, &[("“harbour”", 240.)]));
        assert!(apart(&whole, &[("of the harbour", 72.)]));
        assert!(apart(&whole, &[("Of the harbour", 240.)]));
        assert!(apart(&sum("taken."), &[("of the harbour", 240.)]));
        assert!(apart(&whole, &sum("brought by the clerk")));
        // The value of an entry can stand beside its last line.
        let value = |text| [(text, 72.), ("1,250", 400.)];
        assert!(!apart(
            &[("Wages in the be-", 72.)],
            &value("ginning of the year")
        ));
        assert!(apart(
            &[("Wages in the year", 72.)],
            &value("beginning of the year")
        ));
        assert!(!apart(
            &[("Wages in the", 72.)],
            &[("beginning of the year", 72.)]
        ));
        // The number of the page stands at the end of the line below.
        assert!(!apart(
            &[("Wages can be paid as a part of the", 72.)],
            &value("harvest of the year before")
        ));
    }

    #[test]
    fn a_line_shows_whether_its_words_belong_to_one_text() {
        let line = |runs: &[(&str, f32)], what: fn(&[Line]) -> bool| {
            let spans: Vec<_> = (runs.iter().enumerate())
                .map(|(i, &(text, x))| run(text, x, 700., 5., i))
                .collect();
            let pieces = paint::pieces(&spans).unwrap();
            what(&[Line::new(pieces.iter().collect())])
        };
        let fields = |lines: &[Line]| lines[0].fields().is_some();
        let columns = [
            ("the miller had heard the ice", 72.),
            ("and nobody was hurt that", 240.),
        ];
        let wide = [
            ("the miller had", 72.),
            ("heard the ice", 162.),
            ("in the night", 247.),
        ];
        let owner = [("Owner", 72.), ("the brothers of the miller", 240.)];
        let item = [("(a)", 72.), ("the brothers of the miller", 140.)];
        assert!(line(&columns, across));
        let three = [columns[0], columns[1], ("break in the night. The", 388.)];
        assert!(line(&three, across));
        assert!(!line(&wide, across));
        assert!(!line(&owner, across));
        // Two fields that begin anew belong to one line of a list.
        let list = [
            ("The Miller - Upper Bank", 72.),
            ("The Brothers - Low Bank", 240.),
        ];
        assert!(!line(&list, across));
        // One space that is wider than the others parts two fields.
        assert!(line(&owner, fields));
        assert!(!line(&item, fields));
        let even = [("in", 72.), ("the", 122.), ("night", 177.)];
        assert!(!line(&even, fields));
    }

    #[test]
    fn a_word_painted_in_two_runs_stays_whole_whatever_is_painted_between() {
        // The name of the journal is painted in two runs that touch, as a form
        // read on an earlier page gives them, with the title of the page
        // painted between them.
        let page = |title: usize, second: f32| {
            let mut spans = vec![
                run("PL", 35., 745., 5., 7),
                run("Understanding scab resistance", 240., 745., 5., title),
                run("OS ONE", second, 745., 5., 9),
            ];
            for (i, line) in [
                "Pecan scab, caused by the plant pathogenic fungus,",
                "is the most damaging disease of pecan in the humid",
                "southeastern United States, where it can destroy",
                "the crop of susceptible cultivars in wet years.",
            ]
            .iter()
            .enumerate()
            {
                spans.push(run(line, 72., 700. - 14. * i as f32, 5., i));
            }
            bodies(&spans).1
        };
        for title in [7, 8] {
            let text = page(title, 44.9);
            assert!(text.iter().any(|t| t.contains("PLOS ONE")), "{text:?}");
            assert!(text.iter().any(|t| t.contains("Understanding scab")));
        }
        // Near miss: runs with a gap between them stay apart.
        let apart = page(8, 75.);
        assert!(!apart.iter().any(|t| t.contains("PLOS")), "{apart:?}");
        assert!(apart.iter().any(|t| t.contains("OS ONE")), "{apart:?}");
    }

    #[test]
    fn a_running_header_or_footer_is_no_row_of_the_table() {
        // A running header, and a running footer, painted with the table and
        // a little further from it than its rows from each other.
        let mut header = vec![
            run("Regional Report 2024, 14, 854", 40., 750., 4., 0),
            run("17 of 27", 540., 750., 4., 1),
        ];
        table(&mut header, 710., 22.);
        let mut footer = Vec::new();
        table(&mut footer, 150., 22.);
        let line = "2024 Author et al. Journal 16 (7): e65389";
        footer.push(run(line, 28., 22., 4., footer.len()));
        footer.push(run("12 of 19", 552., 22., 4., footer.len()));
        for (spans, line) in [(header, "Regional Report 2024, 14, 854"), (footer, line)] {
            let (tables, text) = bodies(&spans);
            assert_eq!(tables, [want()]);
            assert!(text.iter().any(|t| t.contains(line)), "{text:?}");
        }
    }

    // Two tables painted one after the other, and a line between them which
    // stands `gap` points below the first one.
    fn stacked(line: &str, gap: f32) -> Vec<TextSpan> {
        let mut spans = Vec::new();
        table(&mut spans, 700., 22.);
        let y = 700. - 22. * 4. - gap;
        spans.push(run(line, 72., y, 4., spans.len()));
        table(&mut spans, y - 22., 22.);
        spans
    }

    #[test]
    fn a_caption_begins_another_table() {
        let (tables, text) = bodies(&stacked("Table 3. Programmes by district.", 40.));
        assert_eq!(tables, [want(), want()]);
        assert!(text.contains(&"Table 3. Programmes by district.".to_string()));
    }

    #[test]
    fn a_label_close_to_the_rows_or_in_a_sentence_stays_in_the_table() {
        // An entry in a list of tables stands as close as the rows, and a
        // sentence goes on in lower case.
        for (line, gap) in [
            ("Table 3. Programmes by district.", 22.),
            ("Table 3 lists the programmes by district.", 40.),
        ] {
            let (tables, _) = bodies(&stacked(line, gap));
            assert_eq!(tables.len(), 1, "{line}");
            assert_eq!(tables[0].len(), 11, "{line}");
        }
    }

    // `base`, then `after` at `size` points on its baseline, where pdf_oxide
    // puts a script it moved, while the glyphs of `after` stand `rise` points
    // higher, and more words. Also whether the glyphs were read.
    fn noted(base: &str, after: &str, size: f32, rise: f32) -> (String, bool) {
        let x = 72. + 5. * base.chars().count() as f32;
        let mut script = run(after, x, 500., 3.5, 1);
        script.font_size = size;
        script.bbox.height = size;
        let behind = x + 3.5 * after.chars().count() as f32;
        let spans = [
            run(base, 72., 500., 5., 0),
            script,
            run(" and fell again.", behind, 500., 5., 2),
        ];
        let glyphs = (after.chars().enumerate())
            .map(|(i, c)| TextChar {
                char: c,
                origin_x: x + 3.5 * i as f32,
                origin_y: 500. + rise,
                font_size: size,
                ..TextChar::default()
            })
            .collect();
        let mut read = false;
        let spans = paint::rebase(&spans, || {
            read = true;
            Some(glyphs)
        });
        (bodies(&spans).1.concat(), read)
    }

    #[test]
    fn a_script_put_on_the_baseline_of_its_number_is_raised_again() {
        let raised = |text: &str| (format!("Prices rose in 2019{text} and fell again."), true);
        assert_eq!(noted("Prices rose in 2019", "2", 7., 3.6), raised("²"));
        assert_eq!(noted("Prices rose in 2019", "19", 7., 3.), raised("¹⁹"));
        assert_eq!(noted("Prices rose in 2019", "−3", 7., 3.), raised("⁻³"));
    }

    #[test]
    fn other_runs_stay_on_the_baseline_they_were_given() {
        // Glyphs on the baseline, a run of the same size, a letter, and a
        // script behind a word.
        let year = "Prices rose in 2019";
        let read = |text: &str, read| (format!("{year}{text} and fell again."), read);
        assert_eq!(noted(year, "2", 7., 0.), read("2", true));
        assert_eq!(noted(year, "5", 10., 3.6), read("5", false));
        assert_eq!(noted(year, "a", 7., 3.6), read("a", false));
        let word = noted("Prices rose in May", "2", 7., 3.6);
        assert_eq!(word, ("Prices rose in May2 and fell again.".into(), false));
    }

    #[test]
    fn labels_in_the_margin_stay_in_the_table() {
        // They stand as far from the rows as the running header above, but in
        // the columns of the rows.
        let mut labels = Vec::new();
        table(&mut labels, 750., 40.);
        assert_eq!(bodies(&labels).0, [want()]);
    }

    #[test]
    fn the_sign_of_a_currency_stands_in_the_field_of_its_amount() {
        // The signs at the left edge of each column, and the amounts at the right edge. Some
        // producers paint the sign after the amount that it stands before.
        let sheet = |before: bool, late: bool| {
            let mut spans = Vec::new();
            let mut put = |text: &'static str, x: f32, y: f32| {
                let n = spans.len();
                spans.push(run(text, x, y, 5., n));
            };
            let rows = [
                ("Loans", ["30,336", "6,792"], true),
                ("Fees", ["(440)", "22"], false),
                ("Sales", ["1,045", "-"], false),
                ("Sum", ["30,941", "6,814"], true),
            ];
            for (i, (label, amounts, signs)) in rows.into_iter().enumerate() {
                let y = 700. - 14. * i as f32;
                put(label, 72., y);
                for (amount, right) in amounts.into_iter().zip([320., 420.]) {
                    if signs && before && !late {
                        put("$", right - 60., y);
                    }
                    put(amount, right - 5. * amount.len() as f32, y);
                    if signs && late {
                        put("$", right - 60., y);
                    }
                    if signs && !before {
                        put("€", right + 12., y);
                    }
                }
            }
            bodies(&spans).0
        };
        let table =
            |rows: [[&str; 3]; 4]| vec![rows.map(|row| row.map(String::from).to_vec()).to_vec()];
        for late in [false, true] {
            assert_eq!(
                sheet(true, late),
                table([
                    ["Loans", "$ 30,336", "$ 6,792"],
                    ["Fees", "(440)", "22"],
                    ["Sales", "1,045", "-"],
                    ["Sum", "$ 30,941", "$ 6,814"],
                ])
            );
        }
        assert_eq!(
            sheet(false, false),
            table([
                ["Loans", "30,336 €", "6,792 €"],
                ["Fees", "(440)", "22"],
                ["Sales", "1,045", "-"],
                ["Sum", "30,941 €", "6,814 €"],
            ])
        );
    }

    #[test]
    fn a_list_with_the_signs_of_a_symbol_font_is_no_table() {
        let items = [
            "All windows on the north side.",
            "The doors to the garden.",
            "Both gates of the yard, and the ramp.",
            "Lamps.",
        ];
        // A sign for private use, and one that few fonts have.
        for sign in ["\u{f0b7}", "\u{f0a7}", "❏"] {
            let item = |(i, text): (usize, &&'static str)| {
                let y = 700. - 14. * i as f32;
                [
                    run(sign, 72., y, 5., 2 * i),
                    run(text, 90., y, 5., 2 * i + 1),
                ]
            };
            let spans: Vec<_> = items.iter().enumerate().flat_map(item).collect();
            let (tables, text) = bodies(&spans);
            assert_eq!(tables, Vec::<Vec<Vec<String>>>::new());
            assert_eq!(text, items.map(|item| format!("- {item}")));
        }
    }

    /// Items of two printed lines each, with their signs in a column of their own, as Word paints
    /// them: the sign, then the lines beside it.
    fn listed(sign: &str) -> (Vec<TextSpan>, Vec<String>) {
        let items = [
            [
                "All windows on the north side of the house and",
                "the two on the stairs.",
            ],
            [
                "The doors to the garden, the small one and the",
                "one of the shed too.",
            ],
            [
                "Both gates of the yard with their locks and all",
                "three keys of each.",
            ],
            [
                "Lamps over the way from the street to the porch",
                "and the one behind it.",
            ],
        ];
        let mut spans = vec![run("The painter works on these parts:", 72., 714., 5., 0)];
        for (i, lines) in items.iter().enumerate() {
            let y = 700. - 28. * i as f32;
            spans.push(run(sign, 90., y, 5., spans.len()));
            spans.push(run(lines[0], 108., y, 5., spans.len()));
            spans.push(run(lines[1], 108., y - 14., 5., spans.len()));
        }
        (spans, items.map(|item| item.join(" ")).to_vec())
    }

    #[test]
    fn the_sign_of_an_item_stands_before_the_first_of_its_lines() {
        for sign in ["•", "\u{f0b7}", "–", "-"] {
            let (spans, items) = listed(sign);
            let (tables, text) = bodies(&spans);
            assert_eq!(tables, Vec::<Vec<Vec<String>>>::new());
            let items: Vec<_> = items.iter().map(|item| format!("- {item}")).collect();
            assert_eq!(text[1..], items, "{sign}");
            // A sign that is larger than its text does not part the first line from the next one.
            let mut large = spans.clone();
            for sign in large.iter_mut().skip(1).step_by(3) {
                (sign.font_size, sign.bbox.height) = (13., 13.);
            }
            assert_eq!(bodies(&large).1, text, "{sign}");
        }
    }

    #[test]
    fn a_list_in_a_field_of_a_table_leaves_the_table_whole() {
        let mut spans = Vec::new();
        for (row, work) in ["Windows", "Doors", "Gates", "Lamps"]
            .into_iter()
            .enumerate()
        {
            let y = 700. - 60. * row as f32;
            for (text, x, y) in [
                (work, 72., y),
                ("The painter goes over them twice:", 180., y),
                ("•", 180., y - 14.),
                ("in the spring", 198., y - 14.),
                ("•", 180., y - 28.),
                ("before the winter", 198., y - 28.),
                ("1,250", 420., y),
            ] {
                spans.push(run(text, x, y, 5., spans.len()));
            }
        }
        let (tables, text) = bodies(&spans);
        assert_eq!(text, Vec::<String>::new());
        let list = "The painter goes over them twice: • in the spring • before the winter";
        let row = |work: &str| [work, list, "1,250"].map(str::to_owned).to_vec();
        assert_eq!(
            tables,
            [["Windows", "Doors", "Gates", "Lamps"].map(row).to_vec()]
        );
    }

    /// Lines of text one below the other, each with a number in a column of its own where there is one.
    fn numbered(lines: &[(&str, &str)]) -> Vec<String> {
        let mut spans = Vec::new();
        for (i, (number, text)) in lines.iter().enumerate() {
            let y = 700. - 14. * i as f32;
            for (text, x) in [(number, 72.), (text, 90.)] {
                if !text.is_empty() {
                    spans.push(run(text, x, y, 5., spans.len()));
                }
            }
        }
        let (tables, text) = bodies(&spans);
        assert_eq!(tables, Vec::<Vec<Vec<String>>>::new());
        text
    }

    #[test]
    fn the_entries_of_a_table_of_contents_stand_apart() {
        let entry = |title: &str, number: &str| {
            let points = ".".repeat(60 - title.chars().count() - number.len());
            format!("{title} {points} {number}")
        };
        let one = ["The mill by the river", "The flood", "The second wheel"];
        let one = one.map(|title| entry(title, "7")).to_vec();
        // The lines of a long title stand closer than two entries do.
        let long = [
            "The nine villages and".to_owned(),
            "Their mill by the river".to_owned(),
            entry("Before the flood", "S-12"),
        ];
        let mut y = 700.;
        let mut spans = Vec::new();
        for lines in one[..2]
            .iter()
            .map(std::slice::from_ref)
            .chain([&long[..], &one[2..]])
        {
            for line in lines {
                spans.push(run(line, 72., y, 5., spans.len()));
                y -= 12.;
            }
            y -= 4.;
        }
        let want = [
            one[0].clone(),
            one[1].clone(),
            long.join(" "),
            one[2].clone(),
        ];
        assert_eq!(bodies(&spans), (vec![], want.to_vec()));
    }

    #[test]
    fn a_number_in_a_field_of_its_own_begins_an_item() {
        // The last line of each item is as long as the column is wide.
        let text = numbered(&[
            ("1", "Switch the machine off at the wall before you"),
            ("", "open the lid or one of the doors at the side."),
            ("2", "Clean the drum with a soft and damp cloth and"),
            ("", "leave the lid open for an hour after washing."),
            ("3", "If water stands below the machine, close the"),
            ("", "tap behind it and call the service at once."),
        ]);
        let begins = text.iter().map(|text| &text[..8]);
        assert_eq!(
            begins.collect::<Vec<_>>(),
            ["1 Switch", "2 Clean ", "3 If wat"]
        );
    }

    #[test]
    fn the_numbers_of_printed_lines_begin_no_items() {
        let lines = [
            ("1", "The witness said on the ninth of July that the"),
            ("2", "letter had been sent from the office in the old"),
            ("3", "town and that nobody had answered it before the"),
            ("4", "end of the month. The clerk then asked for the"),
            ("5", "Book of Letters, in which each is written down."),
        ];
        assert_eq!(numbered(&lines).len(), 1);
    }

    #[test]
    fn an_item_in_the_type_of_a_title_is_an_item() {
        let (mut spans, items) = listed("•");
        for span in &mut spans[1..] {
            span.font_weight = FontWeight::Bold;
            span.font_size = 14.;
        }
        let bold = items.iter().map(|item| format!("- **{item}**"));
        assert_eq!(bodies(&spans).1[1..], bold.collect::<Vec<_>>());
    }

    #[test]
    fn several_lines_without_capitals_in_the_letters_of_the_text_are_text() {
        // The letters of the text are as large as those of a title in another file.
        let long = "ที่ของนายกองค์การบริหารส่วนตำบล".repeat(2);
        let body = [0., 1., 2., 3., 4., 5.].map(|i| (long.as_str(), 72., 700. - 24. * i, 16.));
        let short = ["ส่วนที่ 3 พฤติกรรมการออมเงินของกลุ่ม", "เป็นแบบสำรวจรายการ"];
        let titles = |lines: &[(&str, f32, f32, f32)]| {
            let lines = body.iter().chain(lines).enumerate();
            let spans: Vec<TextSpan> = lines
                .map(|(i, &(text, x, y, size))| TextSpan {
                    font_size: size,
                    ..run(text, x, y, 0.5 * size, i)
                })
                .collect();
            let links = Links::default();
            let ctx = Context {
                regions: &[],
                links: &links,
                view: None,
                listed: &Listed::default(),
                marks: None,
                height: 792.,
                blanks: &[],
                boxes: &[],
                pages: &|| 0,
                contents: false,
                paired: true,
                parted: false,
            };
            let parts = read(&spans, &ctx).unwrap().0;
            let title = |part: &&Part| matches!(part.body, Body::Heading(..));
            parts.iter().filter(title).count()
        };
        let two =
            |x: [f32; 2], size: f32| [(short[0], x[0], 520., size), (short[1], x[1], 496., size)];
        assert_eq!(titles(&two([108., 72.], 16.)), 0);
        // Around one middle, or in larger letters, they are a title.
        assert_eq!(titles(&two([200., 268.], 16.)), 1);
        assert_eq!(titles(&two([108., 72.], 20.)), 1);
        // They show with the lines above them that these letters are no sign of a title.
        let signed = [
            ("ลงชื่อ", 330., 300., 16.),
            ("สมประสงค์", 360., 260., 16.),
            ("ตำแหน่ง", 300., 220., 16.),
        ];
        let mut lines = signed.to_vec();
        assert_eq!(titles(&lines), 3);
        lines.extend([(short[0], 350., 180., 16.), (short[1], 314., 156., 16.)]);
        assert_eq!(titles(&lines), 0);
    }

    /// The number of blocks of the reading in paint order, where it takes the place of a view.
    fn reading(spans: &[TextSpan], view: &str) -> Option<usize> {
        let (marks, links) = (HeadingMarks::default(), Links::default());
        let values = super::super::pdf_numbers::Values::in_text("");
        let listed = Listed::of(view);
        let view = (view, &listed, false, false);
        match recover(spans, view, &marks, &links, &values, (792., None), &|| 0)? {
            Better::Page(parts) => Some(parts.len()),
            Better::View(..) => None,
        }
    }

    #[test]
    fn one_entry_of_contents_moves_no_other_text() {
        let entries = [
            ("The Mill by the River", 3),
            ("Flour and Water", 5),
            ("The Flood", 9),
            ("Repairs in the Winter", 11),
            ("The Second Wheel", 12),
            ("Who Paid the Miller", 17),
        ];
        let notes = [
            "The miller keeps his books in the room above the wheel.",
            "Whoever brings corn after dark has to wait for the morning.",
        ];
        // The notes stand below the contents, and `first` is painted before the other one.
        let page = |first: usize| {
            let mut spans = vec![run("Contents", 72., 720., 6., 0)];
            for (i, (title, number)) in entries.iter().enumerate() {
                let y = 690. - 18. * i as f32;
                spans.push(run(title, 72., y, 5., 1 + 2 * i));
                spans.push(run(&number.to_string(), 400., y, 5., 2 + 2 * i));
            }
            for (i, at) in [first, 1 - first].into_iter().enumerate() {
                let y = 540. - 60. * at as f32;
                spans.push(run(notes[at], 72., y, 5., 13 + i));
            }
            spans
        };
        // One of the entries has lost the gap before its number in the view.
        let lines = entries.iter().enumerate().map(|(i, (title, number))| {
            let gap = if i == 3 { " " } else { "\t" };
            format!("{title}{gap}{number}")
        });
        let mut view = vec!["# Contents".to_owned()];
        view.extend(lines);
        view.extend(notes.map(str::to_owned));
        assert_eq!(reading(&page(0), &view.join("\n\n")), Some(9));
        view.swap(7, 8);
        assert_eq!(reading(&page(0), &view.join("\n\n")), None);
    }

    #[test]
    fn entries_of_two_columns_share_no_line() {
        let row = |y: f32, at: usize, second: &str| {
            [
                run("The Mill .......... 9", 72., y, 5., at),
                run(second, 240., y, 5., at + 1),
            ]
        };
        let mut spans = row(700., 0, "The Flood .......... 27").to_vec();
        let texts = bodies(&spans).1;
        assert_eq!(texts, ["The Mill .......... 9", "The Flood .......... 27"]);
        // The second value of a row of amounts has no title.
        spans = row(700., 0, ".......... 27").to_vec();
        assert_eq!(bodies(&spans).1.len(), 1);
    }

    #[test]
    fn a_text_in_the_gap_of_a_block_stands_between_its_rows() {
        let list = [
            "Wash the brushes in warm water",
            "Dry them on a line in the shade",
            "Keep them in the wooden box",
        ];
        let note = "These rules hold for everybody who paints here.";
        // The title and the list are painted one after the other, the note between them last.
        let mut spans = vec![run("House rules", 72., 740., 14., 0)];
        spans[0].font_size = 28.;
        for (i, item) in list.iter().enumerate() {
            spans.push(run(item, 72., 640. - 24. * i as f32, 5., 1 + i));
        }
        spans.push(run(note, 72., 690., 5., 4));
        let mut want = vec!["House rules", note];
        want.extend(list);
        assert_eq!(bodies(&spans).1, want);
    }

    #[test]
    fn a_line_in_the_gap_of_a_table_is_a_row_of_it() {
        let rows = [
            ["Boat", "Crew", "Harbour"],
            ["Anna", "12", "Kiel"],
            ["Berta", "7", "Bremen"],
            ["Clara", "9", "Husum"],
            ["Dora", "11", "Emden"],
        ];
        // The gap below the head is painted last.
        let page = |late: &[(&str, f32, f32)], size: f32| {
            let mut spans = Vec::new();
            for (i, row) in rows.iter().enumerate() {
                let y = 700. - 14. * i as f32 - if i > 0 { 16. } else { 0. };
                for (j, cell) in row.iter().enumerate() {
                    spans.push(run(cell, 72. + 120. * j as f32, y, 5., 3 * i + j));
                }
            }
            for (i, (text, x, y)) in late.iter().enumerate() {
                spans.push(run(text, *x, *y, 5., 15 + i));
                spans.last_mut().unwrap().font_size = size;
            }
            bodies(&spans)
        };
        let whole = rows.map(|row| row.map(str::to_owned).to_vec()).to_vec();
        let mut titled = whole.clone();
        titled.insert(1, ["of the town", "", ""].map(str::to_owned).to_vec());
        let title = ("of the town", 72., 685.);
        assert_eq!(page(&[title], 10.), (vec![titled], vec![]));
        // Larger type is the title of another part, and a line without letters is a rule.
        assert_eq!(page(&[title], 14.).1.last().unwrap(), "of the town");
        let rule = "_".repeat(60);
        assert_eq!(page(&[(&rule, 72., 685.)], 10.).1.last(), Some(&rule));
        // Two texts beside each other are none.
        let beside = [("in the winter", 312., 683.), ("of the town", 72., 687.)];
        assert_eq!(page(&beside, 10.).0, [whole]);
    }

    #[test]
    fn a_title_in_large_type_goes_on_in_a_narrow_column() {
        let column = |size: f32| {
            let mut spans = vec![
                run("Gardens of the", 72., 700., 5., 0),
                run("Northern Lakes", 72., 680., 5., 1),
            ];
            spans.iter_mut().for_each(|span| span.font_size = size);
            for (i, line) in ["They bloom in", "the last week", "of the summer."]
                .iter()
                .enumerate()
            {
                spans.push(run(line, 72., 650. - 12. * i as f32, 5., 2 + i));
            }
            bodies(&spans).1
        };
        assert_eq!(column(16.)[0], "Gardens of the Northern Lakes");
        // Short entries in the type of the text have no margin to wrap at.
        assert_eq!(column(10.)[..2], ["Gardens of the", "Northern Lakes"]);
    }

    /// `**Open Access.**dieser` and `**rights (**only` show their stars.
    #[test]
    fn a_mark_stands_where_a_reader_takes_it_for_one() {
        let line = |parts: &[(&str, bool)]| {
            let mut x = 72.;
            let mut spans = Vec::new();
            for (i, (text, bold)) in parts.iter().enumerate() {
                let mut span = run(text, x, 700., 5., i);
                if *bold {
                    span.font_weight = FontWeight::Bold;
                }
                x += 5. * text.chars().count() as f32;
                spans.push(span);
            }
            bodies(&spans).1.join("\n")
        };
        for (parts, wanted) in [
            (
                &[("Open Access.", true), ("dieser Artikel ist frei", false)][..],
                "**Open Access**.dieser Artikel ist frei",
            ),
            (
                &[("the rights (", true), ("only here) of all", false)],
                "**the rights** (only here) of all",
            ),
            (
                &[
                    ("in the book", false),
                    (", The Sea", true),
                    (" of May", false),
                ],
                "in the book, **The Sea** of May",
            ),
            (
                &[
                    ("in the book ", false),
                    ("(The Sea)", true),
                    (" of May", false),
                ],
                "in the book **(The Sea)** of May",
            ),
        ] {
            assert_eq!(line(parts), wanted);
        }
    }

    #[test]
    fn a_view_that_tears_one_sentence_gives_way() {
        let page = [
            [
                "The bridge was closed for the winter because the water",
                "had washed out the ground below the pillar in the middle.",
            ],
            [
                "In spring the town will put a ferry in its place until",
                "the new bridge is ready for carts and for people on foot.",
            ],
            [
                "The ferry takes twenty people and leaves each quarter of",
                "an hour from the steps below the market on the east bank.",
            ],
            [
                "Whoever wants to cross at night rings the bell at the hut",
                "and pays the double fare, which goes to the ferryman.",
            ],
        ];
        let lines = page.iter().flatten().enumerate();
        let y = |i: usize| 700. - 14. * i as f32 - 22. * (i / 2) as f32;
        let spans: Vec<_> = (lines.map(|(i, s)| run(s, 72., y(i), 5., i))).collect();
        let whole = page.map(|lines| lines.join(" ")).join("\n\n");
        assert_eq!(reading(&spans, &whole), None);
        // The view puts the second line of one sentence at the foot of the page.
        let end = page[1][1];
        let torn = format!("{}\n\n{end}", whole.replacen(end, "", 1));
        assert_eq!(reading(&spans, &torn), Some(4));
        // The view has a table that this reading does not have.
        let table = format!("{torn}\n\n| Fare | Night |\n|---|---|\n| 1 | 2 |");
        assert_eq!(reading(&spans, &table), None);
    }

    #[test]
    fn a_view_that_runs_the_items_of_a_list_together_gives_way() {
        let (spans, items) = listed("\u{f0b7}");
        let title = "The painter works on these parts:";
        let glued = format!("{title} {}", items.join(" "));
        assert_eq!(reading(&spans, &glued), Some(5));
        // Items on lines of their own, or in the field of a table, are not run together.
        let apart = format!("{title}\n\n- {}", items.join("\n- "));
        assert_eq!(reading(&spans, &apart), None);
        // The view knows the items, but not their signs.
        let bare = format!("{title}\n\n{}", items.join("\n\n"));
        assert_eq!(reading(&spans, &bare), Some(5));
        // It knows the signs, but an item goes on behind the last one.
        let torn = apart.replacen(" and the two on the stairs.", "", 1);
        assert_ne!(torn, apart);
        let torn = format!("{torn}\n\nand the two on the stairs.");
        assert_eq!(reading(&spans, &torn), Some(5));
        let table = format!("{title}\n\n| {} |\n|---|", items.join(" "));
        assert_eq!(reading(&spans, &table), None);
        // The view knows items without signs from the tags of the page.
        let (mut signs, mut known) = (spans, torn);
        for (i, work) in ["Paint the fence", "Clean the roof", "Mend the shed"]
            .iter()
            .enumerate()
        {
            let y = 500. - 14. * i as f32;
            signs.push(run(work, 108., y, 5., signs.len()));
            known += &format!("\n- {work}");
        }
        assert_eq!(reading(&signs, &known), None);
    }

    #[test]
    fn a_sign_in_the_field_of_the_sentence_above_stands_before_its_item() {
        // The number of the section, the sentence and the signs below it, the items.
        let rows = [
            (700., &[("2.3", 57.), ("The observers visit:", 93.)][..]),
            (
                686.,
                &[("\u{f0b7}", 93.), ("courts and the vans that go", 111.)],
            ),
            (672., &[("to them from the prisons;", 111.)]),
            (658., &[("\u{f0b7}", 93.), ("police stations;", 111.)]),
            (644., &[("\u{f0b7}", 93.), ("prisons with a gate.", 111.)]),
        ];
        let mut spans = Vec::new();
        for (y, fields) in rows {
            for (text, x) in fields {
                spans.push(run(text, *x, y, 5., spans.len()));
            }
        }
        let text = [
            "2.3 The observers visit:",
            "- courts and the vans that go to them from the prisons;",
            "- police stations;",
            "- prisons with a gate.",
        ];
        assert_eq!(bodies(&spans), (vec![], text.map(str::to_owned).to_vec()));
    }

    #[test]
    fn a_reading_that_tears_more_sentences_than_the_view_glues_items_is_no_better() {
        let view = "The works are: Windows on the north. Doors to the garden. Gates of the yard.";
        let mut items = Evidence::default();
        items
            .items
            .between("The works are:", "Windows on the north.");
        items.items.between("on the north.", "Doors to the garden.");
        items.items.between("to the garden.", "Gates of the yard.");
        assert!(items.glued(view));
        // The numbers of the lines at the margin stand between the lines of each sentence.
        items.small.between("Windows", "on the north.");
        items.small.between("Doors to", "the garden.");
        assert!(items.glued(view));
        items.small.between("Gates of", "the yard.");
        assert!(!items.glued(view));
    }

    #[test]
    fn a_name_in_the_head_of_a_table_is_apart_from_a_text_painted_beside_it() {
        // The name goes on below, and the view of the page reads across both.
        let torn = |gap: f32, x: f32| {
            let piece = |text: &str, x0: f32, unit: usize, gap: f32| {
                let x1 = x0 + 5. * text.len() as f32;
                Placed {
                    x0,
                    x1,
                    y: 700.,
                    em: 10.,
                    unit,
                    row: 0,
                    cell: 0,
                    tall: false,
                    label: false,
                    field: (x0, x1),
                    gap,
                    beside: false,
                    text: text.into(),
                }
            };
            let unit = |x: f32, width: f32, lines: usize| arrange::Unit {
                rect: Rect::new(x, 600., width, 110.),
                lines,
                chars: 100,
                item: false,
                table: false,
            };
            let pieces = vec![
                piece("Not at", 400., 0, gap),
                piece("Total", x, 1, f32::MAX),
            ];
            let lines = printed(pieces, &[unit(72., 460., 6), unit(x, 25., 1)], 792.);
            let view = ["Not at Total all of it".to_string()];
            let reading = ["Not at all of it".to_string(), "Total".to_string()];
            crate::pdf_lines::kept(&lines, &view, &reading).broken()
        };
        // The names of the row stand 30 points from each other.
        assert!(!torn(30., 480.));
        assert!(torn(30., 440.));
        // Outside a head the reading tears the line.
        assert!(torn(f32::MAX, 480.));
    }

    #[test]
    fn a_bullet_stands_apart_from_its_word() {
        let item = [
            run("•", 72., 700., 5., 0),
            run("First item", 90., 700., 5., 1),
        ];
        let spaced = [run("• Second item", 72., 700., 5., 0)];
        // In ◦Brix and ◦C the circle is a degree sign.
        let degree = [run("◦Brix", 72., 700., 5., 0)];
        let glued = [run("◦", 72., 700., 5., 0), run("C", 77., 700., 5., 1)];
        let cases = [
            (&item[..], true),
            (&spaced, true),
            (&degree, false),
            (&glued, false),
        ];
        for (spans, bullet) in cases {
            let pieces = paint::pieces(spans).unwrap();
            assert_eq!(Line::new(pieces.iter().collect()).bullet(), bullet);
        }
    }

    #[test]
    fn values_painted_in_one_run_stand_in_their_own_columns() {
        // The words of a run stand under these columns, one em apart.
        let columns = [200., 230., 260., 290.];
        let spaced = |words: &[&str], first: usize, y: f32, sequence: usize| {
            let mut span = run(&words.join(" "), columns[first], y, 5., sequence);
            let starts = words.iter().zip(&columns[first..]);
            let letters = |(word, x): (&&str, &f32)| {
                let x = *x;
                (0..=word.len()).map(move |i| x + 5. * i as f32)
            };
            span.char_x_offsets = starts.flat_map(letters).take(span.text.len()).collect();
            span.bbox.width = 30. * (words.len() - 1) as f32 + 20.;
            span
        };
        let rows = [
            (4, ["Farms", "71.6", "91.3", "12.4", "17.4"]),
            (1, ["Shops", "54.0", "69.0", "90.5", "12.7"]),
            (0, ["Mills", "65.0", "82.1", "10.7", "14.7"]),
            (4, ["Barns", "14.2", "30.7", "55.2", "80.6"]),
            (4, ["Yards", "10.4", "11.5", "11.8", "12.9"]),
            // Words over the columns are a title.
            (0, ["Note", "from", "1990", "with", "loan"]),
        ];
        let mut spans = vec![];
        for (i, (alone, [label, values @ ..])) in rows.iter().enumerate() {
            let y = 700. - 16. * i as f32;
            spans.push(run(label, 72., y, 5., spans.len()));
            for (value, x) in values.iter().zip(columns).take(*alone) {
                spans.push(run(value, x, y, 5., spans.len()));
            }
            if *alone < 4 {
                spans.push(spaced(&values[*alone..], *alone, y, spans.len()));
            }
        }
        let mut want: Vec<Vec<String>> = (rows.iter())
            .map(|(_, row)| row.iter().map(|v| v.to_string()).collect())
            .collect();
        want[5] = ["Note", "from 1990 with loan", "", "", ""]
            .map(String::from)
            .to_vec();
        assert_eq!(bodies(&spans).0, [want]);
    }

    #[test]
    fn the_next_letter_of_a_list_starts_an_entry_also_below_a_full_line() {
        let text = |lines: &[&str]| {
            let place = |(i, line): (usize, &&str)| run(line, 72., 700. - 13. * i as f32, 5., i);
            bodies(&lines.iter().enumerate().map(place).collect::<Vec<_>>()).1
        };
        let list = [
            "(a) the approved buyers of the crop and their licences for the north; and",
            "(b) the marketing charges which the board sets for each of the buyers and",
            "(c) the export monopoly of the board and the use that it makes of profits",
        ];
        assert_eq!(text(&list), list);
        // Another letter is a reference in a sentence that wraps.
        let cited = [
            "(a) the approved buyers of the crop and their licences under the paragraph",
            "(d) of the contract that the board made with them in the first year of it.",
        ];
        assert_eq!(text(&cited), [cited.join(" ")]);
        assert!(follows("iii.", "iv.") && follows("h)", "i)") && !follows("iv.", "vi."));
    }

    #[test]
    fn long_titles_are_no_sentences() {
        let long = "A long title of a paper about the planting season in the northern districts \
                    and the prices of seed in the second quarter";
        assert!(title(long, true));
        assert!(!title(long, false));
        assert!(!title(&format!("{long}."), true));
        assert!(!title("12 cases were found in the second quarter", false));
        assert!(!title("eds. 2002), http://example.org/survey", false));
        assert!(!title("The bidder is not on the list;", false));
        assert!(title("Costs of item 110 a) of the account", false));
        assert!(title("Prices for measuring1)", false));
        // The full stop of Chinese and Japanese, and that of Hindi and Punjabi, only ends a sentence.
        for text in [
            "監測点の位置は付図を参照する。",
            "सावधानी बरतनी चाहिए ।",
            "管理士会、",
        ] {
            assert!(!title(text, true) && !title(text, false), "{text}");
        }
        for text in ["監測点の位置", "सावधानी", "読者の98%がスマホ所有者"]
        {
            assert!(title(text, true) && title(text, false), "{text}");
        }
    }

    #[test]
    fn a_reading_keeps_every_number() {
        assert_eq!(displayed("<td>4.2 × 10⁷</td>"), " 4.2 × 107 ");
        assert_eq!(displayed("**[Report](https://x.org/12)** 3"), "[Report  3");
        assert!(keeps_numbers("total 1,200 and 35", "35 and 1,200 in total"));
        assert!(!keeps_numbers("year 2024 page 7", "year 2024"));
        assert!(!keeps_numbers("12 345", "12"));
        // The first view can repeat a row.
        assert!(keeps_numbers("7 cases, 7 cases", "7 cases"));
        // Fields which it ran together, and repeated, can be apart.
        assert!(keeps_numbers("A1203 A1203", "A 12 03"));
        assert!(!keeps_numbers("A1203 A1203", "A 12 04"));
    }

    /// Lines of a paragraph one below the other, and what is painted behind them.
    fn painted(lines: &[(&str, f32, f32)], width: f32) -> Vec<TextSpan> {
        let span = |(i, &(text, x, y)): (usize, &(&str, f32, f32))| run(text, x, y, width, i);
        lines.iter().enumerate().map(span).collect()
    }

    #[test]
    fn a_word_that_a_hyphen_cuts_goes_on_whatever_its_type_says() {
        // The recognised text of a scan gives each line a size of its own.
        let read = |end: &str, next: &str| {
            let mut spans = painted(&[(end, 72., 700.), (next, 72., 687.)], 5.);
            (spans[1].font_size, spans[1].bbox.height) = (9., 9.);
            bodies(&spans).1
        };
        assert_eq!(
            read("The boats were consid-", "erably older than the pier"),
            ["The boats were consid-erably older than the pier"]
        );
        // Near misses: a dash that stands apart, a value behind its label, the number of a page.
        assert_eq!(read("The boats were old -", "erably older").len(), 2);
        assert_eq!(read("The boats of 1920-", "Harbour office").len(), 2);
        assert_eq!(read("The boats were consid-", "17").len(), 2);
    }

    #[test]
    fn a_short_field_ends_the_text_of_its_line() {
        // An address with its number at the end of the line, and the boxes for an answer.
        let office = |name: &str, number: &str, y: f32| {
            let at = 420. - 5. * number.len() as f32;
            vec![(name.to_owned(), 72., y), (number.to_owned(), at, y)]
        };
        let read = |lines: &[Vec<(String, f32, f32)>]| {
            let parts: Vec<_> = lines.concat();
            let parts: Vec<_> = parts.iter().map(|(t, x, y)| (&**t, *x, *y)).collect();
            let head = (
                "The offices of the harbour answer every day until the evening bell.",
                72.,
                740.,
            );
            bodies(&painted(&[&[head][..], &parts].concat(), 5.)).1
        };
        let offices = [
            office(
                "Carla Shipman (head of the harbour office)",
                "44 20 3296 8785",
                700.,
            ),
            office(
                "Juan Mejia (pilot of the northern boats)",
                "12 340 53 56",
                687.,
            ),
        ];
        assert_eq!(
            read(&offices)[1..],
            [
                "Carla Shipman (head of the harbour office) 44 20 3296 8785",
                "Juan Mejia (pilot of the northern boats) 12 340 53 56"
            ]
        );
        // The end of a question stands in the line of its boxes.
        let question = [
            vec![(
                "Has the captain given notice of claims under any of the prior".to_owned(),
                72.,
                700.,
            )],
            office("policies of the harbour?", "Yes No", 687.),
        ];
        assert_eq!(
            read(&question)[1..],
            [
                "Has the captain given notice of claims under any of the prior policies of the harbour? Yes No"
            ]
        );
        // A picture beside the text parts the last word of a line from the others.
        let picture = [
            office(
                "The children of the harbour have no books to practice",
                "on",
                700.,
            ),
            vec![(
                "their own. The town sends them some in the spring.".to_owned(),
                72.,
                687.,
            )],
        ];
        assert_eq!(
            read(&picture)[1..],
            [
                "The children of the harbour have no books to practice on their own. The town sends them some in the spring."
            ]
        );
    }

    /// The words of a line that is set to the width of its column, `step` points apart.
    fn set(line: &[&str], y: f32, step: f32) -> Vec<(String, f32, f32)> {
        let mut x = 72.;
        let place = |word: &&str| {
            let at = x;
            x += 5. * word.len() as f32 + step;
            (word.to_string(), at, y)
        };
        line.iter().map(place).collect()
    }

    #[test]
    fn a_line_set_to_the_width_of_its_column_has_no_fields() {
        // Its blanks are all wider than one between two fields, and its first word is short.
        let first = ["The", "boats", "of", "the", "harbour", "earned", "some"];
        let second = ["Profit", "for", "the", "town", "in", "the", "years"];
        let lines = [set(&first, 700., 14.), set(&second, 687., 15.)].concat();
        let lines: Vec<_> = lines.iter().map(|(t, x, y)| (&**t, *x, *y)).collect();
        assert_eq!(
            bodies(&painted(&lines, 5.)).1,
            ["The boats of the harbour earned some Profit for the town in the years"]
        );
    }

    #[test]
    fn lines_whose_words_stand_far_apart_are_a_paragraph() {
        // The recognised text of a scan: its blanks are uneven, and its lines run up a little.
        let read = |lines: &[&str; 4]| {
            let mut spans = Vec::new();
            for (i, line) in lines.iter().enumerate() {
                let mut x = 72.;
                for (n, word) in line.split(' ').enumerate() {
                    let y = 700. - 13. * i as f32 + 0.5 * n as f32;
                    spans.push(run(word, x, y, 5., spans.len()));
                    let wide = (n + 3 * i) % 4 == 0;
                    x += 5. * word.len() as f32 + if wide { 14. } else { 4. };
                }
            }
            let (tables, texts) = bodies(&spans);
            assert!(tables.is_empty());
            texts
        };
        let text = [
            "The boats of the harbour left on the first day of the",
            "month and all of them returned with so much fish that",
            "the town had to help everybody with the salt until the",
            "end of the next day when the pilots closed the old gates",
        ];
        assert_eq!(read(&text), [text.join(" ")]);
        // The entries of a list are as long, but none of them goes on in the next one.
        let notes = [
            "Anna Berg of the old town and her boat Good Hope of Riga",
            "Karl Dorn of the new dock and his boat Old Gull of Turku",
            "Emil Falk of the west pier and his boat Star of Dover",
            "Olga Hahn of the salt house and her boat Wind of Malmo",
        ];
        assert_eq!(read(&notes), notes);
    }

    #[test]
    fn the_rows_of_a_formula_are_no_lines_of_a_paragraph() {
        // Each row is a line of its own, although its parts stand at different heights.
        let rows = [
            ["x + y = 4", "a = 2", "(3)"],
            ["x − y = 2", "b = 3", "(4)"],
            ["y + z = 6", "c = 5", "(5)"],
        ];
        let mut lines = Vec::new();
        for (i, row) in rows.iter().enumerate() {
            let y = 700. - 20. * i as f32;
            lines.extend([(row[0], 72., y), (row[1], 200., y + 4.5), (row[2], 330., y)]);
        }
        let (tables, texts) = bodies(&painted(&lines, 5.));
        assert!(tables.is_empty());
        assert_eq!(texts, rows.map(|row| row.join(" ")));
    }

    #[test]
    fn a_line_with_the_sign_of_a_note_stays_in_its_sentence() {
        // The sign is as large as the text and stands on a baseline of its own.
        let read = |rise: f32| {
            let lines = [
                (
                    "The committee met on the first day of the month and",
                    72.,
                    700.,
                ),
                (
                    "heard the reports of the pilots about the old boats",
                    72.,
                    687.,
                ),
                ("of the harbour", 72., 674.),
                ("[4]", 142., 674. + rise),
                (" there remains a difference of", 157., 674.),
                (
                    "opinion about the dock that the town keeps for them",
                    72.,
                    661.,
                ),
            ];
            bodies(&painted(&lines, 5.)).1
        };
        let text = "The committee met on the first day of the month and heard the reports of the \
                    pilots about the old boats of the harbour[4] there remains a difference of \
                    opinion about the dock that the town keeps for them";
        for rise in [0., 4., 4.5, 5.7, 7., 8.2] {
            assert_eq!(read(rise), [text], "raised by {rise}");
        }
    }

    #[test]
    fn rows_painted_far_from_each_other_are_one_table() {
        // Each row is a block of its own, further from the next one than rows of a block are.
        let rows = |names: &[[&str; 4]], step: f32| {
            let mut spans = Vec::new();
            for (i, row) in names.iter().enumerate() {
                for (x, value) in [72., 200., 330., 460.].into_iter().zip(row) {
                    spans.push(run(value, x, 700. - step * i as f32, 4., spans.len()));
                }
            }
            bodies(&spans).0
        };
        assert_eq!(rows(&TABLE, 60.), [want()]);
        // Two rows of a form whose fields do not stand below each other are none.
        let mut spans = Vec::new();
        for (y, row) in [
            (700., [("Name", 72.), ("Street", 190.), ("Town", 300.)]),
            (
                640.,
                [
                    ("Boat", 110.),
                    ("Harbour", 245.),
                    ("Pilot of the day", 380.),
                ],
            ),
        ] {
            for (text, x) in row {
                spans.push(run(text, x, y, 4., spans.len()));
            }
        }
        assert!(bodies(&spans).0.is_empty());
    }

    #[test]
    fn lines_painted_before_their_neighbours_stand_between_them() {
        // The first lines of all items are painted before their other lines.
        let first = [
            (
                "The boats stay in the harbour until one of these days:",
                72.,
                700.,
            ),
            ("(i)", 72., 674.),
            (
                "(ii) the end of the period in which the pilots have to",
                72.,
                648.,
            ),
            (
                "(iii) the day on which the captains give up the boats.",
                72.,
                622.,
            ),
        ];
        let second = [
            (
                "the day of the next meeting, at which the captains",
                92.,
                674.,
            ),
            ("can give the permission again;", 92., 661.),
            ("come back by the rules of the town; or", 92., 635.),
        ];
        let spans = painted(&[&first[..], &second].concat(), 5.);
        assert_eq!(
            bodies(&spans).1,
            [
                "The boats stay in the harbour until one of these days:",
                "(i) the day of the next meeting, at which the captains can give the permission again;",
                "(ii) the end of the period in which the pilots have to come back by the rules of the town; or",
                "(iii) the day on which the captains give up the boats."
            ]
        );
    }

    /// The parts of a page whose lines are painted in this order, above a paragraph.
    fn above_text(lines: &[(&str, f32, f32)]) -> Vec<String> {
        let text = [
            (
                "The clerk of the harbour writes down every boat that leaves the",
                72.,
                500.,
            ),
            (
                "pier in the morning, and he asks the captains for their names and",
                72.,
                488.,
            ),
            (
                "for the hour at which they want to be back with the fish.",
                72.,
                476.,
            ),
        ];
        let mut parts = bodies(&painted(&[lines, &text].concat(), 5.)).1;
        assert_eq!(parts.pop(), Some(text.map(|(text, ..)| text).join(" ")));
        parts
    }

    #[test]
    fn values_painted_after_their_labels_stand_beside_them() {
        let labels = [("Topic:", 72., 700.), ("Number:", 72., 680.)];
        let values = [("Steam of 193003", 170., 700.), ("P3375", 170., 680.)];
        let rows = ["Topic: Steam of 193003", "Number: P3375"];
        assert_eq!(above_text(&[labels, values].concat()), rows);
        assert_eq!(above_text(&[values, labels].concat()), rows);
        // A title above the labels in their block stays above them, with values or without.
        let title = [("Storage of the boats", 72., 720.)];
        let read = above_text(&[&title[..], &labels, &values].concat());
        assert_eq!(read, ["Storage of the boats", rows[0], rows[1]]);
        let read = above_text(&[&title[..], &labels].concat());
        assert_eq!(read, ["Storage of the boats", "Topic:", "Number:"]);
        // A column that goes on beside another text has more than the values.
        let list = [
            ("The clerk has a list", 72., 660.),
            ("of all the boats", 72., 648.),
        ];
        let more = [
            ("The pilots have one", 170., 660.),
            ("of the winds as well", 170., 648.),
        ];
        let read = above_text(&[labels, list, values, more].concat());
        assert_eq!(read[..2], ["Topic:", "Number:"]);
    }

    #[test]
    fn a_label_stands_before_the_first_line_of_its_value() {
        let text = [
            ("The pilots of the harbour meet the captains", 200., 700.),
            ("in the old hall and tell them of the ice on", 200., 688.),
            ("the lake.", 200., 676.),
        ];
        let read = |label: &[(&str, f32, f32)]| above_text(&[label, &text].concat());
        let whole = text.map(|(text, ..)| text).join(" ");
        let label = [("Purpose of", 72., 700.), ("the visit:", 72., 688.)];
        assert_eq!(read(&label), [format!("Purpose of the visit: {whole}")]);
        assert_eq!(
            read(&[("Purpose:", 72., 700.)]),
            [format!("Purpose: {whole}")]
        );
        // Two labels in small letters are two paragraphs, as narrow as the blanks behind them may be.
        let small = [
            ("address:", 72., 700.),
            ("Pier 3 of the old harbour", 117., 700.),
            ("phone:", 72., 688.),
            ("193003", 117., 688.),
        ];
        let two = ["address: Pier 3 of the old harbour", "phone: 193003"];
        assert_eq!(above_text(&small), two);
        // Near misses: a name without a colon, and a word before a colon in a sentence, with a wide
        // blank behind it.
        let name = [("Purpose of", 72., 700.), ("the visit", 72., 688.)];
        assert_eq!(read(&name), ["Purpose of", "the visit", &whole]);
        let sentence = [
            (
                "The clerk told the men of the town what the captains had to",
                72.,
                700.,
            ),
            ("say:", 72., 688.),
            (
                "that the boats stay in the harbour until the ice is gone.",
                105.,
                688.,
            ),
        ];
        let whole = sentence.map(|(text, ..)| text).join(" ");
        assert_eq!(above_text(&sentence), [whole]);
    }

    #[test]
    fn a_saying_beside_a_paragraph_stays_out_of_its_lines() {
        // The lines stand so far apart that each one of the saying fits between two of them.
        let text = [
            "The boats of the harbour left on the first day of the month, and all of",
            "them came back with so much fish that every house of the town",
            "had to help with the salt until the",
            "end of the next day, when the pilots",
            "closed the old gates and went home",
            "to sleep until the bells of the church",
            "called them back to the pier. The board had a plan for all of the days",
            "that came after this one, and it was read to the captains at noon.",
        ];
        let saying = [
            "A town helps",
            "its boats and",
            "their crews",
            "with the salt",
        ];
        let read = |right: bool, first: bool, size: f32| {
            let (inner, beside) = if right { (72., 330.) } else { (240., 100.) };
            let line = |(i, text)| {
                let x = if (2..6).contains(&i) { inner } else { 72. };
                (text, x, 700. - 20. * i as f32)
            };
            let lines: Vec<_> = text.into_iter().enumerate().map(line).collect();
            let line = |(i, text)| (text, beside, 668. - 20. * i as f32);
            let saying: Vec<_> = saying.into_iter().enumerate().map(line).collect();
            let mut spans = painted(&lines, 6.);
            let mut late = painted(&saying, 0.6 * size);
            for span in &mut late {
                (span.font_size, span.bbox.height) = (size, size);
            }
            if first {
                spans.splice(0..0, late);
            } else {
                spans.extend(late);
            }
            for (sequence, span) in spans.iter_mut().enumerate() {
                span.sequence = sequence;
            }
            bodies(&spans).1.join(" ")
        };
        for (right, first) in [(false, false), (true, false), (false, true), (true, true)] {
            for size in [10., 14.] {
                let all = read(right, first, size);
                for whole in [text.join(" "), saying.join(" ")] {
                    assert!(
                        all.contains(&whole),
                        "right {right}, first {first}, size {size}: {all}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_text_goes_on_behind_the_number_of_its_line() {
        // Every fifth line of a bill has its number in the margin, painted before the line.
        let lines = [
            (
                "(b) consult on the rules for the boats of the harbour",
                72.,
                700.,
            ),
            (
                "and report on what the captains and the pilots say, to",
                72.,
                687.,
            ),
            ("15", 400., 674.),
            (
                "the members of the board and to all owners of a boat;",
                72.,
                674.,
            ),
            (
                "(c) keep a list of the boats that stay for the winter.",
                72.,
                661.,
            ),
        ];
        let text = bodies(&painted(&lines, 5.)).1;
        let item = "(b) consult on the rules for the boats of the harbour and report on what the \
                    captains and the pilots say, to the members of the board and to all owners of a boat;";
        assert_eq!(text[0], item);
        assert_eq!(
            text[1],
            "(c) keep a list of the boats that stay for the winter."
        );
    }

    #[test]
    fn captions_beside_each_other_are_no_printed_lines() {
        // Two captions of two lines each, one painted behind the other, which the view reads across.
        let captions = [
            ("The first boats of the town at the", 72., 700.),
            ("old pier (photograph 27)", 72., 690.),
            ("The pilots of the northern lakes at", 300., 700.),
            ("their summer meeting (photograph 28)", 300., 690.),
        ];
        let view = "The first boats of the town at the The pilots of the northern lakes at old pier \
                    (photograph 27) their summer meeting (photograph 28)";
        assert_eq!(reading(&painted(&captions, 5.), view), Some(2));
    }

    /// The parts of a page with ruled tables, below them, whose first view has these lines.
    fn below_tables(lines: &[(&str, f32, f32)], first: &[String]) -> Vec<Part> {
        let (view, links) = (first.join("\n\n"), Links::default());
        let ctx = Context {
            regions: &[],
            links: &links,
            view: Some(&view),
            listed: &Listed::of(&view),
            marks: None,
            height: 792.,
            blanks: &[],
            boxes: &[],
            pages: &|| 0,
            contents: false,
            paired: true,
            parted: false,
        };
        let page = ruled(&painted(lines, 5.), &ctx, first);
        page.expect("a reading").parts
    }

    #[test]
    fn a_text_beside_a_table_is_not_read_across() {
        // The labels of a form are painted before their values, and its rows are read line by line. One line
        // of the text below it stands as high as a row of the table beside that text, and the title of the
        // table is painted with the text.
        let form = [
            ("Beginning:", 72., 700.),
            ("Size:", 72., 679.),
            ("Summer 2009", 140., 700.),
            ("96.7", 140., 679.),
            ("Manager:", 330., 700.),
            ("Harbour office", 390., 700.),
        ];
        let titles = [
            ("Purpose and plan", 72., 620.),
            ("What the fund has", 330., 620.),
        ];
        let text = [
            ("The fund of the harbour buys boats that", 72., 600.),
            ("the pilots of the lakes know, and it asks", 72., 588.),
            ("the captains for their word that they take", 72., 576.),
            ("good care of them in winter.", 72., 564.),
        ];
        let table = [
            ("Boats", 330., 606.),
            ("6.0", 480., 606.),
            ("Sails", 330., 591.),
            ("9.4", 480., 591.),
            ("Ropes", 330., 576.),
            ("3.1", 480., 576.),
            ("Nets", 330., 561.),
            ("8.2", 480., 561.),
        ];
        let row = |i: usize| format!("{} {}", table[2 * i].0, table[2 * i + 1].0);
        let across = format!("{} {}", text[2].0, row(2));
        let first = [
            format!("{} {} {} {}", form[0].0, form[2].0, form[4].0, form[5].0),
            format!("{} {}", form[1].0, form[3].0),
            format!("{} {}", titles[0].0, titles[1].0),
            row(0),
            text[0].0.into(),
            row(1),
            text[1].0.into(),
            across,
            text[3].0.into(),
            row(3),
        ];
        let parts = below_tables(&[&form[..], &titles, &text, &table].concat(), &first);
        let texts: Vec<_> = parts.iter().filter_map(Part::text).collect();
        assert!(
            texts.contains(&text.map(|l| l.0).join(" ").as_str()),
            "{texts:?}"
        );
        assert_eq!(texts[..2], first[..2]);
    }

    #[test]
    fn the_labels_of_a_form_stand_before_their_values() {
        // Below a ruled table one field is painted whole before the other one, which stands beside it.
        // The first view reads across both.
        let across = |left: [&str; 2], right: [&str; 2], x: f32| {
            let first = [0, 1].map(|i| format!("{} {}", left[i], right[i]));
            let lines = [
                (left[0], 72., 700.),
                (left[1], 72., 679.),
                (right[0], x, 700.),
                (right[1], x, 679.),
            ];
            let parts = below_tables(&lines, &first);
            let texts: Vec<_> = parts.iter().filter_map(Part::text).collect();
            first.iter().all(|line| texts.contains(&line.as_str()))
        };
        let values = ["Duty Officer", "Central Flood Control Room"];
        for x in [153., 300.] {
            assert!(across(["Name:", "Designation:"], values, x));
            assert!(across(["姓名：", "所属部門："], values, x));
        }
        // Near misses: a caption of which one line ends in a colon, and labels behind another text.
        let lakes = ["The pilots of the lakes", "at the summer meeting"];
        assert!(!across(
            ["The boats of the town:", "the old pier in winter"],
            lakes,
            300.
        ));
        assert!(!across(lakes, ["Утвърждавам:", "Approved by:"], 300.));
    }

    #[test]
    fn the_lines_of_short_captions_belong_together() {
        // The names of flags with their codes, which the view gives to other names.
        let flags = [
            ("Venezuela", "(VE)"),
            ("Vietnam", "(VN)"),
            ("Yemen", "(YE)"),
            ("Zambia", "(ZM)"),
        ];
        let mut lines = Vec::new();
        for (i, (name, code)) in flags.iter().enumerate() {
            let x = 100. + 110. * i as f32;
            lines.extend([(*name, x, 702.), (*code, x + 5., 689.)]);
        }
        let view = "Venezuela\n\nVietnam\n\nYemen (VE)\n\n(VN)\n\n(YE)\n\nZambia (ZM)";
        assert!(reading(&painted(&lines, 5.), view).is_some());
        let whole = "Venezuela (VE)\n\nVietnam (VN)\n\nYemen (YE)\n\nZambia (ZM)";
        assert_eq!(reading(&painted(&lines, 5.), whole), None);
    }

    #[test]
    fn a_program_keeps_its_lines_and_its_blanks() {
        let mut spans = painted(
            &[
                (
                    "The example opens the door of the harbour with one call:",
                    72.,
                    700.,
                ),
                ("def open(door):", 72., 670.),
                ("if door.shut:", 96., 658.),
                ("door.turn(90)", 120., 646.),
                ("The door stays open until the last boat is in.", 72., 616.),
            ],
            6.,
        );
        spans[1..4].iter_mut().for_each(|s| s.is_monospace = true);
        let view = "The example opens the door of the harbour with one call:

```
def open(door): if door.shut: door.turn(90)
```

The door stays open until the last boat is in.";
        let program = "```\ndef open(door):\n    if door.shut:\n        door.turn(90)\n```";
        assert_eq!(
            beside(&spans, Some(view)),
            [
                "The example opens the door of the harbour with one call:",
                program,
                "The door stays open until the last boat is in."
            ]
        );
        // Words in that type that the view shows in a sentence are part of it.
        let said = view.replace("```\n", "");
        assert!(!beside(&spans, Some(&said)).concat().contains("```"));
    }

    #[test]
    fn a_program_has_signs_that_no_sentence_has() {
        let code = [
            "door.turn(90)",
            "for (i = 0; i < 9; i++)",
            "a[1]",
            "x = 5",
            "<p>The boats",
            "</body>",
            ">>> 5",
            "let door_key: u8;",
            "usage: door [-h]",
            "door --help",
            "$ door 90",
            "#include <io.h>",
            "}",
        ];
        code.iter().for_each(|line| assert!(signed(line), "{line}"));
        let text = [
            "(20 days), holidays (4 days) and",
            "Copyright code :",
            "4d633f5fef5271d8bbe6",
            "$10,000 and more",
            "Etude #5 (page 7)",
            "The dock - an old one",
            "=====",
            "#1 of the boats",
            "Name: ________",
        ];
        text.iter()
            .for_each(|line| assert!(!signed(line), "{line}"));
    }

    #[test]
    fn a_text_in_the_type_of_a_typewriter_is_no_program() {
        // The first view puts it into a program for its type alone.
        let typed = [
            "Inspection of the scales II",
            "Nominal value up to",
            "one pound of salt",
        ];
        let mut lines = vec![(
            "The prices of this year hold for all of the scales in the town:",
            72.,
            700.,
        )];
        lines.extend(
            typed
                .iter()
                .enumerate()
                .map(|(i, line)| (*line, 72., 660. - 26. * i as f32)),
        );
        lines.push((
            "They are paid at the desk of the harbour before the end of May.",
            72.,
            560.,
        ));
        let mut spans = painted(&lines, 6.);
        for span in &mut spans[1..4] {
            (span.is_monospace, span.font_size, span.bbox.height) = (true, 14., 14.);
        }
        // Its number is in other letters, which a scan can take for larger ones.
        let (words, number) = typed[0].split_at(25);
        let line = [run(words, 72., 660., 6., 1), run(number, 222., 660., 6., 1)];
        for (i, mut span) in line.into_iter().enumerate() {
            let size = if i == 0 { 14. } else { 17. };
            (span.is_monospace, span.font_size, span.bbox.height) = (i == 0, size, size);
            spans.insert(1 + i, span);
        }
        spans.remove(3);
        let view = format!(
            "{}\n\n```\n{}\n```\n\n{}",
            lines[0].0,
            typed.join(" "),
            lines[4].0
        );
        // The letters of the typewriter are larger than those of the text and make no headings, also if the
        // first view has no program.
        for view in [view.clone(), view.replace("```\n", "")] {
            let read = beside(&spans, Some(&view));
            let marked = |part: &String| part.contains("```") || part.starts_with('#');
            assert!(!read.iter().any(marked), "{read:?}");
            assert!(read.len() > 2);
        }
        // The letters of a title are larger by more.
        let view = view.replace("```\n", "");
        let titled = |span: TextSpan| {
            let mut spans = spans.clone();
            spans[1] = span;
            beside(&spans, Some(&view))[1].starts_with('#')
        };
        let mut large = spans[1].clone();
        (large.font_size, large.bbox.height) = (20., 20.);
        assert!(titled(large));
        // A font can claim one width for letters that have many.
        let mut other = spans[1].clone();
        let widths = other.text.char_indices();
        other.char_widths = widths.map(|(i, _)| 5. + (i % 3) as f32).collect();
        assert!(titled(other));
    }

    #[test]
    fn a_running_title_over_the_text_makes_no_heading_of_it() {
        let title = ["The Harbour Guide For", "Old Boats And", "Their Pilots"];
        let text = [
            "guides you could",
            "enjoy now are those of",
            "the town and of the",
            "docks on the northern",
            "shore of the lake.",
        ];
        let mut spans = Vec::new();
        for (i, line) in title.iter().enumerate() {
            let mut span = run(line, 72., 700. - 20. * i as f32, 8., i);
            (span.font_size, span.bbox.height) = (16., 16.);
            spans.push(span);
        }
        for (i, line) in text.iter().enumerate() {
            spans.push(run(line, 75., 681.7 - 15. * i as f32, 6., spans.len()));
        }
        let view = "### The Harbour Guide For\n\n### Old Boats Andguides you could\n\nenjoy now are those \
                    of**Their Pilots**\n\nthe town and of the docks on the northern shore of the lake.";
        let (marks, links) = (HeadingMarks::default(), Links::default());
        let values = super::super::pdf_numbers::Values::in_text("");
        let listed = Listed::of(view);
        let better = recover(
            &spans,
            (view, &listed, false, false),
            &marks,
            &links,
            &values,
            (792., None),
            &|| 0,
        );
        let Some(Better::Page(parts)) = better else {
            panic!("the view stays");
        };
        let of_text =
            |part: &&Part| matches!(&part.body, Body::Heading(t, _) if t.contains("guides you"));
        assert!(
            !parts.iter().any(|part| of_text(&part)),
            "{}",
            text_of(&parts)
        );
    }

    #[test]
    fn contents_of_a_tagged_page_need_no_name() {
        let titles = [
            "The Mill",
            "Flour",
            "The Flood",
            "Repairs",
            "The Wheel",
            "The Oven",
            "Bread",
            "Harvest",
        ];
        let read = |count: usize| {
            let (mut spans, mut view) = (Vec::new(), Vec::new());
            for (i, title) in titles.iter().take(count).enumerate() {
                let (y, page) = (700. - 16. * i as f32, (4 + 3 * i).to_string());
                spans.push(run(title, 72., y, 5., spans.len()));
                spans.push(run(&page, 300., y, 5., spans.len()));
                view.push(format!("{title} {page}"));
            }
            let view = view.join("\n\n");
            let (marks, links) = (HeadingMarks::default(), Links::default());
            let values = super::super::pdf_numbers::Values::in_text("");
            let of_tags = (view.as_str(), &Listed::of(&view), true, false);
            let height = (792., None);
            match recover(&spans, of_tags, &marks, &links, &values, height, &|| 60) {
                Some(Better::Page(parts)) => text_of(&parts).matches('\t').count(),
                _ => 0,
            }
        };
        // The tags join each number to its title with a blank.
        assert_eq!(read(8), 8);
        // Five numbers can rise by chance.
        assert_eq!(read(5), 0);
    }

    #[test]
    fn a_crowd_of_lines_in_large_type_has_no_headings() {
        let body = "The boats of the harbour stay in the dock until the ice on the lake is gone.";
        let read = |labels: &[&str], size: f32| {
            let mut spans = Vec::new();
            for i in 0..4 {
                spans.push(run(body, 72., 300. - 13. * i as f32, 5., i));
            }
            for (i, label) in labels.iter().enumerate() {
                let (x, y) = (72. + 140. * (i % 2) as f32, 700. - 60. * i as f32);
                let mut span = run(label, x, y, size / 2., spans.len());
                (span.font_size, span.bbox.height) = (size, size);
                spans.push(span);
            }
            let parts = beside(&spans, None);
            parts.iter().filter(|part| part.starts_with('#')).count()
        };
        // The labels of a drawing, and as many titles as one page can have of one look side by side.
        assert_eq!(read(&["Mast", "Sail", "Rudder", "Anchor", "Keel"], 16.), 0);
        assert_eq!(read(&["The old harbour", "The new harbour"], 16.), 2);
    }

    #[test]
    fn the_lines_of_a_scan_say_nothing_by_their_size() {
        // The recognised text of a scan gives each line a size of its own.
        let read = |sizes: usize| {
            let mut spans = Vec::new();
            for i in 0..14 {
                let title = i == 6;
                let text = if title {
                    "Notice of the harbour"
                } else {
                    "The boats stay in the dock until the ice is gone"
                };
                let size = if title {
                    15.
                } else {
                    9. + 0.25 * (5 * i % sizes) as f32
                };
                let y = 700.
                    - 13. * i as f32
                    - if i > 5 { 20. } else { 0. }
                    - if i > 6 { 20. } else { 0. };
                let mut span = run(text, 72., y, 5., i);
                (span.font_size, span.bbox.height) = (size, size);
                spans.push(span);
            }
            let parts = beside(&spans, None);
            parts
                .into_iter()
                .filter(|part| part.starts_with('#'))
                .collect::<Vec<_>>()
        };
        assert_eq!(read(13), Vec::<String>::new());
        // One size, and two that take turns, as names with their numbers below them.
        assert_eq!(read(1).len(), 1);
        assert_eq!(read(2).len(), 1);
    }

    #[test]
    fn a_narrow_column_tells_that_a_view_reads_across() {
        // Each field is painted whole, and its lines are short.
        let read = |count: usize| {
            let left = [
                "the end of a",
                "year or the",
                "day on which",
                "the boats go",
                "out of here",
            ];
            let right = [
                "the pilots of",
                "the lake who",
                "have to look",
                "for a light",
                "in the dark",
            ];
            let line =
                |x: f32| move |(i, text): (usize, &&'static str)| (*text, x, 700. - 13. * i as f32);
            let mut lines: Vec<_> = left[..count].iter().enumerate().map(line(72.)).collect();
            lines.extend(right[..count].iter().enumerate().map(line(180.)));
            let across = left
                .iter()
                .zip(right)
                .take(count)
                .map(|(a, b)| format!("{a} {b}"));
            let view = across.collect::<Vec<_>>().join(" ");
            reading(&painted(&lines, 5.), &view)
        };
        assert_eq!(read(5), Some(2));
        // Two lines or three can be the parts of a label.
        assert_eq!(read(3), None);
    }

    #[test]
    fn rows_that_are_no_table_are_one_text_with_the_lines_around_them() {
        // The blanks in two lines of the paragraph stand below each other.
        let lines = [
            (
                "The boats of the harbour stay in the dock until the ice",
                72.,
                700.,
            ),
            ("on the lake", 72., 687.),
            ("is gone and the pilots come back to it", 141., 687.),
            ("in the first", 72., 674.),
            ("days of a warm spring with the captains", 146., 674.),
            (
                "who keep a list of all boats that stay for the winter.",
                72.,
                661.,
            ),
        ];
        let (tables, text) = bodies(&painted(&lines, 5.));
        assert!(tables.is_empty());
        assert_eq!(text.len(), 1);
    }

    #[test]
    fn a_text_below_a_block_stays_below_it() {
        // Lines that begin no item have their place in the order in which they are painted.
        let first = [
            (
                "The boats stay in the harbour until one of these days:",
                72.,
                700.,
            ),
            ("Monday", 72., 674.),
            (
                "the end of the period in which the pilots have to",
                72.,
                648.,
            ),
            (
                "the day on which the captains give up the boats.",
                72.,
                622.,
            ),
        ];
        let second = [
            (
                "the day of the next meeting, at which the captains",
                110.,
                674.,
            ),
            ("can give the permission again;", 110., 661.),
            ("come back by the rules of the town; or", 110., 635.),
        ];
        let text = bodies(&painted(&[&first[..], &second].concat(), 5.)).1;
        let at = |start: &str| text.iter().position(|t| t.contains(start));
        assert!(
            at("the end of the period") < at("can give the permission"),
            "{text:?}"
        );
        assert!(
            at("give up the boats") < at("come back by the rules"),
            "{text:?}"
        );
    }
}
