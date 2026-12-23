//! The passages of a large table, made by several threads.
//!
//! Where a passage begins is known when the one before it is full. So the thread of the caller goes
//! through the rows in their order. The others do what takes time before and after that: they write
//! the rows, and make a passage of those that stand together.
use super::{Frame, Merged, Row, Top, Under};
use crate::{
    threads::{Crew, Ticket},
    workbook::packet::{Apart, Maker},
};
use std::{collections::VecDeque, sync::Arc, vec};

/// So many cells of a table take a few milliseconds.
const MUCH: usize = 1 << 13;
/// The cells of the rows that one thread writes at a time.
const CELLS: usize = 1 << 11;
/// How many of these pieces are on their way, and how many passages.
const PIECES: usize = 6;
const PASSAGES: usize = 12;

/// A table in the groups of columns that a passage can hold, with the lines for each of them.
pub(super) struct Parts<'a> {
    pub frame: Frame<'a>,
    pub under: Vec<Under>,
    pub groups: Vec<Vec<usize>>,
    pub lines: Vec<Vec<usize>>,
}

/// Rows for one passage, or for more where that turns out too long.
pub(super) struct Full<'a> {
    pub group: usize,
    pub names: Arc<str>,
    pub above: String,
    pub rows: Vec<Row<'a>>,
    pub used: (usize, usize),
}

impl<'a> Parts<'a> {
    fn emit(&self, maker: &mut Maker<'_>, full: &Full<'a>, top: Top) {
        let (group, names, above) = (&self.groups[full.group], &full.names, &full.above);
        let (frame, rows) = (&self.frame, &full.rows);
        frame.emit(
            maker,
            group,
            names,
            above,
            &self.under,
            rows,
            top,
            full.used,
        );
    }
}

/// The rows of one group of columns in their order, each with what it takes in the evidence.
pub(super) struct Rows<'a> {
    group: usize,
    /// As the first line finds them that nobody has begun.
    merged: Merged<'a>,
    next: usize,
    given: VecDeque<Ticket<Vec<(Row<'a>, usize)>>>,
    ready: vec::IntoIter<(Row<'a>, usize)>,
}

/// What the threads do for one table.
pub(super) struct Beside<'r, 'a, 'm> {
    pub parts: Arc<Parts<'a>>,
    /// Nobody helps with a small one.
    crew: Option<&'r Crew<'r, 'a, Maker<'m>>>,
    given: VecDeque<Ticket<(Full<'a>, Apart)>>,
}

impl<'r, 'a, 'm> Beside<'r, 'a, 'm> {
    pub fn new(parts: Parts<'a>, crew: &'r Crew<'r, 'a, Maker<'m>>) -> Self {
        let cells = parts.frame.table.lines.iter().map(|line| line.cells.len());
        let much = crew.helps() && cells.sum::<usize>() >= MUCH;
        Self {
            parts: Arc::new(parts),
            crew: much.then_some(crew),
            given: VecDeque::new(),
        }
    }

    pub fn rows(&self, group: usize) -> Rows<'a> {
        Rows {
            group,
            merged: Merged::new(self.parts.frame.table, &self.parts.frame.spread),
            next: 0,
            given: VecDeque::new(),
            ready: Vec::new().into_iter(),
        }
    }

    /// The next row, if there is one.
    pub fn row(&self, maker: &mut Maker<'m>, rows: &mut Rows<'a>) -> Option<(Row<'a>, usize)> {
        let Parts { frame, .. } = &*self.parts;
        let (group, lines) = (
            &self.parts.groups[rows.group],
            &self.parts.lines[rows.group],
        );
        let Some(crew) = self.crew else {
            let at = rows.next;
            rows.next += 1;
            return (at < lines.len())
                .then(|| frame.row(maker, group, lines, at, &mut rows.merged));
        };
        loop {
            if let Some(row) = rows.ready.next() {
                return Some(row);
            }
            while rows.given.len() < PIECES && rows.next < lines.len() {
                let piece = self.piece(crew, rows);
                rows.given.push_back(piece);
            }
            let piece = rows.given.pop_front()?;
            rows.ready = crew.take(maker, piece).into_iter();
        }
    }

    /// Leaves the next lines to others.
    fn piece(
        &self,
        crew: &Crew<'_, 'a, Maker<'m>>,
        rows: &mut Rows<'a>,
    ) -> Ticket<Vec<(Row<'a>, usize)>> {
        let (parts, n) = (self.parts.clone(), rows.group);
        let table = parts.frame.table;
        let (mut merged, first, mut cells) = (rows.merged.clone(), rows.next, 0);
        while cells < CELLS
            && let Some(&at) = parts.lines[n].get(rows.next)
        {
            let line = &table.lines[at];
            // Those that begin here can reach into the next piece.
            rows.merged.reach(table, &parts.frame.spread, line.row);
            cells += line.cells.len().min(parts.groups[n].len());
            rows.next += 1;
        }
        let piece = first..rows.next;
        crew.give(move |maker: &mut Maker<'m>| {
            let (group, lines) = (&parts.groups[n], &parts.lines[n]);
            let row = |at| parts.frame.row(maker, group, lines, at, &mut merged);
            piece.map(row).collect()
        })
    }

    /// Makes a passage of rows that are full.
    pub fn passage(&mut self, maker: &mut Maker<'m>, full: Full<'a>, top: Top) {
        // Long titles and names have passages of their own, once for each sheet. So the first one of
        // a group of columns waits for those before it.
        let Some(crew) = self.crew.filter(|_| !top.header) else {
            self.settle(maker, 0);
            return self.parts.emit(maker, &full, top);
        };
        self.settle(maker, PASSAGES - 1);
        let (parts, ids) = (self.parts.clone(), maker.after(self.given.len()));
        self.given
            .push_back(crew.give(move |maker: &mut Maker<'m>| {
                let made = maker.apart(ids, |maker| parts.emit(maker, &full, top));
                (full, made)
            }));
    }

    /// Adds the passages to those before them, until no more than this are on their way.
    pub fn settle(&mut self, maker: &mut Maker<'m>, most: usize) {
        while self.given.len() > most
            && let Some(crew) = self.crew
            && let Some(passage) = self.given.pop_front()
        {
            let (full, made) = crew.take(maker, passage);
            if !maker.adopt(made) {
                self.parts.emit(maker, &full, Top::default());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{Services, usual_cells::tests::package};
    use doctwill_core::Options;
    use std::{
        collections::HashSet,
        path::Path,
        sync::Mutex,
        thread,
        time::{Duration, Instant},
    };

    /// A sheet with names, labels that reach down, headings, formulas, texts that the evidence takes
    /// twice, and some rows that are too long for a passage.
    fn sheet(rows: usize, columns: usize) -> String {
        let mut data = String::new();
        let mut merged = String::new();
        let text = |place: String, text: String| {
            format!(r#"<c r="{place}" t="inlineStr"><is><t>{text}</t></is></c>"#)
        };
        let letters = |column: u32| crate::workbook::packet::letters(column);
        for row in 1..=rows {
            data += &format!(r#"<row r="{row}">"#);
            for column in 0..columns {
                let place = format!("{}{row}", letters(column as u32));
                data += &match (row, column % 6) {
                    (1, _) => text(place, format!("Name {column}")),
                    (_, 1..) if row % 70 == 0 => continue,
                    (_, 0) if row % 70 == 0 => text(place, format!("Part {}", row / 70)),
                    (_, 0) if column == 0 && row % 3 != 2 => continue,
                    (_, 0) => text(place, format!("Pump {}", row * 7 % 90)),
                    (_, 1) => text(place, r#"&quot;\&quot; "#.repeat(row * 5 % 13)),
                    (_, 2) if row % 211 == 17 => text(place, "a long remark. ".repeat(row)),
                    (_, 2) => text(place, format!("in stock since {}", row % 37)),
                    (_, 3) if row % 4 == 0 => continue,
                    (_, 3) => format!(
                        r#"<c r="{place}"><f>{}{row}*2</f><v>{row}.5</v></c>"#,
                        letters(column as u32 + 1)
                    ),
                    _ => format!(r#"<c r="{place}"><v>{}</v></c>"#, row * column),
                };
            }
            data += "</row>";
            if row % 3 == 2 && !(row..row + 3).any(|row| row % 70 == 0) {
                merged += &format!(r#"<mergeCell ref="A{row}:A{}"/>"#, row + 2);
            }
        }
        format!(
            "<worksheet><sheetData>{data}</sheetData><mergeCells>{merged}</mergeCells></worksheet>"
        )
    }

    #[test]
    fn several_threads_make_the_passages_that_one_makes() {
        let services = Services::default();
        let count = |text: &str| text.len().div_ceil(4);
        for (rows, columns, size) in [(2500, 6, 256), (2500, 6, 4096), (300, 60, 512)] {
            let bytes = package(&sheet(rows, columns), "<sst/>", "<styleSheet/>");
            let (path, options) = (Path::new("pumps.xlsx"), Options::default());
            let one = services.workbook(path, bytes.clone(), options, size, &count);
            let one = format!("{:?}", one.unwrap().packets);
            assert!(
                one.contains("a long remark") && one.contains("merged") && one.contains("Part 3")
            );
            // Other tests, and other work of the machine, may keep all threads for a while.
            let begin = Instant::now();
            loop {
                let threads = Mutex::new(HashSet::new());
                let counter = || -> Box<dyn Fn(&str) -> usize> {
                    threads.lock().unwrap().insert(thread::current().id());
                    Box::new(count)
                };
                let all = services.passages(path, bytes.clone(), options, size, &counter);
                assert!(one == format!("{:?}", all.unwrap().packets));
                if threads.into_inner().unwrap().len() > 1 {
                    break;
                }
                assert!(begin.elapsed() < Duration::from_secs(60), "nobody helps");
                thread::sleep(Duration::from_millis(2));
            }
        }
    }
}
