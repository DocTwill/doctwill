//! The place of what a field shows in the lines of its page.
//!
//! A field has a rectangle and no line. What it shows is read with the words beside it, so it
//! takes their line, their size and, on a page with tags, their marked content.
use super::{is_box, Words, FIELD_FONT, NOTE_FONT, TICKED};
use crate::geometry::Rect;
use crate::layout::{TextSpan, STAMP};
use crate::structure::McidScope;
use crate::utils::safe_float_cmp;
use std::cell::Cell;
use std::collections::{HashMap, HashSet};

/// Runs around a field that are compared with it, at most.
const MAX_NEAR: usize = 4_000;
/// Runs and letters that are compared with the fields of a page, at most. The fields that are left
/// then stand where their rectangles are.
const MAX_WORK: usize = 1 << 26;
/// Between the sign of a button and a word, in letter sizes: less than a blank is no gap.
const GAP: f32 = 0.3;

/// The upright runs of a page by the height of their lines.
pub(super) struct Beside {
    lines: Vec<(f32, usize)>,
    /// The size of the largest letters.
    tallest: f32,
    /// The size that half of the letters have or more.
    usual: f32,
    /// What is left to compare.
    work: Cell<usize>,
}

/// The run for a field, and the run of the page that gave it its line, with whether that one
/// follows.
pub(super) type Placed = (TextSpan, Option<(usize, bool)>);

/// What is to be shown at a place of the page.
pub(super) struct Mark {
    pub place: Rect,
    pub answer: bool,
    pub words: Words,
    pub content: Option<(McidScope, u32)>,
    pub side: Side,
    /// Typed onto the page, where any word far away can stand on its line by chance.
    pub note: Option<usize>,
    /// Where the strokes or blanks begin and end that the page prints for it.
    pub room: Option<(f32, f32)>,
    /// A box whose height no other one of its column reaches into.
    pub apart: bool,
}

impl Mark {
    fn font(&self) -> String {
        let name = if self.answer {
            super::ANSWER_FONT
        } else {
            self.note.map_or(FIELD_FONT, |_| NOTE_FONT)
        };
        name.to_owned()
    }
}

/// Which words of the page stand on the line of a field.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Side {
    /// The label of a button, behind it or before it.
    Label,
    /// Those at the height of the field.
    Field,
    /// None: the name of a push button is no part of a line.
    Alone,
}

/// The part of a run below a field, by letters.
struct Covered {
    run: usize,
    from: usize,
    to: usize,
}

impl Beside {
    pub fn of(spans: &[TextSpan]) -> Self {
        Self::index(spans, |s| !s.text.trim().is_empty())
    }

    fn index(spans: &[TextSpan], wanted: impl Fn(&TextSpan) -> bool) -> Self {
        let upright = |(_, s): &(usize, &TextSpan)| {
            s.rotation_degrees == 0.0
                && s.wmode == 0
                && s.artifact_type.is_none()
                && s.bbox.y.is_finite()
                && s.bbox.x.is_finite()
                && wanted(s)
        };
        let runs = spans.iter().enumerate().filter(upright);
        let mut lines: Vec<_> = runs.map(|(i, s)| (s.bbox.y, i)).collect();
        lines.sort_by(|a, b| safe_float_cmp(a.0, b.0));
        let letters = |&(_, i): &(f32, usize)| (spans[i].font_size, spans[i].text.len());
        let mut sizes: Vec<_> = lines.iter().map(letters).collect();
        sizes.sort_by(|a, b| safe_float_cmp(a.0, b.0));
        let half = sizes.iter().map(|(_, n)| n).sum::<usize>() / 2;
        let mut passed = 0;
        let usual = sizes.iter().find(|(_, n)| {
            passed += n;
            passed > half
        });
        Self {
            tallest: sizes.last().map_or(1.0, |(size, _)| size.clamp(1.0, 100.0)),
            usual: usual.map_or(12.0, |(size, _)| *size),
            work: Cell::new(MAX_WORK),
            lines,
        }
    }

    /// The runs whose letters can reach a height between two others, the highest first.
    pub(super) fn near(&self, low: f32, high: f32) -> impl Iterator<Item = usize> + '_ {
        let from = self.lines.partition_point(|&(y, _)| y < low - self.tallest);
        let to = self.lines.partition_point(|&(y, _)| y <= high);
        let to = to.clamp(from, from + MAX_NEAR);
        let to = if self.may_take(to - from) { to } else { from };
        self.lines[from..to].iter().rev().map(|&(_, i)| i)
    }

    fn may_take(&self, work: usize) -> bool {
        let left = self.work.get().checked_sub(work);
        self.work.set(left.unwrap_or(0));
        left.is_some()
    }

    /// The letters that the page itself paints at the place of a field.
    fn covered(&self, spans: &[TextSpan], place: &Rect) -> Vec<Covered> {
        let edge = (0.1 * place.width).min(2.0);
        let (left, right) = (place.x + edge, place.right() - edge);
        let part = |run: usize| {
            let span = &spans[run];
            let middle = span.bbox.y + 0.3 * span.font_size;
            if !(place.y..=place.y + place.height).contains(&middle)
                || span.bbox.x >= right
                || span.bbox.right() <= left
                || !self.may_take(span.text.len())
            {
                return None;
            }
            let edges = letters(span);
            let middles = edges.windows(2).map(|e| (e[0] + e[1]) / 2.0);
            let mut inside = middles
                .enumerate()
                .filter(|(_, x)| (left..right).contains(x));
            if let Some((from, _)) = inside.next() {
                let to = inside.next_back().map_or(from, |(i, _)| i) + 1;
                return Some(Covered { run, from, to });
            }
            // A tab can be wider than a field that stands in it.
            let from = edges
                .windows(2)
                .position(|e| e[0] <= left && right <= e[1])?;
            let blank = span.text.chars().nth(from)?.is_whitespace();
            blank.then_some(Covered {
                run,
                from,
                to: from + 1,
            })
        };
        let high = place.y + place.height;
        self.near(place.y, high).filter_map(part).collect()
    }

    /// Whether the page itself paints the words of a field at its place, as a form does that was
    /// made flat and kept its fields.
    pub fn painted(&self, spans: &[TextSpan], place: &Rect, words: &str) -> bool {
        let place = Rect::new(
            place.x - 2.0,
            place.y - 2.0,
            place.width + 4.0,
            place.height + 4.0,
        );
        let mut parts = self.covered(spans, &place);
        parts.sort_by(|a, b| safe_float_cmp(spans[a.run].bbox.x, spans[b.run].bbox.x));
        let line = |c: &Covered| (spans[c.run].bbox.y * -10.0) as i64;
        parts.sort_by_key(line);
        let on_page: String = parts.iter().map(|c| text(&spans[c.run], c)).collect();
        let plain = |text: &str| -> String {
            let text = text.chars().filter(|c| c.is_alphanumeric());
            text.flat_map(char::to_lowercase).collect()
        };
        let (on_page_words, own) = (plain(&on_page), plain(words));
        if own.is_empty() {
            return on_page.trim() == words.trim();
        }
        on_page_words.contains(&own)
    }

    /// Whether the page prints a word at a place.
    pub fn has_word(&self, spans: &[TextSpan], place: &Rect) -> bool {
        let covered = self.covered(spans, place);
        let word = |part: &Covered| text(&spans[part.run], part).contains(char::is_alphanumeric);
        covered.iter().any(word)
    }

    /// Whether a run goes on with the word of another one that ends where it begins.
    fn goes_on(&self, spans: &[TextSpan], run: usize, from: f32) -> bool {
        let (y, size) = (spans[run].bbox.y, spans[run].font_size);
        self.near(y - 0.3 * size, y + 0.3 * size).any(|i| {
            let other = &spans[i];
            let ends = other.text.ends_with(|c: char| c.is_alphanumeric());
            let level = (other.bbox.y - y).abs() <= 0.3 * size;
            i != run && ends && level && (other.bbox.right() - from).abs() < 0.15 * size
        })
    }

    /// The page can print the box of a button itself, or the tick in it. It becomes the sign of
    /// the button then, for there is one box to be seen. A tick that is a run of its own is taken
    /// out: it says how the button stands, whose sign goes to its label.
    pub fn fill_box(&self, spans: &mut [TextSpan], place: &Rect, sign: &mut char) -> bool {
        let covered = self.covered(spans, place);
        let mut marks = covered.iter().filter_map(|part| {
            let run = &spans[part.run];
            let signs: Vec<char> = run.text.chars().collect();
            let mut inside = (part.from..part.to).filter(|&at| !signs[at].is_whitespace());
            let (at, None) = (inside.next()?, inside.next()) else {
                return None;
            };
            let c = signs[at];
            let blank = |at: usize| signs.get(at).is_none_or(|c| c.is_whitespace());
            let apart = blank(at + 1) && (at == 0 || blank(at - 1));
            // A font can give its box or its tick any sign, and no other sign is as wide.
            let own = || {
                let edges = letters(run);
                let wide = edges[at + 1] - edges[at] >= 0.4 * place.width.min(place.height);
                wide && apart && (!c.is_alphanumeric() || is_symbol_font(&run.font_name))
            };
            // The letter that crosses a box ends "Fax" too, and a box can be laid over it.
            let tick = is_tick(c)
                && (!c.is_alphabetic()
                    || apart && (at > 0 || !self.goes_on(spans, part.run, run.bbox.x)));
            (is_box(c) || tick || own()).then_some((part.run, at, c))
        });
        let Some((run, at, c)) = marks.next() else {
            return false;
        };
        // A tick that is painted over the sign of a box is no sign of its own.
        let others: Vec<_> = marks
            .filter(|(_, _, c)| is_box(*c) || is_tick(*c))
            .collect();
        let ticked = is_tick(c) || others.iter().any(|(_, _, c)| is_tick(*c));
        *sign = if ticked { TICKED } else { *sign };
        let lone = |run: usize| spans[run].text.trim().chars().count() == 1;
        if is_tick(c) && lone(run) && others.is_empty() {
            spans[run].text.clear();
            return false;
        }
        let mut write = |run: usize, at: usize, sign: char| {
            let signs = spans[run].text.chars().enumerate();
            let text: String = signs.map(|(i, c)| if i == at { sign } else { c }).collect();
            spans[run].text = if text.trim().is_empty() {
                String::new()
            } else {
                text
            };
        };
        write(run, at, *sign);
        for (run, at, _) in others {
            write(run, at, ' ');
        }
        true
    }

    /// What the page prints inside a box names it: "Mr." and "Mrs." with a box around each, or a
    /// box to be ticked with its label. The sign stands before it then.
    pub fn name_box(&self, spans: &mut [TextSpan], place: &Rect, sign: char) -> bool {
        let mut covered = self.covered(spans, place);
        covered.retain(|part| text(&spans[part.run], part).contains(char::is_alphanumeric));
        let [part] = &covered[..] else {
            return false;
        };
        let signs: Vec<char> = spans[part.run].text.chars().collect();
        let from = (part.from..part.to).find(|&at| !signs[at].is_whitespace());
        let from = from.unwrap_or(part.from);
        // The page can print a box of its own before the word.
        if is_box(signs[from]) {
            let own = |(i, c)| if i == from { sign } else { c };
            spans[part.run].text = signs.into_iter().enumerate().map(own).collect();
            return true;
        }
        let apart = |at: Option<&char>| at.is_none_or(|c| !c.is_alphanumeric());
        let before = from.checked_sub(1).and_then(|at| signs.get(at));
        if !apart(before) || !apart(signs.get(part.to)) {
            return false;
        }
        if signs.iter().any(|&c| crate::text::bidi::rtl_letter(c)) {
            return false;
        }
        let edges = letters(&spans[part.run]);
        let mut widths: Vec<f32> = edges.windows(2).map(|e| e[1] - e[0]).collect();
        let first = signs[..from].iter().all(|c| c.is_whitespace());
        if first {
            // The sign and a blank stand between the word before the box and the one in it.
            let (word, line) = (edges[from], &spans[part.run]);
            let (y, size) = (line.bbox.y, line.font_size);
            let ends = self.near(y - 0.5 * size, y + 0.5 * size).filter_map(|i| {
                let b = &spans[i].bbox;
                let own = i != part.run && (b.y - y).abs() <= 0.5 * size && b.x < word;
                own.then(|| b.right())
            });
            let end = ends.fold(f32::NEG_INFINITY, f32::max).min(word);
            let mut left = place.x.min(word - 0.5 * size);
            let mut blank = 0.25 * size;
            if left < end + blank {
                blank = 0.35 * (word - end);
                left = end + blank;
            }
            let run = &mut spans[part.run];
            run.bbox.width = run.bbox.right() - left;
            run.bbox.x = left;
            widths.splice(..from, [word - blank - left, blank]);
        } else {
            // The others have the blank before them.
            let room = widths[from - 1] / 3.0;
            widths.splice(from - 1..from, [room; 3]);
        }
        let run = &mut spans[part.run];
        let ahead = if first { &[] } else { &signs[..from] };
        let words = ahead.iter().copied().chain([sign, ' ']);
        run.text = words.chain(signs[from..].iter().copied()).collect();
        run.char_widths = widths;
        run.char_x_offsets.clear();
        true
    }

    /// Cut the runs that go on below a field, so that what it shows stands between their words.
    /// Blanks and the dots or strokes to write on make room for it.
    pub fn make_room(&self, spans: &mut Vec<TextSpan>, marks: &mut [Mark]) -> bool {
        let mut cuts: Vec<(Covered, usize)> = Vec::new();
        for (n, mark) in marks.iter().enumerate() {
            let covered = self.covered(spans, &mark.place).into_iter();
            let room = covered.filter(|part| {
                let run = &spans[part.run];
                is_room(&text(run, part)) && !run.text.chars().any(crate::text::bidi::rtl_letter)
            });
            cuts.extend(room.map(|part| (part, n)));
        }
        if cuts.is_empty() {
            return false;
        }
        cuts.sort_by_key(|(part, _)| (part.run, part.from));
        let mut cut = Vec::with_capacity(spans.len() + cuts.len());
        let mut cuts = cuts.into_iter().peekable();
        for (i, run) in std::mem::take(spans).into_iter().enumerate() {
            if cuts.peek().is_none_or(|(part, _)| part.run != i) {
                cut.push(run);
                continue;
            }
            let edges = letters(&run);
            let (mut from, mut last) = (0, None::<usize>);
            // One stroke to write on can be longer than its field, and dots or cells go on behind the
            // letters that somebody typed onto them.
            let signs: Vec<char> = run.text.chars().collect();
            while let Some((part, n)) = cuts.next_if(|(part, _)| part.run == i) {
                let typed = marks[n].note.is_some();
                let stroke = |at: &usize| {
                    matches!(signs[*at], '_' | '.' | '…') || typed && signs[*at] == '|'
                };
                let over = typed || signs[part.from..part.to].contains(&'_');
                let before = (from..part.from)
                    .rev()
                    .take_while(|at| over && stroke(at))
                    .count();
                let after = (from.max(part.to)..signs.len())
                    .take_while(|at| over && stroke(at))
                    .count();
                let (start, end) = (part.from - before, from.max(part.to) + after);
                cut.extend(piece(&run, &edges, from, start));
                // What stands on the strokes stands for all of them, up to the next field.
                let mut left = edges[start];
                if let Some(last) = last.filter(|_| from > part.from) {
                    left = marks[n].place.x;
                    if let Some(room) = &mut marks[last].room {
                        room.1 = room.1.min(left);
                    }
                }
                from = from.max(end);
                last = Some(n);
                let middle = run.bbox.y + 0.3 * run.font_size;
                if (middle - marks[n].words.middle).abs() < run.font_size {
                    let (from, to) = marks[n].room.unwrap_or((left, edges[end]));
                    marks[n].room = Some((from.min(left), to.max(edges[end])));
                }
            }
            cut.extend(piece(&run, &edges, from, edges.len() - 1));
        }
        *spans = cut;
        true
    }

    /// The run whose line a field shares: the nearest one at its side. Words above, below or
    /// under a field stand on lines of their own.
    pub fn anchor(&self, spans: &[TextSpan], mark: &Mark) -> Option<usize> {
        let (place, line) = (&mark.place, &mark.words);
        let (mut left, mut right) = (place.x, place.right());
        if let Some((from, to)) = mark.room.filter(|_| mark.note.is_some()) {
            (left, right) = (left.min(from), right.max(to));
        }
        // The middle of the letters beside a field lies between its lower and its upper edge.
        let (low, high) = (place.y, place.y + place.height);
        let beside = |i: usize| {
            let run = &spans[i];
            // The letters of one line are not twice as large as others in it.
            let large = mark.side == Side::Field && run.font_size > 2.0 * line.size;
            if large || run.text.is_empty() {
                return None;
            }
            let middle = run.bbox.y + 0.3 * run.font_size;
            let more = (0.6 * run.font_size - 0.5 * place.height).max(0.1 * run.font_size);
            let (before, after) = (left - run.bbox.right(), run.bbox.x - right);
            // The words behind the last line of a text follow all of its lines.
            if after > before && (middle - line.last).abs() < (middle - line.middle).abs() {
                return None;
            }
            let gap = before.max(after);
            if mark.note.is_some() && gap > LABEL * run.font_size {
                return None;
            }
            let aside = gap > -0.25 * run.bbox.width.min(right - left).max(run.font_size);
            (aside && (low - more..=high + more).contains(&middle)).then_some((
                i,
                middle - line.middle,
                before,
                after,
            ))
        };
        let near = self
            .near(low - self.tallest, high + self.tallest)
            .filter_map(beside);
        if mark.side != Side::Label {
            let near: Vec<_> = near.collect();
            let distance = |&(_, off, before, after): &(usize, f32, f32, f32)| {
                off.abs() + 0.05 * f32::max(before, after).max(0.0)
            };
            let nearest = |a: &&(usize, f32, f32, f32), b: &&(usize, f32, f32, f32)| {
                safe_float_cmp(distance(a), distance(b))
            };
            let &(first, _, before, after) = near.iter().min_by(nearest)?;
            if after > before {
                return Some(first);
            }
            // A label of several lines beside a high field ends before the words of the field.
            let ahead = near.iter().filter(|(_, _, before, after)| before >= after);
            let mut ahead: Vec<_> = ahead.map(|&(i, ..)| &spans[i]).collect();
            ahead.sort_by(|a, b| safe_float_cmp(b.bbox.y, a.bbox.y));
            let mut last = &spans[first];
            let size = last.font_size;
            for next in ahead {
                let (a, b) = (&last.bbox, &next.bbox);
                let under = a.x.max(b.x) < a.right().min(b.right());
                if under && (0.5 * size..1.6 * size).contains(&(a.y - b.y)) {
                    last = next;
                }
            }
            let (y, x) = (last.bbox.y, last.bbox.x);
            let on_line = near.iter().map(|&(i, ..)| i).filter(|&i| {
                let b = &spans[i].bbox;
                b.x >= x && b.x < left && (b.y - y).abs() < 0.3 * size
            });
            return on_line.max_by(|&a, &b| safe_float_cmp(spans[a].bbox.x, spans[b].bbox.x));
        }
        // The label of a box can have two lines beside it, one as far from its middle as the other:
        // it follows the box from its first one on, or ends before it with its last one. Else the
        // farther one is the label of the box above or below.
        let near: Vec<_> = near.collect();
        let level = |before: bool| {
            let side = near.iter().filter(move |&&(i, _, ahead, after)| {
                (after <= ahead) == before && ahead.max(after) <= LABEL * spans[i].font_size
            });
            let off = |n: &(usize, f32, f32, f32)| n.1.abs();
            let least = side.clone().map(off).fold(f32::INFINITY, f32::min);
            side.filter(move |n| off(n) <= least + 0.25 * spans[n.0].font_size)
        };
        let nearest = |a: &&(usize, f32, f32, f32), b: &&(usize, f32, f32, f32)| {
            safe_float_cmp(a.1.abs(), b.1.abs())
        };
        let first = level(false).max_by(|a, b| safe_float_cmp(a.1, b.1));
        let last = level(true).min_by(|a, b| safe_float_cmp(a.1, b.1));
        // At a break in a longer question the text may come very close
        // to a box. Its label is on the box's own level, unless the two
        // lines that straddle the box actually form a label themselves.
        let straddles = |a: &(usize, f32, f32, f32), left: bool| {
            let own = &spans[a.0];
            let em = own.font_size;
            if !mark.apart || a.1.abs() < 0.2 * em {
                return false;
            }
            near.iter().any(|&(i, off, before, after)| {
                (after <= before) == left
                    && before.max(after) <= LABEL * em
                    && off * a.1 < 0.
                    && off.abs() > 0.2 * em
                    && (0.6 * em..1.6 * em).contains(&(off - a.1).abs())
                    && (spans[i].bbox.x - own.bbox.x).abs() < 0.25 * em
                    && (spans[i].font_size - em).abs() < 0.1 * em
            })
        };
        let off = |n: &(usize, f32, f32, f32)| n.1.abs() / spans[n.0].font_size.max(1.);
        let label = match (first, last) {
            (Some(first), Some(last)) if off(first) < 0.15 && off(last) > 0.25 => {
                Some(if straddles(last, true) { last } else { first })
            }
            (Some(first), Some(last)) if off(last) < 0.15 && off(first) > 0.25 => {
                Some(if straddles(first, false) { first } else { last })
            }
            (Some(first), Some(last)) if first.3 > last.2 => Some(last),
            (Some(first), _) => Some(first),
            (None, last) => last,
        };
        let &(mut label, _, before, after) = label.or_else(|| near.iter().min_by(nearest))?;
        // A box as high as several lines stands beside the middle of its label, which begins with
        // the highest line beside it.
        if mark.apart && after > before {
            let mut above: Vec<_> = near.iter().map(|&(i, ..)| i).collect();
            above.sort_by(|&a, &b| safe_float_cmp(spans[a].bbox.y, spans[b].bbox.y));
            for i in above {
                let (own, next, size) = (&spans[label], &spans[i], spans[label].font_size);
                let same = (next.bbox.x - own.bbox.x).abs() < 0.3 * size
                    && (next.font_size - size).abs() < 0.1 * size;
                let up = next.bbox.y - own.bbox.y;
                if same && (0.5 * size..1.5 * size).contains(&up) {
                    label = i;
                }
            }
        }
        Some(label)
    }

    /// The run above or below a field that has none beside it, and whether it follows.
    fn above_or_below(&self, spans: &[TextSpan], mark: &Mark) -> Option<(usize, bool)> {
        let (place, size) = (&mark.place, self.usual);
        let (low, high) = (place.y - 2.0 * size, place.y + place.height + 2.0 * size);
        let over = |i: usize| {
            let b = &spans[i].bbox;
            let common = b.right().min(place.right()) - b.x.max(place.x);
            (common > 0.0).then(|| (i, b.y + 0.3 * spans[i].font_size - mark.words.middle))
        };
        let near: Vec<_> = self.near(low, high).filter_map(over).collect();
        // What lies over other words, as a stamp does, is painted after them.
        if near.iter().any(|(_, off)| off.abs() < 0.5 * size) {
            return None;
        }
        let above = near.iter().filter(|(_, off)| *off > 0.0);
        let above = above.min_by(|a, b| safe_float_cmp(a.1, b.1));
        let below = near.iter().filter(|(_, off)| *off < 0.0);
        let below = below.max_by(|a, b| safe_float_cmp(a.1, b.1));
        above
            .map(|&(i, _)| (i, false))
            .or(below.map(|&(i, _)| (i, true)))
    }

    /// Whether what a field shows is painted over a line of the page, as a stamp is. Where
    /// something is to be written a page has a word or two at most, such as the order of a date.
    fn is_stamp(&self, spans: &[TextSpan], words: &Words) -> bool {
        let Some((left, right)) = words.across else {
            return false;
        };
        let (low, high) = (words.middle - 0.3 * words.size, 0.6 * words.size);
        let covered = self.covered(spans, &Rect::new(left, low, right - left, high));
        let count = |part: &Covered| {
            let text = text(&spans[part.run], part);
            let words = text.split_whitespace();
            words.filter(|w| w.contains(char::is_alphanumeric)).count()
        };
        covered.iter().map(count).sum::<usize>() > 2
    }

    /// The run for what a field shows, on the line of the words beside it.
    pub fn run(&self, spans: &[TextSpan], mark: Mark) -> Placed {
        let (place, line) = (&mark.place, &mark.words);
        if let Some((degrees, x, y, length)) = line.turned {
            // They are no title either.
            let size = line.size.min(self.usual);
            let run = TextSpan {
                bbox: Rect::new(x, y, length, size),
                font_name: mark.font(),
                font_size: size,
                rotation_degrees: degrees,
                text: mark.words.text,
                ..TextSpan::default()
            };
            return (run, None);
        }
        let stamp = mark.side == Side::Field && self.is_stamp(spans, line);
        let anchor = match mark.side {
            Side::Alone => None,
            _ if stamp => None,
            _ => self.anchor(spans, &mark),
        };
        // Without a neighbour it is no larger than the text of the page, for it is no title.
        let size = anchor.map_or(line.size.min(self.usual), |i| spans[i].font_size);
        let y = anchor.map_or(line.middle - 0.3 * line.size, |i| spans[i].bbox.y);
        let middle = place.x + place.width / 2.0;
        let (mut from, mut to) = (f32::NEG_INFINITY, f32::INFINITY);
        for i in self.near(y - 0.5 * size, y + 0.5 * size) {
            let b = &spans[i].bbox;
            if stamp || (b.y - y).abs() > 0.5 * size || spans[i].text.is_empty() {
                continue;
            }
            if b.x + b.width / 2.0 < middle {
                from = from.max(b.right() + GAP * size);
            } else {
                to = to.min(b.x - GAP * size);
            }
        }
        let n = line.text.chars().count();
        // What a field holds stands for the whole field before the next words of its line.
        let more = to.is_finite();
        let (start, wide, room) = match (mark.side, line.across) {
            (Side::Label, _) => {
                let wide = place.width.min(place.height.max(size));
                (place.x, wide, wide)
            }
            (Side::Field, Some((left, right))) if more => {
                (left, right - left, place.right() - left)
            }
            (_, Some((left, right))) => (left, right - left, right - left),
            _ => {
                let wide = place.width.min(0.5 * size * n as f32);
                (place.x, wide, if more { place.width } else { wide })
            }
        };
        let (start, room) = match mark.room {
            Some((left, right)) if left < right => {
                (start.min(left), room.max(right - start.min(left)))
            }
            _ => (start, room),
        };
        // A sign without room between two words is as wide as a thin blank.
        let least = 0.2 * size;
        let left = start.max(from).min((to - least).max(start.min(to)));
        // The next words can begin where this field ends, or the ones in it do.
        let own = if mark.side == Side::Label {
            wide
        } else {
            wide - GAP * size
        };
        let room = (room - GAP * size).max(own);
        let right = (left + room).min(to).max(left + least);
        let letter = wide.min(right - left) / n.max(1) as f32;
        let mut widths = vec![letter; n];
        if let Some(last) = widths.last_mut() {
            *last = (right - left - letter * (n - 1) as f32).max(letter);
        }
        let content = anchor.and_then(|i| Some((spans[i].mcid_scope.clone()?, spans[i].mcid?)));
        let (scope, mcid) = mark.content.clone().or(content).unzip();
        let follows = |i: usize| spans[i].bbox.x + spans[i].bbox.width / 2.0 >= middle;
        let beside = match anchor {
            Some(i) => Some((i, follows(i))),
            None => self.above_or_below(spans, &mark),
        };
        let run = TextSpan {
            bbox: Rect::new(left, y, right - left, size),
            font_name: mark.font(),
            font_size: size,
            char_widths: widths,
            // A text of the file is stored in reading order (ISO 32000-1, 7.9.2.2).
            rtl_draw_logical: !line.painted && line.text.chars().any(crate::text::bidi::rtl_letter),
            mcid,
            mcid_scope: scope,
            rotation_degrees: if stamp { STAMP } else { 0.0 },
            text: mark.words.text,
            ..TextSpan::default()
        };
        (run, beside)
    }
}

/// Words farther away from a box, in letter sizes, are not taken for its label.
pub(super) const LABEL: f32 = 2.5;

/// How far away words can end before a box and be its label, in letter sizes. A colon points to what
/// follows, and a column of boxes stands behind the longest of its labels.
pub(super) fn reach(before: &str) -> f32 {
    if before.trim_end().ends_with([':', '：']) {
        4.0 * LABEL
    } else {
        LABEL
    }
}

/// Whether a run is a part of a row of points that leads from some words to a box.
pub(super) fn is_leader(text: &str) -> bool {
    let mut signs = text.chars().filter(|c| !c.is_whitespace()).peekable();
    signs.peek().is_some() && signs.all(|c| matches!(c, '.' | '…' | '‥' | '·' | '․'))
}

/// Take the points that lead to a box from the end of its label. A point behind a letter ends a
/// sentence, one behind a blank leads somewhere, and so do several.
fn drop_points(run: &mut TextSpan) -> bool {
    let letters: Vec<char> = run.text.chars().collect();
    let point = |c: &char| matches!(c, '.' | '…' | '‥' | '·' | '․');
    let end = letters
        .iter()
        .rposition(|c| !point(c) && !c.is_whitespace());
    let end = end.map_or(0, |at| at + 1);
    let own = letters[end..].iter().take_while(|c| point(c)).count();
    let end = if own < 3 { end + own } else { end };
    if end == 0 || !letters[end..].iter().any(point) {
        return false;
    }
    let edges = self::letters(run);
    if let Some(label) = piece(run, &edges, 0, end) {
        *run = label;
    }
    true
}

/// Put the signs of buttons into the runs of their labels, so that nothing comes between the two.
/// The row of points between a label and its box goes: it is left with no text. Gives back the
/// signs that have no label: the boxes of a grid, whose labels stand above and at the side.
pub(super) fn join_labels(spans: &mut [TextSpan], signs: Vec<Placed>) -> Vec<Placed> {
    let (signs, anchors): (Vec<_>, Vec<_>) = signs.into_iter().unzip();
    if signs.is_empty() {
        return Vec::new();
    }
    let (words, boxes) = (Beside::of(spans), Beside::of(&signs));
    let blanks = Beside::index(spans, |s| s.text.trim().is_empty());
    let leads: Vec<bool> = spans.iter().map(|s| is_leader(&s.text)).collect();
    let rtl = |s: &TextSpan| s.text.chars().any(crate::text::bidi::rtl_letter);
    let rtl: Vec<bool> = spans.iter().map(rtl).collect();
    // One small box can be aligned with the middle or the last of
    // several lines. Follow a single label of aligned continuations,
    // but never borrow lines belonging to another box of the column.
    let endpoint = |index: usize, run: usize, side: usize| {
        let sign = &signs[index];
        let own = &spans[run];
        let em = own.font_size;
        if !own.text.contains(char::is_whitespace)
            || own.mcid.is_some()
            || own.rtl_place.is_some()
            || !em.is_finite()
            || em <= 0.
        {
            return None;
        }
        let y = own.bbox.y;
        let low = y - 3.2 * em;
        let high = y + 3.2 * em;
        if boxes
            .near(low, high)
            .any(|k| k != index && (signs[k].bbox.x - sign.bbox.x).abs() < em)
        {
            return None;
        }
        let same = |&k: &usize| {
            let s = &spans[k];
            let gap = if side == 0 {
                sign.bbox.x - s.bbox.right()
            } else {
                s.bbox.x - sign.bbox.right()
            };
            (low..=high).contains(&s.bbox.y)
                && (s.bbox.x - own.bbox.x).abs() < 0.25 * em
                && (s.font_size - em).abs() < 0.1 * em
                && s.font_name == own.font_name
                && s.mcid.is_none()
                && !s.is_invisible
                && s.rtl_place.is_none()
                && !rtl[k]
                && (-0.2 * em..LABEL * em).contains(&gap)
        };
        let mut lines: Vec<_> = words.near(low, high).filter(same).take(5).collect();
        if !(3..=4).contains(&lines.len()) || !lines.contains(&run) {
            return None;
        }
        lines.sort_by(|&a, &b| spans[b].bbox.y.total_cmp(&spans[a].bbox.y));
        let first = &spans[lines[0]];
        let step = first.bbox.y - spans[lines[1]].bbox.y;
        if !(0.8 * em..1.6 * em).contains(&step)
            || !first.text.trim_start().starts_with(char::is_uppercase)
        {
            return None;
        }
        if !lines.windows(2).all(|pair| {
            let (a, b) = (&spans[pair[0]], &spans[pair[1]]);
            (a.bbox.y - b.bbox.y - step).abs() < 0.2 * em
                && !a.text.trim_end().ends_with(['.', ':', '?', '!'])
                && b.text.trim_start().starts_with(char::is_lowercase)
        }) {
            return None;
        }
        Some(if side == 0 { *lines.last()? } else { lines[0] })
    };
    let look = |(i, sign): (usize, &TextSpan)| {
        let mut sides = [None::<(usize, f32)>, None];
        let mut nearest = [f32::INFINITY; 2];
        let half = 0.5 * sign.font_size;
        let line = |s: &TextSpan| (s.bbox.y - sign.bbox.y).abs() <= half;
        let gaps = |s: &TextSpan| [sign.bbox.x - s.bbox.right(), s.bbox.x - sign.bbox.right()];
        for j in boxes.near(sign.bbox.y - half, sign.bbox.y + half) {
            if i != j && line(&signs[j]) {
                for (near, gap) in nearest.iter_mut().zip(gaps(&signs[j])) {
                    *near = if gap > -half { near.min(gap) } else { *near };
                }
            }
        }
        let mut leaders: Vec<&Rect> = Vec::new();
        for j in words.near(sign.bbox.y - half, sign.bbox.y + half) {
            if !line(&spans[j]) || spans[j].text.is_empty() {
                continue;
            }
            if leads[j] {
                leaders.push(&spans[j].bbox);
                continue;
            }
            for (side, gap) in gaps(&spans[j]).into_iter().enumerate() {
                if gap > -half && gap < nearest[side] {
                    nearest[side] = gap;
                    sides[side] = Some((j, gap.max(0.0)));
                }
            }
        }
        // Points lead from the end of the label to the box.
        if let Some((_, gap)) = &mut sides[0] {
            leaders.sort_by(|a, b| safe_float_cmp(b.x, a.x));
            let from = leaders.iter().fold(sign.bbox.x, |from, point| {
                let near = (-half..=LABEL * sign.font_size).contains(&(from - point.right()));
                if near {
                    point.x
                } else {
                    from
                }
            });
            *gap = (*gap - (sign.bbox.x - from)).max(0.0);
        }
        // Next to another box without a word between them it belongs to a grid.
        let alone = (0..2).any(|side| nearest[side].is_finite() && sides[side].is_none());
        if !alone
            && sides[0].is_some_and(|(j, gap)| {
                rtl[j]
                    && gap < 1.8 * sign.font_size
                    && spans[j].rtl_place.map_or(
                        spans[j].rtl_draw_logical && spans[j].rtl_keep_order,
                        |(_, place)| place == 0,
                    )
                    && !spans[j].is_invisible
            })
        {
            return [sides[0], None];
        }
        // Locating the field has already accounted for the baseline
        // of the box and for labels spanning it. Do not lose that
        // information when measuring the horizontal gaps.
        if let ([Some((a, _)), Some((b, _))], Some((target, follows))) = (sides, anchors[i]) {
            let chosen = usize::from(follows);
            let other = 1 - chosen;
            let common = [a, b][chosen] == target && !rtl[a] && !rtl[b];
            let apart = (spans[a].bbox.y - spans[b].bbox.y).abs() > 0.25 * sign.font_size;
            if common
                && apart
                && !alone
                && leaders.is_empty()
                && sides[chosen].is_some_and(|(_, gap)| gap <= LABEL * sign.font_size)
            {
                sides[other] = None;
            }
        }
        let label = |side: Option<(usize, f32)>, far: f32| {
            side.filter(|&(j, gap)| !alone && gap <= far * sign.font_size && !rtl[j])
        };
        let far = sides[0].map_or(LABEL, |(j, _)| reach(&spans[j].text));
        let mut found = [label(sides[0], far), label(sides[1], LABEL)];
        if leaders.is_empty() && found[0].is_some() != found[1].is_some() {
            let side = usize::from(found[1].is_some());
            if let Some((run, _)) = &mut found[side] {
                *run = endpoint(i, *run, side).unwrap_or(*run);
            }
        }
        found
    };
    let sides: Vec<_> = signs.iter().enumerate().map(look).collect();
    let clear = |sides: &[Option<(usize, f32)>; 2]| match *sides {
        [Some(_), None] => Some(0),
        [None, Some(_)] => Some(1),
        [Some((_, left)), Some((_, right))] if left < 0.7 * right => Some(0),
        [Some((_, left)), Some((_, right))] if right < 0.7 * left => Some(1),
        _ => None,
    };
    // Boxes one below the other have their labels on the same side, or have none.
    let column = |sign: &TextSpan| (sign.bbox.x / 6.0).round() as i32;
    let mut columns: HashMap<i32, [i32; 3]> = HashMap::new();
    let mut page = [0; 2];
    for (sign, sides) in signs.iter().zip(&sides) {
        let side = clear(sides);
        let at = side.or(sides[0].is_none().then_some(2));
        if let Some(at) = at {
            columns.entry(column(sign)).or_default()[at] += 1;
        }
        if let Some(side) = side {
            page[side] += 1;
        }
    }
    let mut taken = HashSet::new();
    let mut shifts = HashMap::<u32, i32>::new();
    let mut left = Vec::new();
    for ((mut sign, anchor), sides) in signs.into_iter().zip(anchors).zip(&sides) {
        let [before, after, none] = columns.get(&column(&sign)).copied().unwrap_or_default();
        let usual = if before != after {
            usize::from(after > before)
        } else {
            usize::from(page[1] >= page[0])
        };
        let side = clear(sides).unwrap_or(usual);
        let label = sides[side].filter(|_| none <= before + after);
        match label {
            Some((run, _)) if taken.insert((run, side)) => {
                if side == 0 && rtl[run] {
                    let before = spans[run].text.chars().count();
                    prefix_rtl(&mut spans[run], &sign);
                    if let Some((line, _)) = spans[run].rtl_place {
                        shifts.insert(line, spans[run].text.chars().count() as i32 - before as i32);
                    }
                    drop_blanks(spans, run, &blanks);
                    continue;
                }
                if side == 0 {
                    let mut led = drop_points(&mut spans[run]);
                    let (from, to) = (spans[run].bbox.right(), sign.bbox.x);
                    let half = 0.5 * sign.font_size;
                    for j in words.near(sign.bbox.y - half, sign.bbox.y + half) {
                        let b = &spans[j].bbox;
                        let line = b.y >= sign.bbox.y - half;
                        if leads[j] && line && b.x >= from - GAP && b.right() <= to + GAP {
                            spans[j].text.clear();
                            led = true;
                        }
                    }
                    // Without the points the box stands next to its label.
                    if led {
                        sign.bbox.x = to.min(from + half);
                    }
                }
                put(&mut spans[run], &sign, side == 1);
                drop_blanks(spans, run, &blanks);
            }
            _ => left.push((sign, anchor)),
        }
    }
    // Each subsequent run in this logical line starts after the
    // sign and its intervening space.
    if !shifts.is_empty() {
        for span in spans {
            if let Some((line, at)) = &mut span.rtl_place {
                if *at != 0 {
                    *at = at.saturating_add_signed(shifts.get(line).copied().unwrap_or_default());
                }
            }
        }
    }
    left
}

/// A column of printed check boxes may be painted in a single pass,
/// after all their questions. Match only a lone box and a single nearby
/// label on each line. A row of table cells gives several candidates.
pub(super) fn printed_choices(spans: &mut Vec<TextSpan>) {
    let state = |s: &TextSpan| matches!(s.text.trim(), "☐" | "☒" | "☑");
    if spans.len() > 20_000 || spans.iter().filter(|s| state(s)).nth(1).is_none() {
        return;
    }
    let mut order: Vec<_> = (0..spans.len())
        .filter(|&i| !spans[i].text.trim().is_empty())
        .collect();
    order.sort_by(|&a, &b| spans[a].bbox.y.total_cmp(&spans[b].bbox.y));
    let plain = |s: &TextSpan| {
        !super::is_field(s)
            && s.mcid.is_none()
            && !s.is_invisible
            && !s.mirrored
            && s.artifact_type.is_none()
            && s.wmode == 0
            && s.rotation_degrees == 0.
            && s.rtl_place.is_none()
    };
    let candidate = |line: &[usize]| {
        let &[a, b] = line else {
            return None;
        };
        let (sign, word) = if state(&spans[a]) { (a, b) } else { (b, a) };
        let (s, w) = (&spans[sign], &spans[word]);
        if !state(s)
            || !plain(s)
            || !plain(w)
            || !w.text.contains(char::is_alphabetic)
            || w.text.chars().any(crate::text::bidi::rtl_letter)
        {
            return None;
        }
        let before = s.bbox.x < w.bbox.x;
        let gap = if before {
            w.bbox.x - s.bbox.right()
        } else {
            s.bbox.x - w.bbox.right()
        };
        let reach = if !before && w.text.split_whitespace().nth(2).is_some() {
            10.0
        } else {
            LABEL
        };
        (-0.1 * w.font_size..reach * w.font_size)
            .contains(&gap)
            .then_some((sign, word, before))
    };
    let lines = order
        .chunk_by(|&a, &b| (spans[a].bbox.y - spans[b].bbox.y).abs() < 0.25 * spans[a].font_size);
    let paired: Vec<_> = lines.filter_map(candidate).collect();
    // Both edges repeat, with the labels in one pass and the signs in another.
    let mut found = Vec::new();
    for group in paired.chunk_by(|&(a, b, left), &(c, d, next)| {
        let near = 0.3 * spans[b].font_size;
        left == next
            && (spans[a].bbox.x - spans[c].bbox.x).abs() < near
            && (spans[b].bbox.x - spans[d].bbox.x).abs() < near
    }) {
        if group.len() < 2 {
            continue;
        }
        // A trailing answer column may stand farther away. Require
        // several questions and an explicit checked answer then.
        let wide = group
            .iter()
            .any(|&(s, w, _)| spans[s].bbox.x - spans[w].bbox.right() > LABEL * spans[w].font_size);
        if wide && (group.len() < 3 || group.iter().all(|&(s, _, _)| spans[s].text.trim() == "☐"))
        {
            continue;
        }
        let last = group
            .iter()
            .map(|&(_, i, _)| spans[i].sequence)
            .max()
            .unwrap_or_default();
        if group.iter().all(|&(j, _, _)| spans[j].sequence > last) {
            found.extend_from_slice(group);
        }
    }
    if found.is_empty() {
        return;
    }
    let mut remove = vec![false; spans.len()];
    for (sign, word, first) in found {
        let mut mark = std::mem::take(&mut spans[sign]);
        mark.text = if mark.text.trim() == "☐" {
            "☐"
        } else {
            "☒"
        }
        .to_string();
        put(&mut spans[word], &mark, first);
        remove[sign] = true;
    }
    let mut remove = remove.into_iter();
    spans.retain(|_| !remove.next().unwrap_or(false));
}

/// The containing Arabic or Hebrew line has already been put in logical
/// order. Prepend the sign there while retaining the physical glyph
/// positions of the words to its left.
fn prefix_rtl(run: &mut TextSpan, sign: &TextSpan) {
    let words = run.text.trim_start();
    let skip = run.text.chars().count() - words.chars().count();
    let left = run.bbox.right();
    let gap = (sign.bbox.x - left).max(0.);
    let mut glyphs = vec![(sign.bbox.x, sign.bbox.width), (left, gap)];
    if let Some(letters) = run.glyphs_as_read() {
        glyphs.extend_from_slice(&letters[skip..]);
    } else {
        glyphs.extend(
            run.to_chars()
                .into_iter()
                .skip(skip)
                .map(|c| (c.origin_x, c.advance_width)),
        );
    }
    run.text = format!("{} {words}", sign.text);
    run.char_widths = glyphs.iter().map(|g| g.1).collect();
    run.rtl_draw_logical = true;
    run.rtl_glyphs = Some(glyphs.into_boxed_slice());
    run.char_x_offsets.clear();
    run.bbox.width = left.max(sign.bbox.right()) - run.bbox.x;
}

/// Put a sign before or behind the words of a run. The blanks painted between the two become one.
fn put(run: &mut TextSpan, sign: &TextSpan, before: bool) {
    let (edges, text) = (letters(run), &run.text);
    let own = sign.bbox.width;
    let right = run.bbox.right().max(sign.bbox.right());
    if before {
        let words = text.trim_start();
        let edges = &edges[text.chars().count() - words.chars().count()..];
        let widths = edges.windows(2).map(|e| e[1] - e[0]);
        let gap = (edges[0] - sign.bbox.right()).max(0.0);
        run.char_widths = [own, gap].into_iter().chain(widths).collect();
        run.text = format!("{} {words}", sign.text);
        run.bbox.x = sign.bbox.x.min(edges[0]);
    } else {
        let words = text.trim_end();
        let edges = &edges[..=words.chars().count()];
        let widths = edges.windows(2).map(|e| e[1] - e[0]);
        let gap = (sign.bbox.x - edges[edges.len() - 1]).max(0.0);
        run.char_widths = widths.chain([gap, own]).collect();
        run.text = format!("{words} {}", sign.text);
    }
    run.char_x_offsets.clear();
    run.bbox.width = right - run.bbox.x;
}

/// Leave out the blanks that lie within a run since a sign was put to it. Read from the left to the right they
/// would stand behind it, far before the next words of the line. They can stand a little higher than the words.
fn drop_blanks(spans: &mut [TextSpan], run: usize, blanks: &Beside) {
    let (place, half) = (spans[run].bbox, 0.5 * spans[run].font_size);
    for j in blanks.near(place.y - half, place.y + half) {
        let own = &spans[j].bbox;
        let level = (own.y - place.y).abs() <= half;
        if level && own.x >= place.x && own.right() <= place.right() {
            spans[j].text.clear();
        }
    }
}

/// Whether the letters of a font are signs.
fn is_symbol_font(name: &str) -> bool {
    ["dingbat", "wingding", "webding", "symbol"]
        .iter()
        .any(|part| name.to_ascii_lowercase().contains(part))
}

/// The mark that somebody made in a box.
pub(super) fn is_tick(c: char) -> bool {
    matches!(c, '✓' | '✔' | '✕' | '✖' | '✗' | '✘' | '×' | 'x' | 'X')
}

/// Whether this is what a form prints where something is to be written: a blank, a line of dots
/// or strokes, or "__/__/____" for a day.
fn is_room(text: &str) -> bool {
    let sign = |c| {
        matches!(
            c,
            '_' | '|' | '.' | '…' | '‥' | '·' | '-' | '/' | '‐'..='―' | '─' | '━'
        )
    };
    let signs = text.chars().filter(|c| !c.is_whitespace());
    let few = signs.clone().take(3).count() < 3;
    signs.clone().all(|c| if few { c == '_' } else { sign(c) })
}

fn text(run: &TextSpan, part: &Covered) -> String {
    let letters = run.text.chars().skip(part.from);
    letters.take(part.to - part.from).collect()
}

/// The left edges of the letters of a run and the right edge of the last one.
pub(crate) fn letters(run: &TextSpan) -> Vec<f32> {
    let n = run.text.chars().count();
    let sum: f32 = run.char_widths.iter().sum();
    let even = run.char_widths.len() != n || sum.is_nan() || sum <= 0.0;
    let mut x = run.bbox.x;
    let mut edges = Vec::with_capacity(n + 1);
    edges.push(x);
    for i in 0..n {
        x += if even {
            run.bbox.width / n as f32
        } else {
            run.char_widths[i] * run.bbox.width / sum
        };
        edges.push(x);
    }
    edges
}

/// A part of a run, without the blanks at its ends.
fn piece(run: &TextSpan, edges: &[f32], from: usize, to: usize) -> Option<TextSpan> {
    let letters: Vec<char> = run
        .text
        .chars()
        .skip(from)
        .take(to.checked_sub(from)?)
        .collect();
    let first = letters.iter().position(|c| !c.is_whitespace())?;
    let last = letters.iter().rposition(|c| !c.is_whitespace())?;
    let (from, to) = (from + first, from + last + 1);
    let widths = run.char_widths.get(from..to).map(<[f32]>::to_vec);
    Some(TextSpan {
        text: letters[first..=last].iter().collect(),
        bbox: Rect::new(
            edges[from],
            run.bbox.y,
            edges[to] - edges[from],
            run.bbox.height,
        ),
        char_widths: widths.unwrap_or_default(),
        char_x_offsets: Vec::new(),
        ..run.clone()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each letter keeps its place when a box is put before or behind its run, whatever blanks the run
    /// begins or ends with.
    #[test]
    fn a_sign_moves_no_letter() {
        let run = TextSpan {
            text: "  ilW ".into(),
            bbox: Rect::new(20.0, 100.0, 30.0, 10.0),
            char_widths: vec![3.0, 3.0, 2.0, 2.0, 17.0, 3.0],
            ..TextSpan::default()
        };
        let sign = |x: f32| TextSpan {
            text: "☐".into(),
            bbox: Rect::new(x, 100.0, 8.0, 10.0),
            ..TextSpan::default()
        };
        let (mut ahead, mut behind) = (run.clone(), run);
        put(&mut ahead, &sign(10.0), true);
        put(&mut behind, &sign(60.0), false);
        assert_eq!((&*ahead.text, &*behind.text), ("☐ ilW ", "  ilW ☐"));
        assert_eq!(letters(&ahead), [10.0, 18.0, 26.0, 28.0, 30.0, 47.0, 50.0]);
        let edges = [20.0, 23.0, 26.0, 28.0, 30.0, 47.0, 60.0, 68.0];
        assert_eq!(letters(&behind), edges);
    }
}
