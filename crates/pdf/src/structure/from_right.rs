// DocTwill: this file is new.
//! The side at which a table begins that is found by the places of its words.
use super::{
    table_extractor::{TableCell, TableRow},
    Table,
};
use crate::{layout::TextSpan, text::rtl_columns::reads_from_right};

/// So many rows of a table tell in which order its cells are painted.
const ROWS: usize = 40;
/// So many runs of a page tell from which side the text beside a table is read.
const RUNS: usize = 2000;
/// How many cells of a table are painted to the left of the one before in their row, for each that is
/// painted to its right, at least, if the table begins at its right side.
const LEFTWARDS: usize = 2;

/// Tables with the right column as the first one, if they begin there. The letters alone do not tell: a
/// table can begin at the left in a text that is read from the right. But the cells of a row are painted
/// in the order in which they are read.
pub(crate) fn turned(mut tables: Vec<Table>, runs: &[TextSpan]) -> Vec<Table> {
    if tables.is_empty() || !runs.iter().any(|run| run.rtl_place.is_some()) {
        return tables;
    }
    let mut lines: Vec<(f32, &TextSpan)> = (runs.iter())
        .map(|run| (run.bbox.center().y, run))
        .collect();
    lines.sort_by(|a, b| a.0.total_cmp(&b.0));
    for table in &mut tables {
        let own = table.rows.iter().flat_map(|row| &row.cells);
        let outside = |run: &&TextSpan| {
            let inside = |bbox: crate::geometry::Rect| bbox.contains_point(&run.bbox.center());
            !table.bbox.is_some_and(inside)
        };
        let beside = runs.iter().take(RUNS).filter(outside);
        // A table of numbers or of names in Latin letters is read as the text around it.
        if painted_from_right(table, &lines)
            && (reads_from_right(own.map(|cell| &*cell.text))
                || reads_from_right(beside.map(|run| &*run.text)))
        {
            turn(&mut table.rows);
        }
    }
    tables
}

/// Whether the cells of most rows are painted one to the left of the other. `lines` are the runs of the
/// page with their heights, from below.
fn painted_from_right(table: &Table, lines: &[(f32, &TextSpan)]) -> bool {
    let begun = |cell: &TableCell| {
        let word = cell.spans.first()?.bbox;
        let (at, near) = (word.center(), word.height);
        let from = lines.partition_point(|(y, _)| *y < at.y - near);
        let level = lines[from..].iter().take_while(|(y, _)| *y <= at.y + near);
        let own = level.filter(|(_, run)| run.bbox.contains_point(&at));
        own.map(|(_, run)| run.sequence).min()
    };
    let (mut left, mut right) = (0, 0);
    for row in table.rows.iter().take(ROWS) {
        let begun: Vec<usize> = row.cells.iter().filter_map(begun).collect();
        for pair in begun.windows(2) {
            left += usize::from(pair[1] < pair[0]);
            right += usize::from(pair[1] > pair[0]);
        }
    }
    left > LEFTWARDS * right
}

fn turn(rows: &mut [TableRow]) {
    let width = |row: &TableRow| row.cells.iter().map(|c| c.colspan.max(1) as usize).sum();
    let columns = rows.iter().map(width).max().unwrap_or(0);
    // A row has no cell of its own where one from above reaches into it.
    let merged = rows
        .iter()
        .flat_map(|row| &row.cells)
        .any(|c| c.rowspan > 1);
    for row in rows {
        for _ in width(row)..if merged { 0 } else { columns } {
            row.cells.push(TableCell::new(String::new(), row.is_header));
        }
        row.cells.reverse();
    }
}
