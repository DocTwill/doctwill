use super::{
    media,
    pdf_accents::Loose,
    pdf_evidence::{self, Doubt, Secondary},
    pdf_furniture::{Desk, Edges, Furniture},
    pdf_numbers,
    pdf_sheet::Sheet,
    pdf_upright::Turn,
    picture, ruled,
    services::{
        Scope, Session,
        reading::{Look, Place},
    },
    without_text::{Shows, WithoutText},
};
use bytes::Bytes;
use doctwill_core::letters::{Letter, Tally};
use doctwill_core::{Builder, Error, Kind, Limits, Math, Result, Source, invalid, quietly};
use doctwill_pdf::{
    PdfDocument, QuickMap, Traces,
    elements::PathContent,
    extractors::{forms::is_answer, images::PdfImageHandle},
    geometry::Rect,
    layout::TextSpan,
    rendering::{PageRenderer, RenderOptions},
    structure::TableShape,
};
use regex::Regex;
use serde_json::{Map, Value, json};
use std::borrow::Cow;
use std::cell::{Cell, LazyCell, OnceCell};
use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};

#[path = "pdf_continuation.rs"]
mod continuation;

#[path = "pdf_row_order.rs"]
mod row_order;

#[path = "pdf_amounts.rs"]
mod amounts;
#[path = "pdf_apart.rs"]
mod apart;
#[path = "pdf_arrange.rs"]
mod arrange;
#[path = "pdf_catalog.rs"]
mod catalog;
#[path = "pdf_columns.rs"]
pub(super) mod columns;
#[path = "pdf_compose.rs"]
mod compose;
#[path = "pdf_contents.rs"]
mod contents;
#[path = "pdf_covers.rs"]
mod covers;
#[path = "pdf_crowded.rs"]
mod crowded;
#[path = "pdf_entire.rs"]
mod entire;
#[path = "pdf_entries.rs"]
mod entries;
#[path = "pdf_figure.rs"]
mod figure;
#[path = "pdf_form_lines.rs"]
mod form_lines;
#[path = "pdf_gaps.rs"]
mod gaps;
#[path = "pdf_grow.rs"]
mod grow;
#[path = "pdf_gutters.rs"]
mod gutters;
#[path = "pdf_heads.rs"]
pub(super) mod heads;
#[path = "pdf_index.rs"]
mod index;
#[path = "pdf_inner.rs"]
pub(super) mod inner;
#[path = "pdf_labels.rs"]
mod labels;
#[path = "pdf_level.rs"]
mod level;
#[path = "pdf_links.rs"]
pub(super) mod links;
#[path = "pdf_listed.rs"]
mod listed;
#[path = "pdf_loose.rs"]
mod loose;
#[path = "pdf_merged.rs"]
mod merged;
pub use gaps::name as names_contents;
pub use merged::page_table;
#[path = "pdf_inset.rs"]
mod inset;
#[path = "pdf_outlines.rs"]
mod outlines;
#[path = "pdf_outside.rs"]
mod outside;
#[path = "pdf_overleaf.rs"]
mod overleaf;
#[path = "pdf_paint.rs"]
pub(super) mod paint;
#[path = "pdf_paper.rs"]
mod paper;
#[path = "pdf_pictures.rs"]
mod pictures;
#[path = "pdf_ranks.rs"]
mod ranks;
#[path = "pdf_rules.rs"]
mod rules;
#[path = "pdf_scattered.rs"]
mod scattered;
#[path = "pdf_several.rs"]
pub(super) mod several;
#[path = "pdf_side_by_side.rs"]
mod side_by_side;
#[path = "pdf_stacks.rs"]
mod stacks;
#[path = "pdf_tiles.rs"]
mod tiles;
#[path = "pdf_titled.rs"]
mod titled;
#[path = "pdf_turned.rs"]
mod turned;
#[path = "pdf_values.rs"]
mod values;
#[path = "pdf_weave.rs"]
mod weave;

use listed::Listed;
pub(crate) use merged::{cells, fields as rows, rule};

static PAGE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^(?:page\s*)?\d{1,5}(?:\s*(?:of|/)\s*\d{1,5})?$").unwrap());

/// A line that only counts pages: "12", "Page 3", "3 of 9", "3/9". Every line
/// is asked, so the pattern is left to the digits of other scripts.
fn counts_pages(line: &str) -> bool {
    if !line.starts_with(|c: char| c.is_numeric() || c.eq_ignore_ascii_case(&'p')) {
        return false;
    }
    if line.chars().any(|c| !c.is_ascii() && c.is_numeric()) {
        return PAGE.is_match(line);
    }
    let number = |text: &str| {
        let end = text.find(|c: char| !c.is_ascii_digit());
        let end = end.unwrap_or(text.len());
        (1..=5).contains(&end).then_some(end)
    };
    let behind = |text: &str, word: &str| {
        let start = text.get(..word.len());
        start.is_some_and(|start| start.eq_ignore_ascii_case(word))
    };
    let text = if behind(line, "page") {
        line[4..].trim_start()
    } else {
        line
    };
    let Some(end) = number(text) else {
        return false;
    };
    let rest = &text[end..];
    let count = match rest.trim_start() {
        of if of.starts_with('/') => &of[1..],
        of if behind(of, "of") => &of[2..],
        _ => return rest.is_empty(),
    };
    let count = count.trim_start();
    number(count) == Some(count.len())
}

fn render(pdf: &PdfDocument, page: usize, pixels: u64) -> Result<Vec<u8>> {
    let (image, _, _) = render_at(pdf, page, 170, pixels.min(12_000_000))?;
    crate::pictures::png::encode(&image)
}

fn render_at(
    pdf: &PdfDocument,
    page: usize,
    dpi: u32,
    pixels: u64,
) -> Result<(image::RgbImage, usize, usize)> {
    // Only OCR and the export of pictures paint a page, and a browser has neither.
    if cfg!(target_family = "wasm") {
        return Err(Error::Unsupported("this build paints no pages".into()));
    }
    let mut options = RenderOptions::default().as_raw();
    options.dpi = dpi;
    if pixels == 0 {
        return Err(Error::Limit("max_pixels", 0));
    }
    // The renderer bounds both axes, including rounding, before allocation.
    options.max_output_pixels = pixels;
    let mut renderer = PageRenderer::new(options);
    let page = renderer.render_page(pdf, page).map_err(invalid)?;
    // The renderer has already painted onto its opaque white background.
    let image = image::RgbaImage::from_raw(page.width, page.height, page.data)
        .ok_or_else(|| invalid("wrong PDF raster size"))?;
    Ok((
        image::DynamicImage::ImageRgba8(image).into_rgb8(),
        renderer.image_failures(),
        renderer.skipped_image_paints(),
    ))
}

/// The resolution at which the smallest text of a page has lines of
/// [`picture::TARGET_LINE`] pixels: from the size of its letters where it has
/// some, and from the pixels of its pictures, since a scan holds no more than
/// its own resolution. Within the pixel limit.
fn page_dpi(
    spans: &[TextSpan],
    pictures: &[PdfImageHandle<'_>],
    (width, height): (f32, f32),
    max_pixels: u64,
) -> u32 {
    let smallest = spans
        .iter()
        .filter(|s| s.font_size >= 4.0 && !s.text.trim().is_empty())
        .map(|s| s.font_size)
        .fold(f32::INFINITY, f32::min);
    let letters = (smallest.is_finite())
        .then(|| (72.0 * picture::TARGET_LINE / smallest).clamp(100.0, 600.0));
    let scans = pictures
        .iter()
        .filter(|p| p.bbox.width > 1.0)
        .map(|p| p.width as f32 * 72.0 / p.bbox.width)
        .fold(0.0f32, f32::max);
    let scans = (scans > 0.0).then(|| scans.clamp(150.0, 400.0));
    let dpi = match (letters, scans) {
        (Some(a), Some(b)) => a.max(b),
        (Some(a), None) | (None, Some(a)) => a,
        (None, None) => 200.0,
    };
    let pixels = (width / 72.0 * dpi) * (height / 72.0 * dpi);
    let dpi = if pixels > max_pixels as f32 {
        dpi * (max_pixels as f32 / pixels).sqrt()
    } else {
        dpi
    };
    dpi.max(36.0) as u32
}

fn clean_key(text: &str) -> String {
    if text.is_ascii() {
        // Each letter goes to its place, and the next one over it if it was none.
        let mut key = vec![0; text.len()];
        let mut end = 0;
        for c in text.bytes() {
            key[end] = c.to_ascii_lowercase();
            end += usize::from(c.is_ascii_alphanumeric());
        }
        key.truncate(end);
        return String::from_utf8(key).unwrap_or_default();
    }
    let mut key = String::with_capacity(text.len());
    for c in text.chars().filter(|c| c.is_letter_or_digit()) {
        match c.is_ascii() {
            true => key.push(c.to_ascii_lowercase()),
            false => key.extend(c.to_lowercase()),
        }
    }
    key
}

// Locate the rendered paragraphs in the original spans. Match each occurrence
// only once. Font decoration and line wrapping change the rendered spelling.
struct Positions<'a> {
    // The spans with letters or digits, and those of each.
    spans: Vec<&'a TextSpan>,
    keys: Vec<String>,
    key: fn(&str) -> String,
    // The occurrences of each distinct span from the first unconsumed one. A
    // page of labels with the same initial must not rescan every previous label.
    prefixes: QuickMap<String, std::collections::VecDeque<usize>>,
    lengths: QuickMap<char, Vec<usize>>,
    used: Vec<bool>,
    matched: Vec<usize>,
    // The span behind the last one that was matched.
    next: usize,
}
/// Occurrences of one span that are compared with each other.
const MAX_PLACES: usize = 64;
impl<'a> Positions<'a> {
    fn new(spans: impl IntoIterator<Item = &'a TextSpan>, key: fn(&str) -> String) -> Self {
        let (spans, keys): (Vec<_>, Vec<_>) = (spans.into_iter())
            .map(|s| (s, key(&s.text)))
            .filter(|(_, key)| !key.is_empty())
            .unzip();
        let mut prefixes: QuickMap<String, std::collections::VecDeque<usize>> = QuickMap::default();
        let mut lengths: QuickMap<char, Vec<usize>> = QuickMap::default();
        for (i, key) in keys.iter().enumerate() {
            if let Some(c) = key.chars().next() {
                prefixes.entry(key.clone()).or_default().push_back(i);
                lengths.entry(c).or_default().push(key.len());
            }
        }
        for sizes in lengths.values_mut() {
            sizes.sort_unstable();
            sizes.dedup();
        }
        Self {
            used: vec![false; keys.len()],
            spans,
            keys,
            key,
            prefixes,
            lengths,
            matched: Vec::new(),
            next: 0,
        }
    }

    /// The unconsumed spans from `first` on that a text goes on with, one
    /// behind the other, and how much of the text they are.
    fn row(&self, first: usize, text: &str) -> (std::ops::Range<usize>, usize) {
        let (mut i, mut end) = (first, 0);
        while i < self.keys.len() && !self.used[i] && text[end..].starts_with(&self.keys[i]) {
            end += self.keys[i].len();
            i += 1;
        }
        (first..i, end)
    }

    /// The spans that a text goes on with. A short one, as the "5" of
    /// "Page 5", stands at many places of a page, but the spans of a paragraph
    /// follow each other: its own place is the one where most of the text
    /// stands in a row, first of all behind the last paragraph.
    fn best(&self, text: &str) -> (std::ops::Range<usize>, usize) {
        let mut best = self.row(self.next, text);
        let first = text.chars().next();
        let Some(sizes) = first.and_then(|c| self.lengths.get(&c)) else {
            return best;
        };
        let sizes = sizes.iter().take_while(|&&n| n <= text.len());
        for places in sizes.filter_map(|&n| self.prefixes.get(text.get(..n)?)) {
            for &i in places.iter().take(MAX_PLACES) {
                if best.1 == text.len() {
                    return best;
                }
                let row = self.row(i, text);
                if row.1 > best.1 {
                    best = row;
                }
            }
        }
        best
    }

    /// The running line of a page can say the words of its title in small
    /// letters. Of the rows with all the letters of a paragraph the one counts
    /// that has them in its case and, for a heading, in the largest size.
    fn own(&self, first: std::ops::Range<usize>, key: &str, text: &str) -> std::ops::Range<usize> {
        fn letters(text: &str) -> impl Iterator<Item = char> {
            text.chars().filter(|c| c.is_letter_or_digit())
        }
        let heading = text.starts_with('#');
        let rank = |row: &std::ops::Range<usize>| {
            let spans = || row.clone().map(|i| self.spans[i]);
            let alike = spans().flat_map(|s| letters(&s.text)).eq(letters(text));
            let size = spans().map(|s| s.font_size).fold(0., f32::max);
            (alike, if heading { size } else { 0. })
        };
        let mut best = (rank(&first), first);
        let initial = key.chars().next().and_then(|c| self.lengths.get(&c));
        let sizes = initial.into_iter().flatten();
        let sizes = sizes.take_while(|&&n| n <= key.len());
        for places in sizes.filter_map(|&n| self.prefixes.get(key.get(..n)?)) {
            for &i in places.iter().take(MAX_PLACES) {
                let (row, end) = self.row(i, key);
                if end == key.len() && rank(&row) > best.0 {
                    best = (rank(&row), row);
                }
            }
        }
        best.1
    }

    /// Where a paragraph stands. The place of one that goes on at the head of the next column is
    /// where it begins: a box around both parts covers what stands beside them. `runs` tells
    /// whether a running line has the letters of a paragraph too. The page does not show where a
    /// link leads.
    fn locate(&mut self, text: &str, runs: impl Fn(&str) -> bool) -> Option<Rect> {
        self.matched.clear();
        let text = &*links::shown(text);
        let key = (self.key)(text);
        let mut rest = key.as_str();
        while !rest.is_empty() {
            let (mut row, end) = self.best(rest);
            if row.is_empty() {
                break;
            }
            if end == key.len() && runs(&key) {
                row = self.own(row, &key, text);
            }
            self.next = row.end;
            for i in row {
                self.used[i] = true;
                self.matched.push(i);
                if let Some(places) = self.prefixes.get_mut(&self.keys[i]) {
                    while places.front().is_some_and(|&i| self.used[i]) {
                        places.pop_front();
                    }
                }
            }
            rest = &rest[end..];
        }
        let spans = || self.matched.iter().map(|&i| self.spans[i]);
        let turns = |(a, b): (&TextSpan, &TextSpan)| next_column(a, b);
        let end = spans().zip(spans().skip(1)).position(turns);
        (spans().take(end.map_or(usize::MAX, |last| last + 1)))
            .map(|s| s.bbox)
            .reduce(|a, b| a.union(&b))
    }

    /// The box around all runs of the last paragraph, in each of its columns.
    fn extent(&self) -> Option<Rect> {
        let boxes = self.matched.iter().map(|&i| self.spans[i].bbox);
        boxes.reduce(|a, b| a.union(&b))
    }

    /// Where each of the lines stands that the last paragraph becomes, among its own runs.
    fn lines(&self, lines: &[String]) -> Vec<Option<Rect>> {
        let runs = self.matched.iter().map(|&i| self.spans[i]);
        let mut own = Self::new(runs, self.key);
        lines
            .iter()
            .map(|line| own.locate(line, |_| false))
            .collect()
    }

    /// Where a text starts: its first run that is half as long as the longest one. A short run, as the
    /// "0.1" of a sentence, is found in a table too.
    fn start(&mut self, text: &str) -> Option<Rect> {
        self.locate(text, |_| false)?;
        let length = |i: usize| self.keys[i].len();
        let longest = self.matched.iter().map(|&i| length(i)).max()?;
        let first = self.matched.iter().find(|&&i| 2 * length(i) >= longest);
        first.map(|&i| self.spans[i].bbox)
    }

    /// An item and the page can have the same number. A run of the last
    /// paragraph that a running line has gives way to another one with its
    /// letters that stands on a line with the words before or behind it.
    fn give_way(&mut self, runs: impl Fn(&Rect) -> bool) {
        for k in 0..self.matched.len() {
            let i = self.matched[k];
            if !runs(&self.spans[i].bbox) {
                continue;
            }
            let near = [k.checked_sub(1), Some(k + 1)].into_iter().flatten();
            let near = near.filter_map(|k| Some(self.spans[*self.matched.get(k)?].bbox));
            let near: Vec<Rect> = near.filter(|r| !runs(r)).collect();
            let beside = |&j: &usize| {
                let (own, em) = (self.spans[j].bbox, self.spans[j].font_size);
                !self.used[j]
                    && !runs(&own)
                    && near.iter().any(|r| {
                        let gap = (r.x - own.right()).max(own.x - r.right());
                        (r.y - own.y).abs() <= 0.6 * em && gap <= 4. * em
                    })
            };
            let places = self.prefixes.get(&self.keys[i]).into_iter().flatten();
            if let Some(j) = places.take(MAX_PLACES).copied().find(beside) {
                (self.used[i], self.used[j]) = (false, true);
                self.matched[k] = j;
                if let Some(places) = self.prefixes.get_mut(&self.keys[i]) {
                    places.push_front(i);
                }
            }
        }
    }

    /// The letters, the place and the size of each run of the last paragraph.
    fn printed(&self) -> Vec<(&str, Rect, f32)> {
        let span = |i: usize| (self.spans[i].bbox, self.spans[i].font_size);
        let run = |&i: &usize| (self.keys[i].as_str(), span(i).0, span(i).1);
        self.matched.iter().map(run).collect()
    }

    /// After taking a counter from one end, the other runs can locate
    /// the retained words exactly, without consuming them a second time.
    fn retained(&self, text: &str) -> Option<Rect> {
        let [_, tail @ ..] = &self.matched[..] else {
            return None;
        };
        let key = (self.key)(&links::shown(text));
        for indices in [&self.matched[..tail.len()], tail] {
            if indices
                .iter()
                .flat_map(|&i| self.keys[i].bytes())
                .eq(key.bytes())
            {
                return indices
                    .iter()
                    .map(|&i| self.spans[i].bbox)
                    .reduce(|a, b| a.union(&b));
            }
        }
        None
    }
}

/// Whether a text goes on at the head of the next column between two of its runs: further up, and
/// beside the first one.
fn next_column(a: &TextSpan, b: &TextSpan) -> bool {
    let apart = b.bbox.x > a.bbox.x + a.bbox.width || b.bbox.x + b.bbox.width < a.bbox.x;
    apart && b.bbox.y > a.bbox.y + 3. * a.font_size.max(b.font_size)
}

fn bbox(boxes: &mut Map<String, Value>, i: usize, rect: Rect, height: f32) {
    boxes.insert(
        i.to_string(),
        json!([
            rect.x,
            height - rect.y - rect.height,
            rect.x + rect.width,
            height - rect.y
        ]),
    );
}

/// Where the boxes of a page start: the top left corner of the part of the
/// page that a reader sees, its crop box cut to its media box. It is measured
/// like the boxes, from the left and the top edge of the media box.
fn corner(pdf: &PdfDocument, i: usize) -> (f32, f32) {
    let (Ok((_, y, _, y2)), Ok((vx, vy, vx2, vy2))) =
        (pdf.get_page_media_box(i), pdf.get_page_visible_box(i))
    else {
        return (0., 0.);
    };
    let corner = (vx.min(vx2), y2 - y - vy.max(vy2));
    if corner.0.is_finite() && corner.1.is_finite() {
        corner
    } else {
        (0., 0.)
    }
}

/// The same box measured from the top left corner of the page a reader sees.
fn from_corner(value: &mut Value, (dx, dy): (f32, f32), round: bool) {
    let Some(sides) = value.as_array_mut().filter(|sides| sides.len() == 4) else {
        return;
    };
    for (k, side) in sides.iter_mut().enumerate() {
        if let Some(v) = side.as_f64() {
            let moved = f64::from(v as f32 - if k % 2 == 0 { dx } else { dy });
            *side = json!(if round {
                (moved * 100.).round() / 100.
            } else {
                moved
            });
        }
    }
}

fn garbled(text: &str) -> bool {
    let bad = text
        .chars()
        .filter(|c| matches!(c, '\u{fffd}' | '\u{e000}'..='\u{f8ff}'))
        .count();
    bad * 10 > text.chars().count() || text.matches("(cid:").count() >= 3
}

// Whether a line at this height stands in the top or bottom margin of a page.
fn margin(y: f32, height: f32) -> bool {
    y < height * 0.075 || y > height * 0.92
}

// The number of this page, or a number that says itself that it counts pages. "05/2021" is a month, and
// "1540/2014" the number of a law.
fn numbered(line: &str, page: usize) -> bool {
    let year = |all: &str| {
        all.parse()
            .is_ok_and(|all: usize| (1900..2100).contains(&all))
    };
    let dated = line
        .split_once('/')
        .is_some_and(|(number, all)| year(all.trim()) && number.trim().parse() != Ok(page));
    counts_pages(line) && !dated && (line == page.to_string() || line.contains([' ', '/']))
}

// Page numbers and repeated notices in the margins are not page content.
fn furniture(
    line: &str,
    rect: Rect,
    heading: bool,
    (page, height): (usize, f32),
    seen: &mut HashSet<(bool, String)>,
) -> bool {
    if !margin(rect.y, height) || line.chars().count() >= 140 {
        return false;
    }
    if numbered(line, page) {
        return true;
    }
    let lower = line.to_lowercase();
    !seen.insert((rect.y > height * 0.5, lower.clone()))
        && !heading
        && [
            "internal",
            "confidential",
            "copyright",
            "©",
            "www.",
            "all rights reserved",
        ]
        .iter()
        .any(|w| lower.contains(w))
}

fn page_text(
    out: &mut Builder,
    spans: &[TextSpan],
    (md, key): (&str, fn(&str) -> String),
    (paint_rows, mut merged, known, printed): (bool, merged::Tables, gaps::Page, &crowded::Printed),
    place: (usize, f32),
    desk: &mut Desk,
    boxes: &mut Map<String, Value>,
) -> Result<()> {
    let settled = apart::settle(md, &known);
    let md = settled.as_deref().unwrap_or(md);
    let choices = form_lines::choices(md, spans);
    let md = choices.as_deref().unwrap_or(md);
    let listed = form_lines::lists(md, spans);
    let md = listed.as_deref().unwrap_or(md);
    let titled = form_lines::title(md, spans);
    let md = titled.as_deref().unwrap_or(md);
    let mut positions = Positions::new(spans, key);
    desk.headings(md);
    let tables = (paint_rows, &mut merged, &known, printed);
    paragraphs(out, &mut positions, md, tables, place, desk, boxes)
}

/// A single Han ideograph. Punctuation, kana and full-width digits are
/// valid text in a CJK cell but do not prove a column of short names.
pub(super) fn han_ideograph(c: char) -> bool {
    matches!(
        c,
        '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}'
            | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{2a6df}'
    )
}

/// An explicitly spaced heading of single ideographs is often one
/// stretched title. Keep calendar labels and multi-character words.
fn compact_heading(raw: &str) -> Cow<'_, str> {
    let title = raw.trim_start_matches('#').trim_start();
    if raw.len() > 512 {
        return Cow::Borrowed(raw);
    }
    if !title.contains([' ', '\u{3000}']) {
        return Cow::Borrowed(raw);
    }
    let mut letters = String::new();
    for word in title.split_whitespace() {
        let mut chars = word.chars();
        if let (Some(c), None) = (chars.next(), chars.next())
            && han_ideograph(c)
        {
            letters.push(c);
        } else {
            return Cow::Borrowed(raw);
        }
    }
    // Weekday labels may begin with any day of the week.
    let weekday = |c| "日月火水木金土一二三四五六天".contains(c);
    if !(4..=32).contains(&letters.chars().count()) || letters.chars().all(weekday) {
        Cow::Borrowed(raw)
    } else {
        Cow::Owned(format!("{}{}", &raw[..raw.len() - title.len()], letters))
    }
}

/// How many `#` stand before the words of a heading.
fn depth(paragraph: &str) -> Option<usize> {
    let title = paragraph.trim_start_matches('#');
    let depth = paragraph.len() - title.len();
    ((1..=6).contains(&depth) && title.starts_with(' ')).then_some(depth)
}

/// The paragraphs of a page. A heading ends with its line, also where no empty line follows it. The
/// entries of a table of contents stay together.
fn parted(md: &str) -> impl Iterator<Item = &str> {
    use doctwill_pdf::pipeline::converters::led;
    md.split("\n\n").flat_map(|paragraph| {
        let mut rest = paragraph.trim();
        std::iter::from_fn(move || {
            let line = rest.split('\n').next().filter(|line| !line.is_empty())?;
            let ends = line.len() < rest.len() && depth(line).is_some_and(|n| !led(&line[n..]));
            let (first, after) = rest.split_at(if ends { line.len() } else { rest.len() });
            rest = after.trim_start();
            Some(first.trim_end())
        })
    })
}

/// Rows that a page showed without a rule, with one below the first. They are no table for a reader of
/// Markdown without it.
fn with_rule(rows: &str) -> Option<String> {
    let (first, rest) = rows.split_once('\n')?;
    if rest.lines().next().is_some_and(merged::rule) {
        return None;
    }
    let fields = merged::fields(rows);
    let columns = fields.iter().map(Vec::len).max()?;
    let missing = columns - fields.first()?.len();
    let (missing, rule) = (" |".repeat(missing), "---|".repeat(columns));
    Some(format!("{first}{missing}\n|{rule}\n{rest}"))
}

/// Write some paragraphs of a page.
fn paragraphs(
    out: &mut Builder,
    positions: &mut Positions,
    md: &str,
    (paint_rows, merged, known, printed): (
        bool,
        &mut merged::Tables,
        &gaps::Page,
        &crowded::Printed,
    ),
    (page, height): (usize, f32),
    desk: &mut Desk,
    boxes: &mut Map<String, Value>,
) -> Result<()> {
    let table = |paragraph: &str| {
        paragraph.starts_with('|')
            && (paragraph.contains("---") || paint_rows && paragraph.contains('\n'))
    };
    for paragraph in parted(md) {
        let mut location = positions.locate(paragraph, |key| desk.says(key));
        let mut whole = positions.extent();
        // The cell beside the last line of another one begins further up, and in no next column.
        if table(paragraph) {
            location = whole;
        }
        // Correct a match against the small copy before filtering text.
        if paragraph.starts_with('#') {
            location = desk.title_box(paragraph, location).or(location);
            whole = location;
        }
        // A running line in the middle of the paragraph.
        let mut stuck = None;
        if whole.is_some_and(|at| desk.crosses(&at)) {
            positions.give_way(|run| desk.stands(run));
            stuck = desk.cut_out(paragraph, &positions.printed(), positions.key);
        }
        if let Some((_, at)) = &stuck {
            location = at.filter(|_| whole == location).or(location);
        }
        // What a cut leaves is the text's own, though the line can have all of its letters.
        let rest = match stuck {
            Some(_) => None,
            None => desk.take(paragraph, location),
        };
        let paragraph = stuck.as_ref().map_or(paragraph, |(rest, _)| rest);
        let paragraph = match rest.as_deref().map(str::trim) {
            None => paragraph,
            Some("") => continue,
            Some(rest) => {
                if !desk.placed() {
                    location = positions.retained(rest).or(location);
                }
                rest
            }
        };
        let title = paragraph.trim_start_matches('#');
        // An entry of a table of contents is no heading, whatever its type or its tag says.
        let led = || doctwill_pdf::pipeline::converters::led(title);
        let (paragraph, level) = match depth(paragraph) {
            Some(_) if led() => (title.trim(), None),
            Some(depth) => (paragraph, Some(depth as u8)),
            None => (paragraph, None),
        };
        if let Some(rect) = location
            && paragraph.chars().count() < 140
            && margin(rect.y, height)
            && !positions
                .matched
                .iter()
                .any(|&i| is_answer(positions.spans[i]))
            && furniture(
                title.trim(),
                rect,
                level.is_some(),
                (page, height),
                &mut desk.seen,
            )
        {
            desk.aside(rect.y > height * 0.5, title.trim());
            continue;
        }
        let kind = if level.is_some() {
            Kind::Heading
        } else if table(paragraph) {
            Kind::Table
        } else {
            Kind::Text
        };
        let first = out.doc.blocks.len();
        let rows = (kind == Kind::Table).then(|| merged::fields(paragraph));
        let contents = rows.as_deref().and_then(|rows| {
            printed
                .diagram(rows)
                .map(|v| v.into_iter().map(|(_, text)| text).collect())
                .or_else(|| gaps::table(rows, known))
        });
        let mut places = Vec::new();
        if let Some(lines) = contents {
            merged.pass(paragraph);
            places = positions.lines(&lines);
            for line in lines {
                out.block(&line, Kind::Text, Source::Page { page }, None)?;
            }
        } else if !merged.draw(out, rows, page, printed)? {
            let parted = (kind == Kind::Table)
                .then(|| printed.text(paragraph))
                .flatten();
            let paragraph = parted.as_deref().unwrap_or(paragraph);
            let titled = (kind == Kind::Table)
                .then(|| titled::split(paragraph))
                .flatten();
            if let Some((title, _)) = &titled {
                out.block(title, Kind::Caption, Source::Page { page }, None)?;
            }
            let text = titled.as_ref().map_or(paragraph, |(_, table)| table);
            let ruled = (kind == Kind::Table).then(|| with_rule(text)).flatten();
            let text = ruled.as_deref().unwrap_or(text);
            match kind {
                Kind::Text => written(out, text, page)?,
                Kind::Heading => {
                    out.block(&compact_heading(text), kind, Source::Page { page }, level)?
                }
                _ => out.block(text, kind, Source::Page { page }, level)?,
            }
        }
        // Each entry of contents has a place of its own.
        let mut places = places.into_iter();
        for block in first..out.doc.blocks.len() {
            if let Some(rect) = places.next().flatten().or(location) {
                bbox(boxes, block, rect, height);
            }
        }
    }
    Ok(())
}

/// Write a page with ruled tables whose other text is as the first view reads it.
fn outside_page(
    out: &mut Builder,
    (spans, pieces): (Vec<TextSpan>, Vec<outside::Piece>),
    (regions, mut merged): (Vec<ruled::Region>, merged::Tables),
    (tracker, pages, drawn): (&mut continuation::Tracker, usize, &[crate::pdf_sheet::Area]),
    (page, height): (usize, f32),
    desk: &mut Desk,
    boxes: &mut Map<String, Value>,
) -> Result<()> {
    use outside::Piece;
    let texts = pieces.iter().filter_map(|piece| match piece {
        Piece::Text(text) => Some(text.as_str()),
        Piece::Table(_) | Piece::Line(..) => None,
    });
    let view = texts.collect::<Vec<_>>().join("\n\n");
    desk.headings(&view);
    let pages = || pages;
    let known = gaps::Page::new(&view, &pages, drawn).placed(&spans);
    let mut positions = Positions::new(&spans, clean_key);
    let printed = crowded::Printed::of(&spans).with_bands(drawn);
    let mut regions: Vec<_> = regions.into_iter().map(Some).collect();
    for piece in pieces {
        let first = out.doc.blocks.len();
        match piece {
            Piece::Text(text) => {
                let settled = apart::settle(&text, &known);
                let text = settled.as_deref().unwrap_or(&text);
                let (tables, place) = ((false, &mut merged, &known, &printed), (page, height));
                paragraphs(out, &mut positions, text, tables, place, desk, boxes)?;
                for block in &out.doc.blocks[first..] {
                    tracker.text(&out.doc.content[block.start..block.end]);
                }
            }
            Piece::Line(rect, text) => {
                let text = match desk.take(&text, Some(rect)) {
                    None => text,
                    Some(rest) if rest.trim().is_empty() => continue,
                    Some(rest) => rest,
                };
                tracker.text(&text);
                out.block(&text, Kind::Text, Source::Page { page }, None)?;
                bbox(boxes, first, rect, height);
            }
            Piece::Table(at) => {
                let Some(region) = regions.get_mut(at).and_then(Option::take) else {
                    continue;
                };
                let rect = region.bbox;
                table(out, tracker, desk, region, (page, height))?;
                for block in first..out.doc.blocks.len() {
                    bbox(boxes, block, rect, height);
                }
            }
        }
    }
    Ok(())
}

/// Write a table without the running lines that its first and last rows are.
fn table(
    out: &mut Builder,
    tracker: &mut continuation::Tracker,
    desk: &mut Desk,
    mut region: ruled::Region,
    (page, height): (usize, f32),
) -> Result<()> {
    if desk.take_rows(&mut region) {
        if region.column_rules.is_empty()
            && region.merges.is_empty()
            && several::speech(&region.fields)
        {
            for row in region.fields {
                let text = row.join(" ");
                tracker.text(&text);
                written(out, &text, page)?;
            }
        } else {
            tracker.emit(out, region, page, height)?;
        }
    }
    Ok(())
}

/// Write a paragraph of a page. The entries of its contents have a tab for their leaders.
fn written(out: &mut Builder, text: &str, page: usize) -> Result<()> {
    let brief = doctwill_pdf::pipeline::converters::brief(text);
    let text = brief.as_deref().unwrap_or(text);
    out.block(text, Kind::Text, Source::Page { page }, None)
}

// Emit a page which was read in paint order.
fn painted_page(
    out: &mut Builder,
    parts: Vec<compose::Part>,
    regions: Vec<ruled::Region>,
    tracker: &mut continuation::Tracker,
    (page, height, spans): (usize, f32, &[TextSpan]),
    desk: &mut Desk,
    boxes: &mut Map<String, Value>,
) -> Result<()> {
    use compose::Body;
    // A page with ruled tables has always kept its margins.
    let margins = regions.is_empty();
    let answers = LazyCell::new(|| spans.iter().filter(|s| is_answer(s)).collect::<Vec<_>>());
    let answer = |text: &str, rect: Rect| {
        margin(rect.y, height)
            && answers
                .iter()
                .any(|s| rect.contains_point(&s.bbox.center()) && text.contains(s.text.trim()))
    };
    let mut parts = parts;
    if margins {
        compose::across_page(&mut parts);
    }
    titled::position(&mut parts);
    let mut regions: Vec<_> = regions.into_iter().map(Some).collect();
    let source = Source::Page { page };
    for part in parts {
        let rect = part.rect;
        let index = out.doc.blocks.len();
        match part.body {
            Body::Text(text) | Body::Heading(text, 0) => {
                let text = match desk.take(&text, Some(rect)) {
                    None => text,
                    Some(rest) if rest.trim().is_empty() => continue,
                    Some(rest) => rest,
                };
                if margins
                    && !answer(&text, rect)
                    && furniture(&text, rect, false, (page, height), &mut desk.seen)
                {
                    desk.aside(rect.y > height * 0.5, &text);
                    continue;
                }
                tracker.text(&text);
                written(out, &text, page)?;
            }
            Body::Heading(text, level) => {
                let text = match desk.take(&text, Some(rect)) {
                    None => text,
                    Some(rest) if rest.trim().is_empty() => continue,
                    Some(rest) => rest,
                };
                if margins
                    && !answer(&text, rect)
                    && furniture(&text, rect, true, (page, height), &mut desk.seen)
                {
                    desk.aside(rect.y > height * 0.5, &text);
                    continue;
                }
                tracker.text(&text);
                let text = format!("{} {}", "#".repeat(level.into()), compact_heading(&text));
                out.block(&text, Kind::Heading, source.clone(), Some(level))?;
            }
            Body::Table(fields, merges) => {
                let region = ruled::Region {
                    column_rules: vec![],
                    bbox: rect,
                    fields,
                    merges,
                };
                table(out, tracker, desk, region, (page, height))?;
            }
            Body::Region(i) => {
                if let Some(region) = regions.get_mut(i).and_then(Option::take) {
                    table(out, tracker, desk, region, (page, height))?;
                }
            }
        }
        for block in index..out.doc.blocks.len() {
            bbox(boxes, block, rect, height);
        }
    }
    Ok(())
}

fn ruled_page(
    out: &mut Builder,
    spans: &[TextSpan],
    regions: Vec<ruled::Region>,
    tracker: &mut continuation::Tracker,
    (page, height): (usize, f32),
    desk: &mut Desk,
    boxes: &mut Map<String, Value>,
) -> Result<()> {
    let mut texts = around(spans, &regions).into_iter().peekable();
    let mut items = Vec::with_capacity(texts.len() + regions.len());
    let mut regions = regions;
    let down = |a: &Rect, b: &Rect| b.y.total_cmp(&a.y).then(a.x.total_cmp(&b.x));
    regions.sort_by(|a, b| down(&a.bbox, &b.bbox));
    for region in regions {
        while let Some((rect, text)) = texts.next_if(|t| down(&t.0, &region.bbox).is_le()) {
            items.push((rect, Some(text), None));
        }
        items.push((region.bbox, None, Some(region)));
    }
    items.extend(texts.map(|(rect, text)| (rect, Some(text), None)));
    for (rect, text, region) in items {
        let idx = out.doc.blocks.len();
        if let Some(r) = region {
            table(out, tracker, desk, r, (page, height))?;
        } else if let Some(s) = text {
            let s = match desk.take(&s, Some(rect)) {
                None => s,
                Some(rest) if rest.trim().is_empty() => continue,
                Some(rest) => rest,
            };
            tracker.text(&s);
            written(out, &s, page)?;
        }
        for block in idx..out.doc.blocks.len() {
            bbox(boxes, block, rect, height);
        }
    }
    Ok(())
}

/// The text around the ruled tables of a page, from the top, in the order
/// that the first view of such a page gives it.
fn around(spans: &[TextSpan], regions: &[ruled::Region]) -> Vec<(Rect, String)> {
    // Tables are already assigned to regions. Rejoin adjacent
    // fragments left in the surrounding text, using their original positions.
    // A separate cell or baseline must never supply part of the number.
    let mut items = Vec::new();
    let (mut turned, mut outside): (Vec<_>, Vec<_>) = spans
        .iter()
        .filter(|s| {
            let at = paint::centre(s);
            !s.text.trim().is_empty() && !regions.iter().any(|r| r.bbox.contains_point(&at))
        })
        .partition(|s| s.rtl_place.is_some());
    super::pdf_flow::sort_lines(&mut outside);
    let mut rest = outside.into_iter().peekable();
    while let Some(span) = rest.next() {
        let mut prev = span;
        let mut rect = span.bbox;
        let mut value = span.text.trim().to_owned();
        while let Some(&next) = rest.peek() {
            let Some(space) = super::pdf_numbers::join_fragments(prev, next) else {
                break;
            };
            value.push_str(space);
            rect = rect.union(&next.bbox);
            value.push_str(next.text.trim());
            prev = next;
            rest.next();
        }
        items.push((rect, value));
    }
    items.sort_by(|a, b| b.0.y.total_cmp(&a.0.y).then(a.0.x.total_cmp(&b.0.x)));
    // The library has put the lines of right-to-left text in order, each
    // stretch of a line as a whole and the stretches from the right.
    turned.sort_by_key(|s| s.rtl_place);
    let stretch = |s: &TextSpan| s.rtl_place.map(|place| place.0);
    let mut rest = std::mem::take(&mut items).into_iter().peekable();
    for runs in turned.chunk_by(|a, b| stretch(a) == stretch(b)) {
        let rect = runs[1..].iter().fold(runs[0].bbox, |r, s| r.union(&s.bbox));
        let text: String = runs.iter().map(|s| s.text.as_str()).collect();
        items.extend(std::iter::from_fn(|| rest.next_if(|t| t.0.y >= rect.y)));
        items.push((rect, text.trim().to_owned()));
    }
    items.extend(rest);
    listed::joined(items)
}

/// What the library reads of a page before anything is decided about it.
struct View<'p> {
    assumed_size: bool,
    media: (f32, f32, f32, f32),
    spans: Vec<TextSpan>,
    slanted: Vec<(Rect, String)>,
    /// Whether the page itself paints slanted lines, and not only a field of it.
    crossed: bool,
    drawings: std::sync::Arc<Vec<Vec<TextSpan>>>,
    outlines: Vec<outlines::Drawing>,
    sheet: Option<Arc<Sheet>>,
    /// Whether ruled tables decide how the page is read, and these tables.
    ruled: bool,
    regions: Option<Vec<ruled::Region>>,
    text: String,
    /// Why the second reader is asked for another text.
    doubt: Option<Doubt>,
    /// The items of its lists in the first view, and whether the text is another one.
    listed: Listed,
    bare: bool,
    /// Whether the text is that of the second reader.
    recovered: bool,
    settled: Option<Settled>,
    /// The text comes without Markdown inference.
    plain: bool,
    raised: Option<std::sync::Arc<doctwill_pdf::extractors::raised::Scripts>>,
    formulas: Vec<doctwill_pdf::formulas::Part>,
    /// A stacked fraction introduced its own script tags during layout.
    fraction_marks: bool,
    /// The reading of the page, and the lines in its margins, if they were found ahead.
    ahead: Option<Ahead>,
    heads: Option<Furniture>,
    /// The text around its ruled tables, if it was composed ahead.
    around: Option<Composed>,
    /// The pictures of the page, if they are asked for.
    pictures: Option<doctwill_pdf::Result<Vec<PdfImageHandle<'p>>>>,
}

/// What the document tells about all of its pages, for those that are read ahead.
#[derive(Clone, Copy)]
struct Whole<'a> {
    pages: usize,
    notes: &'a links::Annotations,
    edges: &'a Edges,
    turns: &'a BTreeMap<usize, Turn>,
}

/// What is kept of the pages one after the other, by whichever thread has settled the last one.
#[derive(Default)]
struct InTurn {
    secondary: Secondary,
    wrapped: super::pdf_wrapped::Wrapped,
    parts: super::pdf_parts::Parts,
}

/// Whether a page stands as the file draws it, or as a viewer shows it once turned. Running heads and page
/// numbers are found there: a slide drawn on its side and turned by the page stands so.
fn is_level(pdf: &PdfDocument, turns: &BTreeMap<usize, Turn>, i: usize) -> bool {
    let turned = || pdf.get_page_rotation(i);
    turns.get(&i).is_none_or(|turn| turn.shown)
        && turned().is_ok_and(|turn| turn.rem_euclid(360) == 0)
}

/// The part of a page that a reader sees.
fn visible(pdf: &PdfDocument, i: usize, media: (f32, f32, f32, f32)) -> Rect {
    let (x, y, x2, y2) = pdf.get_page_visible_box(i).unwrap_or(media);
    Rect::from_points(x, y, x2, y2)
}

impl<'p> View<'p> {
    /// With the `whole` document the page is also written as far as it needs no other one.
    fn of(
        pdf: &'p PdfDocument,
        i: usize,
        ruled: bool,
        cells: usize,
        whole: Option<Whole>,
        (pictures, math): (bool, Math),
    ) -> Result<Self> {
        let declared = pdf.page_media_box(i).map_err(invalid)?;
        let media = declared.unwrap_or(PdfDocument::LETTER);
        let (mut spans, side, rest) = pdf.page_layout(i).map_err(invalid)?;
        let (drawings, mut raised) = (rest.drawings, rest.raised);
        let mut aligned = false;
        if side.is_empty()
            && drawings.is_empty()
            && let Some(runs) = super::pdf_wrapped::scan(&spans)
            && !pdf.follows_tags(i)
            && pdf.page_count().is_ok_and(|n| n > 1)
        {
            spans = runs;
            aligned = true;
        }
        if let Some(runs) = &mut raised {
            super::pdf_raised::leave_framed(pdf, i, &spans, runs);
        }
        let crossed = side.iter().any(|s| !s.is_stamp());
        let slanted = doctwill_pdf::layout::slanted_lines(side);
        let displays = (math == Math::Text)
            .then(|| pdf.join_displays(i, &mut spans, &mut raised))
            .flatten();
        let fraction_marks = displays.is_some() && spans.iter().any(|s| s.text.contains("</su"));
        let points = super::pdf_points::mend(pdf, i, &mut spans);
        let size = (media.2 - media.0, media.3 - media.1);
        // A ruled page is emitted from the positioned spans and grid.
        // Skip the competing Markdown and secondary renderers altogether
        // unless the OCR decision still needs the original text view.
        let mut outlines = Vec::new();
        let bounds = visible(pdf, i, media);
        let drawn = (ruled && !spans.is_empty())
            .then(|| drawn(pdf, i, size, &spans, cells, Some((&mut outlines, bounds))));
        if !ruled
            && !spans.is_empty()
            && let Ok(paths) = pdf.extract_paths(i)
        {
            outlines = outlines::find(&paths, &spans, bounds);
        }
        let (sheet, regions, rules) = drawn.map_or((None, None, None), |(sheet, all, rules)| {
            (sheet, Some(all), rules)
        });
        let mut plain = false;
        let (mut listed, mut bare) = (Listed::default(), true);
        let text = if regions.as_ref().is_some_and(|v| !v.is_empty()) {
            String::new()
        } else if let Some(markdown) = if aligned {
            quietly(|| pdf.ordered_markdown(i, &Default::default(), spans.clone(), (&[], false)))
                .ok()
                .and_then(|result| result.ok())
                .map(|md| links::joined(&md).unwrap_or(md))
        } else if let Some(rows) = displays {
            quietly(|| pdf.markdown_layout(i, &Default::default(), Some(spans.clone()), rules))
                .ok()
                .and_then(|result| result.ok())
                .map(|mut md| {
                    // The paragraph reader may wrap aligned equations as
                    // prose. Only restore breaks in an exact set of rows.
                    if md.len().saturating_mul(rows.len()) <= 2_000_000 {
                        for group in rows {
                            let flat = group.replace('\n', " ");
                            if let Some(start) = md.find(&flat) {
                                md.replace_range(start..start + flat.len(), &group);
                            }
                        }
                    }
                    links::joined(&md).unwrap_or(md)
                })
        } else {
            markdown_page(pdf, i, &Default::default(), rules)
        } {
            let notation = raised
                .as_deref()
                .filter(|page| !page.scan && page.runs.len() >= 2 && !pdf.follows_tags(i))
                .and_then(|page| super::pdf_raised::notation(page, &markdown));
            let markdown = notation.unwrap_or(markdown);
            listed = Listed::of(&markdown);
            let text;
            (text, bare) = preserve_text(pdf, i, &spans, markdown);
            text
        } else {
            plain = true;
            pdf.body_text(i).map_err(invalid)?
        };
        let text = points.text(&spans, text);
        // A second reading of the whole stream would put the diagonal
        // text back into the body, then print it again below.
        let clear = !crossed && drawings.is_empty();
        let doubt = (clear && readable(pdf, &text))
            .then(|| Doubt::of(&spans, &text, &pdf.cached_page_content(i).ok()?))
            .flatten();
        // The caller meets a failure at its own turn, if it gets there.
        let ahead = whole
            .filter(|_| regions.as_ref().is_some_and(Vec::is_empty))
            .and_then(|whole| {
                let view = (&*text, &listed, size, sheet.as_deref());
                quietly(|| Ahead::of(pdf, i, &spans, view, cells, whole.notes)).ok()?
            });
        let around = whole.zip(regions.as_deref()).and_then(|(whole, regions)| {
            let regions = &regions[..grids(regions)];
            let (view, sheet) = ((&*text, &listed), (size.1, sheet.as_deref()));
            let of_all = (whole.pages, whole.notes);
            let compose = || Composed::of(pdf, i, &spans, view, regions, sheet, of_all);
            (!regions.is_empty()).then(|| quietly(compose).ok())?
        });
        let heads = whole
            .filter(|whole| regions.is_some() && is_level(pdf, whole.turns, i))
            .and_then(|whole| {
                let page = (i, visible(pdf, i, media));
                let find = || {
                    whole
                        .edges
                        .of(pdf, page, &spans, sheet.as_deref(), &drawings)
                };
                quietly(find).ok()
            });
        Ok(Self {
            assumed_size: declared.is_none(),
            media,
            spans,
            slanted,
            crossed,
            drawings,
            outlines,
            sheet,
            ruled: regions.as_ref().is_some_and(|v| !v.is_empty()),
            regions,
            text,
            doubt,
            listed,
            bare,
            recovered: false,
            settled: None,
            plain,
            raised,
            fraction_marks,
            formulas: match math {
                Math::Text => Vec::new(),
                _ => quietly(|| pdf.formulas_in_text(i)).unwrap_or_default(),
            },
            ahead,
            heads,
            around,
            pictures: pictures.then(|| pdf.page_image_handles(i)),
        })
    }

    /// Whether the page has no text at all.
    fn empty(&self) -> bool {
        !self.ruled
            && self.text.trim().is_empty()
            && self.slanted.is_empty()
            && self.drawings.is_empty()
    }

    /// Ask the second reader, and with `all` also do the steps in which it can
    /// be asked again, and those which look at the pages in their order. That
    /// reader has them in this order too, as it counts what it reads in the
    /// whole document.
    fn settle(
        &mut self,
        pdf: &PdfDocument,
        i: usize,
        cells: usize,
        InTurn {
            secondary,
            wrapped,
            parts,
        }: &mut InTurn,
        all: bool,
    ) {
        if let Some(doubt) = self.doubt.take()
            && let Ok(stream) = pdf.cached_page_content(i)
            && let Some(alt) = secondary.recover(pdf, i, &self.spans, &self.text, &stream, &doubt)
        {
            self.text = alt;
            self.recovered = true;
        }
        if all && !self.empty() {
            let (x, y, x2, y2) = self.media;
            let clear = !self.crossed && self.drawings.is_empty();
            let page = (&*self.spans, (x2 - x, y2 - y), clear && !self.recovered);
            let tables = (self.sheet.take(), self.regions.take());
            let settled = Settled::of(pdf, i, page, &self.text, tables, cells, secondary);
            self.settled = Some(settled);
            wrapped.read(i + 1, &self.spans);
        }
        if all {
            let settled = self.settled.as_ref();
            let sheet = settled.map_or(&self.sheet, |settled| &settled.sheet);
            if let Some(sheet) = sheet {
                parts.add(pdf, Arc::clone(sheet));
            }
        }
    }
}

/// How many tables of a page are grids that it draws. The tables of amounts stand behind them.
fn grids(regions: &[ruled::Region]) -> usize {
    let drawn = regions.iter().take_while(|r| !r.column_rules.is_empty());
    drawn.count()
}

/// The text around some ruled tables of a page, as it was painted. A thread composes it before the turn of the
/// page, for the case that `write` has the same view and the same tables.
struct Composed {
    view: String,
    areas: Vec<Rect>,
    laid: Option<compose::Ruled>,
}

impl Composed {
    fn of(
        pdf: &PdfDocument,
        i: usize,
        spans: &[TextSpan],
        (view, listed): (&str, &Listed),
        regions: &[ruled::Region],
        (height, sheet): (f32, Option<&Sheet>),
        (pages, notes): (usize, &links::Annotations),
    ) -> Self {
        let areas: Vec<_> = regions.iter().map(|r| r.bbox).collect();
        let first: Vec<String> = around(spans, regions).into_iter().map(|t| t.1).collect();
        let (links, marks) = (notes.links(pdf, i), pdf.heading_marks(i));
        let runs = paint::rebase_shared(spans, || pdf.extract_chars(i).ok());
        let ctx = compose::Context {
            regions: &areas,
            links: &links,
            view: Some(view),
            listed,
            marks: Some(&marks),
            height,
            blanks: blanks(sheet),
            boxes: sheet.map_or(&[], Sheet::boxes),
            pages: &|| pages,
            contents: false,
            paired: true,
            parted: false,
        };
        let laid = compose::ruled(&runs, &ctx, &first);
        Self {
            view: view.to_owned(),
            areas,
            laid,
        }
    }
}

/// Whether a text is short enough for a comparison with a second reading.
fn readable(pdf: &PdfDocument, md: &str) -> bool {
    !md.is_empty() && md.len() <= 24_000 && !pdf.is_encrypted()
}

/// A page after the steps in which the second reader has a say.
struct Settled {
    text: String,
    sheet: Option<Arc<Sheet>>,
    regions: Vec<ruled::Region>,
    values: pdf_numbers::Values,
    /// The text is that of the second reader.
    recovered: bool,
    /// Digits were put back, and lines were written again.
    restored: bool,
    reflowed: bool,
}

impl Settled {
    /// `asks`: the second reader may be asked.
    fn of(
        pdf: &PdfDocument,
        i: usize,
        (spans, size, asks): (&[TextSpan], (f32, f32), bool),
        text: &str,
        (mut sheet, regions): (Option<Arc<Sheet>>, Option<Vec<ruled::Region>>),
        cells: usize,
        secondary: &mut Secondary,
    ) -> Self {
        let mut regions = regions.unwrap_or_else(|| {
            let regions;
            (sheet, regions, _) = drawn(pdf, i, size, spans, cells, None);
            regions
        });
        let visual = super::pdf_flow::visual_order(spans);
        let visual = visual.as_deref();
        let values = pdf_numbers::Values::positioned(spans, visual);
        add_aligned(&mut regions, (spans, visual), text, &values, cells);
        let mut md = text.to_owned();
        let (mut recovered, mut restored, mut reflowed) = (false, false, false);
        if regions.is_empty() {
            let short = readable(pdf, text);
            (restored, reflowed) = restore_lines(spans, visual, &mut md, size.0, &values);
            if asks && let Some(alt) = secondary.reconcile(pdf, i, spans, &md, &values) {
                recovered = true;
                md = alt;
            }
            if asks
                && !recovered
                && short
                && let Ok(stream) = pdf.cached_page_content(i)
                && let Some(alt) = secondary.interleaved(pdf, i, spans, &md, &stream)
            {
                recovered = true;
                md = alt;
            }
            reflowed |= repair_fields(pdf, i, spans, visual, &mut md);
        }
        Self {
            text: md,
            sheet,
            regions,
            values,
            recovered,
            restored,
            reflowed,
        }
    }
}

/// The last steps of a page without ruled tables. They need no other page.
struct Finish {
    /// Whether the rows of its tables were put in order.
    ordered: bool,
    /// A numbered list can change reading order without a table.
    steps: bool,
    /// The text, if a step has changed it.
    text: Option<String>,
    accented: Option<String>,
    painted: Option<compose::Better>,
    /// The tables of the second reading that the rows were put in order with.
    tables: Vec<compose::Part>,
}

impl Finish {
    /// `tagged`: the tags of the page have completed the text.
    fn of(
        pdf: &PdfDocument,
        i: usize,
        spans: &[TextSpan],
        (md, listed, tagged): (&str, &Listed, bool),
        values: &pdf_numbers::Values,
        geometry: (f32, Option<&Sheet>),
        notes: &links::Annotations,
    ) -> Self {
        // Tags which completed the view decide the order themselves. The order of a
        // trustworthy structure tree is the reading order (ISO 32000-1, 14.8.2.3.1), but
        // it can run the entries of contents together.
        let tagged = tagged || pdf.follows_tags(i);
        let better = |view: &str, by_rows: bool| {
            // Many files tag the fields of a table as paragraphs: such a table is taken as it was painted.
            let kept = tagged && pdf.tags_tables(i);
            let asks = || contents::shown(view) || !kept && columns::has_values(spans);
            if tagged && !asks() {
                return None;
            }
            let spans = paint::rebase_shared(spans, || pdf.extract_chars(i).ok());
            let links = notes.links(pdf, i);
            let marks = pdf.heading_marks(i);
            let pages = || pdf.page_count().unwrap_or(0);
            let view = (view, listed, tagged, by_rows);
            compose::recover(&spans, view, &marks, &links, values, geometry, &pages)
                .filter(|page| !kept || matches!(page, compose::Better::Page(_)))
        };
        let second = OnceCell::new();
        let whole = || match tagged {
            true => None,
            false => second.get_or_init(|| better(md, false)).as_ref()?.lines(),
        };
        let ordered = row_order::recover(spans, md, values, whole, || notes.links(pdf, i));
        let steps = if tagged || ordered.is_some() {
            None
        } else {
            turned::steps(spans, md)
        };
        let view = ordered.as_deref().or(steps.as_deref()).unwrap_or(md);
        let complete = super::pdf_signs::restore(spans, view);
        let view = complete.as_deref().unwrap_or(view);
        let parted = super::pdf_spaces::restore(pdf, i, spans, view);
        let view = parted.as_deref().unwrap_or(view);
        let accented = super::pdf_accents::attach(pdf, i, view);
        // The runs lack the accents which were put back into the view, but they have its
        // signs.
        let painted = || better(view, ordered.is_some());
        let painted = accented.is_none().then(painted).flatten();
        // The runs lack the spaces that were put back into the view too.
        let space = |text: &str| super::pdf_spaces::restore(pdf, i, spans, text);
        let painted = painted.map(|page| match parted {
            Some(_) => page.spaced(space),
            None => page,
        });
        Self {
            ordered: ordered.is_some(),
            steps: steps.is_some(),
            text: parted.or(complete).or(ordered).or(steps),
            accented,
            painted,
            tables: second
                .into_inner()
                .flatten()
                .map_or(vec![], compose::Better::tables),
        }
    }

    /// Adds the grids of the page as tables that the view may show as lines.
    fn with(mut self, regions: &[ruled::Region]) -> Self {
        let grids = regions.iter().map(|r| compose::Part {
            rect: r.bbox,
            body: compose::Body::Table(r.fields.clone(), r.merges.clone()),
        });
        match &mut self.painted {
            Some(compose::Better::View(_, tables)) => tables.extend(grids),
            // A view whose accents were put back takes no table.
            None if self.accented.is_none() => {
                self.painted = Some(compose::Better::View(None, grids.collect()));
            }
            _ => (),
        }
        self
    }

    /// The lines of the page and the rows of its tables, for the text that it was made of.
    fn view(&self, md: &str, tagged: bool) -> String {
        let (lines, tables) = match &self.painted {
            Some(page @ compose::Better::Page(_)) => (page.lines(), &[][..]),
            Some(compose::Better::View(led, tables)) => (led.clone(), &tables[..]),
            None => (None, &[][..]),
        };
        let view = lines.or_else(|| self.text.clone());
        let view = view.unwrap_or_else(|| md.to_owned());
        grow::place(&view, tables, tagged).map_or(view, |(view, _)| view)
    }

    /// The last choice between the readings of the page. `first`: its text is that of the first view, whose lines
    /// nothing has written again.
    fn read(
        self,
        pdf: &PdfDocument,
        i: usize,
        spans: &[TextSpan],
        md: &str,
        sheet: Option<&Sheet>,
        (tagged, first): (bool, bool),
    ) -> Reading {
        let Self {
            ordered,
            steps,
            text,
            mut accented,
            painted,
            tables: more,
        } = self;
        let view = text.as_deref().unwrap_or(md);
        let (painted, led, mut tables) = match painted {
            Some(compose::Better::Page(parts)) => (Some(parts), None, vec![]),
            Some(compose::Better::View(led, tables)) => (None, led, tables),
            None => (None, None, vec![]),
        };
        // The first view of the page stays, or only the page as it was
        // painted is better. The columns are read again only now, so
        // that they change no choice between the other readings.
        let plain = painted.as_deref().map(side_by_side::plain);
        // A single marked-content sequence gives no order between
        // the columns. It can still prove that the words belong together.
        let follows = pdf.follows_tags(i);
        let one = || {
            spans.first().is_some_and(|s| {
                s.mcid.is_some()
                    && spans
                        .iter()
                        .all(|t| t.mcid == s.mcid && t.mcid_scope == s.mcid_scope)
            })
        };
        let first = first && !follows;
        let can_order = !tagged
            && plain != Some(None)
            && led.is_none()
            && accented.is_none()
            && !ordered
            && !steps
            && (!follows || !pdf.tags_tables(i) && one());
        let plain = plain.flatten();
        let columns = can_order
            .then(|| {
                let spread = first
                    .then(|| {
                        super::pdf_wrapped::unfold(pdf, i, spans, plain.as_deref().unwrap_or(view))
                    })
                    .flatten();
                spread
                    .or_else(|| side_by_side::recover(pdf, i, spans, view, plain.as_deref(), first))
            })
            .flatten();
        let painted = painted.filter(|_| columns.is_none());
        let view = columns.as_deref().or(led.as_deref()).unwrap_or(view);
        // The reading by rows leaves the names above the columns lines of text.
        let named = (ordered && painted.is_none())
            .then(|| entire::place(view, md, &mut tables, &more))
            .flatten();
        let (named, mut shapes) = named.unzip();
        let tags = tagged || pdf.follows_tags(i);
        let grown = grow::place(named.as_deref().unwrap_or(view), &tables, tags);
        let grown = grown.map(|(grown, more)| {
            shapes.get_or_insert_default().extend(more);
            grown
        });
        let grown = grown.or(named);
        let better = steps || painted.is_some() || led.is_some() || grown.is_some();
        let view = grown.as_deref().unwrap_or(view);
        let tags = pdf.follows_tags(i);
        let beside = gutters::recover(pdf, i, spans, (view, tags), painted.as_deref());
        // The accents of its letters are put back again.
        let beside = beside.filter(|(text, _)| {
            let new = super::pdf_accents::attach(pdf, i, text);
            let whole = new.is_some() || accented.is_none();
            if whole {
                accented = new;
            }
            whole
        });
        let painted = painted.filter(|_| beside.is_none());
        let (beside, others) = beside.unzip();
        // The last gutter pass can cut through both a display and
        // the line below it. Check the selected reading now.
        let selected = beside.as_deref().unwrap_or(view);
        let can_reorder = !tagged
            && !tags
            && !steps
            && accented.is_none()
            && others.as_ref().is_none_or(Vec::is_empty);
        let plain = can_reorder && !ordered && shapes.is_none();
        // The gutters beneath an abstract can extend into its side
        // notes, even when the first reading had the opening intact.
        if plain
            && let Some(sheet) = sheet
            && let Some(parts) = paper::read(spans, sheet, selected, painted.as_deref())
        {
            return Reading {
                bare: false,
                text: None,
                accented: None,
                painted: Some(parts),
                shapes: Vec::new(),
                ordered: false,
                better: true,
            };
        }
        // A quotation on consecutive article baselines can itself
        // trigger row ordering. Check the physical margins in that case too.
        let inset = || {
            if !can_reorder || shapes.as_ref().is_some_and(|s| !s.is_empty()) {
                return None;
            }
            inset::read(pdf, i, spans, sheet?, selected, painted.as_deref())
        };
        let articles = || {
            if !plain {
                return None;
            }
            turned::articles(spans, selected, painted.as_deref())
                .or_else(|| side_by_side::quotation(spans, selected, painted.as_deref(), sheet))
        };
        if let Some(text) = articles().or_else(inset) {
            return Reading {
                bare: true,
                text: Some(text),
                accented: None,
                painted: None,
                shapes: Vec::new(),
                ordered: false,
                better: true,
            };
        }
        Reading {
            bare: ordered || steps || columns.is_some() || beside.is_some(),
            text: beside.or(grown).or(columns).or(led).or(text),
            accented,
            painted,
            shapes: shapes.into_iter().chain(others).flatten().collect(),
            ordered,
            better,
        }
    }
}

/// What a page without ruled tables is written from.
struct Reading {
    /// The text, if a step has changed it, and the one with its accents.
    text: Option<String>,
    accented: Option<String>,
    /// The page as it was painted, in place of a text.
    painted: Option<Vec<compose::Part>>,
    /// Its tables with merged cells.
    shapes: Vec<TableShape>,
    /// Whether the rows of its tables were put in order.
    ordered: bool,
    /// Whether another reading took the place of the first view.
    better: bool,
    /// Whether the text has the bare signs of its lists.
    bare: bool,
}

/// The reading of a page that a thread has made before its turn, for the case that `write` has the same text and
/// needs no second reader.
struct Ahead {
    text: String,
    /// Whether nothing has written its lines again.
    first: bool,
    reading: Reading,
    /// What it leaves in the document for whoever asks.
    traces: Traces,
}

impl Ahead {
    fn of(
        pdf: &PdfDocument,
        i: usize,
        spans: &[TextSpan],
        (text, listed, size, sheet): (&str, &Listed, (f32, f32), Option<&Sheet>),
        cells: usize,
        notes: &links::Annotations,
    ) -> Option<Self> {
        let visual = super::pdf_flow::visual_order(spans);
        let visual = visual.as_deref();
        let values = pdf_numbers::Values::positioned(spans, visual);
        let mut regions = Vec::new();
        add_aligned(&mut regions, (spans, visual), text, &values, cells);
        if !regions.is_empty() {
            return None;
        }
        let mut text = text.to_owned();
        let (_, lines) = restore_lines(spans, visual, &mut text, size.0, &values);
        let first = !repair_fields(pdf, i, spans, visual, &mut text) && !lines;
        let (reading, traces) = pdf.read_ahead(i, || {
            let view = (&*text, listed, false);
            let finish = Finish::of(pdf, i, spans, view, &values, (size.1, sheet), notes);
            finish.read(pdf, i, spans, &text, sheet, (false, first))
        });
        Some(Self {
            text,
            first,
            reading,
            traces,
        })
    }
}

/// Adds the tables of amounts in aligned fields. A part of a longer table is none if the page has a reading by
/// the rows of its tables.
fn add_aligned(
    regions: &mut Vec<ruled::Region>,
    (spans, visual): (&[TextSpan], Option<&[&TextSpan]>),
    text: &str,
    values: &pdf_numbers::Values,
    cells: usize,
) {
    let Some(items) = visual else {
        if regions.is_empty()
            && let Some(table) = super::pdf_aligned::sloping(spans, text, cells)
        {
            regions.push(table);
        }
        return;
    };
    let by_rows = LazyCell::new(|| {
        row_order::recover(spans, text, values, || None, compose::Links::default).is_some()
    });
    super::pdf_aligned::supplement(regions, items, text, cells, &|| *by_rows);
}

/// Digits and lines that the text of a page has lost: whether some digits came
/// back, and whether its lines were written again.
fn restore_lines(
    spans: &[TextSpan],
    visual: Option<&[&TextSpan]>,
    md: &mut String,
    width: f32,
    values: &pdf_numbers::Values,
) -> (bool, bool) {
    let digits = pdf_numbers::restore(spans, md) > 0;
    let lines = visual.and_then(|items| super::pdf_flow::recover(items, md, width, values));
    let again = lines.is_some();
    if let Some(lines) = lines {
        *md = lines;
    }
    (digits, again)
}

/// Numbers and dates that the text of a page has torn: whether its lines were
/// written again from the glyphs.
fn repair_fields(
    pdf: &PdfDocument,
    i: usize,
    spans: &[TextSpan],
    visual: Option<&[&TextSpan]>,
    md: &mut String,
) -> bool {
    if let Some(items) = visual {
        super::pdf_fields::inline_numbers(pdf, i, items, md);
    }
    super::pdf_fields::repair(spans, visual, md);
    let lines = super::pdf_glyphs::recover(pdf, i, spans, md);
    let again = lines.is_some();
    if let Some(lines) = lines {
        *md = lines;
    }
    again
}

/// The glyphs without text of a page, if its lines were read.
fn blanks(sheet: Option<&Sheet>) -> &[super::pdf_sheet::Blank] {
    sheet.map_or(&[], |s| &s.blanks)
}

// The lines of a page and its ruled tables. If it has none, the third part are
// the paths that the Markdown reader can find a table by.
fn drawn(
    pdf: &PdfDocument,
    i: usize,
    size: (f32, f32),
    spans: &[TextSpan],
    cells: usize,
    outlines: Option<(&mut Vec<outlines::Drawing>, Rect)>,
) -> (
    Option<Arc<Sheet>>,
    Vec<ruled::Region>,
    Option<Vec<PathContent>>,
) {
    let Ok(mut paths) = pdf.extract_paths(i) else {
        return (None, Vec::new(), None);
    };
    // Share the table pass's paths. A native read never paints the page.
    if let Some((found, bounds)) = outlines {
        *found = outlines::find(&paths, spans, bounds);
    }
    let chars = pdf.extract_chars(i).unwrap_or_default();
    let blanks = super::pdf_sheet::Blank::of(&chars);
    let sheet = Sheet::new(i + 1, size, spans, &blanks, &paths, false);
    // A number and the digit of its note or exponent share a cell.
    let runs = paint::rebase_shared(spans, || Some(chars.clone()));
    let media = pdf.page_media_box(i).ok().flatten();
    let (_, low, _, top) = media.unwrap_or(PdfDocument::LETTER);
    let edges = low + 1.5..top - 1.5;
    let accents = || Loose::of(&chars, spans);
    let regions = ruled::regions(&paths, &runs, sheet.boxes(), cells, edges, &accents);
    let rules = regions.is_empty().then(|| {
        paths.retain(PathContent::is_table_primitive);
        paths
    });
    (Some(Arc::new(sheet)), regions, rules)
}

/// A PDF whose cross-reference table, catalog or page tree cannot be read,
/// even after the table is rebuilt from the objects themselves. Files cut
/// short in transfer, or with other data written over their end, are the
/// usual cause. The library's reason stays in brackets.
fn damaged(name: &str, what: &str, error: doctwill_pdf::Error) -> Error {
    use doctwill_pdf::Error as E;
    match error {
        E::InvalidHeader(_)
        | E::ParseError { .. }
        | E::InvalidXref
        | E::ObjectNotFound(..)
        | E::InvalidObjectType { .. }
        | E::UnexpectedEof
        | E::InvalidPdf(_)
        | E::CircularReference(_) => Error::Invalid(format!(
            "{name} cannot be read as a PDF{what} ({error}). The file may be damaged or cut short"
        )),
        other => invalid(other),
    }
}

fn open(bytes: Bytes, name: &str) -> Result<(PdfDocument, usize)> {
    // Reusing metrics across independent font dictionaries changed word
    // boundaries depending on batch order. Keep per-document caches only.
    static FONT_POLICY: std::sync::Once = std::sync::Once::new();
    FONT_POLICY.call_once(|| doctwill_pdf::set_global_font_cache_capacity(0));
    let name = if name.is_empty() { "The PDF" } else { name };
    let pdf = PdfDocument::from_bytes(bytes).map_err(|e| damaged(name, "", e))?;
    // Without its password a locked file reads as empty pages, which would
    // look like a scan. The empty password opens files that only restrict
    // printing or copying.
    if pdf.is_encrypted() {
        let locked = pdf.requires_password().map_err(|e| {
            Error::Invalid(format!(
                "{name} is encrypted in a way that cannot be undone here ({e}). Save a copy \
                 without encryption and read that"
            ))
        })?;
        if locked {
            return Err(Error::Invalid(format!(
                "{name} is protected by a password. Save a copy without the password and read that"
            )));
        }
    }
    let pages = pdf.page_count().map_err(|e| match e {
        // The empty password matched, yet the page tree did not decrypt.
        doctwill_pdf::Error::EncryptedPdf => Error::Invalid(format!(
            "{name} is encrypted, and its pages could not be decrypted. Save a copy without \
             encryption and read that"
        )),
        e => damaged(name, ": its pages cannot be found", e),
    })?;
    Ok((pdf, pages))
}

struct Prepared {
    document: super::pdf_upright::Upright,
    corners: Vec<(f32, f32)>,
    steady: bool,
    unverified: usize,
    unseen: super::pdf_unseen::Unseen,
}

/// Rendering and OCR must see the same fonts, text layer and page turns.
/// `masked` is for a reader of the text alone, see `pdf_unseen::shown`.
fn prepare(
    pdf: PdfDocument,
    pages: usize,
    (actual, content): (bool, usize),
    limits: &Limits,
    masked: bool,
) -> Prepared {
    let super::pdf_fonts::Corrected {
        pdf,
        unverified,
        steady,
        fonts,
    } = super::pdf_fonts::corrected(pdf, pages);
    // The page check already saw the decoded instructions. Only a
    // document that uses ActualText needs the pass over those entries.
    let pdf = if actual {
        pdf.prepare_page_index(pages);
        super::pdf_actual::shown(pdf, pages, limits.max_media_bytes).0
    } else {
        pdf
    };
    // Repairing fonts, hidden text or page turns can open a fresh
    // document. Finish its page index before a pass can read ahead.
    pdf.prepare_page_index(pages);
    let work = content.saturating_add(fonts * super::pdf_ahead::FONT);
    let threads = steady && work >= super::pdf_ahead::HIDDEN;
    let (pdf, unseen, looks) = super::pdf_unseen::shown(pdf, pages, threads, masked);
    pdf.prepare_page_index(pages);
    // Turned pages measure their boxes on the page as it is shown.
    let corners: Vec<(f32, f32)> = (0..pages).map(|i| corner(&pdf, i)).collect();
    let document = super::pdf_upright::open(pdf, pages, looks);
    document.pdf.prepare_page_index(pages);
    Prepared {
        document,
        corners,
        steady,
        unverified,
        unseen,
    }
}

fn visible_pictures<'a>(
    mut images: Vec<PdfImageHandle<'a>>,
    layers: &super::pdf_layers::Layers<'_>,
    page: usize,
) -> Vec<PdfImageHandle<'a>> {
    // A hidden picture cannot set the resolution of the visible page.
    if let Some(hidden) = layers.hidden(page, &images) {
        let mut gone = hidden.into_iter();
        images.retain(|_| !gone.next().unwrap_or(false));
    }
    images
}

/// Draw the same full pages as OCR. PNG export has no place for partial
/// results or warnings, so a missing page or image is an error here.
pub(super) fn render_pages(
    bytes: Vec<u8>,
    name: &str,
    dpi: Option<u32>,
    limits: &Limits,
    mut emit: impl FnMut(image::RgbImage) -> Result<()>,
) -> Result<()> {
    let (pdf, pages) = open(bytes.into(), name)?;
    let rebuilt = pdf.xref_reconstructed();
    if pages > limits.max_blocks {
        return Err(Error::Limit("max_blocks", limits.max_blocks));
    }
    if pages > limits.max_entries {
        return Err(Error::Limit("max_entries", limits.max_entries));
    }
    let checked = super::pdf_budget::bounded(pdf, pages, limits.max_output_bytes)?;
    if let Some(&(i, reason)) = checked.skipped.first() {
        return Err(invalid(format!("Page {} not read: {reason}.", i + 1)));
    }
    if let Some(&(i, reason)) = checked.partial.first() {
        return Err(invalid(format!("Page {}: {reason}.", i + 1)));
    }
    let known = (checked.actual, checked.content);
    let prepared = prepare(checked.pdf, pages, known, limits, false);
    let pdf = &prepared.document.pdf;
    let mut layers = super::pdf_layers::Layers::new(pdf, rebuilt);
    for i in 0..pages {
        doctwill_core::cancel::check()?;
        if let Some(reason) = layers.omission(i) {
            return Err(invalid(format!("Incomplete PDF page {}. {reason}", i + 1)));
        }
        let resolution = match dpi {
            Some(dpi) => dpi,
            None => {
                let (x, y, x2, y2) = pdf.get_page_media_box(i).map_err(invalid)?;
                let (spans, _) = pdf.layout_spans(i).map_err(invalid)?;
                let images = pdf.page_image_handles(i).unwrap_or_default();
                let images = visible_pictures(images, &layers, i);
                page_dpi(&spans, &images, (x2 - x, y2 - y), limits.max_pixels)
            }
        };
        let (image, failed, omitted) = render_at(pdf, i, resolution, limits.max_pixels)?;
        if omitted > 0 {
            return Err(invalid(format!(
                "Incomplete PDF page {}. Omitted {omitted} image placements after reaching the page drawing limit.",
                i + 1
            )));
        }
        if failed > 0 {
            return Err(invalid(format!(
                "Incomplete PDF page {}. Could not decode {failed} image(s).",
                i + 1
            )));
        }
        emit(image)?;
    }
    Ok(())
}

pub fn parse(out: &mut Builder, bytes: Bytes, session: &mut Session) -> Result<()> {
    let (pdf, pages) = open(bytes, &out.doc.metadata.filename)?;
    let rebuilt = pdf.xref_reconstructed();
    if pdf.incomplete_page_index() {
        session.incomplete = true;
        out.warn(
            "The PDF page index was damaged or cut short. Some pages or resources may be missing."
                .to_owned(),
        );
    }
    out.field("page_count", pages);
    super::properties::pdf(out, &pdf);
    super::properties::attachments(out, &pdf);
    if pages > out.limits.max_blocks {
        return Err(Error::Limit("max_blocks", out.limits.max_blocks));
    }
    let super::pdf_budget::CheckedPages {
        pdf,
        mut skipped,
        actual,
        partial,
        plain,
        content,
    } = super::pdf_budget::bounded(pdf, pages, out.limits.max_output_bytes)?;
    for &(index, reason) in &partial {
        session.incomplete = true;
        out.warn(format!("Page {}: {reason}.", index + 1));
    }
    let Prepared {
        mut document,
        corners,
        steady,
        unverified,
        mut unseen,
    } = {
        // Where pictures are read, handed out or counted, words behind masks stay pictures.
        let masked = !session.media() && !session.options.estimate_ocr;
        prepare(pdf, pages, (actual, content), &out.limits, masked)
    };
    let hidden = std::mem::take(&mut unseen.pages);
    unseen.tell(out, session, &mut skipped);
    if unverified > 0 {
        out.warn(format!(
            "Could not verify the character maps of {unverified} font(s). Check the text against the original."
        ));
    }
    // The library looks through all pages when it reads the first one, but not
    // if that one has no place above its origin. Pages drawn for OCR leave
    // fonts of their own among those that reading finds.
    let first = document
        .pdf
        .get_page_media_box(0)
        .is_ok_and(|area| area.3 > 0.);
    let steady = steady && document.steady && first && !session.ocr();
    if steady {
        document.pdf.reuse_header_spans();
    }
    let pdf = &document.pdf;
    if steady {
        let read = |i: usize| pdf.header_page(i);
        let find = |read: &mut dyn FnMut(usize) -> _| pdf.find_running_headers(read);
        let threads = content >= super::pdf_ahead::HEADS;
        super::pdf_ahead::in_order(pages, threads, read, find).map_err(invalid)?;
    }
    let estimate = session.options.estimate_ocr && !session.media();
    let ruled = !session.ocr() && !estimate;
    let cells = out.limits.max_cells;
    let notes = links::Annotations::of(pdf);
    let several = steady && pages >= super::pdf_ahead::MIN_PAGES;
    let edges = several.then(|| Edges::new(pdf, pages));
    let ahead = edges.as_ref().map(|edges| Whole {
        pages,
        notes: &notes,
        edges,
        turns: &document.turns,
    });
    let pictures = session.media() || session.options.image_references || estimate;
    let asked = (pictures, session.options.math);
    let view = |i: usize| View::of(pdf, i, ruled, cells, ahead, asked);
    let in_turn = Mutex::new(InTurn::default());
    // A page that OCR reads whole needs no more than the first question.
    let all = !session.ocr();
    let settle = |i: usize, view: &mut Result<View<'_>>| {
        if let Ok(view) = view
            && skipped.binary_search_by_key(&i, |(page, _)| *page).is_err()
        {
            view.settle(pdf, i, cells, &mut lock(&in_turn), all);
        }
    };
    super::pdf_ahead::in_turn(pages, steady, view, settle, |view| {
        write(
            out,
            session,
            &document,
            pages,
            (&corners, &notes, &hidden),
            (&skipped, &plain, rebuilt, &partial),
            (view, &in_turn),
        )
    })
}

fn lock(in_turn: &Mutex<InTurn>) -> MutexGuard<'_, InTurn> {
    in_turn.lock().unwrap_or_else(PoisonError::into_inner)
}

fn write<'p>(
    out: &mut Builder,
    session: &mut Session,
    document: &'p super::pdf_upright::Upright,
    pages: usize,
    (corners, notes, unseen): (&[(f32, f32)], &links::Annotations, &[usize]),
    bounded: super::pdf_budget::Reduced<'_>,
    (view, in_turn): (&mut dyn FnMut(usize) -> Result<View<'p>>, &Mutex<InTurn>),
) -> Result<()> {
    let super::pdf_upright::Upright {
        pdf,
        turns: upright,
        sides,
        ..
    } = document;
    let untagged = super::pdf_tags::Untagged::of(pdf, pages);
    let mut desk = Desk::default();
    let mut edges: Option<Edges> = None;
    let mut boxes = Map::new();
    let mut routes = Vec::new();
    let mut unread = Vec::new();
    let mut coded = Vec::new();
    let mut silent = WithoutText::default();
    let mut tracker = continuation::Tracker::default();
    let mut amounts = amounts::Amounts::default();
    let mut words = super::pdf_divided::Divided::default();
    let mut overleaf = overleaf::Overleaf::default();
    let mut rules = rules::Rules::default();
    let mut raised = super::pdf_raised::Raised::default();
    let mut linked = super::pdf_linked::Linked::default();
    let mut signs = super::pdf_marks::Signs::default();
    let mut formulas = super::pdf_formulas::Formulas::default();
    let mut titles = super::pdf_titles::Titles::default();
    let bookmarks = pdf.bookmarks(super::pdf_titles::MAX_TITLES);
    titles.look_for(&bookmarks);
    let mut catalog = catalog::Catalog::new(&out.limits, bookmarks, pages);
    let mut recovered = Vec::new();
    let mut restored = Vec::new();
    let mut review = Vec::new();
    let mut figure_text = Vec::new();
    let mut reflowed = Vec::new();
    let mut converted = Vec::new();
    let mut row_pages = Vec::new();
    let mut outline_pages = Vec::new();
    // The corner of each page that its boxes are measured from.
    let mut origins = Vec::new();
    let estimate = session.options.estimate_ocr && !session.media();
    // Whether `View::settle` has kept what it finds on the pages in their order.
    let settles = !session.ocr();
    let mut distinct = HashSet::new();
    let mut page_inputs = 0usize;
    // Bound repeated hashing of shared, compressed XObjects. Past the
    // budget, count placements separately (a conservative estimate).
    let mut budget = out.limits.max_media_bytes;
    let mut mask_work = pictures::Work::default();
    let mut first_byte = 0;
    let mut layers = super::pdf_layers::Layers::new(pdf, bounded.2);
    let mut skipped = bounded.0.iter().copied().peekable();
    for i in 0..pages {
        doctwill_core::cancel::check()?;
        let page = i + 1;
        if let Some((_, reason)) = skipped.next_if(|(index, _)| *index == i) {
            // The first page starts the read-ahead queue, even when
            // replaced by an empty page. Never OCR the replacement.
            let _ = view(i);
            session.incomplete = true;
            if let Some(text) = bounded.1.get(&i) {
                signs.read(page, std::iter::once(text.as_str()));
                if session.options.location_markers {
                    out.mark("page", page);
                }
                out.block(text, Kind::Text, Source::Page { page }, None)?;
                routes.push("native");
                out.warn(format!("Page {page}: {reason}."));
            } else {
                out.warn(format!("Page {page} not read: {reason}."));
                unread.push(page);
                routes.push("unread");
            }
            origins.push((0., 0.));
            first_byte = out.doc.content.len();
            continue;
        }
        if session.media()
            && let Some(reason) = layers.omission(i)
        {
            session.incomplete = true;
            out.warn(format!("Incomplete PDF page {page}. {reason}"));
        }
        let (first_block, first_figure) = (out.doc.blocks.len(), figure_text.len());
        let previous_byte = std::mem::replace(&mut first_byte, out.doc.content.len());
        if session.options.location_markers {
            out.mark("page", page);
        }
        let source = Source::Page { page };
        let View {
            assumed_size,
            media: (x, y, x2, y2),
            spans,
            slanted,
            crossed,
            drawings,
            outlines,
            mut sheet,
            ruled: direct_grid,
            regions,
            text: md,
            doubt: _,
            mut listed,
            mut bare,
            recovered: second,
            settled,
            plain,
            raised: runs,
            formulas: math,
            fraction_marks,
            ahead,
            heads,
            around: ready,
            pictures: handles,
        } = view(i)?;
        raised.read(page, runs);
        formulas.read(page, math);
        let turned = sides.get(&i).into_iter().flatten();
        let turned = turned.map(|side| side.text.as_str());
        let slanting = slanted.iter().map(|(_, line)| line.as_str());
        // Markdown escaping distinguishes a tag we supplied from one
        // printed literally in the PDF. Reuse the unmodified cached
        // layout for this check when a fraction introduced a tag.
        let printed = fraction_marks
            .then(|| pdf.page_layout(i).ok().map(|p| p.0))
            .flatten();
        let drawn = printed
            .as_deref()
            .unwrap_or(&spans)
            .iter()
            .chain(drawings.iter().flatten());
        let runs = drawn.map(|span| span.text.as_str());
        signs.read(page, runs.chain(slanting).chain(turned));
        catalog.fields(pdf, i, notes);
        let hidden = pdf.hidden_fields(i) + pdf.declined_texts(i);
        super::visibility::left_out(out, "text", hidden);
        let omitted = super::pdf_budget::OMITTED;
        if pdf.left_out_forms(i) && !bounded.3.contains(&(i, omitted)) {
            session.incomplete = true;
            out.warn(format!("Page {page}: {omitted}."));
        }
        let hidden = hidden > 0 || unseen.binary_search(&i).is_ok();
        let (missing, missing_fonts) = pdf.unmapped_glyphs(i);
        let unmapped = missing != 0;
        let substitutes = pdf.substitute_fonts(i);
        if !substitutes.is_empty() {
            out.warn(format!(
                "Page {page} used a substitute encoding for font(s) {}. Check the text against the original.",
                substitutes.join(", ")
            ));
        }
        if assumed_size {
            out.warn(format!(
                "Page {page} has no MediaBox. Assumed US Letter (612 × 792 points)."
            ));
        }
        if plain {
            out.warn(format!(
                "Page {page} used the PDF text layer without Markdown inference."
            ));
        }
        // The page a reader sees: the OCR reads it whole.
        let (vx, vy, vx2, vy2) = pdf.get_page_visible_box(i).unwrap_or((x, y, x2, y2));
        let height = y2 - y;
        let cell_limit = out.limits.max_cells;
        if second {
            recovered.push(page);
        }
        let empty =
            !direct_grid && md.trim().is_empty() && slanted.is_empty() && drawings.is_empty();
        let shows = empty.then(|| super::without_text::page(pdf, i));
        let blank = shows == Some(Shows::Nothing);
        let mut pictures = Vec::new();
        if let Some(handles) = handles {
            match handles.map(|all| visible_pictures(all, &layers, i)) {
                Ok(images) => pictures = images,
                Err(_) => {
                    session.incomplete = true;
                    out.warn(format!("Could not inspect page {page} images"));
                }
            }
        }
        if session.media() {
            let bounds = Rect::from_points(vx, vy, vx2, vy2);
            pictures.retain(|p| bounds.intersects(&p.bbox));
        }
        let coverage = pictures
            .iter()
            .map(|p| p.bbox.width * p.bbox.height)
            .sum::<f32>()
            / ((x2 - x) * (y2 - y)).max(1.);
        // Where nobody reads the pages, the text of a page with a ruled table is not written yet.
        let told = match direct_grid && session.hands() {
            true => Cow::from(spans.iter().map(|s| s.text.as_str()).collect::<String>()),
            false => Cow::from(&md),
        };
        let poor = (session.media() || estimate)
            && ((unmapped && pdf.has_unreadable_run(i)) || garbled(&told));
        let dominant = coverage >= 0.55
            && told
                .chars()
                .map(|c| if matches!(c, '一'..='鿿') { 3 } else { 1 })
                .sum::<usize>()
                < 200;
        let scope = session.services.scope;
        let page_ocr = scope == Scope::All
            || (scope != Scope::Pictures
                && (session.options.force_ocr || (empty && !blank) || poor || dominant));
        let covered =
            if coverage < 0.8 || scope == Scope::Pictures || !(session.media() || estimate) {
                HashSet::new()
            } else if scope == Scope::Auto && !page_ocr {
                pictures::scans(&mut pictures, &spans, Rect::from_points(vx, vy, vx2, vy2))
            } else {
                pictures.iter().map(|p| p.paint_order).collect()
            };
        let own_figures = !empty && !page_ocr && !outlines.is_empty();
        if own_figures && (!session.ocr() || scope == Scope::Pages) {
            outline_pages.push(page);
        }
        if estimate {
            if own_figures {
                page_inputs += outlines.len();
            }
            if page_ocr {
                page_inputs += 1;
            } else {
                let grids = tiles::grids(&pictures, out.limits.max_pixels.min(32_000_000));
                page_inputs += grids
                    .iter()
                    .filter(|grid| !covered.contains(&pictures[grid.cells[0]].paint_order))
                    .count();
                let tiles: HashSet<_> = grids.into_iter().flat_map(|g| g.cells).collect();
                for (index, pic) in pictures.iter().enumerate() {
                    if tiles.contains(&index)
                        || covered.contains(&pic.paint_order)
                        || pic.width < 48
                        || (pic.height >= 12
                            && (pic.height < 20
                                || u64::from(pic.width) * u64::from(pic.height) < 4096))
                    {
                        continue;
                    }
                    // A strip can join its neighbours, so its own hash
                    // cannot determine the identity of the final figure.
                    if pic.height >= 12
                        && pic.byte_size_compressed <= budget as u64
                        && let Ok(bytes) = pic.raw_compressed_bytes()
                    {
                        budget = budget.saturating_sub(bytes.len());
                        distinct.insert((pic.width, pic.height, super::services::digest(&bytes)));
                    } else {
                        page_inputs += 1;
                    }
                }
            }
        }
        let whole = session.ocr() && page_ocr;
        let mut read = false;
        let mut rendered = false;
        let mut raster = None;
        // A page whose answer is there already is not drawn again.
        let drawn = whole.then(|| session.drawn(i)).flatten();
        if session.media() && page_ocr && drawn.is_none() {
            if out.limits.max_pixels == 0 && whole {
                return Err(Error::Limit("max_pixels", 0));
            }
            let dpi = page_dpi(&spans, &pictures, (x2 - x, y2 - y), out.limits.max_pixels);
            let drawing = quietly(|| render_at(pdf, i, dpi, out.limits.max_pixels))
                .unwrap_or_else(|_| Err(invalid("internal error while drawing the page")));
            match drawing {
                Ok(image) => raster = Some(image),
                // The document stands without the picture of a page that nobody reads.
                Err(error) if !whole => media::refused(out, session, &source, error)?,
                Err(error @ Error::Limit(..)) => return Err(error),
                // Reading pictures must not cost the text. This page keeps
                // its text layer, and the other pages are read as usual.
                Err(error) => {
                    let reason = format!("page {page} could not be drawn: {error}");
                    session.skipped_image(out, &source, reason);
                    unread.push(page);
                }
            }
        }
        let raster = match (&raster, &drawn) {
            (Some((image, failed, omitted)), _) => Some((Look::Pixels(image), *failed, *omitted)),
            (None, Some(drawn)) => Some((Look::Drawn(drawn), 0, 0)),
            (None, None) => None,
        };
        if let Some((image, failed, omitted)) = raster {
            if omitted > 0 {
                session.incomplete = true;
                out.warn(format!(
                    "Incomplete PDF page {page}. Omitted {omitted} image placements after reaching the page drawing limit."
                ));
            }
            if failed > 0 {
                session.incomplete = true;
                out.warn(format!(
                    "Incomplete PDF page {page}. Could not decode {failed} image(s)."
                ));
            }
            let area = Rect {
                x: vx.min(vx2),
                y: vy.min(vy2),
                width: (vx2 - vx).abs(),
                height: (vy2 - vy).abs(),
            };
            if session.hands()
                && let Look::Pixels(image) = image
            {
                let place = Place {
                    object: "page",
                    ..Place::picture(source.clone())
                };
                let (sign, readings) = (out.doc.blocks.len(), out.doc.readings.len());
                let skip = picture::no_text(image);
                session.hand(out, image, &place, skip)?;
                for index in sign..out.doc.blocks.len() {
                    bbox(&mut boxes, index, area, height);
                }
                // What the caller has read on the page takes the place of its text, as with OCR.
                let given = out.doc.readings.get(readings).filter(|_| !whole);
                if let Some(reading) = given.filter(|r| r.end_block > r.start_block) {
                    let from = out.doc.blocks[reading.start_block].start;
                    let own = dominant && !empty && !poor;
                    if own && !clean_key(&out.doc.content[from..]).contains(&clean_key(&md)) {
                        out.block(md.trim(), Kind::Text, source.clone(), None)?;
                    }
                    read = true;
                }
            }
            rendered = true;
            // Where nobody reads the page, its own text goes on as it is.
            if whole {
                let n = session.services.context_pages;
                let mut context = Vec::new();
                let mut bytes = 0usize;
                for j in i.saturating_sub(n)..(i + 1 + n).min(pages) {
                    if i == j || matches!(image, Look::Drawn(_)) {
                        continue;
                    }
                    let pixels = out.limits.max_pixels.min(2_000_000);
                    let neighbor = match quietly(|| render(pdf, j, pixels)) {
                        Ok(Ok(neighbor)) => neighbor,
                        Ok(Err(error @ Error::Limit(..))) => return Err(error),
                        // It only gives context here and is told at its own turn.
                        _ => continue,
                    };
                    bytes = bytes.saturating_add(neighbor.len());
                    if bytes > out.limits.max_media_bytes {
                        return Err(Error::Limit("max_media_bytes", out.limits.max_media_bytes));
                    }
                    context.push(neighbor);
                }
                let place = Place {
                    source: source.clone(),
                    object: "page",
                    frame: None,
                    line: None,
                    neighbors: context,
                    png: None,
                    skip: None,
                };
                let first = out.doc.blocks.len();
                let blank = match image {
                    Look::Pixels(image) => failed > 0 && picture::no_text(image).is_some(),
                    Look::Drawn(_) => false,
                };
                if blank {
                    session.skipped_image(out, &source, "page image decode failed");
                    unread.push(page);
                } else if let Some(text) = session.read(out, image, place)? {
                    if failed == 0 && omitted == 0 {
                        session.drew(i, out);
                    }
                    // Every block of the page's text stands on the whole page.
                    for index in first..out.doc.blocks.len() {
                        bbox(&mut boxes, index, area, height);
                    }
                    if dominant && !empty && !poor && !clean_key(&text).contains(&clean_key(&md)) {
                        out.block(md.trim(), Kind::Text, source.clone(), None)?;
                    }
                    read = true;
                } else {
                    unread.push(page);
                }
            }
        }
        if unmapped {
            session.incomplete |= !read;
            let hint = if read {
                "Used OCR for the page."
            } else if empty && pdf.has_unmapped_type3(i) {
                "A Type 3 font draws the letters without a Unicode map. OCR may be required."
            } else {
                "OCR may be required."
            };
            let unit = if missing == 1 { "glyph" } else { "glyphs" };
            out.warn(format!(
                "Page {page} has unreadable text in font(s) {}. Omitted {missing} {unit} with no Unicode mapping. {hint}",
                missing_fonts.join(", ")
            ));
        }
        if !read && !empty {
            let page_start = out.doc.content.len();
            let settled = settled.unwrap_or_else(|| {
                let clear = !crossed && drawings.is_empty();
                let own = (&*spans, (x2 - x, height), clear && !second);
                let tables = (sheet.take(), regions);
                let secondary = &mut lock(in_turn).secondary;
                Settled::of(pdf, i, own, &md, tables, cell_limit, secondary)
            });
            if settled.recovered {
                recovered.push(page);
            }
            if settled.restored {
                restored.push(page);
            }
            if settled.reflowed {
                reflowed.push(page);
            }
            bare |= second || settled.recovered || settled.reflowed;
            let Settled {
                text: mut md,
                mut regions,
                values,
                ..
            } = settled;
            sheet = settled.sheet;
            if is_level(pdf, upright, i) {
                // The text of the pages close before.
                let close = out.doc.blocks.iter().rev().take_while(
                    |b| matches!(b.source, Source::Page { page: before } if before + 2 >= page),
                );
                let close = close.last().and_then(|b| out.doc.content.get(b.start..));
                let found = heads.unwrap_or_else(|| {
                    let edges = edges.get_or_insert_with(|| Edges::new(pdf, pages));
                    edges.look(pdf);
                    let place = (i, Rect::from_points(vx, vy, vx2, vy2));
                    edges.of(pdf, place, &spans, sheet.as_deref(), &drawings)
                });
                desk.start(found, close.unwrap_or_default());
            }
            if !settles {
                lock(in_turn).wrapped.read(page, &spans);
            }
            // The text around the grids, as it was painted or as the first view reads it, and the text of the page
            // without them with its last steps.
            let (mut composed, mut outer, mut finish) = (None, None, None);
            if !regions.is_empty() {
                let ready = Cell::new(ready);
                let compose = |regions: &[ruled::Region], last: bool| {
                    let areas: Vec<_> = regions.iter().map(|r| r.bbox).collect();
                    let texts = around(&spans, regions);
                    let first: Vec<String> = texts.iter().map(|t| t.1.clone()).collect();
                    // The first view of the text around the tables, if somebody asks for it.
                    let outside = OnceCell::new();
                    let read = || outside::read(pdf, i, &spans, &areas, &first, &desk, notes);
                    let view = || Some(outside::text(&outside.get_or_init(read).as_ref()?.1));
                    let same = |all: &Composed| all.view == md && all.areas == areas;
                    let laid = ready.take().filter(same).unwrap_or_else(|| {
                        let (view, sheet) = ((&*md, &listed), (height, sheet.as_deref()));
                        Composed::of(pdf, i, &spans, view, regions, sheet, (pages, notes))
                    });
                    let laid = laid.laid.and_then(|laid| laid.unless(view));
                    let view = match laid {
                        None if last => outside.into_inner().unwrap_or_else(read),
                        _ => None,
                    };
                    (texts, laid, view)
                };
                // Each table of amounts can be a part of a larger table, which the page has if it is
                // read without them.
                let grids = grids(&regions);
                let whole = (grids < regions.len())
                    .then(|| compose(&regions[..grids], false))
                    .filter(|(_, laid, _)| {
                        let tables = laid.iter().flatten().filter_map(compose::Part::table);
                        let tables: Vec<_> = tables.collect();
                        super::pdf_aligned::within(&regions[grids..], &tables, cell_limit)
                    });
                if whole.is_some() {
                    regions.truncate(grids);
                }
                let texts;
                (texts, composed, outer) = whole.unwrap_or_else(|| compose(&regions, true));
                let beside = match (&composed, &outer) {
                    (Some(parts), _) => loose::tables(parts),
                    (None, Some((_, pieces))) => pieces.iter().map(loose::rows).sum(),
                    (None, None) => 0,
                };
                let around = loose::Around::of(&regions, &texts, beside);
                // The first view of such a page is empty. It is asked for only where it can be better.
                let other = || View::of(pdf, i, false, cell_limit, None, (false, Math::Text));
                if around.loses()
                    && let Ok(other) = other()
                    && !other.plain
                {
                    let own = (&*spans, (x2 - x, height), false);
                    let none = (None, Some(Vec::new()));
                    let (view, secondary) = (&*other.text, &mut lock(in_turn).secondary);
                    let settled = Settled::of(pdf, i, own, view, none, cell_limit, secondary);
                    let view = (&*settled.text, &other.listed, false);
                    let geometry = (height, sheet.as_deref());
                    let last = Finish::of(pdf, i, &spans, view, &settled.values, geometry, notes)
                        .with(&regions);
                    let view = last.view(&settled.text, pdf.follows_tags(i));
                    if settled.regions.is_empty() && around.worse(&view, &texts, &spans) {
                        if settled.restored {
                            restored.push(page);
                        }
                        if settled.reflowed {
                            reflowed.push(page);
                        }
                        bare = other.bare || settled.reflowed;
                        listed = other.listed;
                        regions.clear();
                        composed = None;
                        md.clone_from(&settled.text);
                        finish = Some((settled.text, last));
                    }
                }
            }
            let printed = crowded::Printed::of(&spans).with_sheet(sheet.as_deref());
            for region in &mut regions {
                printed.drawn(&mut region.fields, &mut region.merges);
            }
            if regions.is_empty() && composed.is_none() {
                let before = &out.doc.content[previous_byte..first_byte];
                let mut tagged = false;
                // The text that the tags hide is welcome, but not another order
                // of the lines of the page.
                if let Some(alt) = untagged.complete(i, &spans, &md, before)
                    && compose::keeps_lines(&spans, &md, &alt, (height, blanks(sheet.as_deref())))
                {
                    md = alt;
                    tagged = true;
                    if reflowed.last() != Some(&page) {
                        reflowed.push(page);
                    }
                }
                let first = reflowed.last() != Some(&page) && recovered.last() != Some(&page);
                let how = (tagged, first);
                let Reading {
                    text,
                    accented,
                    painted,
                    shapes,
                    ordered,
                    better,
                    bare: again,
                } = match (finish, ahead) {
                    (Some((from, finish)), _) if !tagged && from == md => {
                        finish.read(pdf, i, &spans, &md, sheet.as_deref(), how)
                    }
                    (None, Some(ahead)) if !tagged && ahead.first == first && ahead.text == md => {
                        pdf.leave(i, ahead.traces);
                        ahead.reading
                    }
                    _ => {
                        let geometry = (height, sheet.as_deref());
                        let view = (&*md, &listed, tagged);
                        Finish::of(pdf, i, &spans, view, &values, geometry, notes).read(
                            pdf,
                            i,
                            &spans,
                            &md,
                            sheet.as_deref(),
                            how,
                        )
                    }
                };
                if ordered {
                    row_pages.push(page);
                }
                if better && reflowed.last() != Some(&page) {
                    reflowed.push(page);
                }
                let view = text.as_deref().unwrap_or(&md);
                converted.push(page);
                let mut merged = merged::Tables::of(pdf, i).with(shapes);
                if let Some(mut parts) = painted {
                    merged.give(&mut parts);
                    printed.parts(&mut parts);
                    painted_page(
                        out,
                        parts,
                        vec![],
                        &mut tracker,
                        (page, height, &spans),
                        &mut desk,
                        &mut boxes,
                    )?;
                } else {
                    // Accents put back on their letters are found without them.
                    let (view, key): (&str, fn(&str) -> String) = match &accented {
                        Some(accented) => (accented, super::pdf_accents::key),
                        None => (view, clean_key),
                    };
                    // Lines that were written again have the bare signs of their lists.
                    let again = bare || tagged || again;
                    let items = again.then(|| listed.mark(view)).flatten();
                    let text = (items.as_deref().unwrap_or(view), key);
                    let pages = || pages;
                    let drawn = sheet.as_deref().map_or(&[][..], Sheet::boxes);
                    let known = gaps::Page::new(view, &pages, drawn).placed(&spans);
                    page_text(
                        out,
                        &spans,
                        text,
                        (ordered, merged, known, &printed),
                        (page, height),
                        &mut desk,
                        &mut boxes,
                    )?;
                }
            } else if let Some(mut parts) = composed {
                printed.parts(&mut parts);
                if reflowed.last() != Some(&page) {
                    reflowed.push(page);
                }
                painted_page(
                    out,
                    parts,
                    regions,
                    &mut tracker,
                    (page, height, &spans),
                    &mut desk,
                    &mut boxes,
                )?;
            } else if let Some(texts) = outer {
                converted.push(page);
                let merged = merged::Tables::of(pdf, i);
                let place = (page, height);
                let drawn = sheet.as_deref().map_or(&[][..], Sheet::boxes);
                outside_page(
                    out,
                    texts,
                    (regions, merged),
                    (&mut tracker, pages, drawn),
                    place,
                    &mut desk,
                    &mut boxes,
                )?;
            } else {
                let place = (page, height);
                ruled_page(
                    out,
                    &spans,
                    regions,
                    &mut tracker,
                    place,
                    &mut desk,
                    &mut boxes,
                )?;
            }
            if let Some(current) = &sheet {
                words.read(current);
                let mended =
                    super::pdf_torn::mend(out, first_block, current, &mut boxes, &mut words)?;
                if mended && reflowed.last() != Some(&page) {
                    reflowed.push(page);
                }
            }
            if !drawings.is_empty() {
                figure::insert(
                    out,
                    &drawings,
                    first_block,
                    (page, height),
                    &mut boxes,
                    &mut figure_text,
                    &mut words,
                )?;
            }
            // The numbers of the furniture are still on the page.
            let shown = &out.doc.content[page_start..];
            let checked = amounts.read(page, &spans, shown);
            let shown = checked.as_ref();
            let missing = match desk.taken() {
                kept if kept.is_empty() => values.missing(shown),
                kept => values.missing(&format!("{shown}\n{kept}")),
            };
            if missing != 0 {
                review.push(json!({"page":page,"unmatched":missing}));
                out.warn(format!("Check page {page} against the original. The rendered text did not match {missing} numeric field(s)."));
            }
        } else if !whole
            && !read
            && !unmapped
            && let Some(shows) = shows
        {
            match hidden {
                true => silent.add_unseen(page, shows),
                false => silent.add(page, shows),
            }
        }
        if !read {
            for (rect, line) in slanted {
                if desk.stamp(&line, Some(&rect)) {
                    continue;
                }
                bbox(&mut boxes, out.doc.blocks.len(), rect, height);
                out.block(&line, Kind::Text, source.clone(), None)?;
            }
        }
        if !rendered {
            if session.options.image_references && !session.media() {
                // Context and citations only need placement. Keep the
                // original pixel ceiling for callers requesting image data.
                for pic in pictures {
                    if pic.width < 12 && pic.height < 12 {
                        continue;
                    }
                    bbox(&mut boxes, out.doc.blocks.len(), pic.bbox, height);
                    out.block(
                        &format!("[Image {} × {}]", pic.width, pic.height),
                        Kind::Image,
                        source.clone(),
                        None,
                    )?;
                }
            } else if session.media() {
                if own_figures && scope != Scope::Pages {
                    outlines::read(out, session, &source, (pdf, i), &outlines, |range, rect| {
                        for index in range {
                            bbox(&mut boxes, index, rect, height);
                        }
                    })?;
                }
                extract_pictures(
                    out,
                    session,
                    source,
                    pictures,
                    (&covered, height, &mut boxes),
                    (pdf, i, upright.get(&i)),
                    &mut mask_work,
                )?;
            }
        }
        let blocks = first_block..out.doc.blocks.len();
        let contents = entries::settle(&mut out.doc, blocks.clone(), &|| pages);
        titles.leave(contents.lines, contents.entries);
        if !read && !upright.contains_key(&i) && notes.page(i).is_none() && !spans.is_empty() {
            pdf.with_paths(i, |paths| rules.page(i + 1, &spans, paths));
        }
        if pages > 1 && !session.options.location_markers {
            overleaf.read(&overleaf::Page {
                doc: &out.doc,
                blocks: blocks.clone(),
                spans: if read { &[] } else { &spans },
                boxes: &boxes,
                height,
            });
        }
        if let Some(current) = sheet.as_deref().filter(|_| !read) {
            // What was read in a picture stands behind the text of the page, with the place of the
            // picture. None of it is a title of the page.
            let figure = |block: &usize| {
                let reading = out.doc.blocks[*block].reading;
                reading.is_some_and(|at| out.doc.readings[at].object == "picture")
            };
            let end = blocks.clone().find(figure).unwrap_or(blocks.end);
            let texts = blocks.start..end;
            titles.read(&out.doc, &boxes, (current, height, &desk), texts);
        }
        if let Some(turn) = upright.get(&i) {
            let blocks = first_block..out.doc.blocks.len();
            turn.restore(&mut boxes, blocks, &mut figure_text[first_figure..]);
        }
        let sides = sides.get(&i).into_iter().flatten();
        let mut shown = super::pdf_upright::Shown::from(first_byte, &spans);
        for side in sides {
            let (y, height) = side.place;
            if margin(y, height) && numbered(&side.text, page) {
                desk.aside(y > height * 0.5, &side.text);
                continue;
            }
            if !desk.stamp(&side.text, None) && shown.lacks(side, &out.doc.content) {
                boxes.insert(out.doc.blocks.len().to_string(), side.bbox.clone());
                out.block(&side.text, Kind::Text, Source::Page { page }, None)?;
            }
        }
        // A button over a picture can lead somewhere even when there is
        // no text block. Its address must not depend on image_references.
        // On a page that was turned the areas of the links are not.
        if notes.page(i).is_some() && !upright.contains_key(&i) {
            let links = notes.links(pdf, i);
            let first = out.doc.blocks.get(first_block).filter(|_| !read);
            let text = first.map_or("", |block| &out.doc.content[block.start..]);
            if !links.addresses().is_empty()
                && let Ok(bounds) = pdf.get_page_visible_box(i)
            {
                catalog.links(page, &links, text, bounds);
            }
            if first.is_some() {
                linked.read(page, links.addresses(), text, &spans, |runs| {
                    pdf.linked_spans(i, runs)
                });
            }
        }
        let at = match upright.get(&i) {
            Some(turn) if !turn.shown => corners.get(i).copied().unwrap_or_default(),
            _ => corner(pdf, i),
        };
        if at != (0., 0.) {
            for block in first_block..out.doc.blocks.len() {
                if let Some(value) = boxes.get_mut(&block.to_string()) {
                    from_corner(value, at, false);
                }
            }
            for figure in &mut figure_text[first_figure..] {
                for run in figure["runs"].as_array_mut().into_iter().flatten() {
                    from_corner(&mut run["bbox_pt"], at, false);
                }
            }
        }
        origins.push(at);
        desk.finish(page);
        if let Some(sheet) = sheet.filter(|_| !read && !settles) {
            lock(in_turn).parts.add(pdf, sheet);
        }
        if !read {
            for font in pdf.coded_fonts(i) {
                if coded.len() < 16 && !coded.contains(&font) {
                    coded.push(font);
                }
            }
        }
        routes.push(if read {
            "ocr"
        } else if blank {
            "blank"
        } else if empty {
            "unread"
        } else {
            "native"
        });
    }
    desk.restore(out)?;
    if pdf.incomplete_operands() {
        session.incomplete = true;
        out.warn("An unclosed PDF operand was skipped. Some page text may be missing.".into());
    }
    for page in pdf.unread_rest() {
        session.incomplete = true;
        out.warn(format!(
            "Page {} has more text commands than the limit allows. Any text behind the limit was left out.",
            page + 1
        ));
    }
    if !outline_pages.is_empty() {
        let plural = if outline_pages.len() == 1 { "" } else { "s" };
        out.warn(format!(
            "Possible text drawn as outlines on page{plural} {}. OCR may be required.",
            super::without_text::ranges(&outline_pages)
        ));
    }
    if !coded.is_empty() {
        out.warn(format!(
            "The text in font(s) {} is given in the codes of the font, not in Unicode letters. OCR may be required.",
            coded.join(", ")
        ));
    }
    if pdf.flattened_tags() {
        out.warn(
            "Deeply nested PDF structure was flattened. Check the reading order against the page."
                .into(),
        );
    }
    let InTurn {
        secondary,
        wrapped,
        parts,
    } = std::mem::take(&mut *lock(in_turn));
    if secondary.large {
        out.warn(format!(
            "Complex pages were not read a second time: the object streams of this PDF would take more than {} GiB of memory. Some painted labels may be missing.",
            super::pdf_held::MAX_HELD >> 30
        ));
    }
    words.join(&mut out.doc);
    let divide = wrapped.soft_divides();
    wrapped.join(&mut out.doc);
    super::pdf_divided::print_soft_hyphens(&mut out.doc, divide);
    titles.settle(&mut out.doc, &pdf.pages_with_tagged_headings());
    if estimate {
        out.field("ocr_candidates", page_inputs + distinct.len());
    }
    silent.report(out, "layer on", "page", true);
    out.field("page_routes", routes);
    catalog.finish(out);
    let furniture = desk.into_values();
    if !furniture.is_empty() {
        out.field("page_furniture", furniture);
    }
    if !tracker.links.is_empty() {
        out.field("table_continuations", tracker.links);
    }
    let mut parts = parts.take(pdf);
    for part in &mut parts {
        for (page, side) in [("previous", "previous_box"), ("page", "box")] {
            let index = part[page]
                .as_u64()
                .and_then(|page| (page as usize).checked_sub(1));
            if let Some(turn) = index.and_then(|page| upright.get(&page)) {
                turn.place(&mut part[side]);
            }
            if let Some(&at) = index.and_then(|page| origins.get(page)) {
                from_corner(&mut part[side], at, true);
            }
        }
    }
    if !parts.is_empty() {
        out.field("table_parts", parts);
    }
    if !figure_text.is_empty() {
        out.field("figure_text", figure_text);
    }
    if !review.is_empty() {
        out.field("numeric_review", review);
    }
    if !row_pages.is_empty() {
        out.field("ordered_table_pages", row_pages);
    }
    if !reflowed.is_empty() {
        out.field("reflowed_pages", reflowed);
    }
    if !restored.is_empty() {
        out.field("restored_digit_pages", restored);
    }
    if !recovered.is_empty() {
        out.field("recovered_pages", recovered);
    }
    out.field("block_boxes", Value::Object(boxes));
    if !unread.is_empty() {
        out.field("unread_pages", unread);
    }
    super::pdf_ligatures::finish(&mut out.doc);
    if raised.mark(&mut out.doc, out.limits.max_output_bytes) {
        values::settle(&mut out.doc);
    }
    linked.mark(&mut out.doc, out.limits.max_output_bytes);
    signs.finish(&mut out.doc, &converted, out.limits.max_output_bytes);
    formulas.finish(
        &mut out.doc,
        session.options.math,
        out.limits.max_output_bytes,
    );
    amounts.finish(&mut out.doc, out.limits.max_output_bytes);
    rules.finish(&mut out.doc, out.limits.max_output_bytes);
    overleaf.join(&mut out.doc);
    counted_titles(&mut out.doc, out.limits.max_output_bytes);
    merged::register(out)
}

/// A series of numbered headings in the body type. Exclude illustrations
/// and page furniture by requiring section labels and full paragraphs.
fn counted_titles(doc: &mut doctwill_core::Document, limit: usize) {
    let mut entries = Vec::new();
    for (i, pair) in doc.blocks.windows(2).enumerate() {
        let (a, b) = (&pair[0], &pair[1]);
        if a.kind != Kind::Text
            || b.kind != Kind::Text
            || a.source != b.source
            || a.reading.is_some()
            || b.reading.is_some()
            || a.end - a.start > 60
            || doc.unescaped.contains_key(&i)
        {
            continue;
        }
        let Some((label, n)) = doc.content[a.start..a.end].split_once(' ') else {
            continue;
        };
        if !matches!(
            label.to_lowercase().as_str(),
            "example"
                | "exercise"
                | "lesson"
                | "problem"
                | "case"
                | "section"
                | "chapter"
                | "beispiel"
                | "fall"
                | "aufgabe"
                | "exemple"
                | "ejemplo"
                | "exercice"
                | "ejercicio"
        ) {
            continue;
        }
        let Ok(n) = n.parse::<u16>() else { continue };
        let below = &doc.content[b.start..b.end];
        if below.split_whitespace().take(12).count() == 12 && below.ends_with(['.', '!', '?']) {
            entries.push((i, label.to_owned(), n));
        }
    }
    let mut edits = Vec::new();
    for series in entries.chunk_by(|a, b| a.1 == b.1 && a.2.checked_add(1) == Some(b.2)) {
        if series.len() < 3
            || series.len() * 2 > limit.saturating_sub(doc.content.len() + edits.len() * 2)
        {
            continue;
        }
        for (i, _, _) in series {
            let b = &mut doc.blocks[*i];
            b.kind = Kind::Heading;
            b.level = Some(1);
            edits.push((
                b.start..b.end,
                format!("# {}", &doc.content[b.start..b.end]),
            ));
        }
    }
    crate::pdf_divided::replace(
        doc,
        edits.iter().map(|(r, t)| (r.clone(), t.as_str())).collect(),
    );
}

// A scanner can store one illustration as abutting image XObjects. Test
// the pixel floor on the assembled illustration, not on each individual band.
fn extract_pictures(
    out: &mut Builder,
    session: &mut Session,
    source: Source,
    mut pictures: Vec<doctwill_pdf::extractors::images::PdfImageHandle<'_>>,
    (covered, height, boxes): (&HashSet<usize>, f32, &mut Map<String, Value>),
    sheet: (&PdfDocument, usize, Option<&super::pdf_upright::Turn>),
    mask_work: &mut pictures::Work,
) -> Result<()> {
    if pictures.is_empty() {
        return Ok(());
    }
    // Small ones among them never come to be read.
    session.passed();
    if !session.hands() {
        pictures.retain(|p| !covered.contains(&p.paint_order));
        if pictures.is_empty() {
            return Ok(());
        }
    }
    // Exported scans still have a place, with a reason for skipping OCR.
    let scope = session.scope;
    let place = (covered, height, boxes);
    let result = place_pictures(out, session, &source, pictures, sheet, mask_work, place);
    session.scope = scope;
    result
}

fn place_pictures(
    out: &mut Builder,
    session: &mut Session,
    source: &Source,
    mut pictures: Vec<doctwill_pdf::extractors::images::PdfImageHandle<'_>>,
    (pdf, page, turn): (&PdfDocument, usize, Option<&super::pdf_upright::Turn>),
    mask_work: &mut pictures::Work,
    (covered, height, boxes): (&HashSet<usize>, f32, &mut Map<String, Value>),
) -> Result<()> {
    let scope = session.scope;
    let small = session.hands();
    // What a caller gets counts by its file. The room for the work on it is another one.
    let room_for_work = match small {
        true => out.limits.max_media_bytes.max(64 << 20),
        false => out.limits.max_media_bytes,
    };
    // Every reading has an entry of its own. Pictures for the caller have none.
    let room = |out: &Builder| small || out.doc.readings.len() < out.limits.max_entries;
    let paint = quietly(|| pictures::Page::read(pdf, page)).unwrap_or_default();
    // A temporary turn used only for text layout is not the viewer's
    // rotation. A real /Rotate folded into the content already counts.
    let undo = turn
        .filter(|t| !t.shown)
        .map(|t| t.back())
        .unwrap_or_default();
    let rotation = pdf.get_page_rotation(page).unwrap_or(0);
    let mut groups = pictures::groups(&mut pictures, out.limits.max_pixels.min(32_000_000));
    let reuse = pictures::Reuse::plan(&paint, &pictures, mask_work);
    let mut short_drawings = HashSet::new();
    // What is read from a picture, and its sign, stand where the picture does.
    let mut read_from: Option<(usize, Rect)> = None;
    let mut stand = |out: &Builder, next: Option<Rect>| {
        let end = out.doc.blocks.len();
        if let Some((first, rect)) = read_from.take() {
            (first..end).for_each(|block| bbox(boxes, block, rect, height));
        }
        read_from = next.map(|rect| (end, rect));
    };
    while let Some((range, split, columns)) = groups.pop_front() {
        let group = &pictures[range.clone()];
        stand(out, group.iter().map(|h| h.bbox).reduce(|a, b| a.union(&b)));
        let pic = &group[0];
        session.scope = if covered.contains(&pic.paint_order) {
            Scope::Pages
        } else {
            scope
        };
        let window = paint.window(pic);
        if window == pictures::Window::Hidden
            && group
                .iter()
                .all(|h| paint.window(h) == pictures::Window::Hidden)
        {
            continue;
        }
        if group.len() > 1 {
            doctwill_core::cancel::check()?;
            if !room(out) {
                session.skipped_image(out, source, "PDF picture count exceeds max_entries");
                continue;
            }
            let direction = pictures::direction(pic, rotation, undo);
            let key = pictures::group_key(group, columns, direction, &paint);
            if let Some(key) = &key
                && session.came(out, key, source)?
            {
                continue;
            }
            let retry = key
                .as_ref()
                .is_some_and(|k| mask_work.split_groups.contains(k));
            let result = quietly(|| {
                if retry {
                    return Ok(None);
                }
                pictures::assemble(group, columns, &paint, out.limits, mask_work, small)
            });
            if !retry && split.is_none() && matches!(result, Ok(Ok(None))) {
                // Even joined, these bands are below the OCR size floor.
                continue;
            } else if let Ok(Ok(Some(im))) = result {
                let start = out.doc.readings.len();
                media::pixels(out, session, source.clone(), direction.apply(im))?;
                session.remember(out, key, start);
            } else {
                mask_work.split_groups.extend(key);
                // A bad tile or an incompatible mask must not take the
                // other strips with it. Try each once through the ordinary
                // placement path, which also handles hidden ink and repeats.
                let drawing = split.unwrap_or(range.start);
                for i in range.rev() {
                    groups.push_front((i..i + 1, Some(drawing), 1));
                }
            }
            continue;
        }
        if let Some(drawing) = split
            && pic.height < 20
            && !small
        {
            if short_drawings.insert(drawing) {
                session.skipped_image(
                    out,
                    source,
                    "PDF strips below OCR size after splitting a drawing",
                );
            }
            continue;
        }
        let masked = pic.has_mask();
        let id = pic.object_ref().filter(|_| masked);
        if id.is_some_and(|r| mask_work.refused.contains(&r)) {
            continue;
        }
        if !small && !masked && (pic.width < 48 || pic.height < 20) {
            continue;
        }
        if session.full() {
            continue;
        }
        if let Err(error) = media::check_pixels(out, pic.width, pic.height) {
            mask_work.refused.extend(id);
            media::refused(out, session, source, error)?;
            continue;
        }
        let limits = out.limits;
        let direction = pictures::direction(pic, rotation, undo);
        if masked {
            let (w, h, mask_id) = match quietly(|| pic.painted_size()) {
                Ok(Ok(size)) => size,
                _ => {
                    mask_work.refused.extend(id);
                    session.skipped_image(out, source, "invalid PDF mask size");
                    continue;
                }
            };
            if let Err(error) = media::check_pixels(out, w, h) {
                mask_work.refused.extend(id);
                session.skipped_image(out, source, error);
                continue;
            }
            if !small && (w < 48 || h < 20 || u64::from(w) * u64::from(h) < 4096) {
                continue;
            }
            let Some(mut colors) = paint.colors(pic) else {
                continue;
            };
            if !room(out) {
                session.skipped_image(out, source, "PDF picture count exceeds max_entries");
                continue;
            }
            let key = pic
                .object_ref()
                .map(|id| window.key(mask_work.key(id, &mut colors, direction)));
            if let Some(key) = &key
                && session.came(out, key, source)?
            {
                continue;
            }
            let start = out.doc.readings.len();
            if window != pictures::Window::Whole && !mask_work.allow_crop(pic, w, h) {
                session.skipped_image(out, source, "PDF crop exceeds decoder work budget");
                continue;
            }
            if !mask_work.enlarge(
                mask_id,
                u64::from(pic.width) * u64::from(pic.height),
                u64::from(w) * u64::from(h),
            ) {
                mask_work.refused.extend(id);
                if mask_id.is_none_or(|r| mask_work.refused.insert(r)) {
                    session.skipped_image(
                        out,
                        source,
                        "PDF shared mask enlargement exceeds decoder work budget",
                    );
                }
                continue;
            }
            match quietly(|| {
                colors
                    .paint(pic, limits.max_pixels, room_for_work)
                    .map(|im| window.picture(im, direction))
            }) {
                Ok(Ok(image)) => {
                    media::pixels(out, session, source.clone(), image)?;
                }
                Ok(Err(e)) => {
                    mask_work.refused.extend(id);
                    session.skipped_image(out, source, e)
                }
                Err(_) => {
                    mask_work.refused.extend(id);
                    session.skipped_image(out, source, "page image mask decode failed")
                }
            }
            session.remember(out, key, start);
            continue;
        }
        let window = reuse.window(pic, window);
        if !room(out) {
            session.skipped_image(out, source, "page image decode failed");
            continue;
        }
        let key = pictures::Work::plain_key(pic, direction).map(|key| window.key(key));
        if let Some(key) = &key
            && session.came(out, key, source)?
        {
            continue;
        }
        let start = out.doc.readings.len();
        if window != pictures::Window::Whole && !mask_work.allow_crop(pic, pic.width, pic.height) {
            session.skipped_image(out, source, "PDF crop exceeds decoder work budget");
            continue;
        }
        match quietly(|| {
            pic.decoded_pixels(limits.max_pixels, room_for_work)
                .map(|im| window.picture(im, direction))
        }) {
            Ok(Ok(image)) => {
                media::pixels(out, session, source.clone(), image)?;
            }
            _ => session.skipped_image(out, source, "page image decode failed"),
        }
        session.remember(out, key, start);
    }
    stand(out, None);
    Ok(())
}

/// Layout is inferred from what a file draws, and no list of odd pages is
/// complete. An error or a panic in it costs the page its layout only. The
/// page is then read from the text layer, and the other pages as always.
fn markdown_page(
    pdf: &PdfDocument,
    page: usize,
    options: &doctwill_pdf::converters::ConversionOptions,
    rules: Option<Vec<PathContent>>,
) -> Option<String> {
    let md = quietly(|| pdf.body_markdown(page, options, rules))
        .ok()?
        .ok()?;
    Some(links::joined(&md).unwrap_or(md))
}

// Markdown layout inference can lose fields on dense forms. Select the
// alternative native text view only if it preserves more original content.
// Counts are per page so repeated digits on other pages cannot hide a loss.
// Tells also whether these are the bare lines of that view.
fn preserve_text(pdf: &PdfDocument, page: usize, spans: &[TextSpan], md: String) -> (String, bool) {
    // A lone symbol can be the whole page. Markdown can discard it as
    // ornament. Require agreement with the native reading and exclude
    // artifacts before keeping the span's own text.
    if md.trim().is_empty()
        && let [span] = spans
        && span.artifact_type.is_none()
        && !span.text.trim().is_empty()
        && pdf
            .extract_text(page)
            .is_ok_and(|s| s.trim() == span.text.trim())
    {
        return (span.text.trim().to_owned(), false);
    }
    let mut expected = Tally::default();
    let mut total = 0usize;
    // The letter "o" alone is the sign of an item, for which the view has a dash.
    for span in spans.iter().filter(|s| s.text.trim() != "o") {
        for c in span.text.chars().filter(|c| c.is_letter_or_digit()) {
            *expected.of(c) += 1;
            total += 1;
        }
    }
    let missing = |text: &str| {
        let mut left = expected.clone();
        let mut lost = total;
        for c in text.chars() {
            let left = left.of(c);
            if *left > 0 {
                *left -= 1;
                lost -= 1;
            }
        }
        lost
    };
    let lost = missing(&md);
    // A table inferred from alignment can separate a form's field
    // numbers from their labels or discard them. Compare the same
    // rendered page without inferred tables before accepting a loss.
    if md.contains("|---") && md.len() <= 64_000 {
        use super::pdf_numbers::{form_labels, matches};
        let labels = form_labels(spans);
        if labels.len() >= 3 {
            let kept = matches(&labels, &md);
            let alt = doctwill_pdf::converters::ConversionOptions {
                extract_tables: false,
                ..Default::default()
            };
            if kept + 2 <= labels.len()
                && let Some(plain) = markdown_page(pdf, page, &alt, None)
                && matches(&labels, &plain) >= kept + 2
                && missing(&plain) <= lost
                && super::pdf_evidence::keeps_words(&md, &plain)
            {
                return (plain, false);
            }
        }
    }
    // A missing currency symbol changes the meaning of a number.
    // Prefer a complete reading of the same text layer if it recovers
    // positioned amounts and retains the other values and words.
    let currency = |c: char| matches!(c, '€' | '£' | '¥' | '$');
    if spans
        .iter()
        .flat_map(|s| s.text.chars())
        .filter(|&c| currency(c))
        .count()
        > md.chars().filter(|&c| currency(c)).count()
        && !md.contains("](")
        && let Ok(text) = pdf.body_text(page)
        && missing(&text) <= lost
        && super::pdf_evidence::keeps_words(&md, &text)
    {
        let positions = super::pdf_flow::visual_order(spans);
        let values = super::pdf_numbers::Values::positioned(spans, positions.as_deref());
        if values.improves(&md, &text)
            && super::pdf_numbers::Values::in_text(&md).missing(&text) == 0
        {
            return (text.trim().to_string(), true);
        }
    }
    let nums = super::pdf_evidence::NumberShape::of(&md);
    let check_runs =
        nums.digits >= 80 && nums.isolated >= 10 && md.chars().any(|c| matches!(c, '一'..='鿿'));
    let check_missing = lost >= 4 && lost * 100 >= total;
    if !check_runs && !check_missing {
        return (md, false);
    }
    if let Ok(text) = pdf.body_text(page)
        && ((check_missing && missing(&text) * 2 < lost)
            || (check_runs
                && nums.fragmented_against(&super::pdf_evidence::NumberShape::of(&text))
                && missing(&text) <= lost + 1))
    {
        let lines: Vec<_> = text
            .lines()
            .map(str::trim_end)
            .filter(|s| !s.is_empty())
            .collect();
        return (lines.join("\n\n"), true);
    }
    (md, false)
}

#[cfg(test)]
mod tests {
    use super::super::pdf_update::sample::pages;
    use super::*;

    #[test]
    fn a_heading_ends_with_its_line() {
        for (md, paragraphs) in [
            (
                "# A title\nWords below.\nMore.",
                &["# A title", "Words below.\nMore."][..],
            ),
            (
                "# A title\n## Another\n\n# Third",
                &["# A title", "## Another", "# Third"],
            ),
            ("Words.\n# 5 is a number", &["Words.\n# 5 is a number"]),
            (
                "# 1 Harbour ...... 5\n2 Ferry ...... 9",
                &["# 1 Harbour ...... 5\n2 Ferry ...... 9"],
            ),
            ("\n\n - one\n- two \n\n", &["- one\n- two"]),
            ("", &[]),
        ] {
            assert_eq!(parted(md).collect::<Vec<_>>(), paragraphs);
        }
    }

    #[test]
    fn rows_have_a_rule_below_the_first() {
        for (rows, table) in [
            (
                "| a | b |\n| 1 |\n| 2 | 3 |",
                Some("| a | b |\n|---|---|\n| 1 |\n| 2 | 3 |"),
            ),
            (
                "| a |\n| 1 | x\\|y | 2 |",
                Some("| a | | |\n|---|---|---|\n| 1 | x\\|y | 2 |"),
            ),
            ("| a | b |\n|---|---|\n| 1 | 2 |", None),
            ("| a | b |", None),
        ] {
            assert_eq!(with_rule(rows).as_deref(), table);
        }
    }

    #[test]
    fn a_plain_text_has_the_key_that_it_has_beside_other_letters() {
        let all: String = (0..128u8).map(char::from).collect();
        for text in ["", "-", "a", "A-", "-9", "No. 4 (b)", &all] {
            let key = clean_key(&format!("{text}é"));
            assert_eq!(format!("{}é", clean_key(text)), key);
        }
        assert_eq!(clean_key(&all).len(), 10 + 2 * 26);
    }

    /// A line is read as the pattern reads it.
    #[test]
    fn a_line_that_counts_pages_is_known_without_a_pattern() {
        let starts = [
            "",
            "Page",
            "page ",
            "PAGE\u{a0}\t",
            "pages ",
            "p",
            " ",
            "P. ",
            "é",
        ];
        let numbers = ["", "7", "12345", "123456", "٣", "１２", "½", "x", "1 2"];
        let counts = [
            "",
            " of ",
            "of",
            "OF\u{2003}",
            "/",
            " / ",
            " o ",
            "//",
            "-",
            " ",
        ];
        for start in starts {
            for number in numbers {
                for count in counts {
                    for last in numbers {
                        let line = format!("{start}{number}{count}{last}");
                        assert_eq!(counts_pages(&line), PAGE.is_match(&line), "{line:?}");
                    }
                }
            }
        }
    }

    fn painted(finish: Finish) -> Option<Vec<(Rect, String)>> {
        match finish.painted? {
            compose::Better::Page(parts) => Some(shown(parts)),
            compose::Better::View(text, _) => Some(vec![(Rect::new(0., 0., 0., 0.), text?)]),
        }
    }

    fn shown(parts: Vec<compose::Part>) -> Vec<(Rect, String)> {
        let body = |body: compose::Body| match body {
            compose::Body::Text(text) => text,
            compose::Body::Heading(text, level) => format!("{level} {text}"),
            compose::Body::Table(rows, _) => format!("{rows:?}"),
            compose::Body::Region(n) => n.to_string(),
        };
        parts.into_iter().map(|p| (p.rect, body(p.body))).collect()
    }

    /// All that a reading says.
    fn told(reading: Reading) -> impl PartialEq + std::fmt::Debug {
        let Reading {
            text,
            accented,
            painted,
            shapes,
            ordered,
            better,
            bare,
        } = reading;
        let texts = (text, accented, painted.map(shown));
        (texts, shapes, [ordered, better, bare])
    }

    #[test]
    fn a_page_in_paint_order_has_the_spaces_that_the_pen_leaves() {
        let page = [
            "The bridge was closed for the winter because the water",
            "had washed out the ground below the pillar in the middle.",
            "In spring the town will put a ferry in its place until",
            "the new bridge is ready for carts and for people on foot.",
            "This page is from the book of the town.",
        ];
        let y = |i: usize| 700. - 14. * i as f32 - 22. * (i / 2) as f32;
        // The first line is painted in two strings, which stand as far apart as a space of the page is wide.
        let show = |(i, line): (usize, &&str)| {
            let (first, second) = line.split_at(if i == 0 { 29 } else { line.len() });
            let spaces = first.matches(' ').count() as f32;
            let next = 72. + 5. * first.len() as f32 - 3.5 * spaces + 1.5;
            let string =
                |x: f32, text: &str| format!("BT /F 10 Tf -3.5 Tw {x} {} Td ({text}) Tj ET ", y(i));
            string(72., first) + &string(next, second.trim_start())
        };
        let text: String = page.iter().enumerate().map(show).collect();
        let widths = "500 ".repeat(95);
        let font = format!(
            "<</Type/Font/Subtype/Type1/BaseFont/Helvetica/FirstChar 32/LastChar 126/Widths[{widths}]>>"
        );
        let entries = "/Resources<</Font<</F 3 0 R>>>>".to_owned();
        let pdf = pages(&[(entries, text)], &[font]);
        let notes = links::Annotations::of(&pdf);
        let View { spans, text, .. } =
            View::of(&pdf, 0, true, 1000, None, (false, Math::Text)).unwrap();
        assert!(text.contains("thewinter"), "{text}");
        // The view puts the end of a sentence at the foot of the page.
        assert!(text.contains(page[3]), "{text}");
        let torn = format!("{}\n\n{}", text.replacen(page[3], "", 1), page[3]);
        let visual = super::super::pdf_flow::visual_order(&spans);
        let values = pdf_numbers::Values::positioned(&spans, visual.as_deref());
        let finish = Finish::of(
            &pdf,
            0,
            &spans,
            (&torn, &Listed::of(&torn), false),
            &values,
            (800., None),
            &notes,
        );
        let painted = painted(finish).unwrap();
        let texts: Vec<&str> = painted.iter().map(|part| part.1.as_str()).collect();
        let want = [page[..2].join(" "), page[2..4].join(" ")];
        assert_eq!(texts[..2], want);
    }

    /// Two columns of lines, and a page with a ruled table.
    #[test]
    fn the_pictures_of_a_page_are_found_by_the_thread_that_reads_it() {
        let picture = "q 40 0 0 30 100 200 cm BI /W 1/H 1/CS/G/BPC 8 ID x EI Q";
        let pdf = super::super::pdf_update::sample::pages(&[(String::new(), picture.into())], &[]);
        let view = |asked| {
            View::of(&pdf, 0, true, 1000, None, (asked, Math::Text))
                .unwrap()
                .pictures
        };
        assert!(view(false).is_none());
        let found = view(true).unwrap().unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].bbox, Rect::new(100., 200., 40., 30.));
    }

    #[test]
    fn a_page_is_finished_by_the_thread_that_reads_it() {
        let show = |x: f32, y: f32, text: &str| format!("BT /F 10 Tf {x} {y} Td ({text}) Tj ET ");
        let column = |x, name| {
            (0..30).map(move |i| {
                (
                    x,
                    700. - 12. * i as f32,
                    format!("The {name} column has line {i} of its own"),
                )
            })
        };
        let text: String = (column(50., "left").chain(column(320., "right")))
            .map(|(x, y, line)| show(x, y, &line))
            .collect();
        let grid = "50 600 m 350 600 l S 50 550 m 350 550 l S 50 500 m 350 500 l S \
                    50 500 m 50 600 l S 200 500 m 200 600 l S 350 500 m 350 600 l S ";
        let cells: String = [
            (60., 570., "Month"),
            (210., 570., "Rain"),
            (60., 520., "May"),
            (210., 520., "12"),
        ]
        .map(|(x, y, cell)| show(x, y, cell))
        .concat();
        let entries = "/Resources<</Font<</F 3 0 R>>>>".to_owned();
        let font = "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>".to_owned();
        let pdf = pages(
            &[(entries.clone(), text), (entries, grid.to_owned() + &cells)],
            &[font],
        );
        let notes = links::Annotations::of(&pdf);
        let (edges, turns) = (Edges::new(&pdf, 2), BTreeMap::new());
        let whole = Whole {
            pages: pdf.page_count().unwrap(),
            notes: &notes,
            edges: &edges,
            turns: &turns,
        };
        let view = |i, whole| View::of(&pdf, i, true, 1000, whole, (false, Math::Text)).unwrap();
        assert!(view(0, None).ahead.is_none());
        let View {
            spans,
            sheet,
            text,
            listed,
            ahead,
            ..
        } = view(0, Some(whole));
        let ahead = ahead.unwrap();
        assert!(ahead.first && ahead.text == text);
        let visual = super::super::pdf_flow::visual_order(&spans);
        let values = pdf_numbers::Values::positioned(&spans, visual.as_deref());
        let geometry = (800., sheet.as_deref());
        let view_ = (&*text, &listed, false);
        let later = Finish::of(&pdf, 0, &spans, view_, &values, geometry, &notes);
        let later = later.read(&pdf, 0, &spans, &text, sheet.as_deref(), (false, true));
        assert_eq!(told(ahead.reading), told(later));
        // The cells of a ruled table are written from the grid, and the text around them as it was painted.
        assert!(view(1, None).around.is_none());
        let ruled = view(1, Some(whole));
        let around = ruled.around.as_ref().unwrap();
        assert_eq!((&*around.view, around.areas.len()), ("", 1));
        assert!(around.laid.is_some());
        assert!(ruled.regions.is_some_and(|all| !all.is_empty()) && ruled.ahead.is_none());
    }

    /// Three columns of capitals whose rows are painted in one string each.
    #[test]
    fn columns_are_read_again_by_the_thread_that_reads_the_page() {
        let mut seed = 7_u32;
        let mut line = |row: usize| {
            let mut word = |length: usize| -> String {
                let letter = |_| {
                    seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                    char::from(b'A' + (seed >> 16) as u8 % 26)
                };
                (0..length).map(letter).collect()
            };
            let mut words: Vec<String> = [5, 4, 7, 6, 6].map(&mut word).into();
            words.rotate_left(row % 5);
            if row % 5 == 2 {
                words[1].pop();
                words[1].push('.');
            }
            words.join(" ")
        };
        let columns: [Vec<String>; 3] = [(); 3].map(|()| (0..36).map(&mut line).collect());
        let show = |row: usize| {
            let [left, middle, right] = [0, 1, 2].map(|column| &columns[column][row]);
            let y = 700 - 11 * row;
            format!("BT /F 10 Tf 50 {y} Td [({left}) -1000 ({middle}) -1000 ({right})] TJ ET ")
        };
        let entries = "/Resources<</Font<</F 3 0 R>>>>".to_owned();
        let widths = "500 ".repeat(95);
        let font = format!(
            "<</Type/Font/Subtype/Type1/BaseFont/Helvetica/FirstChar 32/LastChar 126/Widths[{widths}]>>"
        );
        let pdf = pages(&[(entries, (0..36).map(show).collect())], &[font]);
        let notes = links::Annotations::of(&pdf);
        let follows = pdf.follows_tags(0);
        let (edges, turns) = (Edges::new(&pdf, 1), BTreeMap::new());
        let whole = Whole {
            pages: pdf.page_count().unwrap(),
            notes: &notes,
            edges: &edges,
            turns: &turns,
        };
        let view = View::of(&pdf, 0, true, 1000, Some(whole), (false, Math::Text)).unwrap();
        let reading = view.ahead.unwrap().reading;
        let letters = |text: &str| text.replace(|c: char| !c.is_alphanumeric(), "");
        let want = letters(&columns.concat().concat());
        assert_ne!(letters(&view.text), want);
        assert_eq!(letters(&reading.text.unwrap()), want);
        assert!(reading.bare && pdf.follows_tags(0) == follows);
    }

    /// A page that the file draws upright, one that it turns, and one that `prepare` has turned.
    #[test]
    fn the_margins_of_a_page_are_looked_at_by_the_thread_that_reads_it() {
        let text =
            "BT /F 10 Tf 60 780 Td (The ferry of the town) Tj 0 -60 Td (It leaves at noon.) Tj ET";
        let entries = "/Resources<</Font<</F 3 0 R>>>>";
        let turned = format!("{entries}/Rotate 90");
        let page = |entries: &str| (entries.to_owned(), text.to_owned());
        let font = "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>".to_owned();
        let pdf = pages(&[page(entries), page(&turned), page(entries)], &[font]);
        let (edges, turns) = (
            Edges::new(&pdf, 3),
            BTreeMap::from([(2, Turn::sample(false))]),
        );
        let notes = links::Annotations::of(&pdf);
        let whole = Whole {
            pages: pdf.page_count().unwrap(),
            notes: &notes,
            edges: &edges,
            turns: &turns,
        };
        let found = |i, ruled, whole| {
            let view = View::of(&pdf, i, ruled, 1000, whole, (false, Math::Text)).unwrap();
            view.heads.is_some()
        };
        assert_eq!(
            [0, 1, 2].map(|i| found(i, true, Some(whole))),
            [true, false, false]
        );
        // Alone, or without the rules that it draws, a page leaves them to whoever writes it.
        assert!(!found(0, true, None) && !found(0, false, Some(whole)));
    }
}
