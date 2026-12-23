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
/// So many rows with the words of a line are looked at for its columns.
const MAX_SAME: usize = 32;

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
            lost: lines(texts).count().saturating_sub(beside),
        }
    }

    /// Whether so many lines of values stand outside all tables that another reading can be better.
    pub fn loses(&self) -> bool {
        self.lost >= LEAST
    }

    /// Whether a view of the whole page is better. It has more rows, says nothing twice, the words of
    /// each row of the grids stand in one row of its tables, and `texts`, those around the grids, keep
    /// their columns.
    pub fn worse(&self, view: &str, texts: &[(Rect, String)], spans: &[TextSpan]) -> bool {
        let rows: Vec<HashSet<String>> = shown(view)
            .map(|(_, line)| words(line).into_iter().collect())
            .collect();
        let held = |row: &Vec<String>| rows.iter().any(|r| row.iter().all(|w| r.contains(w)));
        rows.len() >= self.grids.len() + self.beside + LEAST
            && rows.len() * (self.grids.len() + self.beside + self.lost) <= MAX_PAIRS
            && self.grids.iter().all(held)
            && !moved(texts, view, &rows)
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

/// The rows in the tables of a view, each with the number of its table.
fn shown(view: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut table = 0;
    let rows = view.lines().filter_map(move |line| {
        let row = line.trim_start().starts_with('|');
        table += usize::from(!row);
        row.then_some((table, line))
    });
    rows.filter(|(_, l)| l.split('|').filter(|f| filled(f)).nth(2).is_some())
}

/// A field of a printed line: its words, and where it begins and ends.
type Field = (Vec<String>, (f32, f32));

/// Whether the rows of a view have the fields of a printed line in another order, or in other columns
/// than those of the line above. A file can name the cells of its table in any order, and leave out the
/// empty ones: the values then stand below the wrong names. `held` has the words of each row.
fn moved(texts: &[(Rect, String)], view: &str, held: &[HashSet<String>]) -> bool {
    let rows: Vec<_> = shown(view).collect();
    let mut above: Option<(usize, Vec<Field>, Vec<Option<usize>>)> = None;
    for line in lines(texts) {
        let fields = line.iter().map(|texts| {
            let ends = texts.iter().map(|t| t.0.x + t.0.width);
            let words = texts.iter().flat_map(|t| words(&t.1)).collect();
            (words, (texts[0].0.x, ends.fold(f32::MIN, f32::max)))
        });
        let fields: Vec<Field> = fields.filter(|f: &Field| !f.0.is_empty()).collect();
        let has =
            |row: &HashSet<String>| fields.iter().all(|f| f.0.iter().all(|w| row.contains(w)));
        let rows = (rows.iter().zip(held).filter(|(_, row)| has(row))).take(MAX_SAME);
        let mut rows = rows.filter_map(|((table, row), _)| Some((*table, places(&fields, row)?)));
        let Some(first) = rows.next() else {
            above = None;
            continue;
        };
        let ordered = |row: &(usize, Vec<Option<usize>>)| row.1.iter().flatten().is_sorted();
        let Some((table, places)) = std::iter::once(first).chain(rows).find(ordered) else {
            return true;
        };
        if let Some(above) = above.filter(|above| above.0 == table)
            && shifted((&above.1, &above.2), (&fields, &places))
        {
            return true;
        }
        above = Some((table, fields, places));
    }
    false
}

/// Which cell of a row has each field, if only one has it. None if no cell has one of them.
fn places(fields: &[Field], row: &str) -> Option<Vec<Option<usize>>> {
    let cells: Vec<Vec<String>> = row.split('|').map(words).collect();
    let place = |(field, _): &Field| {
        let holds = |cell: &Vec<String>| cell.windows(field.len()).any(|words| words == &field[..]);
        let mut found = cells.iter().enumerate().filter(|(_, cell)| holds(cell));
        let first = found.next()?.0;
        Some(found.next().is_none().then_some(first))
    };
    fields.iter().map(place).collect()
}

/// Whether two fields stand below each other on the page, and in different columns of the table. A name
/// over several columns tells nothing.
fn shifted(above: (&[Field], &[Option<usize>]), below: (&[Field], &[Option<usize>])) -> bool {
    let meet = |a: &Field, b: &Field| {
        let (a, b) = (a.1, b.1);
        a.1.min(b.1) - a.0.max(b.0) > 0.5 * (a.1 - a.0).min(b.1 - b.0)
    };
    let only = |field: &Field, others: &[Field]| {
        let mut met = others.iter().enumerate().filter(|(_, o)| meet(field, o));
        met.next().filter(|_| met.next().is_none()).map(|(n, _)| n)
    };
    let mut pairs = above.0.iter().zip(above.1).filter_map(|(field, place)| {
        let n = only(field, below.0)?;
        only(&below.0[n], above.0)?;
        Some((*place)? != below.1[n]?)
    });
    pairs.any(|shifted| shifted)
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

/// The lines in which three fields or more have a digit.
fn lines(texts: &[(Rect, String)]) -> impl Iterator<Item = Vec<Vec<&(Rect, String)>>> {
    let level = |a: &(Rect, String), b: &(Rect, String)| {
        (a.0.y - b.0.y).abs() < 0.3 * a.0.height.min(b.0.height)
    };
    let digits = |t: &&(Rect, String)| t.1.contains(|c: char| c.is_ascii_digit());
    let lines = texts.chunk_by(level).map(fields);
    lines.filter(move |fields| {
        let mut values = fields.iter().filter(|field| field.iter().any(digits));
        values.nth(2).is_some()
    })
}

/// The texts of a printed line from the left. At least the size of their font parts two fields.
fn fields(line: &[(Rect, String)]) -> Vec<Vec<&(Rect, String)>> {
    let mut line: Vec<_> = line.iter().collect();
    line.sort_by(|a, b| a.0.x.total_cmp(&b.0.x));
    let joined = |a: &&(Rect, String), b: &&(Rect, String)| {
        b.0.x - (a.0.x + a.0.width) < a.0.height.max(b.0.height)
    };
    line.chunk_by(joined).map(<[_]>::to_vec).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUDGET: [[&str; 5]; 6] = [
        ["Costs", "FY 2019", "FY 2020", "FY 2021", "FY 2022"],
        ["Hours", "", "2,189", "2,190", "2,191"],
        ["Cost per hour", "104.00", "113.69", "117.00", "120.00"],
        ["Fuel", "", "31.40", "32.10", "33.60"],
        ["Drivers", "63.90", "66.10", "68.70", "70.50"],
        ["Rent", "9.30", "9.60", "9.90", "10.20"],
    ];

    #[test]
    fn a_view_that_moves_values_to_other_columns_is_no_better() {
        let mut texts = Vec::new();
        for (n, row) in BUDGET.iter().enumerate() {
            for (k, text) in row.iter().enumerate().filter(|(_, text)| !text.is_empty()) {
                let width = 5. * text.len() as f32;
                let x = if k == 0 {
                    60.
                } else {
                    120. + 60. * k as f32 - width
                };
                let (y, height) = (600. - 12. * n as f32, 9.);
                texts.push((
                    Rect {
                        x,
                        y,
                        width,
                        height,
                    },
                    (*text).to_owned(),
                ));
            }
        }
        let run = |(bbox, text): &(Rect, String)| TextSpan {
            bbox: *bbox,
            text: text.clone(),
            ..TextSpan::default()
        };
        let spans: Vec<TextSpan> = texts.iter().map(run).collect();
        let around = Around::of(&[], &texts, 0);
        assert!(around.loses());
        let better = |row: &dyn Fn(&[&str]) -> Vec<String>| {
            let rows = BUDGET
                .iter()
                .map(|r| format!("| {} |\n", row(r).join(" | ")));
            around.worse(&rows.collect::<String>(), &texts, &spans)
        };
        let owned = |row: &[&str]| -> Vec<String> { row.iter().map(|f| (*f).to_owned()).collect() };
        assert!(better(&owned));
        // The tags of a file name the label of each row last.
        assert!(!better(&|row| owned(&[&row[1..], &row[..1]].concat())));
        // They leave out the empty cells, and the values begin in the first column.
        let filled = |row: &[&str]| {
            let mut row = owned(row);
            row.retain(|field| !field.is_empty());
            row
        };
        assert!(!better(&filled));
    }
}
