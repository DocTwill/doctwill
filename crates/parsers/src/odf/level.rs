//! Rows of a table whose cells end a little apart share their columns, as in `edges`. The file
//! counts a column between any two of these edges.
use super::{Element, Layout, Styles, split::single};
use doctwill_core::Result;
use std::collections::HashSet;

impl<'a> Layout<'a> {
    pub(super) fn level(&mut self, styles: &Styles<'a>, table: Element<'a>) -> Result<()> {
        if self.whole() || !single(table) {
            return Ok(());
        }
        self.settle(styles, table)?;
        let Some(places) = self.edges.take() else {
            return Ok(());
        };
        let (height, width) = self.size;
        // The columns at which the cells of each row begin and end
        let mut sides: Vec<Vec<usize>> = vec![vec![]; height];
        for &[row, column, tall, wide] in &self.spans {
            for row in &mut sides[row.min(height)..(row + tall).min(height)] {
                row.extend([column, column + wide]);
            }
        }
        let merged: HashSet<[usize; 2]> = self.spans.iter().map(|s| [s[0], s[1]]).collect();
        for (r, (row, sides)) in self.rows.iter().zip(&mut sides).enumerate() {
            for &(start, end, ..) in &row.cells {
                if !merged.contains(&[r, start]) {
                    sides.extend(start..=end);
                }
            }
            sides.sort_unstable();
            sides.dedup();
            sides.retain(|&side| side > 0 && side <= width);
        }
        let rows = sides.iter().map(|row| row.iter().map(|&side| places[side]));
        let mut ends: Vec<f64> = rows.clone().flatten().collect();
        ends.sort_unstable_by(f64::total_cmp);
        ends.dedup();
        crate::edges::join(&mut ends, rows);
        let place = |column: usize| ends.partition_point(|&end| end <= places[column.min(width)]);
        for (r, row) in self.rows.iter_mut().enumerate() {
            for (start, end, ..) in &mut row.cells {
                // The range of a merged cell says how wide it is.
                let merged = merged.contains(&[r, *start]);
                *start = place(*start);
                *end = if merged { *start + 1 } else { place(*end) };
            }
        }
        for [_, column, _, wide] in &mut self.spans {
            let end = place(*column + *wide);
            *column = place(*column);
            *wide = end - *column;
        }
        self.spans
            .retain(|&[_, _, tall, wide]| tall > 1 || wide > 1);
        for (_, column, _) in &mut self.aside {
            *column = place(*column);
        }
        self.size.1 = ends.len();
        Ok(())
    }

    /// Whether a row has no cell merged across, so that no two edges can be one.
    fn whole(&self) -> bool {
        let (height, rows) = (self.size.0, &self.hidden.0);
        let mut change = vec![0isize; height + 1];
        for &[row, _, tall, wide] in &self.spans {
            if wide > 1 {
                change[rows.index(row).min(height)] += 1;
                change[rows.index(row.saturating_add(tall)).min(height)] -= 1;
            }
        }
        let mut open = 0;
        change[..height].iter().any(|change| {
            open += change;
            open == 0
        })
    }
}
