//! Tables beside the grids of a page. A page with a ruled table is read piece by piece around it,
//! while the reading by rows sees whole pages only. Another table on the page that has no lines can
//! fall into loose values then.
use super::{
    compose::{Body, Part, displayed},
    grow::words,
    outside::Piece,
    ruled::Region,
};
use doctwill_pdf::{geometry::Rect, layout::TextSpan};
use std::collections::HashSet;

/// The fewest lines of values that make another reading worth its time, and the fewest rows that it
/// has to win.
const LEAST: usize = 4;
/// The most pairs of rows that are compared.
const MAX_PAIRS: usize = 1_000_000;

/// What the reading around the grids of a page has. Rows count from three filled fields on.
pub(super) struct Around {
    /// The words of each row of the grids.
    grids: Vec<Vec<String>>,
    /// The rows of the tables between the grids.
    beside: usize,
    /// Lines with three values outside all tables.
    lost: usize,
}

impl Around {
    /// `texts` are those around the grids, from the top down.
    pub fn of(regions: &[Region], texts: &[(Rect, String)], beside: usize) -> Self {
        // The name in the corner of a grid can stand above it as a title elsewhere.
        let grids = regions.iter().flat_map(|r| r.fields.iter().enumerate());
        let grids = (grids.filter(|(_, row)| wide(row)))
            .map(|(n, row)| words(&row[usize::from(n == 0)..].join(" ")));
        Self {
            grids: grids.collect(),
            beside,
            lost: lines(texts).saturating_sub(beside),
        }
    }

    /// Whether so many lines of values stand outside all tables that another reading can be better.
    pub fn loses(&self) -> bool {
        self.lost >= LEAST
    }

    /// Whether a view of the whole page is better. It has more rows, says nothing twice, and the words
    /// of each row of the grids stand in one row of its tables.
    pub fn worse(&self, view: &str, spans: &[TextSpan]) -> bool {
        let rows: Vec<HashSet<String>> = shown(view)
            .map(|line| words(line).into_iter().collect())
            .collect();
        let held = |row: &Vec<String>| rows.iter().any(|r| row.iter().all(|w| r.contains(w)));
        rows.len() >= self.grids.len() + self.beside + LEAST
            && rows.len() * self.grids.len() <= MAX_PAIRS
            && self.grids.iter().all(held)
            && !twice(spans, view)
    }
}

/// How many rows the tables have that were painted around the grids.
pub(super) fn tables(parts: &[Part]) -> usize {
    let tables = parts.iter().flat_map(|p| match &p.body {
        Body::Table(rows, _) => &rows[..],
        _ => &[],
    });
    tables.filter(wide).count()
}

/// The same for a piece of the first view.
pub(super) fn rows(piece: &Piece) -> usize {
    match piece {
        Piece::Text(view) => shown(view).count(),
        Piece::Table(_) | Piece::Line(..) => 0,
    }
}

/// The rows in the tables of a view.
fn shown(view: &str) -> impl Iterator<Item = &str> {
    let rows = view.lines().filter(|l| l.trim_start().starts_with('|'));
    rows.filter(|l| l.split('|').filter(|f| filled(f)).nth(2).is_some())
}

fn wide(row: &&Vec<String>) -> bool {
    row.iter().filter(|f| filled(f)).nth(2).is_some()
}

fn filled(field: &str) -> bool {
    field.contains(|c: char| !" -:".contains(c))
}

/// Whether a view has more letters and digits than the page: a part stands in it twice, in a table
/// and below it. One in a hundred is left for signs like "ﬁ", which are written as two.
fn twice(spans: &[TextSpan], view: &str) -> bool {
    let signs = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).count();
    let page: usize = spans.iter().map(|s| signs(&s.text)).sum();
    signs(&displayed(view)) > page + page / 100
}

/// The lines in which three texts or more, at least the size of their font apart, have a digit.
fn lines(texts: &[(Rect, String)]) -> usize {
    let level = |a: &(Rect, String), b: &(Rect, String)| {
        (a.0.y - b.0.y).abs() < 0.3 * a.0.height.min(b.0.height)
    };
    let values = |line: &&[(Rect, String)]| {
        let mut line: Vec<_> = line.iter().collect();
        line.sort_by(|a, b| a.0.x.total_cmp(&b.0.x));
        let joined = |a: &&(Rect, String), b: &&(Rect, String)| {
            b.0.x - (a.0.x + a.0.width) < a.0.height.max(b.0.height)
        };
        let digits = |t: &&(Rect, String)| t.1.contains(|c: char| c.is_ascii_digit());
        let fields = line.chunk_by(joined);
        let mut values = fields.filter(|field| field.iter().any(digits));
        values.nth(2).is_some()
    };
    texts.chunk_by(level).filter(values).count()
}
