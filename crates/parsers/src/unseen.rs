//! Cells that keep to themselves what they hold, though their row and their column show.
//!
//! A number format can show nothing in the place of a value, as `;;;` does, or other words. Of a
//! merged area only the first cell shows, and a file can still hold values below it. A protected
//! sheet can keep the formula of a cell out of the formula bar. What no reader of the sheet sees
//! leaves through no field of a document, a packet or an index: such cells are counted, and that is
//! all.
//!
//! Many formats leave only zeros blank. That hides no cell, for it shows its next result. Its value
//! stays out as well, and its formula is told like one that returns an empty text.
use super::{
    display::{self, Style},
    merged_start::uncover,
    spreadsheet::{address, blank, merges, open, options, styles},
    visibility::{Hidden, left_out, worksheets},
};
use calamine::{DataRef, Dimensions};
use doctwill_core::{Builder, Result, invalid};
use ooxml_numfmt::FormatOptions;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    iter::Peekable,
    vec::IntoIter,
};

type Position = (u32, u32);

/// What one sheet keeps to itself. The rows have to come in ascending order.
pub(super) struct Unseen {
    /// Merged areas below the rows so far, and those that lie over this row, by their first column.
    waiting: Peekable<IntoIter<Dimensions>>,
    open: BTreeMap<u32, Dimensions>,
    /// The styles whose cells keep their formulas to themselves.
    secret: Vec<bool>,
    /// Cells without a trace, and how many of them a merged cell covers.
    pub cells: HashSet<Position>,
    pub covered: usize,
    /// Cells whose format shows nothing for the value that they have now.
    pub blank: HashSet<Position>,
    /// Cells with other words in the place of their value. Those are all that a reader learns.
    pub words: HashMap<Position, String>,
    /// Cells that show their value and not how it comes about.
    pub formulas: HashSet<Position>,
}

/// The styles whose cells keep their formulas to themselves. Only those of a protected sheet do.
pub(super) fn secret(hidden: &Hidden, styles: &[calamine::Style]) -> Vec<bool> {
    let secret = |style: &calamine::Style| {
        let protection = style.protection.as_ref();
        protection.is_some_and(|protection| protection.hidden)
    };
    match hidden.protected() {
        true => styles.iter().map(secret).collect(),
        false => Vec::new(),
    }
}

impl Unseen {
    /// Sheet protection applies to the expression even when the result displays
    /// as an empty string or a blank zero and so has no row in the output.
    pub fn protect(&mut self, position: Position, id: usize) {
        if self.secret.get(id) == Some(&true) {
            self.formulas.insert(position);
        }
    }

    pub fn new(mut merges: Vec<Dimensions>, secret: Vec<bool>) -> Self {
        merges.sort_unstable_by_key(|merge| merge.start);
        Self {
            waiting: merges.into_iter().peekable(),
            open: BTreeMap::new(),
            secret,
            cells: HashSet::new(),
            covered: 0,
            blank: HashSet::new(),
            words: HashMap::new(),
            formulas: HashSet::new(),
        }
    }

    /// Whether a merged cell lies over this one.
    fn covers(&mut self, (row, column): Position) -> bool {
        while let Some(merge) = self.waiting.next_if(|merge| merge.start.0 <= row) {
            self.open.insert(merge.start.1, merge);
        }
        while let Some((&first, merge)) = self.open.range(..=column).next_back() {
            if merge.end.0 >= row {
                return merge.end.1 >= column && merge.start != (row, column);
            }
            self.open.remove(&first);
        }
        false
    }

    /// Whether a merged cell lies over one that holds something, which nobody sees then.
    pub fn below(&mut self, position: Position) -> bool {
        let covered = self.covers(position);
        if covered {
            self.covered += 1;
            self.cells.insert(position);
        }
        covered
    }

    /// Counts something below a merged cell that begins in a hidden row or column, where the text of
    /// that cell stands. The address of its first cell counts for it.
    pub fn under(&mut self, first: Position) {
        self.covered += 1;
        self.cells.insert(first);
    }

    /// The text that the sheet shows for a cell, or nothing for one that keeps its content to
    /// itself. A formula without a stored result has no value.
    pub fn text(
        &mut self,
        position: Position,
        value: Option<&DataRef<'_>>,
        id: usize,
        style: Option<&Style>,
        options: &FormatOptions,
    ) -> Option<String> {
        if self.below(position) {
            return None;
        }
        self.protect(position, id);
        // What the result of a formula would be nobody knows. Most are numbers.
        let hides = || {
            let numbers = [1.0, -1.0, 0.0, 1e9, -1e9].map(DataRef::Float);
            let mut numbers = numbers.iter();
            numbers.all(|number| display::text(number, style, options).is_empty())
        };
        let text = match value {
            Some(value) => display::text(value, style, options),
            None if hides() => String::new(),
            None => crate::uncached::placeholder(),
        };
        if text.is_empty() {
            let number = matches!(
                value,
                Some(DataRef::Float(_) | DataRef::Int(_) | DataRef::DateTime(_))
            );
            match number && !hides() {
                true => self.blank.insert(position),
                false => self.cells.insert(position),
            };
            return None;
        }
        if value.is_some_and(|value| display::masks(value, style)) {
            self.words.insert(position, text.clone());
        }
        Some(text)
    }

    /// Whether the formula of a cell may be told.
    pub fn tells(&self, position: Position) -> bool {
        !self.cells.contains(&position) && !self.formulas.contains(&position)
    }

    pub fn is_empty(&self) -> bool {
        self.cells.is_empty() && self.formulas.is_empty()
    }

    /// Counts the cells that show nothing. Where `warn` is set, it also says that merged cells lie
    /// over some of them.
    pub fn report(&self, out: &mut Builder, sheet: &str, warn: bool) {
        left_out(out, "cells", self.cells.len() + self.blank.len());
        if warn && self.covered > 0 {
            out.warn(match self.covered {
                1 => format!("Omitted a stored value behind a worksheet merge on sheet {sheet}."),
                n => format!("Omitted {n} stored values behind worksheet merges on sheet {sheet}."),
            });
        }
    }

    /// The addresses of the cells that do not show their value, and of those that do not tell their
    /// formula, for a reader that takes the stored values from the file.
    pub fn silent(self) -> [Vec<String>; 2] {
        let mut formulas = self.formulas;
        formulas.extend(&self.cells);
        let mut cells = self.cells;
        cells.extend(self.blank);
        cells.extend(self.words.into_keys());
        [cells, formulas].map(|cells| {
            let mut cells: Vec<_> = cells.into_iter().collect();
            cells.sort_unstable();
            cells.into_iter().map(|(r, c)| address(r, c)).collect()
        })
    }
}

/// The addresses of such cells in the visible sheets, with the first cells of merged areas that begin
/// in a hidden row or column. When this fails, a reader of the stored values has to stop, for it
/// would tell what the workbook hides.
pub fn unseen(bytes: &[u8]) -> Result<BTreeMap<String, [Vec<String>; 2]>> {
    let aligned = crate::office::aligned(bytes).ok().flatten();
    let mut bytes = aligned.as_deref().unwrap_or(bytes);
    let mut index = worksheets(bytes)?;
    let named;
    if let Some(names) = index.names.take() {
        named = names.copy(zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(invalid)?)?;
        bytes = &named;
        index = worksheets(bytes)?;
    }
    let mut copy = Vec::new();
    let (mut book, _) = open(index.repaired.as_deref().unwrap_or(bytes), &mut copy)?;
    let options = options(&book);
    let mut found = BTreeMap::new();
    for (name, hidden) in &index.sheets {
        if hidden.unclear {
            return Err(invalid(format!(
                "sheet {name} hides rows or columns and does not say which"
            )));
        }
        // A format can hide the value, and this reader would take the plain one for it.
        if hidden.vague {
            return Err(invalid(format!(
                "sheet {name} has a cell whose format cannot be read"
            )));
        }
        let (merges, _) = merges(&mut book, name, hidden)?;
        let moved = uncover(&mut merges.clone(), hidden);
        let mut cells = book.worksheet_cells_reader(name).map_err(invalid)?;
        let styles = styles(cells.styles());
        let mut unseen = Unseen::new(merges, secret(hidden, cells.styles()));
        while let Some((cell, id)) = cells.next_cell_with_style_id().map_err(invalid)? {
            let (position, value) = (cell.get_position(), cell.get_value());
            let empty = blank(value);
            // Most cells below a merged one are there for their borders.
            let hides = hidden.contains(position.0, position.1) && !moved.contains_key(&position);
            if hides || empty && unseen.covers(position) {
                continue;
            }
            // An empty cell can still have a formula.
            let value = (!empty).then_some(value);
            unseen.text(position, value, id, styles.get(id), &options);
        }
        let lists = unseen.silent();
        if lists.iter().any(|list| !list.is_empty()) {
            found.insert(name.clone(), lists);
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(start: Position, end: Position) -> Dimensions {
        Dimensions { start, end }
    }

    #[test]
    fn only_the_first_cell_of_a_merged_area_shows() {
        let merges = vec![
            span((4, 0), (4, 9)),
            span((0, 2), (2, 3)),
            span((1, 5), (6, 5)),
        ];
        let mut unseen = Unseen::new(merges, Vec::new());
        let mut row = |row, columns: std::ops::Range<u32>| {
            let covered = columns.filter(|&column| unseen.covers((row, column)));
            covered.collect::<Vec<_>>()
        };
        assert_eq!(row(0, 0..7), [3]);
        assert_eq!(row(1, 0..7), [2, 3]);
        assert_eq!(row(2, 0..7), [2, 3, 5]);
        assert_eq!(row(3, 0..7), [5]);
        // An area that ended does not lie in front of one that goes on.
        assert_eq!(row(4, 0..4), [1, 2, 3]);
        assert_eq!(row(6, 0..7), [5]);
        assert_eq!(row(7, 0..7), [0u32; 0]);
    }

    #[test]
    fn many_merged_areas_take_no_quadratic_time() {
        // Areas over two rows, side by side in each second row.
        let growth = crate::effort::growth(500, |rows| {
            let rows = rows as u32;
            let merges = (0..rows)
                .flat_map(|row| (0..200).map(move |column| (row * 2, column * 2)))
                .map(|start| span(start, (start.0 + 1, start.1 + 1)))
                .collect();
            let mut unseen = Unseen::new(merges, Vec::new());
            let mut covered = 0;
            for row in 0..2 * rows {
                covered += (0..400).filter(|&c| unseen.covers((row, c))).count();
            }
            assert_eq!(covered, rows as usize * 200 * 3);
        });
        assert!(growth < 10.0, "{growth}");
    }
}
