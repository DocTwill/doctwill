//! The lines between the columns of a table where they go on through a row without a value.
//!
//! An empty row parts two tables. Where the lines at the sides of its cells go on, a person sees one
//! grid with a row that nobody has filled in. The reader of a sheet asks for its values, and only
//! the scan before it sees the cells that have none. The scan notes their styles here, and the
//! reader says later what these look like.
use crate::bands::FAR;
use std::{
    collections::HashMap,
    ops::Range,
    sync::{Arc, OnceLock},
};

/// How many stretches of cells are noted, for a sheet and for one row. No table of a person needs
/// more. Rows behind that are as empty as those without a style.
const MOST: usize = 1 << 17;
const WIDE: usize = 256;

/// Cells side by side in the same style: the first column, the last one and the number of the style.
type Stretch = (u32, u32, u32);

/// Whether cells in each style of a workbook have a line at the left and at the right.
pub(crate) type Sides = Arc<[(bool, bool)]>;

/// The empty rows of a sheet that stand between filled ones, a few at a time.
#[derive(Default)]
pub(crate) struct Frames {
    rows: HashMap<u32, Vec<Stretch>>,
    noted: usize,
    /// The row at hand, whether it counts as filled, and its cells up to the first value.
    row: Option<u32>,
    filled: bool,
    cells: Vec<Stretch>,
    /// The empty rows since the last filled one. Nothing if they are too many.
    waiting: Option<Vec<(u32, Vec<Stretch>)>>,
    sides: OnceLock<Sides>,
}

impl Frames {
    /// Takes in a cell. They come in the order of the file.
    pub fn cell(&mut self, (row, column): (u32, u32), style: Option<u32>, filled: bool) {
        match filled {
            true => self.filled(row),
            false => self.cells(row, column..column + 1, style),
        }
    }

    /// Takes in empty cells side by side.
    pub fn cells(&mut self, row: u32, columns: Range<u32>, style: Option<u32>) {
        self.reach(row);
        let Some(style) = style.filter(|_| !self.filled && !columns.is_empty()) else {
            return;
        };
        let (first, last) = (columns.start, columns.end - 1);
        match self.cells.last_mut() {
            Some((_, end, same)) if *end + 1 == first && *same == style => *end = last,
            _ => self.cells.push((first, last, style)),
        }
        self.filled = self.cells.len() > WIDE;
    }

    /// Says that a row holds something.
    pub fn filled(&mut self, row: u32) {
        self.reach(row);
        self.filled = true;
    }

    fn reach(&mut self, row: u32) {
        if self.row != Some(row) {
            self.end_row();
            self.row = Some(row);
        }
    }

    /// Notes the row at hand, which ends here.
    pub fn end_row(&mut self) {
        let Some(row) = self.row.take() else {
            return;
        };
        if std::mem::take(&mut self.filled) {
            self.cells.clear();
            for (row, cells) in self.waiting.replace(Vec::new()).into_iter().flatten() {
                self.noted += cells.len();
                if self.noted <= MOST {
                    self.rows.insert(row, cells);
                }
            }
        } else if !self.cells.is_empty() {
            let cells = std::mem::take(&mut self.cells);
            self.waiting.take_if(|rows| rows.len() + 1 == FAR as usize);
            if let Some(rows) = &mut self.waiting {
                rows.push((row, cells));
            }
        }
    }

    /// Learns what the styles look like. Before that no cell has a line.
    pub fn look(&self, sides: impl FnOnce() -> Sides) {
        if !self.rows.is_empty() {
            self.sides.get_or_init(sides);
        }
    }

    /// Between how many of these columns, which come in their order, an empty row has a line.
    pub fn lines(&self, row: u32, columns: &[u32]) -> usize {
        let (Some(cells), Some(sides)) = (self.rows.get(&row), self.sides.get()) else {
            return 0;
        };
        let sides = |column: u32| {
            let next = cells.partition_point(|&(_, last, _)| last < column);
            let cell = cells.get(next).filter(|&&(first, ..)| first <= column);
            let look = cell.and_then(|&(.., style)| sides.get(style as usize));
            look.copied().unwrap_or_default()
        };
        // Empty columns can stand between two of the table.
        let line = |pair: &&[u32]| {
            sides(pair[0]).1 || sides(pair[1]).0 || sides(pair[0] + 1).0 || sides(pair[1] - 1).1
        };
        columns.windows(2).filter(line).count()
    }
}
