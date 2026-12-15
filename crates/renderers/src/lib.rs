//! Markdown emitted directly into the document's bounded output buffer.
use doctwill_core::{Builder, Kind, Result, Source};

fn cell(out: &mut Builder, text: &str) -> Result<()> {
    let mut at = 0;
    for (i, ch) in text.char_indices() {
        let replacement = match ch {
            '\\' => "\\\\",
            '|' => "\\|",
            '<' => "&lt;",
            '&' => "&amp;",
            '\r' if text[i + 1..].starts_with('\n') => "",
            '\r' | '\n' => "<br>",
            _ => continue,
        };
        out.append(&text[at..i])?;
        out.append(replacement)?;
        at = i + ch.len_utf8();
    }
    out.append(&text[at..])
}

/// Emit one record at a time. The separator belongs to the header's span.
pub fn table_row<'a>(
    out: &mut Builder,
    fields: impl Iterator<Item = &'a str>,
    width: usize,
    header: bool,
    source: Source,
) -> Result<()> {
    if !out.doc.content.is_empty() {
        out.append(if header { "\n\n" } else { "\n" })?;
    }
    let start = out.start_block()?;
    out.append("|")?;
    let mut n = 0;
    for text in fields {
        out.append(" ")?;
        cell(out, text)?;
        out.append(" |")?;
        n += 1;
    }
    for _ in n..width {
        out.append("  |")?;
    }
    if header {
        out.append("\n|")?;
        for _ in 0..width {
            out.append(" --- |")?;
        }
    }
    out.finish_block(
        start,
        if header {
            Kind::TableHeader
        } else {
            Kind::TableRow
        },
        source,
        None,
    )
}

use doctwill_core::{Error, Merge, Table, TableStyle, invalid};

/// A shared renderer for Office, ruled PDF and worksheet grids. A span may
/// cover empty cells only, except for spreadsheet cells hidden by an explicit merge.
pub struct Grid {
    table: Table,
    active: Vec<usize>,
    anchors: Vec<usize>,
    row: usize,
    next_merge: usize,
    header_rows: usize,
}
impl Grid {
    pub fn new(
        out: &Builder,
        source: Source,
        rows: usize,
        columns: usize,
        mut merges: Vec<Merge>,
        range: Option<String>,
    ) -> Result<Self> {
        if rows.saturating_mul(columns) > out.limits.max_cells {
            return Err(Error::Limit("max_cells", out.limits.max_cells));
        }
        if rows == 0 || columns == 0 {
            return Err(invalid("empty table"));
        }
        merges.sort_by_key(|m| (m.row, m.column));
        let table = Table {
            source,
            parent_cell: None,
            start_block: out.doc.blocks.len(),
            end_block: 0,
            rows,
            columns,
            headers: Vec::new(),
            merges,
            range,
            cells: out.include_table_cells.then(Vec::new),
        };
        Ok(Self {
            table,
            active: vec![0; columns],
            anchors: vec![0; columns],
            row: 0,
            next_merge: 0,
            header_rows: 1,
        })
    }
    /// Preserve explicitly declared header bands in span-bearing markup.
    pub fn set_header_rows(&mut self, count: usize) {
        self.header_rows = count;
    }

    pub fn row(&mut self, out: &mut Builder, fields: &[String], source: Source) -> Result<()> {
        let table = &mut self.table;
        self.row += 1;
        if self.row > table.rows || fields.len() > table.columns {
            return Err(invalid("table dimensions changed"));
        }
        let header = self.row == 1;
        if header
            || (self.row == 2
                && table
                    .headers
                    .iter()
                    .filter(|s| !s.trim().is_empty())
                    .count()
                    == 1
                && fields.len() > 1)
        {
            table.headers = fields.to_vec();
        }
        if table.merges.is_empty() {
            if let Some(cells) = &mut table.cells {
                for (c, value) in fields.iter().enumerate().filter(|(_, v)| !v.is_empty()) {
                    cells.push(doctwill_core::TableCell::single(self.row, c + 1, value));
                }
            }
            return table_row(
                out,
                fields.iter().map(String::as_str),
                table.columns,
                header,
                source,
            );
        }
        if !out.doc.content.is_empty() {
            out.append(if header { "\n\n" } else { "\n" })?;
        }
        let start = out.start_block()?;
        let markdown = out.table_style == TableStyle::MarkdownGrid;
        if header {
            match out.table_style {
                TableStyle::MinimalHtml => out.append("<table>\n")?,
                TableStyle::StyledHtml => out.append(
                    "<table border=\"1\" style=\"border-collapse: collapse; width: 100%;\">\n",
                )?,
                TableStyle::MarkdownGrid => {
                    out.append("<!-- Merged: ")?;
                    for (i, m) in table.merges.iter().enumerate() {
                        if i > 0 {
                            out.append(", ")?;
                        }
                        out.append(&format!(
                            "R{}C{}:{}x{}",
                            m.row, m.column, m.rowspan, m.colspan
                        ))?;
                    }
                    out.append(" -->\n")?;
                }
            }
        }
        out.append(if markdown { "|" } else { "<tr>" })?;
        for c in 0..table.columns {
            let value = fields.get(c).map_or("", String::as_str);
            let anchor = table
                .merges
                .get(self.next_merge)
                .filter(|m| m.row == self.row && m.column == c + 1);
            if self.active[c] >= self.row {
                if anchor.is_some()
                    || (!value.is_empty() && !matches!(source, Source::Sheet { .. }))
                {
                    return Err(invalid("overlapping table cells"));
                }
                if !value.is_empty() {
                    // Excel displays only the upper left anchor. Some
                    // producers retain stale cached formulas in other cells.
                    out.warn(format!("Omitted a stored value behind a worksheet merge at table row {}, column {}", self.row,c+1));
                }
                if markdown {
                    out.append(if self.anchors[c] < self.row {
                        " ↓ |"
                    } else {
                        " → |"
                    })?;
                }
                continue;
            }
            if !markdown {
                out.append(if self.row <= self.header_rows {
                    "<th"
                } else {
                    "<td"
                })?;
            }
            if let Some(m) = anchor {
                if m.colspan == 0
                    || m.rowspan == 0
                    || m.colspan > table.columns - c
                    || m.rowspan > table.rows - self.row + 1
                    || self.active[c..c + m.colspan]
                        .iter()
                        .any(|end| *end >= self.row)
                {
                    return Err(invalid("merge outside grid"));
                }
                self.active[c..c + m.colspan].fill(self.row + m.rowspan - 1);
                self.anchors[c..c + m.colspan].fill(self.row);
                if !markdown && m.rowspan > 1 {
                    out.append(&format!(" rowspan=\"{}\"", m.rowspan))?;
                }
                if !markdown && m.colspan > 1 {
                    out.append(&format!(" colspan=\"{}\"", m.colspan))?;
                }
                self.next_merge += 1;
            }
            if let Some(cells) = &mut table.cells
                && (anchor.is_some() || !value.is_empty())
            {
                cells.push(doctwill_core::TableCell {
                    row: self.row,
                    column: c + 1,
                    rowspan: anchor.map_or(1, |m| m.rowspan),
                    colspan: anchor.map_or(1, |m| m.colspan),
                    text: value.to_owned(),
                });
            }
            if markdown {
                out.append(" ")?;
                cell(out, value)?;
                if anchor.is_some() {
                    out.append(" ⊕")?;
                }
                out.append(" |")?;
                continue;
            }
            out.append(">")?;
            let escaped = value
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
                .replace("\r\n", "\n")
                .replace(['\n', '\r'], "<br>");
            out.append(&escaped)?;
            out.append(if self.row <= self.header_rows {
                "</th>"
            } else {
                "</td>"
            })?;
        }
        if markdown {
            if header {
                out.append("\n|")?;
                for _ in 0..table.columns {
                    out.append(" --- |")?;
                }
            }
        } else {
            out.append("</tr>")?;
            if self.row == table.rows {
                out.append("\n</table>")?;
            }
        }
        out.finish_block(
            start,
            if header {
                Kind::TableHeader
            } else {
                Kind::TableRow
            },
            source,
            None,
        )
    }
    pub fn finish(mut self, out: &mut Builder) -> Result<()> {
        if self.row != self.table.rows || self.next_merge != self.table.merges.len() {
            return Err(invalid("incomplete grid"));
        }
        self.table.end_block = out.doc.blocks.len();
        out.doc.tables.push(self.table);
        Ok(())
    }
}
pub fn grid(
    out: &mut Builder,
    fields: &[Vec<String>],
    merges: Vec<Merge>,
    source: Source,
) -> Result<()> {
    let width = fields.iter().map(Vec::len).max().unwrap_or_default();
    if width == 0 {
        return Ok(());
    }
    let mut grid = Grid::new(out, source.clone(), fields.len(), width, merges, None)?;
    for row in fields {
        grid.row(out, row, source.clone())?;
    }
    grid.finish(out)
}
