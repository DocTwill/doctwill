//! The columns of a Word table whose rows end their cells a little apart, see `crate::edges`.
use office_oxide::ir::{Element, Table, TableCell};
use std::mem;

/// How many columns and rows each cell takes, row by row.
type Sizes = Vec<Vec<[usize; 2]>>;

fn sizes(table: &Table) -> Sizes {
    let size = |cell: &TableCell| [cell.col_span, cell.row_span].map(|n| n.max(1) as usize);
    let rows = table.rows.iter();
    rows.map(|row| row.cells.iter().map(size).collect())
        .collect()
}

/// The first column of each cell, and the one after its last. A cell takes the next columns that no
/// cell from above fills.
fn columns(sizes: &Sizes) -> Vec<Vec<[usize; 2]>> {
    // The cells that reach down into the next rows, from left to right, and the row where they end.
    let mut above: Vec<([usize; 2], usize)> = vec![];
    let row = |(r, row): (usize, &Vec<[usize; 2]>)| {
        let filled = mem::take(&mut above).into_iter();
        let mut filled = filled.filter(|&(_, end)| end > r).peekable();
        let (mut columns, mut next) = (vec![], 0);
        for &[wide, tall] in row {
            while let Some(cell) = filled.next_if(|&([start, _], _)| start <= next) {
                next = next.max(cell.0[1]);
                above.push(cell);
            }
            let here = [next, next + wide];
            if tall > 1 {
                above.push((here, r + tall));
            }
            columns.push(here);
            next = here[1];
        }
        above.extend(filled);
        columns
    };
    sizes.iter().enumerate().map(row).collect()
}

/// Puts the cells on the columns that a person sees. `places` says for each cell of each row where
/// it begins and ends, but not for an empty one that only stands for columns that the row leaves out.
pub(super) fn settle(table: &mut Table, places: &[Vec<Option<[f64; 2]>>]) {
    // A cell that is merged down has its edges in each of its rows.
    let mut rows: Vec<Vec<f64>> = vec![vec![]; table.rows.len()];
    for (r, (row, places)) in table.rows.iter().zip(places).enumerate() {
        for (cell, sides) in row.cells.iter().zip(places) {
            let end = rows.len().min(r + cell.row_span.max(1) as usize);
            let sides = sides.iter().flatten();
            rows[r..end]
                .iter_mut()
                .for_each(|row| row.extend(sides.clone()));
        }
    }
    let order = |edges: &mut Vec<f64>| {
        edges.sort_unstable_by(f64::total_cmp);
        edges.dedup();
    };
    rows.iter_mut().for_each(order);
    let mut edges = rows.concat();
    order(&mut edges);
    let (Some(&first), Some(&last), many) = (edges.first(), edges.last(), edges.len()) else {
        return;
    };
    // The left side of a row is an edge as well. The space before it is wider than any cell.
    let far = last - 2. * first;
    edges.iter_mut().for_each(|edge| *edge += far);
    let rows = rows.iter().map(|row| row.iter().map(|edge| edge + far));
    crate::edges::join(&mut edges, rows);
    if edges.len() == many {
        return;
    }
    let place = |edge: f64| edges.partition_point(|&at| at <= edge + far) - 1;
    let old = columns(&sizes(table));
    let (mut wanted, mut sizes) = (vec![], Sizes::new());
    for ((row, places), old) in table.rows.iter().zip(places).zip(old) {
        let (mut columns, mut size) = (vec![], vec![]);
        for (cell, sides) in row.cells.iter().zip(places) {
            let Some(sides) = sides else { continue };
            let [start, end] = sides.map(place);
            if start == end {
                return;
            }
            if columns.is_empty() && start > 0 && old[0][0] == 0 {
                // The row begins further right.
                columns.push([0, start]);
                size.push([start, 1]);
            }
            columns.push([start, end]);
            size.push([end - start, cell.row_span.max(1) as usize]);
        }
        wanted.push(columns);
        sizes.push(size);
    }
    if columns(&sizes) != wanted {
        return;
    }
    for ((row, places), sizes) in table.rows.iter_mut().zip(places).zip(sizes) {
        let mut places = places.iter();
        row.cells
            .retain(|_| places.next().is_some_and(Option::is_some));
        if row.cells.len() < sizes.len() {
            let gap = TableCell {
                width_twips: Some(ABSENT),
                ..TableCell::default()
            };
            row.cells.insert(0, gap);
        }
        for (cell, [wide, _]) in row.cells.iter_mut().zip(sizes) {
            cell.col_span = wide as u32;
        }
    }
}

/// The width of a cell that stands for the columns that its row leaves out. It is over a kilometre.
const ABSENT: u32 = i32::MAX as u32;

/// Such a cell in the text of a Word file, for `n` columns. The shared reader takes at most a thousand
/// for one cell. A cell for each column would need far more memory than the file.
pub(super) fn gap(prefix: &str, n: usize) -> String {
    let cell = |columns: usize| {
        let width = format!("<{prefix}tcW {prefix}w=\"{ABSENT}\" {prefix}type=\"dxa\"/>");
        let span = format!("<{prefix}gridSpan {prefix}val=\"{columns}\"/>");
        format!("<{prefix}tc><{prefix}tcPr>{width}{span}</{prefix}tcPr><{prefix}p/></{prefix}tc>")
    };
    let rest = Some(n % 1000).filter(|rest| *rest > 0);
    cell(1000).repeat(n / 1000) + &rest.map_or(String::new(), cell)
}

/// Whether a cell stands for columns that its row leaves out. One of the file that says this width too
/// and holds something is a cell.
pub(super) fn absent(cell: &TableCell) -> bool {
    let blank = |e: &Element| matches!(e, Element::Paragraph(p) if p.content.is_empty());
    cell.width_twips == Some(ABSENT) && cell.content.iter().all(blank)
}

/// Does so for a table of a DOCX file, which has a width for each column between two edges.
pub(super) fn level(table: &mut Table) {
    let mut cells = table.rows.iter().flat_map(|row| &row.cells);
    let wide = |cell: &TableCell| cell.col_span > 1 && !absent(cell);
    if table.column_widths_twips.is_empty() || !cells.any(wide) {
        return;
    }
    let mut edges = vec![0.];
    let mut at = 0.;
    edges.extend(table.column_widths_twips.iter().map(|&wide| {
        at += f64::from(wide);
        at
    }));
    let mut places = vec![];
    for (row, columns) in table.rows.iter().zip(columns(&sizes(table))) {
        let mut here = vec![];
        for [start, end] in columns {
            let (Some(&start), Some(&end)) = (edges.get(start), edges.get(end)) else {
                return;
            };
            here.push(Some([start, end]));
        }
        let gaps = row.cells.iter().map(absent);
        here.iter_mut()
            .zip(gaps)
            .filter(|(_, gap)| *gap)
            .for_each(|(sides, _)| *sides = None);
        places.push(here);
    }
    settle(table, &places);
}
