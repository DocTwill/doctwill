//! Contents whose producer paints the numbers of the pages apart from the titles: some titles and then
//! their numbers, or all numbers before the first title. The pieces of such contents are put into the
//! order of the printed lines, one column after the other, as if they had been painted so.
use super::{
    compose, contents, gaps,
    paint::{self, Group, Piece},
};
use doctwill_pdf::pipeline::converters::{ARTICLE, clause, counts_on, law};
use doctwill_pdf::{layout::TextSpan, reads_from_right};
use std::collections::{HashMap, HashSet};

/// So many numbers of pages are painted apart from their titles. Two can be anything.
const LONE: usize = 3;
/// One number in so many can have no title.
const ODD: usize = 8;
/// Columns of entries side by side.
const COLUMNS: usize = 3;
/// The widest gap between a label and its title, in the size of the type.
const LABEL: f32 = 8.;
/// The widest gap between a number and a title behind it, in the size of the type.
const FRONT: f32 = 3.;
/// One number in so many can have other words above or below it.
const PROSE: usize = 4;
/// Pieces on one baseline that are looked at, and lines of a title.
const LOOKS: usize = 64;
const LINES: usize = 4;

/// The pieces of a page that read from the left, in the order of their baselines.
struct Level<'p, 'a> {
    pieces: &'p [Piece<'a>],
    by_height: Vec<usize>,
}

impl<'p, 'a> Level<'p, 'a> {
    fn of(pieces: &'p [Piece<'a>]) -> Self {
        let mut by_height: Vec<usize> = (0..pieces.len()).filter(|&i| pieces[i].level()).collect();
        by_height.sort_by(|&a, &b| pieces[a].y.total_cmp(&pieces[b].y));
        Self { pieces, by_height }
    }

    /// The others on the baseline of a piece.
    fn beside(&self, at: usize) -> impl Iterator<Item = usize> {
        let own = &self.pieces[at];
        let (low, high) = (own.y - 0.35 * own.em, own.y + 0.35 * own.em);
        let from = self.by_height.partition_point(|&i| self.pieces[i].y < low);
        let level = self.by_height[from..].iter().copied().take(LOOKS);
        let level = level.take_while(move |&i| self.pieces[i].y <= high);
        level.filter(move |&i| i != at)
    }

    /// The next one on the left of a piece.
    fn before(&self, at: usize) -> Option<usize> {
        let end = self.pieces[at].x0 + 0.1 * self.pieces[at].em;
        let left = self.beside(at).filter(|&i| self.pieces[i].x1 <= end);
        left.max_by(|&a, &b| self.pieces[a].x1.total_cmp(&self.pieces[b].x1))
    }

    /// The first line of the title behind a number that stands in front of it: the one on its line, or
    /// the one above where the number stands between two lines. A large number stands on the line whose
    /// letters have their middle where its own have it.
    fn behind(&self, at: usize) -> Option<usize> {
        let (pieces, own) = (self.pieces, &self.pieces[at]);
        // How far the middle of a line is above that of the number.
        let above = |i: usize| pieces[i].y - own.y + 0.35 * (pieces[i].em - own.em);
        let from = self
            .by_height
            .partition_point(|&i| pieces[i].y < own.y - own.em);
        let near = self.by_height[from..].iter().copied().take(LOOKS);
        let near = near.take_while(|&i| pieces[i].y <= own.y + 1.5 * own.em);
        let right = |i: &usize| (-0.3..LABEL).contains(&((pieces[*i].x0 - own.x1) / own.em));
        let near: Vec<usize> = near.filter(|&i| i != at).filter(right).collect();
        let next = |low: f32, high: f32| {
            let level = near
                .iter()
                .copied()
                .filter(|&i| (low..high).contains(&above(i)));
            level.min_by(|&a, &b| pieces[a].x0.total_cmp(&pieces[b].x0))
        };
        let level = near
            .iter()
            .map(|&i| above(i))
            .min_by(|a, b| a.abs().total_cmp(&b.abs()))?;
        let title = if level.abs() < 0.35 * own.em {
            next(level - 0.1 * own.em, level + 0.1 * own.em)?
        } else {
            let (upper, lower) = (next(0., own.em)?, next(-own.em, 0.)?);
            let flush = (pieces[upper].x0 - pieces[lower].x0).abs() < 0.5 * own.em;
            flush.then_some(upper)?
        };
        letters(&pieces[title].text()).then_some(title)
    }

    /// The line on the right of a number that begins so much above it.
    fn above(&self, at: usize, drop: f32) -> Option<usize> {
        let (pieces, own) = (self.pieces, &self.pieces[at]);
        let y = own.y + drop;
        let from = (self.by_height).partition_point(|&i| pieces[i].y < y - 0.2 * own.em);
        let level = self.by_height[from..].iter().copied().take(LOOKS);
        let level = level.take_while(|&i| pieces[i].y <= y + 0.2 * own.em);
        let near = |i: &usize| (-0.3..LABEL).contains(&((pieces[*i].x0 - own.x1) / own.em));
        let right = level.filter(|&i| i != at).filter(near);
        let title = right.min_by(|&a, &b| pieces[a].x0.total_cmp(&pieces[b].x0))?;
        letters(&pieces[title].text()).then_some(title)
    }

    /// Whether words begin right behind a number.
    fn leads(&self, at: usize) -> bool {
        let own = &self.pieces[at];
        let near = |p: &Piece| (-0.3..FRONT).contains(&((p.x0 - own.x1) / own.em));
        (self.beside(at)).any(|i| near(&self.pieces[i]) && letters(&self.pieces[i].text()))
    }
}

/// An entry: the pieces with its number and with the end of its title on that line, and the one that
/// the line begins with.
struct Entry {
    number: usize,
    title: usize,
    first: usize,
}

/// The numbers that stand below each other, and the title on the line of each.
struct Column {
    entries: Vec<Entry>,
    x0: f32,
    x1: f32,
}

/// The words of a printed line, and the number of the page behind them.
struct Line {
    words: Vec<usize>,
    number: Option<usize>,
}

fn letters(text: &str) -> bool {
    text.contains(char::is_alphabetic)
}

/// The entry of a number: its title, and the label before that.
fn entry(level: &Level, number: usize) -> Option<Entry> {
    // Leaders can be pieces of their own.
    let mut title = level.before(number)?;
    let mut text = level.pieces[title].text();
    for _ in 0..LINES {
        if !text.contains(char::is_alphanumeric) {
            title = level.before(title)?;
            text = level.pieces[title].text();
        }
    }
    if !letters(&text) {
        return None;
    }
    let mut first = title;
    for _ in 0..LINES {
        let Some(left) = level.before(first) else {
            break;
        };
        let (a, b) = (&level.pieces[left], &level.pieces[first]);
        let gap = (b.x0 - a.x1) / a.em.max(b.em);
        if gap > 1. && !(gap < LABEL && contents::label(&a.text()).is_some()) {
            break;
        }
        first = left;
    }
    Some(Entry {
        number,
        title,
        first,
    })
}

/// The numbers that are flush with each other, from the left, and the left and the right edge of them.
fn flush(level: &Level, numbers: &[usize]) -> Vec<(f32, f32, Vec<usize>)> {
    aligned(numbers, |i| {
        let p = &level.pieces[i];
        (p.x0, p.x1, p.em)
    })
}

fn aligned(
    numbers: &[usize],
    position: impl Fn(usize) -> (f32, f32, f32),
) -> Vec<(f32, f32, Vec<usize>)> {
    let mut found: Vec<(f32, f32, Vec<usize>)> = Vec::new();
    for &i in numbers {
        let (x0, x1, em) = position(i);
        let near = |a: f32, b: f32| (a - b).abs() < 0.4 * em;
        // The numbers of a column are flush at one of their edges.
        let at = (found.iter()).position(|k| near(k.1, x1) || near(k.0, x0));
        match at {
            Some(at) => {
                let k = &mut found[at];
                (k.0, k.1) = (k.0.min(x0), k.1.max(x1));
                k.2.push(i);
            }
            None if found.len() < LOOKS => found.push((x0, x1, vec![i])),
            None => return Vec::new(),
        }
    }
    found.retain(|k| k.2.len() >= LONE);
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    found
}

/// A chart label or a paragraph can touch a number before the reader
/// has identified the two columns. Look for a complete, independently
/// aligned run of titles and page numbers before joining nearby words.
/// Leave wrapped titles and competing columns to the ordinary reader.
pub(super) fn separate(
    spans: &[TextSpan],
    ctx: &compose::Context,
) -> Option<(Vec<TextSpan>, Vec<compose::Part>)> {
    let view = ctx.view?;
    if !(2 * LONE + 1..=2048).contains(&spans.len()) || view.len() > 64 << 10 {
        return None;
    }
    let level =
        |s: &TextSpan| s.wmode == 0 && s.rotation_degrees == 0. && !s.mirrored && !s.is_invisible;
    let value = |s: &TextSpan| {
        let text = s.text.trim();
        if !level(s) || text.is_empty() || text.len() > 8 {
            return None;
        }
        text.chars().try_fold(0u32, |n, c| match c {
            '0'..='9' | '\u{660}'..='\u{669}' | '\u{6f0}'..='\u{6f9}' => {
                Some(10 * n + (c as u32 & 15))
            }
            _ => None,
        })
    };
    let nums: Vec<_> = (0..spans.len())
        .filter(|&i| value(&spans[i]).is_some())
        .collect();
    if nums.len() < LONE {
        return None;
    }
    let mut columns = aligned(&nums, |i| {
        (
            spans[i].bbox.x,
            spans[i].bbox.right(),
            paint::size(&spans[i]),
        )
    });
    let (start, end, mut numbers) = columns.pop()?;
    if !columns.is_empty() {
        return None;
    }
    let higher = |&i: &usize, &j: &usize| spans[j].bbox.y.total_cmp(&spans[i].bbox.y);
    numbers.sort_by(higher);
    let top = spans[numbers[0]].bbox.y;
    let bottom = spans[*numbers.last()?].bbox.y;
    // The first reading can have split the heading itself between
    // table cells. Require a name in the visible source above the rows.
    let head = spans
        .iter()
        .find(|s| level(s) && s.bbox.y > top && gaps::name(&s.text))?;
    if spans.iter().any(|s| s.is_invisible || s.mirrored)
        || spans.iter().map(|s| s.text.len()).sum::<usize>() > 64 << 10
    {
        return None;
    }
    let mut order = contents::Order::default();
    for &i in &numbers {
        order.add("", value(&spans[i]), false);
    }
    if order.counts() || order.falls > 0 || order.different < LONE {
        return None;
    }
    // Keep the numbers out of word joining. A title in several runs
    // then comes together without the number picking up a chart label.
    let held: HashSet<_> = numbers.iter().copied().collect();
    let other: Vec<_> = spans
        .iter()
        .enumerate()
        .filter(|(i, _)| !held.contains(i))
        .map(|(_, s)| s.clone())
        .collect();
    let pieces = paint::pieces_over(&other, ctx.blanks, true)?;
    let mut lines: Vec<_> = (0..pieces.len())
        .filter(|&i| pieces[i].level() && pieces[i].bits.iter().any(|b| letters(b.text)))
        .collect();
    lines.sort_by(|&i, &j| pieces[j].y.total_cmp(&pieces[i].y));
    let pairs = |number_left: bool| {
        let mut titles = Vec::with_capacity(numbers.len());
        let mut widest = 0f32;
        for &n in &numbers {
            let (number, em) = (spans[n].bbox, paint::size(&spans[n]));
            let from = lines.partition_point(|&i| pieces[i].y > number.y + 0.35 * em);
            let near = lines[from..]
                .iter()
                .copied()
                .take(LOOKS)
                .take_while(|&i| pieces[i].y >= number.y - 0.35 * em);
            let (title, gap) = near
                .filter_map(|i| {
                    let s = &pieces[i];
                    let gap = if number_left {
                        s.x0 - number.right()
                    } else {
                        number.x - s.x1
                    };
                    (gap > 0.2 * em).then_some((i, gap))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1))?;
            widest = widest.max(gap / em);
            titles.push(title);
        }
        // The surrounding article can be in another language. Only
        // the titles determine which side is the beginning of a line.
        let rtl = reads_from_right(
            titles
                .iter()
                .flat_map(|&i| pieces[i].bits.iter().map(|b| b.text)),
        );
        let front = number_left != rtl;
        let edge = |i: usize| if rtl { pieces[i].x1 } else { pieces[i].x0 };
        if front && widest >= LABEL
            || titles
                .iter()
                .any(|&i| (edge(i) - edge(titles[0])).abs() > 0.5 * pieces[i].em)
        {
            return None;
        }
        Some((titles, front, rtl))
    };
    let (titles, front, rtl) = match (pairs(false), pairs(true)) {
        (Some(found), None) | (None, Some(found)) => found,
        _ => return None,
    };
    let chosen: HashSet<_> = titles.iter().copied().collect();
    let prose = titles
        .iter()
        .filter(|&&i| super::apart::goes_on(&pieces[i].text()))
        .count();
    if chosen.len() != numbers.len() || prose * PROSE > titles.len() {
        return None;
    }
    // A run that also supplies words outside a title cannot be
    // removed from the rest of the page in its entirety.
    let mut used = HashMap::new();
    for (i, p) in pieces.iter().enumerate() {
        let take = chosen.contains(&i);
        for bit in &p.bits {
            if used
                .insert(std::ptr::from_ref(bit.span), take)
                .is_some_and(|old| old != take)
            {
                return None;
            }
        }
    }
    let left = titles
        .iter()
        .map(|&i| pieces[i].x0)
        .fold(f32::MAX, f32::min);
    let right = titles
        .iter()
        .map(|&i| pieces[i].x1)
        .fold(f32::MIN, f32::max);
    let em = paint::size(&spans[numbers[0]]);
    let (a, b) = if front != rtl {
        (end, left)
    } else {
        (right, start)
    };
    if a >= b
        || ctx.boxes.iter().any(|line| {
            a < line.x0
                && line.x1 < b
                && line.width() < 0.3 * em
                && line.y1.min(top) - line.y0.max(bottom) > 0.5 * (top - bottom)
        })
    {
        return None;
    }
    // Preserve column headings, section labels, continuations and
    // repeated fields such as units in a third column. A smaller
    // caption crossing a side between baselines is independent.
    let mut beside = false;
    let mut rest = Vec::new();
    let mut fields = HashSet::new();
    for s in &other {
        if used.get(&std::ptr::from_ref(s)) == Some(&true) {
            continue;
        }
        if !s.text.trim().is_empty() {
            let r = s.bbox;
            if level(s) && (bottom - 1.7 * em..head.bbox.y).contains(&r.y) {
                let row = titles.partition_point(|&at| pieces[at].y > r.y + 0.35 * em);
                let on = titles
                    .get(row)
                    .is_some_and(|&at| pieces[at].y >= r.y - 0.35 * em);
                if on {
                    if contents::label(&s.text).is_some() {
                        return None;
                    }
                    fields.insert(row);
                }
                let crosses = r.x < left || r.right() > right;
                let caption = !on && crosses && paint::size(s) < 0.9 * em;
                let overlaps = r.x < right && r.right() > left;
                if overlaps && !caption || r.y > top + 0.35 * em && r.x < end && r.right() > start {
                    return None;
                }
            }
            beside |= !level(s) || (bottom..=top).contains(&r.y);
        }
        rest.push(s.clone());
    }
    if !beside && !rtl || fields.len() * PROSE > (PROSE - 1) * numbers.len() {
        return None;
    }
    let entries = titles
        .into_iter()
        .zip(numbers)
        .map(|(i, n)| {
            let (title, num) = (&pieces[i], &spans[n]);
            let (words, page) = (title.text(), num.text.trim());
            let text = if front {
                format!("{page} {words}")
            } else if rtl {
                format!("{words} {page}")
            } else {
                format!("{words}\t{page}")
            };
            compose::Part {
                rect: title
                    .bits
                    .iter()
                    .fold(num.bbox, |r, b| r.union(&b.span.bbox)),
                body: compose::Body::Text(text),
            }
        })
        .collect();
    Some((rest, entries))
}

/// The columns of numbers that stand behind titles, or `front` of them, from the left.
fn columns(level: &Level, found: Vec<(f32, f32, Vec<usize>)>, front: bool) -> Vec<Column> {
    let pieces = level.pieces;
    let middle = |mut all: Vec<f32>| {
        all.sort_by(f32::total_cmp);
        all.get(all.len() / 2).copied()
    };
    let ahead = |own: &[usize]| -> Vec<Entry> {
        let found: Vec<(usize, Option<usize>)> = own
            .iter()
            .map(|&number| (number, level.behind(number)))
            .collect();
        let drops = found
            .iter()
            .filter_map(|&(number, title)| Some(pieces[title?].y - pieces[number].y));
        // A number that stands between the two lines of the other titles is as far below a single one.
        let drop = middle(drops.collect()).unwrap_or(0.);
        let entries = found.into_iter().filter_map(|(number, title)| {
            let title = title.or_else(|| level.above(number, drop))?;
            let first = number;
            Some(Entry {
                number,
                title,
                first,
            })
        });
        let mut entries: Vec<Entry> = entries.collect();
        // Titles behind their numbers are flush.
        let left = middle(entries.iter().map(|e| pieces[e.title].x0).collect()).unwrap_or(0.);
        entries.retain(|e| (pieces[e.title].x0 - left).abs() < 0.5 * pieces[e.title].em);
        entries
    };
    let column = |(_, _, own): (f32, f32, Vec<usize>)| {
        let mut entries = match front {
            true => ahead(&own),
            false => own.iter().filter_map(|&i| entry(level, i)).collect(),
        };
        entries.sort_by(|a, b| pieces[b.number].y.total_cmp(&pieces[a.number].y));
        let numbers = || entries.iter().map(|e| &pieces[e.number]);
        let x0 = numbers().map(|p| p.x0).fold(f32::MAX, f32::min);
        let x1 = numbers().map(|p| p.x1).fold(f32::MIN, f32::max);
        let lost = own.len() - entries.len();
        (lost <= 1 + own.len() / ODD).then_some(Column { entries, x0, x1 })
    };
    found.into_iter().filter_map(column).collect()
}

/// The printed lines of a column from its first entry to the last one, and a few above and below them,
/// each from the left. None where something of the page goes on beside the column.
fn printed(level: &Level, column: &Column, left: f32) -> Option<Vec<Line>> {
    let pieces = level.pieces;
    let (top, low) = (column.entries.first()?, column.entries.last()?);
    let (top, low) = (&pieces[top.number], &pieces[low.number]);
    let first = column.entries.iter().map(|entry| pieces[entry.first].x0);
    let x0 = (first.fold(f32::MAX, f32::min) - 0.5 * top.em).max(left);
    let x1 = column.x1 + 0.5 * top.em;
    let within = |&i: &usize| pieces[i].x0 >= x0 && pieces[i].x1 <= x1;
    let beside = |&i: &usize| pieces[i].x0 < x1 && pieces[i].x1 > x0 && !within(&i);
    let at = |y: f32| level.by_height.partition_point(|&i| pieces[i].y < y);
    let (from, to) = (at(low.y - 0.4 * low.em), at(top.y + 0.4 * top.em));
    if level.by_height[from..to].iter().any(beside) {
        return None;
    }
    let numbers: HashSet<usize> = column.entries.iter().map(|entry| entry.number).collect();
    let mut own: Vec<usize> = level.by_height[from..to].to_vec();
    own.retain(within);
    // Numbers above or below their titles have words between them.
    let among = |&&i: &&usize| pieces[i].x1 > column.x0 && pieces[i].x0 < column.x1;
    if (own.iter().filter(among).count() - numbers.len()) * PROSE > numbers.len() {
        return None;
    }
    let above = level.by_height[to..].iter().copied().take(LOOKS);
    own.extend(above.filter(within));
    let below = level.by_height[..from].iter().rev().copied().take(LOOKS);
    let mut below: Vec<usize> = below.filter(within).collect();
    below.reverse();
    below.extend(own);
    let mut lines: Vec<Line> = Vec::new();
    let mut rest = below.into_iter().rev().peekable();
    while let Some(first) = rest.next() {
        let near = pieces[first].y - 0.35 * pieces[first].em;
        let mut words = vec![first];
        while let Some(i) = rest.next_if(|&i| pieces[i].y >= near) {
            words.push(i);
        }
        let number = words.iter().position(|i| numbers.contains(i));
        let number = number.map(|at| words.swap_remove(at));
        words.sort_by(|&a, &b| pieces[a].x0.total_cmp(&pieces[b].x0));
        lines.push(Line { words, number });
    }
    Some(lines)
}

/// The number of the line with the number of the page, for each line of its title.
fn titles(pieces: &[Piece], lines: &[Line]) -> Vec<Option<usize>> {
    let numbered = lines.iter().filter(|line| line.number.is_some());
    let ends = numbered.filter_map(|line| Some(pieces[*line.words.last()?].x1));
    let limit = ends.fold(f32::MIN, f32::max);
    let drop = |at: usize| match (lines[at - 1].words.first(), lines[at].words.first()) {
        (Some(&a), Some(&b)) => pieces[a].y - pieces[b].y,
        _ => f32::MAX,
    };
    // Two lines of a title stand closer to each other than two entries do.
    let entries =
        (1..lines.len()).filter(|&at| lines[at - 1].number.and(lines[at].number).is_some());
    let apart = entries.map(drop).fold(f32::MAX, f32::min);
    // Whether a title goes on in a line: its first word had no room on the line above, or it stands closer.
    let wraps = |at: usize| {
        let (above, own) = (&lines[at - 1].words, &lines[at].words);
        let (Some(&from), Some(&last), Some(&next)) = (above.first(), above.last(), own.first())
        else {
            return false;
        };
        let (from, last, next) = (pieces[from].x0, &pieces[last], &pieces[next]);
        let text = next.text();
        let word = text
            .split_whitespace()
            .next()
            .map_or(0, |word| word.chars().count());
        let word = (next.x1 - next.x0) * word as f32 / text.chars().count().max(1) as f32;
        let em = last.em.max(next.em);
        (0.45 * em..1.7 * em).contains(&drop(at))
            && (last.em - next.em).abs() < 0.08 * em
            && (from - 0.5 * em..last.x1).contains(&next.x0)
            && (last.x1 + word + 0.3 * em > limit || apart < f32::MAX && drop(at) < 0.9 * apart)
    };
    let marks: Vec<usize> = (0..lines.len())
        .filter(|&i| lines[i].number.is_some())
        .collect();
    let mut own: Vec<Option<usize>> = lines.iter().map(|_| None).collect();
    for &at in &marks {
        own[at] = Some(at);
    }
    // The lines between two numbers: those that can go on from the upper one, and those that can go on
    // to the lower one.
    let bounds = std::iter::once(None).chain(marks.iter().copied().map(Some));
    let bounds = bounds.zip(marks.iter().copied().map(Some).chain([None]));
    let bounds: Vec<(Option<usize>, Option<usize>)> = bounds.collect();
    let runs = bounds.iter().map(|&(upper, lower)| {
        let from = upper.map_or(0, |at| at + 1);
        let to = lower.unwrap_or(lines.len());
        let down = upper.map_or(from, |_| (from..to).find(|&at| !wraps(at)).unwrap_or(to));
        let up = lower.map_or(to, |_| {
            (from + 1..=to).rev().find(|&at| !wraps(at)).unwrap_or(from)
        });
        (
            down.min(from + LINES - 1),
            up.max(to.saturating_sub(LINES - 1)),
        )
    });
    let runs: Vec<(usize, usize)> = runs.collect();
    // Whether the numbers of this page stand on the last lines of the titles.
    let (mut above, mut below) = (0, 0);
    for (&(upper, lower), &(down, up)) in bounds.iter().zip(&runs) {
        if down <= up {
            above += down - upper.map_or(0, |at| at + 1);
            below += lower.unwrap_or(lines.len()) - up;
        }
    }
    for ((upper, lower), (down, up)) in bounds.into_iter().zip(runs) {
        let from = upper.map_or(0, |at| at + 1);
        let to = lower.unwrap_or(lines.len());
        let (mut down, mut up) = (down, up);
        if down > up {
            // The wider gap parts them.
            let widest = (up..=down).map(drop).fold(0., f32::max);
            let mut wide = (up..=down).filter(|&at| drop(at) > 0.9 * widest);
            let cut = if below > above {
                wide.next()
            } else {
                wide.next_back()
            };
            (down, up) = (cut.unwrap_or(down), cut.unwrap_or(up));
        }
        own[from..down].fill(upper);
        own[up..to].fill(lower);
    }
    own
}

/// The pieces of a column: each title with all of its lines, and then its number.
fn area(level: &Level, column: &Column, left: f32) -> Option<Vec<usize>> {
    let lines = printed(level, column, left)?;
    let titles = titles(level.pieces, &lines);
    let first = titles.iter().position(Option::is_some)?;
    let last = titles.iter().rposition(Option::is_some)?;
    let mut out = Vec::new();
    for at in first..=last {
        out.extend(&lines[at].words);
        if let Some(own) = titles[at]
            && (titles.get(at + 1)) != Some(&Some(own))
        {
            out.extend(lines[own].number);
        }
    }
    Some(out)
}

/// The pieces of a column whose numbers stand in front of their titles, up to `right`: line by line, and
/// each number right before the first line of its title.
fn ahead(level: &Level, column: &Column, right: f32) -> Option<Vec<usize>> {
    let pieces = level.pieces;
    let y = |entry: &Entry| (pieces[entry.title].y, pieces[entry.number].y);
    let (top, low) = (y(column.entries.first()?), y(column.entries.last()?));
    let em = pieces[column.entries.first()?.title].em;
    let left = column.x0 - 0.5 * em;
    let titles = (column.entries.iter()).map(|e| pieces[e.title].x0);
    let titles = titles.fold(f32::MAX, f32::min) - 0.5 * em;
    let at = |y: f32| level.by_height.partition_point(|&i| pieces[i].y < y);
    let (from, to) = (
        at(low.0.min(low.1) - 0.4 * em),
        at(top.0.max(top.1) + 0.4 * em),
    );
    // Something that begins or ends beside the column goes on in it.
    let beside = |&i: &usize| {
        let p = &pieces[i];
        p.x0 < left && p.x1 > left || p.x0 < right && p.x1 > right
    };
    if level.by_height[from..to].iter().any(beside) {
        return None;
    }
    let numbers: HashMap<usize, usize> = (column.entries.iter())
        .map(|entry| (entry.title, entry.number))
        .collect();
    let taken: HashSet<usize> = numbers.values().copied().collect();
    let within = |&i: &usize| pieces[i].x0 >= left && pieces[i].x1 <= right && !taken.contains(&i);
    // The lines, and the number of each that begins a title. The first title can begin above its number.
    let mut lines: Vec<Line> = Vec::new();
    let above = (to..level.by_height.len()).take(LOOKS);
    let above = above
        .filter(|&n| within(&level.by_height[n]))
        .take(LINES - 1);
    let start = above.last().map_or(to, |n| n + 1);
    let mut rest = level.by_height[..start]
        .iter()
        .rev()
        .copied()
        .enumerate()
        .peekable();
    let mut last = f32::MAX;
    while let Some((n, first)) = rest.next() {
        if !within(&first) {
            continue;
        }
        let own = &pieces[first];
        // The last title goes on below its number.
        if start - n <= from && (last - own.y > 1.7 * em || own.x0 < titles) {
            break;
        }
        last = own.y;
        let mut words = vec![first];
        while let Some((_, i)) = rest.next_if(|&(_, i)| pieces[i].y >= own.y - 0.35 * own.em) {
            words.extend(Some(i).filter(within));
        }
        words.sort_by(|&a, &b| pieces[a].x0.total_cmp(&pieces[b].x0));
        let number = words.iter().find_map(|i| numbers.get(i)).copied();
        lines.push(Line { words, number });
    }
    let first = lines.iter().position(|line| line.number.is_some())?;
    let begins = |at: usize| begins(pieces, &lines, at);
    let starts: Vec<usize> = (first..lines.len())
        .map(|at| {
            if lines[at].number.is_some() {
                begins(at)
            } else {
                at
            }
        })
        .collect();
    // Nothing shows how far the line above the first title is from others: the titles below it do.
    let deep = (first + 1..lines.len()).any(|at| starts[at - first] < at);
    let top = if deep { starts[0] } else { first };
    let mut out = Vec::new();
    for at in top..lines.len() {
        // The number whose title begins with this line.
        let own = (at.max(first)..lines.len().min(at + LINES)).find(|&n| {
            let start = if n == first { top } else { starts[n - first] };
            lines[n].number.is_some() && start == at
        });
        out.extend(own.and_then(|n| lines[n].number));
        out.extend(&lines[at].words);
    }
    Some(out)
}

/// The first line of the title whose number stands on the line `at`: a line above it that is closer to it
/// than to the one before that belongs to the same title.
fn begins(pieces: &[Piece], lines: &[Line], at: usize) -> usize {
    let line = |n: usize| &pieces[lines[n].words[0]];
    let mut first = at;
    while first > 0 && at - first + 1 < LINES && lines[first - 1].number.is_none() {
        let (above, own) = (line(first - 1), line(first));
        let (em, drop) = (own.em, above.y - own.y);
        let before = (first > 1).then(|| line(first - 2).y - above.y);
        let alike = (above.em - em).abs() < 0.08 * em && (above.x0 - own.x0).abs() < 0.5 * em;
        if !alike || drop > 1.7 * em || before.is_some_and(|before| drop > 0.9 * before) {
            break;
        }
        first -= 1;
    }
    first
}

/// The pieces of each column of contents, line by line, with the numbers beside their titles, and these
/// numbers.
struct Found {
    columns: Vec<Vec<usize>>,
    numbers: Vec<usize>,
    /// Whether the numbers stand in front of the titles.
    front: bool,
}

/// Finds contents some of whose numbers are not painted behind their titles.
fn order(pieces: &[Piece], page: &gaps::Page) -> Option<Found> {
    let short = |p: &Piece| p.bits.iter().map(|bit| bit.text.len()).sum::<usize>() <= 12;
    let numbers = (0..pieces.len()).filter(|&i| pieces[i].level() && short(&pieces[i]));
    let numbers = numbers.filter(|&i| gaps::paged(&pieces[i].text()).is_some());
    let numbers: Vec<usize> = numbers.collect();
    if numbers.len() < LONE {
        return None;
    }
    let level = Level::of(pieces);
    let mut found = flush(&level, &numbers);
    let leads = |k: &(f32, f32, Vec<usize>)| {
        let most =
            |of: &dyn Fn(usize) -> bool| k.2.iter().filter(|&&i| of(i)).count() * 2 >= k.2.len();
        let left = || most(&|i| entry(&level, i).is_some());
        most(&|i| level.leads(i)) || most(&|i| level.behind(i).is_some()) && !left()
    };
    // Numbers in front of the titles of one column stand behind those of the column on their left.
    let front = found.last().is_some_and(leads);
    if front {
        found.retain(leads);
    }
    let columns = columns(&level, found, front);
    let entries = || columns.iter().flat_map(|column| &column.entries);
    let near = |entry: &&Entry| match front {
        true => entry.number + 1 == entry.title,
        // Leaders can be painted between the two.
        false => match entry.number.checked_sub(entry.title) {
            Some(1) => true,
            Some(2) => !pieces[entry.title + 1]
                .text()
                .contains(char::is_alphanumeric),
            _ => false,
        },
    };
    let lone = entries().count() - entries().filter(near).count();
    if columns.is_empty() || columns.len() > COLUMNS || lone < LONE {
        return None;
    }
    let mut rising = contents::Order::default();
    for entry in entries() {
        if let Some((part, value)) = gaps::paged(&pieces[entry.number].text()) {
            rising.add(part, value, false);
        }
    }
    // The first view can join the name of the contents with the line above it.
    let named = || page.named() || pieces.iter().any(|p| gaps::name(&p.text()));
    // Numbers in front of a text can be those of its items, or of a table.
    if front && (rising.counts() || !named()) || !page.lists_as(&rising, named) {
        return None;
    }
    let (mut left, mut own) = (f32::MIN, Vec::with_capacity(columns.len()));
    for (i, column) in columns.iter().enumerate() {
        own.push(match front {
            true => {
                let next = columns.get(i + 1);
                ahead(&level, column, next.map_or(f32::MAX, |next| next.x0))?
            }
            false => area(&level, column, left)?,
        });
        left = column.x1;
    }
    let numbers = entries().map(|entry| entry.number).collect();
    Some(Found {
        columns: own,
        numbers,
        front,
    })
}

/// How many numbers of pages stand alone, or in one field with others.
fn alone(groups: &[Group]) -> usize {
    let number = |line: &Piece| gaps::paged(&line.text()).is_some();
    let rows = groups.iter().flat_map(|group| &group.rows);
    let fields = rows.flat_map(|row| {
        let single = row.cells.len() == 1;
        row.cells
            .iter()
            .filter(move |cell| single || cell.lines.len() > 1)
    });
    let lines = fields.map(|cell| cell.lines.iter().filter(|line| number(line)).count());
    lines.sum()
}

/// The groups of the pieces in the order in which they are painted, but for those of contents, which are
/// a group for each column.
fn sorted<'a>(pieces: &[Piece<'a>], found: &Found) -> Vec<Group<'a>> {
    let own = |places: &mut dyn Iterator<Item = usize>| {
        paint::groups(places.map(|i| pieces[i].clone()).collect())
    };
    let taken: HashSet<usize> = found.columns.iter().flatten().copied().collect();
    let numbers: HashSet<usize> = found.numbers.iter().copied().collect();
    let first = taken.iter().copied().min().unwrap_or(pieces.len());
    let mut out = own(&mut (0..first));
    for column in &found.columns {
        let mut own: Vec<Piece> = column.iter().map(|&i| pieces[i].clone()).collect();
        // A number in front of a title can have much larger type, and stand lower. It is on its first line.
        for at in 1..own.len() {
            if found.front && numbers.contains(&column[at - 1]) {
                let (em, y) = (own[at].em, own[at].y);
                let number = &mut own[at - 1];
                number.bits.iter_mut().for_each(|bit| bit.y += y - number.y);
                (number.em, number.y) = (em, y);
            }
        }
        let rows = paint::groups(own).into_iter().flat_map(|group| group.rows);
        out.push(Group::of(0, rows.collect()));
    }
    out.extend(own(
        &mut (first..pieces.len()).filter(|i| !taken.contains(i))
    ));
    out
}

/// A list marker has a style and an ordinal. Bare numbers, years and
/// decimals are also common beside charts and give no evidence of a list.
fn ordinal(text: &str) -> Option<(char, Vec<u16>)> {
    let text = text.trim();
    let first = text.chars().next()?;
    if let Some((hour, minute)) = text.split_once(':')
        && (1..=2).contains(&hour.len())
        && minute.len() == 2
        && hour
            .bytes()
            .chain(minute.bytes())
            .all(|b| b.is_ascii_digit())
    {
        let (h, m) = (hour.parse::<u16>().ok()?, minute.parse::<u16>().ok()?);
        return (h < 24 && m < 60).then(|| (':', vec![h * 60 + m]));
    }
    if text.ends_with(['条', '條', '조'])
        && let Some((ARTICLE, n)) = law(text)
        && n < u32::from(u16::MAX)
    {
        return Some((ARTICLE, vec![n as u16]));
    }
    if first.len_utf8() == text.len() {
        let start = match first {
            '①'..='⑳' => '①',
            '❶'..='❿' => '❶',
            '⑴'..='⒇' => '⑴',
            _ => return None,
        };
        return Some((start, vec![first as u16 - start as u16 + 1]));
    }
    if compose::marker(text) {
        let mark = text.strip_prefix('(').unwrap_or(text);
        let sign = mark.chars().last()?;
        let word = mark.strip_suffix(sign)?;
        if let [letter] = word.as_bytes()
            && letter.is_ascii_alphabetic()
        {
            return Some((sign, vec![1000 + u16::from(*letter)]));
        }
        return Some((sign, vec![word.parse().ok()?]));
    }
    if !first.is_ascii_digit() || !text.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return None;
    }
    let parts = clause(text).filter(|n| n.len() >= 3)?;
    Some(('.', parts))
}

/// A producer can draw a column of item markers separately from its text.
/// Move only the markers. Each has to count on with a neighbor, directly
/// to the left of the first line of the item, with both columns aligned.
fn marked(pieces: Vec<Piece<'_>>) -> Vec<Piece<'_>> {
    let candidate = |(i, p): (usize, &Piece)| {
        if !p.level() || p.bits.iter().map(|b| b.text.len()).sum::<usize>() > 16 {
            return None;
        }
        let last = p.bits.last()?.text.trim_end().chars().next_back()?;
        if last.is_ascii_alphabetic() {
            return None;
        }
        Some((i, ordinal(&p.text())?))
    };
    let marks: Vec<_> = pieces.iter().enumerate().filter_map(candidate).collect();
    if marks.len() < 2 {
        return pieces;
    }
    let level = Level::of(&pieces);
    let pair = |(i, marker): (usize, (char, Vec<u16>))| {
        let left: &Piece = &pieces[i];
        let right = level.beside(i).filter(|&j| pieces[j].x0 > left.x1);
        let j = right.min_by(|&a, &b| pieces[a].x0.total_cmp(&pieces[b].x0))?;
        let words = &pieces[j];
        let field = |k: usize| k != j && pieces[k].x0 > words.x1 + 2. * left.em;
        if level.before(j) != Some(i)
            || level.before(i).is_some()
            || level.beside(i).any(field)
            || (words.em - left.em).abs() > 0.25 * left.em
            || words.x0 - left.x1 > 20. * left.em
        {
            return None;
        }
        let text = words.text();
        let prose = text.chars().filter(|c| c.is_alphabetic()).nth(5).is_some();
        (prose && !text.contains(['=', '≈', '≠', '≤', '≥'])).then_some((i, j, marker))
    };
    let mut pairs: Vec<_> = marks.into_iter().filter_map(pair).collect();
    pairs.sort_by(|a, b| pieces[b.0].y.total_cmp(&pieces[a.0].y));
    let mut moves = HashMap::new();
    let times = pairs
        .iter()
        .filter(|(_, _, (mark, _))| *mark == ':')
        .take(3)
        .count();
    for two in pairs.windows(2) {
        let ((a, x, first), (b, y, next)) = (&two[0], &two[1]);
        let (top, below) = (&pieces[*a], &pieces[*b]);
        let step = (top.y - below.y) / top.em;
        let flush = (top.x0 - below.x0).abs().min((top.x1 - below.x1).abs());
        let continues = if first.0 == ':' {
            // The meetings of an agenda need not be one hour apart.
            times == 3 && first.1 < next.1
        } else {
            counts_on(&first.1, &next.1)
        };
        if (0.7..8.).contains(&step)
            && flush < top.em
            && (pieces[*x].x0 - pieces[*y].x0).abs() < top.em
            && first.0 == next.0
            && continues
        {
            moves.insert(*a, *x);
            moves.insert(*b, *y);
        }
    }
    if moves.iter().all(|(i, j)| *i + 1 == *j) {
        return pieces;
    }
    let mut order: Vec<_> = pieces.into_iter().enumerate().collect();
    order.sort_by_key(|(i, _)| moves.get(i).map_or((*i, true), |j| (*j, false)));
    order.into_iter().map(|(_, p)| p).collect()
}

/// The groups of these pieces. The numbers of contents stand beside their titles in them.
pub(super) fn groups<'a>(pieces: Vec<Piece<'a>>, page: &mut gaps::Page) -> Vec<Group<'a>> {
    let pieces = marked(pieces);
    let found = order(&pieces, page).map(|found| {
        let numbers: Vec<Piece> = found.numbers.iter().map(|&i| pieces[i].clone()).collect();
        (sorted(&pieces, &found), numbers)
    });
    let groups = gaps::beside(paint::groups(pieces), page);
    // Whole columns of numbers have found their titles without this.
    let Some((other, numbers)) = found.filter(|_| alone(&groups) > 0) else {
        return groups;
    };
    let other = gaps::beside(other, page);
    if alone(&other) * 2 > alone(&groups) {
        return groups;
    }
    page.count(numbers.iter());
    other
}
