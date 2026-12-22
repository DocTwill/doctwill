//! Merged areas that begin in a hidden row or column.
//!
//! The file keeps the text of a merged area in its first cell, and a sheet shows it as long as a
//! part of the area shows. So an area whose first cell is hidden begins here where it begins to
//! show, and its text stands there. What is hidden as a whole stays where it is, and stays hidden;
//! an area without a text has nothing to show and stays where it is too.
use super::bands::{Hiding, MAX_ROWS};
use calamine::Dimensions;
use doctwill_core::{Result, invalid};
use std::{
    collections::{BTreeMap, HashMap},
    ops::RangeInclusive,
};

type Position = (u32, u32);

/// Where the first cells of such areas stand now.
pub(super) type Moved = HashMap<Position, Position>;

/// Steps over the hidden rows and columns of one sheet, for all of its merged areas together.
const STEPS: usize = 4 * MAX_ROWS as usize;

/// Lets each of these areas, which share no cells, begin at its first cell that shows.
pub(super) fn uncover(spans: &mut [Dimensions], hidden: &impl Hiding) -> Moved {
    let mut steps = STEPS;
    let mut first = |mut lines: RangeInclusive<u32>, hides: &dyn Fn(u32) -> bool| {
        let found = lines.find(|&line| {
            steps = steps.saturating_sub(1);
            steps == 0 || !hides(line)
        });
        found.filter(|_| steps > 0)
    };
    let mut moved = Moved::new();
    for span in spans {
        let ((row, column), (last, right)) = (span.start, span.end);
        if !hidden.row(row) && !hidden.column(column) {
            continue;
        }
        let row = first(row..=last, &|row| hidden.row(row));
        let column = first(column..=right, &|column| hidden.column(column));
        if let (Some(row), Some(column)) = (row, column) {
            moved.insert(span.start, (row, column));
            span.start = (row, column);
        }
    }
    moved
}

/// Lets these of the areas, by their place and their first cell, begin where the file says.
pub(super) fn put_back(spans: &mut [Dimensions], bare: &HashMap<Position, Position>) {
    for span in spans {
        span.start = bare.get(&span.start).copied().unwrap_or(span.start);
    }
}

/// The most cells of a sheet that are kept to put them in order.
const SORTED: usize = 1 << 20;

/// Reads the cells of a sheet in their order, with the first cells of such areas at their places.
pub(super) struct Order<'m, C> {
    moved: &'m Moved,
    /// The first cell of the area that begins to show here.
    places: HashMap<Position, Position>,
    /// The same for the areas whose first cell did not come.
    pub bare: HashMap<Position, Position>,
    /// First cells that wait for their place, and the next cell of the file.
    waiting: BTreeMap<Position, C>,
    next: Option<(Position, C)>,
    over: bool,
    /// Cells of the file at these places, where the area lies over them, each with the address of
    /// the first cell.
    pub below: Vec<(Position, C)>,
    /// All cells of a sheet that the file does not state in their order, once they are sorted.
    sorted: Option<std::vec::IntoIter<(Position, C)>>,
    disordered: bool,
    /// How many of them the file states again further on, where they count.
    pub again: usize,
}

impl<'m, C> Order<'m, C> {
    pub fn new(moved: &'m Moved, disordered: bool) -> Self {
        let places = moved.iter().map(|(&first, &place)| (place, first));
        let places: HashMap<_, _> = places.collect();
        Self {
            moved,
            bare: places.clone(),
            places,
            waiting: BTreeMap::new(),
            next: None,
            over: false,
            below: Vec::new(),
            sorted: None,
            disordered,
            again: 0,
        }
    }

    /// Reads all cells and puts them in order. Of the cells at one place the last one stays.
    fn sort(
        &mut self,
        mut read: impl FnMut() -> Result<Option<(Position, C)>>,
    ) -> Result<std::vec::IntoIter<(Position, C)>> {
        let mut cells = Vec::new();
        while let Some(cell) = read()? {
            if cells.len() == SORTED {
                return Err(invalid("duplicate or disordered worksheet cells"));
            }
            cells.push(cell);
        }
        self.again = cells.len();
        cells.reverse();
        cells.sort_by_key(|&(at, _)| at);
        cells.dedup_by_key(|&mut (at, _)| at);
        self.again -= cells.len();
        Ok(cells.into_iter())
    }

    pub fn next(
        &mut self,
        read: impl FnMut() -> Result<Option<(Position, C)>>,
    ) -> Result<Option<(Position, C)>> {
        if !self.disordered {
            return self.step(read);
        }
        let mut cells = match self.sorted.take() {
            Some(cells) => cells,
            None => self.sort(read)?,
        };
        let next = self.step(|| Ok(cells.next()));
        self.sorted = Some(cells);
        next
    }

    fn step(
        &mut self,
        mut read: impl FnMut() -> Result<Option<(Position, C)>>,
    ) -> Result<Option<(Position, C)>> {
        if self.moved.is_empty() {
            return read();
        }
        loop {
            if self.next.is_none() && !self.over {
                self.next = read()?;
                self.over = self.next.is_none();
            }
            if let Some(first) = self.waiting.first_entry()
                && (self.next.as_ref()).is_none_or(|(at, _)| first.key() <= at)
            {
                return Ok(Some(first.remove_entry()));
            }
            let Some((at, cell)) = self.next.take() else {
                return Ok(None);
            };
            if let Some(&place) = self.moved.get(&at) {
                self.bare.remove(&place);
                self.waiting.insert(place, cell);
            } else if let Some(&first) = self.places.get(&at) {
                self.below.push((first, cell));
            } else {
                return Ok(Some((at, cell)));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    /// Which rows and columns are hidden, and how often that was asked.
    struct Lines(fn(u32) -> bool, fn(u32) -> bool, Cell<usize>);

    impl Hiding for Lines {
        fn row(&self, row: u32) -> bool {
            self.2.set(self.2.get() + 1);
            self.0(row)
        }
        fn column(&self, column: u32) -> bool {
            self.1(column)
        }
    }

    fn span(start: Position, end: Position) -> Dimensions {
        Dimensions { start, end }
    }

    #[test]
    fn an_area_begins_at_its_first_cell_that_shows() {
        let hidden = Lines(
            |row| matches!(row, 2 | 3 | 7),
            |column| column == 1,
            Cell::default(),
        );
        let begins = |start, end| {
            let mut spans = [span(start, end)];
            let moved = uncover(&mut spans, &hidden);
            assert_eq!(moved.get(&start).copied().unwrap_or(start), spans[0].start);
            assert_eq!(
                (moved.len(), spans[0].end),
                ((spans[0].start != start) as usize, end)
            );
            spans[0].start
        };
        assert_eq!(begins((0, 1), (0, 4)), (0, 2));
        assert_eq!(begins((2, 0), (5, 0)), (4, 0));
        assert_eq!(begins((3, 1), (4, 2)), (4, 2));
        // It shows from its first cell on, or not at all.
        assert_eq!(begins((0, 0), (3, 4)), (0, 0));
        assert_eq!(begins((2, 0), (3, 5)), (2, 0));
        assert_eq!(begins((4, 1), (6, 1)), (4, 1));
        // Not a range
        assert_eq!(begins((7, 1), (6, 0)), (7, 1));
    }

    fn cells_moved(found: &[(Position, Position)]) -> usize {
        found.iter().filter(|(place, cell)| place != cell).count()
    }

    #[test]
    fn an_area_without_a_text_begins_where_the_file_says() {
        let hidden = Lines(|_| false, |column| column == 1, Cell::default());
        let mut spans = [span((0, 1), (0, 3)), span((1, 1), (1, 3))];
        let moved = uncover(&mut spans, &hidden);
        let mut order = Order::new(&moved, false);
        let mut cells = [((1, 1), "text")].into_iter();
        assert!(order.next(|| Ok(cells.next())).unwrap() == Some(((1, 2), "text")));
        put_back(&mut spans, &order.bare);
        assert_eq!(spans.map(|span| span.start), [(0, 1), (1, 2)]);
    }

    #[test]
    fn the_cells_come_in_their_order() {
        let read = |moved: &[(Position, Position)], cells: &[Position]| {
            let moved = moved.iter().copied().collect();
            let (mut order, mut cells) = (Order::new(&moved, false), cells.iter());
            let mut read = || Ok(cells.next().map(|&cell| (cell, cell)));
            let found = std::iter::from_fn(|| order.next(&mut read).unwrap()).collect::<Vec<_>>();
            assert!(found.is_sorted_by_key(|(place, _)| *place));
            // The end stays the end.
            assert!(order.next(&mut read).unwrap().is_none());
            assert_eq!(order.bare.len() + cells_moved(&found), moved.len());
            (found, order.below)
        };
        let still = |at| (at, at);
        let cells = [(0, 0), (0, 1), (0, 3), (2, 1), (3, 1), (3, 2)];
        assert_eq!(read(&[], &cells), (cells.map(still).to_vec(), vec![]));
        // To the right, in a row without a cell there, and down to a place that holds something
        let moved = [((0, 1), (0, 2)), ((2, 1), (3, 1))];
        let found = [
            still((0, 0)),
            ((0, 2), (0, 1)),
            still((0, 3)),
            ((3, 1), (2, 1)),
            still((3, 2)),
        ];
        assert_eq!(
            read(&moved, &cells),
            (found.to_vec(), vec![((2, 1), (3, 1))])
        );
        // Behind the last cell, and where the first cell of the area is not in the file
        let moved = [((3, 2), (9, 2)), ((0, 2), (0, 3))];
        let (found, below) = read(&moved, &cells);
        assert_eq!((found.len(), found[4]), (5, ((9, 2), (3, 2))));
        assert_eq!(below, [((0, 2), (0, 3))]);
    }

    #[test]
    fn hidden_rows_below_many_areas_are_counted_once() {
        let hidden = Lines(|row| row < 1_000_000, |_| false, Cell::default());
        let last = MAX_ROWS - 1;
        let mut spans: Vec<_> = (0..1000).map(|i| span((i, i), (last, i))).collect();
        assert!(uncover(&mut spans, &hidden).len() < 5);
        assert!(hidden.2.get() < STEPS + 2 * spans.len());
    }
}
