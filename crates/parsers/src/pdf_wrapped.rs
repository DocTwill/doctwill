//! Words that the end of a line divides, in the text of the pages.
//!
//! Typesetting divides a long word at the end of a line with a hyphen, and
//! the lines are joined in the text: "decompo-" and "sition" stand as
//! "decompo-sition". A hyphen at the end of a line can also belong to the
//! word, as in "long-" and "term". The document decides, by the first of these
//! that applies:
//!
//! 1. The word, or another form of it, stands with its hyphen inside a line,
//!    at least as often as in one piece: the hyphen stays.
//! 2. The next word joins two words that share their end, as "and" in "long-
//!    and short-term": it stays. "Quan-to" is not such a pair in a file that
//!    knows "quanto" better than "quan".
//! 3. The word stands somewhere in one piece: the hyphen goes.
//! 4. A capital letter follows, as in "Saxe-Coburg", or a part has one letter:
//!    it stays.
//! 5. The first or the last part is one that English compounds are made with,
//!    as in "self-made" and "home-based", both parts are equal, or capitals
//!    stand before small letters, as in "ICU-based": it stays.
//! 6. The habits of the file, see [`Habits`], and what it does elsewhere with
//!    the two parts.
//!
//! All of this is about the hyphens at the ends of lines. Where the same word
//! stands with its hyphen inside a line too, as "school-wide" in a file that
//! mostly writes "schoolwide", the words beside it tell the two places apart.
//!
//! A letter or two beside a digit are part of a number, as in "38b-c000819",
//! which keeps its hyphen in any case. A soft hyphen always divides a word, if
//! the file writes the hyphens inside its lines as plain ones.
//!
//! The foot of a column or of a page can divide a word too, and then its parts
//! stand in two texts. [`Wrapped::mend`] gives the first one the whole word
//! before all this, if the file has it in one piece elsewhere, or if the page
//! shows both parts together and the second one is no word by itself.
use super::pdf_furniture::{Row, rows};
use doctwill_core::letters::Letter;
use doctwill_core::{Document, Kind, Source};
use doctwill_pdf::{QuickMap, layout::TextSpan};
use std::borrow::Cow;
use std::cell::OnceCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::{Bound, Range};

/// Words to remember from one file. Past them nothing more is learnt.
const MAX_WORDS: usize = 200_000;
/// Letters on one side of a hyphen. A longer run is no word.
const MAX_LETTERS: usize = 40;
/// Bytes of a word with all its parts. A longer one is no word either, and keeps its hyphens.
/// Each of them looks at the whole word.
const MAX_CHAIN: usize = 256;
/// Signs on each side of a word that can belong to an address.
const MAX_ADDRESS: usize = 500;
/// A gap of this many times the size of a line parts it into pieces, so that
/// columns side by side stay apart. A space between words is about a quarter,
/// at most half in a justified line; the space between two columns is often
/// little more than one.
const GUTTER: f32 = 0.75;
/// Where the ink of two runs is this many times the size apart, a column can
/// begin all the same: the space at the end of a run fills a gutter.
const APART: f32 = 0.5;
/// The next line of a piece stands below it within this many times its size.
const NEXT: f32 = 3.;
/// Runs of which one is more than so many times as large as the other are no line.
const LARGE: f32 = 1.5;
/// Lines of a page that are looked at. A page with more keeps its hyphens.
const MAX_ROWS: usize = 5_000;
/// Pieces after a piece of a line among which the next line below it is
/// sought: the rest of its line and the lines below, several pieces each.
const AHEAD: usize = 96;
/// Longer forms of a word with a hyphen that are counted.
const MAX_FORMS: usize = 20;

/// Blocks that can stand between the two parts of a word: the notes and the caption at the
/// foot of a column.
const BETWEEN: usize = 4;
/// The same at the foot of a page, if the page shows that the word goes on.
const FEW: usize = 8;
/// So many texts further on the second part is still sought if the file has the word in one
/// piece: behind the notes of a page, or in a text that is read in a wrong order. A file with
/// more such words has them sought near by only.
const FAR: usize = 40;
const MOST_FAR: usize = 2_000;

/// So many letters of the words beside a divided one tell its place from others, if
/// these words are not further away than so many signs.
const BESIDE_LETTERS: usize = 3;
const BESIDE_WITHIN: usize = 64;

const HYPHENS: [char; 3] = ['-', '\u{2010}', '\u{ad}'];
/// Signs of the text form that hold several words together.
const SIGNS: [char; 9] = ['*', '_', '`', '[', ']', '<', '>', '|', '\\'];

/// Words that join two words which share their end: "left- and right-hand",
/// "Vor- und Nachteile". Each stands behind such a hyphen inside a line in
/// several of 5,000 files.
const JOINTS: [&str; 24] = [
    "and", "or", "to", "und", "oder", "bis", "sowie", "als", "et", "ou", "y", "o", "e", "i", "en",
    "of", "og", "och", "eller", "ja", "tai", "või", "és", "и",
];
/// Those of them that no divided word ends with, unless the file has that word in
/// one piece too: "Ferdin-and".
const SURE: [&str; 3] = ["and", "und", "sowie"];
/// Those that end divided words of another language only: "industri-eller".
const FOREIGN: [&str; 5] = ["oder", "og", "och", "eller", "és"];
/// The others are among so many words at least once in their language. In a file
/// with fewer of them they end divided words, as "en" in German: 70 of 71 places.
const FREQUENT: u32 = 500;
/// A shorter text need not have such a word by itself.
const SHORT_TEXT: u32 = 100;
/// These also stand behind the hyphen of a verb: "parlons-en", "fazendo-o".
const HUNG: [&str; 5] = ["en", "y", "o", "e", "i"];

/// Parts that take a hyphen before or after a word of four letters or more.
/// Where nothing else in 1,700 files decided, 117 of 124 words with them had one.
const FIRST: [&str; 5] = ["cross", "low", "non", "self", "well"];
const LAST: [&str; 4] = ["based", "making", "related", "term"];

fn letter(c: char) -> bool {
    c.is_letter() || unicode_mark(c)
}

/// A combining mark, which belongs to the letter before it.
fn unicode_mark(c: char) -> bool {
    matches!(c as u32, 0x0300..=0x036F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF)
}

fn fits(part: &str) -> bool {
    part.chars().nth(MAX_LETTERS).is_none()
}

/// More than one letter.
fn long(part: &str) -> bool {
    part.chars().nth(1).is_some()
}

/// Most words are in lower case already.
fn lower(word: &str) -> Cow<'_, str> {
    match word.bytes().all(|b| b.is_ascii_lowercase()) {
        true => Cow::Borrowed(word),
        false => Cow::Owned(word.to_lowercase()),
    }
}

fn capitals(part: &str) -> bool {
    part.chars().all(|c| c.is_uppercase() || unicode_mark(c))
}

/// The words of a text that have a hyphen between two letters, from the first
/// letter to the last. Where lines are joined, a space can follow the hyphen.
fn hyphened(text: &str, joined: bool) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = Vec::new();
    // The first bytes of the three hyphens.
    for at in memchr::memchr3_iter(b'-', 0xE2, 0xC2, text.as_bytes()) {
        let Some(after) = text[at..].strip_prefix(HYPHENS) else {
            continue;
        };
        let after = after.strip_prefix(' ').filter(|_| joined).unwrap_or(after);
        let rest = after.trim_start_matches(letter);
        let end = text.len() - rest.len();
        if rest.len() == after.len() {
            continue;
        }
        match out.last_mut() {
            Some(word) if word.end == at => word.end = end,
            _ => {
                let start = text[..at].trim_end_matches(letter).len();
                if start < at {
                    out.push(start..end);
                }
            }
        }
    }
    out
}

/// Runs of letters in a line, near enough: other signs than ASCII count too.
fn words(text: &str) -> u32 {
    let inner = |b: u8| b.is_ascii_alphabetic() || !b.is_ascii();
    let bytes = text.as_bytes();
    let next = bytes.windows(2).filter(|w| !inner(w[0]) && inner(w[1]));
    next.count() as u32 + u32::from(bytes.first().is_some_and(|b| inner(*b)))
}

/// The name of a class or a product, as "LineTracing".
fn camel(word: &str) -> bool {
    let (second, third) = (word.chars().skip(1), word.chars().skip(2));
    let mut letters = word.chars().zip(second).zip(third);
    letters.any(|((a, b), c)| a.is_lowercase() && b.is_uppercase() && c.is_lowercase())
}

/// The parts of a word at the end of a line, one of which makes a compound.
fn makes_compound(left: &str, right: &str) -> bool {
    let long = |part: &str| part.chars().nth(3).is_some();
    FIRST.contains(&left) && long(right)
        || LAST.contains(&right) && long(left)
        || adverb(left, right)
}

/// An adverb and a participle, as in "newly-formed". In 5,000 files all 28 words
/// of this form at the end of a line were compounds.
fn adverb(left: &str, right: &str) -> bool {
    let long = |part: &str| part.chars().nth(4).is_some();
    left.ends_with("ly")
        && (right.ends_with("ed") || right.ends_with("ing"))
        && long(left)
        && long(right)
}

/// The letters before the hyphen that ends a line, and whether they follow
/// another hyphen, as in "meta-analy-".
fn end(text: &str) -> Option<(&str, bool)> {
    let rest = text.trim_end().strip_suffix(HYPHENS)?;
    let before = rest.trim_end_matches(letter);
    let left = &rest[before.len()..];
    (!left.is_empty() && fits(left)).then_some((left, before.ends_with(HYPHENS)))
}

/// A text that ends inside a word, and one that can go on with it.
struct Torn {
    /// The two parts, in lower case.
    left: String,
    right: String,
    /// The hyphen in the document.
    hyphen: Range<usize>,
    /// All that belongs to the second part, up to the next blank.
    rest: Range<usize>,
    /// All that belongs to the first part, from the last blank on, if the second part is a text by
    /// itself: then the word goes there.
    first: Option<Range<usize>>,
    /// How many texts stand between the two parts, and how many of them begin with a small letter.
    between: usize,
    small: usize,
    /// Both stand on the same page, and in the same signs of emphasis.
    beside: bool,
    alike: bool,
    /// The page shows the second part right below the first one.
    below: bool,
    /// The second part begins a line of the next page, and nothing goes on with the first one.
    turned: bool,
    /// The sheets of a booklet hold them, see [`sheet`], and the text of the first one does not go on
    /// with the next one.
    folded: bool,
    /// The second part was located by printed number, so the paragraph
    /// before it in the file need not end with our hyphen.
    printed: bool,
}

impl Torn {
    fn whole(&self) -> String {
        format!("{}{}", self.left, self.right)
    }

    /// How sure it is that the two parts are one word: 0 is the surest, and `None` is no word.
    /// Two parts in other signs of emphasis stay apart, but no other first part gets the second one
    /// if the file has their word.
    fn rank(&self, alone: &Alone, forms: u32, claims: &HashMap<usize, Claim>) -> Option<u8> {
        let (whole, right) = (self.whole(), alone.of(&self.right));
        let is_near = self.small == 0 && self.between <= BETWEEN && self.first.is_none();
        let is_known = alone.of(&whole) > 0 || forms > 0;
        // The page shows it, and the second part is no word by itself.
        if is_near && (is_known || self.below && self.between == 0 && right == 0) {
            return Some(0);
        }
        // Two texts far from each other can make a short word by chance, and so can a text
        // that is one word.
        if (alone.of(&whole) > 0 || is_known && self.first.is_none())
            && whole.chars().nth(4).is_some()
            && long(&self.right)
            && (self.right.chars().nth(2).is_some() || right <= 1)
        {
            return Some(1);
        }
        // Behind notes the first part is no word by itself either. The notes can end inside a
        // word too, but the text above them ends first, and goes on first.
        let is_shown = match self.between {
            0 if !self.printed => right == 0,
            0..=FEW => {
                let claim = claims.get(&self.rest.start);
                let is_first = claim.is_some_and(|c| c.first == self.hyphen.start && !c.beside);
                self.first.is_none() && right <= 1 && alone.of(&self.left) == 0 && is_first
            }
            _ => false,
        };
        let goes_on = self.small == 0 && self.turned && !self.folded;
        (self.alike && goes_on && is_shown).then_some(2)
    }
}

/// The texts that could go on with one second part.
struct Claim {
    /// Where the first of them ends.
    first: usize,
    /// One of them stands on the page of the second part.
    beside: bool,
}

/// The two page numbers on a sheet that can be one of a booklet: their sum is the same on all of them,
/// as 36 and 25, 26 and 35, 34 and 27. They are all that stands in the lowest or the highest row.
fn sheet(rows: &[Row]) -> Option<(u32, u32)> {
    let number = |text: &str| text.parse::<u32>().ok().filter(|_| text.len() <= 4);
    let two = |row: &Row| {
        let words = row.spans.iter().flat_map(|s| s.text.split_whitespace());
        let words: Vec<&str> = words.take(3).collect();
        let &[a, b] = &words[..] else {
            return None;
        };
        let (a, b) = number(a).zip(number(b))?;
        (a.abs_diff(b) > 1).then_some((a, b))
    };
    let lowest = rows.iter().min_by(|a, b| a.y.total_cmp(&b.y));
    let highest = rows.iter().max_by(|a, b| a.y.total_cmp(&b.y));
    lowest.and_then(two).or_else(|| highest.and_then(two))
}

/// The first and last words of each printed page, with a little
/// context to distinguish them from other blocks on the same sheet.
struct Leaf {
    number: u32,
    top: String,
    foot: String,
}

fn leaves(rows: &[Row]) -> Option<[Leaf; 2]> {
    let (left, right) = sheet(rows)?;
    let numbers = [rows.first()?, rows.last()?].into_iter().find(|row| {
        matches!(&row.spans[..], [a, b] if a.text.trim().parse() == Ok(left) && b.text.trim().parse() == Ok(right))
    })?;
    let cut = (numbers.spans[0].bbox.right() + numbers.spans[1].bbox.x) * 0.5;
    let body = rows.iter().filter(|row| !std::ptr::eq(*row, numbers));
    if body
        .clone()
        .flat_map(|r| &r.spans)
        .any(|s| s.bbox.x < cut && s.bbox.right() > cut)
    {
        return None;
    }
    let leaf = |number, right| {
        let mut lines = body.clone().filter_map(|row| {
            let split = row.spans.partition_point(|s| s.bbox.x < cut);
            let line = if right {
                &row.spans[split..]
            } else {
                &row.spans[..split]
            };
            (!line.is_empty()).then_some(line)
        });
        let start = lines.next()?.first()?.text.trim();
        lines.next()?;
        let end = lines.next_back()?.last()?.text.trim();
        let top = start
            .split_whitespace()
            .take(2)
            .collect::<Vec<_>>()
            .join(" ");
        let mut foot = end.split_whitespace().rev().take(2).collect::<Vec<_>>();
        foot.reverse();
        let foot = foot.join(" ");
        (top.len().max(foot.len()) <= MAX_CHAIN).then_some(Leaf { number, top, foot })
    };
    Some([leaf(left, false)?, leaf(right, true)?])
}

/// The column reader can already have joined a broken word over
/// the fold. Separate just that boundary when another sheet confirms
/// the number pair. Neither the body nor the printed numbers move.
pub(super) fn unfold(
    pdf: &doctwill_pdf::PdfDocument,
    i: usize,
    spans: &[TextSpan],
    view: &str,
) -> Option<String> {
    if !(8..=MAX_ROWS).contains(&spans.len())
        || !view.contains(HYPHENS)
        || view.contains(['|', '\t'])
        || view.contains("<table")
        || spans
            .iter()
            .filter(|s| s.text.trim().len() <= 4 && s.text.trim().parse::<u32>().is_ok())
            .nth(1)
            .is_none()
    {
        return None;
    }
    let [a, b] = leaves(&rows(spans))?;
    if !a.foot.ends_with(HYPHENS) || !b.top.starts_with(char::is_lowercase) {
        return None;
    }
    let (before, after) = view.split_once(&a.foot)?;
    let right = after.trim_start();
    if !right.starts_with(&b.top) || after.contains(&a.foot) || after.starts_with("\n\n") {
        return None;
    }
    let band = pdf.band_runs()?;
    let mut near = i.saturating_sub(FEW)..band.len().min(i + 1 + FEW);
    let same = |j: usize| {
        let mut numbers = band[j].iter().filter_map(|(place, word)| {
            (word.len() <= 4).then_some((place, word.parse::<u32>().ok()?))
        });
        let (Some((x, m)), Some((y, n)), None) = (numbers.next(), numbers.next(), numbers.next())
        else {
            return false;
        };
        (x.y - y.y).abs() < x.height && m.abs_diff(n) > 1 && m + n == a.number + b.number
    };
    near.any(|j| j != i && same(j))
        .then(|| format!("{before}{}\n\n{right}", a.foot))
}

/// An image's recognized words may not share a baseline. Advance from
/// the starts at one margin, following the horizontal space between
/// words. Refuse a broken chain or two plausible rows for one word.
/// These are already accepted text-layer runs. No hidden text is read
/// through a second path.
pub(super) fn scan(spans: &[TextSpan]) -> Option<Vec<TextSpan>> {
    if !(3..=1024).contains(&spans.len()) || !spans[0].is_invisible {
        return None;
    }
    let em = spans[0].font_size;
    if !em.is_finite()
        || em <= 0.
        || spans.iter().any(|s| {
            !s.is_invisible
                || s.wmode != 0
                || s.rotation_degrees != 0.
                || s.mcid.is_some()
                || s.artifact_type.is_some()
                || s.text_rise != 0.
                || s.font_name != spans[0].font_name
                || !s.font_size.is_finite()
                || (s.font_size - em).abs() > 0.1 * em
                || s.text.trim().is_empty()
                || s.text.len() > 1024
                || !s.bbox.x.is_finite()
                || !s.bbox.y.is_finite()
                || !s.bbox.right().is_finite()
                || s.bbox.width <= 0.
                || s.rtl_place.is_some()
        })
    {
        return None;
    }
    let mut runs: Vec<_> = spans.iter().collect();
    runs.sort_by(|a, b| {
        a.bbox
            .x
            .total_cmp(&b.bbox.x)
            .then(b.bbox.y.total_cmp(&a.bbox.y))
    });
    let left = runs[0].bbox.x;
    let first = runs.partition_point(|s| s.bbox.x - left < 0.3 * em);
    if !(3..=128).contains(&first) {
        return None;
    }
    let mut rows: Vec<_> = runs[..first].iter().map(|&s| vec![s]).collect();
    rows.sort_by(|a, b| b[0].bbox.y.total_cmp(&a[0].bbox.y));
    let same = |a: &&TextSpan, b: &&TextSpan| (a.bbox.x - b.bbox.x).abs() < 0.1 * em;
    for group in runs[first..].chunk_by_mut(same) {
        if group.last()?.bbox.x - group[0].bbox.x > 0.2 * em {
            return None;
        }
        group.sort_by(|a, b| b.bbox.y.total_cmp(&a.bbox.y));
        let mut places = Vec::new();
        for (i, row) in rows.iter().enumerate() {
            let prev = row.last()?;
            let gap = (group[0].bbox.x - prev.bbox.right()) / em;
            let blank =
                prev.text.ends_with(char::is_whitespace) || group[0].text.starts_with(HYPHENS);
            if (-0.1..0.65).contains(&gap) {
                places.push((i, (gap - if blank { 0. } else { 0.3 }).abs()));
            }
        }
        // Where lines end above one another, their continuations must
        // keep that order, even if one is closer to its neighbour.
        let mut from = 0;
        for (n, &s) in group.iter().enumerate() {
            let through = places.len().checked_sub(group.len() - n)?;
            let mut best = None;
            let mut nearest = f32::INFINITY;
            let mut other = f32::INFINITY;
            for (j, &(i, dx)) in places[from..=through].iter().enumerate() {
                let dy = (s.bbox.y - rows[i][0].bbox.y).abs() / em;
                if dy >= 0.85 {
                    continue;
                }
                let distance = dx + 0.1 * dy;
                if distance < nearest {
                    other = nearest;
                    nearest = distance;
                    best = Some((i, from + j + 1));
                } else {
                    other = other.min(distance);
                }
            }
            if other - nearest < 0.01 {
                return None;
            }
            let (i, next) = best?;
            rows[i].push(s);
            from = next;
        }
    }
    let mut aligned = Vec::with_capacity(spans.len());
    let mut upper = None;
    let mut changed = false;
    let mut spaces = false;
    for row in rows {
        let low = row.iter().map(|s| s.bbox.y).reduce(f32::min)?;
        let high = row.iter().map(|s| s.bbox.y).reduce(f32::max)?;
        let y = (low + high) * 0.5;
        if high - low > 0.85 * em || upper.is_some_and(|u| !(0.65..2.).contains(&((u - y) / em))) {
            return None;
        }
        upper = Some(y);
        changed |= high - low > 0.1 * em;
        let mut words = 0;
        for s in row {
            let mut run = s.clone();
            run.bbox.y = y;
            spaces |= scan_spaces(&mut run);
            words += run
                .text
                .split_whitespace()
                .filter(|w| w.contains(char::is_alphabetic))
                .count();
            aligned.push(run);
        }
        if words < 4 {
            return None;
        }
    }
    let divided = aligned.first()?.text.trim().starts_with(char::is_lowercase)
        || aligned.last()?.text.trim().ends_with(HYPHENS);
    (changed || spaces && divided).then_some(aligned)
}

/// On one baseline the word runs can already be one run, though
/// the glyph origins still show where the pen left a space.
fn scan_spaces(run: &mut TextSpan) -> bool {
    let count = run.char_x_offsets.len();
    if count < 2
        || run.char_widths.len() != count
        || run.text.chars().count() != count
        || run.bbox.width - run.char_widths.iter().sum::<f32>() < 0.2 * run.font_size
    {
        return false;
    }
    let mut add = Vec::new();
    let mut previous = ' ';
    for (i, (at, c)) in run.text.char_indices().enumerate() {
        if previous.is_alphabetic() && c.is_alphabetic() {
            let x = run.char_x_offsets[i - 1] + run.char_widths[i - 1];
            let gap = run.char_x_offsets[i] - x;
            if (0.2..0.65).contains(&(gap / run.font_size)) {
                add.push((i, at, x, gap));
            }
        }
        previous = c;
    }
    let changed = !add.is_empty();
    for (i, at, x, gap) in add.into_iter().rev() {
        run.text.insert(at, ' ');
        run.char_widths.insert(i, gap);
        run.char_x_offsets.insert(i, x);
    }
    changed
}

/// Two words of which the first one ends as another word behind the second one.
fn shared(left: &str, right: &str) -> String {
    format!("{left}- {right}").to_lowercase()
}

/// The letters that begin a line, and whether a hyphen follows them.
fn start(text: &str) -> Option<(&str, bool)> {
    let text = text.trim_start();
    let at = text.find(|c: char| !letter(c)).unwrap_or(text.len());
    let (right, after) = text.split_at(at);
    (!right.is_empty() && fits(right)).then_some((right, after.starts_with(HYPHENS)))
}

/// The nearest letters of the words before and behind a stretch of a text, in lower case. The
/// rest of these words can stand in another line. None are at an edge.
fn beside(text: &str, at: Range<usize>) -> (String, String) {
    let nearest = |side: &mut dyn Iterator<Item = char>| -> String {
        let side = side
            .take(BESIDE_WITHIN)
            .skip_while(|c| !c.is_alphanumeric());
        let word = side.take_while(|c| c.is_alphanumeric());
        word.take(BESIDE_LETTERS)
            .flat_map(char::to_lowercase)
            .collect()
    };
    let (before, after) = (&text[..at.start], &text[at.end..]);
    (
        nearest(&mut before.chars().rev()),
        nearest(&mut after.chars()),
    )
}

/// What tells the end of a line from other places with the same word: the page, both parts
/// of the word, and the words beside it. The last part is not known at the foot of a column.
fn mark(page: usize, left: &str, right: &str, before: &str, after: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    (page, left, right, before, after).hash(&mut hasher);
    hasher.finish()
}

/// One part of a line, without a wide gap inside.
struct Piece {
    text: String,
    /// The edges of its stretch, the parts of the line that a gutter parts from
    /// the others.
    x0: f32,
    x1: f32,
    y: f32,
    size: f32,
}

/// The left and the right edge of a run without the blanks at its ends.
fn edges(s: &TextSpan) -> (f32, f32) {
    let (x0, x1) = (s.bbox.x, s.bbox.x + s.bbox.width);
    let inner = s.text.trim();
    if inner.is_empty() || inner.len() == s.text.len() {
        return (x0, x1);
    }
    let before = s.text.chars().take_while(|c| c.is_whitespace()).count();
    let after = s.text.chars().rev().take_while(|c| c.is_whitespace());
    let (after, all) = (after.count(), s.text.chars().count());
    let width = |at: Range<usize>| {
        let known = s.char_widths.get(at.clone());
        let known = known.filter(|_| s.char_widths.len() == all);
        known.map_or(0.25 * s.font_size * at.len() as f32, |w| w.iter().sum())
    };
    (x0 + width(0..before), x1 - width(all - after..all))
}

/// The pieces of a row, from the top. A title in the next column draws the lines beside it
/// into one row, where their runs stand over each other.
fn pieces(row: &Row) -> Vec<Piece> {
    let over = |pair: &[&TextSpan]| pair[1].bbox.x < pair[0].bbox.right() - 0.5 * pair[1].font_size;
    if !row.spans.windows(2).any(over) {
        return pieces_of(&row.spans, row.y, row.size);
    }
    let mut runs = row.spans.clone();
    runs.sort_by(|a, b| b.bbox.y.total_cmp(&a.bbox.y));
    let same = |a: &&TextSpan, b: &&TextSpan| {
        let small = a.font_size.min(b.font_size);
        a.font_size.max(b.font_size) <= LARGE * small && a.bbox.y - b.bbox.y <= 0.5 * small
    };
    let lines = runs.chunk_by_mut(same).flat_map(|line| {
        line.sort_by(|a, b| a.bbox.x.total_cmp(&b.bbox.x));
        let main = line.iter().max_by_key(|s| s.text.len());
        let (y, size) = main.map_or((row.y, row.size), |s| (s.bbox.y, s.font_size));
        pieces_of(line, y, size)
    });
    lines.collect()
}

/// The pieces of a line of this height and size.
fn pieces_of(line: &[&TextSpan], y: f32, size: f32) -> Vec<Piece> {
    let mut out: Vec<Piece> = Vec::new();
    // The pieces of a stretch all reach from its first run to its last one.
    let (mut stretch, mut end) = (0, f32::NEG_INFINITY);
    let whole = |stretch: &mut [Piece], end| stretch.iter_mut().for_each(|piece| piece.x1 = end);
    let (mut edge, mut ink, mut blank) = (f32::NEG_INFINITY, f32::NEG_INFINITY, false);
    for s in line {
        let gap = s.bbox.x - edge;
        let (from, to) = edges(s);
        edge = s.bbox.x + s.bbox.width;
        let far = out.is_empty() || gap > GUTTER * size;
        if far {
            whole(&mut out[stretch..], end);
            (stretch, end) = (out.len(), edge);
        }
        end = end.max(edge);
        if far || from - ink > APART * size {
            out.push(Piece {
                text: String::new(),
                x0: out[stretch..].first().map_or(s.bbox.x, |p| p.x0),
                x1: edge,
                y,
                size,
            });
        }
        ink = to;
        let Some(piece) = out.last_mut() else {
            continue;
        };
        let spaced = blank || gap > 0.15 * size || s.text.starts_with(char::is_whitespace);
        if !piece.text.is_empty() && spaced {
            piece.text.push(' ');
        }
        piece.text.push_str(s.text.trim());
        blank = s.text.ends_with(char::is_whitespace);
    }
    whole(&mut out[stretch..], end);
    out
}

/// Whether these bytes stand in an address: "www.a-b.org", "a.org/b-c". It
/// ends at a blank, and at the marks of a cell or of a link.
fn in_address(text: &str, at: Range<usize>) -> bool {
    let within = |c: &char| !c.is_whitespace() && !"<>[]".contains(*c);
    let before = text[..at.start].chars().rev().take(MAX_ADDRESS);
    let after = text[at.end..].chars().take(MAX_ADDRESS);
    let before = before.take_while(within).map(char::len_utf8).sum::<usize>();
    let after = after.take_while(within).map(char::len_utf8).sum::<usize>();
    let part = &text[at.start - before..at.end + after];
    ["://", "www.", "@"].iter().any(|sign| part.contains(sign))
        || part
            .split_once('/')
            .is_some_and(|(host, _)| host.contains('.'))
}

/// What a hyphen at the end of a line stands for.
#[derive(Clone, Copy)]
enum Fate {
    /// It divides a word and goes.
    Divided,
    /// It belongs to the word.
    Compound,
    /// It stands for the end that the word shares with a later one: "Vor- und".
    Pair,
    /// Either of the two last ones. The text stays as it is.
    Open,
}

/// A hyphen of the text that stands at the end of a line on the page.
struct Place<'a> {
    left: &'a str,
    right: &'a str,
    /// Both parts of a longer word: "meta-" and "" around "analy-sis".
    around: (&'a str, &'a str),
    /// The hyphen, and the space behind it.
    at: Range<usize>,
    /// Where that space begins.
    space: usize,
    /// The next line of the page begins with the right part.
    below: bool,
    /// One or two letters beside a digit are part of a number: "38b-c000819".
    number: bool,
    soft: bool,
}

impl Place<'_> {
    /// The word goes on in small letters, or all of it stands in capitals.
    fn small(&self) -> bool {
        self.right.starts_with(char::is_lowercase)
            || long(self.left) && capitals(self.left) && capitals(self.right)
    }

    fn chain(&self) -> bool {
        self.around != ("", "")
    }

    /// What changes in the text: the hyphen goes with the space behind it, or that
    /// space alone if the hyphen stays. A pair as "Vor- und" has both.
    fn edit(&self, fate: Fate) -> Option<(Range<usize>, &'static str)> {
        let space = self.space..self.at.end;
        match fate {
            Fate::Divided => Some((self.at.clone(), "")),
            Fate::Compound => (self.below && !space.is_empty()).then_some((space, "")),
            Fate::Pair => space.is_empty().then_some((space, " ")),
            Fate::Open => None,
        }
    }

    /// The whole word with this between the parts, in lower case.
    fn with(&self, middle: &str) -> String {
        let (before, after) = self.around;
        let word = [before, self.left, middle, self.right, after].concat();
        plain(&word)
    }

    /// What tells this place from another one.
    fn key(&self) -> (String, usize) {
        let word = [self.around.0, self.left, "-", self.right, self.around.1].concat();
        (word, self.around.0.len() + self.left.len())
    }
}

/// In lower case, with one sign for every hyphen and no space behind it.
fn plain(word: &str) -> String {
    word.chars()
        .filter(|c| *c != ' ')
        .map(|c| if HYPHENS.contains(&c) { '-' } else { c })
        .flat_map(char::to_lowercase)
        .collect()
}

/// Which words a set can have, told by the first and the last byte of a word and
/// by its length: most words of a text are in no set. A capital letter of ASCII
/// counts as its small one.
#[derive(Default)]
struct Likely(Vec<u64>);

impl Likely {
    fn place(word: &str) -> (usize, u64) {
        let bytes = word.as_bytes();
        let edge = |byte: Option<&u8>| usize::from(byte.map_or(0, |b| b & 31));
        let place = edge(bytes.first()) << 9 | edge(bytes.last()) << 4 | bytes.len() & 15;
        (place / 64, 1 << (place % 64))
    }

    fn add(&mut self, word: &str) {
        self.0.resize(256, 0);
        let (at, bit) = Self::place(word);
        self.0[at] |= bit;
    }

    fn has(&self, word: &str) -> bool {
        let (at, bit) = Self::place(word);
        self.0.get(at).is_some_and(|bits| bits & bit != 0)
    }
}

/// How often words stand in the text, apart from those that have a hyphen.
#[derive(Default)]
struct Alone {
    /// In lower case.
    words: QuickMap<String, u32>,
    /// Those with a capital letter inside, which name a class or a product.
    names: QuickMap<String, u32>,
    /// As they are written.
    exact: QuickMap<String, u32>,
    /// Those of these words that are in ASCII.
    likely: Likely,
    /// First parts of divided words, and last ones.
    beginnings: Unmet,
    endings: Unmet,
}

/// Parts of divided words, in lower case, until another word of the text is found
/// that begins or ends with them.
#[derive(Default)]
struct Unmet {
    parts: HashSet<String>,
    likely: Likely,
    /// Their lengths by the letter at the outer edge: few words have one of them.
    sizes: [u64; 32],
}

impl Unmet {
    /// The same one for a capital and its small letter.
    fn slot(edge: Option<char>) -> usize {
        let small = |c: char| match c.is_ascii() {
            true => c,
            false => c.to_lowercase().next().unwrap_or(c),
        };
        edge.map_or(0, |c| small(c) as usize & 31)
    }

    fn want(&mut self, part: String, edge: Option<char>) {
        self.sizes[Self::slot(edge)] |= 1 << part.len().min(63);
        self.likely.add(&part);
        self.parts.insert(part);
    }

    /// Forget the parts of these lengths at the edge of a word, where two letters
    /// and more stand beside them.
    fn forget<'a>(&mut self, mut sizes: u64, at: impl Fn(usize) -> Option<(&'a str, &'a str)>) {
        while sizes != 0 {
            let size = sizes.trailing_zeros() as usize;
            sizes &= sizes - 1;
            if let Some((part, rest)) = at(size)
                && self.likely.has(part)
                && long(rest)
            {
                self.parts.remove(part);
            }
        }
    }
}

impl Alone {
    fn of(&self, word: &str) -> u32 {
        self.words.get(word).copied().unwrap_or(0)
    }

    /// How many of both parts are words of their own.
    fn parts(&self, left: &str, right: &str) -> usize {
        usize::from(self.of(left) > 0) + usize::from(self.of(right) > 0)
    }

    /// Count this word.
    fn want(&mut self, word: String) {
        if word.is_ascii() {
            self.likely.add(&word);
        }
        self.words.entry(word).or_default();
    }

    /// Look for words that begin or end with the parts of this one.
    fn want_edges(&mut self, left: String, right: String) {
        let (first, last) = (left.chars().next(), right.chars().next_back());
        self.beginnings.want(left, first);
        self.endings.want(right, last);
    }

    /// Forget the parts that this word begins or ends with.
    fn meet(&mut self, word: &str) {
        let shorter = (1 << word.len().min(63)) - 1;
        let first = self.beginnings.sizes[Unmet::slot(word.chars().next())] & shorter;
        let last = self.endings.sizes[Unmet::slot(word.chars().next_back())] & shorter;
        if first | last != 0 {
            let word = lower(word);
            self.beginnings
                .forget(first, |size| word.split_at_checked(size));
            self.endings.forget(last, |size| {
                let (rest, part) = word.split_at_checked(word.len().checked_sub(size)?)?;
                Some((part, rest))
            });
        }
    }

    fn count(&mut self, text: &str) {
        let mut from = 0;
        for word in hyphened(text, true) {
            self.count_plain(&text[from..word.start]);
            from = word.end;
        }
        self.count_plain(&text[from..]);
    }

    /// Count the words of a text without words that have a hyphen.
    fn count_plain(&mut self, text: &str) {
        for word in text.split(|c| !letter(c)).filter(|word| !word.is_empty()) {
            self.meet(word);
            if word.is_ascii() && !self.likely.has(word) {
                continue;
            }
            // Half a word at the end of one paragraph and at the start of the
            // next one stands for no word.
            let at = word.as_ptr() as usize - text.as_ptr() as usize;
            let before = text[..at].trim_end();
            if text[at + word.len()..].starts_with(HYPHENS)
                || before.ends_with(HYPHENS) && text[before.len()..at].contains('\n')
            {
                continue;
            }
            if let Some(n) = self.exact.get_mut(word) {
                *n += 1;
            }
            if let Some(n) = self.words.get_mut(lower(word).as_ref()) {
                if camel(word) {
                    *self.names.entry(word.to_lowercase()).or_default() += 1;
                } else {
                    *n += 1;
                }
            }
        }
    }
}

/// The text without the lines that stand for its pictures. What stands behind one goes on from
/// what stands before it.
fn without_pictures(doc: &Document) -> Cow<'_, str> {
    let (mut text, mut from) = (String::new(), 0);
    for picture in doc.blocks.iter().filter(|b| b.kind == Kind::Image) {
        if let Some(part) = doc.content.get(from..picture.start) {
            text.push_str(part);
            from = picture.end;
        }
    }
    if from == 0 {
        return Cow::Borrowed(&doc.content);
    }
    Cow::Owned(text + doc.content.get(from..).unwrap_or_default())
}

/// What the file does with hyphens, for a word that it writes only once.
///
/// A compound is as likely at the end of a line as anywhere else. So the
/// compounds inside the lines tell how many of the hyphens at the ends of
/// lines belong to compounds, and the others divide a word. The line ends that
/// the file itself decides count twice as much.
struct Habits<'a> {
    /// How much more likely a hyphen at the end of a line is a compound's.
    odds: f32,
    /// Last parts of the words with a hyphen inside a line.
    behind: HashSet<&'a str>,
    /// See [`Wrapped::endings`].
    endings: HashMap<&'a str, u32>,
}

/// How much more likely a word is a compound for what the file does with its two
/// parts, weighed on 25,000 places of 1,700 files. At half and at double each of
/// them, at most an eighth more places come out wrong.
///
/// One of the parts is a word of its own.
const KNOWN: f32 = 8.;
/// The last part is none, but ends other words, as "ing" and "ment".
const ENDING: f32 = 0.15;
/// The first part begins other words, as "inter" and "develop".
const BEGINNING: f32 = 0.4;
/// A part stands beside a hyphen inside a line, as in "high-" and "-like".
const BESIDE: f32 = 5.;

#[derive(Default)]
pub(super) struct Wrapped {
    /// The two parts of each word that the end of a line divides, in lower
    /// case, and how often. A part of a longer word does not count.
    divided: HashMap<(String, String), u32>,
    /// Words before such a hyphen that do not go on in the line below, as at
    /// the foot of a column, and the words that begin a line.
    open: HashSet<String>,
    starts: HashSet<String>,
    /// The places of both kinds, see [`mark`].
    marks: HashSet<u64>,
    /// The page numbers of sheets, see [`sheet`], and how often each sum of them comes.
    sheets: HashMap<usize, (u32, u32)>,
    leaves: HashMap<usize, [Leaf; 2]>,
    sums: HashMap<u32, u32>,
    /// Words with hyphens inside a line, in lower case, and how often.
    compounds: BTreeMap<String, u32>,
    /// Pairs as "vor- und" inside a line, in lower case, and how often. The end of
    /// a line can stand behind the same hyphen, which divides no word there either.
    shared: HashMap<String, u32>,
    /// Hyphens inside lines, the soft ones and the others.
    inside: [u32; 2],
    /// Hyphens at the ends of lines.
    ends: u32,
    lines: u32,
    words: u32,
}

/// What tells that the page shows both parts of a word in two lines of letters of one size, one
/// below the other.
fn together(page: usize, left: &str, right: &str) -> u64 {
    mark(page, left, right, "=", "=")
}

impl Wrapped {
    /// Remember the words of a page that the end of a line divides, and the
    /// words that have a hyphen inside a line.
    pub fn read(&mut self, page: usize, spans: &[TextSpan]) {
        let known = [
            self.divided.len(),
            self.compounds.len(),
            self.starts.len(),
            self.open.len(),
            self.shared.len(),
            self.marks.len(),
        ];
        if known.iter().sum::<usize>() > MAX_WORDS {
            return;
        }
        let rows = rows(spans);
        if rows.len() > MAX_ROWS {
            return;
        }
        if let Some((a, b)) = sheet(&rows).filter(|_| !self.sheets.contains_key(&page)) {
            if let Some(pair) = leaves(&rows) {
                self.leaves.insert(page, pair);
            }
            self.sheets.insert(page, (a, b));
            *self.sums.entry(a + b).or_default() += 1;
        }
        // From the top of the page. The lower lines of one row can stand below the next one.
        let mut pieces: Vec<Piece> = rows.iter().flat_map(pieces).collect();
        pieces.sort_by(|a, b| b.y.total_cmp(&a.y));
        for p in &pieces {
            let words = words(&p.text);
            self.words += words;
            self.lines += words.min(1);
            for word in hyphened(&p.text, false).into_iter().map(|at| &p.text[at]) {
                for (_, sign) in word.match_indices(HYPHENS) {
                    self.inside[usize::from(sign != "\u{ad}")] += 1;
                }
                if word.split(HYPHENS).all(fits) {
                    *self.compounds.entry(plain(word)).or_default() += 1;
                }
            }
            for (at, _) in p.text.match_indices("- ") {
                if let Some((left, _)) = end(&p.text[..=at])
                    && let Some((right, _)) = start(&p.text[at + 2..])
                    && JOINTS.contains(&right.to_lowercase().as_str())
                {
                    *self.shared.entry(shared(left, right)).or_default() += 1;
                }
            }
            if let Some((word, _)) = start(&p.text) {
                self.starts.insert(word.to_lowercase());
            }
        }
        for (i, p) in pieces.iter().enumerate() {
            let Some((left, chain)) = end(&p.text) else {
                continue;
            };
            // The nearest line below that shares some of the width of this
            // one, from its first piece under this one: a wide space can part
            // that line too.
            let below = pieces[i + 1..]
                .iter()
                .take(AHEAD)
                .take_while(|q| q.y >= p.y - NEXT * p.size)
                .filter(|q| q.y < p.y - 0.3 * p.size && q.x0 < p.x1 && q.x1 > p.x0);
            let first = |a: &&Piece, b: &&Piece| b.y.total_cmp(&a.y).then(a.x0.total_cmp(&b.x0));
            let next = below.clone().min_by(first);
            let small =
                |text: &str| start(text).is_some_and(|(r, _)| r.starts_with(char::is_lowercase));
            let inner = |c: char| letter(c) || HYPHENS.contains(&c);
            let before = p.text.trim_end().trim_end_matches(inner).len();
            let (before, _) = beside(&p.text, before..p.text.len());
            let mut goes_on = false;
            // The word can go on in each piece of that line, when two columns
            // stand close together.
            for q in below.filter(|q| next.is_some_and(|n| q.y > n.y - 0.3 * p.size)) {
                goes_on |= small(&q.text);
                if let Some((right, _)) = start(&q.text) {
                    let pair = (left.to_lowercase(), right.to_lowercase());
                    let behind = q.text.trim_start().trim_start_matches(inner);
                    let (_, after) = beside(behind, 0..0);
                    let mark = mark(page, &pair.0, &pair.1, &before, &after);
                    self.marks.insert(mark);
                    // A note below the last line of a column has smaller letters.
                    if p.size.max(q.size) <= 1.15 * p.size.min(q.size) {
                        self.marks.insert(together(page, &pair.0, &pair.1));
                    }
                    self.divided.entry(pair).or_default();
                }
            }
            if !goes_on {
                let left = left.to_lowercase();
                self.marks.insert(mark(page, &left, "", &before, ""));
                self.open.insert(left);
            }
            let right = next.and_then(|q| start(&q.text));
            let counts =
                !chain && long(left) && right.is_none_or(|(right, more)| !more && long(right));
            self.ends += u32::from(counts);
            if let Some((right, _)) = right
                && let Some(n) = self
                    .divided
                    .get_mut(&(left.to_lowercase(), right.to_lowercase()))
            {
                *n += u32::from(counts);
            }
        }
    }

    /// Whether the end of a line divides a word at this place of a text that begins on this
    /// page or the one before. An edge of the line stands beside any word.
    fn marked(
        &self,
        page: usize,
        (left, right): &(String, String),
        text: &str,
        at: Range<usize>,
    ) -> bool {
        let (before, after) = beside(text, at);
        [page, page + 1].into_iter().any(|page| {
            [before.as_str(), ""].into_iter().any(|before| {
                let is =
                    |right, after| self.marks.contains(&mark(page, left, right, before, after));
                is(right, &after) || is(right, "") || is("", "")
            })
        })
    }

    /// The hyphens of a text that stand at the end of a line on the page.
    fn places<'a>(&self, page: usize, text: &'a str) -> Vec<Place<'a>> {
        let mut out = Vec::new();
        for found in hyphened(text, true) {
            if found.len() > MAX_CHAIN || in_address(text, found.clone()) {
                continue;
            }
            let word = &text[found.clone()];
            // Whether the word stands with its hyphens inside a line as well.
            let inside = OnceCell::new();
            let digit = |c: Option<char>| c.is_some_and(char::is_numeric);
            let digits = (
                digit(text[..found.start].chars().next_back()),
                digit(text[found.end..].chars().next()),
            );
            let short = |part: &str| part.chars().nth(2).is_none();
            for (at, hyphen) in word.match_indices(HYPHENS) {
                let (before, after) = (&word[..at], &word[at + hyphen.len()..]);
                let space = after.len() - after.trim_start().len();
                let after = after.trim_start();
                let left = before.rfind(HYPHENS).map_or(before, |i| {
                    before[i..].trim_start_matches(HYPHENS).trim_start()
                });
                let right = &after[..after.find(HYPHENS).unwrap_or(after.len())];
                let pair = (left.to_lowercase(), right.to_lowercase());
                let below = self.divided.contains_key(&pair);
                if below || self.open.contains(&pair.0) && self.starts.contains(&pair.1) {
                    let is_inside =
                        || *inside.get_or_init(|| self.compounds.contains_key(&plain(word)));
                    if space == 0
                        && hyphen != "\u{ad}"
                        && is_inside()
                        && !self.marked(page, &pair, text, found.clone())
                    {
                        continue;
                    }
                    let from = found.start + at + hyphen.len();
                    let around = (&before[..before.len() - left.len()], &after[right.len()..]);
                    out.push(Place {
                        left,
                        right,
                        around,
                        at: found.start + at..from + space,
                        space: from,
                        below,
                        number: digits.0 && around.0.is_empty() && short(left)
                            || digits.1 && around.1.is_empty() && short(right),
                        soft: hyphen == "\u{ad}",
                    });
                }
            }
        }
        out
    }

    /// How often the word stands with its hyphen inside a line, also as
    /// "web-server" for "web-servers" or the other way round.
    fn forms(&self, left: &str, right: &str) -> u32 {
        let word = format!("{left}-{right}");
        let from = (Bound::Included(word.as_str()), Bound::Unbounded);
        let longer = self.compounds.range::<str, _>(from).take(MAX_FORMS);
        let longer = longer.take_while(|(w, _)| w.starts_with(&word));
        let ends = right.char_indices().skip(3);
        let shorter = ends.map(|(i, _)| &word[..left.len() + 1 + i]);
        longer.map(|(_, n)| n).sum::<u32>()
            + shorter.filter_map(|w| self.compounds.get(w)).sum::<u32>()
    }

    /// The words of two parts among those with a hyphen inside a line.
    fn pairs(&self) -> impl Iterator<Item = (&str, &str, u32)> {
        self.compounds.iter().filter_map(|(word, n)| {
            let (left, right) = word.split_once('-')?;
            (long(left) && long(right) && !right.contains('-')).then_some((left, right, *n))
        })
    }

    fn habits(&self, alone: &Alone) -> Habits<'_> {
        let inside: u32 = self.pairs().map(|(.., n)| n).sum();
        // Line ends that a word with its hyphen or in one piece decides.
        let (mut compounds, mut divided) = (0, 0);
        for ((left, right), n) in self.divided.iter().filter(|(_, n)| **n > 0) {
            let forms = self.forms(left, right);
            let whole = alone.of(&format!("{left}{right}"));
            if forms >= whole.max(1) {
                compounds += n;
            } else if whole > 0 {
                divided += n;
            }
        }
        // Many lines end a paragraph or a row of a table and divide nothing: a
        // quarter of the compounds that the number of lines would let expect.
        let share = (self.lines as f32 / self.words.max(1) as f32).min(0.5) / 4.;
        let expected = share * inside as f32 + 0.35;
        let others = (self.ends as f32 - expected).max(0.5);
        Habits {
            odds: (expected + 2. * compounds as f32) / (others + 2. * divided as f32),
            behind: (self.compounds.keys())
                .filter_map(|word| Some(word.rsplit_once('-')?.1))
                .collect(),
            endings: self.endings(),
        }
    }

    /// The part stands before a hyphen inside a line.
    fn before(&self, left: &str) -> bool {
        let part = format!("{left}-");
        let from = (Bound::Included(part.as_str()), Bound::Unbounded);
        let next = self.compounds.range::<str, _>(from).next();
        next.is_some_and(|(word, _)| word.starts_with(&part))
    }

    /// How often each of the words that join two others ends a divided word:
    /// "ja" is a word of its own in Finnish and ends many others.
    fn endings(&self) -> HashMap<&str, u32> {
        let mut out = HashMap::new();
        for ((_, right), n) in &self.divided {
            if JOINTS.contains(&right.as_str()) {
                *out.entry(right.as_str()).or_default() += n;
            }
        }
        out
    }

    /// This word joins two others, and it stands by itself at least as often as other
    /// divided words end with it. The place in question proves neither.
    fn joins(&self, left: &str, right: &str, alone: &Alone, habits: &Habits) -> bool {
        let ends = habits.endings.get(right).copied().unwrap_or(0);
        let own = self.divided.get(&(left.into(), right.into())).copied();
        let known = alone.of(right);
        JOINTS.contains(&right)
            && known >= ends - own.unwrap_or(0).min(ends)
            && (known > 0 || self.words < SHORT_TEXT)
    }

    /// Two words that share their end, as "left- and right-hand". The word that
    /// joins them can end divided words too, as in "quan-to".
    fn pair(&self, place: &Place, alone: &Alone, habits: &Habits) -> Option<Fate> {
        let (left, right) = (place.left.to_lowercase(), place.right.to_lowercase());
        let joins = JOINTS.contains(&right.as_str()) && place.around.1.is_empty();
        if !joins || !place.small() {
            return None;
        }
        let whole = alone.of(&format!("{left}{right}"));
        let inside = self.shared.get(&shared(&left, &right)).copied();
        if inside.is_some_and(|n| n >= whole) {
            return Some(Fate::Pair);
        }
        // One letter by itself is no second half of a word: "II- o cargo".
        if !long(&right) {
            return Some(Fate::Open);
        }
        // "leftand" can be a slip where "left" stands alone more often.
        let slip = whole == 0 || alone.of(&left) >= whole;
        if slip && SURE.contains(&right.as_str()) {
            return Some(Fate::Pair);
        }
        if whole > 0 || self.forms(&left, &right) > 0 {
            return None;
        }
        let known = alone.of(&right);
        let frequent = known == 0
            || FOREIGN.contains(&right.as_str())
            || known.saturating_mul(FREQUENT) >= self.words;
        let pair = match HUNG.contains(&right.as_str()) {
            true => Fate::Open,
            false => Fate::Pair,
        };
        (frequent && self.joins(&left, &right, alone, habits)).then_some(pair)
    }

    fn fate(&self, place: &Place, alone: &Alone, habits: &Habits) -> Fate {
        let soft = place.soft && self.inside[0] < self.inside[1];
        let compound = || match self.stays(place, alone, habits) {
            true => Fate::Compound,
            false => Fate::Divided,
        };
        // No word is divided behind a number: "17th- to 19th-century".
        let joins = JOINTS.contains(&place.right.to_lowercase().as_str());
        match place.number {
            true if joins && place.around.1.is_empty() => Fate::Open,
            true => Fate::Compound,
            false if soft => Fate::Divided,
            false if self.parted(place, alone) => Fate::Pair,
            false => self.pair(place, alone, habits).unwrap_or_else(compound),
        }
    }

    /// The first part ends a column, and the text that goes on at the head of the next one begins
    /// with a frequent word of its own, as in "decompo-" and "the gases". The file has no such word
    /// in one piece or with a hyphen, and the first part is none by itself.
    fn parted(&self, place: &Place, alone: &Alone) -> bool {
        let (left, right) = (place.left.to_lowercase(), place.right.to_lowercase());
        let known = alone.of(&right);
        !place.below
            && !place.chain()
            && known > 1
            && known.saturating_mul(FREQUENT) >= self.words
            && alone.of(&left) == 0
            && alone.of(&format!("{left}{right}")) == 0
            && self.forms(&left, &right) == 0
            && !makes_compound(&left, &right)
    }

    /// The hyphen belongs to the word.
    fn stays(&self, place: &Place, alone: &Alone, habits: &Habits) -> bool {
        let (left, right) = (place.left.to_lowercase(), place.right.to_lowercase());
        let forms = self.forms(&left, &right);
        let word = format!("{left}{right}");
        let mut whole = alone.of(&word);
        // "LineTracing" is no proof that the file writes "line-tracing" in one piece.
        if !place.right.starts_with(char::is_lowercase) {
            whole += alone.names.get(&word).copied().unwrap_or(0);
        }
        let parts = alone.parts(&left, &right);
        let known = alone.of(&right);
        if place.chain() {
            // "up-to-date"
            if self.joins(&left, &right, alone, habits) {
                return true;
            }
            let inside = |word: &str| self.compounds.get(word).copied().unwrap_or(0);
            let (with, without) = (inside(&place.with("-")), inside(&place.with("")));
            let proven = without > with || with == 0 && whole > forms;
            // A chain has more hyphens of its own than a divided word.
            let likely = with + forms == 0 && parts == 0 && habits.odds < 0.2;
            return !(place.small() && (proven || likely));
        }
        if forms >= whole.max(1) {
            return true;
        }
        if !place.small() {
            let word = [place.left, place.right].concat();
            return alone.exact.get(&word).is_none_or(|n| *n == 0);
        }
        if whole > 0 {
            return false;
        }
        if !long(&left) || !long(&right) || makes_compound(&left, &right) {
            return true;
        }
        // Two equal parts of three letters can be syllables, as in "nennen".
        let twice = left == right && left.chars().nth(3).is_some();
        let mixed = capitals(place.left) && !capitals(place.right);
        // Without the line below, a word of its own can be the next in a
        // wrong order.
        if twice || mixed || !place.below && known > 0 {
            return true;
        }
        let signs = [
            (parts > 0, KNOWN),
            (known == 0 && !alone.endings.parts.contains(&right), ENDING),
            (!alone.beginnings.parts.contains(&left), BEGINNING),
            (self.before(&left), BESIDE),
            (habits.behind.contains(right.as_str()), BESIDE),
        ];
        let odds = signs.iter().filter(|(sign, _)| *sign).map(|(_, odds)| odds);
        habits.odds * odds.product::<f32>() >= 1.
    }

    /// The file writes each hyphen inside its lines as a plain one, so a soft one
    /// stands where the end of a line divides a word.
    pub fn soft_divides(&self) -> bool {
        self.inside[0] == 0 && self.inside[1] > 0
    }

    /// A booklet need not be stored in reading order. Use the actual
    /// ends of its two columns and the next printed number in the same
    /// imposition. A missing or repeated number has no successor.
    fn continuations(&self, doc: &Document) -> HashMap<usize, Option<usize>> {
        let mut starts = HashMap::new();
        let mut ends = HashMap::new();
        if self.leaves.is_empty() {
            return HashMap::new();
        }
        let mut counts = HashMap::new();
        for &(a, b) in self.sheets.values() {
            for number in [a, b] {
                *counts.entry((a + b, number)).or_insert(0usize) += 1;
            }
        }
        for (i, block) in doc.blocks.iter().enumerate() {
            let Source::Page { page } = block.source else {
                continue;
            };
            let Some(pair) = self.leaves.get(&page) else {
                continue;
            };
            let sum = pair[0].number + pair[1].number;
            if block.kind != Kind::Text || self.sums.get(&sum).is_none_or(|&n| n < 2) {
                continue;
            }
            let Some(text) = doc.content.get(block.start..block.end) else {
                continue;
            };
            let text = text.trim_matches(['*', '_']);
            for leaf in pair {
                let unique = counts.get(&(sum, leaf.number)) == Some(&1);
                if unique && leaf.top.starts_with(char::is_lowercase) && text.starts_with(&leaf.top)
                {
                    starts
                        .entry((sum, leaf.number))
                        .and_modify(|at| *at = None)
                        .or_insert(Some(i));
                }
                if leaf.foot.ends_with(HYPHENS) && text.ends_with(&leaf.foot) {
                    ends.entry(i)
                        .and_modify(|n| *n = None)
                        .or_insert(unique.then_some((sum, leaf.number + 1)));
                }
            }
        }
        ends.into_iter()
            .map(|(i, n)| (i, n.and_then(|n| starts.get(&n).copied().flatten())))
            .collect()
    }

    /// The words that the end of a text divides, as at the foot of a column or of a page. The
    /// next text in small letters can hold the second part.
    fn torn(&self, doc: &Document) -> Vec<Torn> {
        let page = |source: &Source| match source {
            Source::Page { page } => *page,
            _ => 0,
        };
        // The last page of a sheet goes on with the first one of the next sheet, if it has the next number.
        let folded = |from: &Source, to: &Source, is_last: bool| {
            let numbers = |source: &Source| {
                let two = self.sheets.get(&page(source))?;
                (self.sums.get(&(two.0 + two.1))? > &1).then_some(two)
            };
            match (numbers(from), numbers(to)) {
                (Some((_, last)), Some((first, _))) => !is_last || last + 1 != *first,
                (from, to) => from.or(to).is_some(),
            }
        };
        let marks = ['*', '_'];
        let folded_next = self.continuations(doc);
        let mut out = Vec::new();
        for (i, block) in doc.blocks.iter().enumerate() {
            let Some(text) = doc.content.get(block.start..block.end) else {
                continue;
            };
            let text = text.trim_end();
            let body = text.trim_end_matches(marks);
            let Some((left, _)) = end(body).filter(|_| block.kind == Kind::Text) else {
                continue;
            };
            let to = body.trim_end().len();
            let from = body[..to].trim_end_matches(HYPHENS).len();
            if !long(left)
                || !left.ends_with(char::is_lowercase)
                || in_address(text, from - left.len()..from)
            {
                continue;
            }
            let pair = left.to_lowercase();
            let hyphen = block.start + from..block.start + to;
            let is_open = self.open.contains(&pair);
            // The pictures of a page stand behind its text, and tell nothing about what goes on.
            let next_leaf = folded_next.get(&i);
            let after = match next_leaf {
                Some(Some(j)) => &doc.blocks[*j..=*j],
                Some(None) => continue,
                None => &doc.blocks[i + 1..],
            };
            let after = after.iter();
            let after = after.filter(|b| b.kind != Kind::Image);
            let far = if out.len() < MOST_FAR { FAR } else { BETWEEN };
            let (mut small, mut texts) = (0, 0);
            for (between, next) in after.take(1 + far).enumerate() {
                let pages = page(&next.source).saturating_sub(page(&block.source));
                if pages > 1 && between > BETWEEN {
                    break;
                }
                let Some(second) = doc.content.get(next.start..next.end) else {
                    continue;
                };
                // Only page numbers stand between the two.
                let is_last = texts == 0;
                let number = |c: char| c.is_ascii_digit() || c.is_whitespace();
                texts += usize::from(!second.chars().all(number));
                let words = second.trim_start().trim_start_matches(marks);
                if next.kind != Kind::Text || !words.starts_with(char::is_lowercase) {
                    continue;
                }
                small += 1;
                // The signs of emphasis around both parts are the same.
                let open = second.len() - second.trim_start().len()..second.len() - words.len();
                let rest = words.split(char::is_whitespace).next().unwrap_or(words);
                let single = rest.len() == words.trim_end().len();
                let rest = if single {
                    rest.trim_end_matches(marks)
                } else {
                    rest
                };
                let is_plain = rest.len() <= MAX_CHAIN && !rest.contains(SIGNS);
                let Some((right, _)) = start(words).filter(|_| is_plain) else {
                    continue;
                };
                let first = body[..from].rfind(char::is_whitespace).map(|at| {
                    let word = at + body[at..].chars().next().map_or(0, char::len_utf8);
                    let blank = body[..at].trim_end().len();
                    (blank, word)
                });
                let first = first.filter(|(blank, word)| {
                    !body[*word..from].contains(SIGNS) && !body[..*blank].ends_with(marks)
                });
                if single && first.is_none() {
                    continue;
                }
                let right = right.to_lowercase();
                let below = together(page(&block.source), &pair, &right);
                let at = next.end - words.len();
                out.push(Torn {
                    below: self.marks.contains(&below),
                    turned: (pages == 1 || next_leaf.is_some())
                        && is_open
                        && self.starts.contains(&right),
                    folded: next_leaf.is_none() && folded(&block.source, &next.source, is_last),
                    printed: next_leaf.is_some(),
                    left: pair.clone(),
                    right,
                    hyphen: hyphen.clone(),
                    rest: at..at + rest.len(),
                    first: first
                        .filter(|_| single)
                        .map(|(blank, _)| block.start + blank..hyphen.end),
                    between,
                    small: small - 1,
                    beside: next_leaf.is_none() && pages == 0,
                    alike: second[open] == text[body.len()..],
                });
            }
        }
        out
    }

    /// Give each word that the end of a text divides its second part back, which begins the next
    /// text. The proof is the word in one piece elsewhere in the file. Else the page must show both
    /// parts together, and the second one is no word by itself.
    fn mend(&self, doc: &mut Document) {
        let torn = self.torn(doc);
        if torn.is_empty() {
            return;
        }
        let mut alone = Alone::default();
        let mut claims: HashMap<usize, Claim> = HashMap::new();
        for word in &torn {
            alone.want(word.whole());
            alone.want(word.left.clone());
            alone.want(word.right.clone());
            let first = word.hyphen.start;
            let claim = claims.entry(word.rest.start).or_insert(Claim {
                first,
                beside: false,
            });
            claim.beside |= word.beside;
        }
        alone.count(&without_pictures(doc));
        let mut words = Vec::new();
        for word in &torn {
            let forms = self.forms(&word.left, &word.right);
            let rank = word.rank(&alone, forms, &claims);
            words.extend(rank.map(|rank| (rank, word, forms)));
        }
        // Of two first parts the nearer one has the second part.
        words.sort_by_key(|(rank, word, _)| (*rank, word.between));
        let (mut done, mut edits) = (HashSet::new(), Vec::new());
        for (_, word, forms) in words {
            // A note at the foot of the column can end inside a word as well. And a text of two words
            // does not give away both: the blank between them goes with one of them.
            let blank = word.first.as_ref().map_or(word.rest.end, |f| f.start);
            let own = [word.hyphen.start, word.rest.start, blank];
            if own.iter().any(|at| done.contains(at)) {
                continue;
            }
            done.extend(own);
            if !word.alike {
                continue;
            }
            let is_compound = alone.of(&word.whole()) <= forms;
            let hyphen = is_compound.then(|| &doc.content[word.hyphen.clone()]);
            let hyphen = hyphen.unwrap_or_default();
            if let Some(first) = &word.first {
                let text = doc.content[first.start..word.hyphen.start].trim_start();
                edits.push((first.clone(), String::new()));
                edits.push((word.rest.start..word.rest.start, format!("{text}{hyphen}")));
                continue;
            }
            let text = format!("{hyphen}{}", &doc.content[word.rest.clone()]);
            edits.push((word.hyphen.clone(), text));
            let blank = doc.content[word.rest.end..].chars().next();
            let blank = blank.map_or(0, char::len_utf8);
            edits.push((word.rest.start..word.rest.end + blank, String::new()));
        }
        let edits = edits.iter().map(|(at, text)| (at.clone(), text.as_str()));
        super::pdf_divided::replace(doc, edits.collect());
    }

    /// Take the hyphen out of each divided word that the document does not
    /// show to have one, and the space behind it out of the others.
    pub fn join(self, doc: &mut Document) {
        if self.ends == 0 && self.divided.is_empty() {
            return;
        }
        self.mend(doc);
        let mut places = Vec::new();
        let page = |source: &Source| match source {
            Source::Page { page } => *page,
            _ => 0,
        };
        for block in &doc.blocks {
            let Some(text) = doc.content.get(block.start..block.end) else {
                continue;
            };
            let found = self.places(page(&block.source), text).into_iter();
            places.extend(found.map(|p| (block.start, p)));
        }
        if places.is_empty() {
            return;
        }
        // Which of the parts and of the whole words stand alone in the text.
        let mut alone = Alone::default();
        let mut want = |left: &str, right: &str| {
            for word in [left.into(), right.into(), format!("{left}{right}")] {
                alone.want(word);
            }
        };
        for (left, right) in self.divided.keys() {
            want(left, right);
        }
        for (left, right, _) in self.pairs() {
            want(left, right);
        }
        for (_, p) in &places {
            want(&p.left.to_lowercase(), &p.right.to_lowercase());
        }
        for (_, p) in places.iter().filter(|(_, p)| p.small()) {
            alone.want_edges(p.left.to_lowercase(), p.right.to_lowercase());
        }
        for (_, p) in places.iter().filter(|(_, p)| !p.small()) {
            alone.exact.entry([p.left, p.right].concat()).or_default();
        }
        alone.count(&without_pictures(doc));
        let habits = self.habits(&alone);
        let mut words = HashMap::new();
        let mut edits = Vec::new();
        for (from, place) in &places {
            let fate = self.fate(place, &alone, &habits);
            if let Some((at, new)) = place.edit(fate) {
                edits.push((from + at.start..from + at.end, new));
            }
            words.insert(place.key(), fate);
        }
        super::pdf_divided::replace(doc, edits);
        // A table holds the words of its cells a second time.
        for table in &mut doc.tables {
            let page = page(&table.source);
            let cells = table.cells.iter_mut().flatten().map(|cell| &mut cell.text);
            for text in table.headers.iter_mut().chain(cells) {
                let places = self.places(page, text).into_iter();
                let edits = places.filter_map(|p| p.edit(*words.get(&p.key())?));
                for (at, new) in edits.collect::<Vec<_>>().into_iter().rev() {
                    text.replace_range(at, new);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use doctwill_core::{Builder, Format, Table, TableCell};
    use doctwill_pdf::geometry::Rect;

    fn run(x: f32, y: f32, text: &str) -> TextSpan {
        TextSpan {
            text: text.into(),
            bbox: Rect {
                x,
                y,
                width: 5. * text.chars().count() as f32,
                height: 10.,
            },
            font_size: 10.,
            ..Default::default()
        }
    }

    /// Lines of size 10, twelve points apart from 700 down, in one column at
    /// 72 or in two columns at 72 and 320.
    fn page(lines: &[&str], columns: usize) -> Vec<TextSpan> {
        let rows = lines.len().div_ceil(columns);
        let mut spans = Vec::new();
        for (i, line) in lines.iter().enumerate() {
            let x = if i < rows { 72. } else { 320. };
            let y = 700. - 12. * (i % rows) as f32;
            spans.push(run(x, y, line));
        }
        spans
    }

    fn read(lines: &[&str], columns: usize, text: &str) -> String {
        joined(&page(lines, columns), text)
    }

    fn joined(spans: &[TextSpan], text: &str) -> String {
        let mut wrapped = Wrapped::default();
        wrapped.read(1, spans);
        let path = std::path::Path::new("a.pdf");
        let mut out = Builder::new(path, Format::Pdf, &[], Default::default()).unwrap();
        for paragraph in text.split("\n\n") {
            out.block(paragraph, Kind::Text, Source::Page { page: 1 }, None)
                .unwrap();
        }
        let mut doc = out.doc;
        wrapped.join(&mut doc);
        let blocks: Vec<&str> = doc
            .blocks
            .iter()
            .map(|b| &doc.content[b.start..b.end])
            .collect();
        assert_eq!(blocks.join("\n\n"), doc.content.trim_end());
        doc.content.trim_end().to_string()
    }

    #[test]
    fn a_line_of_many_pieces_is_read_in_linear_time() {
        let took = |n: usize| {
            // Wide blanks, which are no gutters: "ab" is as wide as one em.
            let spans: Vec<_> = (0..n).map(|i| run(16. * i as f32, 700., "ab")).collect();
            let rows = rows(&spans);
            let start = std::time::Instant::now();
            let pieces = pieces(&rows[0]);
            let took = start.elapsed().as_secs_f64();
            assert_eq!(pieces.len(), n);
            assert!((pieces.iter()).all(|p| p.x0 == 0. && p.x1 == 16. * (n - 1) as f32 + 10.));
            took
        };
        // Other work can share the machine and make a try slower, but none quicker.
        let (mut small, mut large) = (f64::MAX, f64::MAX);
        for _ in 0..20 {
            (small, large) = (small.min(took(4_000)), large.min(took(40_000)));
            if large < 40. * small.max(0.001) {
                return;
            }
        }
        panic!("{small} {large}");
    }

    #[test]
    fn a_word_divided_at_the_end_of_a_line_is_joined() {
        let lines = ["At the same time, decompo-", "sition gases rise."];
        let text = "At the same time, decompo-sition gases rise.";
        assert_eq!(
            read(&lines, 1, text),
            "At the same time, decomposition gases rise."
        );
        // Also when a space was put between the parts.
        let text = "At the same time, decompo- sition gases rise.";
        assert_eq!(
            read(&lines, 1, text),
            "At the same time, decomposition gases rise."
        );
    }

    #[test]
    fn a_space_that_does_not_break_comes_before_the_word() {
        let lines = ["Le\u{a0}décompo-", "sition des gaz."];
        let text = "Le\u{a0}décompo- sition des gaz.";
        assert_eq!(read(&lines, 1, text), "Le\u{a0}décomposition des gaz.");
        let lines = ["Voir\u{3000}http://example.org/décompo-", "sition ici."];
        let text = "Voir\u{3000}http://example.org/décompo-sition ici.";
        assert_eq!(read(&lines, 1, text), text);
    }

    #[test]
    fn the_word_goes_on_at_the_start_of_the_next_line() {
        // A wide space parts the next line in two pieces, and both stand
        // under the divided word.
        let spans = [
            run(72., 700., "In the long course of the decompo-"),
            run(72., 688., "sition"),
            run(130., 688., "and growth of the parts"),
        ];
        let text = "In the long course of the decompo- sition and growth of the parts";
        assert_eq!(
            joined(&spans, text),
            "In the long course of the decomposition and growth of the parts"
        );
    }

    #[test]
    fn the_hyphen_of_a_compound_stays() {
        // The document writes the word with its hyphen inside a line.
        let lines = [
            "Each long-term plan holds a long-",
            "term goal and the means.",
        ];
        let text = "Each long-term plan holds a long-term goal and the means.";
        assert_eq!(read(&lines, 1, text), text);
        // Both parts are words of their own.
        let lines = ["The term is long and the plan is long-", "term in all."];
        let text = "The term is long and the plan is long-term in all.";
        assert_eq!(read(&lines, 1, text), text);
        // A capital letter after the hyphen begins a name.
        let lines = ["The house of Saxe-", "Coburg stood."];
        let text = "The house of Saxe-Coburg stood.";
        assert_eq!(read(&lines, 1, text), text);
        // Another form of the word has its hyphen inside a line, which
        // outweighs the word in one piece.
        let lines = [
            "A web-server counts. These webservers and web-",
            "servers are new.",
        ];
        let text = "A web-server counts. These webservers and web-servers are new.";
        assert_eq!(read(&lines, 1, text), text);
        // Some parts nearly always make a compound.
        for (left, right) in [("non", "negotiable"), ("home", "based")] {
            let lines = [format!("A plan of the {left}-"), format!("{right} kind.")];
            let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
            let text = format!("A plan of the {left}-{right} kind.");
            assert_eq!(read(&lines, 1, &text), text);
        }
        // A letter or two beside a digit belong to a number.
        let lines = ["A form (38b-", "c000819-d) of the bc kind."];
        let text = "A form (38b-c000819-d) of the bc kind.";
        assert_eq!(read(&lines, 1, text), text);
        // No space stands behind a hyphen that stays.
        let lines = ["Each long-term plan holds a long-", "term goal."];
        assert_eq!(
            read(&lines, 1, "Each long-term plan holds a long- term goal."),
            "Each long-term plan holds a long-term goal."
        );
        // Two words share their end, also where a slip glues the first ones,
        // or where the file has no other "and".
        for before in ["The leftand side, the left side and both", "Both"] {
            let lines = [format!("{before} left-"), "and right-hand sides.".into()];
            let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
            let text = format!("{before} left- and right-hand sides.");
            assert_eq!(read(&lines, 1, &text), text);
        }
        let lines = [
            "Both left-",
            "and right-hand sides, the upper and the lower and",
        ];
        let text = "Both left- and right-hand sides, the upper and the lower and";
        assert_eq!(read(&lines, 1, text), text);
    }

    #[test]
    fn a_word_that_joins_others_stands_by_itself_too() {
        let long = "egy szó ".repeat(60);
        let joined = |word: &str| {
            let first = format!("Itt nagyszerű, {word} nagyszerű-");
            let more = ["en szól, ked-", "vesen, szé-", "pen, hamaro-", "san."];
            let lines = [&[long.trim(), &first], &more[..]].concat();
            let text = read(&lines, 1, &lines.join(" ").replace("- ", "-"));
            text.rsplit_once("Itt nagyszerű, ").unwrap().1.to_string()
        };
        let rest = "szól, kedvesen, szépen, hamarosan.";
        assert_eq!(joined("és"), format!("és nagyszerűen {rest}"));
        assert_eq!(joined("en"), format!("en nagyszerű-en {rest}"));
    }

    #[test]
    fn a_soft_hyphen_divides_beside_plain_ones() {
        let lines = ["A web-site for the over and all, over\u{ad}", "all."];
        let text = "A web-site for the over and all, over\u{ad} all.";
        let whole = "A web-site for the over and all, overall.";
        assert_eq!(read(&lines, 1, text), whole);
        // Here each hyphen is a soft one, and this one may belong to the word.
        let lines = lines.map(|line| line.replace('-', "\u{ad}"));
        let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
        let text = text.replace('-', "\u{ad}");
        let closed = text.replace("\u{ad} all", "\u{ad}all");
        assert_eq!(read(&lines, 1, &text), closed);
    }

    #[test]
    fn a_word_that_a_set_has_is_always_likely() {
        let mut likely = Likely::default();
        assert!(!likely.has("water"));
        let words = ["water", "a", "groß", "überein", "internationalization"];
        for word in words {
            likely.add(word);
        }
        for word in words.into_iter().chain(["Water", "WATER", "A"]) {
            assert!(likely.has(word), "{word}");
        }
        for word in ["", "later", "waters", "wate", "b"] {
            assert!(!likely.has(word), "{word}");
        }
    }

    #[test]
    fn the_word_in_one_piece_decides() {
        // "over" and "all" stand alone, but so does "overall".
        let lines = [
            "The overall cost is over the plan, all told, and over-",
            "all it is high.",
        ];
        let text = "The overall cost is over the plan, all told, and over-all it is high.";
        assert_eq!(
            read(&lines, 1, text),
            "The overall cost is over the plan, all told, and overall it is high."
        );
    }

    #[test]
    fn only_a_hyphen_at_the_end_of_a_line() {
        // The same letters with a hyphen inside a line are a word of their own.
        let lines = ["A well-known decompo-sition stays here", "and ends."];
        let text = "A well-known decompo-sition stays here and ends.";
        assert_eq!(read(&lines, 1, text), text);
        // A line in the other column is not the next line.
        let lines = [
            "The left column ends with decompo-",
            "sition of the parts, not of the hydrogen.",
            "hydrogen in the right column.",
            "More of the right column.",
        ];
        let text = "The left column ends with decompo-hydrogen in the right column.";
        assert_eq!(read(&lines, 2, text), text);
        // A web address keeps its hyphens.
        let lines = ["See http://example.org/decompo-", "sition for more."];
        let text = "See http://example.org/decompo-sition for more.";
        assert_eq!(read(&lines, 1, text), text);
        // The tag of a cell, the text of a link and "and/or" are no addresses.
        let lines = ["All of the decompo-", "sition for more."];
        for (before, after) in [
            ("<td>", "</td>"),
            ("[", "](https://a.org/b-c)"),
            ("rise/", "."),
        ] {
            let text = |word: &str| format!("All of the {before}{word}{after} for more.");
            assert_eq!(
                read(&lines, 1, &text("decompo-sition")),
                text("decomposition")
            );
        }
        for (before, after) in [("a.org/", ""), ("[b](https://a.org/", ")"), ("me@", ".org")] {
            let text = format!("All of the {before}decompo-sition{after} for more.");
            assert_eq!(read(&lines, 1, &text), text);
        }
        // Nothing for one letter, or for the parts of a longer compound.
        let lines = ["Write an e-", "mail on the meta-analy-", "sis today."];
        let text = "Write an e-mail on the meta-analy-sis today.";
        assert_eq!(read(&lines, 1, text), text);
    }

    #[test]
    fn a_place_inside_a_line_keeps_the_hyphen_that_the_end_of_another_one_loses() {
        let known = "One schoolwide plan and two schoolwide";
        let lines = [
            known,
            "aims, three schoolwide rules and the",
            "school-wide week, so that every school-",
            "wide survey counts.",
        ];
        let text = lines.join(" ").replace("- ", "-");
        assert_eq!(
            read(&lines, 1, &text),
            text.replace("every school-wide", "every schoolwide")
        );
        // The word goes on at the top of the next column, and nothing stands behind it there.
        let lines = [known, lines[1], lines[2], "wide", "2", "3"];
        let text = format!("{} wide\n\n2 3", lines[..3].join(" ")).replace("- ", "-");
        assert_eq!(
            read(&lines, 2, &text),
            text.replace("every school-wide", "every schoolwide")
        );
    }

    #[test]
    fn lines_beside_a_title_in_the_next_column_are_lines() {
        // The title has more letters than each of them, and they stand in one row with it.
        let mut title = run(320., 676., "The slow decay of solids in water and in air");
        (title.font_size, title.bbox.height) = (34., 34.);
        let lines = [
            "One vessel and its decompo-",
            "sition gases and the propor-",
            "tion of each",
        ];
        let mut spans = page(&lines, 1);
        spans.push(title);
        let text = "One vessel and its decompo-sition gases and the propor-tion of each";
        assert_eq!(
            joined(&spans, text),
            "One vessel and its decomposition gases and the proportion of each"
        );
    }

    #[test]
    fn a_row_of_many_parts_is_no_word() {
        // The whole word is looked at for each of its hyphens.
        let known = "A decomposition and a decompo-";
        for (parts, word) in [(2, "decomposition"), (100, "decompo-sition")] {
            let rest = "sition".to_string() + &"-ab".repeat(parts);
            let text = format!("{known}{rest}");
            let right = text.replace("decompo-sition", word);
            assert_eq!(read(&[known, &rest], 1, &text), right);
        }
        // An address has an end too.
        let text = format!("www.{}decompo-sition", "a,".repeat(MAX_ADDRESS));
        let out = read(&["decompo-", "sition"], 1, &text);
        assert!(out.ends_with("a,decomposition"), "{out}");
    }

    #[test]
    fn a_word_goes_on_at_the_top_of_the_next_column() {
        let lines = [
            "The left column ends with decompo-",
            "1 A note at the foot of the page",
            "sition of the parts at the top.",
            "More of the right column.",
        ];
        let text = "The left column ends with decompo-sition of the parts at the top.";
        assert_eq!(
            read(&lines, 2, text),
            "The left column ends with decomposition of the parts at the top."
        );
        // A word of its own can come next in a wrong order.
        let text = "The left column ends with decompo-more of the right column, and more.";
        assert_eq!(read(&lines, 2, text), text);
    }

    /// Lines that divide these words, and the text in which they stand.
    fn divided(words: &[&str]) -> (Vec<String>, String) {
        let ends = words.iter().map(|w| w.split_once('-').unwrap());
        let lines = ends.flat_map(|(l, r)| [format!("then {l}-"), format!("{r} again")]);
        let text = words
            .iter()
            .map(|w| format!("then {w} again"))
            .collect::<Vec<_>>();
        (lines.collect(), text.join(" "))
    }

    #[test]
    fn a_file_that_divides_many_words_divides_this_one_too() {
        // "in" and "form" stand alone, and nothing else speaks for "inform".
        let (mut lines, text) = divided(&["in-form"]);
        lines.push("in a form".into());
        let text = format!("{text} in a form");
        let read = |lines: &[String], text: &str| {
            let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
            self::read(&lines, 1, text)
        };
        assert_eq!(read(&lines, &text), text);
        let many = [
            "tem-perature",
            "hydro-gen",
            "nitro-gen",
            "pres-sure",
            "mole-cule",
            "satu-rated",
            "conden-sation",
            "evapo-rate",
            "labora-tory",
            "thermo-meter",
            "ves-sel",
            "equi-librium",
        ];
        let (more, words) = divided(&many);
        lines.extend(more);
        let out = read(&lines, &format!("{text} {words}"));
        assert!(out.contains("then inform again"), "{out}");
        assert!(out.contains("then equilibrium again"), "{out}");
        // Compounds inside the lines make a compound at the end of one likely.
        let compounds = [
            "long-term",
            "short-range",
            "deep-sea",
            "well-known",
            "hard-wired",
        ];
        for word in compounds.iter().cycle().take(12) {
            lines.push((*word).into());
        }
        let text = format!(
            "{text} {words} {} long term short range deep sea",
            compounds.join(" ")
        );
        let out = read(&lines, &text);
        assert!(out.contains("then in-form again"), "{out}");
        assert!(out.contains("then equilibrium again"), "{out}");
    }

    #[test]
    fn the_file_shows_elsewhere_what_the_parts_are() {
        let read = |words: &[&str], more: &str| {
            let (mut lines, text) = divided(words);
            lines.push(more.into());
            let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
            self::read(&lines, 1, &format!("{text} {more}"))
        };
        let kept = |words: &[&str], more: &str| read(words, more).contains(words[0]);
        // The last part is no word of the text, and ends others.
        assert!(kept(&["sing-ing"], "They sing"));
        assert!(!kept(&["sing-ing"], "They sing, being there"));
        // The first part begins others. One letter more is another form of it.
        let words = ["out-come", "tem-perature", "hydro-gen"];
        assert!(kept(&words, "Get out, he outs him"));
        assert!(!kept(&words, "Get out, he stood outside"));
        // A part stands beside a hyphen inside a line too.
        let many = ["tem-perature", "hydro-gen", "nitro-gen", "pres-sure"];
        let with = |word| [&[word], &many[..]].concat();
        assert!(!kept(&with("high-resolution"), "How high is it"));
        assert!(kept(&with("high-resolution"), "How high is a high-rise"));
        assert!(!kept(&with("fuss-free"), "You are free"));
        assert!(kept(&with("fuss-free"), "You are free of duty-free"));
        // Capitals before small letters, and a word said twice.
        assert!(kept(&with("PIN-codes"), "Nothing"));
        assert!(kept(&with("masak-masak"), "Nothing"));
        assert!(!kept(&with("nen-nen"), "Nothing"));
    }

    #[test]
    fn a_part_of_a_longer_word_is_divided() {
        let lines = ["A meta-analysis and the meta-analy-", "sis of both."];
        let text = "A meta-analysis and the meta-analy-sis of both.";
        assert_eq!(
            read(&lines, 1, text),
            "A meta-analysis and the meta-analysis of both."
        );
        let lines = ["An analysis and the meta-analy-", "sis of both."];
        let text = "An analysis and the meta-analy-sis of both.";
        assert_eq!(
            read(&lines, 1, text),
            "An analysis and the meta-analysis of both."
        );
        // Its own hyphens stay.
        let lines = ["The state-of-", "the-art part, a state-of-the-art part."];
        let text = "The state-of-the-art part, a state-of-the-art part.";
        assert_eq!(read(&lines, 1, text), text);
        let lines = ["The state-of-", "the-art part."];
        let text = "The state-of-the-art part.";
        assert_eq!(read(&lines, 1, text), text);
    }

    #[test]
    fn capitals_and_single_letters_need_the_word_in_one_piece() {
        for (one, piece) in [
            ("Mac-Donald", "MacDonald"),
            ("a-gain", "again"),
            ("e-mail", "email"),
        ] {
            let (left, right) = one.split_once('-').unwrap();
            let lines = [format!("then {left}-"), format!("{right} and {piece}")];
            let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
            let text = format!("then {one} and {piece}");
            assert_eq!(read(&lines, 1, &text), format!("then {piece} and {piece}"));
            let text = format!("then {one} and more");
            assert_eq!(read(&lines, 1, &text), text);
        }
        // A title in capitals is divided as any other text.
        let lines = ["ON THE DECOMPO-", "SITION OF GASES"];
        let text = "ON THE DECOMPO-SITION OF GASES";
        assert_eq!(read(&lines, 1, text), "ON THE DECOMPOSITION OF GASES");
    }

    #[test]
    fn columns_side_by_side_divide_their_own_words() {
        let lines = [
            "In the left column a decompo-",
            "sition happens at the end.",
            "In the right column a propor-",
            "tion follows the line.",
        ];
        let text = "In the left column a decompo-sition happens at the end.\n\nIn the right column a propor-tion follows the line.";
        assert_eq!(
            read(&lines, 2, text),
            "In the left column a decomposition happens at the end.\n\nIn the right column a proportion follows the line."
        );
    }

    #[test]
    fn columns_a_little_more_than_a_space_apart() {
        // Two columns twelve points apart, in lines of size 10.
        let left = [
            "In the left column a decompo-",
            "sition happens at the end.",
        ];
        let right = ["In the right column a propor-", "tion follows the line."];
        let mut spans = Vec::new();
        for (i, (l, r)) in left.iter().zip(right).enumerate() {
            let y = 700. - 12. * i as f32;
            spans.push(run(72., y, l));
            spans.push(run(72. + 5. * 29. + 12., y, r));
        }
        let text = "In the left column a decompo-sition happens at the end.\n\nIn the right column a propor-tion follows the line.";
        assert_eq!(
            joined(&spans, text),
            "In the left column a decomposition happens at the end.\n\nIn the right column a proportion follows the line."
        );
    }

    #[test]
    fn the_words_of_a_table_are_joined_in_its_cells_too() {
        let mut wrapped = Wrapped::default();
        wrapped.read(1, &page(&["A decompo-", "sition of"], 1));
        let path = std::path::Path::new("a.pdf");
        let mut out = Builder::new(path, Format::Pdf, &[], Default::default()).unwrap();
        out.block(
            "| decompo-sition |",
            Kind::Table,
            Source::Page { page: 1 },
            None,
        )
        .unwrap();
        out.block(
            "<tr><td>decompo-sition</td><td>x</td></tr>",
            Kind::Table,
            Source::Page { page: 1 },
            None,
        )
        .unwrap();
        out.block(
            "A decompo-sition of",
            Kind::Text,
            Source::Page { page: 1 },
            None,
        )
        .unwrap();
        let mut doc = out.doc;
        let mut cells = vec![TableCell::single(1, 1, "a decompo-sition")];
        cells.push(TableCell::single(1, 2, "a propor-tion"));
        doc.tables.push(Table {
            source: Source::Page { page: 1 },
            start_block: 0,
            end_block: 1,
            rows: 1,
            columns: 2,
            headers: vec!["decompo-sition".into()],
            header_rows: vec![1],
            header_table: None,
            merges: Vec::new(),
            range: None,
            cells: Some(cells),
            parent_cell: None,
        });
        wrapped.join(&mut doc);
        assert!(doc.content.contains("| decomposition |"));
        assert!(doc.content.contains("<td>decomposition</td>"));
        assert!(doc.content.contains("A decomposition of"));
        assert_eq!(doc.tables[0].headers, ["decomposition"]);
        let cells: Vec<_> = doc.tables[0].cells.iter().flatten().collect();
        assert_eq!(cells[0].text, "a decomposition");
        // No line of the page ends with this one.
        assert_eq!(cells[1].text, "a propor-tion");
        let last = doc.blocks.last().unwrap();
        assert_eq!(&doc.content[last.start..last.end], "A decomposition of");
    }

    #[test]
    fn odd_runs_do_no_harm() {
        let mut wrapped = Wrapped::default();
        let mut spans = page(&["-", "- -", "ab-", "", "x"], 1);
        spans.push(TextSpan {
            text: "nan-".into(),
            bbox: Rect {
                x: f32::NAN,
                y: f32::INFINITY,
                width: 0.,
                height: 0.,
            },
            font_size: 0.,
            ..Default::default()
        });
        wrapped.read(1, &spans);
        wrapped.read(2, &[]);
        let path = std::path::Path::new("a.pdf");
        let mut doc = Builder::new(path, Format::Pdf, &[], Default::default())
            .unwrap()
            .doc;
        wrapped.join(&mut doc);
        assert!(doc.content.is_empty());
    }
}
