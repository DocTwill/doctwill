//! Reads the rows that DocTwill writes for a table, in each of its styles, and those of a Markdown
//! file, never other markup.
use crate::{index, table::short};
use doctwill_core::{Merge, Source, Table, marks};
use std::{borrow::Cow, mem};

/// So many bytes of a text go down with a merged cell into the rows below its first one. Passages
/// repeat less of a long text, and a copy of all of it for each row would take the square of the
/// size of the file.
const START: usize = 2048;

/// A cell, with its text escaped as in a Markdown row. In the rows below its first one a long text is
/// only its start.
#[derive(Clone, Debug)]
pub(super) struct Cell<'a> {
    /// Columns and rows are counted from zero. The last ones that it covers:
    pub right: usize,
    pub bottom: usize,
    pub column: usize,
    pub row: usize,
    /// On one line and without the addresses of its links, as a name or a label is said.
    pub text: Cow<'a, str>,
    /// With its line breaks and the addresses of its links, as a row shows it. None where it has neither.
    pub lines: Option<Cow<'a, str>>,
    /// Whether the text is too long to be repeated, or none that reaches down is repeated in its table.
    pub long: bool,
}

impl Cell<'_> {
    pub fn filled(&self) -> bool {
        !self.text.trim().is_empty()
    }

    /// What the text says. An address stands where the file has it, and nothing that names a row or
    /// repeats a text needs it.
    pub fn words(&self) -> &str {
        &self.text
    }

    /// The same cell with another text, on one line.
    pub fn with<'t>(&self, text: impl Into<Cow<'t, str>>) -> Cell<'t> {
        Cell {
            text: text.into(),
            lines: None,
            ..*self
        }
    }

    /// The same cell where it stands again: without the addresses of its links.
    pub fn again(&self) -> Cell<'_> {
        let lines = self.lines.as_deref().map(marks::unlinked);
        Cell {
            lines: lines.filter(|lines| **lines != *self.text),
            ..self.with(self.text.as_ref())
        }
    }

    /// The same cell, which borrows its text.
    pub fn same(&self) -> Cell<'_> {
        Cell {
            lines: self.lines.as_deref().map(Cow::Borrowed),
            ..self.with(self.text.as_ref())
        }
    }

    /// What a row shows of it.
    pub fn shown(&self) -> &str {
        self.lines.as_deref().unwrap_or(&self.text)
    }

    /// Its text outside a row, line by line.
    pub fn prose(&self) -> String {
        index::plain_lines(self.shown())
    }
}

impl<'a> Cell<'a> {
    /// The cell as the next row has it.
    fn down(&self) -> Self {
        let end = self.text.floor_char_boundary(START);
        let cell = match &self.text {
            Cow::Borrowed(text) => self.with(&text[..end]),
            Cow::Owned(text) => self.with(text[..end].to_owned()),
        };
        // No row shows the whole of a long text again.
        let lines = self.lines.as_ref().filter(|_| !self.long);
        let lines = lines.map(|lines| match marks::unlinked(lines) {
            Cow::Owned(words) => words.into(),
            Cow::Borrowed(_) => lines.clone(),
        });
        let lines = lines.filter(|lines| lines.len() <= START && **lines != *cell.text);
        Self { lines, ..cell }
    }
}

/// Reads one row after another.
pub(super) struct Rows<'a> {
    merges: &'a [Merge],
    columns: usize,
    /// Whether the rows are lines of a Markdown file, which can begin and end without a bar
    lines: bool,
    row: usize,
    /// The cells from above that reach down into the next row.
    tall: Vec<Cell<'a>>,
    /// Whether their texts stand only in the first of their rows.
    once: bool,
}

impl<'a> Rows<'a> {
    pub fn new(table: &'a Table) -> Self {
        Self {
            merges: &table.merges,
            columns: table.columns,
            lines: matches!(table.source, Source::Lines { .. }),
            row: 0,
            tall: Vec::new(),
            once: false,
        }
    }

    /// The same rows, where no text that reaches down stands again if `once` is true.
    pub fn once(self, once: bool) -> Self {
        Self { once, ..self }
    }

    /// The cells of the next row from left to right, with those that reach down into it.
    pub fn read(&mut self, block: &'a str) -> Vec<Cell<'a>> {
        let row = self.row;
        self.row += 1;
        let line = block.lines().find(|line| line.starts_with(['|', '<']));
        let line = match line {
            _ if self.lines => block.lines().next().unwrap_or(""),
            // The first line of a merged table can be its tag or the list of its ranges.
            Some(line) if line.starts_with("<table") || line.starts_with("<!--") => {
                block.lines().nth(1).unwrap_or("")
            }
            line => line.unwrap_or(""),
        };
        let html = !self.lines && line.starts_with('<');
        let mut fields = fields(line).into_iter();
        let mut above = std::mem::take(&mut self.tall).into_iter().peekable();
        let mut cells: Vec<Cell> = Vec::new();
        let mut column = 0;
        while column < self.columns {
            if let Some(cell) = above.next_if(|cell| cell.column <= column) {
                // Markdown has a mark in each place that the cell covers.
                let covered = cell.right + 1 - column;
                column = cell.right + 1;
                if !html {
                    fields.by_ref().take(covered).for_each(drop);
                }
                cells.push(cell);
                continue;
            }
            let Some(text) = fields.next() else {
                break;
            };
            let here = (row + 1, column + 1);
            let passed = |merge: &Merge| (merge.row, merge.column) < here;
            while self.merges.first().is_some_and(passed) {
                self.merges = &self.merges[1..];
            }
            let merge = self.merges.first();
            let merge = merge.filter(|merge| (merge.row, merge.column) == here);
            let (mut right, mut bottom, mut text) = (column, row, text);
            if let Some(merge) = merge {
                right = (column + merge.colspan.max(1) - 1).min(self.columns - 1);
                bottom = row + merge.rowspan.max(1) - 1;
                if !html {
                    text = text.strip_suffix('⊕').map_or(text, str::trim_end);
                    fields.by_ref().take(right - column).for_each(drop);
                }
            }
            let line = joined(text, html);
            let broken = matches!(&line, Cow::Owned(line) if line != text);
            let escaped = |text: Cow<'a, str>| match text {
                Cow::Borrowed(text) => markdown(text),
                Cow::Owned(text) => Cow::Owned(markdown(&text).into_owned()),
            };
            let (mut text, mut lines) = match html {
                true => {
                    // The tag of a line break has a blank behind it there.
                    let lines = broken.then(|| text.replace("<br> ", "<br>"));
                    (escaped(line), lines.map(|lines| escaped(lines.into())))
                }
                false => (line, broken.then_some(text.into())),
            };
            let words = match marks::unlinked(&text) {
                Cow::Owned(words) => Some(words),
                Cow::Borrowed(_) => None,
            };
            if let Some(words) = words {
                let whole = mem::replace(&mut text, words.into());
                lines = lines.or(Some(whole));
            }
            cells.push(Cell {
                right,
                bottom,
                column,
                row,
                long: !short(&text),
                text,
                lines,
            });
            column = right + 1;
        }
        cells.extend(above);
        let tall = cells.iter().filter(|cell| cell.bottom > row);
        let down = |cell: &Cell<'a>| Cell {
            long: cell.long || self.once,
            ..cell.down()
        };
        self.tall = tall.map(down).collect();
        cells
    }
}

/// The text of a cell on one line. `\<br>` in a row of Markdown are words of the file.
fn joined(text: &str, html: bool) -> Cow<'_, str> {
    if !text.contains("<br>") {
        return text.into();
    }
    let mut out = String::with_capacity(text.len());
    let mut lines = text.split("<br>");
    out.push_str(lines.next().unwrap_or(""));
    for line in lines {
        let escapes = out.bytes().rev().take_while(|b| *b == b'\\').count();
        if html || escapes % 2 == 0 {
            out.push(' ');
            out.push_str(line.strip_prefix(' ').unwrap_or(line));
        } else {
            out.push_str("<br>");
            out.push_str(line);
        }
    }
    out.into()
}

/// The texts between the marks of a row.
pub(super) fn fields(line: &str) -> Vec<&str> {
    let mut fields = Vec::new();
    if let Some(line) = line.strip_prefix("<tr>") {
        let mut rest = line;
        while let Some((_, text, after)) = doctwill_core::plain::html_cell(rest) {
            fields.push(text);
            rest = after;
        }
        return fields;
    }
    let mut from = usize::from(line.starts_with('|'));
    let mut escaped = false;
    for (i, b) in line.bytes().enumerate().skip(from) {
        match b {
            _ if escaped => escaped = false,
            b'\\' => escaped = true,
            b'|' => {
                fields.push(line[from..i].trim_matches(' '));
                from = i + 1;
            }
            _ => {}
        }
    }
    let last = line[from..].trim_matches(' ');
    if !last.is_empty() {
        fields.push(last);
    }
    fields
}

/// The text of an HTML cell as a Markdown row holds it. Control characters, which a PDF can have
/// in any cell, become spaces.
fn markdown(mut text: &str) -> Cow<'_, str> {
    if !text.contains(doctwill_core::plain::ANCHOR) {
        return escaped_html(text);
    }
    let mut line = String::with_capacity(text.len());
    while let Some((before, href, label, after)) = doctwill_core::plain::html_link(text) {
        line.push_str(&escaped_html(before));
        line.push('[');
        for ch in escaped_html(label).chars() {
            if matches!(ch, '[' | ']') {
                line.push('\\');
            }
            line.push(ch);
        }
        line.push_str("](");
        line.push_str(&marks::guarded(&href).replace('|', "\\|"));
        line.push(')');
        text = after;
    }
    line.push_str(&escaped_html(text));
    line.into()
}

fn escaped_html(text: &str) -> Cow<'_, str> {
    let control = |c: char| c.is_control() && c != '\t';
    if !text.contains(|c| matches!(c, '\\' | '|' | '&' | '<') || control(c)) {
        return text.into();
    }
    let text = text
        .replace('\\', "\\\\")
        .replace('|', "\\|")
        .replace("&gt;", ">")
        .replace("&lt;", "\\<")
        .replace("&amp;", "\\&")
        .replace(control, " ");
    text.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rows_below_a_long_text_get_only_its_start() {
        let merge = Merge {
            row: 1,
            column: 1,
            rowspan: 3,
            colspan: 1,
        };
        let table = Table {
            source: Source::Element { element: 1 },
            start_block: 0,
            end_block: 4,
            rows: 4,
            columns: 2,
            headers: Vec::new(),
            header_rows: Vec::new(),
            header_table: None,
            merges: vec![merge],
            range: None,
            cells: None,
            parent_cell: None,
        };
        // A line break makes it a text of its own, not a part of the document.
        let long = "Zähler von Hand<br>".repeat(9999);
        let first = format!("| {long} ⊕ | 1 |");
        let mut rows = Rows::new(&table);
        let [whole, second, third, other] =
            [first.as_str(), "|  | 2 |", "|  | 3 |", "| Rod | 4 |"].map(|row| rows.read(row));
        assert_eq!(whole[0].text.len(), "Zähler von Hand ".len() * 9999);
        for row in [&second, &third] {
            assert!((START - 1..=START).contains(&row[0].text.len()));
            assert!(whole[0].text.starts_with(row[0].text.as_ref()));
        }
        assert_eq!(second[1].text, "2");
        assert_eq!((other[0].text.as_ref(), other[0].row), ("Rod", 3));
        // A merged cell without words has only its sign.
        let mut rows = Rows::new(&table);
        let row = rows.read("|  ⊕ | Up ⊕ |");
        assert_eq!([&*row[0].text, &*row[1].text], ["", "Up ⊕"]);
    }
}
