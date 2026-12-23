//! Find the parts of one table that page breaks have separated, and the
//! caption and header that belong to all of them.
use super::{
    pdf_break::{Evidence, same_running, words_in},
    pdf_caption::{Mark, caption_of, captions, letters, numeric, title},
    pdf_extent::under,
    pdf_sheet::{Area, Cell, Frame, Line, Sheet},
    pdf_side::{Side, cells},
    pdf_table_tags::Tags,
};
use doctwill_pdf::PdfDocument;
use regex::Regex;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::sync::LazyLock;

/// Tables that go on from one page to the next.
const MAX_LINKS: usize = 12;

static YEAR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:19|20)\d\d$").unwrap());

/// The size of a group in a header, such as "(N = 72)".
static COUNT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bn\s*=\s*\d").unwrap());

fn outer(frame: &Frame, l: &Line) -> bool {
    l.y < frame.height * 0.14 || l.y > frame.height * 0.86
}

/// Mark the headers and footers of a frame: lines near an edge that a page
/// close by repeats at the same height. One long cell is enough, because a
/// header can name the document beside the title of the page.
fn running(near: &[(usize, &Frame)], frame: &Frame) -> Vec<bool> {
    let mask = |text: &str| -> (String, String) {
        let text: String = text.split_whitespace().collect();
        let key = text.chars().filter(|c| !c.is_ascii_digit()).collect();
        (key, text)
    };
    // The whole line, then its long cells with their place.
    let parts = |l: &Line| -> Vec<(f32, String, String)> {
        let (key, text) = mask(&l.text());
        let mut out = vec![(f32::NAN, key, text)];
        if l.cells.len() >= 2 {
            let long = l.cells.iter().filter(|c| letters(&c.text) >= 16);
            out.extend(long.map(|c| {
                let (key, text) = mask(&c.text);
                (c.x0, key, text)
            }));
        }
        out
    };
    let mut known: HashMap<String, Vec<(f32, f32, usize, String)>> = HashMap::new();
    for (distance, other) in near {
        for l in other.lines.iter().filter(|l| outer(other, l)) {
            for (x, key, text) in parts(l) {
                known
                    .entry(key)
                    .or_default()
                    .push((x, l.y, *distance, text));
            }
        }
    }
    let seen = |l: &Line, (at, key, text): &(f32, String, String)| {
        known.get(key).is_some_and(|v| {
            v.iter().take(64).any(|(x, y, distance, other)| {
                let place = at.is_nan() || x.is_nan() || (x - at).abs() < 2.5;
                place && (y - l.y).abs() < 2.5 && same_running(other, text, *distance)
            })
        })
    };
    let lines = frame.lines.iter();
    lines
        .map(|l| outer(frame, l) && parts(l).iter().any(|p| seen(l, p)))
        .collect()
}

struct Page {
    sheet: Arc<Sheet>,
    running: Vec<Vec<bool>>,
}

/// The rows of one table on one page.
#[derive(Clone, Copy)]
struct Part<'a> {
    page: &'a Page,
    /// Number of the frame on the page.
    at: usize,
    area: Area,
}

impl<'a> Part<'a> {
    fn frame(&self) -> &'a Frame {
        &self.page.sheet.frames[self.at]
    }

    /// The text of five rows next to the break.
    fn rows(&self, first: bool) -> String {
        let inside = |l: &&Line| l.y < self.area.y1 && l.y > self.area.y0;
        let lines: Vec<_> = self.frame().lines.iter().filter(inside).collect();
        let near = if first {
            &lines[..lines.len().min(5)]
        } else {
            &lines[lines.len().saturating_sub(5)..]
        };
        words_in(near.iter().copied()).chars().take(300).collect()
    }

    /// The table begins below other text. Otherwise its first row may belong
    /// to the middle of a table.
    fn below_text(&self) -> bool {
        let lines = self.frame().lines.iter().zip(&self.page.running[self.at]);
        let mut lines = lines.filter(|(_, skip)| !**skip).map(|(l, _)| l.area());
        lines.any(|l| l.y0 >= self.area.y1 - 1. && l.x0 < self.area.x1 && l.x1 > self.area.x0)
    }
}

/// Part of a table on one page, in the direction of its text.
#[derive(Clone, Copy)]
struct Place {
    turn: i32,
    area: Area,
}

impl Place {
    /// Most of the smaller area lies in the larger one.
    fn same(&self, o: &Place) -> bool {
        let (a, b) = (self.area, o.area);
        let shared = a.y1.min(b.y1) - a.y0.max(b.y0);
        self.turn == o.turn && shared >= 0.5 * a.height().min(b.height())
    }
}

/// A table that goes on from the page before.
struct Link {
    page: usize,
    signal: &'static str,
    evidence: Vec<&'static str>,
    from: Place,
    to: Place,
    boxes: [Value; 2],
    /// The last rows before the break and the first rows behind it.
    rows: [String; 2],
    caption: Option<String>,
    /// Names of the columns and the page that prints them.
    header: Option<(String, usize)>,
    /// Both pages print the header.
    again: bool,
    /// Other names that the later part prints in bold above rows that are not, and their page.
    own: Option<(String, usize)>,
}

impl Link {
    fn new(from: Part, to: Part, signal: &'static str, evidence: Vec<&'static str>) -> Self {
        let first = heading(from.frame(), from.area);
        let first = first.filter(|p| p.bold || from.below_text());
        let second = heading(to.frame(), to.area);
        // The next page prints most words of the header again.
        let same = |p: &str, q: &str| {
            let known: HashSet<&str> = q.split_whitespace().collect();
            let words = || p.split_whitespace().filter(|w| letters(w) > 0);
            words().filter(|w| known.contains(w)).count() * 5 >= words().count() * 3
        };
        let again = matches!((&first, &second), (Some(p), Some(q)) if same(&p.text, &q.text));
        let own = second
            .as_ref()
            .filter(|q| !again && q.bold)
            .map(|q| (q.text.clone(), to.page.sheet.page));
        let header = if again {
            second.map(|q| (q.text, to.page.sheet.page))
        } else {
            let first = first.filter(|p| p.apart);
            first.map(|p| (p.text, from.page.sheet.page))
        };
        let place = |p: Part| Place {
            turn: p.frame().turn,
            area: p.area,
        };
        Self {
            page: to.page.sheet.page,
            signal,
            evidence,
            from: place(from),
            to: place(to),
            boxes: [from, to].map(|p| p.page.sheet.place(p.frame(), p.area)),
            rows: [from.rows(false), to.rows(true)],
            caption: None,
            header,
            again,
            own,
        }
    }

    fn value(self) -> Value {
        let [from, to] = self.boxes;
        let [last, first] = self.rows;
        let page = self.page;
        json!({
            "page": page,
            "previous": page - 1,
            "signal": self.signal,
            "evidence": self.evidence,
            "caption": self.caption,
            "inherited": self.header.as_ref().map(|h| h.1 < page),
            "header_page": self.header.as_ref().map(|h| h.1),
            "header": self.header.map(|h| h.0),
            "previous_box": from,
            "box": to,
            "last_rows": last,
            "first_rows": first,
        })
    }
}

#[derive(Default)]
pub struct Parts {
    window: VecDeque<Page>,
    /// The first page of the pair to compare next.
    next: usize,
    tags: Tags,
    links: Vec<Link>,
}

impl Parts {
    /// Add the next page. A pair is compared once the two pages behind it are
    /// known, because only repetition tells a running header from a row.
    pub fn add(&mut self, pdf: &PdfDocument, sheet: Arc<Sheet>) {
        let page = sheet.page;
        if self.window.back().is_none_or(|p| p.sheet.page + 1 != page) {
            self.finish(pdf);
            self.next = page;
        }
        self.window.push_back(Page {
            sheet,
            running: Vec::new(),
        });
        while self.next + 3 <= page {
            self.compare(pdf);
        }
    }

    fn finish(&mut self, pdf: &PdfDocument) {
        if let Some(last) = self.window.back().map(|p| p.sheet.page) {
            while self.next < last {
                self.compare(pdf);
            }
        }
        self.window.clear();
    }

    /// All links of the document. A table over several pages has its caption
    /// and its header on one of them, so the links pass them on.
    pub fn take(mut self, pdf: &PdfDocument) -> Vec<Value> {
        self.finish(pdf);
        let mut links = self.links;
        let before = |links: &[Link], i: usize| {
            let l = &links[i];
            let near = links[..i].iter().rev().take(4);
            near.enumerate()
                .find(|(_, k)| k.page + 1 == l.page && k.to.same(&l.from))
                .map(|(n, _)| i - 1 - n)
        };
        for i in 0..links.len() {
            if let Some(k) = before(&links, i) {
                // The first rows of a later part are no header.
                if !links[i].again {
                    links[i].header = links[k].header.clone();
                }
                if links[k].caption.is_some() {
                    links[i].caption = links[k].caption.clone();
                }
            }
            // A part that prints other names in bold above its rows keeps them: those of an earlier page would
            // name its columns wrongly, and a new table with the same columns can begin on the next page. Only
            // bold type counts here, because the first rows of a later part often stand above a line or above
            // figures without being names.
            let page = links[i].page;
            if links[i].header.as_ref().is_some_and(|h| h.1 < page)
                && let Some(own) = links[i].own.take()
            {
                links[i].header = Some(own);
            }
        }
        for i in (1..links.len()).rev() {
            if let Some(k) = before(&links, i)
                && links[k].caption.is_none()
            {
                links[k].caption = links[i].caption.clone();
            }
        }
        links.into_iter().map(Link::value).collect()
    }

    fn running(&self, i: usize) -> Vec<Vec<bool>> {
        let frames = &self.window[i].sheet.frames;
        frames
            .iter()
            .map(|f| {
                let near: Vec<_> = (i.saturating_sub(2)..self.window.len().min(i + 3))
                    .filter(|&j| j != i)
                    .flat_map(|j| {
                        let others = self.window[j].sheet.frames.iter();
                        others.map(move |o| (i.abs_diff(j), o))
                    })
                    .collect();
                running(&near, f)
            })
            .collect()
    }

    fn compare(&mut self, pdf: &PdfDocument) {
        let i = self.next - self.window[0].sheet.page;
        for k in [i, i + 1] {
            if self.window[k].running.is_empty() {
                self.window[k].running = self.running(k);
            }
        }
        let (a, b) = (&self.window[i], &self.window[i + 1]);
        let mut links = numbered(a, b);
        if links.is_empty() {
            links.extend(unnumbered(pdf, &mut self.tags, a, b));
        }
        self.links.extend(links);
        self.next += 1;
        while self.window[0].sheet.page + 2 < self.next {
            self.window.pop_front();
        }
    }
}

/// The frame with most of the text. Others hold margin notes.
fn main_frame(page: &Page) -> Option<usize> {
    let size = |f: &Frame| -> usize {
        let cells = f.lines.iter().flat_map(|l| &l.cells);
        cells.map(|c| c.text.len()).sum()
    };
    let frames = page.sheet.frames.iter().enumerate();
    frames.max_by_key(|(_, f)| size(f)).map(|(i, _)| i)
}

/// The nearest rows on both sides of the break belong to one table element.
fn same_table(pdf: &PdfDocument, tags: &mut Tags, a: (usize, &Side), b: (usize, &Side)) -> bool {
    // The cells of a line share their row. One of them answers for all.
    let mut table = |(page, side): (usize, &Side)| {
        let mut lines = side.near(6).iter();
        let mark = lines.find_map(|l| l.cells.iter().find_map(|c| c.mark))?;
        tags.table(pdf, page, mark)
    };
    table(b).is_some_and(|next| table(a) == Some(next))
}

/// The caption of rows that stand below it, or above it where `above` is set.
/// Between two tables it stays open which of them the caption names.
fn caption_near(side: &Side, skip: &[bool], rows: Area, above: bool) -> Option<String> {
    let frame = side.frame;
    let body: Vec<usize> = (0..frame.lines.len()).filter(|&i| !skip[i]).collect();
    let middle = |i: usize| frame.lines[i].y + 0.3 * frame.lines[i].size;
    let marks = captions(frame);
    let (i, mark) = body.iter().enumerate().find_map(|(i, &at)| {
        let mark = marks.iter().find(|m| m.line == at && !m.spoken)?;
        let l = &frame.lines[at];
        let gap = if above {
            rows.y0 - middle(at)
        } else {
            middle(at) - rows.y1
        };
        let lines = if above { 4. } else { 9. };
        let over = l.cells[mark.cell].x0 < rows.x1 && l.area().x1 > rows.x0;
        (over && gap > 0. && gap < lines * l.size).then_some((i, mark))
    })?;
    let table = |at: &usize| {
        let l = &frame.lines[*at];
        let gap = (l.y - frame.lines[mark.line].y).abs();
        (l.cells.len() >= 2 || side.boxed(l)) && gap < 7. * l.size
    };
    let free = if above {
        let next = i + title(frame, mark).len();
        !body.iter().skip(next).take(5).any(table)
    } else {
        !body[..i].iter().rev().take(4).any(table)
    };
    free.then(|| caption_of(frame, mark))
}

/// The author repeats the number of the table and says that it goes on.
fn numbered(a: &Page, b: &Page) -> Vec<Link> {
    let mut out: Vec<Link> = Vec::new();
    let known: Vec<_> = a.sheet.frames.iter().map(captions).collect();
    let mut boxes = HashMap::new();
    for (k, g) in b.sheet.frames.iter().enumerate() {
        let marks = captions(g);
        let caption = |m: &&Mark| (m.resumed || !m.spoken) && !m.closing;
        for m in marks.iter().filter(|m| m.resumed && !m.closing) {
            let prior = known.iter().enumerate().find_map(|(i, marks)| {
                let same = |n: &&Mark| n.number == m.number && caption(n);
                Some((i, marks.iter().rfind(same)?))
            });
            let Some((i, mark)) = prior else {
                continue;
            };
            if out.len() == MAX_LINKS {
                return out;
            }
            let f = &a.sheet.frames[i];
            let (above, below) = boxes
                .entry((i, k))
                .or_insert_with(|| (cells(f, g), cells(g, f)));
            let from = Part {
                page: a,
                at: i,
                area: under((f, &a.running[i], above), g, mark, &known[i]),
            };
            let to = Part {
                page: b,
                at: k,
                area: under((g, &b.running[k], below), f, m, &marks),
            };
            let evidence = vec!["table_number", "continued_notice"];
            out.push(Link {
                caption: Some(caption_of(f, mark)),
                ..Link::new(from, to, "numbered_caption", evidence)
            });
        }
    }
    out
}

/// The names of the columns above the rows of a table.
struct Heading {
    text: String,
    /// Only the names are bold.
    bold: bool,
    /// Something tells the names from the first row of a table without names.
    apart: bool,
}

/// The names of the columns: the first rows, down to the first line drawn
/// across the table. Without a drawn line only a row of words counts.
fn heading(frame: &Frame, area: Area) -> Option<Heading> {
    let inside = |l: &&Line| {
        l.y < area.y1 && l.y > area.y0 && l.cells[0].x0 < area.x1 && l.area().x1 > area.x0
    };
    let lines: Vec<&Line> = frame.lines.iter().filter(inside).take(24).collect();
    let first = lines.iter().take(8).position(|l| l.cells.len() >= 2)?;
    let left = lines[first..]
        .iter()
        .map(|l| l.cells[0].x0)
        .fold(f32::INFINITY, f32::min);
    // Words over several columns stand away from the first column and from the
    // middle of the table, where a title would stand.
    let spanning = |l: &&&Line| {
        let a = l.area();
        a.x0 > left + 24. && (a.x0 + a.x1 - area.x0 - area.x1).abs() > 12.
    };
    let first = first - lines[..first].iter().rev().take_while(spanning).count();
    let body = &lines[first..];
    let top = body[0].y + 0.3 * body[0].size;
    let mut rules: Vec<&Area> = frame
        .boxes
        .iter()
        .filter(|b| b.height() <= 2.5 && b.width() >= 8. && b.y1 < top && b.y0 > area.y0 - 4.)
        .filter(|b| b.x0 < area.x1 && b.x1 > area.x0)
        .collect();
    rules.sort_by(|a, b| b.y0.total_cmp(&a.y0));
    let rules = rules.chunk_by(|a, b| a.y0 - b.y0 < 1.5);
    let across: Vec<f32> = rules
        .filter(|row| {
            let width: f32 = row.iter().map(|b| b.width()).sum();
            let start = row.iter().map(|b| b.x0).fold(f32::INFINITY, f32::min);
            start < left + 12. && width >= 0.6 * area.width()
        })
        .map(|row| row[0].y0)
        .collect();
    let count = match across.first() {
        Some(&y) => body.iter().take_while(|l| l.y > y).count(),
        None => 1,
    };
    let (head, rest) = (body.get(..count)?, &body[count..]);
    let cells = || head.iter().flat_map(|l| &l.cells);
    let value = |c: &&Cell| numeric(&c.text) && !YEAR.is_match(&c.text) && !COUNT.is_match(&c.text);
    let values = cells().filter(value).count();
    let words = cells()
        .filter(|c| letters(&c.text) >= 2 || COUNT.is_match(&c.text))
        .count();
    let names = cells().all(|c| letters(&c.text) < 60);
    let bold = |lines: &[&Line]| lines.iter().flat_map(|l| &l.cells).all(|c| c.bold);
    let bold = bold(head) && !bold(rest);
    // Words stand above numbers.
    let figures = |c: &Cell| {
        let below = rest.iter().flat_map(|l| &l.cells);
        let below = below.filter(|d| c.x0 < d.x1 && d.x0 < c.x1);
        let (some, all) = below.fold((0, 0), |(some, all), d| {
            (some + usize::from(numeric(&d.text)), all + 1)
        });
        some >= 2 && some * 3 >= all * 2
    };
    (count <= 14 && !rest.is_empty() && names && words >= 2 && values * 3 <= cells().count()).then(
        || Heading {
            text: words_in(head.iter().copied()).chars().take(400).collect(),
            bold,
            apart: bold
                || !across.is_empty() && (across.len() - 1) * 2 < rest.len()
                || cells().any(|c| !value(&c) && figures(c)),
        },
    )
}

fn unnumbered(pdf: &PdfDocument, tags: &mut Tags, a: &Page, b: &Page) -> Option<Link> {
    let (i, k) = (main_frame(a)?, main_frame(b)?);
    let (f, g) = (&a.sheet.frames[i], &b.sheet.frames[k]);
    let x = Side::new(f, &a.running[i], g, true)?;
    let y = Side::new(g, &b.running[k], f, false)?;
    let mut evidence = Evidence::collect(&x, &y);
    // The look into the tags is expensive. Ask only where it can decide.
    evidence.tagged = evidence.rows();
    let asked = evidence.signal()? == "tagged_table";
    evidence.tagged = asked && same_table(pdf, tags, (a.sheet.page, &x), (b.sheet.page, &y));
    let signal = evidence.signal()?;
    let mut from = Part {
        page: a,
        at: i,
        area: x.area(),
    };
    let to = Part {
        page: b,
        at: k,
        area: y.area(),
    };
    if let Some(top) = evidence.split.top {
        from.area.y1 = from.area.y1.min(top).max(x.rows[0].y);
    }
    let above = caption_near(&x, &a.running[i], from.area, false);
    let mut link = Link {
        caption: above.or_else(|| caption_near(&y, &b.running[k], to.area, true)),
        ..Link::new(from, to, signal, evidence.names())
    };
    if let Some(h) = evidence.header {
        link.header = Some((h.text, b.sheet.page));
        link.again = true;
    }
    Some(link)
}
