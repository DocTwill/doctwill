//! Small lists that stand as tables in cells of other tables.
//!
//! An order writes an article so, with its picture and its size, and a form the answers to a question with
//! their boxes. Each line of such a table says by itself what it is. Behind the end of the table around it
//! nobody could tell which row it belongs to, so its lines go into the cell. Word files have the same rule
//! in [`crate::office::frames`], where the cells are not yet texts.
use crate::office::frames::{is_amount, is_mark};
use doctwill_core::{Merge, marks};
use doctwill_renderers::{Header, Looks};
use std::{borrow::Cow, collections::HashSet};

/// A list with more rows or more bytes of text fills half of a passage. As a table its rows stay whole
/// there, and each passage says where it stands.
pub(crate) const LONG: usize = 2_000;
/// No small list has more columns.
const WIDE: usize = 100;

/// A table in a cell. Its reader says what it is where it has a caption or tables of its own.
pub(crate) struct Inner<'a> {
    /// The cells with text in each row, with their columns, from left to right
    pub(crate) rows: &'a [Vec<(usize, String)>],
    pub(crate) columns: usize,
    pub(crate) spans: &'a [Merge],
    /// So many rows at the top the file itself calls a header.
    pub(crate) headers: usize,
}

impl Inner<'_> {
    /// The lines of a small list, with a tab between the cells of each: an entry behind its mark, a name
    /// with its value where no row names the columns, or the only row with several cells. None for a table
    /// whose values need their columns.
    pub(crate) fn lines(&self, looks: Looks) -> Option<String> {
        let texts = self.rows.iter().flatten().map(|cell| &cell.1);
        let size: usize = texts.map(|text| marks::words(text).len()).sum();
        let declared = self.headers > 0 && self.headers < self.rows.len();
        if self.columns > WIDE || size > LONG || declared {
            return None;
        }
        let entries = || self.entries() && !self.labelled();
        if (self.places() || self.goes_on() || self.named(looks)) && !entries() {
            return None;
        }
        let mut lines = Vec::new();
        for row in self.rows.iter().filter(|row| !row.is_empty()) {
            let texts: Vec<_> = row.iter().map(|(_, text)| text.as_str()).collect();
            // Behind a text of several lines a tab would tie the next one to the last of them.
            let broken = row[..row.len() - 1].iter().any(is_broken);
            lines.push(texts.join(if broken { "\n" } else { "\t" }));
        }
        Some(lines.join("\n"))
    }

    /// Whether the places of the values say what they are: rows of several values below headings,
    /// or a label beside several rows. A name and its value in each row need no table.
    pub(crate) fn places(&self) -> bool {
        let (mut rows, mut columns) = (0, HashSet::new());
        for row in self.rows {
            let filled = row.iter().filter(|(_, text)| !text.trim().is_empty());
            let filled: Vec<usize> = filled.map(|(column, _)| *column).collect();
            if filled.len() > 1 {
                rows += 1;
                columns.extend(filled);
            }
        }
        rows > 1 && columns.len() > 2 || rows > 0 && self.labelled()
    }

    /// Whether a text stands beside several rows.
    fn labelled(&self) -> bool {
        self.spans.iter().any(|merge| {
            let row = self.rows.get(merge.row - 1).filter(|_| merge.rowspan > 1);
            row.is_some_and(|row| {
                let cell = row.binary_search_by_key(&merge.column, |cell| cell.0 + 1);
                cell.is_ok_and(|at| !row[at].1.is_empty())
            })
        })
    }

    /// Whether the name of a value stands in a line above: one of several names has a value of more than one
    /// line, or a value stands alone below another, as `Bo` where `Crew | Anna` stands above. Beside the
    /// mark of an entry the text goes on.
    fn goes_on(&self) -> bool {
        let pairs = || self.rows.iter().filter(|row| row.len() > 1);
        if pairs().nth(1).is_some() && pairs().flatten().any(is_broken) {
            return true;
        }
        let mut name = None;
        self.rows.iter().any(|row| match &row[..] {
            [] => false,
            [value] => name.is_some_and(|name| name < value.0),
            [first, ..] => {
                name = (!is_marked(first)).then_some(first.0);
                false
            }
        })
    }

    /// Whether each row is an entry behind its mark, `a.` or a box to tick, and none has several amounts.
    fn entries(&self) -> bool {
        self.rows.iter().all(|row| match &row[..] {
            [first, rest @ ..] => {
                let amounts = rest.iter().filter(|cell| is_amount(&plain(cell)));
                is_marked(first) && amounts.count() < 2
            }
            [] => true,
        })
    }

    /// Whether the first of several rows names what stands below it.
    pub(crate) fn named(&self, looks: Looks) -> bool {
        if self.rows.iter().filter(|row| row.len() > 1).count() < 2 {
            return false;
        }
        let mut header = Header::default();
        for row in self.rows.iter().take(Header::ROWS) {
            let mut fields = vec![Cow::Borrowed(""); self.columns];
            for (column, text) in row {
                fields[*column] = marks::words(text);
            }
            header.row(fields.iter().map(|text| &**text));
        }
        !header
            .read(self.spans, self.headers, Some(looks))
            .1
            .is_empty()
    }
}

fn is_marked(cell: &(usize, String)) -> bool {
    let text = plain(cell);
    text == "[ ]" || is_mark(&text)
}

fn is_broken(cell: &(usize, String)) -> bool {
    cell.1.contains('\n')
}

fn plain(cell: &(usize, String)) -> String {
    marks::words(&cell.1).trim_matches('*').to_owned()
}
