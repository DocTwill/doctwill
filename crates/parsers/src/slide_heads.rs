//! The headings within a slide, as a poster has them: short lines that stand out, each above what it names.
//!
//! No slide says so of its texts. One sees it, because several lines that look alike each stand out from
//! the text below them. One that is alone is a line that somebody stressed, and on a slide of few words
//! the lines that stand out are names in a picture. A wrong heading is worse than none.
use crate::slide_titles::{ABOVE, LEVEL, Line, Text, address, larger, letters, marked, words};
use doctwill_core::titles::caption;
use office_oxide::ir::{Element, Heading, InlineContent, Paragraph};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::{Range, RangeInclusive},
};

/// The most words and rows of a heading.
const WORDS: usize = 12;
const ROWS: f64 = 3.5;
/// How many words a slide with headings says beside its title.
pub(crate) const SPEAKS: usize = 40;
/// How many of them the title page of a deck says that is more than one. Others name the people who speak
/// there, each above an office.
const OPENS: usize = 120;
/// The most slides of a deck without a title page.
pub(crate) const SLIDES: usize = 3;
/// How many headings of a slide look alike, and the fewest words below most of them. Fewer are enough if
/// half of the words of the slide stand there, as in a list of people by their offices.
const MANY: usize = 3;
const FEW: usize = 5;
/// How many are enough if both hold: half of the words of the slide stand there, and so many below each.
const PAIR: usize = 2;
const LONG: usize = 10;
/// How many times as many words as the heading the text below it has. A name below a name is no text.
const MORE: usize = 2;
/// How far below a heading its text begins at most, as a share of the height of the slide.
const NEAR: f64 = 0.12;
/// How much of the narrower one a heading and its text have in common, from side to side, and how much it
/// has in common with a text beside that if it stands above both.
const COLUMN: f64 = 0.5;
const PART: f64 = 0.25;
/// Of how many words of a table one at most may be read behind a wrong heading.
const LOST: usize = 3;
/// The most texts of a slide that are looked at. One with more of them is a drawing.
pub(crate) const TEXTS: usize = 500;

/// A heading within a slide.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Head {
    /// The text that it stands in, and its lines there.
    pub text: usize,
    pub lines: Range<usize>,
    /// The text or the table below that it names, if that is one of its own, and what stands beside that
    /// and below it as well.
    pub names: Vec<usize>,
}

/// Lines that may be a heading.
struct Found {
    head: Head,
    /// Whether they are bold, and their size.
    look: (bool, u32),
    /// Whether one sees it by the text below them.
    sure: bool,
}

/// A list can supply the contrast that ordinary typography lacks. A
/// single bullet could be an ornament or another point on its own.
fn named_list(head: &Line, body: &[Line]) -> bool {
    if !matches!(body, [a,b,..] if a.listed && b.listed && head.size >= a.size) {
        return false;
    }
    let mut said = 0;
    body.iter().take_while(|line| line.listed).any(|line| {
        said += spoken(std::slice::from_ref(line));
        said >= LONG
    })
}

/// A short label directly to the left of a list, aligned at its top.
/// Ambiguous neighbours or a second possible list settle nothing.
fn beside_list(texts: &[Text], at: usize, height: f64) -> Option<usize> {
    let [left, top, right, bottom] = texts[at].seen;
    let [heading] = &texts[at].lines[..] else {
        return None;
    };
    if !heading.bold || bottom <= top || right <= left {
        return None;
    }
    let mut choices = texts.iter().enumerate().filter(|(_, other)| {
        let [x, y, across, end] = other.seen;
        // These bounds cover the letters. A short name can leave
        // part of a label column blank beside a much wider list.
        let gap = (height * NEAR).max(PART * (across - x).min(height));
        x >= right
            && x - right <= gap
            && (y - top).abs() <= (bottom - top) * 0.5
            && end > bottom
            && named_list(heading, &other.lines)
    });
    let (first, list) = choices.next()?;
    let between = texts.iter().any(|text| {
        let [x0, y0, x1, y1] = text.seen;
        (right..list.seen[0]).contains(&((x0 + x1) / 2.0))
            && y0 < bottom
            && y1 > top
            && !text.lines.is_empty()
    });
    (choices.next().is_none() && !between).then_some(first)
}

/// Syntactic signs of a program statement, including a control line
/// or a return statement ending in punctuation.
fn statement(text: &str) -> bool {
    let text = text.trim();
    let first = text.split_whitespace().next().unwrap_or("");
    text.contains("=>")
        || text.contains(":=")
        || text.ends_with([';', '{', ':'])
            && (matches!(
                first,
                "for" | "if" | "while" | "return" | "fn" | "def" | "let" | "const" | "function"
            ) || text.contains('(') && text.contains(')')
                || text.contains('='))
}

/// Names on an acknowledgement page often have a role or affiliation
/// beneath them, just as a section name has its body.
fn credits(texts: &[Text], titled: &[usize]) -> bool {
    texts.iter().zip(titled).any(|(text, &count)| {
        text.lines[..count].iter().any(|line| {
            let title = line.text.trim_matches(|c: char| !c.is_alphabetic());
            title.len() < 80
                && matches!(
                    title.to_lowercase().as_str(),
                    "thanks"
                        | "thank you"
                        | "special thanks"
                        | "acknowledgements"
                        | "acknowledgments"
                        | "credits"
                        | "remerciements"
                        | "danksagung"
                        | "agradecimientos"
                        | "謝謝"
                        | "致謝"
                        | "致谢"
                )
        })
    })
}

/// The headings within a slide of this `height`. The first `titled` lines of each text are the title, and
/// `shows` are the frames of its pictures and charts. `opens` tells whether it is the title page of a deck.
pub(crate) fn heads(
    texts: &[Text],
    titled: &[usize],
    shows: &[[f64; 4]],
    height: f64,
    opens: impl FnOnce() -> bool,
) -> Vec<Head> {
    let own = |at: usize| titled[at]..texts[at].lines.len();
    let mut said = 0;
    let mut lines = (0..texts.len()).flat_map(|at| &texts[at].lines[own(at)]);
    let speaks = lines.any(|line| {
        said += words(&line.text);
        said >= SPEAKS
    });
    if !speaks || texts.len() > TEXTS || shows.len() > TEXTS {
        return Vec::new();
    }
    let credit = credits(texts, titled);
    let mut found = Vec::new();
    for (at, text) in texts.iter().enumerate().filter(|(_, text)| text.level) {
        // A label set inside a chart or a picture has a distinct
        // role. A whole-slide background supplies no such evidence.
        let [left, top, right, bottom] = text.seen;
        if shows.iter().any(|&[l, t, r, b]| {
            b - t < height && left >= l && top >= t && right <= r && bottom <= b
        }) {
            continue;
        }
        let all = own(at);
        let (mut from, mut run) = (all.start, all.start);
        while from < all.end {
            if from == run {
                run += alike(&text.lines[from..all.end]);
            }
            // Within a text one that ends with a colon says nothing of the next one.
            let colon = |line: &Line| line.text.trim_end().ends_with([':', '：']);
            let end = text.lines[from..run].iter().position(colon);
            let to = end
                .filter(|_| run < all.end)
                .map_or(run, |end| from + end + 1);
            let (head, below) = (&text.lines[from..to], &text.lines[to..]);
            // Behind a line that looks the same and is closed another one begins.
            let named = from == all.start || {
                let above = &text.lines[from - 1];
                stands_out(&head[0], above) || same(&head[0], above)
            };
            if let Some(many) = says(head).filter(|_| named) {
                let name = |word: &str| {
                    word.chars().next().is_some_and(char::is_uppercase)
                        && word
                            .chars()
                            .all(|c| c.is_alphabetic() || "-.'’".contains(c))
                };
                let person = credit
                    && (2..=4).contains(&many)
                    && head.len() == 1
                    && head[0].text.split_whitespace().all(name);
                if person {
                    from = to;
                    continue;
                }
                let mut add = |names, sure| {
                    found.push(Found {
                        head: Head {
                            text: at,
                            lines: from..to,
                            names,
                        },
                        look: (head[0].bold, head[0].size),
                        sure,
                    });
                };
                if let Some(next) = below.first() {
                    if stands_out(&head[0], next) || named_list(&head[0], below) {
                        let more = &below[..alike(below)];
                        add(
                            Vec::new(),
                            count(more) >= MORE * many && spoken(more) >= many,
                        );
                    }
                } else if from == all.start {
                    if let Some(next) = beside_list(texts, at, height) {
                        add(vec![next], true);
                        from = to;
                        continue;
                    }
                    let others = (texts.iter().enumerate())
                        .filter(|(other, text)| {
                            *other != at && own(*other).start == 0 || text.lines.is_empty()
                        })
                        .map(|(other, text)| (other, text.seen));
                    let shows = shows.iter().copied().enumerate();
                    match below_it(text.seen, others.clone(), height) {
                        Some(next) => {
                            let lines = &texts[next].lines;
                            let good = !beside(texts, at, next);
                            if lines.is_empty()
                                || good && {
                                    (stands_out(&head[0], &lines[0]) || named_list(&head[0], lines))
                                        && count(lines) >= MORE * many
                                }
                            {
                                let own = texts[next].seen;
                                let shares = |(_, other): &(usize, [f64; 4])| {
                                    abreast(own, *other)
                                        && !in_part(own, *other)
                                        && in_part(text.seen, *other)
                                };
                                let more = others.filter(|other| other.0 != next && shares(other));
                                let names = std::iter::once(next).chain(more.map(|other| other.0));
                                let names = names.filter(|_| good).collect();
                                add(names, spoken(lines) >= many);
                            }
                        }
                        None if below_it(text.seen, shows, height).is_some() => {
                            add(Vec::new(), false);
                        }
                        None => {}
                    }
                }
            }
            from = to;
        }
    }
    let mut heads = several(&found, texts.len(), PAIR);
    if let [single] = &found[..]
        && single.sure
        && single.look.0
        && titled.iter().any(|&count| count > 0)
    {
        let head = &single.head;
        let own = &texts[head.text].lines;
        let body = match head.names[..] {
            [at] => &texts[at].lines[..],
            [] => &own[head.lines.end..],
            _ => &[][..],
        };
        if named_list(&own[head.lines.start], body) {
            heads.push(head.clone());
        }
    }
    if heads.is_empty() {
        return heads;
    }
    let all: usize = (0..texts.len())
        .map(|at| count(&texts[at].lines[own(at)]))
        .sum();
    if all < OPENS && opens() {
        return Vec::new();
    }
    let most = |stand: usize| 2 * stand >= all;
    let (stand, below) = weigh(texts, &heads);
    if most(stand) && below >= LONG {
        return heads;
    }
    let mut heads = several(&found, texts.len(), MANY);
    let (stand, below) = weigh(texts, &heads);
    if below < FEW && !most(stand) {
        heads.clear();
    }
    heads
}

/// Those of them that look like so `many` that one surely sees.
fn several(found: &[Found], texts: usize, many: usize) -> Vec<Head> {
    // A text has one heading. Several above it are names in a picture.
    fn alone(found: Vec<&Found>, texts: usize) -> Vec<&Found> {
        let mut named = vec![0; texts];
        let first = |own: &Found| own.head.names.first().copied();
        (found.iter().filter_map(|own| first(own))).for_each(|text| named[text] += 1);
        let alone = |own: &&Found| first(own).is_none_or(|text| named[text] < 2);
        found.into_iter().filter(alone).collect()
    }
    let sure = alone(found.iter().collect(), texts).into_iter();
    let mut looks: Vec<_> = sure.filter(|own| own.sure).map(|own| own.look).collect();
    looks.sort_unstable();
    let alike = found.iter().filter(|own| {
        let (bold, size) = own.look;
        let sizes = like(size);
        let from = looks.partition_point(|own| *own < (bold, *sizes.start()));
        let to = looks.partition_point(|own| *own <= (bold, *sizes.end()));
        to - from >= many
    });
    let heads = alone(alike.collect(), texts).into_iter();
    heads.map(|own| own.head.clone()).collect()
}

/// The sizes of letters that look like these. A text that shrinks to its frame draws them a little smaller.
fn like(size: u32) -> RangeInclusive<u32> {
    size - size / 10..=size + size / 9
}

/// How many words these headings have together with all that stands below them, and how many stand below
/// most of them.
fn weigh(texts: &[Text], heads: &[Head]) -> (usize, usize) {
    let columns = columns(texts, heads);
    let (mut all, mut below) = (0, Vec::new());
    for (at, head) in heads.iter().enumerate() {
        let lines = &texts[head.text].lines;
        let many = if !head.names.is_empty() {
            let own = columns.get(&at).into_iter().flatten();
            own.map(|text| count(&texts[*text].lines)).sum()
        } else {
            let next = heads.get(at + 1).filter(|next| next.text == head.text);
            let end = next.map_or(lines.len(), |next| next.lines.start);
            count(&lines[head.lines.end..end])
        };
        all += count(&lines[head.lines.clone()]) + many;
        if many > 0 {
            below.push(many);
        }
    }
    below.sort_unstable();
    (all, below.get(below.len() / 2).copied().unwrap_or(0))
}

fn same(line: &Line, other: &Line) -> bool {
    (line.size, line.bold, line.listed) == (other.size, other.bold, other.listed)
}

/// How many of the first lines look alike.
fn alike(lines: &[Line]) -> usize {
    let pairs = lines.iter().zip(lines.iter().skip(1));
    let more = pairs.take_while(|(line, next)| same(line, next));
    more.count() + usize::from(!lines.is_empty())
}

fn count(lines: &[Line]) -> usize {
    lines.iter().map(|line| words(&line.text)).sum()
}

/// How many words with letters these lines have. A name above numbers is a label.
fn spoken(lines: &[Line]) -> usize {
    let words = lines.iter().flat_map(|line| line.text.split_whitespace());
    words
        .filter(|word| letters(word))
        .map(crate::slide_titles::words)
        .sum()
}

/// Whether a line is larger than another one, or bold where that is not.
fn stands_out(line: &Line, other: &Line) -> bool {
    larger(line.size, other.size, ABOVE) || line.bold && !other.bold && line.size >= other.size
}

/// How many words these lines have, if they can be a heading.
fn says(head: &[Line]) -> Option<usize> {
    let many = count(head);
    let rows: f64 = head.iter().map(|line| line.rows).sum();
    // A line that is bold at its beginning only is a point with its name.
    let plain = |line: &Line| {
        let named = line.bold && !line.end.1;
        !named
            && !line.listed
            && !line.formula
            && !address(&line.text)
            && !crate::slide_titles::point(&line.text)
            && !statement(&line.text)
    };
    let good = (1..=WORDS).contains(&many)
        && rows <= ROWS
        && head.iter().all(plain)
        && head.iter().any(|line| letters(&line.text))
        && !caption(&head[0].text);
    good.then_some(many)
}

/// Whether words stand beside a heading and above the text below it. They can name that text as well.
fn beside(texts: &[Text], head: usize, below: usize) -> bool {
    let [left, top, right, _] = texts[head].seen;
    let [from, bottom, to, _] = texts[below].seen;
    let there = |[a, b, c, d]: [f64; 4]| {
        (left.min(from)..right.max(to)).contains(&((a + c) / 2.0))
            && (top..bottom).contains(&((b + d) / 2.0))
    };
    (texts.iter().enumerate()).any(|(at, own)| {
        ![head, below].contains(&at)
            && there(own.seen)
            && own.lines.iter().any(|line| letters(&line.text))
    })
}

/// The nearest of these frames that stands below another one in its column.
fn below_it(
    [left, top, right, bottom]: [f64; 4],
    others: impl Iterator<Item = (usize, [f64; 4])>,
    height: f64,
) -> Option<usize> {
    let column = |own: &(usize, [f64; 4])| {
        let [from, begins, to, ends] = own.1;
        let shared = right.min(to) - left.max(from);
        shared >= COLUMN * (right - left).min(to - from)
            && begins >= (top + bottom) / 2.0
            && ends > bottom
    };
    let nearest =
        (others.filter(column)).min_by(|(_, one), (_, other)| one[1].total_cmp(&other[1]));
    nearest
        .filter(|(_, own)| own[1] - bottom <= NEAR * height)
        .map(|(at, _)| at)
}

/// How much two frames have in common from side to side.
fn shared([left, _, right, _]: [f64; 4], [from, _, to, _]: [f64; 4]) -> f64 {
    (right.min(to) - left.max(from)).max(0.0)
}

/// Whether two frames have a part of the narrower one in common, from side to side.
fn in_part(one: [f64; 4], other: [f64; 4]) -> bool {
    let width = |[left, _, right, _]: [f64; 4]| right - left;
    shared(one, other) >= PART * width(one).min(width(other))
}

/// Whether two frames stand side by side.
fn abreast(one: [f64; 4], other: [f64; 4]) -> bool {
    let within = |[_, above, _, below]: [f64; 4], [_, top, _, bottom]: [f64; 4]| {
        (top..=bottom).contains(&((above + below) / 2.0))
    };
    within(one, other) && within(other, one)
}

/// Short captions above neighbouring tables belong with their tables even on a slide
/// with no prose. Require a row of alike captions, each unambiguously over one grid.
/// This changes the order of reading only, without promoting captions to headings.
pub(crate) fn table_captions(texts: &[Text], height: f64) -> Vec<(usize, usize)> {
    let table = |text: &Text| text.lines.is_empty() && text.level;
    if !(4..=TEXTS).contains(&texts.len())
        || texts.iter().filter(|text| table(text)).nth(1).is_none()
    {
        return Vec::new();
    }
    let mut candidates = Vec::new();
    let mut named = vec![0; texts.len()];
    for (at, text) in texts.iter().enumerate() {
        let [line] = &text.lines[..] else {
            continue;
        };
        if !text.level
            || line.listed
            || line.formula
            || line.rows > ROWS
            || !letters(&line.text)
            || words(&line.text) > WORDS
            || address(&line.text)
            || marked(&line.text)
        {
            continue;
        }
        let others = texts.iter().enumerate().filter(|(i, _)| *i != at);
        let Some(next) = below_it(text.seen, others.map(|(i, t)| (i, t.seen)), height) else {
            continue;
        };
        let grid = texts[next].seen;
        let width = text.seen[2] - text.seen[0];
        if table(&texts[next])
            && width > 0.0
            && shared(text.seen, grid) >= 0.9 * width
            && !beside(texts, at, next)
        {
            named[next] += 1;
            candidates.push((at, next));
        }
    }
    // Two labels above one grid can be column names. Never read a grid twice.
    candidates.retain(|&(_, grid)| named[grid] == 1);
    let paired = |&(at, grid): &(usize, usize)| {
        let head = &texts[at];
        candidates.iter().any(|&(other, next)| {
            grid != next
                && shared(texts[grid].seen, texts[next].seen) == 0.0
                && abreast(texts[grid].seen, texts[next].seen)
                && abreast(head.seen, texts[other].seen)
                && same(&head.lines[0], &texts[other].lines[0])
        })
    };
    candidates.iter().copied().filter(paired).collect()
}

/// The columns of the headings that name a text of its own, by the place of each among the headings: all
/// texts in it from above, down to the next heading there or to what stands in several columns.
fn columns(texts: &[Text], heads: &[Head]) -> BTreeMap<usize, Vec<usize>> {
    let named: BTreeMap<usize, (usize, usize)> = (heads.iter().enumerate())
        .filter_map(|(at, head)| Some((head.text, (at, *head.names.first()?))))
        .collect();
    let mut down: Vec<usize> = (0..texts.len()).collect();
    down.sort_by(|&one, &other| texts[one].seen[1].total_cmp(&texts[other].seen[1]));
    let mut open: Vec<(usize, [f64; 4])> = Vec::new();
    let mut found: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for at in down {
        let own = texts[at].seen;
        let within = |(_, column): &&(usize, [f64; 4])| {
            shared(*column, own) >= COLUMN * (own[2] - own[0]).max(1.0)
        };
        let head = named.get(&at);
        let column = open.iter().find(within).filter(|_| head.is_none());
        if let Some((column, _)) = column {
            found.entry(*column).or_default().push(at);
            continue;
        }
        open.retain(|(_, column)| shared(*column, own) <= 0.0);
        if let Some(&(head, text)) = head {
            let [from, _, to, _] = texts[text].seen;
            open.push((head, [own[0].min(from), own[1], own[2].max(to), own[3]]));
        }
    }
    found
}

/// Whether the columns of these headings are those of a table without lines: the headings stand in a row,
/// and below each of them there are several texts, one more or less than below the others. None of these is
/// a heading of the next one, and between them stands no other line that looks like the headings.
fn table(texts: &[Text], heads: &[Head], columns: &BTreeMap<usize, Vec<usize>>) -> bool {
    let row = || columns.keys().map(|at| texts[heads[*at].text].seen);
    let first = row().next();
    let many = || columns.values().map(Vec::len);
    let (least, most) = (many().min().unwrap_or(0), many().max().unwrap_or(0));
    let heads_next = |own: &[usize]| {
        let [head, next] = [own[0], own[1]].map(|at| &texts[at].lines);
        let (Some(first), Some(next)) = (head.first(), next.first()) else {
            return false;
        };
        alike(head) == head.len() && stands_out(first, next)
    };
    let side = |at: usize, all: fn(f64, f64) -> f64| {
        let below = columns.values().flatten().map(|text| texts[*text].seen);
        row().chain(below).map(|seen| seen[at]).reduce(all)
    };
    let [left, right, end] =
        [side(0, f64::min), side(2, f64::max), side(3, f64::max)].map(|side| side.unwrap_or(0.0));
    let top = row().map(|seen| seen[3]).fold(0.0, f64::max);
    let line = |head: &Head| &texts[head.text].lines[head.lines.start];
    let inside: BTreeSet<usize> = columns.values().flatten().copied().collect();
    let between = |(at, text): (usize, &Text)| {
        let [from, begins, to, ends] = text.seen;
        let looks = |own: &Line| {
            heads.iter().any(|head| {
                line(head).bold == own.bold && like(line(head).size).contains(&own.size)
            })
        };
        !inside.contains(&at)
            && (left..right).contains(&((from + to) / 2.0))
            && (top..end).contains(&((begins + ends) / 2.0))
            && text.lines.first().is_some_and(looks)
            && alike(&text.lines) == text.lines.len()
    };
    columns.len() > 1
        && least > 1
        && most <= least + 1
        && first.is_some_and(|first| row().all(|own| abreast(first, own)))
        && !columns.values().any(|own| own.windows(2).any(heads_next))
        && !texts.iter().enumerate().any(between)
}

/// Read a slide with these headings, and tell which of them stand there above what they name. `order` reads
/// it when some shapes are one thing with another one below them, and gives the shapes in their order.
/// `shape` is the one in which a text stands.
///
/// Behind each heading of a table without lines come all texts of its column, or those of all rows but the
/// first would come behind the last heading.
pub(crate) fn settle<Read>(
    texts: &[Text],
    shape: impl Fn(usize) -> usize,
    mut heads: Vec<Head>,
    mut order: impl FnMut(&[(usize, usize)]) -> (Read, Vec<usize>),
) -> (Read, Vec<Head>) {
    let tied = |head: &Head| match head.names[..] {
        [text] => Some(text),
        _ => None,
    };
    let mut pairs: Vec<(usize, usize)> = (heads.iter())
        .filter_map(|head| Some((shape(head.text), shape(tied(head)?))))
        .collect();
    let (mut read, shapes) = order(&pairs);
    if pairs.is_empty() {
        return (read, heads);
    }
    let mut from: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for at in 0..texts.len() {
        from.entry(shape(at)).or_default().push(at);
    }
    let listed = |shapes: &[usize]| -> Vec<usize> {
        let texts = shapes.iter().filter_map(|shape| from.get(shape));
        texts.flatten().copied().collect()
    };
    let headed: BTreeMap<usize, usize> = (heads.iter().enumerate())
        .map(|(at, head)| (head.text, at))
        .collect();
    let columns = columns(texts, &heads);
    let column: BTreeMap<usize, usize> = (columns.iter())
        .flat_map(|(head, own)| own.iter().map(|text| (*text, *head)))
        .collect();
    // How many words of the columns are read behind another heading, and how many there are.
    let astray = |listed: &[usize]| {
        let (mut above, mut astray, mut all) = (None, 0, 0);
        for at in listed {
            if let Some(head) = headed.get(at) {
                above = (!heads[*head].names.is_empty()).then_some(*head);
            } else if let Some(own) = column.get(at) {
                let many = count(&texts[*at].lines);
                all += many;
                astray += if above.is_some_and(|above| above != *own) {
                    many
                } else {
                    0
                };
            }
        }
        (astray, all)
    };
    // Whether the headings of a row are read one from the left and the next one from the right.
    let mixed = |listed: &[usize]| {
        let read: Vec<[f64; 4]> = (listed.iter())
            .filter(|at| headed.contains_key(at))
            .map(|at| texts[*at].seen)
            .collect();
        let row = read.windows(2).filter(|own| abreast(own[0], own[1]));
        let ways: BTreeSet<bool> = row.map(|own| own[0][0] < own[1][0]).collect();
        ways.len() > 1
    };
    let mut found = listed(&shapes);
    let mut good = !mixed(&found);
    let (lost, all) = astray(&found);
    if good && lost > 0 && table(texts, &heads, &columns) {
        for (head, own) in &columns {
            let first = tied(&heads[*head]).map(&shape);
            let next = own
                .iter()
                .map(|&text| shape(text))
                .filter(|own| Some(*own) != first);
            let all: Vec<usize> = first.into_iter().chain(next).collect();
            pairs.extend(all.iter().copied().zip(all.iter().copied().skip(1)));
        }
        let (next, shapes) = order(&pairs);
        let again = listed(&shapes);
        if astray(&again).0 == 0 && !mixed(&again) {
            (read, found) = (next, again);
        } else {
            good = LOST * lost <= all;
        }
    }
    if !good {
        let (plain, shapes) = order(&[]);
        // Where the slide is read no better without them, they are not to blame.
        if !mixed(&listed(&shapes)) {
            heads.retain(|head| head.names.is_empty());
            return (plain, heads);
        }
    }
    let next: BTreeSet<(usize, usize)> = (found.iter().copied())
        .zip(found.iter().copied().skip(1))
        .collect();
    heads.retain(|head| {
        let mut names = head.names.iter();
        head.names.is_empty() || names.any(|text| next.contains(&(head.text, *text)))
    });
    (read, heads)
}

/// The right margin that marks the first line of a heading and a line that goes on with it, in the units of
/// the file and as the shared reader gives it. No file has a negative one.
const FIRST: (&str, i32) = ("-6350", -10);
const NEXT: (&str, i32) = ("-12700", -20);

/// The properties that mark a paragraph as the first line of a heading or as one that goes on with it. What
/// they replace says how the paragraph looks, and a heading has no mark of a list.
pub(crate) fn mark(prefix: &str, first: bool) -> String {
    let (margin, _) = if first { FIRST } else { NEXT };
    format!("<{prefix}pPr marR=\"{margin}\"><{prefix}buNone/></{prefix}pPr>")
}

/// Make headings of the paragraphs of a slide that have a [`mark`]. They stand below the title.
pub(crate) fn raise(elements: &mut [Element]) {
    let level = LEVEL + u8::from(titled(elements));
    within(elements, level);
}

/// Whether a slide has a title, wherever it stands.
fn titled(elements: &[Element]) -> bool {
    elements.iter().any(|own| match own {
        Element::Heading(_) => true,
        Element::TextBox(frame) => titled(&frame.content),
        _ => false,
    })
}

fn within(elements: &mut [Element], level: u8) {
    // The heading in hand, which the next line may go on with.
    let mut hand: Option<usize> = None;
    for at in 0..elements.len() {
        let marked = match &mut elements[at] {
            Element::TextBox(frame) => {
                within(&mut frame.content, level);
                None
            }
            Element::Paragraph(Paragraph {
                indent_right_twips: Some(margin),
                content,
                ..
            }) if [FIRST.1, NEXT.1].contains(margin) => {
                Some((*margin == FIRST.1, std::mem::take(content)))
            }
            // An empty line ends nothing.
            Element::Paragraph(own) if own.content.is_empty() => continue,
            _ => None,
        };
        let Some((first, content)) = marked else {
            hand = None;
            continue;
        };
        if let Some(Element::Heading(head)) = hand
            .filter(|_| !first)
            .and_then(|hand| elements.get_mut(hand))
        {
            head.content.push(InlineContent::LineBreak);
            head.content.extend(content);
            continue;
        }
        elements[at] = Element::Heading(Heading {
            level,
            content,
            ..Heading::default()
        });
        hand = Some(at);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use office_oxide::ir::TextSpan;

    const HEIGHT: f64 = 100.0;
    /// Twenty words.
    const SAYS: &str = "one two three four five six seven eight nine ten one two three four five six seven eight nine ten";

    fn line(text: &str, size: u32, bold: bool) -> Line {
        Line {
            text: text.to_owned(),
            size,
            bold,
            end: (size, bold),
            rows: 1.0,
            ..Line::default()
        }
    }

    fn text(seen: [f64; 4], lines: Vec<Line>) -> Text {
        Text {
            lines,
            seen,
            level: true,
            body: false,
        }
    }

    /// Texts side by side, a line of these looks above each.
    fn columns(looks: &[(u32, bool)]) -> Vec<Text> {
        let all = looks.iter().enumerate().flat_map(|(n, &(size, bold))| {
            let left = 100.0 * n as f64;
            let head = text(
                [left, 10.0, left + 40.0, 15.0],
                vec![line("Methods", size, bold)],
            );
            let said = text(
                [left, 20.0, left + 80.0, 60.0],
                vec![line(SAYS, 180, false)],
            );
            [head, said]
        });
        all.collect()
    }

    fn found(texts: &[Text], shows: &[[f64; 4]]) -> Vec<(usize, Option<usize>)> {
        let heads = heads(texts, &vec![0; texts.len()], shows, HEIGHT, || false);
        let names = |head: &Head| head.names.first().copied();
        heads.iter().map(|head| (head.text, names(head))).collect()
    }

    #[test]
    fn three_lines_that_look_alike_are_headings() {
        let bold = (180, true);
        let all = vec![(0, Some(1)), (2, Some(3)), (4, Some(5))];
        assert_eq!(found(&columns(&[bold; 3]), &[]), all);
        assert_eq!(found(&columns(&[bold; 1]), &[]), []);
        // Larger by a seventh, or as large and not bold.
        assert_eq!(found(&columns(&[(207, false); 3]), &[]), all);
        assert_eq!(found(&columns(&[(206, false); 3]), &[]), []);
        // A tenth smaller or larger is alike, a fifth is not.
        let sizes = |last| columns(&[bold, (190, true), (last, true)]);
        assert_eq!(found(&sizes(200), &[]), all);
        assert_eq!(found(&sizes(216), &[]), all[..2]);
        assert_eq!(found(&columns(&[bold, bold, (180, false)]), &[]), all[..2]);
    }

    /// A text that names nothing, below all others.
    fn rest(words: usize) -> Text {
        text(
            [0.0, 80.0, 380.0, 90.0],
            vec![line(&"word ".repeat(words), 180, false)],
        )
    }

    #[test]
    fn two_are_headings_if_most_words_stand_below_them() {
        let of = |below: usize, beside: usize| {
            let mut texts = columns(&[(180, true); 2]);
            for at in [1, 3] {
                texts[at].lines[0].text = "word ".repeat(below);
            }
            texts.push(rest(beside));
            found(&texts, &[]).len()
        };
        // Two names and forty words, or forty-two others.
        assert_eq!([of(20, 0), of(20, 42), of(20, 43)], [2, 2, 0]);
        // Nine words are too few, whatever else the slide says.
        assert_eq!([of(10, 20), of(9, 20)], [2, 0]);
    }

    #[test]
    fn names_above_a_few_words_are_labels_of_a_drawing() {
        let of = |below: usize, beside: usize| {
            let mut texts = columns(&[(180, true); 3]);
            for at in [1, 3, 5] {
                texts[at].lines[0].text = "word ".repeat(below);
            }
            texts.push(rest(beside));
            found(&texts, &[]).len()
        };
        assert_eq!([of(5, 400), of(4, 400)], [3, 0]);
        // Unless most of the slide is made so: three names and twelve words, or fifteen others.
        let many = |beside: usize| {
            let mut texts = columns(&[(180, true); 9]);
            for at in 0..9 {
                texts[2 * at + 1].lines[0].text = "word ".repeat(4);
            }
            texts.push(rest(beside));
            found(&texts, &[]).len()
        };
        assert_eq!([many(45), many(46)], [9, 0]);
    }

    #[test]
    fn the_title_page_of_a_deck_has_none() {
        let page = |words: usize, opens: bool| {
            let mut texts = columns(&[(180, true); 3]);
            texts.push(rest(words));
            heads(&texts, &[0; 7], &[], HEIGHT, || opens).len()
        };
        // Three names and sixty words
        assert_eq!([page(56, false), page(56, true), page(57, true)], [3, 0, 3]);
    }

    #[test]
    fn a_text_has_one_heading() {
        let mut texts = columns(&[(180, true); 4]);
        // The second one stands above the first text too.
        texts[2].seen = [40.0, 10.0, 80.0, 15.0];
        assert_eq!(found(&texts, &[]), [(4, Some(5)), (6, Some(7))]);
        let mut five = columns(&[(180, true); 5]);
        five[2].seen = [40.0, 10.0, 80.0, 15.0];
        assert_eq!(
            found(&five, &[]),
            [(4, Some(5)), (6, Some(7)), (8, Some(9))]
        );
        // One above it that looks like no other takes none away.
        five[2] = text([42.0, 2.0, 80.0, 8.0], vec![line("Room 4", 240, false)]);
        assert_eq!(found(&five, &[]).len(), 4);
    }

    #[test]
    fn a_heading_has_no_words_beside_it() {
        let mut texts = columns(&[(180, true); 4]);
        let all = [(0, Some(1)), (2, Some(3)), (4, Some(5)), (6, Some(7))];
        texts.push(text(
            [342.0, 10.0, 350.0, 15.0],
            vec![line("3", 140, false)],
        ));
        assert_eq!(found(&texts, &[]), all);
        texts[8].lines[0].text = "Criteria".to_owned();
        assert_eq!(found(&texts, &[]), all[..3]);
        // Above a table nobody can tell which of them names it.
        texts[7].lines.clear();
        assert_eq!(found(&texts, &[])[3], (6, None));
        texts.pop();
        assert_eq!(found(&texts, &[]), all);
    }

    #[test]
    fn a_line_that_is_bold_only_at_its_beginning_is_a_point() {
        let mut texts = columns(&[(180, true); 4]);
        texts[2].lines[0].end.1 = false;
        assert_eq!(
            found(&texts, &[]),
            [(0, Some(1)), (4, Some(5)), (6, Some(7))]
        );
        // Larger letters need not be bold.
        let mut large = columns(&[(240, false); 3]);
        large[0].lines[0].end.1 = true;
        assert_eq!(found(&large, &[]).len(), 3);
    }

    #[test]
    fn one_that_looks_like_the_headings_can_name_a_picture() {
        let mut texts = columns(&[(180, true); 4]);
        texts.pop();
        let all = [(0, Some(1)), (2, Some(3)), (4, Some(5)), (6, None)];
        assert_eq!(found(&texts, &[]), all[..3]);
        assert_eq!(found(&texts, &[[300.0, 20.0, 380.0, 60.0]]), all);
        // Too far below, or beside it.
        assert_eq!(found(&texts, &[[300.0, 28.0, 380.0, 60.0]]), all[..3]);
        assert_eq!(found(&texts, &[[330.0, 20.0, 390.0, 60.0]]), all[..3]);
        // A table is a text without lines.
        texts.push(text([300.0, 20.0, 380.0, 60.0], Vec::new()));
        assert_eq!(found(&texts, &[])[3], (6, Some(7)));
    }

    #[test]
    fn the_title_and_what_is_turned_are_no_headings() {
        let mut texts = columns(&[(180, true); 4]);
        let all = heads(&texts, &[1, 0, 0, 0, 0, 0, 0, 0], &[], HEIGHT, || false);
        assert_eq!(all.len(), 3);
        assert_eq!(all[0].text, 2);
        texts[2].level = false;
        assert_eq!(found(&texts, &[]).len(), 3);
        let titled = [1, 0, 0, 0, 1, 0, 0, 0];
        assert_eq!(heads(&texts, &titled, &[], HEIGHT, || false), []);
    }

    /// Three headings in a row, with so many rows of texts below them.
    fn table_of(rows: usize) -> (Vec<Text>, Vec<Head>) {
        let place = |at: usize| 100.0 * (at % 3) as f64;
        let mut texts: Vec<Text> = (0..3)
            .map(|at| {
                let seen = [place(at), 10.0, place(at) + 40.0, 15.0];
                text(seen, vec![line("Methods", 180, true)])
            })
            .collect();
        texts.extend((0..3 * rows).map(|at| {
            let top = 20.0 + 20.0 * (at / 3) as f64;
            let seen = [place(at), top, place(at) + 80.0, top + 15.0];
            text(seen, vec![line(SAYS, 180, false)])
        }));
        let heads = heads(&texts, &vec![0; texts.len()], &[], HEIGHT, || false);
        assert_eq!(heads.len(), 3);
        (texts, heads)
    }

    #[test]
    fn a_table_without_lines_is_read_by_columns() {
        let (texts, heads) = table_of(3);
        let (rows, columns) = (
            vec![0, 3, 1, 4, 2, 5, 6, 7, 8, 9, 10, 11],
            vec![0, 3, 6, 9, 1, 4, 7, 10, 2, 5, 8, 11],
        );
        let mut asked = Vec::new();
        let (read, kept) = settle(
            &texts,
            |at| at,
            heads.clone(),
            |pairs| {
                asked.push(pairs.to_vec());
                let by = if pairs.len() > 3 { &columns } else { &rows };
                (asked.len(), by.clone())
            },
        );
        assert_eq!((read, kept.len()), (2, 3));
        assert_eq!(asked[0], [(0, 3), (1, 4), (2, 5)]);
        assert!(
            [(3, 6), (6, 9), (4, 7), (7, 10), (5, 8), (8, 11)]
                .iter()
                .all(|own| asked[1].contains(own))
        );
        // Read by columns at once, nobody asks twice.
        let (read, kept) = settle(
            &texts,
            |at| at,
            heads.clone(),
            |pairs| (pairs.len(), columns.clone()),
        );
        assert_eq!((read, kept.len()), (3, 3));
        // Where no order does so, four of nine texts would stand behind the last heading.
        let (read, kept) = settle(&texts, |at| at, heads, |pairs| (pairs.len(), rows.clone()));
        assert_eq!((read, kept.len()), (0, 0));
        // Two of six are few enough.
        let (texts, heads) = table_of(2);
        let (_, kept) = settle(&texts, |at| at, heads, |_| ((), rows[..9].to_vec()));
        assert_eq!(kept.len(), 3);
    }

    #[test]
    fn a_table_without_lines_has_no_other_headings_and_nothing_between_its_columns() {
        // Whether it is asked for by its columns: with more than each heading and its text.
        let columns = |change: &dyn Fn(&mut Vec<Text>)| {
            let (mut texts, heads) = table_of(3);
            change(&mut texts);
            let mut columns = false;
            settle(
                &texts,
                |at| at,
                heads,
                |pairs| {
                    columns |= pairs.len() > 3;
                    ((), vec![0, 3, 1, 4, 2, 5, 6, 7, 8, 9, 10, 11])
                },
            );
            columns
        };
        assert!(columns(&|_| {}));
        // The second row has headings of its own.
        let bold = |many: usize| {
            move |texts: &mut Vec<Text>| {
                for text in &mut texts[6..6 + many] {
                    text.lines = vec![line("Variables", 180, true)];
                }
            }
        };
        assert!(!columns(&bold(1)) && !columns(&bold(3)));
        // The last row has none below it.
        assert!(columns(&|texts| {
            texts[9].lines = vec![line("Sum", 180, true)];
        }));
        let more = |seen: [f64; 4]| {
            move |texts: &mut Vec<Text>| texts.push(text(seen, vec![line("How", 180, true)]))
        };
        assert!(!columns(&more([84.0, 36.0, 96.0, 39.0])));
        // The names of the rows stand at the side.
        assert!(columns(&more([-40.0, 40.0, -5.0, 45.0])));
    }

    #[test]
    fn a_heading_above_two_texts_names_both() {
        let mut texts = columns(&[(180, true); 3]);
        texts[0].seen = [0.0, 10.0, 180.0, 15.0];
        texts[2].lines = vec![line(SAYS, 180, false)];
        texts[2].seen = [100.0, 20.0, 180.0, 60.0];
        texts[3].seen = [0.0, 70.0, 80.0, 90.0];
        let found = |texts: &[Text]| heads(texts, &[0; 6], &[], HEIGHT, || false);
        let names = |heads: &[Head]| {
            heads
                .iter()
                .map(|own| own.names.clone())
                .collect::<Vec<_>>()
        };
        let all = found(&texts);
        assert_eq!(names(&all), [vec![1, 2], vec![5]]);
        let kept = |order: [usize; 6]| {
            let mut tied = Vec::new();
            let read = |pairs: &[(usize, usize)]| {
                tied = pairs.to_vec();
                ((), order.to_vec())
            };
            let (_, kept) = settle(&texts, |at| at, all.clone(), read);
            (kept.len(), tied)
        };
        assert_eq!(kept([0, 1, 2, 3, 4, 5]), (2, vec![(4, 5)]));
        assert_eq!(kept([0, 2, 1, 3, 4, 5]).0, 2);
        assert_eq!(kept([0, 3, 1, 2, 4, 5]).0, 1);
        // Less than a quarter of the narrower one is below it.
        texts[0].seen[2] = 119.0;
        assert_eq!(names(&found(&texts)), [[1], [5]]);
        texts[0].seen[2] = 120.0;
        assert_eq!(names(&found(&texts)), [vec![1, 2], vec![5]]);
    }

    #[test]
    fn a_heading_stands_right_above_what_it_names() {
        let (texts, heads) = table_of(1);
        let kept = |order: [usize; 6]| {
            let read = |pairs: &[(usize, usize)]| {
                (
                    (),
                    if pairs.is_empty() {
                        (0..6).collect()
                    } else {
                        order.to_vec()
                    },
                )
            };
            let (_, kept) = settle(&texts, |at| at, heads.clone(), read);
            kept.iter().map(|head| head.text).collect::<Vec<_>>()
        };
        assert_eq!(kept([0, 3, 1, 4, 2, 5]), [0, 1, 2]);
        assert_eq!(kept([2, 5, 1, 4, 0, 3]), [0, 1, 2]);
        assert_eq!(kept([0, 3, 1, 2, 4, 5]), [0]);
        // One from the left and the next one from the right: nobody reads a row so.
        assert!(kept([0, 3, 2, 5, 1, 4]).is_empty());
    }

    #[test]
    fn paragraphs_with_the_mark_become_headings() {
        let paragraph = |words: &str, margin| {
            Element::Paragraph(Paragraph {
                content: vec![InlineContent::Text(TextSpan::plain(words))],
                indent_right_twips: margin,
                ..Paragraph::default()
            })
        };
        let shown = |elements: &[Element]| -> Vec<String> {
            let shown = elements.iter().map(|own| match own {
                Element::Heading(head) => format!("{} {}", head.level, head.content.len()),
                Element::Paragraph(own) => format!("p {}", own.content.len()),
                _ => String::new(),
            });
            shown.collect()
        };
        let (first, next) = (Some(FIRST.1), Some(NEXT.1));
        let mut all = [
            paragraph("one", first),
            Element::Paragraph(Paragraph::default()),
            paragraph("two", next),
            paragraph("three", first),
            paragraph("said", None),
            paragraph("four", next),
        ];
        raise(&mut all);
        assert_eq!(shown(&all), ["2 3", "p 0", "p 0", "2 1", "p 1", "2 1"]);
        let mut titled = [
            paragraph("one", first),
            Element::Heading(Heading::default()),
        ];
        raise(&mut titled);
        assert_eq!(shown(&titled)[0], "3 1");
        assert!(mark("a:", true).starts_with("<a:pPr marR=\"-6350\">"));
        assert_eq!([-6350 / 635, -12700 / 635], [FIRST.1, NEXT.1]);
    }
}
