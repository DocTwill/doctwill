//! The cells of a sheet whose file tells them in any order. A package wants them row by row.
use crate::xls_book::sheets::{Cell, Kind, Look, MAX_COLUMNS, MAX_ROWS, Sheets};
use doctwill_core::{Error, Result};
use std::{borrow::Cow, collections::HashMap};

/// A row and a column, from 0.
pub(super) type Place = (u32, u32);

/// The looks of cells, each once. The first one is the usual one.
pub(super) struct Looks {
    numbers: HashMap<Look, usize>,
    pub list: Vec<Look>,
}

impl Looks {
    pub fn new() -> Self {
        let mut looks = Self {
            numbers: HashMap::new(),
            list: Vec::new(),
        };
        looks.number(Look::default());
        looks
    }

    pub fn number(&mut self, look: Look) -> usize {
        if let Some(&number) = self.numbers.get(&look) {
            return number;
        }
        self.list.push(look.clone());
        self.numbers.insert(look, self.list.len() - 1);
        self.list.len() - 1
    }
}

/// What a cell holds by the look of its text, as if somebody had typed it.
pub(super) fn guessed(text: Cow<'_, str>) -> (Kind, Cow<'_, str>) {
    let plain = text.trim();
    let kind = match plain {
        "TRUE" => return (Kind::Bool, "1".into()),
        "FALSE" => return (Kind::Bool, "0".into()),
        _ if plain.parse::<f64>().is_ok_and(f64::is_finite) => {
            return (Kind::Number, plain.to_owned().into());
        }
        _ if plain.starts_with('#') && plain.ends_with(['!', '?', 'A']) => Kind::Error,
        _ => Kind::Text,
    };
    (kind, text)
}

/// Where a text stands among those of all cells: its start and its length.
type Span = (usize, u32);

struct Held {
    place: Place,
    kind: Kind,
    /// The number of a look that the cell names itself, 0 without one.
    own: u32,
    value: Option<Span>,
    formula: Option<Span>,
}

pub(super) struct Loose {
    texts: String,
    cells: Vec<Held>,
    /// How many cells the sheet may have.
    most: usize,
    /// How many lie outside of a sheet.
    pub outside: usize,
}

impl Loose {
    pub fn new(most: usize) -> Self {
        Self {
            texts: String::new(),
            cells: Vec::new(),
            most,
            outside: 0,
        }
    }

    fn keep(&mut self, text: Option<&str>) -> Option<Span> {
        let text = text?;
        let span = (self.texts.len(), u32::try_from(text.len()).ok()?);
        self.texts.push_str(text);
        Some(span)
    }

    /// Adds a cell that shows something. Of two at one place the later one counts.
    pub fn add(
        &mut self,
        place: Place,
        kind: Kind,
        own: u32,
        value: Option<&str>,
        formula: Option<&str>,
    ) -> Result<()> {
        if place.0 >= MAX_ROWS || place.1 >= MAX_COLUMNS {
            self.outside += 1;
            return Ok(());
        }
        if self.cells.len() >= self.most {
            return Err(Error::Limit("max_cells", self.most));
        }
        let (value, formula) = (self.keep(value), self.keep(formula));
        self.cells.push(Held {
            place,
            kind,
            own,
            value,
            formula,
        });
        Ok(())
    }

    /// Writes the rows from the first to the last one with a cell. `hidden` are the first and the
    /// last row of each area that does not show, and `look` tells how a cell looks, by its place and
    /// by the look that it names itself. It is asked in the order of the places. `gaps` is how many
    /// hidden rows without cells may still be told.
    pub fn write(
        mut self,
        book: &mut Sheets,
        hidden: &mut [(u32, u32)],
        gaps: &mut u32,
        mut look: impl FnMut(Place, u32) -> usize,
    ) -> Result<()> {
        self.cells.sort_by_key(|cell| cell.place);
        hidden.sort_unstable();
        let mut hidden = hidden.iter().copied().peekable();
        let mut unseen = |row: u32| {
            while hidden.next_if(|&(_, last)| last < row).is_some() {}
            hidden.peek().is_some_and(|&(first, _)| first <= row)
        };
        let text = |span: Option<Span>| {
            span.map(|(start, size)| &self.texts[start..start + size as usize])
        };
        let mut next = 0;
        let mut cells = self.cells.iter().peekable();
        while let Some(cell) = cells.next() {
            let later = cells.peek().is_some_and(|other| other.place == cell.place);
            if later {
                continue;
            }
            let (row, column) = cell.place;
            if row >= next {
                // Between two rows with cells a hidden one is no gap that a reader of the sheet sees.
                while next < row && *gaps > 0 {
                    *gaps -= 1;
                    if unseen(next) {
                        book.row(next, true)?;
                    }
                    next += 1;
                }
                book.row(row, unseen(row))?;
                next = row + 1;
            }
            book.cell(Cell {
                column,
                style: look(cell.place, cell.own),
                kind: cell.kind,
                formula: text(cell.formula),
                value: text(cell.value),
            })?;
        }
        Ok(())
    }
}
