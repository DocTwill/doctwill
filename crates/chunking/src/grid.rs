//! Reads the rows that DocTwill writes for a table, in each of its styles, and those of a Markdown
//! file, never other markup.
use doctwill_core::{Merge, Source, Table};
use std::borrow::Cow;

/// A cell, with its text escaped as in a Markdown row and on one line.
#[derive(Clone, Debug)]
pub(super) struct Cell<'a> {
    /// Columns and rows are counted from zero. The last ones that it covers:
    pub right: usize,
    pub bottom: usize,
    pub column: usize,
    pub row: usize,
    pub text: Cow<'a, str>,
}

impl Cell<'_> {
    pub fn filled(&self) -> bool {
        !self.text.trim().is_empty()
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
}

impl<'a> Rows<'a> {
    pub fn new(table: &'a Table) -> Self {
        Self {
            merges: &table.merges,
            columns: table.columns,
            lines: matches!(table.source, Source::Lines { .. }),
            row: 0,
            tall: Vec::new(),
        }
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
                    text = text.strip_suffix(" ⊕").unwrap_or(text);
                    fields.by_ref().take(right - column).for_each(drop);
                }
            }
            let text = joined(text, html);
            let text = if html {
                markdown(&text).into_owned().into()
            } else {
                text
            };
            cells.push(Cell {
                right,
                bottom,
                column,
                row,
                text,
            });
            column = right + 1;
        }
        cells.extend(above);
        self.tall = (cells.iter().filter(|cell| cell.bottom > row).cloned()).collect();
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
fn fields(line: &str) -> Vec<&str> {
    let mut fields = Vec::new();
    if let Some(line) = line.strip_prefix("<tr>") {
        // Cell text is escaped, so `<` begins a tag, or the mark of a line break.
        let mut rest = line;
        while let Some(open) = rest.strip_prefix("<t")
            && let Some((_, text)) = open.split_once('>')
            && let Some((text, after)) = text.split_once("</t")
        {
            fields.push(text);
            rest = after.split_once('>').map_or("", |(_, rest)| rest);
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
fn markdown(text: &str) -> Cow<'_, str> {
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
