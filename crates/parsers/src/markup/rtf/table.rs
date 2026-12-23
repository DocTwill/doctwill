//! Tables of RTF, where a row only names the right edge of each cell.
use super::super::Plan;
use doctwill_core::{Error, Limits, Merge, Result};
use doctwill_renderers::{Header, Look};
use std::{collections::HashMap, rc::Rc};

/// Edges this close, in twentieths of a point, belong to one column.
const NEAR: i32 = 20;
/// Columns of a table, as in the other readers of markup.
pub(super) const MAX_COLUMNS: usize = 16384;

#[derive(Clone, Copy, Default)]
pub(super) struct Edge {
    pub(super) right: i32,
    /// The cell continues the one before it, or the one above.
    pub(super) left: bool,
    pub(super) above: bool,
    /// The colour behind it, by its number in the file, and how dark a grey or a pattern is.
    pub(super) fill: [i32; 2],
}

/// The settings of a row: the edges of its cells, and whether it repeats as
/// a header.
#[derive(Clone, Default)]
pub(super) struct Shape {
    pub(super) edges: Vec<Edge>,
    pub(super) header: bool,
}

#[derive(Default)]
pub(super) struct Cell {
    pub(super) text: String,
    pub(super) nested: Vec<Plan>,
    /// How its first text looks: bold, slanted, in the middle, at the right. And what is behind them,
    /// as an edge says it.
    pub(super) look: Option<([bool; 4], [i32; 2])>,
}

impl Cell {
    pub(super) fn blank(&self) -> bool {
        self.text.is_empty() && self.nested.is_empty()
    }
}

#[derive(Default)]
pub(super) struct Table {
    rows: Vec<(Vec<Cell>, Rc<Shape>)>,
    row: Vec<Cell>,
    pub(super) cell: Cell,
}

/// A cell with the edge at its right, if its row names one, and whether it continues the cell above.
struct Ended {
    right: Option<i32>,
    above: bool,
    cell: Cell,
}

/// The cells of a row. One that continues the cell before it only moves the edge of that cell.
fn ended((cells, shape): (Vec<Cell>, Rc<Shape>)) -> Vec<Ended> {
    let mut row: Vec<Ended> = Vec::with_capacity(cells.len());
    for (i, mut cell) in cells.into_iter().enumerate() {
        let edge = shape.edges.get(i).copied();
        let right = edge.map(|edge| edge.right);
        let Edge {
            left, above, fill, ..
        } = edge.unwrap_or_default();
        if let Some(look) = &mut cell.look {
            look.1 = fill;
        }
        match row.last_mut() {
            Some(before) if left && cell.blank() => before.right = right,
            _ => row.push(Ended { right, above, cell }),
        }
    }
    row
}

/// A cell of the row above, as far as a merged cell can continue it.
struct Above {
    end: usize,
    /// Its place among the merged ranges.
    range: Option<usize>,
}

impl Table {
    /// Whether it still has to know how the first text of the cell looks.
    pub(super) fn asks(&self) -> bool {
        self.rows.len() < Header::LOOKS && self.cell.look.is_none()
    }

    pub(super) fn end_cell(&mut self) {
        self.row.push(std::mem::take(&mut self.cell));
    }

    /// End a row. Text after its last cell mark still belongs to the row.
    pub(super) fn end_row(&mut self, shape: &Rc<Shape>) {
        if !self.cell.blank() {
            self.end_cell();
        }
        if !self.row.is_empty() {
            self.rows
                .push((std::mem::take(&mut self.row), shape.clone()));
        }
    }

    /// The text of a table that never ended a cell, which is no table.
    pub(super) fn loose(&mut self) -> Option<Cell> {
        self.is_loose().then(|| std::mem::take(&mut self.cell))
    }

    pub(super) fn is_loose(&self) -> bool {
        self.rows.is_empty() && self.row.is_empty()
    }

    /// Place all cells on the edges that the rows share. `left` is the number
    /// of cells the document may still hold.
    pub(super) fn plan(self, left: &mut usize, limits: Limits) -> Result<Option<Plan>> {
        if self
            .rows
            .iter()
            .all(|(cells, _)| cells.iter().all(Cell::blank))
        {
            return Ok(None);
        }
        let mut plan = Plan {
            headers: self
                .rows
                .iter()
                .take_while(|(_, shape)| shape.header)
                .count(),
            ..Plan::default()
        };
        let rows: Vec<Vec<Ended>> = self.rows.into_iter().map(ended).collect();
        let edges = |row: &Vec<Ended>| -> Vec<i32> {
            let edges = row.iter().filter_map(|cell| cell.right);
            edges.collect()
        };
        let mut ends: Vec<i32> = rows.iter().flat_map(edges).collect();
        ends.sort_unstable();
        ends.dedup_by(|next, first| next.saturating_sub(*first) <= NEAR);
        let mut ends: Vec<f64> = ends.into_iter().map(f64::from).collect();
        // Only edges of different rows can be one.
        if rows.iter().all(|row| row.len() < ends.len()) {
            let edges = rows.iter().map(|row| edges(row).into_iter().map(f64::from));
            crate::edges::join(&mut ends, edges);
        }
        let mut above: HashMap<usize, Above> = HashMap::new();
        for (r, cells) in rows.into_iter().enumerate() {
            let mut places: Vec<(usize, usize, bool, Cell)> = Vec::with_capacity(cells.len());
            for Ended { right, above, cell } in cells {
                let start = places.last().map_or(0, |place| place.1);
                let right = right.map_or(f64::NEG_INFINITY, f64::from);
                let end = ends.partition_point(|&end| end <= right).max(start + 1);
                if end > MAX_COLUMNS {
                    return Err(Error::Limit("max_cells", limits.max_cells));
                }
                places.push((start, end, above, cell));
            }
            plan.columns = plan.columns.max(places.last().map_or(0, |place| place.1));
            *left = left
                .checked_sub(plan.columns)
                .ok_or(Error::Limit("max_cells", limits.max_cells))?;
            let mut values = vec![];
            let mut current = HashMap::new();
            for (start, end, continued, cell) in places {
                let mut merge = |rowspan| {
                    plan.spans.push(Merge {
                        row: r + 2 - rowspan,
                        column: start + 1,
                        rowspan,
                        colspan: end - start,
                    });
                    plan.spans.len() - 1
                };
                let origin = above.remove(&start).filter(|origin| origin.end == end);
                let range = match origin {
                    Some(origin) if continued && cell.blank() => Some(match origin.range {
                        Some(range) => {
                            plan.spans[range].rowspan += 1;
                            range
                        }
                        None => merge(2),
                    }),
                    _ => (end - start > 1).then(|| merge(1)),
                };
                current.insert(start, Above { end, range });
                for nested in cell.nested {
                    plan.nested.push((r + 1, start + 1, nested));
                }
                if !cell.text.is_empty() {
                    plan.more.push(cell.look.map(Look::new));
                    values.push((start, cell.text));
                }
            }
            above = current;
            plan.rows.push(values);
        }
        plan.ends = ends;
        Ok(Some(plan))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape(edges: &[(i32, bool, bool)]) -> Rc<Shape> {
        Rc::new(Shape {
            edges: edges
                .iter()
                .map(|&(right, left, above)| Edge {
                    right,
                    left,
                    above,
                    ..Edge::default()
                })
                .collect(),
            header: false,
        })
    }

    fn row(table: &mut Table, texts: &[&str], shape: &Rc<Shape>) {
        for text in texts {
            table.cell.text = (*text).to_owned();
            table.end_cell();
        }
        table.end_row(shape);
    }

    #[test]
    fn rows_of_other_widths_share_their_edges() {
        let mut table = Table::default();
        row(
            &mut table,
            &["a", "b"],
            &shape(&[(1000, false, false), (3000, false, false)]),
        );
        row(
            &mut table,
            &["c", "d", "e"],
            &shape(&[
                (1010, false, false),
                (2000, false, false),
                (3000, false, false),
            ]),
        );
        row(
            &mut table,
            &["f", ""],
            &shape(&[(1000, false, false), (3000, false, true)]),
        );
        let plan = table.plan(&mut 100, Limits::default()).unwrap().unwrap();
        assert_eq!(plan.columns, 3);
        let rows: Vec<Vec<usize>> = plan
            .rows
            .iter()
            .map(|r| r.iter().map(|(c, _)| *c).collect())
            .collect();
        assert_eq!(rows, [vec![0, 1], vec![0, 1, 2], vec![0]]);
        let spans: Vec<_> = plan
            .spans
            .iter()
            .map(|m| (m.row, m.column, m.rowspan, m.colspan))
            .collect();
        // The cell of `b` spans two columns; the last row's second cell does
        // not continue it, because their columns differ.
        assert_eq!(spans, [(1, 2, 1, 2), (3, 2, 1, 2)]);
    }

    #[test]
    fn cells_beyond_the_limit_fail() {
        let mut table = Table::default();
        row(
            &mut table,
            &["a", "b", "c"],
            &shape(&[
                (1, false, false),
                (2000, false, false),
                (3000, false, false),
            ]),
        );
        assert!(table.plan(&mut 2, Limits::default()).is_err());
    }
}
