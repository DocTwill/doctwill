//! The title that every page of a document repeats.
//!
//! A program can print the title of a document on each page, in a few lines of
//! large letters, and the text right below the last of them, or over it. No
//! space parts the two then, and a line of the text can stand in one row with
//! a line of the title. What tells them apart is that most pages have the same
//! runs in the same place, from the first line of the page on.
use super::{
    APART, DEEP, LARGER, LEADING, MAX_LINES, Margins, Mark, PLACE, QUAD, Row, marks_of, rows,
    squeeze,
};
use doctwill_pdf::{geometry::Rect, layout::TextSpan};
use std::collections::{HashMap, HashSet};

/// A place of some words: how many pages have them there, and the first and
/// the last of these pages.
pub(super) struct Spot {
    cell: (i32, i32),
    pages: usize,
    first: usize,
    last: usize,
}

/// The places of the words in the heads of all pages.
pub(super) type Places = HashMap<String, Vec<Spot>>;

/// The most places of the same words that count.
const MAX_SPOTS: usize = 64;

/// Points that the head of a page reaches down, as on a sheet of A4 laid
/// across. On a lower page they are more than a fifth of the height.
const LOW: f32 = 120.;

/// Whether two boxes of a row, with letters of this size, stand over each
/// other.
fn over(a: &Rect, b: &Rect, size: f32) -> bool {
    a.right().min(b.right()) - a.x.max(b.x) > 0.5 * QUAD * size
}

/// Whether the row holds two lines, one printed over the other. A run that is
/// printed twice makes bold type.
fn printed_over(row: &Row) -> bool {
    row.spans.windows(2).any(|pair| {
        let (a, b) = (pair[0], pair[1]);
        over(&a.bbox, &b.bbox, a.font_size.min(b.font_size)) && a.text.trim() != b.text.trim()
    })
}

/// The font and the size, to half a point, of the most letters.
fn face<'a>(spans: &[&'a TextSpan]) -> Option<(&'a str, i32)> {
    let mut letters: HashMap<(&str, i32), usize> = HashMap::new();
    for s in spans {
        let face = (s.font_name.as_str(), (s.font_size * 2.).round() as i32);
        let count = s.text.chars().filter(|c| c.is_alphabetic()).count();
        *letters.entry(face).or_default() += count;
    }
    let most = letters.into_iter().max_by_key(|&(face, n)| (n, face))?;
    (most.1 > 0).then_some(most.0)
}

impl Margins {
    /// The lines of a page above `low` that most pages have in their place, word
    /// by word, and whether a page before has them. All pages are read once,
    /// when the first page asks.
    fn standing(&self, page: usize, low: f32) -> Vec<(Mark, bool)> {
        let cell = |r: &Rect| {
            let cell = |v: f32| (v / PLACE).floor() as i32;
            (cell(r.x), cell(r.y))
        };
        let places = self.stands.get_or_init(|| {
            let mut places = Places::new();
            for (page, runs) in self.runs.iter().enumerate() {
                for (r, text) in runs {
                    let (cell, spots) = (cell(r), places.entry(squeeze(text)).or_default());
                    let room = spots.len() < MAX_SPOTS;
                    match spots.iter_mut().find(|spot| spot.cell == cell) {
                        Some(spot) if spot.last == page => {}
                        Some(spot) => (spot.pages, spot.last) = (spot.pages + 1, page),
                        None if room => spots.push(Spot {
                            cell,
                            pages: 1,
                            first: page,
                            last: page,
                        }),
                        None => {}
                    }
                }
            }
            places
        });
        // How many pages have the run, and the first of them.
        let copies = |(r, text): &(Rect, String)| {
            let (key, (x, y)) = (squeeze(text), cell(r));
            let spots = places.get(&key).filter(|_| !key.is_empty());
            let near = |spot: &&Spot| spot.cell.0.abs_diff(x) <= 1 && spot.cell.1.abs_diff(y) <= 1;
            let spots = spots.into_iter().flatten().filter(near);
            spots.fold((0, usize::MAX), |all, spot| {
                (all.0 + spot.pages, all.1.min(spot.first))
            })
        };
        let runs = self.runs.get(page).map_or(&[][..], Vec::as_slice);
        let mut before = true;
        let mut own = Vec::new();
        for run in runs.iter().filter(|run| run.0.y > low) {
            let (count, first) = copies(run);
            if count >= self.many() {
                before &= first < page;
                own.push(run.clone());
            }
        }
        marks_of(&own).into_iter().map(|m| (m, before)).collect()
    }
}

/// A line of the title that every page repeats.
pub(super) struct Standing<'a> {
    pub row: Row<'a>,
    /// A page before has it.
    pub before: bool,
    /// The text of the page is printed over it.
    pub under: bool,
}

/// The lines of the title that every page repeats, and the other rows of the
/// page. The title begins with the first line of the page and has a type of
/// its own; the steps of a slide repeat the text too. A run beside its words,
/// as the name behind "Name:", makes a line the page's own, and so do cells.
/// On a page of the usual height, a title that stands free is found as any
/// other line.
pub(super) fn parted<'a>(
    all: &[Row<'a>],
    margins: &Margins,
    page: usize,
    visible: Rect,
) -> Option<(Vec<Standing<'a>>, Vec<Row<'a>>)> {
    let deep = DEEP * visible.height;
    if deep >= LOW && !all.iter().take(MAX_LINES).any(printed_over) {
        return None;
    }
    // The top of a line stands in the band, its baseline a little lower.
    let low = visible.y + visible.height - 1.25 * deep.max(LOW);
    let marks = margins.standing(page, low);
    if marks.is_empty() {
        return None;
    }
    let own = |s: &TextSpan| {
        let r = &s.bbox;
        let mut there = marks.iter().filter(|(m, _)| {
            (m.y - r.y).abs() <= PLACE && r.x >= m.x0 - PLACE && r.right() <= m.x1 + PLACE
        });
        there.any(|(m, _)| {
            let key = squeeze(&s.text);
            !key.is_empty() && m.key.contains(&key)
        })
    };
    let spans = all.iter().flat_map(|row| row.spans.iter().copied());
    let (own, text): (Vec<&TextSpan>, Vec<&TextSpan>) = spans.partition(|s| own(s));
    let (lines, Some(face)) = (rows(own), face(&text)) else {
        return None;
    };
    let above = |row: &Row| text.iter().any(|s| s.bbox.y > row.y + PLACE);
    if lines.first().is_none_or(above) {
        return None;
    }
    let mut title: Vec<Row> = Vec::new();
    for row in lines.into_iter().take(MAX_LINES) {
        let close = title.last().is_none_or(|last| {
            let size = last.size.max(row.size);
            last.y - row.y <= APART * LEADING * size
        });
        let beside = text.iter().any(|s| {
            let level = (s.bbox.y - row.y).abs() <= PLACE;
            let (small, large) = (s.font_size.min(row.size), s.font_size.max(row.size));
            level && large <= LARGER * small && !over(&row.rect, &s.bbox, small)
        });
        if !close || beside || row.face() == face || !row.whole() || !row.worded() {
            break;
        }
        title.push(row);
    }
    let under = |row: &Row| text.iter().any(|s| s.bbox.intersects(&row.rect));
    let under: Vec<bool> = title.iter().map(under).collect();
    if title.is_empty() || deep >= LOW && !under.contains(&true) {
        return None;
    }
    let own = title.iter().flat_map(|row| row.spans.iter());
    let own: HashSet<*const TextSpan> = own.map(|s| std::ptr::from_ref(*s)).collect();
    let spans = all.iter().flat_map(|row| row.spans.iter().copied());
    let rest = rows(spans.filter(|s| !own.contains(&std::ptr::from_ref(*s))));
    let before = marks.first().is_some_and(|(_, before)| *before);
    let title = title.into_iter().zip(under);
    let title = title.map(|(row, under)| Standing { row, before, under });
    Some((title.collect(), rest))
}
