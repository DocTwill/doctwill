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
    ops::Range,
};

/// A band of white can separate two articles or divide both columns
/// of one. Two unfinished sentences followed by their two continuations
/// reveal a wrong reading. Check the original lines, since a reading can
/// already have joined the end of one panel to the start of another.
pub(super) fn articles(
    spans: &[doctwill_pdf::layout::TextSpan],
    view: &str,
    painted: Option<&[Part]>,
) -> Option<String> {
    use doctwill_pdf::layout::TextSpan;
    if !(8..=512).contains(&spans.len()) || view.contains(['|', '\t']) || view.contains("<table") {
        return None;
    }
    // A row of two blocks of plain prose, with level first lines,
    // aligned left edges and a clear gutter between the two blocks.
    let panels = |runs: &[&TextSpan]| {
        if runs.len() < 4 {
            return None;
        }
        let em = runs[0].font_size;
        let x = runs[0].bbox.x;
        let y = runs[0].bbox.y;
        let right = runs[1].bbox.x;
        if right - x < 5. * em || (runs[1].bbox.y - y).abs() > 0.3 * em {
            return None;
        }
        let mut columns = [Vec::new(), Vec::new()];
        let mut last = [None, None];
        for s in runs {
            let r = s.bbox;
            let col = usize::from(r.x > x + em);
            let left = if col == 0 { x } else { right };
            if s.rotation_degrees != 0.
                || s.wmode != 0
                || (s.font_size - em).abs() > 0.1 * em
                || (r.x - left).abs() > em
                || col == 0 && r.right() + 0.5 * em > right
                || last[col].is_some_and(|y| !(0.7..1.8).contains(&((y - r.y) / em)))
            {
                return None;
            }
            last[col] = Some(r.y);
            columns[col].push(s.text.trim());
        }
        if columns.iter().any(|c| c.len() < 2) {
            return None;
        }
        let words = columns.map(|c| c.join(" "));
        words
            .iter()
            .all(|s| s.split_whitespace().nth(5).is_some())
            .then_some((x, right, em, words))
    };
    let mut runs: Vec<_> = spans.iter().filter(|s| !s.text.trim().is_empty()).collect();
    runs.sort_by(|a, b| {
        b.bbox
            .y
            .total_cmp(&a.bbox.y)
            .then(a.bbox.x.total_cmp(&b.bbox.x))
    });
    let near =
        |a: &&TextSpan, b: &&TextSpan| a.bbox.y - b.bbox.y < 1.8 * a.font_size.min(b.font_size);
    let mut bands = runs.chunk_by(near).map(panels).peekable();
    let mut tested = 0;
    fn following<'a>(line: &'a str, next: &str) -> Option<&'a str> {
        line.strip_prefix(char::is_whitespace)?
            .trim_start()
            .strip_prefix(next)
    }
    while let Some(top) = bands.next() {
        let (Some((x, right, em, [a, b])), Some(Some((u, v, size, [c, d])))) = (top, bands.peek())
        else {
            continue;
        };
        if (x - u).abs() > em || (right - v).abs() > em || (em - size).abs() > 0.1 * em {
            continue;
        }
        let open = |s: &str| s.starts_with(char::is_uppercase) && s.ends_with(char::is_lowercase);
        let rest = |s: &str| s.starts_with(char::is_lowercase) && super::compose::ends_sentence(s);
        if !open(&a) || !rest(d) {
            continue;
        }
        let (other, continuation) = if open(c) && rest(&b) {
            (c, &b)
        } else if open(&b) && rest(c) {
            (&b, c)
        } else {
            continue;
        };
        tested += 1;
        if tested > 8 {
            break;
        }
        let page;
        let text = if let Some(parts) = painted {
            if parts.iter().any(|part| part.text().is_none()) {
                return None;
            }
            page = super::compose::Better::written(parts);
            &page
        } else {
            view
        };
        // Move only complete, literal text with whitespace at each seam.
        // The first and last panels and all surrounding markup stay put.
        let Some((before, tail)) = text.split_once(&a) else {
            continue;
        };
        let Some(tail) = following(tail, other).and_then(|s| following(s, continuation)) else {
            continue;
        };
        if let Some(tail) = following(tail, d) {
            return Some(format!(
                "{before}{a}\n\n{continuation}\n\n{other}\n\n{d}{tail}"
            ));
        }
    }
    None
}

/// The white between two parts of a page that stand apart, in sizes of its text: more than two lines.
const BAND: f32 = 2.6;

/// Any white at all between the lines of two blocks, in sizes of the text.
const GAP: f32 = 0.3;

/// The height of a few lines, in sizes of the text of the page: three of them, or a large title.
const SHORT: f32 = 4.;

/// The area of a word of about ten letters, in squares of the size of the text. The number of a drawing
/// that comes after the text beside it is less.
const WORD: f32 = 5.;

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
/// read as it was painted, unless that was row by row, which weaves its columns, or has two titles in one
/// line; else from one border to the next, with the order of the view between them. Columns of which each
/// goes on for itself keep that of the view. Numbers that count up tell the order better than any place: the
/// page is read as it was painted if its items count up there and not in the view.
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
    let level_of = |line: &str| line.bytes().take_while(|c| *c == b'#').count();
    let heads: HashMap<String, usize> = heads.map(|l| (letters(l), level_of(l))).collect();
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
        view.0 > (order.len() / 10).max(1)
            && view.1 >= WORD * body * body
            && painted.0 * 2 <= view.0
            && painted.1 <= view.1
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
    let rows = rows.count();
    let woven = rows * 7 > inner.len();
    // Columns of which each goes on for itself, and two titles beside each other: a painting that goes from
    // one side to the other says nothing about what belongs together there.
    let alone = rows > 0 && go_on(&blocks, &floors, body);
    let titled = titles_beside(&blocks, &texts, &heads);
    let by_borders = worse(&across) && !no_border && !alone;
    let as_painted = worse(&up) && !woven && !alone && !(titled && by_borders)
        || counts_up(&text_of(parts), view);
    let ordered = as_painted || by_borders;
    if !ordered || !in_order(&these) || falls(&text_of(parts)) > falls(view) {
        return None;
    }
    Some(Better {
        places: if as_painted {
            (0..parts.len()).collect()
        } else {
            floors
        },
        painted: !woven && !titled,
    })
}

/// Whether a line of the page as it was painted is two titles of its view, which stand beside each other.
fn titles_beside(blocks: &[Block], texts: &[String], heads: &HashMap<String, usize>) -> bool {
    /// Lines that are looked at, and the letters of one.
    const LINES: usize = 64;
    const LETTERS: usize = 200;
    let torn = blocks
        .iter()
        .zip(texts)
        .filter(|(b, text)| b.torn && text.len() < LETTERS);
    let two = |text: &str| {
        let mut cuts = text.char_indices().skip(1);
        cuts.any(|(at, _)| heads.contains_key(&text[..at]) && heads.contains_key(&text[at..]))
    };
    !heads.is_empty() && torn.take(LINES).any(|(_, text)| two(text))
}

/// Whether two columns beside each other go on across the borders of a page: in one of them a larger title
/// stands below the text of a smaller one. A card has its largest title at its head. Titles in such columns
/// stand at the same height by chance, and each column is a text of its own.
fn go_on(blocks: &[Block], floors: &[usize], body: f32) -> bool {
    /// Titles that are looked at.
    const TITLES: usize = 64;
    let below = |a: &Block, b: &Block| a.rect.x + body < b.right() && b.rect.x + body < a.right();
    let titles = (0..blocks.len()).filter(|i| blocks[*i].level > 0);
    let titles: Vec<usize> = titles.take(TITLES).collect();
    let on = |i: usize| {
        let same = blocks.iter().zip(floors);
        same.filter(move |(_, floor)| **floor == floors[i])
            .map(|(b, _)| b)
    };
    // The titles that have a text beside them, not only below them.
    let beside = |i: &&usize| {
        let title = &blocks[**i];
        on(**i).any(|b| !below(title, b) && b.rect.y < title.top() && b.top() > title.rect.y)
    };
    let small: Vec<usize> = titles.iter().filter(beside).copied().collect();
    titles.iter().any(|&i| {
        let title = &blocks[i];
        if !small.iter().any(|s| blocks[*s].level > title.level) || on(i).all(|b| below(title, b)) {
            return false;
        }
        // The text right above it.
        let texts =
            on(i).filter(|b| b.level == 0 && below(title, b) && b.rect.y + body >= title.top());
        let text = texts.min_by(|a, b| a.rect.y.total_cmp(&b.rect.y));
        text.is_some_and(|text| {
            small.iter().any(|&s| {
                let smaller = &blocks[s];
                floors[s] == floors[i]
                    && smaller.level > title.level
                    && below(title, smaller)
                    && smaller.rect.y + body >= text.top()
            })
        })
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
    /// Its level as a heading of the view, 1 for the largest one, or 0.
    level: usize,
    /// It can be one: a title, or a text all in bold letters, that ends without a stop.
    names: bool,
    /// Its text ends within a sentence.
    open: bool,
    /// Its text begins with a small letter.
    small: bool,
    /// The view of the page has it in one piece. Two titles that stand beside each other can be one line of
    /// the page as it was painted.
    known: bool,
    /// The view has its two ends apart from each other.
    torn: bool,
}

impl Block {
    fn of(part: &Part, heads: &HashMap<String, usize>) -> Self {
        let (title, text) = match &part.body {
            Body::Heading(text, level) => (*level > 0, text.as_str()),
            Body::Text(text) => (false, text.as_str()),
            _ => (false, ""),
        };
        let level = if heads.is_empty() || text.len() >= 400 {
            0
        } else {
            heads.get(&letters(text)).copied().unwrap_or_default()
        };
        let last = text.trim_end().chars().next_back();
        let title = title || level > 0;
        let bold = text
            .trim_end()
            .strip_prefix("**")
            .and_then(|text| text.strip_suffix("**"));
        let name = bold
            .filter(|text| !text.contains("**"))
            .or(title.then_some(text));
        Self {
            rect: part.rect,
            title,
            level,
            names: name
                .is_some_and(|name| !name.trim_end().ends_with(['.', ',', ';', ':', '?', '!'])),
            open: last.is_some_and(|c| c.is_letter_or_digit() || ",-‐‑–—".contains(c)),
            small: (text.chars().find(|c| c.is_letter_or_digit())).is_some_and(char::is_lowercase),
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
/// is no text of its own there stays behind the block before it, a title before the next one. The items of a
/// list go to their places one by one, and stay a list where they still follow each other. The same view
/// if its blocks are in this order: then it only goes on with a sentence below what stands between its two
/// pieces. None if many of its blocks are not found, or if many of them have two parts of the page that do
/// not follow each other.
pub(super) fn reordered(view: &str, parts: &[Part], places: &[usize], body: f32) -> Option<String> {
    let (mut blocks, mut listed) = (Vec::new(), Vec::new());
    for block in blocks_of(view) {
        let items = items_of(block);
        listed.extend((0..items.len()).map(|n| n > 0));
        blocks.extend(items);
    }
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
    let mut text = String::with_capacity(view.len());
    let mut before = None;
    for block in order {
        let list = listed[block] && before == Some(block - 1);
        if before.is_some() {
            text.push_str(if list { "\n" } else { "\n\n" });
        }
        text.push_str(blocks[block]);
        before = Some(block);
    }
    Some(text)
}

/// The items of a list, each with the lines that belong to it. Any other block is one.
fn items_of(block: &str) -> Vec<&str> {
    let item = |line: &str| {
        let digits = line.bytes().take_while(u8::is_ascii_digit).count();
        line.starts_with("- ") || digits > 0 && line[digits..].starts_with(". ")
    };
    let (mut items, mut from, mut at) = (Vec::new(), 0, 0);
    if item(block) {
        for line in block.split_inclusive('\n') {
            if at > from && item(line) {
                items.push(block[from..at].trim_end_matches('\n'));
                from = at;
            }
            at += line.len();
        }
    }
    items.push(&block[from..]);
    items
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
/// part of a page or a few that follow each other. Of texts that are the same, each is the one that stands on
/// the page beside the text before it or behind it, as the lines of cards do. What is left takes the places
/// that are left.
fn whole(texts: &[String], parts: &[String], at: &mut [Option<usize>]) {
    /// Letters of such a text, and parts.
    const LETTERS: usize = 64;
    const PARTS: usize = 8;
    // The texts that are the same, and where they begin and end among the parts.
    type Group = (Vec<usize>, Vec<Range<usize>>);
    let mut wanted: HashMap<&str, Group> = HashMap::new();
    for (n, text) in texts.iter().enumerate() {
        if at[n].is_none() && !text.is_empty() && text.len() <= LETTERS {
            wanted.entry(text).or_default().0.push(n);
        }
    }
    let mut key = String::new();
    for from in 0..parts.len() {
        key.clear();
        for (n, part) in parts[from..].iter().take(PARTS).enumerate() {
            if part.is_empty() || key.len() + part.len() > LETTERS {
                break;
            }
            key.push_str(part);
            if let Some((_, places)) = wanted.get_mut(key.as_str()) {
                places.push(from..from + n + 1);
            }
        }
    }
    let mut same = vec![None; texts.len()];
    let (mut begins, mut ends) = (HashMap::new(), HashMap::new());
    let groups = wanted.into_values().filter(|(a, b)| a.len() == b.len());
    let mut groups: Vec<Group> = groups.collect();
    for (n, (texts, places)) in groups.iter().enumerate() {
        if let ([text], [place]) = (&texts[..], &places[..]) {
            at[*text] = Some(place.start);
            continue;
        }
        for (text, place) in texts.iter().zip(places) {
            same[*text] = Some(n);
            begins.insert((n, place.start), place.start);
            ends.insert((n, place.end), place.start);
        }
    }
    // Where the part behind a text begins.
    let behind = |text: usize, from: usize| {
        let mut left = texts[text].len();
        let shorter = parts[from..].iter().take(LETTERS).take_while(|part| {
            let more = left > 0;
            left = left.saturating_sub(part.len());
            more
        });
        from + shorter.count()
    };
    let mut taken = HashSet::new();
    for n in 1..texts.len() {
        if let (Some(group), Some(before)) = (same[n], at[n - 1])
            && let Some(place) = begins.get(&(group, behind(n - 1, before)))
            && taken.insert(*place)
        {
            at[n] = Some(*place);
        }
    }
    for n in (1..texts.len()).rev() {
        if let (Some(group), None, Some(next)) = (same[n - 1], at[n - 1], at[n])
            && let Some(place) = ends.get(&(group, next))
            && taken.insert(*place)
        {
            at[n - 1] = Some(*place);
        }
    }
    for (texts, places) in &mut groups {
        texts.retain(|text| at[*text].is_none());
        places.retain(|place| !taken.contains(&place.start));
        for (text, place) in texts.iter().zip(places) {
            at[*text] = Some(place.start);
        }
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
/// heights. And no border parts a line from the next one if the sentence goes on there. A title at the foot
/// of a column goes below the border, to its text.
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
    // Whether a sentence goes on through a white, from a line right above it to the next one below.
    let sentence = |feet: &[usize], tops: &[usize]| {
        let low = feet.last().map_or(0., foot);
        let last = feet.iter().rev().take_while(|i| foot(i) <= low + body);
        last.take(LOWEST).filter(|i| blocks[**i].open).any(|i| {
            let a = blocks[*i];
            let below = |i: &&usize| {
                let b = blocks[**i];
                b.rect.x + body < a.right() && a.rect.x + body < b.right()
            };
            let next = tops.iter().take(LOWEST).find(below).map(|i| blocks[*i]);
            next.is_some_and(|b| {
                b.small && a.rect.y - b.top() < 1.5 * body && (a.rect.x - b.rect.x).abs() < body
            })
        })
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
            && !sentence(&feet[..n], &tops[n..])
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
    let mut floors: Vec<usize> = blocks.iter().map(floor).collect();
    if !borders.is_empty() {
        headed(blocks, &mut floors, body);
    }
    floors
}

/// Puts a title that is the last line of its column above a border below that border, where its column goes
/// on: no column ends with a title, but a picture can stand between it and its text. It has running text
/// above it and below it, and another column beside it. The name of an author has none above it.
fn headed(blocks: &[&Block], floors: &mut [usize], body: f32) {
    let running = |b: &Block| b.rect.height >= SHORT * body;
    let last = |&i: &usize| {
        let title = blocks[i];
        let on = |floor: usize| {
            let others = blocks.iter().zip(&*floors).enumerate();
            others
                .filter(move |(j, (_, at))| *j != i && **at == floor)
                .map(|(_, (b, _))| *b)
        };
        let own = |b: &&Block| b.rect.x + body < title.right() && title.rect.x + body < b.right();
        let floor = floors[i];
        on(floor).any(|b| !own(&b))
            && on(floor).filter(own).any(running)
            && on(floor)
                .filter(own)
                .all(|b| b.rect.y + body / 2. >= title.top())
            && on(floor + 1).any(|b| running(b) && (b.rect.x - title.rect.x).abs() < body)
    };
    let titles = (0..blocks.len()).filter(|i| {
        let b = blocks[*i];
        b.names && b.rect.height <= 1.6 * body
    });
    let titles: Vec<usize> = titles.take(LOWEST).filter(last).collect();
    titles.into_iter().for_each(|i| floors[i] += 1);
}

/// Whether each part is a single line at the head or the foot of the page, above or below all of its text,
/// or an entry of two lines beside such lines at the foot, as a bar with the chapters of a report has it.
fn edges(parts: &[Part], body: f32) -> Vec<bool> {
    let top = |r: &Rect| r.y + r.height;
    let (head, foot) = parts.iter().fold((f32::MIN, f32::MAX), |(head, foot), p| {
        (head.max(top(&p.rect)), foot.min(p.rect.y))
    });
    let edge = BAND * body;
    let line = |r: &Rect| r.height <= 1.6 * body && (r.y >= head - edge || top(r) <= foot + edge);
    let lines = parts
        .iter()
        .map(|p| &p.rect)
        .filter(|r| line(r) && top(r) <= foot + edge);
    let bar = lines.map(top).reduce(f32::max);
    let within = |r: &Rect| bar.is_some_and(|bar| top(r) <= bar + 1.);
    parts
        .iter()
        .map(|p| line(&p.rect) || within(&p.rect))
        .collect()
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
    let shown = OnceCell::new();
    // How many letters of a text the view has one behind the other, from its first ones on.
    let along = |text: &str, from: usize| {
        let all = || -> Vec<char> { view.chars().filter(|c| c.is_letter_or_digit()).collect() };
        let shown = shown.get_or_init(all).iter();
        let own = shown.skip((from + 1).saturating_sub(paint::WINDOW));
        own.zip(text.chars()).take_while(|(a, b)| **a == *b).count()
    };
    for (i, block) in blocks.iter_mut().enumerate() {
        let n = texts[i].chars().count();
        // Links and marks have letters as well, but other paragraphs stand between two texts.
        let apart = |(from, to): (usize, usize)| {
            let one = paragraph(from) == paragraph(to);
            let most = if one { n.max(LETTERS) } else { paint::WINDOW };
            (from + n - paint::WINDOW).abs_diff(to) > most
        };
        // Its end can have the letters of others, as "in the pool" has. Then it is torn if the view goes
        // another way behind more than half of it: the last line of a paragraph and a caption beside it
        // are one line of the page. A name before its text is short.
        let ends_alone = |from: usize| {
            let same = along(&texts[i], from);
            same * 2 > n && same + paint::WINDOW <= n
        };
        block.torn = match (places[i], ends[i]) {
            (Some(from), Some(to)) => apart((from, to)),
            (Some(from), None) => ends_alone(from),
            _ => false,
        };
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

/// The items of a text that begin a line, and how many of them have the next number or letter after the one
/// before them, as "(b)" behind "(a)".
fn items(text: &str) -> (usize, usize) {
    /// The kind of an item, digits or letters and the signs around them, and its place in the count.
    fn item(line: &str) -> Option<((bool, bool, char), u32)> {
        let line = line.trim_start_matches(['#', '*', '-', ' ']);
        let (open, line) = match line.strip_prefix('(') {
            Some(line) => (true, line),
            None => (false, line),
        };
        let digits = line.bytes().take_while(u8::is_ascii_digit).count();
        let letter = line.chars().next().filter(char::is_ascii_lowercase);
        let (number, rest) = match (digits, letter) {
            (1..=3, _) => (line[..digits].parse().ok()?, &line[digits..]),
            (0, Some(letter)) => (u32::from(letter), &line[1..]),
            _ => return None,
        };
        let close = rest.chars().next().filter(|c| ".)".contains(*c))?;
        let ends = !rest[1..].starts_with(char::is_alphanumeric);
        ends.then_some(((digits == 0, open, close), number))
    }
    let items: Vec<_> = text.lines().filter_map(item).collect();
    let next = items
        .windows(2)
        .filter(|two| two[0].0 == two[1].0 && two[1].1 == two[0].1 + 1);
    (items.len(), next.count())
}

/// Whether the page as it was painted has fewer labels right before the text beside them than its view: a
/// scan can hold all numbers of the articles of a law first, and then their texts. A label is a short line,
/// and running text begins at its height, on its right.
pub(super) fn parts_labels(parts: &[Part], view: &str, body: f32) -> bool {
    /// Letters of a label, and the least of a running text.
    const LETTERS: usize = 40;
    let texts: Vec<String> = parts.iter().map(text).collect();
    let count = |i: usize| texts[i].chars().count();
    let top = |i: usize| parts[i].rect.y + parts[i].rect.height;
    let mut rows: Vec<usize> = (0..parts.len()).collect();
    rows.sort_by(|a, b| top(*b).total_cmp(&top(*a)));
    let beside = |at: usize| {
        let label = rows[at];
        let rect = &parts[label].rect;
        let level = |i: &&usize| (top(**i) - top(label)).abs() <= 0.6 * body;
        let before = rows[..at].iter().rev().take(LOWEST).take_while(level);
        let behind = rows[at + 1..].iter().take(LOWEST).take_while(level);
        let right = before
            .chain(behind)
            .filter(|i| parts[**i].rect.x >= rect.x + rect.width);
        right.min_by(|a, b| parts[**a].rect.x.total_cmp(&parts[**b].rect.x))
    };
    let labels = (0..rows.len()).filter(|at| {
        let i = rows[*at];
        parts[i].rect.height <= 1.6 * body && (1..=LETTERS).contains(&count(i))
    });
    // Each label with the text beside it.
    let pairs = labels.filter_map(|at| Some((rows[at], *beside(at)?)));
    let pairs: Vec<(usize, usize)> = pairs.filter(|(_, text)| count(*text) >= LETTERS).collect();
    let joined = |reading: &str| {
        let all: Vec<char> = reading.chars().filter(|c| c.is_letter_or_digit()).collect();
        let places = places_in(reading, &texts, End::First);
        let joined = pairs.iter().filter(|(label, text)| {
            let from = places[*text].map(|at| (at + 1).saturating_sub(paint::WINDOW));
            let before = from.and_then(|from| all.get(from.checked_sub(count(*label))?..from));
            before.is_some_and(|before| before.iter().copied().eq(texts[*label].chars()))
        });
        joined.count()
    };
    !pairs.is_empty() && joined(&text_of(parts)) < joined(view)
}

/// Whether another reading of a page has the items of its view, but fewer of them behind the one before:
/// it goes from one side to the other between two texts that count alike, as those in two languages do.
pub(super) fn tears_items(view: &str, other: &str) -> bool {
    let ((all, follow), (found, still)) = (items(view), items(other));
    still < follow && found * 10 >= all * 9
}

/// A short list can be a single block in the view, and a pair of steps a
/// single line in the second reading. Compare its lines directly with the
/// painted pieces. Every step must match, including its text, and the
/// numbers must count up across at least two rows in paint order.
pub(super) fn steps(spans: &[doctwill_pdf::layout::TextSpan], view: &str) -> Option<String> {
    fn step(line: &str) -> Option<u16> {
        let digits = line.bytes().take_while(u8::is_ascii_digit).count();
        let words = line[digits..].strip_prefix(['.', ')'])?;
        if (1..=3).contains(&digits)
            && words.starts_with(char::is_whitespace)
            && words.contains(char::is_alphabetic)
        {
            line[..digits].parse().ok()
        } else {
            None
        }
    }
    let items = view
        .split('\n')
        .enumerate()
        .filter_map(|(i, line)| Some((step(line)?, i)));
    let mut order: Vec<_> = items.take(1001).collect();
    if order.len() < 4 || order.len() > 1000 || order.is_sorted() {
        return None;
    }
    let slots: Vec<_> = order.iter().map(|&(_, i)| i).collect();
    let mut lines: Vec<_> = view.split('\n').collect();
    let apart = |s: &[usize]| lines[s[0] + 1..s[1]].iter().any(|l| !l.trim().is_empty());
    if slots.windows(2).any(apart) {
        return None;
    }
    order.sort_unstable();
    if !order.windows(2).all(|pair| pair[0].0 + 1 == pair[1].0) {
        return None;
    }
    let pieces = paint::pieces(spans)?;
    let mut rows = Vec::new();
    for p in pieces.iter().filter(|p| p.level()) {
        let text = p.text();
        if let Some(n) = step(&text) {
            let &(number, i) = order.get(rows.len())?;
            if n != number || letters(&text) != letters(&displayed(lines[i])) {
                return None;
            }
            rows.push(p);
        }
    }
    if rows.len() != order.len() {
        return None;
    }
    let em = rows[0].em;
    let level = |a: &paint::Piece, b: &paint::Piece| (a.y - b.y).abs() < 0.4 * em;
    let count = rows.iter().take_while(|p| level(rows[0], p)).count();
    if count < 2 || rows.len() < 2 * count {
        return None;
    }
    for (i, row) in rows.chunks(count).enumerate() {
        if i > 0 && rows[(i - 1) * count].y - row[0].y < em
            || row.windows(2).any(|p| p[0].x1 > p[1].x0)
            || row
                .iter()
                .zip(&rows)
                .any(|(p, first)| !level(row[0], p) || (p.x0 - first.x0).abs() > em)
        {
            return None;
        }
    }
    let ordered: Vec<_> = order.iter().map(|&(_, i)| lines[i]).collect();
    for (slot, line) in slots.into_iter().zip(ordered) {
        lines[slot] = line;
    }
    Some(lines.join("\n"))
}

/// Whether the numbers of the items count up by one all over a page as it was painted, but not in its view,
/// which has the same ones: the steps of a manual, beside each other below their pictures.
fn counts_up(painted: &str, view: &str) -> bool {
    /// Fewer numbers can follow each other by chance.
    const ITEMS: usize = 4;
    let numbers = |text: &str| -> Vec<u16> {
        let number = |line: &str| {
            let line = line.trim_start_matches(['#', '*', '-', '(', ' ']);
            let digits = line.bytes().take_while(u8::is_ascii_digit).count();
            let rest = line[digits..].strip_prefix(['.', ')'])?;
            let listed =
                (1..=3).contains(&digits) && !rest.starts_with(|c: char| c.is_ascii_digit());
            listed.then(|| line[..digits].parse().ok())?
        };
        text.lines().filter_map(number).collect()
    };
    let up = |numbers: &[u16]| numbers.windows(2).all(|two| two[1] == two[0] + 1);
    let (steps, mut others) = (numbers(painted), numbers(view));
    if steps.len() < ITEMS || !up(&steps) || up(&others) {
        return false;
    }
    others.sort_unstable();
    steps == others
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
            level: 0,
            names: false,
            open: false,
            small: false,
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
        // A title at the foot of the left column, and a picture between it and its text.
        let mut sheet = of(&[
            (92., 673., 414., 22.),
            (63., 547., 218., 100.),
            (63., 408., 218., 125.),
            (317., 421., 218., 226.),
            (63., 383., 45., 11.),
            (63., 117., 218., 125.),
            (317., 92., 218., 150.),
        ]);
        assert_eq!(floors(&sheet, &at(11., 792.)), [0, 0, 0, 0, 0, 1, 1]);
        sheet[4].names = true;
        assert_eq!(floors(&sheet, &at(11., 792.)), [0, 0, 0, 0, 1, 1, 1]);
        // The last line of a head with two authors is the name of one of them.
        sheet.drain(1..3);
        assert_eq!(floors(&sheet, &at(11., 792.)), [0, 0, 0, 1, 1]);
        // The lines of a caption beside the running head of the page.
        let mut caption = of(&[
            (521., 800., 23., 8.),
            (471., 667., 41., 8.),
            (471., 654., 63., 8.),
            (471., 641., 53., 8.),
            (397., 540., 73., 17.),
            (57., 30., 92., 6.),
            (546., 30., 10., 8.),
        ]);
        assert_eq!(floors(&caption, &at(8.5, 935.)), [0, 0, 1, 1, 1, 2, 2]);
        (caption[1].open, caption[2].small) = (true, true);
        assert_eq!(floors(&caption, &at(8.5, 935.)), [0; 7]);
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

    /// Parts of a page by their text, the two ends of it from left to right, their foot and their top.
    fn painted(parts: &[(&str, [f32; 4])]) -> Vec<Part> {
        let part = |(text, [x, right, foot, top]): &(&str, [f32; 4])| Part {
            rect: Rect::new(*x, *foot, right - x, top - foot),
            body: Body::Text((*text).into()),
        };
        parts.iter().map(part).collect()
    }

    #[test]
    fn a_line_that_several_cards_have_stays_in_its_card() {
        // Two rows of two cards. The view goes down the left column first.
        let card = |name: &'static str, kind, place| [name, kind, "Open all year", place];
        let cards = [
            card("Bridge", "Made of stone", "By the river"),
            card("Harbour", "Made of wood", "By the sea"),
            card("Tower", "Made of wood", "On the hill"),
            card("Gate", "Made of stone", "In the wall"),
        ];
        let named: Vec<String> = cards.iter().flatten().map(|line| letters(line)).collect();
        let order = [0, 2, 1, 3];
        let texts: Vec<String> = order.iter().flat_map(|n| cards[*n]).map(letters).collect();
        let mut at = vec![None; texts.len()];
        whole(&texts, &named, &mut at);
        let own = order.iter().flat_map(|n| 4 * n..4 * n + 4).map(Some);
        assert_eq!(at, own.collect::<Vec<_>>());
        // A line alone has nothing beside it that is known: then the places are taken in their order.
        let same = ["Open".to_string(), "Open".to_string()];
        let mut at = [None, None];
        whole(&same, &same, &mut at);
        assert_eq!(at, [Some(0), Some(1)]);
    }

    #[test]
    fn two_lists_with_titles_beside_each_other_are_read_one_after_the_other() {
        // Word painted each line of the page whole, from the left list to the right one.
        let parts = painted(&[
            ("The office of the town", [237., 375., 707., 723.]),
            ("Head of the office Those who plan", [58., 386., 662., 678.]),
            ("Anna Berger", [58., 157., 648., 659.]),
            ("Carl Finke, roads and bridges", [274., 520., 648., 659.]),
            ("Jakob Gilm, schools and gardens", [274., 497., 622., 633.]),
            (
                "Tilda Gode, letters to the papers",
                [274., 551., 584., 608.],
            ),
            ("Jens Holm, buses and trains", [274., 462., 559., 570.]),
            (
                "At the front desk Mark Kaskel, harbour",
                [58., 458., 520., 534.],
            ),
            ("Olga Dorn, accounts", [58., 221., 505., 516.]),
            (
                "Jan Pohl, letters Matti Muller, maps",
                [58., 472., 480., 503.],
            ),
            ("Hanna Sauer, parks of the north", [274., 448., 454., 465.]),
            ("Edda Wells, woods and lakes", [274., 471., 429., 440.]),
            ("The notes to both lists", [58., 161., 391., 402.]),
            (
                "Each of them can be asked by letter or by mail",
                [58., 489., 377., 389.],
            ),
            (
                "Whoever comes later than noon is asked to ring",
                [58., 453., 364., 376.],
            ),
        ]);
        let left = [
            "# The office of the town",
            "## Head of the office",
            "Anna Berger",
            "### At the front desk",
            "Olga Dorn, accounts",
            "Jan Pohl, letters",
        ];
        let notes = [
            "The notes to both lists",
            "Each of them can be asked by letter or by mail",
            "Whoever comes later than noon is asked to ring",
        ];
        let right = [
            "## Those who plan",
            "Carl Finke, roads and bridges",
            "Jakob Gilm, schools and gardens",
            "Tilda Gode, letters to the papers",
            "Jens Holm, buses and trains",
            "Mark Kaskel, harbour",
            "Matti Muller, maps",
            "Hanna Sauer, parks of the north",
            "Edda Wells, woods and lakes",
        ];
        let page = |parts: &[&[&str]]| parts.concat().join("\n\n");
        // The first view of the page has the right list below the notes.
        let view = page(&[&left, &notes, &right]);
        let order = better(&parts, &view, &at(11., 792.)).expect("a better order");
        assert!(!order.painted);
        let text = reordered(&view, &parts, &order.places, 11.);
        assert_eq!(text, Some(page(&[&left, &right, &notes])));
        // Where the view knows of no titles, nothing says that each has a list of its own below it.
        let view = view.replace("## Those", "Those").replace("## Head", "Head");
        let order = better(&parts, &view, &at(11., 792.)).expect("a better order");
        assert!(order.painted);
    }

    #[test]
    fn an_entry_of_two_lines_in_a_bar_at_the_foot_belongs_to_it() {
        let page = |lines: &[(&str, [f32; 4])]| edges(&painted(lines), 9.);
        let bar = [
            ("A drawing with many names", [28., 209., 499., 523.]),
            ("Start", [72., 128., 26., 35.]),
            ("Our", [179., 249., 26., 35.]),
            ("Plan", [197., 230., 15., 24.]),
            ("Water & Air", [420., 464., 15., 35.]),
            ("People", [523., 590., 26., 35.]),
        ];
        assert_eq!(page(&bar), [false, true, true, true, true, true]);
        // Two lines alone are a text.
        assert_eq!(page(&[bar[0], bar[4]]), [false, false]);
        // And so are more lines, whatever stands beside the last ones.
        let mut long = bar;
        long[4].1[3] = 46.;
        assert_eq!(page(&long), [false, true, true, true, false, true]);
    }

    #[test]
    fn the_numbers_of_two_drawings_behind_the_text_are_no_fault_of_a_view() {
        let steps = [
            ("The cooling fan of the car", [44., 250., 784., 798.]),
            ("Take the cover of the engine off", [45., 496., 434., 444.]),
            ("Let the water out of the cooler", [45., 432., 419., 430.]),
            (
                "Take the case of the air filter off",
                [45., 470., 364., 375.],
            ),
            ("Pull the plug of the motor off", [45., 361., 324., 346.]),
            ("PB2609E", [506., 532., 494., 498.]),
            ("PB1935E", [517., 543., 215., 220.]),
            (
                "Take the bolts out and lift the fan",
                [45., 376., 193., 203.],
            ),
            (
                "Put all of it back in the other order",
                [45., 220., 134., 145.],
            ),
            (
                "The fan is told by the board when to turn, see there for more",
                [65., 551., 108., 130.],
            ),
        ];
        let order = [0, 1, 2, 3, 4, 7, 8, 9, 5, 6];
        let view = |steps: &[(&str, [f32; 4])]| {
            let view = order.map(|i| steps[i].0).join("\n\n");
            better(&painted(steps), &view, &at(10.5, 842.)).is_some()
        };
        assert!(!view(&steps));
        // Two lines of text there are one.
        let mut lines = steps;
        lines[5] = (
            "See the drawing of the fan beside it",
            [390., 551., 488., 499.],
        );
        lines[6] = (
            "The plug is the black one at its foot",
            [390., 551., 210., 221.],
        );
        assert!(view(&lines));
    }

    #[test]
    fn columns_in_which_a_larger_title_stands_below_a_smaller_one_are_no_cards() {
        // Two columns of courses, which were painted from one side to the other. A day begins in each.
        let course = |day: &str| {
            let parts = [
                ("The house at the old bridge", [153., 440., 691., 707.]),
                ("The old people", [31., 171., 614., 628.]),
                (
                    "They meet in the hall and drink tea",
                    [31., 228., 588., 612.],
                ),
                ("The club of the old mill", [31., 186., 508., 544.]),
                ("Drawing for small ones", [320., 503., 634., 664.]),
                (
                    "Colours and paper for all children",
                    [320., 521., 608., 632.],
                ),
                ("From four to six", [356., 422., 588., 599.]),
                ("The house at the river", [320., 376., 553., 564.]),
                ("Karin Carden", [320., 398., 515., 551.]),
                ("Young people", [28., 150., 481., 495.]),
                ("They write letters and speak", [28., 248., 442., 479.]),
                ("The office of the young", [28., 142., 349., 411.]),
                ("An hour of silence", [320., 494., 480., 494.]),
                ("To sit and to hear what is there", [320., 565., 454., 478.]),
                ("Aude Raymond", [320., 452., 377., 425.]),
                ("On Tuesday", [36., 88., 317., 333.]),
                ("On Wednesday", [326., 411., 329., 345.]),
                ("Slow walks", [28., 99., 284., 298.]),
                ("Walks for all who like them", [28., 264., 245., 282.]),
                ("The walkers of the bridge", [28., 157., 137., 198.]),
                ("Needles and paint", [319., 572., 295., 309.]),
                ("To sew and to paint together", [319., 529., 282., 293.]),
                ("The town office", [319., 477., 188., 250.]),
            ];
            // The first view reads the title of the second course at the right together with its neighbour.
            let order = [
                0, 1, 2, 3, 9, 12, 10, 11, 15, 17, 18, 19, 4, 5, 6, 7, 8, 13, 14, 16, 20, 21, 22,
            ];
            let mark = |i: usize| match i {
                0 => "# ",
                15 | 16 => day,
                1 | 4 | 9 | 12 | 17 | 20 => "### ",
                _ => "",
            };
            let view = order.map(|i| format!("{}{}", mark(i), parts[i].0));
            better(&painted(&parts), &view.join("\n\n"), &at(11., 842.)).is_some()
        };
        // What stands below Tuesday would follow Wednesday.
        assert!(!course("## "));
        // Where the days are no larger than the courses, the page is read as it was painted.
        assert!(course("### "));
    }

    #[test]
    fn labels_stay_before_the_running_text_beside_them() {
        // The text layer of a scan has the numbers of the articles first.
        let article = |n: usize| match n {
            0 => "The office keeps the papers of the houses for ten years and shows them to all",
            1 => "Whoever builds a house tells the office of it by letter before the first stone",
            _ => "The council can ask for the papers of a house at any time and without a reason",
        };
        let texts = [article(0), article(1), article(2)];
        let numbers = ["Art. 3", "Art. 4", "Art. 5"];
        let place = |n: usize, x: f32, right: f32, high: f32| {
            let top = 700. - 90. * n as f32;
            [x, right, top - high, top]
        };
        let page = |texts: [&'static str; 3]| {
            let first = (0..3).map(|n| (numbers[n], place(n, 72., 100., 10.)));
            let second = (0..3).map(|n| (texts[n], place(n, 146., 540., 24.)));
            painted(&first.chain(second).collect::<Vec<_>>())
        };
        let view = |texts: [&str; 3]| {
            let rows: Vec<String> = (0..3)
                .map(|n| format!("{} {}", numbers[n], texts[n]))
                .collect();
            rows.join("\n\n")
        };
        assert!(parts_labels(&page(texts), &view(texts), 10.));
        // Not if the view has them no better, and names beside names say nothing.
        assert!(!parts_labels(&page(texts), &text_of(&page(texts)), 10.));
        let names = [
            "The mill at the river",
            "The road to the north",
            "The bridge at the inn",
        ];
        assert!(!parts_labels(&page(names), &view(names), 10.));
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
            let heads = HashMap::new();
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
        // The notes of a report in two languages, which have the same numbers.
        let notes = |order: &[&str]| {
            let lines = order
                .iter()
                .map(|sign| format!("{sign} The shares are held by a firm"));
            lines.collect::<Vec<_>>().join("\n\n")
        };
        let one = ["4.", "(a)", "(b)", "(c)", "5.", "6."];
        let view = notes(&[one, one].concat());
        assert_eq!(items(&view), (12, 6));
        let rows: Vec<&str> = one.iter().flat_map(|sign| [*sign, *sign]).collect();
        assert_eq!(items(&notes(&rows)), (12, 3));
        assert!(tears_items(&view, &notes(&rows)));
        assert!(!tears_items(&notes(&rows), &view) && !tears_items(&view, &view));
        // The numbers of the lines stand before the items there, and hide them.
        let lines = view.replace("4.", "540 4.").replace('(', "541 (");
        assert!(!tears_items(&view, &lines));
        assert_eq!(
            items("3.5 metres\n\ne.g. this\n\n1999. A year\n\n- b) two"),
            (1, 0)
        );
        // The steps of a manual below their pictures, two in each row.
        let steps = |order: [u16; 4]| {
            let lines = order.map(|n| format!("{n}. Turn the screw {n}"));
            lines.join("\n\nHere\n\n")
        };
        assert!(counts_up(&steps([1, 2, 3, 4]), &steps([1, 3, 2, 4])));
        assert!(counts_up(
            &steps([17, 18, 19, 20]),
            &steps([17, 19, 18, 20])
        ));
        for (painted, view) in [
            ([1, 2, 3, 4], [1, 2, 3, 4]),
            ([1, 2, 1, 2], [1, 1, 2, 2]),
            ([1, 3, 2, 4], [1, 2, 3, 4]),
            ([1, 2, 3, 4], [1, 3, 2, 5]),
        ] {
            assert!(!counts_up(&steps(painted), &steps(view)), "{painted:?}");
        }
        assert!(!counts_up(
            "1. Rolls\n2. Soup\n3. Tea",
            "1. Rolls\n3. Tea\n2. Soup"
        ));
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
    fn a_paragraph_and_the_caption_beside_its_last_line_are_no_wide_text() {
        let known = |first: &str, second: &str| {
            let line = format!("{first} {second}");
            let page = [
                ("The garden behind the house", [60., 536., 700., 720.]),
                (&*line, [60., 536., 72., 114.]),
                (
                    "Nobody has seen the pool in the garden from above in the snow of the winter",
                    [310., 536., 500., 560.],
                ),
                ("The house at the river", [60., 536., 20., 30.]),
            ];
            let parts = painted(&page);
            // The view has the two apart, and the last letters stand on the page twice.
            let view = [page[0].0, first, page[2].0, second, page[3].0].join("\n\n");
            let mut blocks: Vec<Block> = parts
                .iter()
                .map(|p| Block::of(p, &HashMap::new()))
                .collect();
            let texts: Vec<String> = parts.iter().map(text).collect();
            let begins = places_in(&view, &texts, End::First);
            seen(&texts, begins, &edges(&parts, 10.), &mut blocks, &view);
            blocks[1].known
        };
        let long = "In winter the water is as warm as in summer, and the lamps burn until ten";
        assert!(!known(
            long,
            "The pool in the garden from above in the snow of the winter"
        ));
        // A name before its text is no paragraph.
        assert!(known(
            "The view",
            "How we see the pool in the garden from above in the snow of the winter"
        ));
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
        // The items of a list go where they belong, and those that follow each other stay a list.
        let list = "1. The road goes on to the north\n   - Yes, and to the south\n3. The mill at the bridge is closed\n4. Bread is sold at the door";
        let steps = [
            texts[0],
            "1. The road goes on to the north",
            "2. The boat waits at the landing",
            "3. The mill at the bridge is closed",
            "4. Bread is sold at the door",
            texts[6],
        ];
        let steps: Vec<(&str, [f32; 4])> = (steps.iter().zip(0u8..))
            .map(|(text, n)| {
                (
                    *text,
                    [
                        72.,
                        272.,
                        700. - 40. * f32::from(n),
                        712. - 40. * f32::from(n),
                    ],
                )
            })
            .collect();
        let view = format!(
            "{}\n\n{list}\n\n{}\n\n{}",
            steps[0].0, steps[2].0, steps[5].0
        );
        let wanted = view.replace("\n\n2. The boat waits at the landing", "");
        let wanted = wanted.replace(
            "south\n3.",
            "south\n\n2. The boat waits at the landing\n\n3.",
        );
        assert_eq!(
            reordered(&view, &painted(&steps), &places[..6], 10.),
            Some(wanted)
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
