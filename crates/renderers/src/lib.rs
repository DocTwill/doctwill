//! Markdown emitted directly into the document's bounded output buffer, and the
//! other outputs of a document read back from it: text, HTML, XML and JSON.
use doctwill_core::{
    Builder, Kind, Result, Source,
    marks::{self, Place},
    scripts, signs,
};

mod definitions;
pub mod inline;
pub mod outline;
mod output;
pub use output::{Output, render};

/// Writes a text so that it stays the text of one cell, in an HTML row or between bars. The marks of
/// [`scripts`] around its raised and lowered text become tags. Between bars only a sign that would mean
/// something there is written in another way, so that `R&D` and `C:\new` read as they are.
fn cell(out: &mut Builder, text: &str, html: bool) -> Result<()> {
    if !html {
        return match marks::fits(text) {
            true => out.append(text),
            false => escaped(out, &marks::markdown(text, Place::Inside), html),
        };
    }
    if !marks::marked(text) {
        return escaped(out, text, html);
    }
    let mut from = 0;
    if text.contains("](") {
        for (range, label, address) in marks::cell_links(text) {
            html_words(out, &text[from..range.start])?;
            if let Some(address) = html_address(address) {
                out.append(doctwill_core::plain::ANCHOR)?;
                out.append(&address)?;
                out.append(doctwill_core::plain::LABEL)?;
                html_words(out, label)?;
                out.append("</a>")?;
            } else {
                html_words(out, label)?;
            }
            from = range.end;
        }
    }
    html_words(out, &text[from..])
}

/// An attribute value in an HTML cell, including links added after
/// the cells were laid out. The scheme policy matches HTML output.
#[doc(hidden)]
pub fn html_address(address: &str) -> Option<String> {
    output::safe(address).then(|| {
        address
            .trim()
            .replace('&', "&amp;")
            .replace('"', "&quot;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    })
}

fn html_words(out: &mut Builder, text: &str) -> Result<()> {
    if !marks::marked(text) {
        return escaped(out, text, true);
    }
    for (script, part) in scripts::parts(&scripts::settled(&marks::unmarked(text))) {
        let [open, close] = script.map_or([""; 2], scripts::Script::tags);
        out.append(open)?;
        escaped(out, part, true)?;
        out.append(close)?;
    }
    Ok(())
}

fn escaped(out: &mut Builder, text: &str, html: bool) -> Result<()> {
    let mut at = 0;
    // No byte of a longer character looks like one of these.
    let bytes = text.as_bytes();
    for (i, byte) in bytes.iter().enumerate() {
        let replacement = match byte {
            b'|' if !html => "\\|",
            b'<' if html && signs::opens_tag(&bytes[i + 1..]) => "&lt;",
            b'&' if html && signs::opens_reference(&bytes[i + 1..]) => "&amp;",
            b'\r' if bytes.get(i + 1) == Some(&b'\n') => "",
            // The space keeps words apart for readers that only drop the tags.
            b'\r' | b'\n' if html => "<br> ",
            b'\r' | b'\n' => "<br>",
            _ => continue,
        };
        out.append(&text[at..i])?;
        out.append(replacement)?;
        at = i + 1;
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
        cell(out, text, false)?;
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

mod header;
mod look;
pub use header::{
    Behind, Beside, Head, Header, are_digits, counts_item, fields_beside, form_above, groups_above,
    heads_above, names_beside, numbers_above,
};
pub use look::{Look, Looks, shows};

use doctwill_core::{Document, Error, Merge, Shown, Table, TableStyle, invalid, is_amount};
use std::{borrow::Cow, ops::RangeInclusive};

/// A shared renderer for Office, ruled PDF and worksheet grids. A span may
/// cover empty cells only, except for spreadsheet cells hidden by an explicit merge.
pub struct Grid {
    table: Table,
    active: Vec<usize>,
    anchors: Vec<usize>,
    row: usize,
    next_merge: usize,
    header: Header,
    header_rows: usize,
    declared: usize,
}
impl Grid {
    pub fn new(
        out: &Builder,
        source: Source,
        rows: usize,
        columns: usize,
        merges: Vec<Merge>,
        range: Option<String>,
    ) -> Result<Self> {
        if rows.saturating_mul(columns) > out.limits.max_cells {
            return Err(Error::Limit("max_cells", out.limits.max_cells));
        }
        Self::sparse(out, source, rows, columns, merges, range)
    }
    /// The same for a worksheet. Its reader counts the cells that hold something. An empty place
    /// costs nothing but the few bytes that it takes in the text, and those have a limit too.
    pub fn sparse(
        out: &Builder,
        source: Source,
        rows: usize,
        columns: usize,
        mut merges: Vec<Merge>,
        range: Option<String>,
    ) -> Result<Self> {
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
            header_rows: Vec::new(),
            header_table: None,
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
            header: Header::default(),
            header_rows: 1,
            declared: 0,
        })
    }
    /// Preserve explicitly declared header bands in span-bearing markup.
    pub fn set_header_rows(&mut self, count: usize) {
        self.header_rows = count;
        self.declared = count;
    }

    /// The raised and lowered text of a cell stands between the marks of [`scripts`], and each mark of
    /// a link between those of [`marks`]. The names and values of the table have the plain form.
    pub fn row(&mut self, out: &mut Builder, fields: &[String], source: Source) -> Result<()> {
        if !fields.iter().any(|text| marks::marked(text)) {
            return self.write(out, fields, fields, source);
        }
        let settled = |text: &String| match scripts::marked(text) {
            // A mark at the end of a cell can hide a blank behind the text.
            true => scripts::settled(text).trim().to_owned(),
            false => text.clone(),
        };
        // A table of statistics can have a link on each amount, and its address says nothing about that.
        let named = |text: String| match text.contains("](") {
            true if is_amount(&marks::words(&text), false) => marks::wordy(&text).into_owned(),
            _ => text,
        };
        let fields: Vec<_> = fields.iter().map(settled).map(named).collect();
        let plain = (fields.iter()).map(|text| marks::words(text).into_owned());
        self.write(out, &fields, &plain.collect::<Vec<_>>(), source)
    }

    fn write(
        &mut self,
        out: &mut Builder,
        fields: &[String],
        plain: &[String],
        source: Source,
    ) -> Result<()> {
        let table = &mut self.table;
        self.row += 1;
        if self.row > table.rows || fields.len() > table.columns {
            return Err(invalid("table dimensions changed"));
        }
        let header = self.row == 1;
        if table.merges.is_empty() {
            self.header.row(plain.iter().map(String::as_str));
            if let Some(cells) = &mut table.cells {
                for (c, value) in plain.iter().enumerate().filter(|(_, v)| !v.is_empty()) {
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
                TableStyle::MinimalHtml | TableStyle::CompactHtml => out.append("<table>\n")?,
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
        // What stands below a merged cell names no column either.
        let mut shown = Vec::with_capacity(fields.len());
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
                shown.push("");
                continue;
            }
            let text = plain.get(c).map_or("", String::as_str);
            shown.push(text);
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
                    text: text.to_owned(),
                    value: None,
                });
            }
            if markdown {
                out.append(" ")?;
                cell(out, value, false)?;
                if anchor.is_some() {
                    out.append(" ⊕")?;
                }
                out.append(" |")?;
                continue;
            }
            out.append(">")?;
            cell(out, value, true)?;
            // Each cell is followed by another cell or by the end of its
            // row. HTML allows an implicit end tag in both places.
            if out.table_style != TableStyle::CompactHtml {
                out.append(if self.row <= self.header_rows {
                    "</th>"
                } else {
                    "</td>"
                })?;
            }
        }
        self.header.row(shown.into_iter().take(fields.len()));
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
    pub fn finish(self, out: &mut Builder) -> Result<()> {
        self.end(out, None)
    }
    /// The same, where the file also says how its cells look. It asks for the first
    /// [`Header::LOOKS`] rows at most.
    pub fn finish_shown(self, out: &mut Builder, looks: Looks) -> Result<()> {
        self.end(out, Some(looks))
    }
    fn end(mut self, out: &mut Builder, looks: Option<Looks>) -> Result<()> {
        if self.row != self.table.rows || self.next_merge != self.table.merges.len() {
            return Err(invalid("incomplete grid"));
        }
        self.table.end_block = out.doc.blocks.len();
        (self.table.headers, self.table.header_rows) =
            self.header.read(&self.table.merges, self.declared, looks);
        // A PDF page shows no rows of its own. `headed_grid` says there which of them it marks.
        if out.doc.metadata.format != doctwill_core::Format::Pdf {
            let last = self.table.header_rows.last().copied().unwrap_or(0);
            let rows = self.declared + 1..=last.max(self.header_rows);
            mark_headings(&mut out.doc, &self.table, rows);
        }
        out.doc.tables.push(self.table);
        Ok(())
    }
}

/// In some rows of a table that is written as HTML, gives the headings `<th>` cells and the others `<td>`
/// cells. Which rows these are is known only when the whole table is written. Both tags are as long, so
/// no text moves.
pub fn mark_headings(doc: &mut Document, table: &Table, rows: RangeInclusive<usize>) {
    for r in rows {
        let at = table.start_block + r - 1;
        let Some(block) = doc.blocks[..table.end_block].get(at) else {
            return;
        };
        let place = block.start..block.end;
        let text = &doc.content[place.clone()];
        if !text.starts_with("<t") {
            return;
        }
        let (old, new) = match table.heads(r) {
            true => (["<td", "</td>"], ["<th", "</th>"]),
            false => (["<th", "</th>"], ["<td", "</td>"]),
        };
        // The text of a cell is escaped and holds no tag of a table.
        if text.contains(old[0]) {
            let text = text.replace(old[0], new[0]).replace(old[1], new[1]);
            doc.content.replace_range(place, &text);
        }
    }
}

/// Lets the table that was written last begin with the names of its columns, if lines stand above them
/// and no cells are merged. Markdown calls the first row of every table its header, and a worksheet
/// does not say which row that is. The lines above the names become a small table of their own in the
/// text, as if a blank row parted them. They stay rows of the table, each in its block.
pub fn part_titles(out: &mut Builder) {
    let limit = out.limits.max_output_bytes;
    let doc = &mut out.doc;
    let Some(table) = doc.tables.last() else {
        return;
    };
    let (Some(&first), Some(&last)) = (table.header_rows.first(), table.header_rows.last()) else {
        return;
    };
    // Without a row below them they name nothing.
    if first == 1 || last >= table.rows || !table.merges.is_empty() {
        return;
    }
    let blocks = table.start_block..table.start_block + first;
    let line = |block: &doctwill_core::Block| {
        let text = &doc.content[block.start..block.end];
        text.split_once('\n').map_or(text, |(line, _)| line)
    };
    let fields = |block| outline::pipe_fields(line(block));
    // In two columns of words nothing tells the names from the first pair of a list, such as
    // `Code | HRD48` above `Frequency | Annual`.
    if table.columns == 2 {
        let end = table.rows.min(Header::ROWS).max(last);
        let below = blocks.start + last..blocks.start + end;
        let mut counts = [(0, 0); 2];
        for block in &doc.blocks[below] {
            for ((numbers, all), text) in counts.iter_mut().zip(fields(block)) {
                let kind = Shown::of(text);
                *numbers += usize::from(kind == Shown::Number);
                *all += usize::from(kind != Shown::Nothing);
            }
        }
        let names = fields(&doc.blocks[blocks.start + last - 1]);
        let mut columns = names.iter().zip(counts);
        let named = |(name, (numbers, all)): (&&str, (usize, usize))| {
            2 * numbers > all && !matches!(Shown::of(name), Shown::Date | Shown::Nothing)
        };
        if !columns.any(named) {
            return;
        }
    }
    let (names, titles) = doc.blocks[blocks.clone()].split_last().expect("a row");
    let titles: Vec<_> = titles.iter().map(fields).collect();
    // These lines end with their last text.
    let filled = |line: &Vec<&str>| line.iter().rposition(|field| !field.is_empty());
    let width = 1 + titles.iter().filter_map(filled).max().unwrap_or(0);
    let rule = |columns: usize| format!("\n|{}", " --- |".repeat(columns));
    let mut text = String::new();
    let mut places = Vec::with_capacity(first);
    for (row, fields) in titles.iter().enumerate() {
        text.push_str(if row == 0 { "" } else { "\n" });
        let start = text.len();
        text.push_str(&format!(
            "| {} |",
            fields[..width.min(fields.len())].join(" | ")
        ));
        if row == 0 {
            text.push_str(&rule(width));
        }
        places.push(start..text.len());
    }
    text.push_str("\n\n");
    let start = text.len();
    text.push_str(line(names));
    text.push_str(&rule(table.columns));
    places.push(start..text.len());
    let old = doc.blocks[blocks.start].start..doc.blocks[blocks.end - 1].end;
    if doc.content.len() - old.len() + text.len() > limit {
        return;
    }
    for block in &mut doc.blocks[blocks.end..] {
        block.start = block.start - old.len() + text.len();
        block.end = block.end - old.len() + text.len();
    }
    for (row, (block, place)) in (1..).zip(doc.blocks[blocks].iter_mut().zip(places)) {
        (block.start, block.end) = (old.start + place.start, old.start + place.end);
        block.kind = match row == first {
            true => Kind::TableHeader,
            false => Kind::TableRow,
        };
    }
    doc.content.replace_range(old, &text);
}

pub fn grid(
    out: &mut Builder,
    fields: &[Vec<String>],
    merges: Vec<Merge>,
    source: Source,
) -> Result<()> {
    headed_grid(out, fields, merges, source, 0)
}

/// A grid of which the file itself calls the first rows a header, or none (0).
pub fn headed_grid(
    out: &mut Builder,
    fields: &[Vec<String>],
    merges: Vec<Merge>,
    source: Source,
    header: usize,
) -> Result<()> {
    shown_grid(out, fields, merges, source, header, None)
}

/// The same, where the file also says how its cells look.
pub fn shown_grid(
    out: &mut Builder,
    fields: &[Vec<String>],
    merges: Vec<Merge>,
    source: Source,
    header: usize,
    looks: Option<Looks>,
) -> Result<()> {
    let width = fields.iter().map(Vec::len).max().unwrap_or_default();
    if width == 0 {
        return Ok(());
    }
    let merges = if matches!(source, Source::Sheet { .. }) {
        merges
    } else {
        drawable(out, fields, width, merges)
    };
    let mut grid = Grid::new(out, source.clone(), fields.len(), width, merges, None)?;
    if header > 0 {
        grid.set_header_rows(header);
    } else if out.doc.metadata.format == doctwill_core::Format::Pdf && !grid.table.merges.is_empty()
    {
        // The tiers are inferred from the same cells as the metadata.
        // They are not a declaration by the file.
        let merges = &grid.table.merges;
        let mut plain = Cow::Borrowed(fields);
        if fields.iter().flatten().any(|text| marks::marked(text)) {
            for text in plain.to_mut().iter_mut().flatten() {
                *text = marks::words(text).into_owned();
            }
        }
        grid.header_rows = header::group_depth(&plain, merges, width)
            .or_else(|| header::titled_depth(&plain, merges, width))
            .unwrap_or(1);
    }
    for row in fields {
        grid.row(out, row, source.clone())?;
    }
    grid.end(out, looks)
}

/// The merged cells of a table in a document that can be drawn. A merged cell
/// shows one value, so one that would hide another value, cross a merged cell
/// kept before it or reach past the table is left out with a notice, and its
/// cells are read one by one: a table detected on a page or written by a
/// careless program then keeps all of its text instead of failing the whole
/// file. Worksheets keep their own rule, as Excel shows a merge over values.
fn drawable(
    out: &mut Builder,
    fields: &[Vec<String>],
    width: usize,
    mut merges: Vec<Merge>,
) -> Vec<Merge> {
    if merges.is_empty() {
        return merges;
    }
    merges.sort_by_key(|m| (m.row, m.column));
    let rows = fields.len();
    // The columns of each row that hold a value, in order.
    let filled: Vec<Vec<usize>> = fields
        .iter()
        .map(|row| {
            let values = row.iter().enumerate().filter(|(_, v)| !v.is_empty());
            values.map(|(c, _)| c).collect()
        })
        .collect();
    // The last row that a merged cell kept so far covers, column by column.
    let mut covered = vec![0; width];
    let mut kept = Vec::with_capacity(merges.len());
    let mut dropped = 0;
    for m in merges {
        let fits = m.row >= 1
            && m.column >= 1
            && m.rowspan >= 1
            && m.colspan >= 1
            && m.row <= rows
            && m.rowspan <= rows + 1 - m.row
            && m.column <= width
            && m.colspan <= width + 1 - m.column;
        if !fits {
            dropped += 1;
            continue;
        }
        let (top, bottom) = (m.row, m.row + m.rowspan - 1);
        let columns = m.column - 1..m.column - 1 + m.colspan;
        // Merged cells kept before start no lower, so one that meets this
        // one covers its top row.
        let crosses = covered[columns.clone()].iter().any(|&end| end >= top);
        let hides = || {
            (top..=bottom).any(|r| {
                let row = &filled[r - 1];
                let from = row.partition_point(|&c| c < columns.start);
                let mut inside = row[from..].iter().take_while(|&&c| c < columns.end);
                inside.any(|&c| (r, c) != (top, columns.start))
            })
        };
        if crosses || hides() {
            dropped += 1;
            continue;
        }
        covered[columns].fill(bottom);
        kept.push(m);
    }
    if dropped > 0 {
        let table = out.doc.tables.len() + 1;
        out.warn(if dropped == 1 {
            format!(
                "Ignored a merged cell of table {table} that would hide text, cross another \
                 merged cell or reach past the table; its cells are read one by one."
            )
        } else {
            format!(
                "Ignored {dropped} merged cells of table {table} that would hide text, cross \
                 other merged cells or reach past the table; their cells are read one by one."
            )
        });
    }
    kept
}

#[cfg(test)]
mod drawable_tests {
    use super::*;
    use doctwill_core::{Format, Limits};
    use std::path::Path;

    fn builder() -> Builder {
        let path = Path::new("schedule.pdf");
        Builder::new(path, Format::Pdf, b"x", Limits::default()).unwrap()
    }

    #[test]
    fn a_cell_shows_every_sign_that_would_mean_something_else_in_a_table() {
        let all = ["\\", "|", "<br>", "&amp;", "*", "\r", "\n", "a", "é", "漢"];
        let mut texts = vec![String::new()];
        for from in 0..1_111 {
            // All texts of up to four of these signs.
            texts.extend(all.map(|sign| format!("{}{sign}", texts[from])));
        }
        for text in texts {
            let mut out = builder();
            cell(&mut out, &text, false).unwrap();
            let row = format!("| {} |", out.doc.content);
            let lines = text.replace("\r\n", "\n").replace('\r', "\n");
            let plain = lines.replace('\n', "<br>").replace('|', "\\|");
            assert_eq!(out.doc.plain_rows(&row), format!("| {plain} |"), "{text:?}");
            let mut out = builder();
            cell(&mut out, &text, true).unwrap();
            let shown = signs::escaped(&lines).replace('\n', "<br> ");
            assert_eq!(out.doc.content, shown, "{text:?}");
            assert_eq!(outline::html_unescape(&shown), lines, "{text:?}");
        }
        for (text, shown) in [
            ("R&D < 5", "R&D < 5"),
            (r"C:\new\", r"C:\new\"),
            (r"a\|b", r"a\\\|b"),
            ("&lt;br> <br>", r"\&lt;br> \<br>"),
            ("(12)*(13)*(14)", r"(12)\*(13)\*(14)"),
            ("one\r\ntwo\rthree\nfour", "one<br>two<br>three<br>four"),
        ] {
            let mut out = builder();
            cell(&mut out, text, false).unwrap();
            assert_eq!(out.doc.content, shown);
        }
    }

    #[test]
    fn raised_and_lowered_text_has_tags_in_its_cell_and_a_plain_form_as_a_value() {
        use scripts::Script::{Lowered, Raised};
        let cells = |last: String| {
            vec![
                vec![
                    "Substance".into(),
                    format!("Area, km{}", Raised.mark("2")),
                    "n".into(),
                ],
                vec![
                    format!("CO{} & <x>", Lowered.mark("2")),
                    format!("1,234{}", Raised.mark("a")),
                    last,
                ],
            ]
        };
        let row = r"| CO<sub>2</sub> & \<x> | 1,234<sup>a</sup> | 10<sup>3</sup> |";
        let mut out = builder();
        out.include_table_cells = true;
        let source = || Source::Element { element: 1 };
        grid(
            &mut out,
            &cells(format!("10{}", Raised.mark("3\t"))),
            vec![],
            source(),
        )
        .unwrap();
        assert!(
            out.doc
                .content
                .contains("| Substance | Area, km<sup>2</sup> | n |")
        );
        assert!(out.doc.content.contains(row), "{}", out.doc.content);
        let table = &out.doc.tables[0];
        assert_eq!(table.headers, ["Substance", "Area, km²", "n"]);
        let texts: Vec<_> = table
            .cells
            .iter()
            .flatten()
            .map(|cell| cell.text.as_str())
            .collect();
        assert_eq!(texts[3..], ["CO₂ & <x>", "1,234^(a)", "10³"]);
        // The same in a table with merged cells, where the text can hold a sign of HTML.
        let mut out = builder();
        let merges = vec![merge(1, 1, 1, 2)];
        let mut fields = cells("a>b".into());
        fields[0][1].clear();
        grid(&mut out, &fields, merges, source()).unwrap();
        let cell = "CO<sub>2</sub> & &lt;x></td>";
        assert!(out.doc.content.contains(cell), "{}", out.doc.content);
        assert!(out.doc.content.contains(">1,234<sup>a</sup></td>"));
    }

    fn rows(cells: &[&[&str]]) -> Vec<Vec<String>> {
        let row = |r: &&[&str]| r.iter().map(|c| (*c).to_owned()).collect();
        cells.iter().map(row).collect()
    }

    fn merge(row: usize, column: usize, rowspan: usize, colspan: usize) -> Merge {
        Merge {
            row,
            column,
            rowspan,
            colspan,
        }
    }

    // A table found on a page: the last column has no rules between the rows
    // of one name, yet its text stands in the first and the last of them.
    fn schedule() -> Vec<Vec<String>> {
        rows(&[
            &["Name", "Day", "Time"],
            &["Ann", "Mon", "9:30"],
            &["", "Tue", ""],
            &["", "Wed", "Late"],
        ])
    }

    #[test]
    fn a_merged_cell_over_text_of_a_page_is_not_drawn_and_its_text_is_read() {
        let mut out = builder();
        let merges = vec![merge(2, 1, 3, 1), merge(2, 3, 3, 1)];
        grid(&mut out, &schedule(), merges, Source::Page { page: 1 }).unwrap();
        assert!(out.doc.content.contains("Late") && out.doc.content.contains("9:30"));
        assert_eq!(out.doc.tables[0].merges, [merge(2, 1, 3, 1)]);
        assert_eq!(
            out.doc.warnings,
            [
                "Ignored a merged cell of table 1 that would hide text, cross another merged \
              cell or reach past the table; its cells are read one by one."
            ]
        );
    }

    #[test]
    fn crossing_merged_cells_keep_the_first_and_one_past_the_table_is_left_out() {
        let mut out = builder();
        let fields = rows(&[&["A", "", "B"], &["", "", ""], &["C", "", "D"]]);
        let merges = vec![
            merge(1, 2, 2, 2),
            merge(1, 1, 2, 2),
            merge(1, 1, 2, 2),
            merge(3, 2, 2, 1),
            merge(3, 3, 1, 0),
        ];
        grid(&mut out, &fields, merges, Source::Page { page: 1 }).unwrap();
        assert_eq!(out.doc.tables[0].merges, [merge(1, 1, 2, 2)]);
        assert!(out.doc.warnings[0].starts_with("Ignored 4 merged cells of table 1"));
        assert!(
            ["A", "B", "C", "D"]
                .iter()
                .all(|v| out.doc.content.contains(v))
        );
    }

    #[test]
    fn merged_cells_over_empty_cells_stay_without_a_notice() {
        let mut out = builder();
        let fields = rows(&[
            &["Name", "Day", "Time"],
            &["Ann", "Mon", "9:30"],
            &["", "Tue", ""],
        ]);
        let merges = vec![merge(2, 1, 2, 1), merge(2, 3, 2, 1)];
        grid(&mut out, &fields, merges.clone(), Source::Page { page: 1 }).unwrap();
        assert_eq!(out.doc.tables[0].merges, merges);
        assert!(out.doc.warnings.is_empty());
    }

    #[test]
    fn a_worksheet_keeps_its_merge_over_a_value_and_omits_the_value() {
        let mut out = builder();
        let sheet = Source::Sheet {
            sheet: "Plan".into(),
            row: None,
        };
        let merges = vec![merge(2, 3, 3, 1)];
        grid(&mut out, &schedule(), merges.clone(), sheet).unwrap();
        assert_eq!(out.doc.tables[0].merges, merges);
        assert!(!out.doc.content.contains("Late"));
        assert!(out.doc.warnings[0].starts_with("Omitted a stored value behind a worksheet merge"));
    }
}
