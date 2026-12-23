//! The rows next to a page break and the positions of their columns.
use super::{
    pdf_caption::{caption, ends, letters, notice},
    pdf_sheet::{Area, Cell, Frame, Line},
};
use regex::Regex;
use std::collections::HashSet;
use std::sync::LazyLock;

/// More positions on one page are no columns.
const MAX_STOPS: usize = 1_000;

/// A page number that stands alone, such as "12", "F-38" or "Page 3 of 9".
static PAGE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\W*(?:page\s*)?(?:(?:[a-z]{1,3}-)?\d{1,4}(?:\s*(?:of|/)\s*\d{1,4})?|[ivxlc]{1,7})\W*$").unwrap()
});

/// Whether a line is such a number. One with more letters than "Page xxxviii",
/// or with other letters and no digit, needs no pattern.
fn counts_pages(text: &str) -> bool {
    let letters = || text.chars().filter(|c| c.is_alphabetic());
    let roman = || letters().all(|c| "pageivxlc".contains(c.to_ascii_lowercase()));
    letters().nth(11).is_none()
        && (text.contains(char::is_numeric) || roman())
        && PAGE.is_match(text)
}

/// Boxes of one page that are not the background of the page: no box of
/// another page has the same place, or continues this one at full height.
pub fn cells(frame: &Frame, other: &Frame) -> Vec<Area> {
    let key = |b: &Area| [b.x0, b.x1, b.height()].map(|v| v.round() as i32);
    let tall = |b: &Area| b.width() > 2.5 && b.height() >= frame.height * 0.4;
    let known: HashSet<[i32; 3]> = other.boxes.iter().filter(|b| tall(b)).map(key).collect();
    let same = |b: &Area| {
        let [x0, x1, height] = key(b);
        let near = || -1..=1;
        near()
            .any(|i| near().any(|j| near().any(|k| known.contains(&[x0 + i, x1 + j, height + k]))))
    };
    let boxes = frame.boxes.iter();
    boxes
        .filter(|b| b.height() >= 5.)
        .filter(|b| !(tall(b) && same(b)))
        .copied()
        .collect()
}

/// Borders of drawn cells that a line crosses, from left to right. More than a
/// table can have are a drawing.
pub fn walls(cells: &[Area], l: &Line) -> Vec<f32> {
    let y = l.y + 0.3 * l.size;
    let mut out = Vec::new();
    for b in cells {
        if b.y0 > y || b.y1 < y {
            continue;
        }
        if out.len() >= 2 * MAX_STOPS {
            return Vec::new();
        }
        if b.width() <= 2.5 {
            out.push((b.x0 + b.x1) / 2.);
        } else if b.width() >= 8. {
            out.extend([b.x0, b.x1]);
        }
    }
    out.sort_by(f32::total_cmp);
    out.dedup_by(|b, a| *b - *a < 3.);
    out
}

/// Vertical lines stand on both sides of the text of a line.
fn fenced(cells: &[Area], l: &Line) -> bool {
    let (y, text) = (l.y + 0.3 * l.size, l.area());
    let bars = || {
        let thin = cells.iter().filter(|b| b.width() <= 2.5);
        thin.filter(move |b| b.y0 <= y && y <= b.y1)
    };
    bars().any(|b| b.x0 <= text.x0 + 1.) && bars().any(|b| b.x1 >= text.x1 - 1.)
}

/// Number of rows up to the title of another table. A table whose rows stand
/// between vertical lines ends where a line of text has no border.
fn fence(cells: &[Area], rows: &[&Line]) -> usize {
    let near = rows.iter().take(16).filter(|l| l.cells.len() >= 2);
    let inside: Vec<_> = near.map(|l| fenced(cells, l)).collect();
    let count = inside.iter().filter(|b| **b).count();
    if count < 2 || count * 5 < inside.len() * 4 {
        return rows.len();
    }
    let first = rows.iter().position(|l| fenced(cells, l)).unwrap_or(0);
    let mut next = rows.iter().enumerate().skip(first);
    let title = next.find(|(_, l)| l.cells.len() == 1 && walls(cells, l).is_empty());
    title.map_or(rows.len(), |(n, _)| n)
}

/// Rows that follow each other up to prose, a caption, a wide gap or a title,
/// and the drawn borders around the first of them. `width` is that of the text
/// on the page.
pub fn run<'a>(
    frame: &'a Frame,
    cells: &[Area],
    body: &[usize],
    width: f32,
) -> (Vec<&'a Line>, Vec<f32>) {
    let mut borders: Vec<Vec<f32>> = Vec::new();
    let mut rows: Vec<&Line> = Vec::new();
    let mut grid = false;
    for l in body.iter().take(400).map(|&i| &frame.lines[i]) {
        if caption(l) {
            break;
        }
        let around = walls(cells, l);
        let inside = around.len() >= 3;
        if let Some(prev) = rows.last() {
            let gap = (prev.y - l.y).abs();
            let size = prev.size.max(l.size).max(4.);
            let joined = !around.is_empty() && grid;
            if gap > 14. * size || gap > 4.5 * size && !joined {
                break;
            }
        }
        // Larger words are the heading of the next or the last table.
        let usual = rows.iter().map(|r| r.size).fold(0., f32::max);
        if l.cells.len() == 1 && rows.len() >= 2 && l.size > usual * 1.12 && !inside {
            break;
        }
        // A run of words across the page is prose.
        let wide = l.cells.len() == 1
            && l.area().width() >= width * 0.75
            && letters(&l.cells[0].text) >= 50;
        if wide && !inside {
            break;
        }
        grid |= inside;
        rows.push(l);
        borders.push(around);
    }
    rows.truncate(fence(cells, &rows));
    let near = borders[..rows.len().min(24)].iter();
    let inside = near.filter(|b| b.len() >= 3);
    let mut seen: Vec<f32> = inside.flatten().copied().collect();
    seen.sort_by(f32::total_cmp);
    seen.dedup_by(|b, a| *b - *a < 3.);
    (rows, seen)
}

/// Rows next to a page break, the nearest row first.
pub struct Side<'a> {
    pub frame: &'a Frame,
    /// Marks the running lines.
    pub skip: &'a [bool],
    pub cells: Vec<Area>,
    pub rows: Vec<&'a Line>,
    /// Position of the nearest row in the lines of the frame.
    pub first: usize,
    /// "Continued on next page" below or "continued" above the rows.
    pub notice: bool,
    /// Drawn borders around the rows.
    pub walls: Vec<f32>,
}

impl<'a> Side<'a> {
    /// `skip` marks the running lines. The other page tells the background.
    pub fn new(frame: &'a Frame, skip: &'a [bool], other: &Frame, below: bool) -> Option<Self> {
        let mut body: Vec<usize> = (0..frame.lines.len()).filter(|&i| !skip[i]).collect();
        if below {
            body.reverse();
        }
        let line = |i: &usize| &frame.lines[*i];
        if below && let [last, above, ..] = body[..] {
            let (l, gap) = (line(&last), line(&above).y - line(&last).y);
            if l.cells.len() == 1 && gap > 1.8 * l.size && counts_pages(&l.cells[0].text) {
                body.remove(0);
            }
        }
        let text = body.iter().map(|i| line(i).area()).reduce(Area::join)?;
        // Above the rows a title can end with the notice. A numbered notice
        // counts only with its number.
        let says = |i: &usize| {
            let l = line(i);
            let title = || l.cells.len() <= 3 && l.cells.last().is_some_and(|c| ends(&c.text));
            notice(l) && (below || !caption(l)) || !below && !caption(l) && title()
        };
        let mut start = body.iter().take_while(|i| says(i)).count();
        if below {
            start += footnotes(frame, &body[start..], text);
            start += body[start..].iter().take_while(|i| says(i)).count();
        }
        let found = body[..start].iter().any(says);
        let cells = cells(frame, other);
        let (rows, walls) = run(frame, &cells, &body[start..], text.width());
        (!rows.is_empty()).then(|| Self {
            frame,
            skip,
            cells,
            rows,
            first: body[start],
            notice: found,
            walls,
        })
    }

    pub fn area(&self) -> Area {
        self.rows
            .iter()
            .map(|l| l.area())
            .reduce(Area::join)
            .unwrap()
    }

    /// Nearly all rows stand in drawn cells. Then a line without a cell is no
    /// row. Tables that shade every other row do not count.
    pub fn drawn(&self) -> bool {
        let near = self.near(16).iter().filter(|l| l.cells.len() >= 2);
        let rows: Vec<_> = near.map(|l| walls(&self.cells, l).len() >= 3).collect();
        let inside = rows.iter().filter(|b| **b).count();
        inside >= 2 && inside * 5 >= rows.len() * 4
    }

    /// The line stands in a drawn cell, not only before a background.
    pub fn boxed(&self, l: &Line) -> bool {
        let y = l.y + 0.3 * l.size;
        let around = || self.cells.iter().filter(move |b| b.y0 <= y && y <= b.y1);
        around().filter(|b| b.width() <= 2.5).take(2).count() == 2
            || around().any(|b| b.width() >= 8. && b.height() <= 8. * l.size)
    }

    pub fn near(&self, count: usize) -> &[&'a Line] {
        &self.rows[..self.rows.len().min(count)]
    }

    /// Most of the nearest lines have more than one cell.
    pub fn tabular(&self) -> bool {
        let near = self.near(14);
        let wide = near.iter().filter(|l| l.cells.len() >= 2).count();
        wide >= 2 && wide * 4 >= near.len() || near.iter().any(|l| l.cells.len() >= 4)
    }

    /// Lines of running text, as in text columns or a list of references.
    pub fn flowing(&self) -> bool {
        let cells = || self.near(16).iter().flat_map(|l| &l.cells);
        let count = |min: usize| -> usize {
            let sizes = cells().map(|c| letters(&c.text));
            sizes.filter(|n| *n >= min).sum()
        };
        // Numbers alone are no text.
        let all = count(0);
        all > 0 && count(22) * 5 >= all * 3
    }
}

/// Count the lines of footnotes below a short rule near the left margin.
/// `body` goes up from the bottom of the page.
fn footnotes(frame: &Frame, body: &[usize], text: Area) -> usize {
    let line = |n: usize| &frame.lines[body[n]];
    let mut count = 0;
    for b in frame.boxes.iter().filter(|b| b.height() < 2.) {
        let short = (20. ..frame.width * 0.45).contains(&b.width());
        if b.y1 >= frame.height * 0.4 || !short || !(-24. ..42.).contains(&(b.x0 - text.x0)) {
            continue;
        }
        let n = body.partition_point(|&l| frame.lines[l].y < b.y0);
        if n == 0 || n > 60 || n == body.len() {
            continue;
        }
        // The raised number of the note can stand alone above its text.
        let top = line(n - 1);
        let size = top.size.max(line(n.saturating_sub(2)).size);
        if b.y0 - top.y < 3. * size
            && (0..n).all(|k| line(k).cells.len() == 1)
            && top.cells[0].text.starts_with(|c: char| !c.is_uppercase())
        {
            count = count.max(n);
        }
    }
    count
}

#[derive(Clone, Copy)]
pub struct Stop {
    anchor: u8,
    at: f32,
    x0: f32,
    x1: f32,
}

impl Stop {
    pub fn meets(&self, c: &Cell) -> bool {
        let at = [c.x0, c.x1, (c.x0 + c.x1) / 2.][self.anchor as usize];
        (at - self.at).abs() < 1.6
    }
}

/// Left, right and middle positions that cells of several rows share.
pub fn stops(rows: &[&Line]) -> Vec<Stop> {
    let wide: Vec<_> = rows.iter().filter(|l| l.cells.len() >= 2).collect();
    let least = if wide.len() < 3 { 1 } else { 2 };
    let mut out = Vec::new();
    for anchor in 0..3u8 {
        let at = |c: &Cell| match anchor {
            0 => c.x0,
            1 => c.x1,
            _ => (c.x0 + c.x1) / 2.,
        };
        let mut cells: Vec<_> = wide.iter().flat_map(|l| &l.cells).collect();
        cells.sort_by(|a, b| at(a).total_cmp(&at(b)));
        for group in cells.chunk_by(|a, b| at(b) - at(a) < 0.9) {
            if group.len() >= least {
                let mean = |f: &dyn Fn(&Cell) -> f32| {
                    group.iter().map(|c| f(c)).sum::<f32>() / group.len() as f32
                };
                out.push(Stop {
                    anchor,
                    at: mean(&at),
                    x0: mean(&|c| c.x0),
                    x1: mean(&|c| c.x1),
                });
            }
        }
    }
    out.truncate(MAX_STOPS);
    out
}

/// Share of the cells that stand at one of these positions.
pub fn fit(rows: &[&Line], stops: &[Stop]) -> f32 {
    let cells = || {
        rows.iter()
            .filter(|l| l.cells.len() >= 2)
            .flat_map(|l| &l.cells)
    };
    let hits = cells().filter(|c| stops.iter().any(|s| s.meets(c)));
    hits.count() as f32 / cells().count().max(1) as f32
}

/// Number of text columns that stand at the same place on both pages.
pub fn shared_columns(a: &[Stop], b: &[Stop]) -> usize {
    let mut spans: Vec<(f32, f32)> = a
        .iter()
        .filter(|p| {
            b.iter()
                .any(|q| q.anchor == p.anchor && (q.at - p.at).abs() < 1.6)
        })
        .map(|p| (p.x0, p.x1))
        .collect();
    spans.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut end = f32::NEG_INFINITY;
    let mut count = 0;
    for (x0, x1) in spans {
        if x0 >= end {
            count += 1;
            end = x1.max(x0 + 0.5);
        }
    }
    count
}

pub fn shared_walls(a: &[f32], b: &[f32]) -> usize {
    a.iter()
        .filter(|x| b.iter().any(|y| (*y - **x).abs() < 2.))
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_number_is_read_as_the_pattern_reads_it() {
        for text in [
            "12",
            "F-38",
            "– Page 3 of 9 –",
            "PAGE xxxviii",
            "Page xxxxxxx",
            "pageABC-1234OF 5678",
            "٣",
            "ſ-3",
        ] {
            assert!(counts_pages(text) && PAGE.is_match(text), "{text}");
        }
        for text in [
            "",
            "12345",
            "Introduction",
            "civil",
            "Page",
            "pages 3",
            "Table 3 and what it says",
        ] {
            assert_eq!(counts_pages(text), PAGE.is_match(text), "{text}");
        }
    }
}
