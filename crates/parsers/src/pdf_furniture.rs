//! The furniture of a page: running heads, running feet and page numbers.
//!
//! A printed page repeats a few short lines in its margins: the title of the
//! work or of a chapter, the name of a journal, a page number. They belong to
//! the page and not to the text, which reads on from one page to the next
//! without them. Their words are taken out of the text and kept as data.
//!
//! The file can say which lines these are (ISO 32000-1, 14.8.2.2.1). Else a
//! line is furniture when it stands at the top or the bottom of the page, is
//! set apart from the text by space, and shows what such lines show: it is a
//! page number, or it says again what a page before says in the same place,
//! the same but for a page number that counts on, or it ends with the number
//! of its page. A separate folio can distinguish a numbered heading or a
//! final total from such a line. A smaller size alone shows nothing. A letter,
//! invoice or form sets its letterhead, bank details or legal note small at an
//! edge of its one page, and they are its content. Nor does a number at the
//! start of a line: a note, an item of a list and a heading open with one.
//! The first copy of a line stays in the text unless the text around it has
//! its words, so that the document says each of them once. A caption stays
//! too, whose number counts on from page to page as a page number does.
use super::{
    pdf::paint::cjk,
    pdf_break::same_running,
    pdf_caption::{label, squeeze},
    pdf_sheet::{Area, Sheet},
};
use doctwill_core::letters::Letter;
use doctwill_core::{Builder, Kind, Result, Source};
use doctwill_pdf::{
    BandRuns, PdfDocument, QuickMap, QuickSet,
    extractors::forms::{is_field, is_note},
    extractors::text::{ArtifactType, PaginationSubtype},
    geometry::Rect,
    layout::{TextSpan, TurnedLine, is_slanted},
};
use regex::Regex;
use serde_json::{Value, json};
use std::borrow::Cow;
use std::cell::OnceCell;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::{LazyLock, OnceLock};

#[path = "pdf_edge_rows.rs"]
mod edge_rows;
#[path = "pdf_folios.rs"]
mod folios;
#[path = "pdf_page_numbers.rs"]
pub(super) mod numbers;
#[path = "pdf_stamps.rs"]
mod stamps;
#[path = "pdf_standing.rs"]
mod standing;
#[path = "pdf_stuck.rs"]
mod stuck;
pub(super) use folios::Labels;
use numbers::{alone, lone, parted, phrase, single, value, western, worded};
pub(super) use stamps::Stamps;
use standing::Standing;

/// The margins of a page: the top and the bottom 12 % of its height, a
/// little more than the usual margin of an inch.
const BAND: f32 = 0.12;
/// How deep a line stands that many pages repeat: a letterhead or the head of
/// a form has several lines. Two pages can end with the same sentence there.
const DEEP: f32 = 0.2;
/// Space that sets lines apart from the text: half a line more than the
/// distance from one line of the text to the next.
const APART: f32 = 1.5;
/// The distance from one line to the next in parts of their size, as set
/// without extra space. The lines of a text can stand further apart, those of
/// its running head do not.
const LEADING: f32 = 1.2;
/// A single line set apart in this way stands further from the text than the
/// lines of the text from each other: the rows of a list can stand far apart
/// as well, and two pages can end with the same row.
const FURTHER: f32 = 1.15;
/// Lines of furniture at each edge of a page.
const MAX_LINES: usize = 8;
/// Lines among them for which one copy on a page close by is enough, or their
/// own page number. The label of a section stands below a running head too.
const FEW: usize = 2;
/// A line of furniture is short.
const MAX_CHARS: usize = 140;
/// Not larger than the text, with room for rounding.
const NOT_LARGER: f32 = 1.05;
/// Letters larger than those of its copies by this much make a title: the
/// running line of the pages behind it repeats its words in small letters.
const LARGER: f32 = 1.25;
/// Lines of the size of the text that a slide has room for, at most, without
/// space between them. Public slides have 12 to 27, booklets across 35 to 44.
const SLIDE: f32 = 30.;
/// The title of a slide against its text. A running line there is smaller.
const TITLE: f32 = 0.8;
/// Space that sets a page number apart from the words of its line, in parts
/// of the size of the line. A space between words is about a quarter.
const QUAD: f32 = 0.75;
/// Pages before and after a page that can repeat its running lines.
const NEAR: usize = 2;
/// Pages before and after a page that show whether a line runs on. Two of five
/// have it when left and right pages differ.
const AROUND: usize = 5;
/// Pages that a line larger than the text must stand on, and their share of
/// the document. Of 22 such heads in public files that tag them, 20 stand on
/// more. Of 73 other large lines in the margins of these files four do, and
/// they are running heads that the file did not tag, no titles or headings.
const MANY: (usize, f32) = (3, 2. / 3.);
/// Pages one after the other, or every second one, that have the same line in letters larger than the
/// text. It is the title of the chapter then, and its first copy the heading.
const CHAPTER: usize = 4;
/// The title of a chapter over its pages has letters less than so many times as large as the text, and
/// less than this share of the height of the page. That of a page of a catalogue, or of a slide, is larger.
const CHAPTERED: (f32, f32) = (1.6, 0.03);
/// Pages that a line right over the text must stand on, and their share of the document.
const ALL: (usize, f32) = (4, 0.9);
/// Points within which two lines stand in the same place.
const PLACE: f32 = 2.5;
/// Lines that a page needs for its furniture to be told from its text.
const MIN_ROWS: usize = 4;
/// Lines that make a text of its own. A label with an address has fewer.
const OWN_ROWS: usize = 8;
/// Lines of a page that are looked for on the pages before, and how much of
/// the end of these.
const MAX_OWN: (usize, usize) = (64, 100_000);
/// Lines of a page that are looked at. A page with more keeps its text.
const MAX_ROWS: usize = 5_000;
/// Rows of a table that are looked at for text on both sides of a line.
const MAX_CELLS: usize = 64;
/// So many cells of a line can name the columns of a table below it.
const NAMES: usize = 16;
/// Lines in the margins of a page that are compared with the pages close by,
/// at each edge from the edge inwards. Furniture stands at the edges.
const MAX_MARKS: usize = 32;
/// Lines that the file tags as headers and footers that a page keeps apart,
/// from the top. Past them its tags are not followed.
const MAX_TAGGED: usize = 32;
/// Letters that a line needs before it is cut from the start or the end of a
/// paragraph. A number alone can open any paragraph.
const MIN_LETTERS: usize = 3;

/// A link in Markdown, of which the data keeps the words.
static LINK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[([^\]\n]*)\]\([^)\s]*\)").unwrap());

/// The large number of an activity or a chapter, which counts on too. Only a
/// page that has its own number at its foot tells it from that.
fn exercise(number: &str, size: f32, text: f32, page: usize) -> bool {
    size > NOT_LARGER * text && value(number) != Some(page + 1)
}

/// The number in a line that is only a page number, perhaps with its word and the count of the pages.
pub(crate) fn page_number(line: &str) -> Option<usize> {
    alone(line).then(|| value(line)).flatten()
}

/// Two boxes on one line: they share at least half the height of the lower.
fn same_line(a: &Rect, b: &Rect) -> bool {
    let low = a.y.max(b.y);
    let high = (a.y + a.height).min(b.y + b.height);
    let least = a.height.min(b.height).max(0.1);
    high - low >= 0.5 * least
}

/// The size of the most letters among these runs, to half a point.
fn dominant<'a>(spans: impl Iterator<Item = &'a TextSpan>) -> Option<f32> {
    let mut weight: QuickMap<i32, usize> = QuickMap::default();
    for s in spans {
        let letters = s.text.chars().filter(|c| !c.is_whitespace()).count();
        *weight.entry((s.font_size * 2.).round() as i32).or_default() += letters;
    }
    let most = weight.into_iter().max_by_key(|&(size, n)| (n, size))?;
    Some(most.0 as f32 / 2.)
}

/// The file tags this run as pagination. What the library guesses by itself
/// does not count.
fn marked(run: &TextSpan) -> bool {
    matches!(
        run.artifact_type,
        Some(ArtifactType::Pagination(
            PaginationSubtype::Header
                | PaginationSubtype::Footer
                | PaginationSubtype::PageNumber
                | PaginationSubtype::Other
        ))
    )
}

/// No header stands in the middle of its page. Where the file tags most lines
/// there as one, its tags tell nothing.
fn misled(runs: &[TextSpan], middle: f32, height: f32) -> bool {
    let inside = |s: &&TextSpan| {
        let level = s.rotation_degrees == 0. && !s.text.trim().is_empty();
        level && (s.bbox.y - middle).abs() < (0.5 - DEEP) * height
    };
    let lines = |tagged: bool| {
        let runs = runs.iter().filter(|s| marked(s) == tagged);
        let lines = runs.filter(inside).map(|s| s.bbox.y.round() as i32);
        lines.collect::<HashSet<_>>().len()
    };
    let tagged = lines(true);
    tagged > FEW && tagged > lines(false)
}

/// One line of a page, from left to right.
pub(super) struct Row<'a> {
    pub spans: Vec<&'a TextSpan>,
    rect: Rect,
    /// The baseline of its main text.
    pub y: f32,
    pub size: f32,
    /// The height of its main text.
    tall: f32,
    text: String,
}

impl<'a> Row<'a> {
    fn of(mut spans: Vec<&'a TextSpan>) -> Option<Self> {
        spans.sort_by(|a, b| a.bbox.x.total_cmp(&b.bbox.x));
        let size = dominant(spans.iter().copied())?;
        let main = spans
            .iter()
            .filter(|s| (s.font_size - size).abs() <= 0.25)
            .max_by_key(|s| s.text.len())?;
        let (y, tall) = (main.bbox.y, main.bbox.height);
        let rect = spans.iter().map(|s| s.bbox).reduce(|a, b| a.union(&b))?;
        let mut text = String::new();
        for (i, s) in spans.iter().enumerate() {
            let word = s.text.trim();
            if i > 0 {
                let prev = spans[i - 1];
                let gap = s.bbox.x - (prev.bbox.x + prev.bbox.width);
                let blank = char::is_whitespace;
                if gap > 0.15 * size || s.text.starts_with(blank) || prev.text.ends_with(blank) {
                    text.push(' ');
                }
            }
            text.push_str(word);
        }
        Some(Self {
            spans,
            rect,
            y,
            size,
            tall,
            text,
        })
    }

    fn short(&self) -> bool {
        self.text.chars().count() < MAX_CHARS
    }

    /// The font of its main text and the size, to half a point.
    fn face(&self) -> (&str, i32) {
        let main = self.spans.iter().max_by_key(|s| s.text.len());
        let font = main.map_or("", |s| s.font_name.as_str());
        (font, (self.size * 2.).round() as i32)
    }

    /// The file marks the whole line as a header or a footer.
    fn tagged(&self) -> bool {
        self.spans.iter().all(|s| {
            matches!(
                s.artifact_type,
                Some(ArtifactType::Pagination(
                    PaginationSubtype::Header | PaginationSubtype::Footer
                ))
            )
        })
    }

    /// The file tags a part of the line as pagination.
    fn marked(&self) -> bool {
        self.spans.iter().any(|s| marked(s))
    }

    /// A run of the line that stands on its baseline at its size, unlike the
    /// raised and smaller sign of a note. A page number can stand a little
    /// lower than the words beside it.
    fn level(&self, s: &TextSpan) -> bool {
        let raised = (s.bbox.y - self.y) / self.size;
        s.font_size >= 0.8 * self.size && (-0.3..=0.15).contains(&raised)
    }

    /// A page number at one end of the line, also one like "1/9" or "Page
    /// 3", set apart from its words: by a gap of the page between two runs,
    /// by a sign, by spaces or by its word. Whether it can show itself the
    /// number of its page, and its value. A number at the start also opens a
    /// note, an item of a list or a heading, which count from 1 as pages do,
    /// so only one at the end or one with its word can. A heading opens with
    /// its number set apart in bold or larger than the text, and a total that
    /// closes a table ends with its number in bold.
    fn numbered(&self) -> Option<(bool, Option<usize>)> {
        self.number(false, false)
    }

    /// The same for a line that is `larger` than the text. A number that
    /// `counts` on from page to page beside the same words, where the page has
    /// no other, is that of the page in any type, and also between them.
    fn number(&self, larger: bool, counts: bool) -> Option<(bool, Option<usize>)> {
        let text = self.text.trim();
        if let Some((_, number)) = phrase(text) {
            return Some((true, number));
        }
        let bold = !counts && self.bold();
        let large = !counts && larger;
        let apart =
            |a: &TextSpan, b: &TextSpan| b.bbox.x - (a.bbox.x + a.bbox.width) >= QUAD * self.size;
        let number = |s: &TextSpan| self.level(s) && single(s.text.trim());
        match self.spans.as_slice() {
            [.., a, b] if number(b) && apart(a, b) => (!bold).then(|| (true, value(&b.text))),
            [a, b, ..] if number(a) && apart(a, b) => (!bold && !large).then_some((false, None)),
            runs => {
                let mut inner = runs.windows(3).filter(|_| counts);
                if inner.any(|r| number(r[1]) && apart(r[0], r[1]) && apart(r[1], r[2])) {
                    return Some((false, None));
                }
                let (end, at) = parted(text).filter(|_| !bold && !large)?;
                Some((end, end.then(|| value(&text[at])).flatten()))
            }
        }
    }

    // A short numbered heading ("Question 6") introduces a block of text
    // under the same left margin. A label printed apart from a number or
    // a named folio is not such a heading.
    fn introduces(&self, next: &Row) -> bool {
        self.text.split_once(' ').is_some_and(|(word, n)| {
            word.chars().all(char::is_alphabetic)
                && lone(n).is_some()
                && !alone(&self.text)
                && self.numbered().is_none()
                && self.rect.x <= next.rect.x + PLACE
                && next.rect.x < self.rect.right()
                && next.rect.right() > self.rect.right()
        })
    }

    fn bold(&self) -> bool {
        self.spans.iter().all(|s| s.font_weight.is_bold())
    }

    /// The line is furniture on page `page`, counted from 0, by what it
    /// shows: a tag of the file, or a page number alone. A line of words is
    /// one only with proof: a page close by says it again in the same place,
    /// the same but for a page number that counts on, while it is not larger
    /// than the text or ends with that number; or it is said once and ends
    /// with the number of its page. A caption, whose number counts on from
    /// page to page, is none. A larger line can stand `low` at the foot of many
    /// pages, or be the title of a chapter that is `whole` in one line.
    fn cue(
        &self,
        wide: f32,
        (page, only, numbered): (usize, bool, bool),
        (low, whole): (bool, bool),
        again: &[Copy],
        margins: &Margins,
    ) -> Option<Cue> {
        let text = self.text.trim();
        let said = self.marked();
        let not_larger = self.size <= NOT_LARGER * wide;
        let counts = |c: &Copy| c.counts && c.mark.under(self);
        let number = self.number(!not_larger, !numbered && again.iter().any(counts));
        let apart = self.bare() || number.is_some() || said && self.numbered().is_some();
        // Where other pages have text of their own, only a page number shows
        // that a line runs on.
        let small = self.size * NOT_LARGER < wide && !self.bold();
        let title = |c: &Copy| !apart && (c.label || c.beside && !small);
        let own = |c: &Copy| !c.text && !title(c) || c.counts && apart;
        let shows = |c: &&Copy| c.mark.under(self) && own(c);
        let copies = || again.iter().filter(shows);
        let mut cue = Cue {
            leaves: Leaves::Said,
            again: copies().next().is_some(),
            counts: copies().any(|c| c.counts),
            turns: copies().any(|c| c.turns),
            runs: copies().any(|c| c.runs),
            said,
            apart,
        };
        let exercise = numbered && self.bare() && exercise(text, self.size, wide, page);
        // Alone at an edge, a number like 2019 is the year of an entry of a
        // list or of the head, unless it is the number of its page.
        let odd = !cue.counts && (year(text, page) || margins.odd(text, page));
        if cue.said || alone(text) && !odd && !exercise {
            // A number that stays the same from page to page stands at an
            // axis or over a column. A page number counts on.
            cue.again = cue.said || cue.counts;
            cue.leaves = self.shared(margins, page, only);
            return Some(cue);
        }
        // Sections and shares can count on by chance: "§ 17", "10 %".
        if label(text).is_some() || self.bare() && text.contains(['§', '%', '‰']) {
            return None;
        }
        if cue.again {
            if copies().any(|c| c.before) {
                cue.leaves = Leaves::Always;
            }
            // Below a heading stands its text, so that a line at the foot of many pages is none.
            // Two letters of a file can have the same signature there.
            let often = |c: &Copy| {
                let pages = margins.pages(c.mark, false);
                pages >= MANY.0 && 3 * pages >= margins.marks.len()
            };
            let furniture = not_larger
                || low && copies().any(often)
                || number.is_some()
                || copies().any(|c| margins.pages(c.mark, true) >= margins.many())
                || copies().any(|c| margins.parted(c.mark) >= margins.many())
                || whole && copies().any(|c| c.row >= CHAPTER);
            return furniture.then_some(cue);
        }
        let own = number.is_some_and(|(own, value)| own && value == Some(page + 1));
        cue.leaves = Leaves::Named;
        (own && !only).then_some(cue)
    }

    /// A line that the file tags as pagination, or a page number, belongs to
    /// more than this page. What one page alone says is content, whatever the
    /// file calls it: a program writes the letterhead of a letter, the date of
    /// a form or the last text box of a slide as a header or a footer too. On
    /// the `only` page of a file nothing repeats, so all but the number of the
    /// page stays there: a number that the file tags, or that counts one page.
    fn shared(&self, margins: &Margins, page: usize, only: bool) -> Leaves {
        let text = self.text.trim();
        // The last line of a title can be a year, or a month.
        if year(text, page) && !margins.goes_on(self, page)
            || margins.issue(text, page) && !margins.shared(self, page)
        {
            return Leaves::Never;
        }
        if alone(text) || brief(text) {
            let number = value(text);
            let named = letters(text) > 1 && number.is_some();
            return if !only || named || number == Some(1) || self.marked() {
                Leaves::Always
            } else {
                Leaves::Never
            };
        }
        // A Roman number has no value here.
        let own = |n: Option<usize>| n.is_none_or(|n| n == page + 1);
        let own = self.numbered().is_some_and(|(last, n)| last && own(n));
        if !(own && !only || margins.shared(self, page)) {
            Leaves::Never
        } else if margins.titled(self, page) {
            Leaves::Whole
        } else {
            Leaves::Named
        }
    }

    /// Where each run stands in the text of the line.
    fn places(&self) -> impl Iterator<Item = Range<usize>> {
        let mut at = 0;
        self.spans.iter().map(move |s| {
            let rest = &self.text[at..];
            let start = at + rest.len() - rest.trim_start().len();
            at = start + s.text.trim().len();
            start..at
        })
    }

    /// Whether one number stands in it as that of a page does. Columns can
    /// have numbers for names.
    fn counted(&self, page: usize) -> bool {
        let numbers = || self.spans.iter().filter(|s| alone(s.text.trim())).count();
        self.paged(page) || self.folio(page).is_some_and(|f| f.apart) && numbers() < 2
    }

    /// Whether it shows the number of a page, and not one that can be of what
    /// the page says: "7", "Page 7", "Quay 7 / 32", "Quay - 7 -".
    fn paged(&self, page: usize) -> bool {
        // "#7" and "№ 7" are labels.
        let bare = |c: char| c.is_numeric() || c.is_whitespace() || "|/·•-–—".contains(c);
        let numbers = brief(&self.text) && self.text.chars().all(bare);
        let sure = |number: &str| {
            let signs = number.contains(['/', '-', '–', '—']) && number.chars().all(bare);
            signs || letters(number) > 1
        };
        let folio = || self.folio(page).filter(|f| f.apart);
        let named = |f: Folio| self.text.get(f.at).is_some_and(sure);
        numbers || alone(&self.text) || folio().is_some_and(named)
    }

    /// The page number at one end of the line, or alone between its cells. A
    /// year is none, unless it is the number of its page.
    fn folio(&self, page: usize) -> Option<Folio> {
        let (text, runs) = (self.text.as_str(), self.spans.as_slice());
        let last = runs.len().checked_sub(1)?;
        let number = |i: usize| {
            let text = runs[i].text.trim();
            let year = value(text).is_some_and(|n| (1900..2100).contains(&n) && n != page + 1);
            last > 0 && alone(text) && !year
        };
        let gap = |i: usize| {
            let (a, b) = (&runs[i].bbox, &runs[i + 1].bbox);
            b.x - (a.x + a.width) >= QUAD * self.size
        };
        let parted = parted(text);
        let (at, apart) = if let Some((at, _)) = phrase(text) {
            (at, true)
        } else if number(last) && (gap(last - 1) || !number(0) || !gap(0)) {
            let start = text.len() - runs[last].text.trim().len();
            (start..text.len(), gap(last - 1) || parted.is_some())
        } else if number(0) {
            (0..runs[0].text.trim().len(), gap(0) || parted.is_some())
        } else if let Some((_, at)) = parted {
            (at, true)
        } else {
            let mut inner = (1..last).filter(|&i| number(i) && gap(i - 1) && gap(i));
            let i = inner.next().filter(|_| inner.next().is_none())?;
            return Some(Folio {
                at: self.places().nth(i)?,
                rect: runs[i].bbox,
                apart: true,
            });
        };
        // The runs at this end that have it.
        let mut left = squeeze(text.get(at.clone())?).len();
        let mut rect: Option<Rect> = None;
        for i in 0..runs.len() {
            let run = runs[if at.start == 0 { i } else { last - i }];
            rect = Some(rect.map_or(run.bbox, |r| r.union(&run.bbox)));
            left = left.saturating_sub(squeeze(&run.text).len());
            if left == 0 {
                break;
            }
        }
        let rect = rect?;
        Some(Folio { at, rect, apart })
    }

    /// The words of each part of the line, as `spell` writes them: runs that a
    /// quad or more sets apart from the others. Without the page number, which
    /// stands apart where the numbers of the line are words, a `whole` one.
    fn parts(&self, page: usize, whole: bool) -> Vec<String> {
        let number = self.folio(page).filter(|f| f.apart || !whole);
        let number = number.map_or(0..0, |f| f.at);
        let mut parts: Vec<Range<usize>> = Vec::new();
        let mut right = f32::NEG_INFINITY;
        for (s, at) in self.spans.iter().zip(self.places()) {
            match parts.last_mut() {
                Some(part) if s.bbox.x - right < QUAD * self.size => part.end = at.end,
                _ => parts.push(at),
            }
            right = s.bbox.x + s.bbox.width;
        }
        let spelled = parts.into_iter().map(|part| {
            let cut = |at: usize| at.clamp(part.start, part.end);
            let mut words = String::new();
            spell(&mut words, &self.text[part.start..cut(number.start)]);
            spell(&mut words, &self.text[cut(number.end)..part.end]);
            words
        });
        spelled.filter(|w| !w.trim().is_empty()).collect()
    }

    /// What names the line, whatever its numbers: its words, or the words of
    /// each of its runs. Beside the page number, a date does.
    fn names(&self) -> Vec<Vec<String>> {
        let runs = |kind: fn(char) -> bool| -> Vec<String> {
            let runs = self.spans.iter().map(|s| s.text.as_str());
            let runs = runs.filter(|t| t.chars().filter(|&c| kind(c)).count() >= MIN_LETTERS);
            runs.map(|t| named(squeeze(t))).collect()
        };
        let words = runs(char::is_letter);
        let mut names = vec![vec![named(squeeze(&self.text))]];
        if words.is_empty() {
            names.extend(runs(char::is_numeric).into_iter().map(|run| vec![run]));
        } else {
            names.push(words);
        }
        names
    }

    /// The line is one piece, unlike the cells of a row.
    fn whole(&self) -> bool {
        self.spans.windows(2).all(|pair| {
            let (a, b) = (&pair[0].bbox, &pair[1].bbox);
            b.x - (a.x + a.width) < QUAD * self.size
        })
    }

    /// What each part says and where it stands: a quad or more parts them. With `blanks` several blanks of
    /// a run do too, as in the lists of a line printer.
    fn cells(&self, blanks: bool) -> impl Iterator<Item = (String, Rect)> {
        let mut cells: Vec<(String, Rect)> = Vec::new();
        for run in &self.spans {
            let words = match blanks {
                true => columns(run),
                false => vec![(run.text.trim().to_owned(), run.bbox)],
            };
            for (n, (words, area)) in words.into_iter().enumerate() {
                match cells.last_mut() {
                    Some(last) if n == 0 && area.x - last.1.right() < QUAD * self.size => {
                        last.0.push(' ');
                        last.0.push_str(&words);
                        last.1 = last.1.union(&area);
                    }
                    _ => cells.push((words, area)),
                }
            }
        }
        cells.into_iter()
    }

    /// The line has text on both sides of `x`.
    fn parted(&self, x: f32) -> bool {
        let boxes = || self.spans.iter().map(|s| &s.bbox);
        boxes().any(|b| b.x + b.width <= x + 1.) && boxes().any(|b| b.x >= x - 1.)
    }

    /// The line has a word.
    fn worded(&self) -> bool {
        letters(&self.text) >= MIN_LETTERS
    }

    /// The line has nothing but numbers, or is a page number.
    fn bare(&self) -> bool {
        !self.text.chars().any(char::is_alphabetic) || alone(self.text.trim())
    }
}

/// A page number at one end of a line.
struct Folio {
    /// Where it stands in the text of the line.
    at: Range<usize>,
    rect: Rect,
    /// It is set apart from the words of the line.
    apart: bool,
}

/// Whether a line of furniture leaves the text.
#[derive(Clone, Copy, PartialEq)]
enum Leaves {
    Always,
    /// The first copy leaves only if the text around says its words.
    Said,
    /// It leaves also after a line that says them with other numbers.
    Named,
    /// Its numbers are words too, and with other ones it is another line.
    Whole,
    Never,
}

/// What a line of furniture shows.
struct Cue {
    leaves: Leaves,
    /// A page close by has the line too, or the file says what it is.
    again: bool,
    /// Its number counts on from page to page.
    counts: bool,
    /// And it changes sides, as in a book.
    turns: bool,
    /// Many of the pages around have it.
    runs: bool,
    /// The file tags it, or a part of it, as pagination.
    said: bool,
    /// Its number stands as the number of a page does: alone, or apart from
    /// the words of the line.
    apart: bool,
}

impl Cue {
    /// More than one page close by, or than its own page number, shows it.
    fn proven(&self) -> bool {
        self.said || self.counts || self.runs
    }
}

/// Runs as lines, from the top: the box of the run with the most letters, and
/// the runs. A line stands where most of its letters stand. A taller run beside
/// it, such as a title in the next column or a large initial, joins the line
/// but does not draw the lines below it into the same line.
fn grouped<'a, T>(
    mut runs: Vec<&'a T>,
    place: impl Fn(&'a T) -> (Rect, &'a str),
) -> Vec<(Rect, Vec<&'a T>)> {
    // The top of each box, so that a raised sign comes before its line.
    let top = |run: &&'a T| {
        let r = place(run).0;
        r.y + r.height
    };
    runs.sort_by(|a, b| top(b).total_cmp(&top(a)));
    let mut lines: Vec<(Rect, usize, Vec<&T>)> = Vec::new();
    for run in runs {
        let (rect, text) = place(run);
        let letters = text.chars().filter(|c| c.is_letter_or_digit()).count();
        if let Some((core, most, line)) = lines.last_mut()
            && same_line(core, &rect)
        {
            if letters > *most {
                *core = rect;
                *most = letters;
            }
            line.push(run);
            continue;
        }
        lines.push((rect, letters, vec![run]));
    }
    lines.into_iter().map(|(core, _, l)| (core, l)).collect()
}

/// The horizontal lines of a page, from the top.
pub(super) fn rows<'a>(spans: impl IntoIterator<Item = &'a TextSpan>) -> Vec<Row<'a>> {
    let runs: Vec<&TextSpan> = spans
        .into_iter()
        .filter(|s| {
            let b = &s.bbox;
            !s.text.trim().is_empty()
                && s.rotation_degrees == 0.0
                && s.wmode == 0
                && s.font_size.is_finite()
                && s.font_size > 0.
                && [b.x, b.y, b.width, b.height].iter().all(|v| v.is_finite())
                && b.height > 0.
        })
        .collect();
    let lines = grouped(runs, |s| (s.bbox, s.text.as_str()));
    let mut rows: Vec<Row> = lines.into_iter().filter_map(|l| Row::of(l.1)).collect();
    rows.sort_by(|a, b| b.y.total_cmp(&a.y));
    rows
}

/// The distance from one line of the text to the next: the median over the
/// lines of the body size, each to the next line below that shares some of
/// its width, so that columns side by side do not halve it.
fn pitch(rows: &[Row], body: f32) -> f32 {
    let text = |r: &Row| (r.size - body).abs() <= 0.15 * body;
    let mut steps = Vec::new();
    for (i, a) in rows.iter().enumerate().filter(|(_, r)| text(r)) {
        let below = rows[i + 1..]
            .iter()
            .take(8)
            .find(|b| b.rect.x < a.rect.x + a.rect.width && b.rect.x + b.rect.width > a.rect.x);
        if let Some(b) = below.filter(|b| text(b)) {
            let step = a.y - b.y;
            if step > 0.6 * body && step < 3. * body {
                steps.push(step);
            }
        }
    }
    if steps.is_empty() {
        return 1.2 * body;
    }
    steps.sort_by(f32::total_cmp);
    steps[steps.len() / 2]
}

/// The lines at one edge that leave the text, from the edge inwards, while
/// every line stands in the band and shows what furniture shows. One of them
/// has the page number: a second number that counts on inside a line is one of
/// the text, as of an item on each page. Space parts the last of them from the
/// text, which must follow, unless it is the page number alone. A line between
/// columns that runs from one of them into the text makes it a row of a table,
/// `joined` to the next: tables repeat their first row on each page. A line can
/// also stand right beside the text if its page number, apart from its words,
/// counts on, or if it is `known` by the other pages.
fn edge<'a>(
    rows: &[Row<'a>],
    order: &[usize],
    pitch: f32,
    depth: impl Fn(&Row<'a>) -> f32,
    cue: impl Fn(&Row<'a>) -> Option<Cue>,
    joined: impl Fn(&Row<'a>, &Row<'a>, bool) -> bool,
    known: impl Fn(&Row<'a>, &Row<'a>) -> bool,
) -> Vec<(usize, Cue)> {
    let mut run: Vec<(usize, Cue)> = Vec::new();
    let (mut alone, mut counted) = (0, false);
    for &i in order.iter().take(MAX_LINES) {
        let row = &rows[i];
        let Some(cue) = cue(row) else {
            break;
        };
        alone += usize::from(!cue.again);
        if depth(row) > if cue.proven() { DEEP } else { BAND }
            || alone > FEW
            || run.len() >= FEW && !(cue.runs || cue.said)
            || counted && cue.counts && !cue.apart
        {
            break;
        }
        counted |= cue.counts;
        run.push((i, cue));
    }
    let step = |a: usize, b: usize| (rows[a].y - rows[b].y).abs();
    while let Some((last, cue)) = run.last() {
        let row = &rows[*last];
        let inner = order.get(run.len());
        // The last line of such a row can have the words of one cell alone. No
        // number counts on in it from page to page.
        let first = |i: &usize| {
            run.iter()
                .position(|(r, cue)| !cue.counts && joined(&rows[*r], &rows[*i], r == last))
        };
        if let Some(first) = inner.and_then(first) {
            run.truncate(first);
            continue;
        }
        // A page can have nothing below its head that can be read.
        if cue.counts && (cue.apart || inner.is_none())
            || cue.again && inner.is_some_and(|&next| known(row, &rows[next]))
        {
            break;
        }
        // An axis or a column of a table has the same number on two pages, a
        // date in the margin stands on most of them and apart from the text.
        let shows = !cue.again || cue.counts || cue.said || row.worded();
        let next = inner.filter(|_| shows || cue.runs);
        if next.is_some_and(|&next| {
            let gap = step(*last, next);
            if gap > APART * pitch {
                return true;
            }
            // Lines can stand further apart in the text than in its running
            // head. The header row of a table has cells and stands close to
            // its rows, however far apart these stand. What stands over a
            // larger title is no line of a text, nor is a line without cells
            // that runs on in larger letters than the text below it.
            let own = LEADING * row.size;
            let small = row.size <= TITLE * rows[next].size;
            let close = |pair: &&[(usize, Cue)]| step(pair[0].0, pair[1].0) <= APART * own;
            let mut block = run.windows(2).rev().take_while(close);
            let large = row.size > NOT_LARGER * rows[next].size
                && row.whole()
                && block.all(|pair| rows[pair[0].0].whole());
            let near = match run.len().checked_sub(2) {
                Some(k) => APART * own.max(step(run[k].0, *last)),
                None if small => APART * own,
                None => (APART * own).max(FURTHER * pitch),
            };
            let clear = cue.runs && large || gap > near;
            shows && cue.again && (row.whole() || cue.counts) && clear
        }) {
            break;
        }
        run.pop();
    }
    run
}

/// A line in the margin of a page as the running header pass saw it.
struct Mark {
    y: f32,
    /// The height of its main text.
    tall: f32,
    x0: f32,
    x1: f32,
    key: String,
    /// Its words and numbers, each apart.
    words: Vec<String>,
    /// The same with its parts in the order of their letters, if it has several. The left and the right
    /// page of a book show them the other way round.
    turned: Vec<String>,
    /// The letters and digits of each of these parts.
    parts: Vec<String>,
    /// Its words with the number at one end of it moved to the other one, however close it stands.
    moved: Vec<String>,
    /// A number at one end of it stands apart from the words, as that of a page.
    apart: bool,
}

impl Mark {
    /// Whether the line has a number that is `by` away from this one.
    fn has(&self, number: usize, by: usize) -> bool {
        let steps = |word: &String| word.parse().map(|n: usize| n.abs_diff(number));
        self.words.iter().any(|word| steps(word) == Ok(by))
    }

    /// Words without a place.
    fn of(words: Vec<String>) -> Self {
        Self {
            y: 0.,
            tall: 0.,
            x0: 0.,
            x1: 0.,
            key: words.concat(),
            words,
            turned: Vec::new(),
            parts: Vec::new(),
            moved: Vec::new(),
            apart: false,
        }
    }

    /// The line of a page that stands where this mark stands.
    fn under(&self, row: &Row) -> bool {
        (self.y - row.y).abs() <= PLACE
            && self.x0 < row.rect.x + row.rect.width + PLACE
            && self.x1 > row.rect.x - PLACE
    }

    /// Whether another page, so many pages away, has the parts of the line in another order, and whether a
    /// number in them counts on then.
    fn mirrors(&self, other: &Mark, distance: usize) -> Option<bool> {
        let (a, b) = (&self.turned, &other.turned);
        let wide = |m: &Mark| m.x1 - m.x0;
        let there = self.aligned(other) || (wide(self) - wide(other)).abs() <= PLACE;
        let alike = !a.is_empty() && there && same_words(a, b, distance);
        let moved =
            || !self.moved.is_empty() && there && same_words(&self.moved, &other.words, distance);
        alike.then(|| a != b).or_else(|| moved().then_some(true))
    }

    fn aligned(&self, other: &Mark) -> bool {
        (self.x0 - other.x0).abs() <= PLACE
            || (self.x1 - other.x1).abs() <= PLACE
            || (self.x0 + self.x1 - other.x0 - other.x1).abs() <= 2. * PLACE
    }
}

/// The lines of the runs in the margins of one page.
fn marks_of(runs: &[(Rect, String)]) -> Vec<Mark> {
    let runs: Vec<&(Rect, String)> = runs
        .iter()
        .filter(|(b, t)| {
            [b.x, b.y, b.width, b.height].iter().all(|v| v.is_finite()) && !t.trim().is_empty()
        })
        .take(MAX_ROWS)
        .collect();
    let mut lines = grouped(runs, |r| (r.0, r.1.as_str()));
    let mark = |(core, mut line): (Rect, Vec<&(Rect, String)>)| {
        line.sort_by(|a, b| a.0.x.total_cmp(&b.0.x));
        let text: Vec<&str> = line.iter().map(|r| r.1.as_str()).collect();
        let far = |at: usize| {
            let (a, b) = (&line[at].0, &line[at + 1].0);
            b.x - (a.x + a.width) >= QUAD * core.height
        };
        let last = line.len() - 1;
        let said = text.join(" ");
        let apart = parted(&said).is_some()
            || last > 0 && (alone(text[0]) && far(0) || alone(text[last]) && far(last - 1));
        let shown = untimed(&said);
        let mut parts: Vec<String> = Vec::new();
        if (0..last).any(far) {
            for (at, run) in text.iter().enumerate() {
                match parts.last_mut().filter(|_| !far(at - 1)) {
                    Some(part) => {
                        part.push(' ');
                        part.push_str(run);
                    }
                    None => parts.push((*run).to_owned()),
                }
            }
            if matches!(shown, Cow::Owned(_)) {
                let parted = parts.iter_mut();
                parted.for_each(|part| *part = TIME.replace_all(part, " ").into_owned());
            }
            parts.sort_by_cached_key(|part| named(squeeze(part)));
        }
        let ends = (alone(text[0]), alone(text[last]));
        let moved = match ends {
            _ if last == 0 => Vec::new(),
            (true, false) => words(&format!("{} {}", text[1..].join(" "), text[0])),
            (false, true) => words(&format!("{} {}", text[last], text[..last].join(" "))),
            _ => Vec::new(),
        };
        Mark {
            apart,
            y: core.y,
            tall: core.height,
            x0: line.iter().map(|r| r.0.x).fold(f32::INFINITY, f32::min),
            x1: line
                .iter()
                .map(|r| r.0.x + r.0.width)
                .fold(f32::NEG_INFINITY, f32::max),
            key: squeeze(&shown),
            words: words(&shown),
            turned: parts.iter().flat_map(|part| words(part)).collect(),
            parts: parts.iter().map(|part| squeeze(part)).collect(),
            moved,
        }
    };
    if lines.len() > 2 * MAX_MARKS {
        lines.drain(MAX_MARKS..lines.len() - MAX_MARKS);
    }
    lines
        .into_iter()
        .map(mark)
        .filter(|m| !m.key.is_empty())
        .collect()
}

/// The lines of a block of code, without its fences.
fn coded(text: &str) -> Option<&str> {
    let lines = text.strip_prefix("```\n")?.strip_suffix("\n```")?;
    let fence = |line: &str| line.trim_start().starts_with("```");
    (!lines.lines().any(fence)).then_some(lines)
}

/// What is left of these lines, between fences.
fn fenced(lines: String) -> String {
    match lines.trim().is_empty() {
        true => lines,
        false => format!("```\n{lines}\n```"),
    }
}

/// The words and the numbers of a line, in lower case, each apart.
fn words(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut last: Option<bool> = None;
    for c in text.chars().map(western) {
        let digit = c.is_ascii_digit();
        if !(digit || c.is_letter_or_digit()) {
            last = None;
            continue;
        }
        match out.last_mut() {
            Some(word) if last == Some(digit) => word.extend(c.to_lowercase()),
            _ => out.push(c.to_lowercase().collect()),
        }
        last = Some(digit);
    }
    out
}

fn letters(text: &str) -> usize {
    text.chars().filter(|c| c.is_letter()).count()
}

/// One or two numbers without a word are a page number too, as "2* 19" where
/// the sheet has its number. A year or three numbers are a date.
fn brief(text: &str) -> bool {
    let numbers = text.split(|c: char| !c.is_numeric());
    let mut numbers = numbers.filter(|n| !n.is_empty());
    let year = |n: &str| lone(n).is_some_and(|n| (1900..2100).contains(&n));
    let short = |n: &str| n.chars().count() < 5 && !year(n);
    letters(text) == 0 && numbers.by_ref().take(2).all(short) && numbers.next().is_none()
}

/// The words of a run that two blanks or more part, each with its place.
fn columns(run: &TextSpan) -> Vec<(String, Rect)> {
    let (text, b) = (run.text.as_str(), run.bbox);
    if !text.trim().contains("  ") {
        return vec![(text.trim().to_owned(), b)];
    }
    let letter = b.width / text.chars().count() as f32;
    let mut cells: Vec<(String, Rect)> = Vec::new();
    let mut blanks = 2;
    for (i, c) in text.chars().enumerate() {
        if c.is_whitespace() {
            blanks += 1;
            continue;
        }
        let x = b.x + letter * i as f32;
        match cells.last_mut().filter(|_| blanks < 2) {
            Some((words, area)) => {
                words.extend((blanks == 1).then_some(' '));
                words.push(c);
                area.width = x + letter - area.x;
            }
            None => cells.push((c.to_string(), Rect::new(x, b.y, letter, b.height))),
        }
        blanks = 0;
    }
    cells
}

/// A cell with nothing but a number and the signs of money.
fn amount(text: &str) -> bool {
    let number = |c: char| c.is_numeric() || c.is_whitespace() || ".,'’()+-–−%$€£¥".contains(c);
    text.contains(char::is_numeric) && text.chars().all(number)
}

/// A line with nothing but a year, unless that is the number of its page.
fn year(text: &str, page: usize) -> bool {
    lone(text).is_some_and(|n| (1900..2100).contains(&n) && n != page + 1)
}

/// The letters of a key, or its numbers when it has no letter.
fn named(key: String) -> String {
    let letters: String = key.chars().filter(|c| !c.is_numeric()).collect();
    if letters.is_empty() { key } else { letters }
}

/// Write the words and numbers of a text in lower case, each between single
/// spaces. Chinese and Japanese put none between them, so each sign is a word.
fn spell(out: &mut String, text: &str) {
    let space = |out: &mut String| {
        if !out.ends_with(' ') {
            out.push(' ');
        }
    };
    space(out);
    for c in text.chars().map(western) {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            continue;
        }
        let sign = cjk(c);
        if sign || !c.is_letter_or_digit() {
            space(out);
        }
        if c.is_letter_or_digit() {
            super::pdf_evidence::lower(out, c);
        }
        if sign {
            space(out);
        }
    }
    space(out);
}

/// The words of lines, as `spell` writes them.
fn spelled<'a>(rows: impl Iterator<Item = &'a Row<'a>>) -> String {
    let mut words = String::new();
    rows.for_each(|row| spell(&mut words, &row.text));
    words
}

/// Two lines that say the same words, but for one number that counts on by
/// `distance`, not a year. Word by word, a page number stays apart from the
/// number before it, as the number of an article, also where it gains a
/// digit and the two would join into numbers that do not count on. A sheet
/// with two pages of a book has two numbers, one after the other, and both
/// count on by twice as much.
fn same_words(a: &[String], b: &[String], distance: usize) -> bool {
    let year = |v| (1900..2100).contains(&v);
    let steps = |x: u128, y: u128, pages: usize| x.abs_diff(y) == (pages * distance) as u128;
    let mut changed: Vec<(u128, u128)> = Vec::new();
    let same = a.len() == b.len()
        && a.iter().zip(b).filter(|(x, y)| x != y).all(|(x, y)| {
            let (Ok(x), Ok(y)) = (x.parse(), y.parse()) else {
                return false;
            };
            changed.push((x, y));
            changed.len() <= 2 && !(year(x) && year(y))
        });
    same && match changed[..] {
        [(x, y), (u, v)] => {
            x.abs_diff(u) == 1 && y.abs_diff(v) == 1 && steps(x, y, 2) && steps(u, v, 2)
        }
        [(x, y)] => steps(x, y, 1),
        _ => true,
    }
}

/// How the number of a line goes on from one page to a later one.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Step {
    Stays,
    /// By as many as there are pages.
    Counts,
    /// The same backwards, as in a volume that is read from right to left.
    Back,
    /// By fewer, as that of a slide that is shown in steps.
    Slow,
    Other,
}

/// The number of a page is another one on the next page. One that goes with the
/// pages on no more than half of the steps is one of the words of its line.
fn of_words(steps: &[Step]) -> bool {
    let many = |step: Step| steps.iter().filter(|s| **s == step).count();
    2 * many(Step::Counts).max(many(Step::Back)) <= steps.len()
}

/// The date and the time to the second at which a program printed or set a page.
static DATE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(?:\d{4}[-./]\d{1,2}[-./]\d{1,2}|\d{1,2}[-./]\d{1,2}[-./]\d{2,4})\b").unwrap()
});
static TIME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b\d{1,2}:\d{2}:\d{2}\b").unwrap());

/// A text without the time to the second beside a date: the next page was printed a moment later.
fn untimed(text: &str) -> Cow<'_, str> {
    if timed(text) && DATE.is_match(text) {
        TIME.replace_all(text, " ")
    } else {
        text.into()
    }
}

/// Whether a text has a time of day, "10:31".
fn timed(text: &str) -> bool {
    let mut four = text.as_bytes().windows(4);
    four.any(|b| b[1] == b':' && [b[0], b[2], b[3]].iter().all(u8::is_ascii_digit))
}

/// The step between two lines with the same words, `pages` apart.
fn step(early: &Mark, late: &Mark, pages: usize) -> Option<Step> {
    if early.key == late.key {
        return Some(Step::Stays);
    }
    // The number can be joined to another one, or printed in pieces.
    let joined = same_running(&early.key, &late.key, pages);
    let turned = || {
        let both = !early.turned.is_empty() && !late.turned.is_empty();
        both.then(|| step_of(&early.turned, &late.turned, pages, false))?
    };
    step_of(&early.words, &late.words, pages, joined).or_else(turned)
}

/// The same between the words of two lines, whose number counts on if it is `joined`.
fn step_of(early: &[String], late: &[String], pages: usize, joined: bool) -> Option<Step> {
    if early == late {
        return Some(Step::Stays);
    }
    let number = |word: &String| word.parse::<u64>().ok();
    let changed = early.iter().zip(late).filter(|(a, b)| a != b);
    let changed = changed.map(|(a, b)| number(a).zip(number(b)));
    let first = changed.clone().next().flatten();
    if joined || same_words(early, late, pages) {
        let falls = first.is_some_and(|(a, b)| b < a);
        return Some(if falls { Step::Back } else { Step::Counts });
    }
    let changed: Option<Vec<(u64, u64)>> = changed.collect();
    let changed = changed.filter(|_| early.len() == late.len())?;
    let rises = |(a, b): &(u64, u64)| b.checked_sub(*a).map(|n| n.cmp(&(pages as u64)));
    let rises: Option<Vec<Ordering>> = changed.iter().map(rises).collect();
    // The time of the print can stand beside the number of the page.
    Some(match rises.as_deref() {
        Some(rises) if rises.contains(&Ordering::Equal) => Step::Counts,
        Some([Ordering::Less]) => Step::Slow,
        _ => Step::Other,
    })
}

/// The lines in the margins of every page, and those that the file tags as
/// pagination, each page read once.
pub(super) struct Margins {
    runs: BandRuns,
    marks: Vec<OnceLock<Vec<Mark>>>,
    /// On how many pages a line stands, by its key and its place, and the
    /// same for keys without their digits.
    pages: OnceLock<[QuickMap<(String, i32), usize>; 2]>,
    /// The same for the parts of the lines that have several.
    parts: OnceLock<QuickMap<(String, i32), usize>>,
    /// The words of their lines and of each run, and how tall they stand on
    /// the page with the tallest of them and on the others.
    words: OnceLock<HashMap<String, Tallest>>,
    stands: OnceLock<standing::Places>,
}

impl Margins {
    pub fn new(runs: BandRuns) -> Self {
        let marks = runs.iter().map(|_| OnceLock::new()).collect();
        Self {
            runs,
            marks,
            pages: OnceLock::new(),
            parts: OnceLock::new(),
            words: OnceLock::new(),
            stands: OnceLock::new(),
        }
    }

    fn page(&self, page: usize) -> Option<&[Mark]> {
        let marks = self.marks.get(page)?;
        Some(marks.get_or_init(|| self.runs.get(page).map_or_else(Vec::new, |r| marks_of(r))))
    }

    /// A lone number of four digits and more is a measure of a plan or an
    /// amount, unless it is that of its page or one close by counts on.
    fn odd(&self, text: &str, page: usize) -> bool {
        let number = lone(text).filter(|&n| n >= 1000 && n != page + 1);
        number.is_some_and(|n| !self.counts_on(n, page)) || self.issue(text, page)
    }

    /// So is a number with the count of another file: "05/2021" is a month,
    /// and "1540/2014" a law.
    fn issue(&self, text: &str, page: usize) -> bool {
        let count = text.trim().split_once('/');
        let count = count.and_then(|(number, all)| Some((lone(number)?, lone(all)?)));
        count.is_some_and(|(number, all)| {
            let pages = self.marks.len();
            let known = pages > FEW || (1900..2100).contains(&all);
            let same = |word: &String| word.parse() == Ok(all);
            let next = |m: &Mark, by: usize| m.words.iter().any(same) && m.has(number, by);
            known && all != pages && number != page + 1 && !self.around(page, next)
        })
    }

    /// Whether a page close by has the number that is this one there.
    fn counts_on(&self, number: usize, page: usize) -> bool {
        self.around(page, |m, by| m.has(number, by))
    }

    /// Whether a line of a page close by is so, with the way to that page.
    fn around(&self, page: usize, so: impl Fn(&Mark, usize) -> bool) -> bool {
        let mut around = page.saturating_sub(AROUND)..=page + AROUND;
        around.any(|j| {
            let marks = self.page(j).filter(|_| j != page).unwrap_or_default();
            marks.iter().any(|m| so(m, page.abs_diff(j)))
        })
    }

    /// Whether a page close by has this lone number in its place, or one that
    /// counts on from it.
    fn goes_on(&self, row: &Row, page: usize) -> bool {
        let Some(number) = lone(&row.text) else {
            return false;
        };
        let mut around = page.saturating_sub(AROUND)..=page + AROUND;
        around.any(|j| {
            let next = |m: &Mark| {
                let steps = m.key.parse().map(|n: usize| n.abs_diff(number));
                steps.is_ok_and(|n| n == 0 || n == page.abs_diff(j))
            };
            let there = |m: &&Mark| m.under(row) && (m.x0 - row.rect.x).abs() <= PLACE;
            let marks = self.page(j).filter(|_| j != page).unwrap_or_default();
            marks.iter().filter(there).any(next)
        })
    }

    /// The pages on which this line stands in its place, or with other
    /// numbers when it need not be `exact`. All pages are looked at once, when
    /// the first line asks.
    fn pages(&self, mark: &Mark, exact: bool) -> usize {
        let place = |m: &Mark| (m.y / PLACE).floor() as i32;
        let key = |m: &Mark, exact: bool| -> String {
            let kept = m.key.chars().filter(|c| exact || !c.is_ascii_digit());
            kept.collect()
        };
        let pages = self.pages.get_or_init(|| {
            [true, false].map(|exact| {
                let mut pages: QuickMap<(String, i32), usize> = QuickMap::default();
                for page in 0..self.marks.len() {
                    let marks = self.page(page).unwrap_or_default();
                    let own: QuickSet<_> =
                        marks.iter().map(|m| (key(m, exact), place(m))).collect();
                    for line in own {
                        *pages.entry(line).or_default() += 1;
                    }
                }
                pages
            })
        });
        let (at, key) = (place(mark), key(mark, exact));
        let near = (at.saturating_sub(1)..=at.saturating_add(1)).map(|at| (key.clone(), at));
        near.filter_map(|at| pages[usize::from(!exact)].get(&at))
            .sum()
    }

    /// The most pages that have one of the parts of this line at its height: beside the title of a journal
    /// stands that of the article.
    fn parted(&self, mark: &Mark) -> usize {
        let place = |m: &Mark| (m.y / PLACE).floor() as i32;
        let pages = self.parts.get_or_init(|| {
            let mut pages: QuickMap<(String, i32), usize> = QuickMap::default();
            for page in 0..self.marks.len() {
                let marks = self.page(page).unwrap_or_default();
                let parts = marks
                    .iter()
                    .flat_map(|m| m.parts.iter().map(|part| (part.clone(), place(m))));
                for part in parts.collect::<HashSet<_>>() {
                    *pages.entry(part).or_default() += 1;
                }
            }
            pages
        });
        let at = place(mark);
        let on = |part: &String| -> usize {
            let near = (at.saturating_sub(1)..=at.saturating_add(1)).map(|at| (part.clone(), at));
            near.filter_map(|at| pages.get(&at)).sum()
        };
        let parts = mark
            .parts
            .iter()
            .filter(|part| letters(part) >= MIN_LETTERS);
        parts.map(on).max().unwrap_or_default()
    }

    /// Whether pages close by have a part of this line at its height, as the labels of a form stand at the
    /// same place on each of them, with other words beside them.
    fn labels(&self, row: &Row, page: usize) -> bool {
        let own = self.page(page).unwrap_or_default().iter();
        let own: HashSet<&String> = own
            .filter(|m| m.under(row))
            .flat_map(|m| &m.parts)
            .collect();
        let named = |part: &String| letters(part) >= MIN_LETTERS && own.contains(part);
        let around = page.saturating_sub(AROUND)..=page.saturating_add(AROUND);
        let mut pages = around.filter(|&j| {
            let marks = self.page(j).filter(|_| j != page).unwrap_or_default();
            let mut there = marks.iter().filter(|m| (m.y - row.y).abs() <= PLACE);
            there.any(|m| m.parts.iter().any(named))
        });
        pages.nth(1).is_some()
    }

    /// Whether the lowest line of page `page` is its number, wherever the text above it ends. The lowest
    /// lines of pages close by are numbers too then, at one place across the sheet, and two of them count
    /// on from it, page by page or, where a page takes two sheets, one after the other.
    fn ends(&self, row: &Row, page: usize) -> bool {
        let last = |j: usize| self.page(j)?.iter().min_by(|a, b| a.y.total_cmp(&b.y));
        let number = |m: &Mark| {
            let words = m.words.join(" ");
            alone(&words).then(|| value(&words))?
        };
        let own = last(page).filter(|m| m.under(row));
        let Some((own, n)) = own.and_then(|m| Some((m, number(m)?))) else {
            return false;
        };
        let near = |j: usize| Some((j, last(j).filter(|m| m.aligned(own)).and_then(number)?));
        let goes_on = |&(k, (j, m)): &(usize, (usize, usize))| {
            let by = if j < page {
                n.checked_sub(m)
            } else {
                m.checked_sub(n)
            };
            by.is_some_and(|by| by == page.abs_diff(j) || by == k + 1)
        };
        let count = |pages: &mut dyn Iterator<Item = usize>| {
            let numbers = pages.filter_map(near).enumerate().take(FEW);
            numbers.take_while(goes_on).count()
        };
        let before = count(&mut (page.saturating_sub(AROUND)..page).rev());
        before + count(&mut (page + 1..=page + AROUND)) >= FEW
    }

    /// More than one page has the words of a line, perhaps with other numbers
    /// and in another place: a footer set by hand moves from slide to slide.
    /// Beside it, the line can have a number or a name of its page, so that
    /// its runs count one by one too. A title that other pages have in small
    /// letters alone is not theirs. All pages are read once, when the first
    /// line asks.
    fn shared(&self, row: &Row, page: usize) -> bool {
        let pages = self.words.get_or_init(|| {
            let mut pages: HashMap<String, Tallest> = HashMap::new();
            for (page, runs) in self.runs.iter().enumerate() {
                let lines = self.page(page).unwrap_or_default();
                let lines = lines.iter().map(|m| (m.key.clone(), m.tall));
                let runs = runs.iter().map(|r| (squeeze(&r.1), r.0.height));
                for (key, tall) in lines.chain(runs) {
                    pages.entry(named(key)).or_default().see(page, tall);
                }
            }
            pages
        });
        let copied = |key: &String| {
            let copy = pages.get(key).map_or(0., |t| t.beside(page));
            copy > 0. && row.tall <= LARGER * copy
        };
        row.names().iter().any(|keys| keys.iter().all(copied))
    }

    /// How the numbers of a line go on over the pages around that have its words,
    /// but for the number of the page, which stands at `folio`. None if the line
    /// has no other one.
    fn steps(&self, row: &Row, page: usize, folio: Range<usize>) -> Option<Vec<Step>> {
        let digit = |word: &&String| word.starts_with(|c: char| c.is_ascii_digit());
        let number = words(&row.text[folio.clone()]);
        let all = words(&untimed(&row.text));
        // A line of page `j` without the number of that page.
        let without = |line: &[String], j: usize| {
            let mut words = line.to_vec();
            let pages = j as i64 - page as i64;
            for n in number.iter().filter(digit) {
                let n: i64 = n.parse().ok()?;
                let same = |n: i64| words.iter().position(|w| w.parse() == Ok(n));
                let next = same(n.saturating_add(pages)).or_else(|| same(n));
                words.remove(next.or_else(|| same(n.saturating_sub(pages)))?);
            }
            Some(Mark::of(words))
        };
        let own = without(&all, page)?;
        // The word for a page says what its number is.
        let mut pairs = own.words.windows(2);
        if !own.words.iter().any(|w| digit(&w)) || pairs.any(|w| alone(&w.join(" "))) {
            return None;
        }
        let alike = |j: usize| {
            if j == page {
                return Some((j, without(&all, j)?));
            }
            let marks = self.page(j)?.iter().filter(|o| {
                let [a, b] = [&o.words, &all].map(|line| line.iter().filter(|w| !digit(w)));
                a.eq(b)
            });
            let steps = marks.filter_map(|o| {
                let o = without(&o.words, j)?;
                let step = match j < page {
                    true => step(&o, &own, page - j),
                    false => step(&own, &o, j - page),
                };
                Some((step?, o))
            });
            steps.min_by_key(|(step, _)| *step).map(|(_, o)| (j, o))
        };
        let around = page.saturating_sub(AROUND)..=page.saturating_add(AROUND);
        let lines: Vec<(usize, Mark)> = around.filter_map(alike).collect();
        let steps = lines.windows(2).map(|pair| {
            let [(i, a), (j, b)] = [&pair[0], &pair[1]];
            step(a, b, j - i).unwrap_or(Step::Other)
        });
        Some(steps.collect())
    }

    /// Whether the numbers of a line that the file tags are some of its words,
    /// as in "Attachment 2": another page has the same ones, or the page shows
    /// its own number apart from them.
    fn titled(&self, row: &Row, page: usize) -> bool {
        let all = words(&row.text);
        let folio = row.folio(page).filter(|f| f.apart);
        let beside = folio.and_then(|f| self.steps(row, page, f.at));
        let beside = beside.filter(|steps| !steps.is_empty());
        let lone = |m: &Mark| alone(&m.key) && !m.words.iter().any(|w| all.contains(w));
        let marks = self.page(page).unwrap_or_default();
        let shown = beside.is_some() || marks.iter().any(lone);
        let steps = beside.or_else(|| self.steps(row, page, 0..0));
        steps.is_some_and(|steps| {
            let stays = steps.iter().filter(|s| **s == Step::Stays).count();
            // The same number on all of them makes no other line, nor does the
            // time of the print.
            let other = steps.is_empty() || stays < steps.len();
            other && (shown || stays > 0) && of_words(&steps) && !timed(&row.text)
        })
    }

    /// The pages that a line larger than the text must stand on.
    fn many(&self) -> usize {
        MANY.0
            .max((MANY.1 * self.marks.len() as f32).ceil() as usize)
    }
}

/// The height of the tallest copy of a line, its page, and the height of the
/// tallest copy on any other page.
#[derive(Default)]
struct Tallest {
    page: usize,
    tall: f32,
    other: f32,
}

impl Tallest {
    fn see(&mut self, page: usize, tall: f32) {
        if page == self.page {
            self.tall = self.tall.max(tall);
        } else if tall > self.tall {
            (self.page, self.tall, self.other) = (page, tall, self.tall);
        } else {
            self.other = self.other.max(tall);
        }
    }

    /// The tallest copy that another page has.
    fn beside(&self, page: usize) -> f32 {
        if page == self.page {
            self.other
        } else {
            self.tall
        }
    }
}

/// A line in the margins of a page that a page close by repeats.
struct Copy<'a> {
    mark: &'a Mark,
    /// A page before repeats it.
    before: bool,
    /// The same but for a page number that counts on.
    counts: bool,
    /// Many of the pages around have it.
    runs: bool,
    /// Of the pages around, as many as have it or more have text of their own
    /// at its height.
    text: bool,
    /// Its number goes neither with the pages nor with a part.
    label: bool,
    /// The page shows another one as its own.
    beside: bool,
    /// Its number stands at the other end on a page close by.
    turns: bool,
    /// So many pages have it one after the other, or every second one.
    row: usize,
}

/// Titles, captions and labels have numbers too, "Rule 8", and stand in one
/// place. The number of a page counts on from page to page, and that of a part
/// stays for some pages in a row. The `steps` are those from each page that has
/// the words of the line to the next one, `at` of them before this page, and
/// `dense` if most pages have them. Where the page shows another number as its
/// own, one that counts on does so by chance.
fn labelled(steps: &[Step], at: usize, dense: bool, other: bool) -> bool {
    let many = |step: Step| steps.iter().filter(|s| **s == step).count();
    let on = match many(Step::Back) > many(Step::Counts) {
        true => Step::Back,
        false => Step::Counts,
    };
    let (next, slow) = match other {
        true => (0, 0),
        false => (many(on), if dense { many(Step::Slow) } else { 0 }),
    };
    let others = steps.len() - many(Step::Stays) - next - slow;
    let (ahead, behind) = steps.split_at(at);
    let row = |step: Step| {
        let ahead = ahead.iter().rev().take_while(|s| **s == step).count();
        ahead + behind.iter().take_while(|s| **s == step).count()
    };
    let part = row(Step::Stays) >= FEW || !other && row(on) > FEW;
    many(on) > 0 && others > 0 && next < 2 * others && !part
}

/// The lines in the margins of a page that a page close by repeats in the
/// same place, the same but for a page number that counts on. Two pages can
/// begin or end with the same line of the text too, as with the place for a
/// signature or the title of the next item. The text of other pages stands at
/// this height then, close to its next line, `near` at most; where a running
/// line stands, they have one or nothing.
fn repeated<'a>(
    margins: &'a Margins,
    page: usize,
    headings: &[&Row],
    middle: f32,
    near: f32,
) -> Vec<Copy<'a>> {
    let own = margins.page(page).unwrap_or_default();
    if own.is_empty() {
        return Vec::new();
    }
    let around: Vec<(usize, &[Mark])> = (page.saturating_sub(AROUND)..=page.saturating_add(AROUND))
        .filter(|&j| j != page)
        .filter_map(|j| Some((j, margins.page(j)?)))
        .collect();
    // The numbers that count on, each with its line.
    let numbers = OnceCell::new();
    let count = || -> Vec<(&Mark, u64)> {
        let next = |m: &Mark, o: &Mark, pages: usize| {
            let mut changed = m.words.iter().zip(&o.words).filter(|(a, b)| a != b);
            let (a, b) = changed.next()?;
            let (a, b): (u64, u64) = (a.parse().ok()?, b.parse().ok()?);
            let one = changed.next().is_none() && m.words.len() == o.words.len();
            (one && a.abs_diff(b) == pages as u64).then_some(a)
        };
        let number = |m: &'a Mark| {
            let there = |o: &&Mark| (o.y - m.y).abs() <= PLACE && o.aligned(m);
            let mut pages = around.iter().flat_map(|&(j, marks)| {
                let there = marks.iter().filter(there);
                there.map(move |o| (page.abs_diff(j), o))
            });
            Some((m, pages.find_map(|(pages, o)| next(m, o, pages))?))
        };
        own.iter().filter_map(number).collect()
    };
    let find = |mark: &'a Mark| {
        let heading = headings.iter().any(|r| mark.under(r));
        // The same line on another page, and whether its number counts on.
        let there = |o: &Mark| {
            mark.tall <= LARGER * o.tall && (o.y - mark.y).abs() <= PLACE && o.aligned(mark)
        };
        let same = |distance: usize, o: &Mark| {
            if !there(o) {
                return None;
            }
            if o.key == mark.key {
                return Some(false);
            }
            (!heading
                && (same_running(&o.key, &mark.key, distance)
                    || same_words(&o.words, &mark.words, distance)))
            .then_some(true)
        };
        // The same with its parts in another order.
        let turned = |distance: usize, o: &Mark| {
            let level = mark.tall <= LARGER * o.tall && (o.y - mark.y).abs() <= PLACE;
            let counts = level.then(|| mark.mirrors(o, distance)).flatten();
            counts.filter(|counts| !(heading && *counts))
        };
        // The lines around with the same words, one for each page, and how the
        // number goes on between them.
        let series = || {
            let alike = |&(j, marks): &(usize, &'a [Mark])| {
                let step = |o: &Mark| match j < page {
                    true => step(o, mark, page - j),
                    false => step(mark, o, j - page),
                };
                let there = marks.iter().filter(|o| there(o));
                let alike = there.filter_map(|o| Some((step(o)?, o)));
                alike.min_by_key(|(step, _)| *step).map(|(_, o)| (j, o))
            };
            let mut lines: Vec<(usize, &Mark)> = around.iter().filter_map(alike).collect();
            let at = lines.partition_point(|(j, _)| *j < page);
            lines.insert(at, (page, mark));
            let steps = lines.windows(2).map(|pair| {
                let [(i, a), (j, b)] = [pair[0], pair[1]];
                step(a, b, j - i).unwrap_or(Step::Other)
            });
            (at, steps.collect::<Vec<Step>>())
        };
        let copy = |&(j, marks): &(usize, &[Mark])| {
            let distance = page.abs_diff(j);
            marks
                .iter()
                .filter_map(|o| same(distance, o).or_else(|| turned(distance, o)))
                .min()
                .map(|counts| (j, counts))
        };
        let close_by = |j: usize| page.abs_diff(j) <= NEAR;
        let close = around.iter().filter(|(j, _)| close_by(*j));
        let mut copies: Vec<(usize, bool)> = close.filter_map(copy).collect();
        if copies.is_empty() {
            return None;
        }
        let words = letters(&mark.key) > 0 && mark.key.contains(|c: char| c.is_ascii_digit());
        // The word for a page says what its number is.
        let said = || mark.words.windows(2).any(|w| alone(&w.join(" ")));
        let numbered = words && !said();
        let (at, steps) = if numbered { series() } else { (0, Vec::new()) };
        // The number of a part, "Annex 3", stays on two of three steps or more,
        // and with another number the line is new. That of a slide can stay as
        // often, apart from the words.
        let stays = steps.iter().filter(|s| **s == Step::Stays).count();
        let part = stays > 0 && 3 * stays >= 2 * steps.len() && !mark.apart;
        let before = copies
            .iter()
            .any(|&(j, counts)| j < page && !(part && counts));
        let counts = !part && copies.iter().any(|&(_, counts)| counts);
        copies.extend(
            around
                .iter()
                .filter(|(j, _)| !close_by(*j))
                .filter_map(copy),
        );
        let many = 5 * copies.len() >= 2 * around.len();
        // The first page has its title there.
        let others = around.iter();
        let others = others.filter(|(j, _)| *j > 0 && copies.iter().all(|c| c.0 != *j));
        // The next line stands towards the middle of the page.
        let inward = if mark.y > middle { 1. } else { -1. };
        let next = PLACE..near.max(PLACE);
        let text = others.filter(|(_, marks)| {
            let level = marks.iter().filter(|o| (o.y - mark.y).abs() <= PLACE);
            let mut level = level.map(|o| margins.pages(o, false) < 2).peekable();
            // A label over the page number is no text either.
            let lines = marks.iter().filter(|o| !alone(&o.key));
            let mut steps = lines.map(|o| inward * (mark.y - o.y));
            level.peek().is_some() && level.all(|own| own) && steps.any(|s| next.contains(&s))
        });
        let text = !(many && around.len() >= AROUND) && text.count() >= copies.len();
        // Beside an insert few pages close by have it. The name of a speaker
        // stands at the top of many pages too, where others have text.
        let runs = many || !text && margins.pages(mark, true) >= 2 * AROUND;
        let (mut label, mut beside) = (false, false);
        // A label or a ticket has its number at the same end on every page.
        let mirrored = |&(j, marks): &(usize, &[Mark])| {
            let there = |o: &Mark| {
                let distance = page.abs_diff(j);
                let order = || same_words(&o.words, &mark.words, distance);
                same(distance, o).is_none() && turned(distance, o) == Some(true) && !order()
            };
            marks.iter().any(there)
        };
        let turns = numbered && around.iter().any(mirrored);
        if numbered && !turns {
            let dense = 3 * steps.len() >= 2 * around.len();
            label = labelled(&steps, at, dense, false);
            // The number of the page stands alone or nearer to its edge.
            let outer = |m: &Mark| (m.y - middle).abs() > (mark.y - middle).abs();
            let other = |(m, n): &(&Mark, u64)| {
                let own = |word: &String| word.parse() == Ok(*n);
                (alone(&m.key) || outer(m)) && !mark.words.iter().any(own)
            };
            beside =
                labelled(&steps, at, dense, true) && numbers.get_or_init(count).iter().any(other);
        }
        let same = |j: Option<usize>| copies.iter().any(|c| Some(c.0) == j && !c.1);
        // Where every second page of a book has it, those between have a running line of their own.
        let other = |j: usize| {
            let mut marks = margins.page(j).unwrap_or_default().iter();
            marks.any(|o| (o.y - mark.y).abs() <= PLACE && margins.pages(o, false) >= FEW)
        };
        let ahead = (1..=page).take_while(|n| same(Some(page - n))).count();
        let behind = (1..).take_while(|n| same(Some(page + n))).count();
        let second = |j: Option<usize>, between: usize| same(j) && other(between);
        let left =
            (1..).take_while(|n| second(page.checked_sub(2 * n), (page + 1).saturating_sub(2 * n)));
        let right = (1..).take_while(|n| second(Some(page + 2 * n), page + 2 * n - 1));
        let row = 1 + (ahead + behind).max(left.count() + right.count());
        Some(Copy {
            mark,
            before,
            counts,
            runs,
            text,
            label,
            beside,
            turns,
            row,
        })
    };
    own.iter().filter_map(find).collect()
}

/// The runs that can be furniture. What somebody wrote into a field, or signed, is content, unless a
/// page close by says the same in its place, as the fields for a page number do. Words typed onto the
/// page are a line of it: what stands below a number that was stamped at the top is no running head.
fn candidates<'a>(
    spans: &'a [TextSpan],
    page: usize,
    margins: Option<&Margins>,
    middle: f32,
) -> Vec<&'a TextSpan> {
    let margins = margins.filter(|_| spans.iter().any(is_field));
    let again = margins.map_or_else(Vec::new, |m| repeated(m, page, &[], middle, PLACE));
    let runs = spans.iter().filter(|s| {
        !is_field(s) || is_note(s) || {
            let (key, x) = (squeeze(&s.text), s.bbox.x);
            again.iter().any(|Copy { mark: m, .. }| {
                m.key.contains(&key)
                    && (m.y - s.bbox.y).abs() <= s.font_size
                    && (m.x0 - PLACE..=m.x1 + PLACE).contains(&x)
            })
        }
    });
    runs.collect()
}

/// A line of furniture found on the page.
struct Line {
    rect: Rect,
    text: String,
    key: String,
    header: bool,
    repeated: bool,
    used: bool,
    /// The size of its letters, if the text of the page is printed over it.
    under: Option<f32>,
    /// More than its words in the same place shows what it is: the number of
    /// the page. The names of the columns that a table has again on the next
    /// page can have the tag of a running line.
    sure: bool,
    /// It can be what the page says.
    doubt: bool,
    /// The words of its parts, without the page number.
    parts: Vec<String>,
    /// The line can be the first of its kind, which stays in the text.
    first: Option<First>,
    /// A part of a line that stays. It leaves as a paragraph of its own only.
    part: bool,
}

/// The first copy of a line of furniture.
struct First {
    /// The parts whose words the rest of the page has not.
    parts: Vec<String>,
    /// Other numbers do not make it another line.
    named: bool,
    /// Its numbers are words.
    whole: bool,
    /// The page number beside them.
    number: Option<folios::Printed>,
    /// Its parts as the page shows them.
    cells: Vec<(String, Rect)>,
}

/// Whether a box stands within the lines of furniture.
fn holds(area: &Rect, r: &Rect) -> bool {
    let tolerance = 2.;
    r.x >= area.x - tolerance
        && r.y >= area.y - tolerance
        && r.x + r.width <= area.x + area.width + tolerance
        && r.y + r.height <= area.y + area.height + tolerance
}

/// Every letter and digit of a text is one of the furniture.
fn within<'a>(key: &str, keys: impl Iterator<Item = &'a str>) -> bool {
    let mut left: QuickMap<char, isize> = QuickMap::default();
    for c in keys.flat_map(str::chars) {
        *left.entry(c).or_default() += 1;
    }
    key.chars().all(|c| {
        let n = left.entry(c).or_default();
        *n -= 1;
        *n >= 0
    })
}

/// The letters and digits that a character adds to a key.
fn width(c: char) -> usize {
    if c.is_letter_or_digit() {
        c.to_lowercase().count()
    } else {
        0
    }
}

/// A paragraph with the places of its links, whose labels the page shows and
/// whose addresses it does not.
struct Shown<'t> {
    text: &'t str,
    /// Where each link stands, and where its label ends.
    links: Vec<(Range<usize>, usize)>,
}

impl<'t> Shown<'t> {
    fn of(text: &'t str) -> Self {
        let link = |c: regex::Captures| Some((c.get(0)?.range(), c.get(1)?.end()));
        let links = if text.contains("](") {
            LINK.captures_iter(text).filter_map(link).collect()
        } else {
            Vec::new()
        };
        Self { text, links }
    }

    /// Whether a place is inside of a link, and there in its address.
    fn within(&self, at: usize) -> (bool, bool) {
        let next = self.links.partition_point(|(link, _)| link.end <= at);
        let link = self.links.get(next).filter(|(link, _)| link.start < at);
        (link.is_some(), link.is_some_and(|(_, end)| at >= *end))
    }

    /// What the page shows, and where it stands in the text.
    fn signs(&self) -> impl DoubleEndedIterator<Item = (usize, char)> {
        let shown = |&(at, _): &(usize, char)| !self.within(at).1;
        self.text.char_indices().filter(shown)
    }

    fn key(&self) -> String {
        if self.links.is_empty() {
            return squeeze(self.text);
        }
        squeeze(&self.signs().map(|(_, c)| c).collect::<String>())
    }

    /// Where the text goes on after the first letters and digits of a key, with
    /// the signs that close its last word, at a space between words. A link
    /// goes on to its end.
    fn after(&self, letters: usize) -> Option<usize> {
        let mut count = 0;
        for (at, c) in self.signs() {
            if count < letters {
                count += width(c);
                if count > letters {
                    return None;
                }
            } else if c.is_whitespace() && !self.within(at).0 {
                return Some(at);
            } else if c.is_letter_or_digit() {
                return None;
            }
        }
        (count == letters).then_some(self.text.len())
    }

    /// Where the last letters and digits of a key begin in the text, with the
    /// signs that open its first word, at a space between words. A link begins
    /// at its start.
    fn before(&self, letters: usize) -> Option<usize> {
        let mut count = 0;
        for (at, c) in self.signs().rev() {
            if count < letters {
                count += width(c);
                if count > letters {
                    return None;
                }
            } else if c.is_whitespace() && !self.within(at).0 {
                return Some(at + c.len_utf8());
            } else if c.is_letter_or_digit() {
                return None;
            }
        }
        (count == letters).then_some(0)
    }
}

/// A text without the stars around its words in bold or italic type. A star
/// inside a word, as in "13984*06", is one of the text.
fn unstarred(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let stars = |at: usize| text[at..].len() - text[at..].trim_start_matches('*').len();
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let blank = char::is_whitespace;
    let mut done = 0;
    while let Some(at) = text[done..].find('*') {
        let open = done + at + stars(done + at);
        let Some(length) = text[open..].find('*') else {
            break;
        };
        let close = open + length;
        let words = &text[open..close];
        // As many on both sides. A single one stands at the edge of a word.
        let many = stars(done + at).min(stars(close)).min(3);
        let inside = text[..open - many].ends_with(word) || text[close + many..].starts_with(word);
        let strong = !words.starts_with(blank) && !words.ends_with(blank);
        if strong && (many > 1 || !inside) {
            out.push_str(&text[done..open - many]);
            out.push_str(words);
            done = close + many;
        } else {
            out.push_str(&text[done..close]);
            done = close;
        }
    }
    out.push_str(&text[done..]);
    out
}

/// The words of a paragraph without its Markdown.
fn plain(text: &str) -> String {
    let text = if text.contains("](") {
        LINK.replace_all(text, "$1")
    } else {
        text.into()
    };
    let mut text = unstarred(&text).replace("\\|", "|");
    super::pdf_ligatures::expand(&mut text);
    let words = text.split_whitespace().map(|w| w.trim_matches('*'));
    // The signs of a heading and of a block of code.
    let words = words.filter(|w| !w.chars().all(|c| matches!(c, '#' | '`')));
    words.collect::<Vec<_>>().join(" ")
}

/// What all pages of a document tell about the lines in their margins. Several threads can look at it.
pub(super) struct Edges {
    labels: Labels,
    margins: Option<Margins>,
    stamps: Option<Stamps>,
}

impl Edges {
    pub fn new(pdf: &PdfDocument, pages: usize) -> Self {
        let labels = Labels::new(pdf, pages);
        let (margins, stamps) = (None, None);
        let mut edges = Self {
            labels,
            margins,
            stamps,
        };
        edges.look(pdf);
        edges
    }

    /// The library has the margins of all pages once it has looked through them.
    pub fn look(&mut self, pdf: &PdfDocument) {
        if self.margins.is_none() {
            self.margins = pdf.band_runs().map(Margins::new);
            let known = self.margins.as_ref();
            self.stamps = known.map(|_| Stamps::new(pdf.turned_lines()));
        }
    }

    /// The furniture of a page of which a reader sees the part `shown`.
    pub fn of(
        &self,
        pdf: &PdfDocument,
        (page, shown): (usize, Rect),
        spans: &[TextSpan],
        sheet: Option<&Sheet>,
        drawings: &[Vec<TextSpan>],
    ) -> Furniture {
        let size = pdf.text_size();
        let mut found = Furniture::find(
            spans,
            (page, shown),
            self.margins.as_ref(),
            size,
            &self.labels,
            sheet,
            !drawings.is_empty(),
        );
        found.beside(drawings);
        if let Some(stamps) = &self.stamps {
            found.stamped(stamps.of(page, spans, shown, size));
        }
        found
    }
}

/// The page whose furniture is looked for; see `Furniture::find`.
struct Place<'a> {
    page: usize,
    visible: Rect,
    margins: &'a Margins,
    text: Option<f32>,
    labels: &'a Labels,
    sheet: Option<&'a Sheet>,
    placed: bool,
}

/// The furniture of one page and what of it the text showed.
#[derive(Default)]
pub(super) struct Furniture {
    lines: Vec<Line>,
    /// The first copies that stay in the text: what they say, and where.
    first: Vec<(String, Rect)>,
    printed: Vec<folios::Printed>,
    placed: bool,
    /// Other lines of the page.
    own: Vec<String>,
    titles: HashMap<String, Option<Rect>>,
    /// The page that a reader sees.
    visible: Option<Rect>,
    /// Marks on the sheet that the pages around have too.
    stamps: Vec<TurnedLine>,
    /// What was taken out of the text: the place, and the words.
    taken: Vec<(bool, String)>,
}

impl Furniture {
    #[cfg(test)]
    fn of(
        spans: &[TextSpan],
        page: usize,
        visible: Rect,
        bands: Option<&[Vec<(Rect, String)>]>,
        text: Option<f32>,
    ) -> Self {
        let margins = bands.map(|b| Margins::new(b.to_vec().into()));
        let margins = margins.as_ref();
        let labels = Labels::default();
        let mut found = Self::find(spans, (page, visible), margins, text, &labels, None, false);
        found.settle("", &mut HashSet::new(), &mut HashSet::new());
        found
    }

    /// Find the furniture of a page from its runs. `visible` is the part of
    /// the page that a reader sees; `margins` the runs in the margins of every
    /// page, and `text` the size of the text of the document, from the running
    /// header pass of the library; `sheet` has what the page draws.
    pub fn find(
        spans: &[TextSpan],
        (page, visible): (usize, Rect),
        margins: Option<&Margins>,
        text: Option<f32>,
        labels: &Labels,
        sheet: Option<&Sheet>,
        placed: bool,
    ) -> Self {
        let none = Margins::new(BandRuns::default());
        let place = Place {
            page,
            visible,
            margins: margins.unwrap_or(&none),
            text,
            labels,
            sheet,
            placed,
        };
        let height = visible.height;
        let upright = height.is_finite() && height > 0. && visible.y.is_finite();
        let middle = visible.y + height / 2.;
        let plain: Vec<TextSpan>;
        let spans = if misled(spans, middle, height) {
            let unmarked = |s: &TextSpan| TextSpan {
                artifact_type: None,
                ..s.clone()
            };
            plain = spans.iter().map(unmarked).collect();
            &plain
        } else {
            spans
        };
        let rows = match upright {
            true => rows(candidates(spans, page, margins, middle)),
            false => Vec::new(),
        };
        if rows.len() > MAX_ROWS {
            return Self::read(&place, &[], &[], Vec::new());
        }
        // Lines that the file marks as its headers and footers.
        let (tagged, rows): (Vec<Row>, Vec<Row>) = rows.into_iter().partition(Row::tagged);
        // The title that every page repeats can stand under its text.
        let title = standing::parted(&rows, place.margins, page, visible);
        let found = Self::read(&place, &tagged, &[], rows);
        let title = title.map(|(title, rows)| Self::read(&place, &tagged, &title, rows));
        let head = |found: &Self| {
            let lines = found.lines.iter().filter(|line| line.header);
            lines.map(|line| line.key.len()).sum::<usize>()
        };
        title.filter(|t| head(t) > head(&found)).unwrap_or(found)
    }

    /// The text of graphics that are placed on the page is text of it, too.
    pub fn beside(&mut self, drawings: &[Vec<TextSpan>]) {
        for drawing in drawings.iter().filter(|_| !self.lines.is_empty()) {
            let room = MAX_OWN.0.saturating_sub(self.own.len());
            if room == 0 {
                break;
            }
            let rows = rows(drawing.iter().take(MAX_ROWS)).into_iter();
            self.own.extend(rows.take(room).map(|row| row.text));
        }
    }

    /// Read the furniture from the lines that the file marks as such, from
    /// those of the title that every page repeats, and from the other rows.
    fn read(place: &Place, tagged: &[Row], standing: &[Standing], rows: Vec<Row>) -> Self {
        let &Place {
            page,
            visible,
            margins,
            text,
            labels,
            sheet,
            placed,
        } = place;
        let mut found = Self {
            visible: Some(visible),
            placed,
            ..Self::default()
        };
        let height = visible.height;
        let middle = visible.y + height / 2.;
        let only = labels.pages() == 1;
        // What of a first copy is not among the words of the rest of the page.
        let first = |row: &Row,
                     (leaves, counts): (Leaves, bool),
                     header: bool,
                     rest: &dyn Fn(&str) -> bool| {
            let (named, whole) = (leaves == Leaves::Named, leaves == Leaves::Whole);
            let some = named || whole || leaves == Leaves::Said;
            let mut parts = some.then(|| row.parts(page, whole))?;
            // Beside a name, a number or a letter makes no other line. A date or a year says more.
            let name = |part: &String| letters(part) >= MIN_LETTERS;
            let date = |part: &String| {
                let numbers = || {
                    part.split(|c: char| !c.is_ascii_digit())
                        .filter(|n| !n.is_empty())
                };
                numbers().count() > 2 || numbers().any(|n| n.len() > 3)
            };
            if (named || counts) && parts.iter().any(name) {
                parts.retain(|part| name(part) || !named && date(part));
            }
            parts.retain(|part| !rest(part));
            let number = folios::Printed::of(row, page, header, counts);
            Some(First {
                parts,
                named,
                whole,
                number,
                cells: row.cells(false).take(MAX_CELLS).collect(),
            })
        };
        let said = OnceCell::new();
        let said = |words: &str| said.get_or_init(|| spelled(rows.iter())).contains(words);
        let shared = tagged.iter().map(|r| (r, r.shared(margins, page, only)));
        let shared = shared.filter(|(_, leaves)| *leaves != Leaves::Never);
        for (row, leaves) in shared.take(MAX_TAGGED) {
            let header = row.y > middle;
            let first = first(row, (leaves, false), header, &said);
            if let Some(line) = found.add(row, page, header, false, first) {
                line.sure = row.counted(page);
            }
        }
        let titles = found.lines.len();
        for title in standing {
            let leaves = if title.before {
                Leaves::Always
            } else {
                Leaves::Said
            };
            let first = first(&title.row, (leaves, false), true, &said);
            if let Some(line) = found.add(&title.row, page, true, title.before, first) {
                line.under = title.under.then_some(title.row.size);
                line.sure = true;
            }
        }
        let titles = titles..found.lines.len();
        let Some(body) = dominant(rows.iter().flat_map(|r| r.spans.iter().copied())) else {
            return found;
        };
        let pitch = pitch(&rows, body);
        // The sheet already has a folio at its foot. A changing heading
        // above its own text and a value above that footer are independent
        // of the sheet number. Leave ordinary running lines alone.
        let read = |r: &&Row| r.text.chars().any(char::is_letter_or_digit);
        let own = |r: &Row| {
            r.y - visible.y <= BAND * height && alone(&r.text) && value(&r.text) == Some(page + 1)
        };
        let numbered =
            !placed && (rows.iter().rev().find(read).is_some_and(own) || tagged.iter().any(own));
        // A printed counter is independent of the other words on the line,
        // even on a page too sparse to tell a running title from a heading.
        // Placed graphics are inserted at the first lower block in
        // reading order. A footer may be that block between two columns.
        // Keep the original margin and position decisions on such pages.
        if !placed {
            found.printed = [true, false]
                .into_iter()
                .filter_map(|header| {
                    folios::Printed::find(&rows, visible, pitch, page, labels, margins, header)
                })
                .filter(|p| !(p.header && numbered && exercise(&p.text, p.size, body, page)))
                .collect();
            let said = folios::Printed::said(&rows, visible, (page, body), labels, margins);
            let said = said.into_iter();
            for said in
                said.filter(|p| !(p.header && numbered && exercise(&p.text, p.size, body, page)))
            {
                if !found.printed.iter().any(|p| p.stands(&said)) {
                    found.printed.push(said);
                }
            }
        }
        // A run without a letter or a digit draws a line, and is none.
        let rows: Vec<Row> = rows.into_iter().filter(|r| read(&r)).collect();
        if rows.is_empty() {
            return found;
        }
        let headings: Vec<_> = rows
            .windows(2)
            .take(FEW)
            .filter(|pair| numbered && pair[0].introduces(&pair[1]))
            .map(|pair| &pair[0])
            .collect();
        let again = repeated(margins, page, &headings, middle, APART * pitch);
        // Larger than the text means larger than the text of the page and of
        // the document: a page of references in small print keeps the size of
        // the running lines of the other pages. A page of a few lines, as one
        // with a picture, can have a title and no text.
        let few = rows.len() < MIN_ROWS;
        let wide = text.map_or(body, |t| if few { t } else { t.max(body) });
        // The slides of a chapter can have one title, in letters that are not
        // larger than its text. A running line has smaller ones, or stands on
        // most slides.
        let slide = visible.width > height && SLIDE * wide >= height;
        let title = |r: &Row, cue: &Cue| {
            let most = |c: &&Copy| margins.pages(c.mark, true) >= margins.many();
            let large = slide && r.y > middle && r.size >= TITLE * wide;
            large && !cue.said && !cue.counts && !again.iter().filter(most).any(|c| c.mark.under(r))
        };
        // It stands in its place on most pages of the document, `alike` also
        // with the same numbers: the text of a page can begin "Question 4".
        let most = |r: &Row, alike: bool| {
            let pages = |c: &Copy| margins.pages(c.mark, alike || !c.counts);
            let mut copies = again.iter().filter(|c| c.mark.under(r));
            copies.any(|c| pages(c) >= margins.many())
        };
        let text = |r: &Row| !again.iter().any(|c| c.mark.under(r));
        let after = |r: &Row| rows.iter().find(|next| next.y < r.y);
        let foot = |r: &Row| (r.y - visible.y) / height;
        // The title of a chapter, or a line of most pages.
        let steady = |r: &Row| {
            let mut copies = again.iter().filter(|c| c.mark.under(r));
            copies.any(|c| c.row >= CHAPTER || margins.pages(c.mark, true) >= margins.many())
        };
        let ends = rows
            .last()
            .is_some_and(|r| alone(&r.text) && margins.ends(r, page));
        let ends = |r: &Row| ends && rows.last().is_some_and(|last| std::ptr::eq(last, r));
        let cue = |r: &Row| {
            if ends(r) {
                return Some(Cue {
                    leaves: Leaves::Always,
                    again: true,
                    counts: true,
                    turns: false,
                    runs: true,
                    said: false,
                    apart: true,
                });
            }
            // The title of a page can go on in a second line, which fewer pages have.
            let size = |next: &&Row| next.size.max(r.size) <= NOT_LARGER * next.size.min(r.size);
            let goes_on = |next: &Row| r.y - next.y <= APART * LEADING * r.size && !steady(next);
            let small = r.size < CHAPTERED.0 * wide && r.size < CHAPTERED.1 * height;
            let whole = || small && !after(r).filter(size).is_some_and(goes_on);
            let at = if r.y > middle {
                (false, whole())
            } else {
                (foot(r) <= BAND, false)
            };
            let cue = r.cue(wide, (page, only, numbered), at, &again, margins);
            cue.filter(|cue| !title(r, cue) && (r.short() || most(r, false)))
        };
        let sides = OnceCell::new();
        let joined = |a: &Row, b: &Row, last: bool| {
            let at = |r: &Row| r.y + 0.3 * r.size;
            let (low, high) = (at(a).min(at(b)), at(a).max(at(b)));
            // The title of a group of rows stops them for one line.
            let drawn = |lines| sheet.map_or_else(Vec::new, |s| s.sides(2. * pitch, lines));
            let [edges, lines] = sides.get_or_init(|| [drawn(false), drawn(true)]);
            let crossed = |s: &&Area| s.y0 < low && s.y1 > high && a.parted(s.x0);
            // The edge of a panel or of a frame has text on one side only.
            let cells = |s: &Area| {
                let rows = rows.iter().filter(|r| s.y0 < at(r) && s.y1 > at(r));
                let mut rows = rows.take(MAX_CELLS).filter(|r| r.parted(s.x0));
                rows.nth(1).is_some()
            };
            // The cells of the first row stand on a line, on both sides.
            let under = |s: &Area| {
                let on = |b: &Area, x: f32| b.x0 <= x && b.x1 >= x;
                let level = |b: &&Area| [b.y0, b.y1].iter().any(|&y| y > low && y < high);
                let drawn = sheet.map_or(&[][..], Sheet::boxes);
                let sides = [s.x0 - 2. * PLACE, s.x0 + 2. * PLACE];
                let mut sides = sides.into_iter();
                sides.all(|x| drawn.iter().filter(level).any(|b| on(b, x)))
            };
            last && edges.iter().filter(crossed).any(cells)
                || lines.iter().filter(crossed).any(|s| cells(s) || under(s))
        };
        // The years and the units of a report come again on each of its pages. Two cells are years or say the
        // same, and two have their middle or their right edge in common with the amounts of two rows below.
        let years = |a: &Row, b: &Row| {
            let cells: Vec<(String, Rect)> = a.cells(true).take(NAMES).collect();
            let unit = |c: char| c.is_alphanumeric() || "%$€£¥".contains(c);
            let twice = |i: usize| {
                let said = &cells[i].0;
                said.contains(unit) && cells[..i].iter().any(|c| c.0 == *said)
            };
            let years = cells.iter().filter(|c| year(&c.0, page)).count();
            if years < FEW && !(1..cells.len()).any(twice) {
                return false;
            }
            let named = |r: &&Row| {
                let amounts: Vec<Rect> = r
                    .cells(true)
                    .filter(|c| amount(&c.0))
                    .map(|c| c.1)
                    .collect();
                let near = |a: f32, b: f32| (a - b).abs() <= PLACE;
                let there = |a: &Rect, b: &Rect| {
                    near(a.center().x, b.center().x) || near(a.right(), b.right())
                };
                let over = |c: &&(String, Rect)| amounts.iter().any(|at| there(&c.1, at));
                cells.iter().filter(over).nth(FEW - 1).is_some()
            };
            let below = rows.iter().filter(|r| r.y <= b.y);
            below.filter(named).nth(FEW - 1).is_some()
        };
        // Names of groups of columns, "Group" and "Parent", stand right above the years.
        let group = |a: &Row, b: &Row| {
            let above = |next: &&Row| {
                let more = 2. * a.size;
                let sides =
                    a.rect.x >= next.rect.x - more && a.rect.right() <= next.rect.right() + more;
                sides && a.y - next.y <= APART * pitch
            };
            a.cells(true).nth(1).is_some()
                && after(a).filter(above).is_some_and(|next| years(next, b))
        };
        let joined =
            |a: &Row, b: &Row, last: bool| joined(a, b, last) || years(a, b) || group(a, b);
        let top = visible.y + height;
        let order: Vec<usize> = (0..rows.len()).collect();
        // The title of a form stands right over what is written there, that of
        // a table over its cells, a head over a full line of the text. A line
        // of a longer note that each page repeats does not leave without it.
        // The line of a printer is one run with blanks between its columns, and so is one of the next two. A
        // running head can have such blanks too.
        let blanks = |r: &Row| r.whole() && r.cells(true).nth(1).is_some();
        let parted = |next: &Row| blanks(next) || after(next).is_some_and(blanks);
        let piece = |r: &Row| r.whole() && !(blanks(r) && after(r).is_some_and(parted));
        let full = |r: &Row| {
            let wide = 2. * r.rect.width >= visible.width;
            wide && (r.size - body).abs() <= 0.15 * body && piece(r) && text(r)
        };
        let head = |r: &Row| (top - r.y) / height;
        // Two full lines are no rows of a table, so that a line with parts over them has no names of columns.
        let lines = |r: &Row| full(r) && after(r).is_some_and(|next| piece(next) && text(next));
        let all = ALL
            .0
            .max((ALL.1 * margins.marks.len() as f32).ceil() as usize);
        let everywhere = |r: &Row| {
            let mut copies = again.iter().filter(|c| c.mark.under(r));
            r.size <= NOT_LARGER * wide && copies.any(|c| margins.pages(c.mark, true) >= all)
        };
        let over = |r: &Row, next: &Row| {
            // A browser prints the date and the title of the page over a table too. One date alone is no name
            // of a column.
            let dates = || {
                r.cells(true)
                    .filter(|(text, _)| DATE.is_match(text))
                    .count()
            };
            piece(r) && full(next) && most(r, true)
                || !piece(r)
                    && r.size < NOT_LARGER * body
                    && dates() == 1
                    && everywhere(r)
                    && text(next)
                || !piece(r) && lines(next) && most(r, true)
                || piece(r) && everywhere(r) && text(next) && !margins.labels(next, page)
        };
        // The title of a page can stand over lines that all pages have. One with a number begins another paper,
        // which has these lines of its own. A single line can be the title of the same part on each page.
        let steady = |r: &Row| {
            let mut copies = again.iter().filter(|c| c.mark.under(r));
            let small = r.size < CHAPTERED.0 * wide;
            small && piece(r) && copies.any(|c| margins.pages(c.mark, true) >= all)
        };
        let named = |i: &usize| !rows[*i].text.contains(char::is_numeric);
        let two = |n: usize| {
            order[n..]
                .iter()
                .take(2)
                .filter(|&&i| steady(&rows[i]))
                .count()
                == 2
        };
        let own = order
            .iter()
            .take(FEW + 1)
            .position(|&i| cue(&rows[i]).is_some());
        let own = own
            .filter(|&n| order[..n].iter().all(named) && two(n))
            .unwrap_or(0);
        let below = |r: &Row| cue(r).filter(|_| own == 0 || steady(r));
        let mut head = edge(&rows, &order[own..], pitch, head, below, joined, over);
        // Under the title of a chapter, which not most pages have, a line with cells over two rows with as many
        // of them is the head of a table.
        let chapter = |r: &Row| r.size > NOT_LARGER * wide && !most(r, true);
        if let Some(title) = head.iter().position(|(i, _)| chapter(&rows[*i])) {
            let last = head.last().map_or(title, |(i, _)| *i);
            let table = |r: &Row| {
                let cells = r.cells(true).count();
                let mut below = rows[last + 1..]
                    .iter()
                    .filter(|row| row.cells(true).count() >= cells);
                cells > 1 && below.nth(FEW - 1).is_some()
            };
            let names =
                |(i, cue): &(usize, Cue)| !cue.counts && !most(&rows[*i], true) && table(&rows[*i]);
            let names = head.iter().skip(title + 1).position(names);
            head.truncate(names.map_or(head.len(), |at| title + 1 + at));
        }
        // Below the title of every page stands the text.
        head.retain(|(_, cue)| standing.is_empty() || cue.counts || cue.said);
        let order: Vec<usize> = (0..rows.len()).rev().collect();
        let never = |_: &Row, _: &Row, _: bool| false;
        // The rows of a table can end alike. They have one type.
        let under = |r: &Row, next: &Row| text(next) && r.face() != next.face() && most(r, true);
        let deep = |r: &Row| if ends(r) { 0. } else { foot(r) };
        let mut foot = edge(&rows, &order, pitch, deep, cue, never, under);
        if few || head.len() + foot.len() + 2 > rows.len() {
            // The text of the page stays, and with one or two lines of it a
            // page shows too little to tell the others by their place. One
            // other page can begin with the same line of the text.
            let two = margins.marks.len() < 3;
            let proven = |cue: &Cue| cue.said || cue.counts || cue.runs && !two;
            head.retain(|(_, cue)| proven(cue));
            foot.retain(|(_, cue)| proven(cue));
            // A page with nothing but furniture, as one with a picture, has a
            // page number that counts on.
            let counts = head.iter().chain(&foot).any(|(_, cue)| cue.counts);
            if head.len() + foot.len() == rows.len() && !counts {
                return found;
            }
        }
        let others = |i: &usize| !head.iter().chain(&foot).any(|(j, _)| j == i);
        let others = || spelled((0..rows.len()).filter(others).map(|i| &rows[i]));
        let said = OnceCell::new();
        let said = |words: &str| said.get_or_init(others).contains(words);
        let leaves = |(_, cue): &&(usize, Cue)| cue.leaves != Leaves::Never;
        let before = |row: &Row| again.iter().any(|c| c.before && c.mark.under(row));
        let going = |i: usize| {
            let mut lines = head.iter().chain(&foot).filter(leaves);
            lines.any(|&(j, _)| j == i)
        };
        let (gone, own): (Vec<usize>, Vec<usize>) = (0..rows.len()).partition(|&i| going(i));
        let mut lines = tagged.iter().chain(gone.iter().map(|&i| &rows[i]));
        let mut cues = head.iter().chain(&foot).filter(leaves);
        let paged = lines.any(|row| row.paged(page)) || cues.any(|(_, cue)| cue.turns);
        // What a page of a few lines says can be its number, "Ticket No. 7".
        // The same words on every page are no more than a head where another
        // line has words of its own, or the number of the page.
        let sure = |row: &Row, cue: &Cue| cue.counts || cue.said && row.counted(page);
        let doubt = |row: &Row, cue: &Cue| {
            let same = !paged && (own.is_empty() || !cue.again);
            !cue.said
                && if cue.counts {
                    !cue.turns && !row.paged(page)
                } else {
                    same
                }
        };
        for title in &mut found.lines[titles] {
            title.doubt = !paged && own.is_empty();
        }
        for &(i, ref cue) in head.iter().filter(leaves) {
            let first = first(&rows[i], (cue.leaves, cue.counts), true, &said);
            if let Some(line) = found.add(&rows[i], page, true, before(&rows[i]), first) {
                line.sure = sure(&rows[i], cue);
                line.doubt = doubt(&rows[i], cue);
            }
        }
        for &(i, ref cue) in foot.iter().rev().filter(leaves) {
            if numbered
                && i + 1 < rows.len()
                && !rows[i].marked()
                && rows[i].numbered() == Some((true, Some(page + 1)))
                && !again.iter().any(|c| c.mark.under(&rows[i]))
            {
                continue;
            }
            let first = first(&rows[i], (cue.leaves, cue.counts), false, &said);
            if let Some(line) = found.add(&rows[i], page, false, before(&rows[i]), first) {
                line.sure = sure(&rows[i], cue);
                line.doubt = doubt(&rows[i], cue);
            }
        }
        if !found.lines.is_empty() {
            let own = own.iter().take(MAX_OWN.0);
            found.own = own.map(|&i| rows[i].text.clone()).collect();
        }
        // A distant small copy of a large title may have supplied its
        // position. Keep the actual title box for this ambiguity only.
        let gone = |l: &&Line| l.first.is_none();
        if !placed && found.lines.iter().any(|l| gone(&l)) {
            for row in rows
                .iter()
                .filter(|r| r.size > NOT_LARGER * wide && r.short())
            {
                let key = squeeze(&row.text);
                if !key.is_empty()
                    && found.lines.iter().filter(gone).any(|l| {
                        l.key.len() > key.len()
                            && (l.key.starts_with(&key) || l.key.ends_with(&key))
                    })
                {
                    found
                        .titles
                        .entry(key)
                        .and_modify(|r| *r = None)
                        .or_insert(Some(row.rect));
                }
            }
        }
        found
    }

    /// Decide which first copies leave the text: those whose words the text
    /// of the pages close before has, or a line of furniture `told` before.
    /// The words of the others stay, but not their page number. A head that
    /// no page before has stays whole or leaves whole.
    ///
    /// A ticket says little that the one before does not, but for its number.
    /// There a line in `doubt` leaves only if it is among those that `ran`: a
    /// page before with a text of its own has it.
    fn settle(&mut self, close: &str, told: &mut HashSet<String>, ran: &mut HashSet<String>) {
        let before = OnceCell::new();
        let before = || {
            before.get_or_init(|| {
                let mut words = String::new();
                spell(&mut words, close);
                words
            })
        };
        let new = |line: &Line| !ran.contains(&named(line.key.clone()));
        if self.lines.iter().any(new) {
            let near = before();
            let near = &near[near.ceil_char_boundary(near.len().saturating_sub(MAX_OWN.1))..];
            let own = self.own.iter().filter(|row| {
                let mut words = String::new();
                spell(&mut words, row);
                !near.contains(&words)
            });
            if own.take(OWN_ROWS).count() < OWN_ROWS {
                let lines = std::mem::take(&mut self.lines).into_iter();
                let (stay, leave): (Vec<Line>, _) = lines.partition(|l| l.doubt && new(l));
                self.lines = leave;
                self.printed
                    .retain(|p| !stay.iter().any(|line| p.within(&line.rect)));
            } else if !close.is_empty() {
                ran.extend(self.lines.iter().map(|line| named(line.key.clone())));
            }
        }
        // The first copy of a mark on the sheet stays too, whatever its numbers.
        self.stamps.retain(|line| {
            let mut words = String::new();
            spell(&mut words, &line.text);
            let ends = |rest: &str| rest.starts_with(|c: char| c == ' ' || c.is_ascii_digit());
            let mut parts = words.split(|c: char| c.is_ascii_digit()).map(str::trim_end);
            let mut shown = || {
                parts.all(|part| {
                    let mut found = before().match_indices(part);
                    found.any(|(at, _)| ends(&before()[at + part.len()..]))
                })
            };
            !told.insert(named(squeeze(&line.text))) || shown()
        });
        let said = |named_alike: bool, part: &str| {
            told.contains(part) || named_alike && told.contains(&named(squeeze(part)))
        };
        let known = |line: &Line, first: &First| {
            said(first.named, &line.key) || line.parts.iter().all(|p| said(first.named, p))
        };
        let mut words: Option<String> = None;
        let mut stays = Vec::with_capacity(self.lines.len());
        for line in &self.lines {
            let new = line.first.as_ref().is_some_and(|first| {
                let words = words.get_or_insert_with(|| before().clone());
                let old = |p: &String| words.contains(p) || said(first.named, p);
                let new = !known(line, first) && !first.parts.iter().all(old);
                if new {
                    first.parts.iter().for_each(|part| words.push_str(part));
                }
                new
            });
            stays.push(new);
        }
        for header in [true, false] {
            let of_edge = |(line, _): &(&Line, &mut bool)| line.header == header;
            let mut lines = self.lines.iter().zip(&stays);
            if lines.any(|(line, stays)| line.header == header && *stays) {
                for (line, stays) in self.lines.iter().zip(&mut stays).filter(of_edge) {
                    *stays |= line.first.as_ref().is_some_and(|f| !known(line, f));
                }
            }
        }
        for line in &mut self.lines {
            line.repeated |= line.first.as_ref().is_some_and(|f| known(line, f));
        }
        // The title of a book stands beside that of each chapter. Of a line that stays, what a page before
        // says leaves, but a label stays with its value.
        let stay = self.lines.iter().zip(&stays).filter(|(_, stays)| **stays);
        let cells = stay.filter_map(|(line, _)| Some((line, line.first.as_ref()?)));
        let cells =
            cells.flat_map(|(line, first)| first.cells.iter().map(move |c| (line, first, c)));
        let old = cells.filter(|(_, first, (text, _))| {
            let mut words = String::new();
            spell(&mut words, text);
            let label = text.ends_with([':', '：']);
            first.cells.len() > 1
                && letters(text) >= MIN_LETTERS
                && !label
                && said(first.named, &words)
        });
        let old: Vec<Line> = old
            .map(|(line, _, (text, rect))| Line {
                rect: *rect,
                text: text.clone(),
                key: squeeze(text),
                header: line.header,
                repeated: true,
                used: false,
                under: None,
                sure: false,
                doubt: false,
                parts: Vec::new(),
                first: None,
                part: true,
            })
            .collect();
        let mut stays = stays.into_iter();
        self.lines.retain_mut(|line| {
            // What the line says, and what names it whatever its numbers. Another
            // page can have the same line in other pieces.
            told.insert(line.key.clone());
            told.insert(named(line.key.clone()));
            told.extend(line.parts.iter().map(|part| named(squeeze(part))));
            told.extend(line.parts.iter().cloned());
            let first = line.first.take();
            if !stays.next().unwrap_or_default() {
                return true;
            }
            self.first.push((std::mem::take(&mut line.key), line.rect));
            if let Some(number) = first.and_then(|first| first.number) {
                self.printed.retain(|p| !p.stands(&number));
                self.printed.push(number);
            }
            false
        });
        self.lines.extend(old);
    }

    /// Add a line, which a page before can have `repeated`.
    fn add(
        &mut self,
        row: &Row,
        page: usize,
        header: bool,
        repeated: bool,
        first: Option<First>,
    ) -> Option<&mut Line> {
        let key = squeeze(&row.text);
        if key.is_empty() {
            return None;
        }
        self.lines.push(Line {
            rect: row.rect,
            text: row.text.clone(),
            key,
            header,
            repeated,
            used: false,
            under: None,
            sure: false,
            doubt: false,
            parts: row.parts(page, first.as_ref().is_some_and(|f| f.whole)),
            first,
            part: false,
        });
        self.lines.last_mut()
    }

    /// Whether a box stands in the top or the bottom band of the page.
    fn in_margin(&self, r: &Rect) -> bool {
        self.visible.is_some_and(|v| {
            let middle = r.y + r.height / 2.;
            middle >= v.y + v.height * (1. - BAND) || middle <= v.y + v.height * BAND
        })
    }

    /// Keep the marks on the sheet that the pages around have too.
    pub fn stamped(&mut self, stamps: Vec<TurnedLine>) {
        self.stamps = stamps;
    }

    /// Whether a text has the words of such marks and no other ones, so that it
    /// leaves the page.
    fn stamp(&mut self, text: &str, at: Option<&Rect>) -> bool {
        if self.stamps.is_empty() {
            return false;
        }
        // The box of a paragraph that goes up the page begins at the foot of its
        // first letter, and is as wide as its line is long.
        let there = |line: &TurnedLine| {
            let (b, space) = (&line.bbox, line.size);
            let area = Rect::new(
                b.x - space,
                b.y - space,
                b.width + 2. * space,
                b.height + 2. * space,
            );
            at.is_none_or(|at| area.intersects(at))
        };
        let near = self
            .stamps
            .iter()
            .enumerate()
            .filter(|(_, line)| there(line));
        let mut near: Vec<(usize, String)> =
            near.map(|(i, line)| (i, squeeze(&line.text))).collect();
        let key = squeeze(&plain(text));
        // Nothing else stands up the side of the page, so that pieces of a mark are the mark.
        let upright = |(i, _): &(usize, String)| !is_slanted(self.stamps[*i].degrees);
        let pieces = at.is_some() && letters(&key) >= MIN_LETTERS && near.iter().all(upright);
        let mut gone = Vec::new();
        if pieces && within(&key, near.iter().map(|(_, line)| line.as_str())) {
            gone.extend(near.iter().map(|(i, _)| *i));
        } else {
            let mut rest = &*key;
            while !rest.is_empty() {
                let first =
                    |(_, line): &(usize, String)| !line.is_empty() && rest.starts_with(&**line);
                let Some(next) = near.iter().position(first) else {
                    return false;
                };
                let (i, line) = near.swap_remove(next);
                rest = &rest[line.len()..];
                gone.push(i);
            }
        }
        let middle = |r: &Rect| r.y + r.height / 2.;
        for line in gone.iter().map(|i| &self.stamps[*i]) {
            let header = self
                .visible
                .is_some_and(|v| middle(&line.bbox) > middle(&v));
            let kept = (header, line.text.clone());
            // A page can show a mark a second time.
            if !self.taken.contains(&kept) {
                self.taken.push(kept);
            }
        }
        !gone.is_empty()
    }

    /// Take the furniture out of a paragraph of the page that stands at
    /// `rect`, if known. Returns the rest of the paragraph, which can be
    /// empty, or nothing when the paragraph holds no furniture.
    pub fn take(&mut self, text: &str, rect: Option<Rect>) -> Option<String> {
        if self.stamp(text, rect.as_ref()) {
            return Some(String::new());
        }
        if text.trim_start().starts_with(['|', '<']) {
            return self.take_table(text, &rect?);
        }
        // The foot of a page can be the last line of a block of code.
        if let Some(lines) = coded(text) {
            return Some(fenced(self.take(lines, rect)?));
        }
        if let Some(mut rest) = self.take_line(text, rect) {
            // Each round uses a line of furniture up, or the paragraph.
            while !rest.trim().is_empty()
                && let Some(less) = self.take_line(&rest, rect)
            {
                rest = less;
            }
            return Some(rest);
        }
        let at = rect?;
        for (i, p) in self.printed.iter().enumerate() {
            if let Some(rest) = p.cut(text, at) {
                let taken = self.printed.remove(i);
                self.keep(taken.header, &taken.text);
                return Some(rest);
            }
        }
        None
    }

    fn take_line(&mut self, text: &str, rect: Option<Rect>) -> Option<String> {
        if self.lines.is_empty() {
            return None;
        }
        let shown = Shown::of(text);
        let key = shown.key();
        // Another line of the page can say what a first copy says.
        let first = |r: Rect| {
            self.first
                .iter()
                .any(|(k, at)| *k == key && at.intersects(&r))
        };
        if key.is_empty() || rect.is_some_and(first) {
            return None;
        }
        // A link can be the only address on a letterhead: it leaves only with a
        // line that a page before has.
        let free = |line: &Line| shown.links.is_empty() || line.repeated;
        // The paragraph stands where furniture stands, with its letters.
        if let Some(r) = rect {
            for header in [true, false] {
                let lines = || self.lines.iter().filter(move |l| l.header == header);
                let Some(area) = lines().map(|l| l.rect).reduce(|a, b| a.union(&b)) else {
                    continue;
                };
                if !holds(&area, &r) {
                    continue;
                }
                if !self.placed
                    && text.contains("](")
                    && !text.contains('@')
                    && !text.contains("](tel:")
                    && let Some(range) = self.linked(header, &plain(text))
                {
                    for line in &mut self.lines[range] {
                        line.used = true;
                    }
                    self.keep(header, text);
                    return Some(String::new());
                }
                // A line that stays can stand between lines that leave.
                let near = lines().filter(|l| l.rect.intersects(&r) && free(l));
                if within(&key, near.map(|l| l.key.as_str())) {
                    for line in self.lines.iter_mut().filter(|l| l.header == header) {
                        line.used |= line.key == key;
                    }
                    self.keep(header, text);
                    return Some(String::new());
                }
            }
        }
        // The words of one line of furniture, or of two of one edge, where they
        // stand: a title can say them too. A box can have no width.
        if rect.is_none_or(|r| self.in_margin(&r)) {
            let at = |r: Rect, line: &Rect| r.intersects(line) || holds(line, &r);
            let there = |line: &Line| rect.is_none_or(|r| at(r, &line.rect));
            for i in 0..self.lines.len() {
                let line = &self.lines[i];
                if line.used || !free(line) {
                    continue;
                }
                let next = self.lines.get(i + 1);
                let next = next.filter(|n| !n.used && free(n) && n.header == line.header);
                let two = next.is_some_and(|n| {
                    key.len() == line.key.len() + n.key.len()
                        && key.starts_with(&line.key)
                        && key.ends_with(&n.key)
                        && (there(line) || there(n))
                });
                if key == line.key && there(line) || two {
                    let header = line.header;
                    self.lines[i].used = true;
                    if two {
                        self.lines[i + 1].used = true;
                    }
                    self.keep(header, text);
                    return Some(String::new());
                }
            }
        }
        // A page number that the text shows as the last or the first line of a
        // list: "- 5 -" looks like an item of it.
        for i in 0..self.lines.len() {
            let line = &self.lines[i];
            if line.used || line.part || !rect.is_some_and(|r| holds(&r, &line.rect)) {
                continue;
            }
            let says = |text: &str| free(line) && Shown::of(text).key() == line.key;
            let last = text.rsplit_once('\n').filter(|t| says(t.1));
            let first = text.split_once('\n').filter(|t| says(t.0));
            // The number is all that is left of a head and a foot in one paragraph.
            let all = says(text).then_some((text, ""));
            let Some((cut, rest)) = all.or(last.map(|(rest, cut)| (cut, rest))).or(first) else {
                continue;
            };
            let header = line.header;
            self.lines[i].used = true;
            self.keep(header, cut);
            return Some(rest.trim().to_owned());
        }
        // A line of furniture that opens or closes the paragraph.
        for i in 0..self.lines.len() {
            let line = &self.lines[i];
            let letters = line.key.chars().filter(|c| c.is_letter()).count();
            let near = rect.is_none_or(|r| r.intersects(&line.rect) || holds(&r, &line.rect));
            let short = letters < MIN_LETTERS || line.key.len() >= key.len();
            if line.used || line.part || short || !near {
                continue;
            }
            let count = line.key.chars().count();
            let header = line.header;
            let tied = |part: &str| part.contains("](") && !free(line);
            // A sentence can begin or end with the words of a title, in capitals
            // of its own.
            let own = |part: &str| {
                let letters =
                    |text: &str| -> String { text.chars().filter(|c| c.is_alphabetic()).collect() };
                let (part, title) = (letters(&plain(part)), letters(&line.text));
                part != title && part.to_lowercase() == title.to_lowercase()
            };
            if key.starts_with(&line.key)
                && let Some(cut) = shown.after(count)
                && !tied(&text[..cut])
                && !own(&text[..cut])
            {
                self.lines[i].used = true;
                self.keep(header, &text[..cut]);
                return Some(text[cut..].trim_start().to_owned());
            }
            if key.ends_with(&line.key)
                && let Some(cut) = shown.before(count)
                && !tied(&text[cut..])
                && !own(&text[cut..])
            {
                self.lines[i].used = true;
                self.keep(header, &text[cut..]);
                return Some(text[..cut].trim_end().to_owned());
            }
        }
        None
    }

    /// The link destination is not painted. A linked paragraph can cover
    /// several lines, but all its visible text must match consecutive,
    /// unused lines at this edge. The number of lines is bounded per page.
    fn linked(&self, header: bool, shown: &str) -> Option<std::ops::RangeInclusive<usize>> {
        // A single tagged line can be a letterhead or an accessibility
        // notice. Keep a copy unless a separate folio closes the group.
        let key = squeeze(shown);
        for start in 0..self.lines.len() {
            let mut rest = key.as_str();
            let mut repeated = true;
            for (offset, line) in self.lines[start..].iter().enumerate() {
                if line.header != header || line.used {
                    break;
                }
                repeated &= line.repeated;
                let Some(tail) = rest.strip_prefix(&line.key) else {
                    break;
                };
                if tail.is_empty() {
                    return (repeated
                        || offset > 0 && line.key.bytes().all(|c| c.is_ascii_digit()))
                    .then_some(start..=start + offset);
                }
                rest = tail;
            }
        }
        None
    }

    /// Keep the words of furniture that the text showed.
    fn keep(&mut self, header: bool, text: &str) {
        let text = plain(text);
        if !text.is_empty() {
            self.taken.push((header, text));
        }
    }
}

/// The furniture of a document, page by page.
#[derive(Default)]
pub(super) struct Desk {
    /// Notices in the margins of the pages before; see `furniture` in pdf.rs.
    pub seen: HashSet<(bool, String)>,
    /// What the furniture of the pages before says.
    told: HashSet<String>,
    /// The lines of furniture of the pages with a text of their own.
    ran: HashSet<String>,
    page: Furniture,
    kept: Vec<Value>,
}

impl Desk {
    pub fn placed(&self) -> bool {
        self.page.placed
    }

    /// If the rendering already has both copies, leave the header copy at
    /// its printed position. Only a single displaced heading needs help.
    pub fn headings(&mut self, markdown: &str) {
        if self.page.titles.is_empty() {
            return;
        }
        let mut seen = HashSet::new();
        for text in markdown
            .split("\n\n")
            .map(str::trim)
            .filter(|s| s.starts_with('#'))
        {
            let key = squeeze(text);
            if self.page.titles.contains_key(&key) && !seen.insert(key.clone()) {
                self.page.titles.remove(&key);
            }
        }
    }

    /// Where the lines stand that leave the text of the page, and whether that is above it.
    pub fn lines(&self) -> impl Iterator<Item = (Rect, bool)> + '_ {
        self.page.lines.iter().map(|l| (l.rect, l.header))
    }

    pub fn title_box(&self, text: &str, at: Option<Rect>) -> Option<Rect> {
        let at = at?;
        if self.page.titles.is_empty() {
            return None;
        }
        // The body heading must be below the header, with clear space
        // between the two. Overprinted titles can be a single heading.
        let title = (*self.page.titles.get(&squeeze(text))?)?;
        self.page
            .lines
            .iter()
            .any(|l| l.header && title.y + title.height < l.rect.y && holds(&l.rect, &at))
            .then_some(title)
    }

    /// Begin a page with what was found of its furniture. `close` is the text
    /// of the pages close before.
    pub fn start(&mut self, mut page: Furniture, close: &str) {
        page.settle(close, &mut self.told, &mut self.ran);
        self.page = page;
    }

    pub fn take(&mut self, text: &str, rect: Option<Rect>) -> Option<String> {
        self.page.take(text, rect)
    }

    /// Whether a line that leaves the page stands in this box.
    pub fn crosses(&self, r: &Rect) -> bool {
        self.page.lines.iter().any(|line| r.intersects(&line.rect))
    }

    /// Take a line that is not level out of the page, if the pages around have it too.
    pub fn stamp(&mut self, line: &str, at: Option<&Rect>) -> bool {
        self.page.stamp(line, at)
    }

    pub fn stands(&self, run: &Rect) -> bool {
        self.page.stands(run)
    }

    pub fn cut_out(
        &mut self,
        text: &str,
        printed: &[(&str, Rect, f32)],
        key: fn(&str) -> String,
    ) -> Option<(String, Option<Rect>)> {
        self.page.cut_out(text, printed, key)
    }

    /// Whether a line that leaves the page has these words, given as their key.
    pub fn says(&self, key: &str) -> bool {
        let mut lines = self.page.lines.iter();
        lines.any(|line| line.key.contains(key)) && letters(key) >= MIN_LETTERS
    }

    /// Whether a box of the page is the first copy of a running line, which stays in the text.
    pub fn first_copy(&self, at: &Rect) -> bool {
        self.page.first.iter().any(|(_, line)| holds(line, at))
    }

    /// Keep what another rule took out of the margins of the page.
    pub fn aside(&mut self, header: bool, text: &str) {
        self.page.keep(header, text);
    }

    /// The words taken out of the page so far.
    pub fn taken(&self) -> String {
        let words = self.page.taken.iter().map(|(_, text)| text.as_str());
        words.collect::<Vec<_>>().join("\n")
    }

    /// End a page, numbered from 1.
    pub fn finish(&mut self, page: usize) {
        for (header, text) in std::mem::take(&mut self.page).taken {
            let place = if header { "header" } else { "footer" };
            self.kept
                .push(json!({"page": page, "place": place, "text": text}));
        }
    }

    /// The furniture of all pages, in their order.
    pub fn into_values(self) -> Vec<Value> {
        self.kept
    }

    /// Make the furniture of a document without any other text its text. The
    /// lines are set apart so as not to interrupt the body; where there is no
    /// body, they are all that the document says. A picture that is only
    /// referred to, and not read, says nothing.
    pub fn restore(&mut self, out: &mut Builder) -> Result<()> {
        let doc = &out.doc;
        let said = |text: Option<&str>| text.is_some_and(|text| !text.trim().is_empty());
        let (mut at, mut text) = (0, false);
        let pictures = doc
            .blocks
            .iter()
            .filter(|b| b.kind == Kind::Image && b.reading.is_none());
        for picture in pictures {
            text |= said(doc.content.get(at..picture.start));
            at = at.max(picture.end);
        }
        if text || said(doc.content.get(at..)) {
            return Ok(());
        }
        for line in std::mem::take(&mut self.kept) {
            let (Some(page), Some(text)) = (line["page"].as_u64(), line["text"].as_str()) else {
                continue;
            };
            let page = usize::try_from(page).unwrap_or(1);
            out.block(text, Kind::Text, Source::Page { page }, None)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use doctwill_pdf::layout::FontWeight;

    const PAGE: Rect = Rect {
        x: 0.,
        y: 0.,
        width: 612.,
        height: 792.,
    };

    fn run(x: f32, y: f32, size: f32, text: &str) -> TextSpan {
        TextSpan {
            text: text.into(),
            bbox: Rect {
                x,
                y,
                width: 0.5 * size * text.chars().count() as f32,
                height: size,
            },
            font_size: size,
            ..Default::default()
        }
    }

    /// A page of text in lines of size 10, twelve points apart, from 700 down
    /// to 112.
    fn text() -> Vec<TextSpan> {
        (0..50)
            .map(|i| {
                let y = 700. - 12. * i as f32;
                run(
                    72.,
                    y,
                    10.,
                    &format!("Line {i} of the text that the page holds"),
                )
            })
            .collect()
    }

    /// The lines known as furniture: those that leave the text, then the
    /// first copies that stay.
    fn known(page: Furniture) -> Vec<String> {
        let leave = page.lines.into_iter().map(|l| l.key);
        leave.chain(page.first.into_iter().map(|f| f.0)).collect()
    }

    fn found_on(spans: &[TextSpan], page: usize) -> Vec<String> {
        known(Furniture::of(spans, page, PAGE, None, None))
    }

    fn found(spans: &[TextSpan]) -> Vec<String> {
        found_on(spans, 0)
    }

    #[test]
    fn running_head_and_page_number_in_the_margins() {
        // A smaller head shows nothing by its size alone; the same words in
        // the same place on the page before make it a running head.
        let mut spans = text();
        let head = run(72., 750., 8., "Journal of Applied Things, Volume 7");
        spans.push(head.clone());
        spans.push(run(300., 40., 10., "12"));
        assert_eq!(found(&spans), ["12"]);
        let bands = vec![vec![(head.bbox, head.text.clone())]; 2];
        let page = Furniture::of(&spans, 1, PAGE, Some(bands.as_slice()), None);
        let keys: Vec<&str> = page.lines.iter().map(|l| l.key.as_str()).collect();
        assert_eq!(keys, ["journalofappliedthingsvolume7", "12"]);
        // A page number at the end of the running head, a quad away, on its
        // page; on another page it is a number of the text.
        let mut spans = text();
        spans.push(run(72., 750., 10., "Faucette et al."));
        spans.push(run(520., 750., 10., "126"));
        assert_eq!(found_on(&spans, 125), ["faucetteetal126"]);
        assert!(found(&spans).is_empty());
        // A count of pages at the end of a line of the size of the text.
        let mut spans = text();
        spans.push(run(72., 40., 10., "Journal of Tests, September 2015"));
        spans.push(run(500., 40., 10., "1/9"));
        assert_eq!(found(&spans), ["journaloftestsseptember201519"]);
        // A page number apart at the end of a line larger than the text: no
        // heading ends with one.
        let mut spans = text();
        spans.push(run(72., 40., 12., "Journal of Tests"));
        spans.push(run(500., 40., 12., "6"));
        assert_eq!(found_on(&spans, 5), ["journaloftests6"]);
        // Its words, a count of pages, and two lines at the foot, the first
        // repeated in place on a page before. Alone, it keeps the page number
        // beside it in the text too; on the first page that shows it, it stays
        // and the page number leaves.
        let mut spans = text();
        let line = run(72., 52., 8., "Downloaded from the archive of the society");
        spans.push(line.clone());
        spans.push(run(250., 40., 10., "Page 3 of 12"));
        assert!(found(&spans).is_empty());
        let own = vec![(line.bbox, line.text.clone())];
        let bands = vec![own.clone(), Vec::new(), own];
        let first = Furniture::of(&spans, 0, PAGE, Some(bands.as_slice()), None);
        let keys: Vec<&str> = first.lines.iter().map(|l| l.key.as_str()).collect();
        assert_eq!(keys, ["page3of12"]);
        let page = Furniture::of(&spans, 2, PAGE, Some(bands.as_slice()), None);
        let keys: Vec<&str> = page.lines.iter().map(|l| l.key.as_str()).collect();
        assert_eq!(keys, ["downloadedfromthearchiveofthesociety", "page3of12"]);
    }

    #[test]
    fn a_smaller_line_alone_is_content() {
        // The letterhead of a letter, the bank details of an invoice and the
        // number of a certificate, set small and apart on their one page.
        for (y, words) in [
            (760., "Harbour Supplies Ltd, 4 Quay Street, Leith EH6 6LX"),
            (
                40.,
                "Bank: Example Bank plc, IBAN GB29 NWBK 6016 1331 9268 19",
            ),
            (40., "Certificate No. 2024-0457, valid until 8 March 2027"),
            (40., "Source: National Statistics Office, survey of 2023."),
        ] {
            let mut spans = text();
            spans.push(run(72., y, 7., words));
            assert!(found(&spans).is_empty(), "{words}");
        }
    }

    #[test]
    fn a_page_in_small_print_keeps_the_size_of_the_document() {
        // References of 7.5 points, and a running foot of 8 points, as on the
        // page before: larger than the text of the page, as a heading, but not
        // than the text of the document.
        let lines = (0..60).map(|i| {
            let words = format!("Reference {i} of the list that ends the paper");
            run(72., 700. - 9. * i as f32, 7.5, &words)
        });
        let lines: Vec<TextSpan> = lines.collect();
        let foot = |n: &str| {
            let runs = [(72., n), (90., "Journal of Tests | 5:123")].into_iter();
            let runs = runs.filter(|(_, words)| !words.is_empty());
            runs.map(|(x, words)| run(x, 30., 8., words))
                .collect::<Vec<_>>()
        };
        let found = |[before, own]: [&str; 2]| {
            let spans = [lines.clone(), foot(own)].concat();
            let band = |n| {
                foot(n)
                    .into_iter()
                    .map(|s| (s.bbox, s.text))
                    .collect::<Vec<_>>()
            };
            let bands = [band(before), band(own)];
            let page = |text| Furniture::of(&spans, 1, PAGE, Some(bands.as_slice()), text);
            [None, Some(7.5), Some(10.)].map(|text| page(text).lines.len())
        };
        assert_eq!(found(["", ""]), [0, 0, 1]);
        // A page number that counts on beside the words shows what they are.
        assert_eq!(found(["6", "7"]), [1, 1, 1]);
    }

    #[test]
    fn a_tall_title_beside_the_first_lines_draws_none_of_them_in() {
        // A column of smaller text from the top of the page, a tall title in
        // the next column beside its second line, and text of size 12 below
        // that holds most letters of the page.
        let mut spans: Vec<TextSpan> = (0..20)
            .map(|i| {
                let y = 732. - 12. * i as f32;
                run(36., y, 10., &format!("Line {i} of the column at the side"))
            })
            .collect();
        spans.push(run(238., 694., 36., "Did you know"));
        spans.extend((0..30).map(|i| {
            let y = 400. - 13. * i as f32;
            let text =
                format!("Line {i} of the article that runs over the whole width of the page");
            run(48., y, 12., &text)
        }));
        assert!(found(&spans).is_empty());
        // Each line of the column is a line of its own.
        let lines = rows(&spans);
        let first = lines.iter().take(4).map(|r| r.text.as_str());
        assert_eq!(
            first.collect::<Vec<_>>(),
            [
                "Line 0 of the column at the side",
                "Line 1 of the column at the side Did you know",
                "Line 2 of the column at the side",
                "Line 3 of the column at the side",
            ]
        );
    }

    #[test]
    fn titles_headings_notes_and_captions_stay() {
        // A title above the text, larger than it.
        let mut spans = text();
        spans.push(run(72., 740., 16., "A Study of Applied Things"));
        // A numbered heading in bold, its number a quad away.
        let mut heading = run(72., 60., 10., "4");
        heading.font_weight = FontWeight::Bold;
        let mut words = run(90., 60., 10., "Results");
        words.font_weight = FontWeight::Bold;
        spans.extend([heading, words]);
        assert!(found(&spans).is_empty());
        // One larger than the text.
        let mut spans = text();
        spans.push(run(72., 60., 12., "4"));
        spans.push(run(92., 60., 12., "Results"));
        assert!(found(&spans).is_empty());
        // A display equation at the foot, its number in brackets apart.
        let mut spans = text();
        spans.push(run(200., 60., 10., "E = m c2"));
        spans.push(run(500., 60., 10., "(3)"));
        assert!(found(&spans).is_empty());
        // The total in bold that closes a table at the foot.
        let mut spans = text();
        let mut total = run(72., 60., 10., "Total");
        total.font_weight = FontWeight::Bold;
        let mut sum = run(500., 60., 10., "418");
        sum.font_weight = FontWeight::Bold;
        spans.extend([total, sum]);
        assert!(found(&spans).is_empty());
        // A note at the foot, and a caption, smaller than the text.
        for foot in [
            "1 See the survey of 2003 for details.",
            "Figure 3. The results of the test",
        ] {
            let mut spans = text();
            spans.push(run(72., 50., 8., foot));
            assert!(found(&spans).is_empty(), "{foot}");
        }
        // The raised and smaller number of a note, a quad before its words.
        let mut spans = text();
        spans.push(run(72., 54., 6., "1"));
        spans.push(run(90., 50., 8., "Research done during a stay abroad"));
        assert!(found(&spans).is_empty());
    }

    #[test]
    fn a_number_at_one_end_needs_proof() {
        // Said once, a number set apart at the start of a line opens a note,
        // an item of a list or a heading, also on the page whose number it
        // is; one at the end that is not the number of its page closes a
        // total. They stay.
        for (page, y, words) in [
            (
                0,
                50.,
                ["1", "See the annex for the full data of the survey."],
            ),
            (
                3,
                50.,
                ["4", "Keep a copy of document 4 with the application."],
            ),
            (2, 750., ["3", "Results of the second year"]),
            (2, 50., ["Total of all districts", "5678"]),
        ] {
            let mut spans = text();
            spans.push(run(72., y, 10., words[0]));
            spans.push(run(300., y, 10., words[1]));
            assert!(found_on(&spans, page).is_empty(), "{words:?}");
        }
        // A number at the end that is the number of its page.
        let mut spans = text();
        spans.push(run(72., 40., 10., "Annual report of the board"));
        spans.push(run(500., 40., 10., "5"));
        assert_eq!(found_on(&spans, 4), ["annualreportoftheboard5"]);
        // A number at the start that counts on in the same place from the
        // page before.
        let head = |n: &str| {
            [
                run(72., 750., 10., n),
                run(100., 750., 10., "Journal of Tests"),
            ]
        };
        let mut spans = text();
        spans.extend(head("12"));
        assert!(found_on(&spans, 2).is_empty());
        let band = |n| head(n).into_iter().map(|s| (s.bbox, s.text)).collect();
        let bands: Vec<Vec<(Rect, String)>> = vec![band("10"), band("11"), band("12")];
        let page = Furniture::of(&spans, 2, PAGE, Some(bands.as_slice()), None);
        assert_eq!(page.lines.len(), 1);
    }

    #[test]
    fn a_page_number_that_gains_a_digit_counts_on() {
        // With the spaces left out, "2433 9 of 17" and "2433 10 of 17" join
        // into numbers that do not count on; word by word they do.
        let page = |n: usize| words(&format!("Animals 2024, 14, 2433 {n} of 17"));
        assert!(same_words(&page(9), &page(10), 1));
        assert!(!same_words(&page(9), &page(10), 2));
        assert!(!same_words(
            &page(9),
            &words("Animals 2024, 14, 2434 10 of 17"),
            1
        ));
        assert!(!same_words(
            &words("Survey of 2021"),
            &words("Survey of 2022"),
            1
        ));
        assert_eq!(words("Page10 | Seite 3"), ["page", "10", "seite", "3"]);
    }

    #[test]
    fn a_caption_is_no_running_line() {
        // Its number counts on from page to page in the same place, as the
        // number of a page does; other words that do so are a running line.
        for (words, lines) in [("Table", 0), ("Report", 1)] {
            let line = |n: usize| format!("{words} {n}. Population by district and year");
            let mut spans = text();
            spans.push(run(72., 750., 10., &line(4)));
            let band = |n| vec![(run(72., 750., 10., &line(n)).bbox, line(n))];
            let bands = vec![band(3), band(4)];
            let page = Furniture::of(&spans, 1, PAGE, Some(bands.as_slice()), None);
            assert_eq!(page.lines.len(), lines, "{words}");
        }
    }

    #[test]
    fn the_first_copy_of_a_repeated_line_stays() {
        // A note under a table that runs over three pages: the document says
        // it once.
        let note = "Note: Figures may not add up to the totals because of rounding.";
        let mut spans = text();
        spans.push(run(72., 50., 8., note));
        let own = vec![(run(72., 50., 8., note).bbox, note.to_owned())];
        let bands = vec![own.clone(), own.clone(), own];
        let taken: Vec<usize> = (0..3)
            .map(|page| {
                let found = Furniture::of(&spans, page, PAGE, Some(bands.as_slice()), None);
                found.lines.len()
            })
            .collect();
        assert_eq!(taken, [0, 1, 1]);
    }

    #[test]
    fn only_the_files_own_tags_count() {
        // The library guesses that a line which, but for its numbers, stands
        // in the same place on another page runs; a year that changes is no
        // page number, and the guess shows nothing.
        let source = |year: usize| format!("Source: Statistics Office, survey of {year}.");
        let mut spans = text();
        let mut line = run(72., 40., 8., &source(2022));
        line.artifact_type = Some(ArtifactType::Pagination(PaginationSubtype::Guessed));
        spans.push(line);
        assert!(found(&spans).is_empty());
        let band = |year| vec![(run(72., 40., 8., &source(year)).bbox, source(year))];
        let bands = vec![band(2021), band(2022)];
        let page = Furniture::of(&spans, 1, PAGE, Some(bands.as_slice()), None);
        assert!(page.lines.is_empty());
        // A tag of the file counts: larger than the text, the same words on
        // two pages are no running line without it.
        for (tag, lines) in [
            (PaginationSubtype::Guessed, 0),
            (PaginationSubtype::Other, 1),
        ] {
            let mut spans = text();
            let mut line = run(72., 40., 14., &source(2022));
            line.artifact_type = Some(ArtifactType::Pagination(tag));
            let bands = vec![vec![(line.bbox, line.text.clone())]; 2];
            spans.push(line);
            let page = Furniture::of(&spans, 1, PAGE, Some(bands.as_slice()), None);
            assert_eq!(known(page).len(), lines);
        }
    }

    #[test]
    fn furniture_stands_apart_in_the_margin() {
        // Close to the text, a smaller line is a line of the text.
        let mut spans = text();
        spans.push(run(72., 712., 8., "Journal of Applied Things"));
        assert!(found(&spans).is_empty());
        // Three lines together are a block of text.
        let mut spans = text();
        for (i, words) in ["Journal of Applied Things", "Volume 7", "Issue 2"]
            .iter()
            .enumerate()
        {
            spans.push(run(72., 760. - 9. * i as f32, 8., words));
        }
        assert!(found(&spans).is_empty());
        // Outside the band, a page number is a number of the text.
        let mut spans: Vec<TextSpan> = text().into_iter().filter(|s| s.bbox.y > 300.).collect();
        spans.push(run(300., 200., 10., "12"));
        assert!(found(&spans).is_empty());
        // A page of a few lines keeps them.
        let spans = [
            run(72., 760., 8., "Journal of Applied Things"),
            run(72., 400., 10., "One line of text"),
            run(300., 40., 10., "12"),
        ];
        assert!(found(&spans).is_empty());
    }

    #[test]
    fn the_file_names_its_headers() {
        let mut spans = text();
        let mut header = run(350., 502., 10., "Board minutes, draft");
        header.artifact_type = Some(ArtifactType::Pagination(PaginationSubtype::Header));
        let own = vec![(header.bbox, header.text.clone())];
        spans.push(header);
        let named = |bands: &[Vec<(Rect, String)>]| {
            known(Furniture::of(&spans, 0, PAGE, Some(bands), None))
        };
        assert_eq!(named(&[own.clone(), own.clone()]), ["boardminutesdraft"]);
        // What one page alone says is content.
        assert!(named(&[own, Vec::new()]).is_empty());
        assert!(found(&spans).is_empty());
    }

    #[test]
    fn the_only_page_loses_its_page_number_alone() {
        let furniture = |spans: &[TextSpan]| {
            let page = Furniture::find(spans, (0, PAGE), None, None, &Labels::of(1), None, false);
            page.lines.into_iter().map(|l| l.key).collect::<Vec<_>>()
        };
        for (words, leaves) in [
            ("1", true),
            ("- 1 -", true),
            ("Page 1 of 1", true),
            ("Page | 1", true),
            ("1 (1)", true),
            ("Seite 126", true),
            ("126", false),
            ("A4", false),
            ("VII", false),
        ] {
            let mut spans = text();
            spans.push(run(300., 40., 10., words));
            assert_eq!(!furniture(&spans).is_empty(), leaves, "{words}");
        }
        let mut spans = text();
        spans.push(run(72., 40., 10., "Harbour Supplies Ltd"));
        spans.push(run(500., 40., 10., "1"));
        assert!(furniture(&spans).is_empty());
        assert_eq!(found(&spans), ["harboursuppliesltd1"]);
    }

    #[test]
    fn a_line_repeated_in_place_on_a_page_close_by() {
        let line = |page: usize, x: f32, words: &str| {
            let mut spans = text();
            spans.push(run(x, 750., 10., words));
            (spans, page)
        };
        let band = |x: f32, words: &str| vec![(run(x, 750., 10., words).bbox, words.to_owned())];
        for (other, x, expected) in [
            ("Annual Report of the Board", 72., true),
            // Another place, or other words, are not the same line.
            ("Annual Report of the Board", 140., false),
            ("Minutes of the Board", 72., false),
        ] {
            let (spans, page) = line(1, 72., "Annual Report of the Board");
            let bands = vec![band(x, other), band(72., "Annual Report of the Board")];
            let page = Furniture::of(&spans, page, PAGE, Some(bands.as_slice()), None);
            assert_eq!(page.lines.len() == 1, expected, "{other} at {x}");
        }
        // The page number in the line counts on with the pages.
        let (spans, page) = line(3, 72., "Chapter 2 Results 41");
        let mut bands = vec![Vec::new(); 4];
        bands[1] = band(72., "Chapter 2 Results 39");
        bands[3] = band(72., "Chapter 2 Results 41");
        let found = Furniture::of(&spans, page, PAGE, Some(bands.as_slice()), None);
        assert_eq!(found.lines.len(), 1);
        bands[1] = band(72., "Chapter 2 Results 12");
        let found = Furniture::of(&spans, page, PAGE, Some(bands.as_slice()), None);
        assert!(found.lines.is_empty());
    }

    #[test]
    fn odd_runs_do_no_harm() {
        let mut spans = text();
        let mut odd = run(f32::NAN, 750., 10., "12");
        odd.bbox.height = f32::INFINITY;
        spans.extend([
            odd,
            run(72., 750., 0., "Journal"),
            run(72., 40., 10., "   "),
        ]);
        assert!(found(&spans).is_empty());
        let empty = Furniture::of(&[], 0, PAGE, Some(&[][..]), None);
        assert!(empty.lines.is_empty());
        let flat = Rect { height: 0., ..PAGE };
        assert!(Furniture::of(&text(), 0, flat, None, None).lines.is_empty());
    }

    #[test]
    fn crowded_margins_keep_their_outer_lines() {
        // A hundred lines in the margins: those nearest each edge are compared.
        let runs: Vec<(Rect, String)> = (0..100)
            .map(|i| {
                let words = format!("Line {i} of a crowded margin");
                (run(72., 790. - 7. * i as f32, 6., &words).bbox, words)
            })
            .collect();
        let found = marks_of(&runs);
        assert_eq!(found.len(), 2 * MAX_MARKS);
        assert_eq!(found[0].key, "line0ofacrowdedmargin");
        assert_eq!(found[2 * MAX_MARKS - 1].key, "line99ofacrowdedmargin");
        // Of the lines that the file tags in the margins a few leave.
        let tagged = |mut s: TextSpan| {
            s.artifact_type = Some(ArtifactType::Pagination(PaginationSubtype::Header));
            s
        };
        let leave = |spans: &[TextSpan]| {
            let own: Vec<_> = spans.iter().map(|s| (s.bbox, s.text.clone())).collect();
            known(Furniture::of(
                spans,
                0,
                PAGE,
                Some(&[own.clone(), own]),
                None,
            ))
            .len()
        };
        let head = (0..2 * MAX_TAGGED).map(|i| run(72., 788. - 2.4 * i as f32, 2., "Notes"));
        let mut spans: Vec<TextSpan> = head.map(tagged).collect();
        assert_eq!(leave(&spans), MAX_TAGGED);
        // Tags on every line of a page tell nothing.
        spans.extend(text().into_iter().map(tagged));
        assert_eq!(leave(&spans), 0);
    }

    fn desk(lines: &[(&str, bool)]) -> Furniture {
        let mut page = Furniture {
            visible: Some(PAGE),
            ..Furniture::default()
        };
        for (i, (words, header)) in lines.iter().enumerate() {
            let y = if *header { 760. - 10. * i as f32 } else { 40. };
            page.lines.push(Line {
                rect: run(72., y, 8., words).bbox,
                text: (*words).to_owned(),
                key: squeeze(words),
                header: *header,
                repeated: false,
                used: false,
                under: None,
                sure: false,
                doubt: false,
                parts: Vec::new(),
                first: None,
                part: false,
            });
        }
        page
    }

    #[test]
    fn paragraphs_lose_their_furniture() {
        let mut page = desk(&[("170 Afr. J. Bus. Manage.", true), ("Page 3", false)]);
        let at = |y: f32| Some(run(72., y, 8., "Page 3").bbox);
        assert_eq!(page.take("**Page 3**", at(40.)).as_deref(), Some(""));
        // Once only, and not where the text stands.
        assert_eq!(page.take("Page 3", None), None);
        assert_eq!(page.take("Page 3", at(400.)), None);
        let text = "170 Afr. J. Bus. Manage.     **Outsourcing advantages**   Outsourcing helps";
        assert_eq!(
            page.take(text, None).as_deref(),
            Some("**Outsourcing advantages**   Outsourcing helps")
        );
        let taken = [
            (false, "Page 3".to_string()),
            (true, "170 Afr. J. Bus. Manage.".to_string()),
        ];
        assert_eq!(page.taken, taken);
        // A table, and a word that goes on, keep their text.
        let mut page = desk(&[("Journal of Things", true)]);
        assert_eq!(page.take("| Journal of Things | 3 |", None), None);
        assert_eq!(page.take("Journal of Thingsness is a word", None), None);
        let closing = "The rest of the text. *Journal of Things*";
        assert_eq!(
            page.take(closing, None).as_deref(),
            Some("The rest of the text.")
        );
    }

    #[test]
    fn a_table_that_holds_some_parts_of_a_running_line_leaves() {
        let mut page = desk(&[
            ("Overview Reports Statements", true),
            ("1-9 10-84 85-286", true),
        ]);
        for (line, parts) in page.lines.iter_mut().zip([
            ["overview", "reports", "statements"],
            ["19", "1084", "85286"],
        ]) {
            line.parts = parts.map(str::to_owned).to_vec();
        }
        let at = page.lines[0].rect;
        let table = "| Reports |  | Statements |\n|---|---|---|\n| 1-9 | 10-84 | 85-286 |";
        assert_eq!(page.take(table, Some(at)).as_deref(), Some(""));
        // Not the row of a table that says more, nor one part alone.
        for table in [
            "| Reports |  | Income |\n|---|---|---|\n| 7 | 8 | 9 |",
            "| Reports |  |\n|---|---|\n| 7 | 8 |",
        ] {
            assert_eq!(page.take(table, Some(at)), None);
        }
    }

    #[test]
    fn the_names_of_columns_stay_with_their_table() {
        let lines = [
            ("Boat Length Place", true),
            ("feet", true),
            ("Page 3", true),
        ];
        let names = "| Boat | Length | Place |\n|---|---|---|\n|  | feet |  |";
        let mut page = desk(&lines);
        let at = page.lines[0].rect;
        assert_eq!(
            page.take(&format!("{names}\n| Heron | 20 | quay |"), Some(at)),
            None
        );
        // What stands above a page number is a running line.
        page.lines[2].sure = true;
        let table = format!("{names}\n| Page 3 |  |  |\n|  |  |  |\n|  |  | € |\n| 1 | 2 | 3 |");
        assert_eq!(
            page.take(&table, Some(at)).as_deref(),
            Some("|  |  | € |\n|---|---|---|\n| 1 | 2 | 3 |")
        );
    }

    #[test]
    fn a_line_in_pieces_and_in_another_order() {
        let mut page = desk(&[("WOPENKA ET AL.: ZIRCON 911", true)]);
        let at = Some(run(150., 760., 8., "911").bbox);
        assert_eq!(page.take("911", at).as_deref(), Some(""));
        let at = Some(run(72., 760., 8., "ZIRCON WOPENKA").bbox);
        assert_eq!(page.take("ZIRCON, WOPENKA ET AL.", at).as_deref(), Some(""));
        assert_eq!(page.take("ZIRCON, WOPENKA ET AL. and more", at), None);
    }

    #[test]
    fn a_link_target_is_not_part_of_a_printed_footer() {
        let mut page = desk(&[("Journal", false), ("ISSN 2021", false), ("83", false)]);
        let at = Some(run(72., 40., 8., "83").bbox);
        let link = "[Journal](https://example.org/journal) [ISSN 2021](https://example.org) 83";
        assert_eq!(page.take(link, at).as_deref(), Some(""));
        assert_eq!(page.taken, [(false, "Journal ISSN 2021 83".to_owned())]);
        let mut page = desk(&[("Journal", false), ("ISSN 2021", false), ("83", false)]);
        assert_eq!(page.take(&format!("{link} 2021 Research"), at), None);
        assert_eq!(page.take(link, Some(run(72., 350., 8., "83").bbox)), None);
        let mut page = desk(&[("mail@example.org", false)]);
        assert!(
            page.take("[mail@example.org](mailto:mail@example.org)", at)
                .is_none()
        );
    }

    #[test]
    fn a_single_contact_line_can_be_a_linked_letterhead() {
        let address = "15 Quarry Road, Portland • 555 0134 • Harbour Trust";
        let mut page = desk(&[(address, true)]);
        let at = Some(page.lines[0].rect);
        let text = address.replace("Harbour Trust", "[Harbour Trust](https://example.org)");
        assert_eq!(page.take(&text, at), None);
        page.lines[0].repeated = true;
        assert_eq!(page.take(&text, at).as_deref(), Some(""));
    }

    #[test]
    fn a_link_in_a_long_notice_does_not_make_it_a_running_line() {
        let notice = "For assistance with this service, please contact our accessibility staff. We can provide reasonable accommodations, alternate formats or translations upon request.";
        let mut page = desk(&[(notice, false)]);
        let at = Some(run(72., 40., 8., notice).bbox);
        let text = notice.replace(
            "accessibility",
            "[accessibility](https://example.org/access)",
        );
        assert_eq!(page.take(&text, at), None);
    }

    #[test]
    fn a_second_rendered_heading_is_not_a_missing_title() {
        let mut page = desk(&[("Coastal birds 1", true)]);
        let at = page.lines[0].rect;
        page.titles.insert(
            "coastalbirds".into(),
            Some(run(72., 640., 20., "Coastal birds").bbox),
        );
        let mut desk = Desk::default();
        desk.start(page, "");
        desk.headings("## Coastal birds\n\n# COASTAL BIRDS\n\nThe bay");
        assert!(desk.title_box("## Coastal birds", Some(at)).is_none());
    }

    #[test]
    fn an_overprinted_title_is_not_a_second_heading() {
        let mut page = desk(&[("Atlas of birds 1", true)]);
        let at = page.lines[0].rect;
        page.titles
            .insert("birds".into(), Some(run(72., 750., 20., "Birds").bbox));
        let mut desk = Desk::default();
        desk.start(page, "");
        assert!(desk.title_box("# Birds", Some(at)).is_none());
    }

    #[test]
    fn a_fragment_of_a_running_title_can_be_styled_as_a_heading() {
        let mut page = desk(&[("Travel Notes 1", true)]);
        let at = Some(run(72., 760., 8., "Travel Notes").bbox);
        assert_eq!(page.take("# TRAVEL NOTES", at).as_deref(), Some(""));
        assert_eq!(page.take("Travel Notes 1", at).as_deref(), Some(""));
    }

    #[test]
    fn a_block_of_code_keeps_its_fences() {
        assert_eq!(coded("```\na\n\nb\n```"), Some("a\n\nb"));
        assert_eq!(fenced("a\n\nb".into()), "```\na\n\nb\n```");
        assert_eq!(fenced(" ".into()), " ");
        for text in [
            "```",
            "```\n```",
            "```\na",
            "a\n```",
            "```\na\n ```\nb\n```",
        ] {
            assert_eq!(coded(text), None, "{text}");
        }
    }

    #[test]
    fn cuts_fall_between_words() {
        let after = |text: &str, letters| Shown::of(text).after(letters);
        let before = |text: &str, letters| Shown::of(text).before(letters);
        assert_eq!(after("Journal 12. Text", 9), Some(11));
        assert_eq!(after("Journal 12x Text", 9), None);
        assert_eq!(after("İstanbul 3 rest", 1), None);
        assert_eq!(before("Text. **Journal 12**", 9), Some(6));
        assert_eq!(before("Textjournal 12", 9), None);
        // A link is cut before it or behind it.
        let linked = "Journal [12 ·](http://x.org)";
        assert_eq!(after(&format!("{linked} Text"), 9), Some(linked.len()));
        assert_eq!(after("Journal [12 Text](http://x.org)", 9), None);
        assert_eq!(before("Text [· Journal](http://x.org) 12", 9), Some(5));
        assert_eq!(before("[Text Journal](http://x.org) 12", 9), None);
        assert_eq!(
            plain("## [Journal](http://x.org) **of** *Things*"),
            "Journal of Things"
        );
    }

    #[test]
    fn the_desk_keeps_each_page() {
        let mut desk = Desk::default();
        desk.start(Furniture::default(), "");
        desk.aside(false, "12");
        assert_eq!(desk.taken(), "12");
        desk.finish(3);
        desk.finish(4);
        assert_eq!(
            desk.into_values(),
            [json!({"page": 3, "place": "footer", "text": "12"})]
        );
    }

    #[test]
    fn a_document_of_running_lines_alone_keeps_them_as_text() {
        let path = std::path::Path::new("a.pdf");
        let new = || Builder::new(path, doctwill_core::Format::Pdf, &[], Default::default());
        let lines = |desk: &mut Desk| {
            desk.start(Furniture::default(), "");
            desk.aside(true, "Confidential");
            desk.aside(false, "Page 1 of 2");
            desk.finish(1);
            desk.start(Furniture::default(), "");
            desk.aside(false, "Page 2 of 2");
            desk.finish(2);
        };
        let (mut out, mut desk) = (new().unwrap(), Desk::default());
        lines(&mut desk);
        desk.restore(&mut out).unwrap();
        assert_eq!(
            out.doc.content,
            "Confidential\n\nPage 1 of 2\n\nPage 2 of 2"
        );
        assert!(desk.into_values().is_empty());
        // Beside a body they stay apart.
        let (mut out, mut desk) = (new().unwrap(), Desk::default());
        out.block("Body text.", Kind::Text, Source::Page { page: 1 }, None)
            .unwrap();
        lines(&mut desk);
        desk.restore(&mut out).unwrap();
        assert_eq!(out.doc.content, "Body text.");
        assert_eq!(desk.into_values().len(), 3);
    }
}
