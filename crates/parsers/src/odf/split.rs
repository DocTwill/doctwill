//! Split cells. OpenOffice writes a cell that was split as a table in the cell, which it marks as
//! no table of its own (`table:is-sub-table`). Before it knew cells merged down, it wrote the rows
//! beside such a cell in the same way. On the page they are rows and columns of the table around
//! them. Here too, so that each value stands below its heading and beside its label.
use super::{Element, Layout, MAX_COLUMNS, Row, Styles, attr, axis, count, tag};
use doctwill_core::{Limits, Result};
use std::collections::HashMap;

/// Edges of cells closer than this share of the width of their table are one edge: the widths in
/// a file are rounded.
const NEAR: f64 = 0.002;

/// A split cell: the table in it with its grid, and its place in the table around it.
pub(super) struct Part<'a> {
    pub table: Element<'a>,
    pub grid: Layout<'a>,
    pub row: usize,
    pub column: usize,
    pub tall: usize,
    pub wide: usize,
    /// How many hidden texts and pictures were counted in it
    pub counted: [usize; 2],
}

/// The table in a split cell, which holds nothing else.
pub(super) fn table<'a>(styles: &Styles<'a>, cell: Element<'a>) -> Option<Element<'a>> {
    let mut inside = cell.children().filter(|n| n.is_element());
    let table = inside.next()?;
    let split = tag(table) == "table"
        && attr(table, "is-sub-table") == Some("true")
        && inside.next().is_none();
    (split && !styles.hides("table", table) && single(table)).then_some(table)
}

/// Whether each row element of a table is one row. A writer repeats none; a spreadsheet, which
/// does, has no split cells.
pub(super) fn single(table: Element<'_>) -> bool {
    axis(table, "table-row")
        .all(|(row, ..)| matches!(attr(row, "number-rows-repeated"), None | Some("1")))
}

/// Where the columns of a table begin and end, if the file gives all their widths.
fn edges(styles: &Styles<'_>, table: Element<'_>, width: usize) -> Result<Option<Vec<f64>>> {
    let mut widths = Vec::new();
    for (column, hidden, _) in axis(table, "table-column") {
        if hidden {
            continue;
        }
        let style = attr(column, "style-name").and_then(|name| styles.widths.get(name));
        let more = count(column, "number-columns-repeated")?.min(width - widths.len());
        widths.extend(std::iter::repeat_n(
            style.copied().unwrap_or_default(),
            more,
        ));
        if widths.len() == width {
            break;
        }
    }
    // The width of a column, else its share of the table
    let known = (0..2).find(|&kind| widths.iter().all(|width| width[kind] > 0.));
    Ok(known.filter(|_| widths.len() == width).map(|kind| {
        let mut edges = vec![0.];
        for width in widths {
            edges.push(edges[edges.len() - 1] + f64::from(width[kind]));
        }
        edges
    }))
}

/// The columns of a grid at which a cell begins or ends, in order.
fn sides(grid: &Layout<'_>) -> Vec<usize> {
    let mut sides: Vec<usize> = grid
        .rows
        .iter()
        .flat_map(|row| &row.cells)
        .flat_map(|&(start, end, ..)| start..=end)
        .chain(grid.spans.iter().map(|span| span[1] + span[3]))
        .collect();
    sides.sort_unstable();
    sides.dedup();
    sides
}

/// Puts the edges in a split cell, which reaches from `start` to `end`, among those of the table:
/// one that is there already, or a new one, all in order. None if there is no room for them.
fn fit(
    own: impl Iterator<Item = f64>,
    start: f64,
    end: f64,
    near: f64,
    edges: &mut Vec<f64>,
) -> Option<Vec<f64>> {
    let mut fitted: Vec<f64> = Vec::new();
    let mut before = start;
    for edge in own {
        // `end` is an edge of the table, so there is one after the one before.
        let next = edges.partition_point(|&other| other <= before);
        let last = edges.partition_point(|&other| other < end);
        let at = edges
            .partition_point(|&other| other < edge)
            .clamp(next, last);
        let known = edges[next.max(at.saturating_sub(1))..=at]
            .iter()
            .copied()
            .filter(|&other| other < end && (other - edge).abs() <= near)
            .min_by(|a, b| (a - edge).abs().total_cmp(&(b - edge).abs()));
        before = if let Some(known) = known {
            known
        } else {
            // A column that rounding leaves no width still gets a place.
            let edge = if edge > before && edge < end {
                edge
            } else {
                (before + edges[next]) / 2.
            };
            let at = edges.partition_point(|&other| other < edge);
            if edge <= before || edges[at] <= edge || edges.len() > MAX_COLUMNS as usize {
                return None;
            }
            edges.insert(at, edge);
            edge
        };
        fitted.push(before);
    }
    Some(fitted)
}

/// Copies the cells of a grid to their places in a larger one.
struct Copies {
    rows: Vec<Row>,
    spans: Vec<[usize; 4]>,
}

impl Copies {
    /// `tops` says where each row of the grid begins, and where the last ends. `side` says where a
    /// column begins.
    fn add(
        &mut self,
        rows: Vec<Row>,
        spans: &[[usize; 4]],
        tops: &[usize],
        side: impl Fn(usize) -> usize,
    ) {
        let merged: HashMap<(usize, usize), [usize; 2]> = spans
            .iter()
            .map(|&[row, column, tall, wide]| ((row, column), [tall, wide]))
            .collect();
        let height = tops.len() - 1;
        for (row, cells) in rows
            .into_iter()
            .map(|row| row.cells)
            .enumerate()
            .take(height)
        {
            for (start, end, text, cell) in cells {
                for column in start..end {
                    let [tall, wide] = merged.get(&(row, column)).copied().unwrap_or([1, 1]);
                    let (top, left) = (tops[row], side(column));
                    let tall = tops[(row + tall).min(height)] - top;
                    let wide = side(column + wide) - left;
                    if tall > 1 || wide > 1 {
                        self.spans.push([top, left, tall, wide]);
                    }
                    self.rows[top]
                        .cells
                        .push((left, left + 1, text.clone(), cell));
                }
            }
        }
    }
}

/// Where the rows in a split cell begin among the `has` rows beside it, and where the last ends:
/// in equal shares, or one by one, where the last goes down to the end of the cell.
fn shares(top: usize, has: usize, rows: usize) -> Vec<usize> {
    let share = if rows > 0 && has.is_multiple_of(rows) {
        has / rows
    } else {
        1
    };
    let mut tops: Vec<usize> = (0..rows).map(|row| top + row * share).collect();
    tops.push(top + has);
    tops
}

impl<'a> Layout<'a> {
    /// Counts everything in the rows and columns that show, and finds the edges of the columns.
    pub(super) fn settle(&mut self, styles: &Styles<'a>, table: Element<'a>) -> Result<()> {
        self.spans = self
            .merges()
            .iter()
            .map(|m| [m.row - 1, m.column - 1, m.rowspan, m.colspan])
            .collect();
        let (rows, columns) = std::mem::take(&mut self.hidden);
        for (start, end, ..) in self.rows.iter_mut().flat_map(|row| &mut row.cells) {
            (*start, *end) = (columns.index(*start), columns.index(*end));
        }
        for (row, column, _) in &mut self.aside {
            (*row, *column) = (rows.index(*row), columns.index(*column));
        }
        if self.edges.is_none() {
            self.edges = edges(styles, table, self.size.1)?;
        }
        Ok(())
    }

    /// Makes one grid of a table and of those in its split cells. Each row element of all these
    /// tables is one row. What gets too large for one grid stays a table in its cell.
    pub(super) fn join(
        &mut self,
        styles: &Styles<'a>,
        table: Element<'a>,
        mut parts: Vec<Part<'a>>,
        limits: Limits,
    ) -> Result<()> {
        let (height, width) = self.size;
        for part in &mut parts {
            let (rows, columns) = &self.hidden;
            let (row, column) = (rows.index(part.row), columns.index(part.column));
            let (bottom, right) = (
                rows.index(part.row.saturating_add(part.tall)),
                columns.index(part.column + part.wide),
            );
            (part.tall, part.wide) = (bottom.min(height) - row, right.min(width) - column);
            (part.row, part.column) = (row, column);
            part.grid.settle(styles, part.table)?;
        }
        self.settle(styles, table)?;
        let tops = self.tops(&parts);
        let known = self.edges.clone();
        let outer = known
            .clone()
            .unwrap_or_else(|| (0..=width).map(|column| column as f64).collect());
        let mut edges = outer.clone();
        let inner: Option<Vec<_>> = parts
            .iter()
            .map(|part| inside(part, &outer, known.is_some(), &mut edges))
            .collect();
        let size = (tops[height], edges.len() - 1);
        let repeated: usize = std::iter::once(&*self)
            .chain(parts.iter().map(|part| &part.grid))
            .flat_map(|grid| grid.rows.iter().flat_map(|row| &row.cells))
            .map(|(start, end, text, _)| (end - start).saturating_mul(text.len()))
            .fold(0, usize::saturating_add);
        let fits = size.0.saturating_mul(size.1) <= limits.max_cells
            && repeated <= limits.max_output_bytes;
        let Some(inner) = inner.filter(|_| fits) else {
            self.keep(styles, parts);
            return Ok(());
        };
        let place = |edge: &f64| edges.partition_point(|other| other < edge);
        let mut copies = Copies {
            rows: (0..size.0)
                .map(|_| Row {
                    repeat: 1,
                    cells: vec![],
                })
                .collect(),
            spans: vec![],
        };
        let sides: Vec<usize> = outer.iter().map(place).collect();
        let side = |column: usize| sides[column.min(width)];
        copies.add(std::mem::take(&mut self.rows), &self.spans, &tops, side);
        for (row, column, _) in &mut self.aside {
            (*row, *column) = (tops[(*row).min(height)], side(*column));
        }
        for (part, (known, fitted)) in parts.into_iter().zip(inner) {
            let top = tops[part.row];
            let has = tops[part.row + part.tall] - top;
            let tops = shares(top, has, part.grid.size.0);
            let sides: Vec<usize> = fitted.iter().map(place).collect();
            // Every cell begins and ends at one of them.
            let side = |column: usize| {
                let at = known.partition_point(|&other| other < column);
                sides[at.min(sides.len() - 1)]
            };
            let grid = part.grid;
            copies.add(grid.rows, &grid.spans, &tops, side);
            self.aside
                .extend(grid.aside.into_iter().map(|(row, column, node)| {
                    let row = tops[row.min(tops.len() - 1)];
                    (row, side(column), node)
                }));
            self.concealed.0 += grid.concealed.0;
            self.concealed.1 += grid.concealed.1;
        }
        for row in &mut copies.rows {
            row.cells.sort_by_key(|cell| cell.0);
        }
        self.aside.sort_by_key(|&(row, column, _)| (row, column));
        (self.rows, self.spans) = (copies.rows, copies.spans);
        self.headers = tops[self.headers.min(height)];
        self.size = size;
        self.edges = Some(edges);
        Ok(())
    }

    /// Where each row begins once it has room for the rows in its split cells, and where the last
    /// ends. What does not fit beside the rows of a cell merged down makes its last one longer.
    fn tops(&self, parts: &[Part<'a>]) -> Vec<usize> {
        let mut tall = vec![1; self.size.0];
        for part in parts.iter().filter(|part| part.tall == 1) {
            tall[part.row] = tall[part.row].max(part.grid.size.0);
        }
        for part in parts.iter().filter(|part| part.tall > 1) {
            let rows = part.row..part.row + part.tall;
            let has: usize = tall[rows.clone()].iter().sum();
            tall[rows.end - 1] += part.grid.size.0.saturating_sub(has);
        }
        let mut tops = vec![0];
        for rows in tall {
            tops.push(tops[tops.len() - 1] + rows);
        }
        tops
    }

    /// Leaves the split cells as they are: each holds a table, which is read after this one.
    fn keep(&mut self, styles: &Styles<'a>, parts: Vec<Part<'a>>) {
        for part in parts {
            let [texts, pictures] = part.counted;
            styles.concealed.set(styles.concealed.get() - texts);
            styles.unseen.set(styles.unseen.get() - pictures);
            self.spans
                .push([part.row, part.column, part.tall, part.wide]);
            self.aside.push((part.row, part.column, part.table));
        }
        self.aside.sort_by_key(|&(row, column, _)| (row, column));
    }
}

/// The columns at which the cells in a split cell begin and end, and their edges in the table
/// around it, where new ones are added. `known` says whether that table has widths.
fn inside(
    part: &Part<'_>,
    outer: &[f64],
    known: bool,
    edges: &mut Vec<f64>,
) -> Option<(Vec<usize>, Vec<f64>)> {
    let (start, end) = (outer[part.column], outer[part.column + part.wide]);
    let columns = part.grid.size.1;
    let own = part.grid.edges.as_deref();
    // Without widths the same number of columns are the same columns.
    let same = columns == part.wide && (own.is_none() || !known);
    let share = |side: usize| match own {
        Some(own) => own[side] / own[columns],
        None => side as f64 / columns as f64,
    };
    let mut sides = sides(&part.grid);
    sides.retain(|&side| side > 0 && side < columns);
    let near = if same {
        0.
    } else {
        outer[outer.len() - 1] * NEAR
    };
    let places = sides.iter().map(|&side| match same {
        true => outer[part.column + side],
        false => start + share(side) * (end - start),
    });
    let mut fitted = fit(places, start, end, near, edges)?;
    sides.insert(0, 0);
    fitted.insert(0, start);
    sides.push(columns);
    fitted.push(end);
    Some((sides, fitted))
}
