//! The sheet that Microsoft Graph keeps with a chart (MS-OGRAPH 2.4). Its first row and its first
//! column name the categories and the series. What somebody has taken out of the chart stays on the
//! sheet, greyed out, and is not told.
use super::{Cell, EOF, Globals, Value, float, record, settle, word};

/// The rows or columns that take part: each time the first one, and the first one behind them.
type Runs = Vec<[u16; 2]>;

#[derive(Default)]
pub(super) struct Datasheet {
    pub cells: Vec<Cell>,
    rows: Runs,
    columns: Runs,
    /// Whether each series stands in a row.
    along: bool,
}

fn runs(data: &[u8]) -> Runs {
    let pairs = data.as_chunks::<4>().0.iter();
    pairs
        .map(|&[a, b, c, d]| [u16::from_le_bytes([a, b]), u16::from_le_bytes([c, d])])
        .collect()
}

fn within(runs: &Runs, line: u16) -> bool {
    runs.iter()
        .any(|&[first, end]| (first..end).contains(&line))
}

impl Datasheet {
    /// The sheet stands in front of the other records of the chart, which begin at `at`.
    pub fn read(stream: &[u8], mut at: usize, globals: &Globals) -> Self {
        let mut sheet = Self::default();
        while let Some((tag, data)) = record(stream, &mut at) {
            match tag {
                // CHART, the first one behind the sheet
                0x1002 | EOF => break,
                0x0003 | 0x0004 | 0x0204 => {
                    let value = data.get(7..).and_then(|rest| match tag {
                        0x0003 => float(rest),
                        _ => globals
                            .brief(Some(rest))
                            .map(|text| Value::Text(text.into())),
                    });
                    if let (Some(row), Some(column), Some(look), Some(value)) =
                        (word(data, 0), word(data, 2), word(data, 5), value)
                    {
                        sheet.cells.push(Cell {
                            row,
                            column,
                            look,
                            formula: 0,
                            value,
                        });
                    }
                }
                0x1053 => sheet.rows = runs(data),
                0x1054 => sheet.columns = runs(data),
                0x1055 => sheet.along = data.first() == Some(&1),
                _ => {}
            }
        }
        settle(&mut sheet.cells);
        sheet
    }

    /// Whether the chart shows a series that stands in this row or column.
    pub fn shows(&self, line: u16) -> bool {
        line > 0 && within(self.lines().0, line)
    }

    /// The rows or columns of the series, and those of their points.
    fn lines(&self) -> (&Runs, &Runs) {
        match self.along {
            true => (&self.rows, &self.columns),
            false => (&self.columns, &self.rows),
        }
    }

    fn area(&self, line: u16, first: u16, last: u16) -> [u16; 4] {
        match self.along {
            true => [line, line, first, last],
            false => [first, last, line, line],
        }
    }

    /// The cell that names what stands in a row or column.
    pub fn name(&self, line: u16) -> Option<[u16; 4]> {
        within(self.lines().1, 0).then(|| self.area(line, 0, 0))
    }

    /// The cells of a row or column behind that one.
    pub fn points(&self, line: u16) -> Vec<[u16; 4]> {
        let (lines, points) = self.lines();
        if !within(lines, line) {
            return Vec::new();
        }
        let points = points.iter().map(|&[first, end]| (first.max(1), end));
        points
            .filter(|&(first, end)| first < end)
            .map(|(first, end)| self.area(line, first, end - 1))
            .collect()
    }
}
