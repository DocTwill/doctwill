//! Evidence that the rows before and after a page break belong to one table.
//!
//! Equal column positions also occur in reference lists, indexes and unrelated
//! statements. So a link needs at least two independent reasons: the author's
//! words, a repeated header, one drawn frame, one tagged table, equal borders
//! or equal columns. A new title between the rows speaks against a link.
use super::{
    pdf_caption::{SECTION, caption, letters, notice, squeeze},
    pdf_sheet::{Area, Frame, Line},
    pdf_side::{Side, Stop, fit, shared_columns, shared_walls, stops, walls},
};
use std::cell::LazyCell;

/// A running line changes from page to page only by its page number. With
/// the spaces left out, the page number can join the numbers before it, as
/// the year, volume and article of a journal, into one long number.
pub fn same_running(a: &str, b: &str, distance: usize) -> bool {
    fn split(text: &str) -> impl Iterator<Item = &str> {
        let mut rest = text;
        std::iter::from_fn(move || {
            let digit = rest.chars().next()?.is_ascii_digit();
            let end = rest
                .find(|c: char| c.is_ascii_digit() != digit)
                .unwrap_or(rest.len());
            let part;
            (part, rest) = rest.split_at(end);
            Some(part)
        })
    }
    let mut changed = false;
    split(a).count() == split(b).count()
        && split(a).zip(split(b)).all(|(x, y)| {
            if x == y {
                return true;
            }
            let (Ok(x), Ok(y)) = (x.parse::<u128>(), y.parse::<u128>()) else {
                return false;
            };
            let year = |v| (1900..2100).contains(&v);
            !std::mem::replace(&mut changed, true)
                && x.abs_diff(y) == distance as u128
                && !(year(x) && year(y))
        })
}

/// Pairs of boxes to compare at one page break. Tables have far fewer.
const MAX_PAIRS: usize = 250_000;

/// Boxes that the page break cuts: the file draws them at full height on both
/// pages and each page shows its own part.
#[derive(Debug, Default)]
pub struct Split {
    /// A box around the nearest rows of both pages.
    pub frame: bool,
    /// Where the smallest box around the whole width begins on the first page.
    pub top: Option<f32>,
}

fn split(a: &Side, b: &Side) -> Split {
    let height = a.frame.height;
    let mut out = Split::default();
    let pick = |frame: &Frame, keep: &dyn Fn(&Area) -> bool| -> Vec<Area> {
        let boxes = frame.boxes.iter();
        let mut v: Vec<Area> = boxes
            .filter(|r| r.height() >= 12. && r.width() >= 18. && keep(r))
            .copied()
            .collect();
        v.sort_by(|a, b| a.x0.total_cmp(&b.x0).then(a.y1.total_cmp(&b.y1)));
        v.dedup_by(|a, b| {
            let gaps = [a.x0 - b.x0, a.x1 - b.x1, a.y0 - b.y0, a.y1 - b.y1];
            gaps.iter().all(|g| g.abs() < 0.2)
        });
        v
    };
    let lower = pick(a.frame, &|r| r.y0 < height * 0.12);
    let upper = pick(b.frame, &|r| r.y1 > height * 0.88);
    if lower.len() * upper.len() > MAX_PAIRS {
        return out;
    }
    // The offset between the pages and the box before and behind the break.
    let mut pairs: Vec<(f32, Area, Area)> = Vec::new();
    for r in &lower {
        let from = upper.partition_point(|s| s.x0 < r.x0 - 0.6);
        for s in upper[from..].iter().take_while(|s| s.x0 <= r.x0 + 0.6) {
            let shift = s.y1 - r.y1;
            if (r.x1 - s.x1).abs() <= 0.6
                && (r.height() - s.height()).abs() <= 0.6
                && (height * 0.5..=height + 1.).contains(&shift)
            {
                pairs.push((shift, *r, *s));
            }
        }
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    let holds = |r: &Area, l: &Line| {
        r.y0 < l.y
            && l.y < r.y1
            && l.cells.iter().any(|c| {
                let middle = (c.x0 + c.x1) / 2.;
                r.x0 < middle && middle < r.x1
            })
    };
    for group in pairs.chunk_by(|a, b| b.0 - a.0 < 0.5) {
        // The rows of the next page continue below the rows of this page.
        if a.rows[0].y + group[0].0 <= b.rows[0].y {
            continue;
        }
        let around = || {
            let pairs = group.iter();
            pairs.filter(|(_, r, s)| holds(r, a.rows[0]) && holds(s, b.rows[0]))
        };
        out.frame |= around().next().is_some();
        let wide = around().filter(|(_, r, _)| r.width() >= 0.6 * a.area().width());
        let top = wide.map(|(_, r, _)| r.y1).reduce(f32::min);
        out.top = match (out.top, top) {
            (Some(p), Some(q)) => Some(p.min(q)),
            (p, q) => p.or(q),
        };
    }
    out
}

/// Lines of a repeated header.
const MAX_HEADER: usize = 12;

/// Lines above it that can belong to its title.
const MAX_ABOVE: usize = 40;

/// A header that the next page prints again.
#[derive(Debug)]
pub struct Header {
    /// First line on the next page.
    at: usize,
    /// Most cells in one of the lines.
    cells: usize,
    pub text: String,
    /// The line above differs, such as the year of a second statement.
    other: bool,
}

/// The same words at the same places. Blanks can divide a line into cells in
/// one way here and in another way there. Then its ends have to agree.
pub fn same_line(a: &Line, b: &Line, dx: f32) -> bool {
    let near = |p: f32, q: f32| (q - p - dx).abs() < 3.;
    if a.cells.len() != b.cells.len() {
        let (p, q) = (a.area(), b.area());
        return near(p.x0, q.x0) && near(p.x1, q.x1) && squeeze(&a.text()) == squeeze(&b.text());
    }
    let mut cells = a.cells.iter().zip(&b.cells);
    cells.all(|(p, q)| near(p.x0, q.x0) && squeeze(&p.text) == squeeze(&q.text))
}

/// The text of these lines, with a mark between cells and lines.
pub fn words_in<'a>(lines: impl IntoIterator<Item = &'a Line>) -> String {
    let mut out = String::new();
    for l in lines {
        for (i, c) in l.cells.iter().enumerate() {
            out.push_str(if out.is_empty() {
                ""
            } else if i == 0 {
                " / "
            } else {
                " | "
            });
            out.push_str(&c.text);
        }
    }
    out
}

/// This line of the next page is also on this page. Page numbers may grow.
fn stands(frame: &Frame, l: &Line) -> bool {
    let compact = |l: &Line| -> String { l.text().split_whitespace().collect() };
    let text = compact(l);
    let mut lines = frame.lines.iter();
    lines.any(|m| same_running(&compact(m), &text, 1))
}

/// Rows of a page that repeat this header below another row, without a title of
/// their own. Two are enough. A running line above the header is no row.
fn copies(side: &Side, head: &Line) -> Vec<usize> {
    let lines = &side.frame.lines;
    let below_row = |i: &usize| {
        let l = &lines[*i];
        lines[i - 1].cells.len() >= 2
            && !side.skip[i - 1]
            && same_line(l, head, l.cells[0].x0 - head.cells[0].x0)
    };
    (1..lines.len()).filter(below_row).take(2).collect()
}

/// Lines from here on that stand close or in one drawn cell. A running line
/// above a table does neither.
fn together(side: &Side, at: usize) -> usize {
    let lines = &side.frame.lines[at..];
    let edge = side.area().x1;
    let joined = |h: &Line, l: &Line| {
        let around = |c: &Area| c.y0 <= l.y && h.y <= c.y1 && c.x0 <= edge;
        close(h, l) || side.cells.iter().any(around)
    };
    let pairs = lines.windows(2).take(MAX_HEADER);
    1 + pairs.take_while(|l| joined(&l[0], &l[1])).count()
}

fn close(h: &Line, l: &Line) -> bool {
    h.y - l.y <= 3.4 * h.size.max(l.size)
}

/// Lines that touch the header from above and that the other page does not have.
fn renamed(a: &Side, b: &Side, at: usize) -> bool {
    let lines = &b.frame.lines[at.saturating_sub(MAX_ABOVE)..=at];
    let pairs = lines.windows(2).rev();
    let near =
        pairs.take_while(|l| l[0].y - l[1].y <= 2.5 * l[0].size.max(l[1].size) && !notice(&l[0]));
    near.into_iter().any(|l| !stands(a.frame, &l[0]))
}

/// Lines at the top of the next page that also stand above the rows here.
fn repeated(a: &Side, b: &Side) -> Option<Header> {
    let (above, below) = (&a.frame.lines, &b.frame.lines);
    // The highest row found here. The header is one of the rows or touches them.
    let top = a.first + 1 - a.rows.len().min(a.first + 1);
    let rows = b.area();
    let width = rows.x1.min(b.frame.width) - rows.x0;
    let mut best: Option<(usize, Header)> = None;
    for at in b.first.saturating_sub(MAX_HEADER)..below.len().min(b.first + 3) {
        // The same for every place where this page has the line.
        let together = LazyCell::new(|| together(b, at));
        let renamed = LazyCell::new(|| renamed(a, b, at));
        let copies = LazyCell::new(|| [copies(a, &below[at]), copies(b, &below[at])]);
        for i in top.saturating_sub(MAX_HEADER)..=a.first {
            if !same_line(&above[i], &below[at], 0.) || caption(&above[i]) || notice(&above[i]) {
                continue;
            }
            let count = above[i..=a.first]
                .iter()
                .zip(&below[at..])
                .take(MAX_HEADER)
                .take_while(|(p, q)| same_line(p, q, 0.))
                .count();
            let (Some(p), Some(q)) = (above.get(i + count), below.get(at + count)) else {
                continue;
            };
            let head = &below[at..at + count];
            // The title of a page is narrow. A header reaches over the columns.
            let cells = head.iter().filter(|l| l.cells.len() >= 2);
            let reach = cells.map(Line::area).reduce(Area::join);
            let wide = reach.is_some_and(|r| r.width() >= 0.6 * width);
            let text = words_in(head);
            let digits = text.chars().filter(char::is_ascii_digit).count();
            if i + count < top.min(a.first)
                || i + count > a.first + 1
                || at + count < b.first
                || !close(&above[i + count - 1], p)
                || !close(&below[at + count - 1], q)
                || !wide
                || letters(&text) < digits.max(1)
                || count > *together
            {
                continue;
            }
            let size = squeeze(&text).len();
            if best.as_ref().is_none_or(|(s, _)| size >= *s) {
                let other = *renamed
                    || copies[0].iter().any(|j| *j != i)
                    || copies[1].iter().any(|j| *j != at);
                let header = Header {
                    at,
                    cells: head.iter().map(|l| l.cells.len()).max().unwrap_or(0),
                    text,
                    other,
                };
                best = Some((size, header));
            }
        }
    }
    best.map(|b| b.1)
}

/// A title between the break and the rows: a line that stands out from them.
fn opens(b: &Side, known: &[Stop]) -> bool {
    let Some(n) = b.rows.iter().position(|l| l.cells.len() >= 2) else {
        return false;
    };
    let row = b.rows[n];
    let left = b.area().x0;
    let drawn = b.drawn();
    b.rows[..n.min(40)].iter().any(|l| {
        // A label in a merged cell of the grid names a group of rows.
        let inside = b.boxed(l);
        if inside && walls(&b.cells, row).len() >= 3 {
            return false;
        }
        drawn && !inside
            || SECTION.is_match(&l.cells[0].text)
            || l.size > row.size * 1.12
            || l.cells[0].bold && !row.cells.iter().all(|c| c.bold)
            // Words over several columns, away from all columns.
            || l.area().x0 > left + 24. && !known.iter().any(|s| s.meets(&l.cells[0]))
    })
}

#[derive(Debug, Default)]
pub struct Evidence {
    pub split: Split,
    pub tagged: bool,
    notice: bool,
    resumed: bool,
    pub header: Option<Header>,
    columns: usize,
    /// Share of the cells of either page that stand in the columns of the other.
    fit: f32,
    /// Shared drawn borders, and the larger number on one page.
    walls: (usize, usize),
    tabular: bool,
    flowing: bool,
    /// The rows run to the end of one page and from the top of the next.
    edge: bool,
    /// Text between the break and the rows names something new.
    title: bool,
}

impl Evidence {
    pub fn collect(a: &Side, b: &Side) -> Self {
        let (x, y) = (stops(a.near(40)), stops(b.near(40)));
        let header = repeated(a, b);
        let title = match &header {
            // Text above the repeated header has to repeat as well.
            Some(h) => {
                h.other
                    || b.frame.lines[b.first..h.at.max(b.first)]
                        .iter()
                        .any(|l| !stands(a.frame, l))
            }
            None => opens(b, &x),
        };
        Self {
            split: split(a, b),
            tagged: false,
            notice: a.notice,
            resumed: b.notice,
            header,
            columns: shared_columns(&x, &y),
            fit: fit(a.near(12), &y).min(fit(b.near(12), &x)),
            walls: (
                shared_walls(&a.walls, &b.walls),
                a.walls.len().max(b.walls.len()),
            ),
            tabular: a.tabular() && b.tabular(),
            flowing: a.flowing() || b.flowing(),
            edge: a.rows[0].y < a.frame.height * 0.3 && b.rows[0].y > b.frame.height * 0.7,
            title,
        }
    }

    /// The drawn columns agree.
    fn grid(&self) -> bool {
        self.walls.0 >= 3 && self.walls.0 * 5 >= self.walls.1 * 4
    }

    /// There are rows on both sides of the break, not only words.
    pub fn rows(&self) -> bool {
        self.tabular || self.grid() || self.columns >= 2
    }

    pub fn signal(&self) -> Option<&'static str> {
        let grid = self.grid();
        let notice = self.notice || self.resumed;
        // A running header above text columns is no table header.
        let columns = self.columns >= 3 && self.fit >= 0.6;
        let titled = self.header.as_ref().is_some_and(|h| h.cells >= 3) && columns;
        let cells = self.walls.0 >= 3 && self.walls.0 * 3 >= self.walls.1 * 2;
        if self.split.frame && !self.title && (cells || columns) {
            Some("split_frame")
        } else if self.tagged {
            Some("tagged_table")
        } else if notice
            && (grid
                || self.header.is_some()
                || self.columns >= 2 && self.fit >= 0.5 && !self.flowing)
        {
            Some("continued_notice")
        } else if self.title || !self.edge || self.flowing && !titled {
            None
        } else if self.header.is_some() && (grid || self.columns >= 2 && self.fit >= 0.5) {
            Some("repeated_header")
        } else if self.tabular
            && if grid {
                self.columns >= 2 && self.fit >= 0.6
            } else {
                // Without borders the text alone has to show the columns.
                columns && self.fit >= 0.8
            }
        {
            Some("aligned_columns")
        } else {
            None
        }
    }

    pub fn names(&self) -> Vec<&'static str> {
        [
            (self.split.frame, "split_frame"),
            (self.tagged, "tagged_table"),
            (self.notice || self.resumed, "continued_notice"),
            (self.header.is_some(), "repeated_header"),
            (self.grid(), "drawn_columns"),
            (self.columns >= 2, "text_columns"),
            (self.edge, "rows_at_break"),
        ]
        .into_iter()
        .filter_map(|(on, name)| on.then_some(name))
        .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::same_running;

    #[test]
    fn a_running_line_changes_only_by_its_page_number() {
        assert!(same_running("annualreport7", "annualreport9", 2));
        assert!(!same_running("annualreport7", "annualreport9", 1));
        assert!(!same_running("annualreport2023", "annualreport2024", 1));
        // The year, volume and article of a journal, joined to the page number.
        let (a, b) = ("jclinmed20241352632of9", "jclinmed20241352633of9");
        assert!(same_running(a, b, 1));
        assert!(!same_running(a, b, 2));
        assert!(same_running(
            "currissuesmolbiol20244614202",
            "currissuesmolbiol20244614203",
            1
        ));
    }
}
