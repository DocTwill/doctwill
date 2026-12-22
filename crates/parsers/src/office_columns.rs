//! The columns of a Word table whose rows end their cells a little apart, see `crate::edges`.
use office_oxide::ir::Table;
use std::mem;

/// The columns that each cell takes, row by row: the next ones that no cell from above fills.
fn columns(table: &Table) -> Vec<[usize; 2]> {
    let mut columns = vec![];
    // The cells that reach down into the next rows, from left to right, and the row where they end.
    let mut above: Vec<([usize; 2], usize)> = vec![];
    for (r, row) in table.rows.iter().enumerate() {
        let mut open = mem::take(&mut above)
            .into_iter()
            .filter(|&(_, end)| end > r)
            .peekable();
        let mut next = 0;
        for cell in &row.cells {
            while let Some(filled) = open.next_if(|&([start, _], _)| start <= next) {
                next = next.max(filled.0[1]);
                above.push(filled);
            }
            let here = [next, next + cell.col_span.max(1) as usize];
            if cell.row_span > 1 {
                above.push((here, r + cell.row_span as usize));
            }
            columns.push(here);
            next = here[1];
        }
        above.extend(open);
    }
    columns
}

/// Puts the cells on the columns that a person sees. `places` says where each cell begins and ends.
pub(super) fn settle(table: &mut Table, places: &[[f64; 2]]) {
    // A cell that is merged down has its edges in each of its rows.
    let mut rows: Vec<Vec<f64>> = vec![vec![]; table.rows.len()];
    let mut each = places.iter();
    for (r, row) in table.rows.iter().enumerate() {
        for (cell, sides) in row.cells.iter().zip(&mut each) {
            let end = rows.len().min(r + cell.row_span.max(1) as usize);
            rows[r..end].iter_mut().for_each(|row| row.extend(sides));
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
    let place = |edge: f64| {
        edges
            .partition_point(|&at| at <= edge + far)
            .saturating_sub(1)
    };
    let wanted: Vec<_> = places.iter().map(|sides| sides.map(place)).collect();
    let mut spans: Vec<u32> = wanted
        .iter()
        .map(|[start, end]| (end - start) as u32)
        .collect();
    swap(table, &mut spans);
    if columns(table) != wanted {
        // A row begins further right, or two cells share a place.
        swap(table, &mut spans);
    }
}

/// Exchanges the widths of all cells.
fn swap(table: &mut Table, spans: &mut [u32]) {
    let cells = table.rows.iter_mut().flat_map(|row| &mut row.cells);
    for (cell, span) in cells.zip(spans) {
        mem::swap(&mut cell.col_span, span);
    }
}
