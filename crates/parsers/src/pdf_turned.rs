//! The order in which the blocks of a page are read: whether its first view leaves it, and that view with
//! its blocks in the order of a better reading.
use super::compose::{Body, Part, displayed, text_of};
use super::paint;
use crate::pdf_sheet::Area;
use doctwill_core::letters::Letter;
use doctwill_pdf::geometry::Rect;
use std::{
    cell::OnceCell,
    collections::{HashMap, HashSet},
};

/// The white between two parts of a page that stand apart, in sizes of its text: more than two lines.
const BAND: f32 = 2.6;

/// Any white at all between the lines of two blocks, in sizes of the text.
const GAP: f32 = 0.3;

/// The height of a few lines, in sizes of the text of the page: three of them, or a large title.
const SHORT: f32 = 4.;

/// Titles above each other that stand together with the text below them.
const LINES: usize = 4;

/// Blocks above a border that are looked at for the lowest ones of the columns.
const LOWEST: usize = 64;

/// Lines that are looked at for the sides of a column.
const SIDES: usize = 64;

/// The strips into which a page is cut for a look at its columns.
const STRIPS: usize = 64;

/// What a page has beside its blocks.
pub(super) struct Page<'a> {
    /// The size of its text.
    pub body: f32,
    pub height: f32,
    /// The upright lines that it draws, and the sides of its boxes.
    pub sides: &'a dyn Fn() -> Vec<Area>,
}

/// A better order of a page than that of its first view.
pub(super) struct Better {
    /// The place of each part of the page as it was painted.
    pub places: Vec<usize>,
    /// The page as it was painted has a good order itself.
    pub painted: bool,
}

/// A better order of a page, if there is one: its view goes back up in a column of the page, or goes on
/// below a border before it has read what stands above, while the page as it was painted, `parts`, does
/// not. That a column at the side comes after the text is no fault. If the view goes back up, the page is
/// read as it was painted, unless that was row by row, which weaves its columns; else from one border to the
/// next, with the order of the view between them. Numbers that count up tell the order better than any place.
pub(super) fn better(parts: &[Part], view: &str, page: &Page) -> Option<Better> {
    let body = page.body;
    let level = places_of(parts);
    if !in_order(&level) {
        return None;
    }
    let texts: Vec<String> = parts.iter().map(text).collect();
    let begins = places_in(view, &texts, End::First);
    let edges = edges(parts, body);
    if goes_down(parts, &begins, &edges, page) {
        return None;
    }
    let heads = view.lines().filter(|line| line.starts_with('#'));
    let heads: HashSet<String> = heads.map(letters).collect();
    let mut blocks: Vec<Block> = parts.iter().map(|p| Block::of(p, &heads)).collect();
    let seen = seen(&texts, begins, &edges, &mut blocks, view);
    let floors = floors(&blocks, page);
    let these: Vec<(Rect, usize)> = (parts.iter().map(|p| p.rect))
        .zip(floors.iter().copied())
        .collect();
    let own = seen.iter().filter(|s| !s.goes_on);
    let order: Vec<usize> = own.map(|s| s.part).collect();
    let mut painted = order.clone();
    painted.sort_unstable();
    // How many blocks stand above one that comes before them, and how large they are: in the order of the
    // view, and in that in which the page was painted.
    let back = |blocks: &[(Rect, usize)]| {
        [&order, &painted].map(|order| {
            let blocks: Vec<(Rect, usize)> = order.iter().map(|i| blocks[*i]).collect();
            climbing(&blocks).fold((0, 0.), |(n, area), (r, _)| {
                (n + 1, area + r.width * r.height)
            })
        })
    };
    let (up, across) = (back(&level), back(&these));
    let worse = |[view, painted]: &[(usize, f32); 2]| {
        view.0 > (order.len() / 10).max(1) && painted.0 * 2 <= view.0 && painted.1 <= view.1
    };
    // No border parts two columns if a sentence goes on from below it to above it, from the foot of one of
    // them to the head of the next, or if the page as it was painted goes back above it half as often as well.
    let one_text =
        (seen.windows(2)).any(|two| two[1].goes_on && floors[two[0].part] > floors[two[1].part]);
    let no_border = one_text || (across[1].0 - up[1].0) * 2 >= across[0].0;
    // How often the page was painted back to the left without a border: once for each row across the columns.
    let inner = these.iter().zip(edges).filter(|(_, edge)| !edge);
    let inner: Vec<&(Rect, usize)> = inner.map(|(place, _)| place).collect();
    let rows = inner.windows(2).filter(|two| {
        let ((a, floor), (b, next)) = (two[0], two[1]);
        floor == next && b.x + b.width <= a.x
    });
    let woven = rows.count() * 7 > inner.len();
    let as_painted = worse(&up) && !woven;
    let ordered = as_painted || worse(&across) && !no_border;
    if !ordered || !in_order(&these) || falls(&text_of(parts)) > falls(view) {
        return None;
    }
    Some(Better {
        places: if as_painted {
            (0..parts.len()).collect()
        } else {
            floors
        },
        painted: !woven,
    })
}

/// A part of a page where its view has it.
#[derive(Debug, PartialEq)]
struct Seen {
    part: usize,
    /// It goes on with the sentence of the part before it, in one paragraph of the view.
    goes_on: bool,
}

/// A part of a page beside others.
struct Block {
    rect: Rect,
    /// It is a title, by its own look or in the view of the page.
    title: bool,
    /// Its text ends within a sentence.
    open: bool,
    /// The view of the page has it in one piece. Two titles that stand beside each other can be one line of
    /// the page as it was painted.
    known: bool,
    /// The view has its two ends apart from each other.
    torn: bool,
}

impl Block {
    fn of(part: &Part, heads: &HashSet<String>) -> Self {
        let (title, text) = match &part.body {
            Body::Heading(text, level) => (*level > 0, text.as_str()),
            Body::Text(text) => (false, text.as_str()),
            _ => (false, ""),
        };
        let head = || !heads.is_empty() && text.len() < 400 && heads.contains(&letters(text));
        let last = text.trim_end().chars().next_back();
        Self {
            rect: part.rect,
            title: title || head(),
            open: last.is_some_and(|c| c.is_letter_or_digit() || ",-‐‑–—".contains(c)),
            known: true,
            torn: false,
        }
    }
    fn top(&self) -> f32 {
        self.rect.y + self.rect.height
    }
    fn right(&self) -> f32 {
        self.rect.x + self.rect.width
    }
}

/// Whether a reading takes the text of a view into many more pieces, half as many again. Its own text is
/// no better then, whatever its order.
pub(super) fn shattered(parts: &[Part], view: &str) -> bool {
    let paragraphs = view.split("\n\n").filter(|b| !b.trim().is_empty());
    parts.len() * 2 > paragraphs.count() * 3
}

/// The letters and digits of a text, without its marks.
fn letters(text: &str) -> String {
    let text = displayed(text);
    text.chars().filter(|c| c.is_letter_or_digit()).collect()
}

/// The blocks of a view: its paragraphs, lists and tables, and each program whole, whatever empty lines it has.
fn blocks_of(view: &str) -> Vec<&str> {
    let (mut blocks, mut from, mut at) = (Vec::new(), 0, 0);
    let (mut code, mut table) = (false, false);
    for piece in view.split("\n\n") {
        at += piece.len();
        for line in piece.lines() {
            code ^= line.trim_start().starts_with("```");
            table = !code && (table || line.starts_with("<table")) && !line.ends_with("</table>");
        }
        if !code && !table {
            blocks.push(&view[from..at]);
            from = at + 2;
        }
        at += 2;
    }
    if from < view.len() {
        blocks.push(&view[from..]);
    }
    blocks
}

/// The view with its blocks in a better order, in which each part of the page as it was painted has its
/// place: a block goes to that of the part in which it begins, or of the first part that begins in it. What
/// is no text of its own there stays behind the block before it, a title before the next one. The same view
/// if its blocks are in this order: then it only goes on with a sentence below what stands between its two
/// pieces. None if many of its blocks are not found, or if many of them have two parts of the page that do
/// not follow each other.
pub(super) fn reordered(view: &str, parts: &[Part], places: &[usize], body: f32) -> Option<String> {
    let blocks = blocks_of(view);
    let texts: Vec<String> = blocks.iter().map(|b| letters(b)).collect();
    let named: Vec<String> = parts
        .iter()
        .map(|p| letters(&text_of(std::slice::from_ref(p))))
        .collect();
    // The text that holds a letter, by its place among all of them.
    let ends = |texts: &[String]| -> Vec<usize> {
        let mut end = 0;
        let ends = texts.iter().map(|text| {
            end += text.chars().count();
            end
        });
        ends.collect()
    };
    let (of_parts, of_blocks) = (ends(&named), ends(&texts));
    let holder = |ends: &[usize], at: usize| ends.partition_point(|end| *end <= at);
    let mut at: Vec<Option<usize>> = places_in(&named.concat(), &texts, End::First)
        .into_iter()
        .map(|at| at.map(|at| holder(&of_parts, at)))
        .collect();
    whole(&texts, &named, &mut at);
    let homes: Vec<Option<(usize, usize)>> = places_in(&texts.concat(), &named, End::First)
        .into_iter()
        .map(|at| at.map(|at| (holder(&of_blocks, at), at)))
        .collect();
    for (part, home) in homes.iter().enumerate() {
        if let Some((block, _)) = home {
            at[*block].get_or_insert(part);
        }
    }
    let few = |found: usize, all: usize| found <= (all / 10).max(1);
    let lost = at
        .iter()
        .zip(&texts)
        .filter(|(at, text)| at.is_none() && !text.is_empty());
    if !few(lost.count(), blocks.len()) {
        return None;
    }
    let mut next = None;
    for (at, block) in at.iter_mut().zip(&blocks).rev() {
        if at.is_none() && block.starts_with('#') {
            *at = next;
        }
        next = *at;
    }
    let mut last = 0;
    for at in &mut at {
        last = *at.get_or_insert(last);
    }
    // The line at the foot of the page stays at the end of the view, and the one at its head before all.
    let edges = edges(parts, body);
    let at_edge = |at: &&mut usize| edges.get(**at).copied().unwrap_or(false);
    let mut at: Vec<usize> = at.into_iter().flatten().collect();
    {
        at.iter_mut().take_while(at_edge).for_each(|at| *at = 0);
        at.iter_mut()
            .rev()
            .take_while(at_edge)
            .for_each(|at| *at = parts.len());
    }
    let mut order: Vec<usize> = (0..blocks.len()).collect();
    order.sort_by_key(|block| places.get(at[*block]).copied().unwrap_or(at[*block]));
    let mut rank = vec![0; blocks.len()];
    order
        .iter()
        .enumerate()
        .for_each(|(n, block)| rank[*block] = n);
    // The parts have to be in their order now, but for the fields of one table.
    let table = |block: usize| blocks[block].trim_start().starts_with(['|', '<']);
    let found = (homes.into_iter().zip(places))
        .zip(&edges)
        .filter(|(_, edge)| !**edge);
    let found = found.filter_map(|((home, place), _)| Some((home?, *place)));
    let found: Vec<((usize, usize), usize)> = found.collect();
    let apart = found.windows(2).filter(|two| {
        let (((a, from), place), ((b, to), next)) = (two[0], two[1]);
        place < next && (rank[a] > rank[b] || a == b && from > to && !table(a))
    });
    if !few(apart.count(), found.len()) {
        return None;
    }
    let blocks: Vec<&str> = order.into_iter().map(|block| blocks[block]).collect();
    Some(blocks.join("\n\n"))
}

/// An end of a text.
#[derive(Clone, Copy, PartialEq)]
enum End {
    First,
    Last,
}

/// Where one end of some texts stands in a view of the page: the place of the eighth letter of a text, or
/// of its last one. Letters that others have as well say nothing: then it is found by those next to them.
fn places_in(view: &str, texts: &[String], end: End) -> Vec<Option<usize>> {
    /// Groups of eight letters that are looked at.
    const GROUPS: usize = 4;
    let mut groups = vec![String::new(); GROUPS * texts.len()];
    for (text, groups) in texts.iter().zip(groups.chunks_mut(GROUPS)) {
        let letters: Vec<char> = match end {
            End::First => text.chars().take(GROUPS * paint::WINDOW).collect(),
            End::Last => text.chars().rev().take(GROUPS * paint::WINDOW).collect(),
        };
        for (group, letters) in groups
            .iter_mut()
            .zip(letters.as_chunks::<{ paint::WINDOW }>().0)
        {
            match end {
                End::First => group.extend(letters),
                End::Last => group.extend(letters.iter().rev()),
            }
        }
    }
    let found = paint::beginnings(&groups, view);
    let place = |groups: &[Option<usize>]| {
        let mut found = groups.iter().enumerate();
        let (n, at) = found.find_map(|(n, at)| Some((n * paint::WINDOW, (*at)?)))?;
        Some(if end == End::First {
            at.saturating_sub(n)
        } else {
            at + n
        })
    };
    found.chunks(GROUPS).map(place).collect()
}

/// Finds the texts that begin like others, or are too short to be found by their first letters: each is one
/// part of a page or a few that follow each other. Texts that are the same can take each other's places.
fn whole(texts: &[String], parts: &[String], at: &mut [Option<usize>]) {
    /// Letters of such a text, and parts.
    const LETTERS: usize = 64;
    const PARTS: usize = 8;
    let mut wanted: HashMap<&str, (Vec<usize>, Vec<usize>)> = HashMap::new();
    for (n, text) in texts.iter().enumerate() {
        if at[n].is_none() && !text.is_empty() && text.len() <= LETTERS {
            wanted.entry(text).or_default().0.push(n);
        }
    }
    let mut key = String::new();
    for from in 0..parts.len() {
        key.clear();
        for part in parts[from..].iter().take(PARTS) {
            if part.is_empty() || key.len() + part.len() > LETTERS {
                break;
            }
            key.push_str(part);
            if let Some((_, places)) = wanted.get_mut(key.as_str()) {
                places.push(from);
            }
        }
    }
    for (texts, places) in wanted.into_values().filter(|(a, b)| a.len() == b.len()) {
        texts
            .iter()
            .zip(places)
            .for_each(|(text, place)| at[*text] = Some(place));
    }
}

/// How many borders between two parts of a page stand above each block. A border is white from side to
/// side, through which no line goes on between two columns or around one of them. It is `BAND` times the
/// size of the text high where columns that reach over a third of the page begin on one line below it, or of
/// any height where a block below goes across the columns above. Any other white is a gap that the columns
/// have at the same height by chance, or one in a column that is longer than its neighbour. A row of titles
/// is no part of its own: what stands below each of them belongs to it. So do short lines at the head of two
/// texts beside each other, as on two pages of a book, if nothing goes across both of them. Columns of
/// running text above a border are one text, which goes on from the foot of one column at the head of the
/// next: two texts beside each other, as of a law in two languages, only have their paragraphs at the same
/// heights.
fn floors(blocks: &[Block], page: &Page) -> Vec<usize> {
    let all: Vec<&Block> = blocks.iter().collect();
    let Some(middle) = middle(blocks, page) else {
        return borders(&all, page);
    };
    // Two pages on one sheet, the left one first.
    let (left, right): (Vec<&Block>, Vec<&Block>) =
        all.into_iter().partition(|b| b.rect.x < middle);
    let mut floors = [borders(&left, page), borders(&right, page)];
    let below = floors[0].iter().max().map_or(0, |floor| floor + 1);
    floors[1].iter_mut().for_each(|floor| *floor += below);
    let [mut left, mut right] = floors.map(Vec::into_iter);
    let floor = |b: &Block| {
        if b.rect.x < middle {
            left.next()
        } else {
            right.next()
        }
    };
    blocks.iter().filter_map(floor).collect()
}

/// The middle of a sheet with two pages beside each other: its text is wider than the sheet is high, none of
/// its blocks goes across the white there, and each half has text over half of the height or more.
fn middle(blocks: &[Block], page: &Page) -> Option<f32> {
    let all = blocks.iter().map(|b| b.rect).reduce(|a, b| a.union(&b))?;
    let middle = all.x + all.width / 2.;
    let beside =
        |b: &Block| b.right() + page.body <= middle || b.rect.x >= middle + page.body || b.torn;
    let tall = |left: bool| {
        let half = blocks.iter().filter(|b| (b.rect.x < middle) == left);
        let (foot, top) = half.fold((f32::MAX, f32::MIN), |(foot, top), b| {
            (foot.min(b.rect.y), top.max(b.top()))
        });
        (top - foot) * 2. >= all.height
    };
    let two = all.width > page.height && blocks.iter().all(beside) && tall(true) && tall(false);
    two.then_some(middle)
}

/// The floors of one page.
fn borders(blocks: &[&Block], page: &Page) -> Vec<usize> {
    let body = page.body;
    let (top, foot) = (|i: &usize| blocks[*i].top(), |i: &usize| blocks[*i].rect.y);
    let mut tops: Vec<usize> = (0..blocks.len())
        .filter(|i| !upright(&blocks[*i].rect, body))
        .collect();
    let mut feet = tops.clone();
    tops.sort_by(|a, b| top(b).total_cmp(&top(a)));
    feet.sort_by(|a, b| foot(b).total_cmp(&foot(a)));
    // As many blocks as begin above the white end above it as well.
    let white = |n: usize| foot(&feet[n - 1]) - top(&tops[n]);
    let whites: Vec<usize> = (1..tops.len())
        .filter(|n| white(*n) >= GAP * body)
        .collect();
    let wide = |n: usize| white(n) >= BAND * body;
    // The first right end and the last left end: between them is the white of two columns or more.
    let wider = |(right, left): (f32, f32), i: &usize| {
        (right.min(blocks[*i].right()), left.max(blocks[*i].rect.x))
    };
    let between = |ends: &(f32, f32)| ends.0 <= ends.1;
    let across = |rows: &[usize], (right, left): (f32, f32)| {
        let mut rows = rows.iter().map(|i| &blocks[*i]);
        rows.any(|b| b.known && b.rect.x + body <= right && b.right() >= left + body)
    };
    let short = |i: &usize| blocks[*i].rect.height < SHORT * body;
    // Whether the lowest blocks above a border are texts beside each other of which none goes on.
    let texts = |feet: &[usize]| {
        let mut lowest: Vec<usize> = Vec::new();
        for i in feet.iter().rev().take(LOWEST) {
            let b = &blocks[*i];
            let free = |j: &usize| {
                blocks[*j].right() <= b.rect.x + body || blocks[*j].rect.x >= b.right() - body
            };
            if lowest.iter().all(free) {
                lowest.push(*i);
            }
        }
        let last = lowest
            .iter()
            .copied()
            .max_by(|i, j| blocks[*i].rect.x.total_cmp(&blocks[*j].rect.x));
        lowest.len() > 1
            && !lowest
                .iter()
                .any(|i| short(i) || blocks[*i].open && Some(*i) != last)
    };
    const NONE: (f32, f32) = (f32::MAX, f32::MIN);
    let reach = |(from, to): (f32, f32), i: &usize| {
        (from.min(blocks[*i].rect.x), to.max(blocks[*i].right()))
    };
    let (first, last) = tops.iter().fold(NONE, reach);
    // Whether a line between two columns, or a side of a box around one of them, goes on through a white.
    let held = OnceCell::new();
    let holds = |k: usize| {
        let whites_of = |side: &Area| {
            let from = whites.partition_point(|n| foot(&feet[*n - 1]) + body > side.y1);
            from..whites.partition_point(|n| top(&tops[*n]) - body >= side.y0)
        };
        let held = held.get_or_init(|| {
            let mut held = vec![false; whites.len()];
            let mut sides = (page.sides)();
            sides.retain(|side| !whites_of(side).is_empty());
            for side in sides.iter().take(SIDES) {
                let beside = blocks
                    .iter()
                    .filter(|b| b.rect.y < side.y1 && b.top() > side.y0);
                let (right, left) = beside.fold(NONE, |(right, left), b| {
                    (right.min(b.right()), left.max(b.rect.x))
                });
                if right <= side.x0 + GAP * body && left >= side.x0 - GAP * body {
                    held[whites_of(side)].fill(true);
                }
            }
            held
        });
        held[k]
    };
    let mut borders = Vec::new();
    let (mut from, mut above) = (0, NONE);
    for (k, &n) in whites.iter().enumerate() {
        above = tops[from..n].iter().fold(above, wider);
        from = n;
        // What stands below: up to the next white of this kind, and a title together with its text.
        let end = |k: usize| whites.get(k).map_or(tops.len(), |n| *n);
        let title = |k: &usize| tops[end(k - 1)..end(*k)].iter().all(|i| blocks[*i].title);
        let end = if wide(n) {
            let mut next = k + 1;
            while next < whites.len() && !wide(whites[next]) {
                next += 1;
            }
            end(next)
        } else {
            end((k + 1..k + LINES).find(|k| !title(k)).unwrap_or(k + 1))
        };
        let (low, high) = (foot(&feet[n - 1]), top(&tops[n]));
        let ends = || (feet[..n].iter().rev()).take_while(|i| foot(i) <= low + body);
        let begins = || tops[n..].iter().take_while(|i| top(i) >= high - body);
        // Columns, not two words of a picture: they reach over a third of the page.
        let level = || {
            let (from, to) = begins().fold(NONE, reach);
            wide(n) && between(&begins().fold(NONE, wider)) && (to - from) * 3. >= last - first
        };
        if !ends().all(|i| blocks[*i].title)
            && (between(&above) && across(&tops[n..end], above) || level() && !texts(&feet[..n]))
            && !holds(k)
        {
            borders.push(n);
            above = NONE;
        }
    }
    if let [n] = borders[..]
        && tops[..n].iter().all(short)
        && let ends = tops.iter().fold(NONE, wider)
        && between(&ends)
        && !across(&tops, ends)
    {
        borders.clear();
    }
    let borders: Vec<f32> = borders.iter().map(|n| top(&tops[*n])).collect();
    let floor = |b: &&Block| borders.partition_point(|border| *border >= b.top());
    blocks.iter().map(floor).collect()
}

/// Whether each part is a single line at the head or the foot of the page, above or below all of its text.
fn edges(parts: &[Part], body: f32) -> Vec<bool> {
    let top = |r: &Rect| r.y + r.height;
    let (head, foot) = parts.iter().fold((f32::MIN, f32::MAX), |(head, foot), p| {
        (head.max(top(&p.rect)), foot.min(p.rect.y))
    });
    let edge = BAND * body;
    let line = |r: &Rect| r.height <= 1.6 * body && (r.y >= head - edge || top(r) <= foot + edge);
    parts.iter().map(|p| line(&p.rect)).collect()
}

/// A line that is written upwards at the side of a page: it stands beside the floors of the page.
fn upright(rect: &Rect, body: f32) -> bool {
    rect.height > 2. * rect.width && rect.width <= 2. * body
}

/// The letters and digits of a part.
fn text(part: &Part) -> String {
    match &part.body {
        Body::Text(text) | Body::Heading(text, _) => letters(text),
        Body::Table(rows, _) => {
            let texts = rows.iter().flatten().flat_map(|v| v.chars());
            texts.filter(|c| c.is_letter_or_digit()).collect()
        }
        Body::Region(_) => String::new(),
    }
}

/// Whether a view of the page goes down it from block to block, but for one: a page of one column. Nothing
/// can be said against its order then, wherever columns and borders are. Not so for a sheet of two pages.
fn goes_down(parts: &[Part], begins: &[Option<usize>], edges: &[bool], page: &Page) -> bool {
    let all = parts.iter().map(|p| p.rect).reduce(|a, b| a.union(&b));
    if all.is_none_or(|all| all.width > page.height) {
        return false;
    }
    let mut found: Vec<(usize, usize)> = (begins.iter().enumerate())
        .filter(|(i, _)| !edges[*i])
        .filter_map(|(i, at)| Some(((*at)?, i)))
        .collect();
    found.sort_unstable();
    let mut low = f32::MAX;
    let above = found.iter().filter(|(_, i)| {
        let r = &parts[*i].rect;
        let top = r.y + r.height;
        let above = low <= if upright(r, page.body) { top } else { r.y };
        low = low.min(top);
        above
    });
    above.count() <= 1
}

/// The blocks in the order in which a view of the page has them, as far as they are found there in one
/// piece, which each of them is told. A single line at the head or the foot of the page does not count: a
/// running line can stand between two columns, and it is taken out later.
fn seen(
    texts: &[String],
    places: Vec<Option<usize>>,
    edges: &[bool],
    blocks: &mut [Block],
    view: &str,
) -> Vec<Seen> {
    /// Letters of a short text, and of what a view can have between the ends of any text.
    const LETTERS: usize = 100;
    // The last letters of a text stand where they belong, or in another block of the view.
    let ends = places_in(view, texts, End::Last);
    let mut end = 0;
    let paragraphs = view.split("\n\n").map(|paragraph| {
        end += letters(paragraph).chars().count();
        end
    });
    let paragraphs: Vec<usize> = paragraphs.collect();
    let paragraph = |at: usize| paragraphs.partition_point(|end| *end <= at);
    let lines: HashSet<String> = view.lines().map(letters).collect();
    for (i, block) in blocks.iter_mut().enumerate() {
        let n = texts[i].chars().count();
        // Links and marks have letters as well, but other paragraphs stand between two texts.
        let apart = |(from, to): (usize, usize)| {
            let one = paragraph(from) == paragraph(to);
            let most = if one { n.max(LETTERS) } else { paint::WINDOW };
            (from + n - paint::WINDOW).abs_diff(to) > most
        };
        block.torn = places[i].zip(ends[i]).is_some_and(apart);
        let short = (paint::WINDOW..=LETTERS).contains(&n);
        let lost = places[i].is_none() && short && !lines.contains(&texts[i]);
        block.known = !block.torn && !lost;
    }
    let mut found: Vec<(usize, usize)> = (places.iter().enumerate())
        .filter(|(i, _)| !edges[*i] && !blocks[*i].torn)
        .filter_map(|(i, at)| Some(((*at)?, i)))
        .collect();
    found.sort_unstable();
    let mut before = None;
    let found = found.into_iter().map(|(at, part)| {
        let here = Some(paragraph(at));
        let goes_on = before.replace((here, blocks[part].open)) == Some((here, true));
        Seen { part, goes_on }
    });
    found.collect()
}

/// How often the number before a line is smaller than the one before it: a list begins again, or its
/// items are out of their order. So are captions, whose numbers stand behind a word such as "Figure".
fn falls(text: &str) -> usize {
    /// The number before a line, and the word before that.
    fn number(line: &str) -> Option<(&str, u16)> {
        let line = line.trim_start_matches(['#', '*', '-', '(', ' ']);
        let (word, behind) = line.split_at(line.find(|c: char| !c.is_alphabetic())?);
        let behind = behind.trim_start_matches(['.', ' ', '\u{a0}']);
        let digits = behind.bytes().take_while(u8::is_ascii_digit).count();
        let ends = ['.', if word.is_empty() { ')' } else { ':' }];
        let listed = digits <= 3 && behind[digits..].starts_with(ends);
        let number = behind[..digits].parse().ok().filter(|_| listed)?;
        Some((word, number))
    }
    let mut last: HashMap<&str, u16> = HashMap::new();
    let numbers = text.lines().filter_map(number);
    let falls = numbers.filter(|(word, n)| last.insert(word, *n).is_some_and(|last| *n < last));
    falls.count()
}

/// The strips of a page, `STRIPS` from one end of the blocks to the other, that each block covers.
fn strips<'a>(
    blocks: &'a [(Rect, usize)],
    ends: fn(&Rect) -> (f32, f32),
) -> impl Iterator<Item = std::ops::Range<usize>> + 'a {
    let all = blocks.iter().map(move |(r, _)| ends(r));
    let (from, to) = (all.clone()).fold((f32::MAX, f32::MIN), |a, b| (a.0.min(b.0), a.1.max(b.1)));
    let strip = move |v: f32| ((v - from) / (to - from) * STRIPS as f32) as usize;
    all.map(move |(from, to)| {
        let first = strip(from).min(STRIPS - 1);
        first..strip(to).clamp(first, STRIPS - 1) + 1
    })
}

/// The blocks that stand above one that came before them in the same column, or on a floor above, whose
/// number each block has: two authors who stand beside each other are both read before the columns below a
/// band of white.
fn climbing(blocks: &[(Rect, usize)]) -> impl Iterator<Item = &(Rect, usize)> {
    let mut deepest = 0;
    // The lowest top of the blocks so far in each column.
    let mut low = [f32::MAX; STRIPS];
    let across = strips(blocks, |r| (r.x, r.x + r.width));
    let above = blocks
        .iter()
        .zip(across)
        .filter(move |((r, floor), strips)| {
            let low = &mut low[strips.clone()];
            let above = low.iter().any(|top| *top <= r.y) || *floor < deepest;
            deepest = deepest.max(*floor);
            let top = r.y + r.height;
            low.iter_mut().for_each(|low| *low = low.min(top));
            above
        });
    above.map(|(block, _)| block)
}

/// The places of the parts of a page, all on one floor.
pub(super) fn places_of(parts: &[Part]) -> Vec<(Rect, usize)> {
    parts.iter().map(|p| (p.rect, 0)).collect()
}

/// Whether the blocks go down the page in each of its columns, and the columns from the left to the
/// right, but for one block or a tenth of them. A producer can paint an article before the one above
/// it, or the right page of two before the left one, and only a view that looks at the places puts
/// them right.
pub(super) fn in_order(blocks: &[(Rect, usize)]) -> bool {
    // The left end of the last column.
    let mut last = [f32::MIN; STRIPS];
    let down = strips(blocks, |r| (r.y, r.y + r.height));
    let before = blocks.iter().zip(down).filter(|((r, _), strips)| {
        let last = &mut last[strips.clone()];
        let right = r.x + r.width;
        let beside = last.iter().filter(|left| **left >= right).count();
        last.iter_mut().for_each(|left| *left = left.max(r.x));
        beside * 2 >= last.len()
    });
    let most = (blocks.len() / 10).max(1);
    climbing(blocks).count() <= most && before.count() <= most
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(body: f32, height: f32) -> Page<'static> {
        Page {
            body,
            height,
            sides: &Vec::new,
        }
    }

    fn block(rect: Rect) -> Block {
        Block {
            rect,
            title: false,
            open: false,
            known: true,
            torn: false,
        }
    }

    fn part(text: &str, x: f32, y: f32) -> Part {
        Part {
            rect: Rect::new(x, y, 200., 12.),
            body: Body::Text(text.into()),
        }
    }

    #[test]
    fn the_blocks_of_a_page_go_down_each_column() {
        // The left edge and the bottom of blocks that are 200 points wide and 20 high.
        let view = |blocks: &[(f32, f32)], body: f32| {
            let rects: Vec<Rect> = blocks
                .iter()
                .map(|&(x, y)| Rect::new(x, y, 200., 20.))
                .collect();
            let blocks: Vec<_> = rects.iter().copied().map(block).collect();
            in_order(
                &rects
                    .into_iter()
                    .zip(floors(&blocks, &at(body, 792.)))
                    .collect::<Vec<_>>(),
            )
        };
        let page = |blocks: &[(f32, f32)]| view(blocks, f32::MAX);
        let columns = [
            (72., 700.),
            (72., 600.),
            (72., 500.),
            (320., 700.),
            (320., 600.),
        ];
        assert!(page(&columns));
        // A running head can be painted last, but not the first article after the second.
        assert!(page(&[&columns[..], &[(72., 740.)]].concat()));
        assert!(!page(&[(72., 500.), (72., 400.), (72., 700.), (72., 600.)]));
        // The right one of two columns is not read first. But a view that has a column at the side after
        // the text does not go back up in any column.
        let turned = [&columns[3..], &columns[..3]].concat();
        assert!(!page(&turned));
        let flat = |blocks: &[(f32, f32)]| {
            let rect = |&(x, y): &(f32, f32)| (Rect::new(x, y, 200., 20.), 0);
            blocks.iter().map(rect).collect::<Vec<_>>()
        };
        assert_eq!(climbing(&flat(&turned)).count(), 0);
        assert_eq!(
            climbing(&flat(&[(72., 500.), (72., 700.), (72., 600.)])).count(),
            2
        );
        assert!(page(&[]));
        // The second author stands above the band of white, beside the first one.
        let (first, second) = ([(72., 725.), (72., 700.)], [(320., 725.), (320., 700.)]);
        let (left, right) = ([(72., 640.), (72., 615.)], [(320., 640.), (320., 615.)]);
        let columns_first = [first, left, second, right].concat();
        let below = [&[(196., 760.)], &columns_first[..]].concat();
        assert!(page(&below) && view(&below, 41. / BAND));
        assert!(!view(&below, 39. / BAND));
        // But without a line across both of them they are two pages of a book.
        assert!(view(&columns_first, 39. / BAND));
        assert!(view(&[first, second, left, right].concat(), 10.));
        // Where the columns do not begin on one line, the white is in both by chance.
        let (left, right) = ([(72., 600.), (72., 575.)], [(320., 580.), (320., 555.)]);
        let long = [&first[..], &[(72., 675.)], &left, &second, &right].concat();
        assert!(view(&long, 10.));
        // Nor is a gap in the one column that goes on below its neighbour.
        let gap = [
            (72., 725.),
            (72., 700.),
            (72., 675.),
            (72., 600.),
            (72., 575.),
        ];
        assert!(view(
            &[&gap[..], &[(320., 725.), (320., 690.)]].concat(),
            10.
        ));
    }

    #[test]
    fn a_border_parts_what_stands_above_it_from_what_stands_below() {
        let of = |rects: &[(f32, f32, f32, f32)]| -> Vec<Block> {
            rects
                .iter()
                .map(|&(x, y, w, h)| block(Rect::new(x, y, w, h)))
                .collect()
        };
        // A headline across the columns, however little white it has.
        let mut page = of(&[
            (72., 600., 200., 90.),
            (320., 590., 200., 100.),
            (72., 570., 448., 16.),
            (72., 450., 200., 116.),
            (320., 450., 200., 116.),
        ]);
        assert_eq!(floors(&page, &at(10., 792.)), [0, 0, 1, 1, 1]);
        // It can be a line that was joined from two columns, which the view has apart.
        page[2].known = false;
        assert_eq!(floors(&page, &at(10., 792.)), [0; 5]);
        // Titles beside each other belong to what stands below them.
        let mut page = of(&[
            (72., 700., 448., 20.),
            (72., 640., 90., 12.),
            (320., 640., 90., 12.),
            (72., 500., 200., 100.),
            (320., 500., 200., 100.),
        ]);
        assert_eq!(floors(&page, &at(10., 792.)), [0, 1, 1, 2, 2]);
        page[1..3].iter_mut().for_each(|b| b.title = true);
        assert_eq!(floors(&page, &at(10., 792.)), [0, 1, 1, 1, 1]);
        // A law in two languages: neither of the texts above the white goes on.
        let mut page = of(&[
            (72., 600., 200., 100.),
            (320., 610., 200., 90.),
            (72., 480., 200., 80.),
            (320., 460., 200., 100.),
        ]);
        assert_eq!(floors(&page, &at(10., 792.)), [0; 4]);
        page[0].open = true;
        assert_eq!(floors(&page, &at(10., 792.)), [0, 0, 1, 1]);
        // A line between the columns holds each of them together, if it does not end at the white. One at the
        // side of the page does not.
        for (x0, y0, line) in [
            (295., 460., [0; 4]),
            (295., 565., [0, 0, 1, 1]),
            (525., 460., [0, 0, 1, 1]),
        ] {
            let (x1, y1) = (x0, 700.);
            let sides = || vec![Area { x0, y0, x1, y1 }];
            let ruled = Page {
                sides: &sides,
                ..at(10., 792.)
            };
            assert_eq!(floors(&page, &ruled), line);
        }
        // A line that is written upwards at the side hides no white.
        page.push(block(Rect::new(40., 500., 12., 180.)));
        assert_eq!(floors(&page, &at(10., 792.)), [0, 0, 1, 1, 0]);
        // Two words of a picture are no columns.
        page.truncate(4);
        page[3].rect = Rect::new(140., 460., 60., 100.);
        page[2].rect.width = 60.;
        assert_eq!(floors(&page, &at(10., 792.)), [0; 4]);
        // Two pages on one sheet.
        let mut page = of(&[
            (40., 400., 320., 100.),
            (440., 400., 320., 100.),
            (40., 200., 320., 160.),
            (440., 200., 320., 160.),
        ]);
        page[0].open = true;
        assert_eq!(floors(&page, &at(10., 792.)), [0, 0, 1, 1]);
        assert_eq!(floors(&page, &at(10., 612.)), [0, 1, 0, 1]);
        // A few words at the head of the right half are no page.
        page.truncate(3);
        page[1].rect.height = 12.;
        assert_eq!(floors(&page, &at(10., 612.)), [0; 3]);
        assert!(floors(&[], &at(10., 792.)).is_empty());
    }

    #[test]
    fn a_running_line_between_the_columns_is_no_fault_of_a_view() {
        let texts = [
            "The first column begins here",
            "Below it stands more text",
            "The second column goes on",
            "Page foot of the journal",
        ];
        let places = [(72., 600.), (72., 500.), (320., 560.), (72., 60.)];
        let parts: Vec<Part> = texts
            .iter()
            .zip(places)
            .map(|(text, (x, y))| part(text, x, y))
            .collect();
        let look = |view: &str| {
            let heads = HashSet::new();
            let mut blocks: Vec<Block> = parts.iter().map(|p| Block::of(p, &heads)).collect();
            let texts: Vec<String> = parts.iter().map(text).collect();
            let begins = places_in(view, &texts, End::First);
            let seen = seen(&texts, begins, &edges(&parts, 10.), &mut blocks, view);
            let known: Vec<bool> = blocks.iter().map(|b| b.known).collect();
            (seen, known)
        };
        let view = [texts[0], texts[1], texts[3], texts[2]].join("\n\n");
        // The highest and the lowest lines do not count, a text that the view has twice neither.
        let alone = |part: usize| Seen {
            part,
            goes_on: false,
        };
        assert_eq!(look(&view).0, [alone(1), alone(2)]);
        assert_eq!(look(&format!("{view}\n\n{}", texts[1])).0, [alone(2)]);
        // Nor does a line whose two halves stand far from each other in the view.
        let halves = format!(
            "Below it stands\n\n{}\n\nmore text\n\n{view}",
            "Another text ".repeat(12)
        );
        let halves = halves.replace(texts[1], "");
        assert_eq!(
            look(&halves),
            (vec![alone(2)], vec![true, false, true, true])
        );
        // The second column goes on with the sentence of the first one.
        let one = format!("{} {}\n\n{}", texts[1], texts[2], texts[3]);
        assert_eq!(
            look(&one).0,
            [
                alone(1),
                Seen {
                    part: 2,
                    goes_on: true
                }
            ]
        );
        // Items that count up are in order, whatever stands between them.
        let menu = "01. Rolls\n\n02. Soup\n\n- 03. Rice\n\n(4) Tea\n\n5 cups";
        assert_eq!(falls(menu), 0);
        let across = "1) Rolls\n\n4) Tea\n\n**2.** Soup\n\n3) Rice\n\n1999. A year";
        assert_eq!(falls(across), 1);
        assert_eq!(
            falls("Figure 1: A mill\n\nTable 3: Mills\n\nFigure 2. A road\n\nTable 2: Roads"),
            1
        );
    }

    #[test]
    fn the_blocks_of_a_view_go_to_the_places_of_a_better_order() {
        let texts = [
            "Two mills stand by the river",
            "Yes",
            "No",
            "The road goes on to the north",
            "Yes",
            "No",
            "Nobody has seen the old bridge",
        ];
        let parts: Vec<Part> = texts
            .iter()
            .enumerate()
            .map(|(n, text)| part(text, 72., 700. - 40. * n as f32))
            .collect();
        let places: Vec<usize> = (0..parts.len()).collect();
        let view = "# Two mills stand by the river\n\nYes\n\nNo\n\nNobody has seen the old bridge\n\n# The road goes on to the north\n\nYes\n\nNo";
        let better = "# Two mills stand by the river\n\nYes\n\nNo\n\n# The road goes on to the north\n\nYes\n\nNo\n\nNobody has seen the old bridge";
        assert_eq!(
            reordered(view, &parts, &places, 10.).as_deref(),
            Some(better)
        );
        assert_eq!(
            reordered(better, &parts, &places, 10.).as_deref(),
            Some(better)
        );
        // A program keeps its empty lines, and what is found nowhere stays behind the block before it.
        let more = format!("{view}\n\n```\na = 1\n\nb = 2\n```");
        assert_eq!(
            reordered(&more, &parts, &places, 10.),
            Some(better.replace("No\n\nNobody", "No\n\n```\na = 1\n\nb = 2\n```\n\nNobody"))
        );
        // Two blocks of three are no text of this page.
        assert!(
            reordered(
                "Nothing of this\n\nis on the page\n\nYes and no and yes",
                &parts,
                &places,
                10.
            )
            .is_none()
        );
    }
}
