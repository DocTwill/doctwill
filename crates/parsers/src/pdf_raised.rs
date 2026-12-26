//! Raised and lowered runs in the finished text of a PDF: `10<sup>3</sup>`.
//!
//! The library knows which runs of a page stand above or below the line of the
//! word beside them (see `doctwill_pdf::extractors::raised`), but each reader
//! of a page writes them as plain letters on that line, and several readers
//! compare their texts before one is taken. So the marks come last. Each run is
//! found again by the letters around it on its line. It is marked if the page
//! shows these letters with this run raised, and never otherwise, and if
//! nothing but the run stands there in the text. All other runs stay as they
//! are: a wrong mark is worse than none.
//!
//! The upper number of a fraction behind a whole one is found in the same way.
//! It takes no mark, but a space before it: 33 1/3 is no 331/3.
use crate::pdf_stars::Stars;
use doctwill_core::{Block, Document, Kind, Source, scripts};
use doctwill_pdf::PdfDocument;
use doctwill_pdf::elements::{PathContent, PathOperation};
use doctwill_pdf::extractors::raised::{Script, Scripts, accent, letters, plain, unseen};
use doctwill_pdf::geometry::Rect;
use doctwill_pdf::layout::TextSpan;
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;
use unicode_normalization::char::is_combining_mark;

/// Letters and digits before and after a run that are looked for. The end of a
/// line can leave one side out.
const AROUND: [(usize, usize); 6] = [(14, 14), (14, 0), (0, 14), (7, 7), (7, 0), (0, 7)];
/// The same if the page has those letters twice: "(1) Regulation" in a list and
/// "(¹) Regulation" in a note.
const WIDE: (usize, usize) = (60, 60);
/// Fewer letters tell a place only if they are all of a cell or a line, or if
/// the text has them as often as the page.
const TELLING: usize = 5;
/// Fewer still tell nothing.
const LEAST: usize = 2;
/// Bytes to search for the runs of one page, and what each place counts that is
/// looked at in the text and on the page.
const MAX_WORK: usize = 1 << 26;
const PLACE: usize = 1 << 12;
const TWIN: usize = 1 << 9;
/// Bytes on each side in which the edge of a paragraph is looked for, to count
/// the stars of its Markdown.
const MAX_LINE: usize = 4096;
/// Bytes between two letters in which a sign is looked for, and how many cells
/// or paragraphs with stars they can have.
const MAX_GAP: usize = 512;
const MAX_UNITS: usize = 4;
/// A larger ring in points is no frame of a number. How often a run is held against a ring on one page.
const FRAME: f32 = 100.0;
const MAX_FRAMES: usize = 1 << 22;

/// The raised and lowered runs of the pages of a file.
#[derive(Default)]
pub struct Raised(Vec<(usize, Arc<Scripts>)>);

/// Letters of the pages, and where each byte of them stands in the content.
pub(crate) struct Letters {
    pub text: String,
    pub places: Vec<usize>,
}

/// A run of the content to put between marks, and the space before it that goes:
/// on the page it touches its word.
struct Mark {
    space: Range<usize>,
    text: Range<usize>,
    raised: bool,
    /// It gets a space before it and no marks.
    mixed: bool,
    /// A number of the text layer of a scan, which can be read as two words: 1 and 57.
    scan: bool,
    /// Marks of emphasis that are open before the text and end in it, and that
    /// begin in it and are open behind it.
    cut: (usize, usize),
}

pub(crate) fn end_of(content: &str, at: usize) -> usize {
    at + content[at..].chars().next().map_or(0, char::len_utf8)
}

/// What Markdown adds around words, and what has no ink.
pub(crate) fn filler(c: char) -> bool {
    matches!(c, '*' | '_' | '\\') || unseen(c)
}

/// Whether one of the tags that a table is written with begins here. A `<` before
/// anything else is text, as in `p < 0.05` and `<High school`.
fn tag(rest: &str) -> bool {
    let name = rest.trim_start_matches(['<', '/']);
    let known = ["table", "tr", "td", "th", "br", "sup", "sub"];
    known.iter().any(|tag| {
        let rest = name.strip_prefix(tag);
        rest.is_some_and(|rest| rest.starts_with(['>', ' ', '/']))
    })
}

/// Signs that are drawn in several forms, in one of them.
pub(crate) fn same(c: char) -> char {
    match c {
        '\u{2010}'..='\u{2015}' | '\u{2212}' | '⁻' | '₋' | '\u{ad}' => '-',
        '⁺' | '₊' => '+',
        '∗' | '\u{204e}' => '*',
        '⁄' | '∕' => '/',
        '⁽' | '₍' => '(',
        '⁾' | '₎' => ')',
        '’' | '′' => '\'',
        _ => plain(c),
    }
}

/// A sign that has its height in its own form.
fn high(c: char) -> bool {
    plain(c) != c || "⁻₋⁺₊⁽₍⁾₎".contains(c)
}

impl Letters {
    pub fn of(content: &str, blocks: &[&Block]) -> Self {
        let mut found = Self {
            text: String::new(),
            places: Vec::new(),
        };
        for block in blocks {
            let table = matches!(block.kind, Kind::Table | Kind::TableHeader | Kind::TableRow);
            // The edges of a block, one line end each.
            found.text.push('\n');
            found.places.push(block.start);
            found.add(content, block.start..block.end, table);
            found.text.push('\n');
            found.places.push(block.end);
        }
        found
    }

    fn add(&mut self, content: &str, range: Range<usize>, table: bool) {
        let Some(text) = content.get(range.clone()).filter(|t| !t.contains("```")) else {
            return;
        };
        let mut hidden = 0;
        // Whether a link or a tag can end in the rest of the text.
        let mut ends = [true; 2];
        for (at, c) in text.char_indices() {
            if at < hidden {
                continue;
            }
            // The address of a link, a tag of a table and a character
            // reference are not on the page.
            let rest = &text[at..];
            let sign = ["&lt;", "&gt;", "&amp;"]
                .into_iter()
                .filter(|_| table && c == '&')
                .find(|sign| rest.starts_with(sign));
            let (kind, end) = match c {
                ']' if rest.starts_with("](") => (0, &[')', '\n'][..]),
                '<' if table && tag(rest) => (1, &['>'][..]),
                _ => (2, &[][..]),
            };
            let skip = match sign {
                Some(sign) => Some(sign.len()),
                None if kind < 2 && ends[kind] => {
                    let end = rest.find(end).map(|end| end + 1);
                    ends[kind] = end.is_some();
                    end
                }
                None => None,
            };
            if let Some(skip) = skip {
                hidden = at + skip;
                continue;
            }
            for letter in letters(&rest[..c.len_utf8()]) {
                self.text.push(letter);
                self.places.resize(self.text.len(), range.start + at);
            }
        }
    }

    /// What stands before this letter, up to the letter before it or the edge of
    /// the block. The letter can also be the edge behind the last one.
    fn gap(&self, content: &str, at: usize) -> Range<usize> {
        let place = |at: usize| self.places.get(at).copied().unwrap_or(content.len());
        let start = match at
            .checked_sub(1)
            .map(|last| (self.text.as_bytes()[last], place(last)))
        {
            Some((b'\n', edge)) => edge,
            Some((_, last)) => end_of(content, last),
            None => place(at),
        };
        start..place(at)
    }

    /// Whether a letter stands here, and not the edge of a block.
    fn letter(&self, at: Option<usize>) -> bool {
        at.and_then(|at| self.text.as_bytes().get(at))
            .is_some_and(|byte| *byte != b'\n')
    }
}

/// In a diagram each isolated variable can look like a short heading. A
/// sequence of variables at one level belongs together. Require a raised or
/// lowered index immediately after a single base letter on the printed page,
/// so even a series of two-letter titles in ordinary type stays separate.
pub(super) fn notation(page: &Scripts, text: &str) -> Option<String> {
    text.lines().filter(|line| line.starts_with('#')).nth(2)?;
    let variable = |run: &Script| {
        if run.mixed || run.before || run.at.is_empty() {
            return None;
        }
        let left = page.text.get(run.part.start..run.at.start)?;
        let base = left.chars().next_back().filter(|c| c.is_alphabetic())?;
        page.text.get(run.at.start - base.len_utf8()..run.at.end)
    };
    let variables: HashSet<_> = page.runs.iter().filter_map(variable).collect();
    let notation = |line: &str| {
        let rest = line.trim_start_matches('#');
        let n = line.len() - rest.len();
        let title = rest.strip_prefix(' ')?;
        if !(1..=6).contains(&n) || title.len() > 80 || title.trim().contains('\n') {
            return None;
        }
        let key = letters(title).collect::<String>();
        let base = key.trim_end_matches(char::is_numeric);
        let indexed = variables.contains(key.as_str()) || variables.contains(base);
        let short = (1..=8).contains(&key.chars().count());
        let capitals = short && key.chars().all(char::is_uppercase);
        (indexed || capitals).then_some((n, indexed, capitals))
    };
    let rows: Vec<_> = text
        .split("\n\n")
        .map(|s| (notation(s).unwrap_or_default(), s))
        .collect();
    let mut joined = Vec::new();
    let mut changed = false;
    for group in rows.chunk_by(|((a, ..), _), ((b, ..), _)| a == b) {
        let ((n, ..), _) = group[0];
        // All-capital symbols can include an unindexed unit or abbreviation.
        // Letter case without two measured indices is insufficient.
        let unmarked = group.iter().filter(|((_, index, _), _)| !*index).count();
        let capitals = || group.iter().all(|((_, _, upper), _)| *upper);
        if n > 0 && group.len() >= 3 && (unmarked == 0 || unmarked == 1 && capitals()) {
            let mut line = group[0].1.to_owned();
            for (_, next) in &group[1..] {
                line.push(' ');
                line.push_str(&next[n + 1..]);
            }
            joined.push(Cow::Owned(line));
            changed = true;
        } else {
            joined.extend(group.iter().map(|(_, line)| Cow::Borrowed(*line)));
        }
    }
    changed.then(|| joined.join("\n\n"))
}

/// Leave out the numbers that stand before a text in a circle or a round box of their own: those of steps
/// and of parts are no notes. A scale beside a chart axis can also supply its own numbers.
pub(super) fn leave_framed(
    pdf: &PdfDocument,
    page: usize,
    spans: &[TextSpan],
    runs: &mut Arc<Scripts>,
) {
    let tick = |run: &Script| {
        run.raised
            && !run.mixed
            && !run.shown.is_empty()
            && run.shown.bytes().all(|b| b.is_ascii_digit())
    };
    if runs.scan || !runs.runs.iter().any(|run| run.before || tick(run)) {
        return;
    }
    let framed = pdf.with_paths(page, |paths| {
        let mut left = MAX_FRAMES;
        let round = |path: &&PathContent| path.operations.iter().any(curved);
        let small = |path: &&PathContent| path.bbox.width < FRAME && path.bbox.height < FRAME;
        let rings: Vec<Rect> = (paths.iter().filter(small).filter(round))
            .map(|path| path.bbox)
            .collect();
        let axes: Vec<_> = paths
            .iter()
            .map(|p| p.bbox)
            .filter(|r| r.width <= 1. && r.height > 0.)
            .collect();
        let mut framed = |run: &Script| {
            left = left.saturating_sub(rings.len());
            if left == 0 {
                return false;
            }
            if run.before && rings.iter().any(|ring| encloses(ring, &run.bbox)) {
                return true;
            }
            if axes.is_empty() || !tick(run) {
                return false;
            }
            left = left.saturating_sub(axes.len() + spans.len());
            left > 0 && on_axis(run, &axes, spans)
        };
        runs.runs.iter().map(&mut framed).collect::<Vec<_>>()
    });
    if let Some(framed) = framed.filter(|framed| framed.contains(&true)) {
        let mut framed = framed.into_iter();
        Arc::make_mut(runs)
            .runs
            .retain(|_| framed.next() == Some(false));
    }
}

/// A number beside a vertical axis can appear raised with respect to a
/// neighboring legend. Two more aligned scale values confirm the axis.
fn on_axis(run: &Script, axes: &[Rect], spans: &[TextSpan]) -> bool {
    let (area, em) = (run.bbox, run.bbox.height);
    let close = |axis: &&Rect| {
        let gap = (axis.x - area.right()).max(area.x - axis.right());
        axis.height >= 5. * em
            && (0.0..2. * em).contains(&gap)
            && (axis.y..=axis.y + axis.height).contains(&area.y)
    };
    let Some(axis) = axes.iter().find(close) else {
        return false;
    };
    let Ok(number) = run.shown.parse::<u32>() else {
        return false;
    };
    let tick = |s: &TextSpan| {
        let text = s.text.trim();
        let r = s.bbox;
        let dx = (r.right() - area.right()).abs().min((r.x - area.x).abs());
        let aligned = dx < 0.3 * em
            && (s.font_size - em).abs() < 0.1 * em
            && (axis.y..=axis.y + axis.height).contains(&r.y)
            && (r.y - area.y).abs() > em
            && !s.is_invisible
            && s.rotation_degrees == 0.
            && s.text_rise.abs() < 0.1
            && !text.is_empty()
            && text.bytes().all(|c| c.is_ascii_digit());
        if !aligned {
            return None;
        }
        let value = text.parse::<u32>().ok()?;
        (value != number).then_some((r.y, f64::from(value) - f64::from(number)))
    };
    let mut others = spans.iter().filter_map(tick);
    let Some((y, change)) = others.next() else {
        return false;
    };
    let unit = f64::from(y - area.y) / change;
    others.any(|(other, step)| {
        (other - y).abs() > em
            && (f64::from(other - area.y) - unit * step).abs() < f64::from(0.4 * em)
    })
}

fn curved(operation: &PathOperation) -> bool {
    matches!(operation, PathOperation::CurveTo(..))
}

/// Whether a drawn ring lies close around a run: `y` is its base line, and its height that of its type.
fn encloses(ring: &Rect, run: &Rect) -> bool {
    let size = run.height;
    let (right, top) = (ring.x + ring.width, ring.y + ring.height);
    let middle = (ring.x + ring.width * 0.5) - (run.x + run.width * 0.5);
    ring.x < run.x
        && right > run.x + run.width
        && ring.y < run.y
        && top > run.y + size * 0.7
        && ring.width < run.width + size * 2.2
        && ring.height < size * 2.6
        && middle.abs() < size * 0.5
}

impl Raised {
    pub fn read(&mut self, page: usize, runs: Option<Arc<Scripts>>) {
        self.0.extend(runs.map(|runs| (page, runs)));
    }

    /// Put the marks into the text, up to `limit` bytes in all. Whether it has
    /// any.
    pub fn mark(mut self, doc: &mut Document, limit: usize) -> bool {
        if self.0.is_empty() {
            return false;
        }
        count_up(&mut self.0);
        let mut blocks: BTreeMap<usize, Vec<&Block>> = BTreeMap::new();
        for block in &doc.blocks {
            let shown = !matches!(block.kind, Kind::Image | Kind::Ocr | Kind::Code);
            if let Source::Page { page } = block.source
                && shown
                && block.reading.is_none()
            {
                blocks.entry(page).or_default().push(block);
            }
        }
        let mut marks = BTreeMap::new();
        for (page, runs) in &self.0 {
            if let Some(blocks) = blocks.get(page) {
                let found = Letters::of(&doc.content, blocks);
                find(&doc.content, &found, runs, &mut marks);
            }
        }
        let marked = !marks.is_empty();
        write(doc, marks, limit);
        marked
    }
}

/// Leave only the numbers of notes in the text layers of scans: those that count up, each one or two higher than
/// one of the few before it, and at least twice by one. Where most numbers of a file do that, the others are
/// notes too, which the program has misread. A single marker can also be confirmed by its note.
fn count_up(pages: &mut [(usize, Arc<Scripts>)]) {
    const NEAR: usize = 6;
    const ROW: usize = 4;
    const MANY: usize = 10;
    let scans = || pages.iter().filter(|(_, page)| page.scan);
    let shown = scans()
        .flat_map(|(_, page)| &page.runs)
        .map(|run| run.shown.parse().unwrap_or(0));
    let numbers: Vec<u32> = shown.collect();
    if numbers.is_empty() {
        return;
    }
    // A step of one says more than one of two, with a number between that was not found.
    let step = |low: u32, high: u32| match high.saturating_sub(low) {
        1 => 2,
        2 => 1,
        _ => 0,
    };
    // The steps of such a row up to each number, and from it on.
    let (mut before, mut behind) = (vec![0; numbers.len()], vec![0; numbers.len()]);
    for i in 0..numbers.len() {
        for last in i.saturating_sub(NEAR)..i {
            let step = step(numbers[last], numbers[i]);
            if step > 0 {
                before[i] = before[i].max(before[last] + step);
            }
        }
    }
    for i in (0..numbers.len()).rev() {
        for later in i + 1..numbers.len().min(i + 1 + NEAR) {
            let step = step(numbers[i], numbers[later]);
            if step > 0 {
                behind[i] = behind[i].max(behind[later] + step);
            }
        }
    }
    let mut counts: Vec<bool> = (0..numbers.len())
        .map(|i| before[i] + behind[i] >= ROW)
        .collect();
    let many = counts.iter().filter(|counts| **counts).count();
    if many >= MANY && many * 3 >= counts.len() * 2 {
        counts.fill(true);
    }
    let mut counts = counts.into_iter();
    for (_, page) in pages.iter_mut().filter(|(_, page)| page.scan) {
        // One mark cannot count on from another. The same number at the
        // start of the last line of prose is independent support for it.
        let matching = |run: &Script| {
            let below = page.text.get(run.line.end..)?;
            let last = below.lines().rfind(|s| s.contains(char::is_alphabetic))?;
            let words = last.strip_prefix(&run.shown)?;
            Some(
                words.starts_with(char::is_alphabetic)
                    && words.chars().filter(|c| c.is_alphabetic()).nth(7).is_some(),
            )
        };
        let single = matches!(&page.runs[..], [run] if matching(run) == Some(true));
        Arc::make_mut(page)
            .runs
            .retain(|_| counts.next() == Some(true) || single);
    }
}

/// Letters around a run to look for, as a range of the text of the page.
type Window = (Range<usize>, Rule);

/// Which places of these letters count.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Rule {
    Each,
    /// Those that are all that a cell holds.
    Cell,
    /// Each one, if the text has as many as the page.
    Count,
    /// Those that are one of the lines of a cell.
    Line,
}

/// Its part of the line with the one before it, with the one behind it, and with
/// both. The text can have three cells of a line where the page has five.
fn beside(page: &Scripts, run: &Script) -> Vec<Window> {
    let Ok(own) = page.parts.binary_search(&run.part.start) else {
        return Vec::new();
    };
    let edge = |part: usize| page.parts.get(part).copied().unwrap_or(page.text.len());
    let left = own.checked_sub(1).map_or(0, edge).max(run.line.start);
    let right = edge(own + 2).min(run.line.end);
    let mut found = vec![left..right, left..run.part.end, run.part.start..right];
    found.retain(|window| *window != run.part && window.len() - run.at.len() >= TELLING);
    found.dedup();
    found
        .into_iter()
        .map(|window| (window, Rule::Each))
        .collect()
}

/// Where to look for a run, the most telling first: with the letters beside it
/// in its part of the line, as a whole cell, and with the cells beside its own.
fn windows(page: &Scripts, run: &Script) -> Vec<Vec<Window>> {
    let window = |limit: &Range<usize>, (before, after): (usize, usize)| {
        let left = page.text[limit.start..run.at.start].char_indices();
        let left = left.rev().take(before).last();
        let left = left.map_or(run.at.start, |(at, _)| limit.start + at);
        let right = page.text[run.at.end..limit.end].char_indices().nth(after);
        let right = right.map_or(limit.end, |(at, _)| run.at.end + at);
        (left..right, Rule::Each)
    };
    let around = |limit: &Range<usize>| {
        let mut found: Vec<Window> = Vec::new();
        for around in AROUND {
            let window = window(limit, around);
            if window.0.len() - run.at.len() >= TELLING && !found.contains(&window) {
                found.push(window);
            }
        }
        // Last, because it is asked only in doubt.
        if !found.is_empty() {
            found.push(window(limit, WIDE));
        }
        found
    };
    let count = run.part.len() - run.at.len();
    let few = [(Rule::Cell, 0), (Rule::Count, LEAST), (Rule::Line, 1)]
        .into_iter()
        .filter(|(_, least)| !run.part.is_empty() && (*least..TELLING).contains(&count));
    let mut groups = vec![around(&run.part)];
    groups.extend(few.map(|(rule, _)| vec![(run.part.clone(), rule)]));
    if run.line != run.part {
        groups.insert(groups.len().min(2), around(&run.line));
        groups.push(beside(page, run));
    }
    groups
}

/// A label can be joined to its price when the page is written out. Check
/// the printed field before that happens. Two raised digits complete a
/// decimal amount on its own, while a number in a sentence can have a note.
fn cents(page: &Scripts, run: &Script) -> bool {
    if !run.raised || run.before || run.mixed || run.at.end != run.part.end {
        return false;
    }
    let point = ['.', ','];
    let part = match run.shown.strip_prefix(point) {
        Some(part) => part,
        None if run.after.ends_with(point) => &run.shown,
        None => return false,
    };
    let Some(whole) = page.text.get(run.part.start..run.at.start) else {
        return false;
    };
    part.len() == 2
        && part.bytes().all(|b| b.is_ascii_digit())
        && (1..=3).contains(&whole.len())
        && whole.bytes().all(|b| b.is_ascii_digit())
}

/// Find each run of a page in its text.
fn find(content: &str, found: &Letters, page: &Scripts, marks: &mut BTreeMap<usize, Mark>) {
    let mut work = 0;
    // What came of a window. The runs of lines that are alike share it: the
    // first of them has looked at all their places.
    let mut known: HashMap<_, Option<bool>> = HashMap::new();
    for run in &page.runs {
        if cents(page, run) {
            continue;
        }
        // A window shows the run in doubt: narrower ones do so all the more.
        let mut look = |(window, rule): &Window| {
            let wanted = &page.text[window.clone()];
            let shift = run.at.start - window.start;
            let first = run.at.start == run.line.start;
            let kind = (run.raised, run.mixed, run.before);
            let shown = (&run.shown, &run.after, kind, first);
            *known
                .entry((wanted, shift, *rule, shown))
                .or_insert_with(|| {
                    work += found.text.len() + page.text.len();
                    let mut here = Vec::new();
                    let mut seen = 0;
                    for at in places(&found.text, wanted) {
                        work += PLACE;
                        if work > MAX_WORK {
                            return None;
                        }
                        let own = at + shift..at + shift + run.at.len();
                        let all = at..at + wanted.len();
                        seen += 1;
                        let counts = match rule {
                            Rule::Each => true,
                            Rule::Cell => whole(content, found, all),
                            Rule::Line => {
                                work += page.text.len() * 2;
                                one_of_several(content, found, page, all)
                            }
                            Rule::Count => words(content, found, page, all, &mut work),
                        };
                        if counts {
                            here.extend(place(content, found, run, own));
                        }
                    }
                    if here.is_empty() {
                        return None;
                    }
                    // The page shows these letters only with this run at its height.
                    // A run of signs is seen in the text itself.
                    let mut alike = 0;
                    let clear = run.at.is_empty()
                        || places(&page.text, wanted).all(|at| {
                            work += TWIN;
                            let counts = *rule != Rule::Cell || page.whole(at..at + wanted.len());
                            alike += usize::from(counts);
                            !counts || twin(page, run, at + shift)
                        });
                    // Of lines that are alike one can stand alone in the text and
                    // the next one beside others.
                    let some = clear && *rule == Rule::Cell && here.len() < alike;
                    // The end of one line and the beginning of the next can look
                    // alike.
                    let clear = clear
                        && (*rule != Rule::Count || seen == places(&page.text, wanted).count());
                    // A table can have the height of a digit in its text: 1¹⁄16
                    // beside 11⁄16.
                    here.retain(|mark| clear || shows(content, mark));
                    for mut mark in here {
                        mark.scan = page.scan;
                        marks.entry(mark.text.start).or_insert(mark);
                    }
                    (!some).then_some(clear)
                })
        };
        for group in windows(page, run) {
            let seen = group.iter().find_map(&mut look);
            let wide = group.last().filter(|_| seen == Some(false));
            if seen == Some(true) || wide.and_then(&mut look) == Some(true) {
                break;
            }
        }
        if work > MAX_WORK {
            return;
        }
    }
}

/// Whether the content has all of a run in signs of its own height, as `²` or `₂`.
fn shows(content: &str, mark: &Mark) -> bool {
    let low = |c: char| ('\u{2080}'..='\u{208e}').contains(&c);
    let text = &content[mark.text.clone()];
    text.chars().all(|c| high(c) && low(c) != mark.raised)
}

fn places<'a>(text: &'a str, wanted: &'a str) -> impl Iterator<Item = usize> + 'a {
    memchr::memmem::find_iter(text.as_bytes(), wanted.as_bytes())
}

/// Whether the page has the same run at this place of its text.
fn twin(page: &Scripts, run: &Script, at: usize) -> bool {
    let from = page.runs.partition_point(|other| other.at.start < at);
    let mut here = page.runs[from..].iter().take_while(|r| r.at.start == at);
    let kind = |run: &Script| (run.raised, run.mixed);
    here.any(|other| kind(other) == kind(run) && other.shown == run.shown)
}

/// Whether these letters are all that a cell or a line of the content holds. A mark around them is no edge
/// of a cell.
pub(crate) fn whole(content: &str, found: &Letters, range: Range<usize>) -> bool {
    let before = &content[..found.places[range.start]];
    let bare = |text: &'_ str| {
        text.trim_end_matches(|c: char| !c.is_alphanumeric() && !"|\n>".contains(c))
            .len()
    };
    let before = &before[..bare(before)];
    let inner = ["<sup>", "<sub>"]
        .iter()
        .find_map(|mark| before.strip_suffix(mark));
    let before = inner.map_or(before, |inner| &inner[..bare(inner)]);
    let last = found.places[range.end - 1];
    let after = &content[end_of(content, last)..];
    let sign = |c: char| !c.is_alphanumeric() && !"|\n<".contains(c);
    let after = after.trim_start_matches(sign);
    let inner = ["</sup>", "</sub>"]
        .iter()
        .find_map(|mark| after.strip_prefix(mark));
    let after = inner.map_or(after, |inner| inner.trim_start_matches(sign));
    (before.is_empty() || before.ends_with(['|', '\n', '>']))
        && (after.is_empty() || after.starts_with(['|', '\n', '<']))
}

/// Whether these letters are a line of the page in a cell with several of them,
/// as "(m²)" below "Area": where they end, other lines end and begin.
fn one_of_several(content: &str, found: &Letters, page: &Scripts, range: Range<usize>) -> bool {
    const LONGEST: usize = 14;
    let edge = ['|', '\n', '<', '>'];
    let first = found.places[range.start];
    let last = end_of(content, found.places[range.end - 1]);
    let head = &content[content.floor_char_boundary(first.saturating_sub(MAX_GAP))..first];
    let head = head.rsplit(edge).next().unwrap_or_default();
    let tail = &content[last..content.floor_char_boundary(last + MAX_GAP)];
    let tail = tail.split(edge).next().unwrap_or_default();
    let above = letters(head).collect::<Vec<_>>();
    let above: String = above[above.len().saturating_sub(LONGEST)..]
        .iter()
        .collect();
    let below: String = letters(tail).take(LONGEST).collect();
    let sign = |c: &char| !c.is_alphanumeric();
    let blank = |c: char| c.is_whitespace();
    let ends = || head.chars().rev().take_while(sign).any(blank) && page.ends(&above);
    let begins = || tail.chars().take_while(sign).any(blank) && page.begins(&below);
    (above.is_empty() || ends()) && (below.is_empty() || begins())
}

/// Whether the words at both ends of these letters are whole. A word can also
/// go on where a line of the page ends or begins: `work` counts how much of the
/// page is read for that.
fn words(
    content: &str,
    found: &Letters,
    page: &Scripts,
    range: Range<usize>,
    work: &mut usize,
) -> bool {
    const LONGEST: usize = 40;
    let edge = |at: usize| at == page.text.len() || page.parts.binary_search(&at).is_ok();
    let first = found.places[range.start];
    let last = end_of(content, found.places[range.end - 1]);
    let head = content[..first].chars().rev().take(LONGEST);
    let head = head.take_while(|c| c.is_alphanumeric()).collect::<Vec<_>>();
    let head = head.into_iter().rev().collect::<String>();
    let tail = content[last..].chars().take(LONGEST);
    let tail = tail.take_while(|c| c.is_alphanumeric()).collect::<String>();
    let (head, tail) = (
        letters(&head).collect::<String>(),
        letters(&tail).collect::<String>(),
    );
    let ends = |at: usize| page.text[at..].starts_with('\n') || edge(at);
    let mut parted = |letters: &str, fits: &dyn Fn(usize) -> bool| {
        *work += page.text.len() * usize::from(!letters.is_empty());
        letters.is_empty() || places(&page.text, letters).any(fits)
    };
    parted(&head, &|at| ends(at + head.len())) && parted(&tail, &edge)
}

/// Whether a run is the first of its line and only signs stand before it: a
/// number in brackets of its own, as in "(¹) Regulation".
fn opens(run: &Script) -> bool {
    run.at.start == run.line.start && !run.after.is_empty() && !run.before
}

/// Where a run stands in the content, if these letters are its own and nothing
/// else is there.
fn place(content: &str, found: &Letters, run: &Script, at: Range<usize>) -> Option<Mark> {
    let word = match run.before {
        true => Some(at.end),
        false => at.start.checked_sub(1),
    };
    if !found.letter(word) && !opens(run) {
        return None;
    }
    let gap = found.gap(content, at.start);
    if at.is_empty() {
        return signs(content, run, gap);
    }
    // The signs before the first letter of the run and behind its last one.
    let sign = |c: char| !c.is_alphanumeric();
    let lead = &run.shown[..run.shown.find(|c| !sign(c))?];
    let rest = &run.shown[run.shown.trim_end_matches(sign).len()..];
    // The marks of an emphasis can stand behind the signs before its words: `that[**12]**`.
    let starry = run.shown.chars().any(|c| same(c) == '*');
    let passed = |c: char| unseen(c) || c == '*' && !starry;
    let mut start = gap.end;
    for sign in lead.chars().rev() {
        let before = content[gap.start..start].trim_end_matches(passed);
        let c = before.chars().next_back()?;
        if same(c) != same(sign) {
            return None;
        }
        start = gap.start + before.len() - c.len_utf8();
    }
    let last = end_of(content, found.places[at.end - 1]);
    let mut end = last;
    for sign in rest.chars() {
        let passed = |c: char| " \u{a0}\u{ad}".contains(c) || c == '*' && !starry;
        let after = content[end..].trim_start_matches(passed);
        match after.chars().next() {
            Some(c) if same(c) == same(sign) => end = content.len() - after.len() + c.len_utf8(),
            _ => {
                end = last;
                break;
            }
        }
    }
    let foreign = |c: char| "|\n<>[]_".contains(c) && !run.shown.contains(c);
    let inner = &content[start..end];
    if inner.contains(foreign) {
        return None;
    }
    let mut cut = (0, 0);
    if inner.contains('*') && !starry {
        // Slanted or bold signs in it: the marks go around all of an emphasis
        // where they can. One that goes on beside them is cut there.
        let first = gap.start + content[gap.start..start].trim_end_matches('*').len();
        let last = content.len() - content[end..].trim_start_matches('*').len();
        let unit = unit(content, start).filter(|unit| last <= unit.end)?;
        let ranges = [start..end, first..last, first..end, start..last].map(|range| {
            let own = range.start - unit.start..range.end - unit.start;
            (Stars::of(&content[unit.clone()]).cut(own), range)
        });
        let least = ranges.into_iter().min_by_key(|(cut, _)| cut.0 + cut.1)?;
        (cut, Range { start, end }) = least;
    } else {
        // The emphasis of the run alone goes between its marks: right behind a
        // letter, stars open none before a tag.
        let stars = |text: &mut dyn Iterator<Item = u8>| text.take_while(|b| *b == b'*').count();
        let before = stars(&mut content[gap.start..start].bytes().rev());
        let after = stars(&mut content[end..].bytes());
        if before > 0 && before == after && !in_emphasis(content, start - before) {
            (start, end) = (start - before, end + after);
        }
    }
    let mark = mark(content, run, gap.start, start..end)?;
    Some(Mark { cut, ..mark })
}

/// The place of a run without letters, as `*` or `+`, in what stands between
/// two letters of the content.
fn signs(content: &str, run: &Script, gap: Range<usize>) -> Option<Mark> {
    let text = content.get(gap.clone()).filter(|t| t.len() <= MAX_GAP)?;
    let count = run.shown.chars().count();
    let is_star = |c: char| same(c) == '*';
    // A star of the page that is none of Markdown can be told at once.
    let own = !run.shown.contains('*') && text.contains(&run.shown);
    let mut chars: Vec<(usize, char)> = text.char_indices().collect();
    if run.shown.contains(is_star) && !own {
        // Stars are marks of emphasis too.
        let wanted = run.shown.chars().filter(|c| is_star(*c)).count();
        let stars = stars(content, &gap)?;
        if stars.len() != wanted {
            return None;
        }
        chars.retain(|(at, c)| *c != '*' || stars.contains(&(gap.start + at)));
    }
    let fits = |from: &usize| {
        let alike = |(a, b): (char, char)| if own { a == b } else { same(a) == same(b) };
        let shown = chars[*from..].iter().map(|(_, c)| *c);
        shown.zip(run.shown.chars()).all(alike)
    };
    let mut from = 0..(chars.len() + 1).saturating_sub(count);
    let first = from.rfind(fits)?;
    let (last, c) = chars[first + count - 1];
    let start = gap.start + chars[first].0;
    mark(
        content,
        run,
        gap.start,
        start..gap.start + last + c.len_utf8(),
    )
}

/// The paragraph around this place, or the cell of a table: an emphasis begins
/// and ends in it. None if it is too long to tell the stars of the page from
/// marks of emphasis.
fn unit(content: &str, at: usize) -> Option<Range<usize>> {
    let from = content.floor_char_boundary(at.saturating_sub(MAX_LINE));
    let to = content.floor_char_boundary(at + MAX_LINE);
    let (head, tail) = (&content[from..at], &content[at..to]);
    let line = head.rfind('\n').map_or(0, |end| end + 1);
    let bars = content[from + line..].starts_with('|');
    let last = head.rmatch_indices('<').find(|(i, _)| tag(&head[*i..]));
    let starts = [
        head.rfind("\n\n").map(|end| end + 2),
        head.rfind('|').filter(|_| bars).map(|bar| bar + 1),
        last.and_then(|(i, _)| Some(i + head[i..].find('>')? + 1)),
        (from == 0).then_some(0),
    ];
    let next = tail.match_indices('<').find(|(i, _)| tag(&tail[*i..]));
    let ends = [
        tail.find("\n\n"),
        tail.find(['|', '\n']).filter(|_| bars),
        next.map(|(i, _)| i),
        (to == content.len()).then_some(tail.len()),
    ];
    let start = starts.into_iter().flatten().max()?;
    Some(from + start..at + ends.into_iter().flatten().min()?)
}

/// Whether an emphasis is open at this place, or can be.
fn in_emphasis(content: &str, at: usize) -> bool {
    unit(content, at).is_none_or(|unit| Stars::of(&content[unit.clone()]).open(at - unit.start))
}

/// Where the stars of the page stand in a gap between two letters.
fn stars(content: &str, gap: &Range<usize>) -> Option<Vec<usize>> {
    let mut found = Vec::new();
    let mut at = gap.start;
    for _ in 0..MAX_UNITS {
        let Some(next) = content[at..gap.end].find('*') else {
            return Some(found);
        };
        let unit = unit(content, at + next)?;
        for (_, own) in Stars::of(&content[unit.clone()]) {
            let own = unit.start + own.start..unit.start + own.end;
            found.extend(own.filter(|star| gap.contains(star) && *star >= at));
        }
        at = unit.end.clamp(at + next + 1, gap.end);
    }
    None
}

/// The mark for this text, if nothing but Markdown, a space and the signs that
/// the page shows there part it from the letter before it.
fn mark(content: &str, run: &Script, word: usize, text: Range<usize>) -> Option<Mark> {
    let mut between = &content[word..text.start];
    let mut space = text.start..text.start;
    // In a link the marks stand around its text, or around the first part of it.
    if opens_link(content, text.end) {
        between = between.strip_suffix('[').unwrap_or(between);
    }
    if run.before {
        // The mark of a note that the converter found, `[^1]`, stays.
        if between.ends_with("[^") {
            return None;
        }
        // A `#` before a space would begin a heading, so the converter wrote a backslash before it. Behind a tag
        // it begins none.
        if between.ends_with('\\') && content[text.clone()].starts_with('#') {
            space = text.start - 1..text.start;
        }
    } else {
        let ends = between.chars().filter(|c| *c == '\n').count();
        // A star can be a sign of the page and a mark of Markdown, and an accent
        // is part of its letter, wherever the file draws it.
        let mark = |c: char| is_combining_mark(c) || super::pdf_accents::mark(c).is_some();
        let signs = |text: &str| {
            let signs = text.chars().filter(|c| !filler(*c) && !mark(*c));
            signs.map(same).collect::<String>()
        };
        let (blank, between, after) = (between, signs(&unlinked(between)), signs(&run.after));
        // Of two signs above each other either can be read first, as a mark
        // above a comma. Of two that are alike nobody can tell which is raised.
        // And before the signs of its own line stand those that end the last one.
        let alike = |c: char| run.shown.chars().any(|shown| same(shown) == c);
        let behind = |rest: &str| {
            let next = content[text.end..].chars().filter(|c| !filler(*c));
            !rest.contains(alike) && next.map(same).take(rest.chars().count()).eq(rest.chars())
        };
        // The accent on the letter before it can be a part of that letter here: ē.
        let bare = |signs: &str| signs.trim_start_matches(accent).to_owned();
        let follows = |before: &str, after: &str| after.strip_prefix(before).is_some_and(behind);
        let fits = follows(&between, &after)
            || follows(&bare(&between), &bare(&after))
            || opens(run) && between.ends_with(&after);
        // The line can end before the run, but not the paragraph.
        if !fits || ends > 1 {
            return None;
        }
        // The space right before the run goes, but none inside the signs and
        // none before a title.
        if !title(
            &content[..word],
            content[text.clone()].trim_start_matches('*'),
        ) {
            let blank = blank.trim_end_matches(|c| filler(c) && !unseen(c));
            space = word + blank.trim_end_matches(unseen).len()..word + blank.len();
        }
    }
    Some(Mark {
        space,
        text,
        raised: run.raised,
        mixed: run.mixed,
        scan: false,
        cut: (0, 0),
    })
}

/// The text right before a place, and before the address of a link that ends there.
fn word_before(content: &str, at: usize) -> &str {
    let from = content.floor_char_boundary(at.saturating_sub(MAX_LINE));
    let text = content[from..at].trim_end_matches('*');
    let link = text
        .strip_suffix(')')
        .and_then(|link| link.rsplit_once("]("));
    match link.filter(|(_, address)| !address.contains([')', '\n'])) {
        Some((words, _)) => words.trim_end_matches('*'),
        None => text,
    }
}

/// Whether the words of a link end at this place or behind it, and none begins
/// before that.
fn opens_link(content: &str, at: usize) -> bool {
    let rest = &content[at..content.floor_char_boundary(at + MAX_GAP)];
    rest.find(['[', ']', '\n'])
        .is_some_and(|end| rest[end..].starts_with("]("))
}

/// What the page shows of a text that has links or the end of one: no address, and
/// no bracket around the words that lead there.
fn unlinked(text: &str) -> Cow<'_, str> {
    let mut rest = text;
    let mut out = String::new();
    while let Some((words, address)) = rest.split_once("](") {
        let first = words.rfind('[').unwrap_or(words.len());
        out.push_str(&words[..first]);
        out.push_str(words.get(first + 1..).unwrap_or_default());
        rest = address.split_once([')', '\n']).map_or("", |(_, rest)| rest);
    }
    match rest.len() == text.len() {
        true => Cow::Borrowed(text),
        false => Cow::Owned(out + rest),
    }
}

/// Whether a small word is one of its own beside the word before it, as the
/// title behind a name is, "Ann Smith Director": it begins with a capital
/// behind small letters. All others belong to the word: tRNA^His, TAC_DPPH.
fn title(before: &str, own: &str) -> bool {
    let small = |c: Option<char>| c.is_some_and(char::is_lowercase);
    let (mut word, mut own) = (before.chars().rev(), own.chars());
    let capital = own.next().is_some_and(char::is_uppercase);
    capital && small(own.next()) && small(own.next()) && small(word.next()) && small(word.next())
}

/// The marks of the emphasis of a run around its signs as well: `[**12]**` as `**[12]**`. Behind a tag
/// they can stand there, and right behind a letter they could not.
fn around(text: String) -> String {
    let edge = |c: char| !c.is_alphanumeric() && !"*\\".contains(c);
    let words = text.trim_start_matches(edge);
    let (signs, words) = text.split_at(text.len() - words.len());
    let (mark, words) = words.split_at(words.len() - words.trim_start_matches('*').len());
    match words.split_once(mark) {
        Some((words, end))
            if !(mark.is_empty() || words.contains('*')) && end.chars().all(edge) =>
        {
            format!("{mark}{signs}{words}{end}{mark}")
        }
        _ => text,
    }
}

/// Write the marks into the content, and move the blocks with it.
fn write(doc: &mut Document, marks: BTreeMap<usize, Mark>, limit: usize) {
    if marks.is_empty() {
        return;
    }
    let content = std::mem::take(&mut doc.content);
    let mut out = String::with_capacity(content.len() + marks.len() * 11);
    // Where each mark ends, before and now.
    let mut ends: Vec<(usize, usize)> = Vec::new();
    let (mut at, mut added) = (0, 0);
    // The marks of the emphasis that was opened again right before this place.
    let mut again = 0;
    let mut marks = marks.into_values().peekable();
    while let Some(first) = marks.next() {
        let (before, after) = first.cut;
        let more = added + 11 + 2 * (before + after);
        let beside = first.space.start == at && again > 0;
        if first.space.start < at || content.len() + more > limit || beside && before != again {
            continue;
        }
        let form = |c| if high(c) { same(c) } else { c };
        if first.mixed {
            out.push_str(&content[at..first.text.start]);
            if !out.ends_with(char::is_whitespace) {
                out.push(' ');
            }
            out.extend(content[first.text.clone()].chars().map(form));
            (at, added, again) = (first.text.end, more, 0);
            ends.push((at, out.len()));
            continue;
        }
        let mut text = content[first.text.clone()].to_owned();
        if first.scan {
            text.retain(|c| !c.is_whitespace());
        }
        let mut end = first.text.end;
        // Runs of one height side by side have one pair of marks.
        while let Some(next) = marks.next_if(|next| {
            (next.raised, next.mixed) == (first.raised, false)
                && first.cut == (0, 0)
                && next.cut == (0, 0)
                && next.space.start == end
                && next.space.end == next.text.start
        }) {
            text.push_str(&content[next.text.clone()]);
            end = next.text.end;
        }
        let script = match first.raised {
            true => scripts::Script::Raised,
            false => scripts::Script::Lowered,
        };
        let text = around(text.chars().map(form).collect());
        // `7th`, `No` and the sign of a trade mark are raised by custom alone.
        let word = word_before(&content, first.space.start);
        let bare = Some(text.trim_matches('*')).filter(|bare| !bare.is_empty());
        let next = content[end..].chars().next();
        if scripts::customary(script, word, bare.unwrap_or(&text), next) {
            continue;
        }
        let stars = |count: usize| std::iter::repeat_n('*', count);
        let [open, close] = script.tags();
        // An emphasis that the tags would cut ends before them and begins again.
        let words = content[at..first.space.start].trim_end();
        match beside {
            true => out.truncate(out.len() - again),
            false => out.push_str(words),
        }
        out.extend(stars(if beside { 0 } else { before }));
        out.push_str(&content[at + words.len()..first.space.start]);
        out.push_str(&content[first.space.end..first.text.start]);
        out.push_str(open);
        out.extend(stars(before));
        out.push_str(&text);
        out.extend(stars(after));
        out.push_str(close);
        if after > 0 {
            let blank = content[end..].trim_start_matches(' ');
            let blank = content.len() - blank.len();
            out.push_str(&content[end..blank]);
            end = blank;
        }
        out.extend(stars(after));
        (at, added, again) = (end, more, after);
        ends.push((end, out.len()));
    }
    out.push_str(&content[at..]);
    // An edge of a block is before or behind all of a mark.
    let moved = |edge: usize| match ends.partition_point(|(end, _)| *end <= edge) {
        0 => edge,
        last => ends[last - 1].1 + (edge - ends[last - 1].0),
    };
    for block in &mut doc.blocks {
        (block.start, block.end) = (moved(block.start), moved(block.end));
    }
    doc.content = out;
}

#[cfg(test)]
mod tests {
    use super::*;
    use doctwill_core::{Builder, Format};
    use doctwill_pdf::geometry::Rect;

    /// The runs of a page: its lines, with `^3^` and `~2~` for a raised and a
    /// lowered run, and a bar between the parts of a line.
    fn runs(lines: &[&str]) -> Scripts {
        let mut found = Scripts::default();
        for line in lines {
            let (from, all) = (found.text.len(), found.runs.len());
            for cell in line.split('|') {
                let (part, first) = (found.text.len(), found.runs.len());
                let mut after = String::new();
                for (i, piece) in cell.split(['^', '~']).enumerate() {
                    let start = found.text.len();
                    found.text.extend(letters(piece));
                    if i % 2 == 1 {
                        found.runs.push(Script {
                            raised: cell.contains('^'),
                            mixed: false,
                            shown: piece.replace(' ', ""),
                            at: start..found.text.len(),
                            after: after.clone(),
                            line: 0..0,
                            part: 0..0,
                            before: cell.starts_with(['^', '~']) && i == 1,
                            bbox: Rect::new(0., 0., 0., 0.),
                            em: 10.,
                        });
                    }
                    for c in piece.chars().filter(|c| !c.is_whitespace()) {
                        match c.is_alphanumeric() {
                            true => after.clear(),
                            false => after.push(c),
                        }
                    }
                }
                let end = found.text.len();
                found.runs[first..]
                    .iter_mut()
                    .for_each(|r| r.part = part..end);
                found.parts.push(part);
            }
            let end = found.text.len();
            found.runs[all..]
                .iter_mut()
                .for_each(|r| r.line = from..end);
            found.text.push('\n');
        }
        found
    }

    fn marked(lines: &[&str], blocks: &[(Kind, &str)]) -> Vec<String> {
        let path = std::path::Path::new("a.pdf");
        let mut out = Builder::new(path, Format::Pdf, &[], Default::default()).unwrap();
        for (kind, text) in blocks {
            out.block(text, *kind, Source::Page { page: 1 }, None)
                .unwrap();
        }
        let mut raised = Raised::default();
        raised.read(1, Some(Arc::new(runs(lines))));
        raised.mark(&mut out.doc, usize::MAX);
        let text = |b: &Block| out.doc.content[b.start..b.end].to_owned();
        out.doc.blocks.iter().map(text).collect()
    }

    fn text(lines: &[&str], text: &str) -> String {
        marked(lines, &[(Kind::Text, text)]).remove(0)
    }

    #[test]
    fn the_numbers_of_a_scan_are_notes_if_they_count_up() {
        let page = |numbers: &[&str]| {
            let line = |number: &&str| format!("so it is.^{number}^ They say");
            let lines: Vec<String> = numbers.iter().map(line).collect();
            let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
            let mut page = runs(&lines);
            page.scan = true;
            vec![(1, Arc::new(page))]
        };
        let left = |numbers: &[&str]| {
            let mut pages = page(numbers);
            count_up(&mut pages);
            let runs = pages[0].1.runs.iter();
            runs.map(|run| run.shown.clone()).collect::<Vec<_>>()
        };
        assert_eq!(left(&["7", "8", "31", "9"]), ["7", "8", "9"]);
        // Steps of two alone can be chance.
        assert!(left(&["1", "3", "5", "12"]).is_empty());
        // Where most of them count, a number that was misread is one as well.
        let many = [
            "1", "2", "3", "4", "5", "6", "1", "8", "9", "10", "11", "12",
        ];
        assert_eq!(left(&many), many);
        // One that was read as two words is written as one.
        let mut out = Builder::new("a.pdf".as_ref(), Format::Pdf, &[], Default::default()).unwrap();
        let text = "so it is. 156 They say so it is. 1 57 They say so it is.158 They say";
        out.block(text, Kind::Text, Source::Page { page: 1 }, None)
            .unwrap();
        Raised(page(&["156", "157", "158"])).mark(&mut out.doc, usize::MAX);
        let numbers = ["156", "157", "158"].map(|n| format!("so it is.<sup>{n}</sup> They say"));
        assert_eq!(out.doc.content.trim(), numbers.join(" "));
    }

    #[test]
    fn lines_that_are_alike_are_marked_alone_and_beside_others() {
        let lines = ["x y^2^", "x y^2^|and more"];
        let blocks = [(Kind::Text, "x y2"), (Kind::Text, "x y2 and more")];
        let wanted = ["x y<sup>2</sup>", "x y<sup>2</sup> and more"];
        assert_eq!(marked(&lines, &blocks), wanted);
        // The page shows one of them on the line: nobody can tell which.
        let lines = ["x y^2^", "x y2|and more"];
        assert_eq!(marked(&lines, &blocks), ["x y2", "x y2 and more"]);
    }

    #[test]
    fn a_run_is_marked_where_its_letters_stand() {
        for (line, plain, wanted) in [
            (
                "about 10^3^ cells",
                "It is about 103 cells.",
                "It is about 10<sup>3</sup> cells.",
            ),
            (
                "H~2~O is water",
                "**H2O** is water",
                "**H<sub>2</sub>O** is water",
            ),
            (
                "as in 5 cm^−1^ here",
                "as in 5 cm-1 here",
                "as in 5 cm<sup>-1</sup> here",
            ),
            // The accent is a sign of its own, or a part of its letter.
            (
                "the mean e¯~r~ of",
                "the mean e¯r of",
                "the mean e¯<sub>r</sub> of",
            ),
            (
                "the mean e¯~r~ of",
                "the mean ēr of",
                "the mean ē<sub>r</sub> of",
            ),
            (
                "the biomolecules.^147^ Their",
                "the biomolecules. 147 Their",
                "the biomolecules.<sup>147</sup> Their",
            ),
            (
                "about 10^7^ cells",
                "about 10⁷ cells",
                "about 10<sup>7</sup> cells",
            ),
            (
                "John Miller^1,2,*^ and",
                "John Miller1,2,* and",
                "John Miller<sup>1,2,*</sup> and",
            ),
            (
                "^1^ Department of",
                "1 Department of",
                "<sup>1</sup> Department of",
            ),
            (
                "^#^ Compared to the",
                "\\# Compared to the",
                "<sup>#</sup> Compared to the",
            ),
            (
                "a value 0.45^***^ here",
                "a value 0.45*** here",
                "a value 0.45<sup>***</sup> here",
            ),
            (
                "a value 0.45^*^ here",
                "**a value 0.45*** here",
                "**a value 0.45**<sup>*</sup> here",
            ),
            (
                "Ann Lee^*^ — Bo Yi^*^ — Cy",
                "**Ann Lee*** — **Bo Yi*** — **Cy**",
                "**Ann Lee**<sup>*</sup> — **Bo Yi**<sup>*</sup> — **Cy**",
            ),
            (
                "all [11].|^*^ Ann Lee, Bonn",
                "**all [11].**\n* Ann Lee, Bonn",
                "**all [11].**\n<sup>*</sup> Ann Lee, Bonn",
            ),
            (
                "in Bonn|^*^mail: ann",
                "*in Bonn *mail: ann*",
                "*in Bonn <sup>*</sup>mail: ann*",
            ),
            (
                "with Na^+^ and more",
                "with Na+ and more",
                "with Na<sup>+</sup> and more",
            ),
            (
                "one^[12]^ and two",
                "one[12] and two",
                "one<sup>[12]</sup> and two",
            ),
            (
                "one^[12]^ and two",
                "one[**12]** and two",
                "one<sup>**[12]**</sup> and two",
            ),
            (
                "one^[12],^of two",
                "one[*12*],of two",
                "one<sup>*[12],*</sup>of two",
            ),
            (
                "about 10^3^ cells",
                "about 10  3 cells",
                "about 10<sup>3</sup> cells",
            ),
            (
                "about 10^3^ cells",
                "about 10\u{ad}\n3 cells",
                "about 10<sup>3</sup> cells",
            ),
            (
                "the end of it.^2–4^ The",
                "the end of it.**2**–**4** The",
                "the end of it.<sup>**2**–**4**</sup> The",
            ),
            (
                "an ageing person^3^.In",
                "an ageing person**3**.In",
                "an ageing person<sup>**3**</sup>.In",
            ),
            (
                "the first name^4^ here",
                "*the first name* *4* here",
                "*the first name*<sup>*4*</sup> here",
            ),
            (
                "the first name^4^ here",
                "**the first name** 4 **here**",
                "**the first name**<sup>4</sup> **here**",
            ),
            (
                "the first name^4^here",
                "**the first name**4**here**",
                "**the first name**<sup>4</sup>**here**",
            ),
            (
                "the key point^［9-11］^ of",
                "the key point ［ 9 -11 ］ of",
                "the key point<sup>［ 9 -11 ］</sup> of",
            ),
            (
                "the Mg^2+^ and",
                "the Mg2 + and",
                "the Mg<sup>2 +</sup> and",
            ),
            (
                "et al.^14^",
                "Komemushi et al.14 and",
                "Komemushi et al.<sup>14</sup> and",
            ),
            (
                "(^2^) Regulation of",
                "(2) Regulation of",
                "(<sup>2</sup>) Regulation of",
            ),
            (
                "the Commission (^2^) and",
                "the Commission (2) and",
                "the Commission (<sup>2</sup>) and",
            ),
            (
                "(^2^) Regulation of",
                "of the Council.\n(2) Regulation of",
                "of the Council.\n(<sup>2</sup>) Regulation of",
            ),
            (
                "Ann Lee,^∗^ Bo Yi",
                "Ann Lee ∗, Bo Yi",
                "Ann Lee<sup>∗</sup>, Bo Yi",
            ),
            (
                "^*^Corresponding author.",
                "*Corresponding author. E-mail",
                "<sup>*</sup>Corresponding author. E-mail",
            ),
            (
                "Karen Lu^1^ and",
                "Karen Lu[1](http://a.org/1) and",
                "Karen Lu[<sup>1</sup>](http://a.org/1) and",
            ),
            (
                "Karen Lu^1,2^, Bo Yi",
                "Karen Lu [1,2 ,](http://a.org/1) Bo Yi",
                "Karen Lu[<sup>1,2</sup> ,](http://a.org/1) Bo Yi",
            ),
            (
                "Karen Lu^1^ and",
                "[Karen Lu](http://a.org/1)1 and",
                "[Karen Lu](http://a.org/1)<sup>1</sup> and",
            ),
            (
                "Karen Lu^1^ and",
                "**[Karen *Lu*](http://a.org/1) 1 and**",
                "**[Karen *Lu*](http://a.org/1)<sup>1</sup> and**",
            ),
            (
                "Karen Lu,^1^ Bo Yi",
                "[Karen Lu](http://a.org/1)[,](http://a.org/2)1 Bo Yi",
                "[Karen Lu](http://a.org/1)[,](http://a.org/2)<sup>1</sup> Bo Yi",
            ),
            (
                "the 19^th^ day",
                "the [19](http://a.org/1)th day",
                "the [19](http://a.org/1)th day",
            ),
            (
                "Karen Lu^1^ and",
                "[Karen Lu](http://a.org/1), 1 and",
                "[Karen Lu](http://a.org/1), 1 and",
            ),
            (
                "each x~i−1~ of the sum",
                "each *xi*−1 of the sum",
                "each *x*<sub>*i*−1</sub> of the sum",
            ),
            (
                "the Fe~1−x~S and",
                "the Fe1−*xS* and",
                "the Fe<sub>1−*x*</sub>*S* and",
            ),
            (
                "each x~i−j~ y of the sum",
                "**each *xi*−*j y* of the sum**",
                "**each *x*<sub>*i*−*j*</sub> *y* of the sum**",
            ),
            (
                "for x in R+^∗^ and",
                "for x in **R∗**+ and",
                "for x in **R<sup>∗</sup>**+ and",
            ),
            (
                "Hardy Landolt^*^",
                "*Hardy Landolt **",
                "*Hardy Landolt<sup>*</sup>*",
            ),
        ] {
            assert_eq!(text(&[line], plain), wanted);
        }
    }

    #[test]
    fn each_of_many_lines_that_are_alike_is_marked() {
        const LINES: usize = 3000;
        let line = "we count 103 cells here\n";
        let mut out = Builder::new(
            std::path::Path::new("a.pdf"),
            Format::Pdf,
            &[],
            Default::default(),
        )
        .unwrap();
        let mut raised = Raised::default();
        for page in 1..=3 {
            let text = line.repeat(LINES);
            out.block(&text, Kind::Text, Source::Page { page }, None)
                .unwrap();
            let lines = ["we count 10^3^ cells here"; LINES];
            raised.read(page, Some(Arc::new(runs(&lines))));
        }
        raised.mark(&mut out.doc, usize::MAX);
        assert_eq!(out.doc.content.matches("<sup>").count(), 3 * LINES);
    }

    #[test]
    fn a_place_in_doubt_stays_plain() {
        for (lines, plain) in [
            // The page shows the same letters on the line.
            (
                &["saw 10^3^ cells", "saw 103 cells"][..],
                "saw 103 cells and saw 103 cells",
            ),
            // Too little to tell the place.
            (&["m^2^ of"], "item2 often"),
            (&["et al.^14^"], "et al.14 and 3 met al.14"),
            (&["et al.^14^"], "Smith et al.14 and Moore et al.14"),
            (&["x^2^"], "a line x2 here"),
            // Something else stands between the word and the run.
            (&["about 10^3^ cells"], "about 10, 3 cells"),
            // The note is marked already, and an ordinal is none.
            (&["as shown^1^ before"], "as shown[^1] before"),
            (&["on the 7^th^ of May"], "on the 7th of May"),
            (&["the N^o^ 3 of Acme^®^"], "the **N**o 3 of Acme**®**"),
            (&["only $14.^95^ each"], "only **$14.**95 each"),
            // The page has the line twice, once with the number on the line.
            (
                &[
                    "(^1^) Regulation of the Council",
                    "(1) Regulation of the Council",
                ],
                "(1) Regulation of the Council",
            ),
            // A star that ends an emphasis.
            (&["the value^*^ here"], "the *value* here"),
            (&["about 10^3^ cells"], "```\nabout 103 cells\n```"),
        ] {
            assert_eq!(text(lines, plain), plain);
        }
    }

    #[test]
    fn cells_and_the_edges_of_blocks() {
        let blocks = [
            (Kind::TableHeader, "| Area | m2 |"),
            (Kind::TableRow, "| North | 12.3a | 103 |"),
            (Kind::Text, "Size in m2"),
            (Kind::Text, "The end"),
        ];
        let lines = ["Area|m^2^", "North|12.3^a^|103", "Size in m^2^"];
        let wanted = [
            "| Area | m<sup>2</sup> |",
            "| North | 12.3<sup>a</sup> | 103 |",
            "Size in m<sup>2</sup>",
            "The end",
        ];
        assert_eq!(marked(&lines, &blocks), wanted);
        // A word that is divided at the end of a line.
        let part = [(Kind::Text, "la négligence parentale22-25. Les")];
        let wanted = "la négligence parentale<sup>22-25</sup>. Les";
        assert_eq!(
            marked(&["la negligence paren-", "tale^22-25^."], &part),
            [wanted]
        );
        assert_eq!(
            marked(&["tale^22-25^.", "la negligence"], &part),
            [part[0].1]
        );
        // The same beginning, and only one of them a note.
        let lines = [
            "(1) Regulation of the Council on food",
            "(^1^) Regulation of the Council on toys",
        ];
        let toys = (Kind::Text, "(1) Regulation of the Council on toys");
        let wanted = "(<sup>1</sup>) Regulation of the Council on toys";
        let blocks = [(Kind::Text, lines[0]), toys];
        assert_eq!(marked(&lines, &blocks), [lines[0], wanted]);
        // A star that is no mark of Markdown.
        let space = [(Kind::Text, "in the CIEL∗*a∗b∗* color space")];
        let wanted = "in the CIEL<sup>∗</sup>*a<sup>∗</sup>b<sup>∗</sup>* color space";
        assert_eq!(
            marked(&["in the CIEL^∗^a^∗^b^∗^ color space"], &space),
            [wanted]
        );
        // A `<` can be text.
        let row = [(Kind::TableRow, "| <High school | m2 of land | > 1 |")];
        let wanted = "| <High school | m<sup>2</sup> of land | > 1 |";
        assert_eq!(marked(&["High school|m^2^ of land|1"], &row), [wanted]);
        let row = [(Kind::TableRow, "| p < 0.05 | Middleb | 167 > 1 |")];
        let wanted = "| p < 0.05 | Middle<sup>b</sup> | 167 > 1 |";
        assert_eq!(marked(&["p005|Middle^b^|1671"], &row), [wanted]);
        // Two lines of the page in one cell, and what only looks like them.
        let head = [(
            Kind::TableHeader,
            "| Area (m2) | X (11) Δ (12) | Cream2 | 1 6 |",
        )];
        let wanted = "| Area (m<sup>2</sup>) | X (<sup>11</sup>) Δ (12) | Cream2 | 1 6 |";
        let lines = ["Area|X (^11^)|Cream|^1^", "(m^2^)|Δ (12)|6"];
        assert_eq!(marked(&lines, &head), [wanted]);
        let lines = ["Area|X (^11^)|Cream2|^1^", "(m^2^)|Δ (12)|6"];
        // The cell beside it tells the raised 1.
        let wanted = wanted.replace("m<sup>2</sup>", "m2");
        let wanted = wanted.replace("| 1 6 |", "| <sup>1</sup> 6 |");
        assert_eq!(marked(&lines, &head), [wanted]);
        // The stars of two cells are no marks of emphasis.
        let row = "<tr><td>CB2 (*)</td><td>-0,506**</td><td>0,323**</td><td>[1.02-1.06]*</td></tr>";
        let wanted = "<tr><td>CB2<sup>(*)</sup></td><td>-0,506<sup>**</sup></td>\
            <td>0,323<sup>**</sup></td><td>[1.02-1.06]<sup>*</sup></td></tr>";
        let line = ["CB2^(*)^|-0,506^**^|0,323^**^|[1.02-1.06]^*^"];
        assert_eq!(marked(&line, &[(Kind::Table, row)]), [wanted]);
        // The same short cell in two rows, one of them read with its line.
        let rows = [
            (Kind::Text, "Level 0.5 (1.2;0.1)# 0.2 (0.8)"),
            (Kind::Text, "0.4 (0.9;0.0)# 0.6 (1.2;0.1)#"),
        ];
        let wanted = [
            "Level 0.5 (1.2;0.1)<sup>#</sup> 0.2 (0.8)",
            "0.4 (0.9;0.0)<sup>#</sup> 0.6 (1.2;0.1)<sup>#</sup>",
        ];
        let lines = [
            "Level 0.5|(1.2;0.1)^#^|0.2 (0.8)",
            "(0.9;0.0)^#^|(1.2;0.1)^#^",
        ];
        assert_eq!(marked(&lines, &rows), wanted);
        // The sign of a heading below it is not the one that the text lost.
        let heading = [(Kind::Text, "the notes #"), (Kind::Text, "## Next part")];
        assert_eq!(
            marked(&["the notes #^#^"], &heading),
            [heading[0].1, heading[1].1]
        );
        // The mark and the number of another cell are no run.
        let row = [(Kind::TableRow, "| North | m | 2 |")];
        assert_eq!(marked(&["m^2^"], &row), [row[0].1]);
    }

    #[test]
    fn the_cells_beside_it_tell_a_power_from_a_number() {
        let blocks = [
            (Kind::TableRow, "| North | 12.3 | 103 |"),
            (Kind::TableRow, "| South | 45.6 | 103 |"),
        ];
        let wanted = [
            "| North | 12.3 | 10<sup>3</sup> |",
            "| South | 45.6 | 103 |",
        ];
        let lines = ["North|12.3|10^3^", "South|45.6|103"];
        assert_eq!(marked(&lines, &blocks), wanted);
    }

    #[test]
    fn runs_side_by_side_have_one_pair_of_marks() {
        let one = text(&["Ann Lee^1^^,2^ and"], "Ann Lee1,2 and");
        assert_eq!(one, "Ann Lee<sup>1,2</sup> and");
    }

    #[test]
    fn a_full_document_takes_no_marks() {
        let path = std::path::Path::new("a.pdf");
        let mut out = Builder::new(path, Format::Pdf, &[], Default::default()).unwrap();
        out.block(
            "about 103 cells",
            Kind::Text,
            Source::Page { page: 1 },
            None,
        )
        .unwrap();
        let mut raised = Raised::default();
        raised.read(1, Some(Arc::new(runs(&["about 10^3^ cells"]))));
        let limit = out.doc.content.len() + 10;
        raised.mark(&mut out.doc, limit);
        assert!(out.doc.content.starts_with("about 103 cells"));
    }
}
