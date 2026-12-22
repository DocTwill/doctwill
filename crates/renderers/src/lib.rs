//! Markdown emitted directly into the document's bounded output buffer, and the
//! other outputs of a document read back from it: text, HTML, XML and JSON.
use doctwill_core::{Builder, Kind, Result, Source, signs};

pub mod inline;
pub mod outline;
mod output;
pub use output::{Output, render};

/// Stand in the text of a cell for the tags around raised and lowered text: `<sup>`, `</sup>`,
/// `<sub>` and `</sub>`. Only [`scripted_grid`] reads them so. They are noncharacters, which no text
/// is meant to hold.
pub const SCRIPTS: [char; 4] = ['\u{fdd2}', '\u{fdd3}', '\u{fdd4}', '\u{fdd5}'];
const TAGS: [&str; 4] = ["<sup>", "</sup>", "<sub>", "</sub>"];

/// How a cell is written.
#[derive(Clone, Copy)]
struct Form {
    /// In an HTML row, not between bars.
    html: bool,
    /// Whether [`SCRIPTS`] stand for tags.
    scripts: bool,
}

/// Writes a text so that it stays the text of one cell. A sign that no reader can take for markup
/// stays as it is.
fn cell(out: &mut Builder, text: &str, form: Form) -> Result<()> {
    let mut at = 0;
    // No byte of a longer character looks like one of these.
    let bytes = text.as_bytes();
    for (i, byte) in bytes.iter().enumerate() {
        let (replacement, length) = match byte {
            b'\\' if !form.html => ("\\\\", 1),
            b'|' if !form.html => ("\\|", 1),
            b'<' if signs::opens_tag(&bytes[i + 1..]) => ("&lt;", 1),
            b'&' if signs::opens_reference(&bytes[i + 1..]) => ("&amp;", 1),
            b'\r' if bytes.get(i + 1) == Some(&b'\n') => ("", 1),
            // The space keeps words apart for readers that only drop the tags.
            b'\r' | b'\n' if form.html => ("<br> ", 1),
            b'\r' | b'\n' => ("<br>", 1),
            0xef if form.scripts => match SCRIPTS.iter().position(|c| text[i..].starts_with(*c)) {
                Some(tag) => (TAGS[tag], SCRIPTS[tag].len_utf8()),
                None => continue,
            },
            _ => continue,
        };
        out.append(&text[at..i])?;
        out.append(replacement)?;
        at = i + length;
    }
    out.append(&text[at..])
}

/// The text of a cell without the marks of raised and lowered text.
fn bare(text: &str) -> String {
    text.replace(SCRIPTS, "")
}

/// Emit one record at a time. The separator belongs to the header's span.
pub fn table_row<'a>(
    out: &mut Builder,
    fields: impl Iterator<Item = &'a str>,
    width: usize,
    header: bool,
    source: Source,
) -> Result<()> {
    bar_row(out, fields, width, header, source, false)
}

fn bar_row<'a>(
    out: &mut Builder,
    fields: impl Iterator<Item = &'a str>,
    width: usize,
    header: bool,
    source: Source,
    scripts: bool,
) -> Result<()> {
    if !out.doc.content.is_empty() {
        out.append(if header { "\n\n" } else { "\n" })?;
    }
    let start = out.start_block()?;
    let form = Form {
        html: false,
        scripts,
    };
    out.append("|")?;
    let mut n = 0;
    for text in fields {
        out.append(" ")?;
        cell(out, text, form)?;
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
pub use header::Header;

use doctwill_core::{Error, Merge, Table, TableStyle, invalid};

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
    scripts: bool,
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
            scripts: false,
        })
    }
    /// Preserve explicitly declared header bands in span-bearing markup.
    pub fn set_header_rows(&mut self, count: usize) {
        self.header_rows = count;
        self.declared = count;
    }

    pub fn row(&mut self, out: &mut Builder, fields: &[String], source: Source) -> Result<()> {
        let table = &mut self.table;
        self.row += 1;
        if self.row > table.rows || fields.len() > table.columns {
            return Err(invalid("table dimensions changed"));
        }
        let header = self.row == 1;
        // The names and values of a table are text without tags.
        let bare = self
            .scripts
            .then(|| fields.iter().map(|text| bare(text)).collect::<Vec<_>>());
        let texts = bare.as_deref().unwrap_or(fields);
        if table.merges.is_empty() {
            self.header.row(texts.iter().map(String::as_str));
            if let Some(cells) = &mut table.cells {
                for (c, value) in texts.iter().enumerate().filter(|(_, v)| !v.is_empty()) {
                    cells.push(doctwill_core::TableCell::single(self.row, c + 1, value));
                }
            }
            return bar_row(
                out,
                fields.iter().map(String::as_str),
                table.columns,
                header,
                source,
                self.scripts,
            );
        }
        if !out.doc.content.is_empty() {
            out.append(if header { "\n\n" } else { "\n" })?;
        }
        let start = out.start_block()?;
        let markdown = out.table_style == TableStyle::MarkdownGrid;
        let form = Form {
            html: !markdown,
            scripts: self.scripts,
        };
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
            let text = texts.get(c).map_or("", String::as_str);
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
                cell(out, value, form)?;
                if anchor.is_some() {
                    out.append(" ⊕")?;
                }
                out.append(" |")?;
                continue;
            }
            out.append(">")?;
            cell(out, value, form)?;
            out.append(if self.row <= self.header_rows {
                "</th>"
            } else {
                "</td>"
            })?;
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
    pub fn finish(mut self, out: &mut Builder) -> Result<()> {
        if self.row != self.table.rows || self.next_merge != self.table.merges.len() {
            return Err(invalid("incomplete grid"));
        }
        self.table.end_block = out.doc.blocks.len();
        (self.table.headers, self.table.header_rows) =
            self.header.read(&self.table.merges, self.declared);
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
    headed_grid(out, fields, merges, source, 0)
}

/// A grid with [`SCRIPTS`] around the raised and lowered text of its cells.
pub fn scripted_grid(
    out: &mut Builder,
    fields: &[Vec<String>],
    merges: Vec<Merge>,
    source: Source,
) -> Result<()> {
    whole_grid(out, fields, merges, source, 0, true)
}

/// A grid of which the file itself calls the first rows a header, or none (0).
pub fn headed_grid(
    out: &mut Builder,
    fields: &[Vec<String>],
    merges: Vec<Merge>,
    source: Source,
    header: usize,
) -> Result<()> {
    whole_grid(out, fields, merges, source, header, false)
}

fn whole_grid(
    out: &mut Builder,
    fields: &[Vec<String>],
    merges: Vec<Merge>,
    source: Source,
    header: usize,
    scripts: bool,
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
    grid.scripts = scripts;
    if header > 0 {
        grid.set_header_rows(header);
    } else if out.doc.metadata.format == doctwill_core::Format::Pdf && !grid.table.merges.is_empty()
    {
        // The tiers are inferred from the same cells as the metadata.
        // They are not a declaration by the file.
        let merges = &grid.table.merges;
        grid.header_rows = header::group_depth(fields, merges, width)
            .or_else(|| header::titled_depth(fields, merges, width))
            .unwrap_or(1);
    }
    for row in fields {
        grid.row(out, row, source.clone())?;
    }
    grid.finish(out)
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

    fn written(text: &str, html: bool, scripts: bool) -> String {
        let mut out = builder();
        cell(&mut out, text, Form { html, scripts }).unwrap();
        out.doc.content
    }

    #[test]
    fn a_cell_shows_every_sign_that_would_mean_something_else_in_a_table() {
        let signs = [
            "\\", "|", "<", "&", ">", "\r", "\n", "a", "lt;", "/", " ", "5", "é", "漢",
        ];
        let mut texts = vec![String::new()];
        for from in 0..2955 {
            // All texts of up to four of these signs.
            texts.extend(signs.map(|sign| format!("{}{sign}", texts[from])));
        }
        for text in texts {
            let lines = text.replace("\r\n", "\n").replace('\r', "\n");
            // A sign that can be markup is written as a reference, and no other sign is.
            let mut shown = String::new();
            for (i, c) in lines.char_indices() {
                let next = lines[i + c.len_utf8()..].chars().next();
                match c {
                    '<' if next.is_some_and(|c| c.is_ascii_alphabetic() || c == '/') => {
                        shown.push_str("&lt;");
                    }
                    '&' if lines[i + 1..]
                        .trim_start_matches(|c: char| c.is_ascii_alphanumeric())
                        .starts_with(';')
                        && next != Some(';')
                        || c == '&' && lines[i + 1..].starts_with("lt") =>
                    {
                        shown.push_str("&amp;");
                    }
                    _ => shown.push(c),
                }
            }
            assert_eq!(
                written(&text, true, false),
                shown.replace('\n', "<br> "),
                "{text:?}"
            );
            let bars = shown.replace('\\', "\\\\").replace('|', "\\|");
            assert_eq!(
                written(&text, false, false),
                bars.replace('\n', "<br>"),
                "{text:?}"
            );
        }
    }

    #[test]
    fn marks_of_raised_text_become_tags_in_the_cell_and_are_no_part_of_its_value() {
        let [up, end, down, last] = SCRIPTS;
        let text = format!("10{up}3{end}/µL, H{down}2{last}O < 5 & <b>");
        let tags = "10<sup>3</sup>/µL, H<sub>2</sub>O < 5 & &lt;b>";
        assert_eq!(written(&text, true, true), tags);
        assert_eq!(written(&text, false, true), tags);
        // Elsewhere they are signs like any other.
        assert_eq!(written(&text, false, false), text.replace("<b>", "&lt;b>"));

        let fields = [vec![format!("m{up}2{end}"), "b".into()], vec!["1".into(); 2]];
        for merges in [vec![], vec![merge(1, 2, 2, 1)]] {
            let mut out = builder();
            out.include_table_cells = true;
            let fields = match merges.is_empty() {
                true => fields.to_vec(),
                false => vec![fields[0].clone(), vec!["1".into()]],
            };
            scripted_grid(&mut out, &fields, merges, Source::Page { page: 1 }).unwrap();
            assert!(out.doc.content.contains("m<sup>2</sup>"));
            assert_eq!(out.doc.tables[0].headers, ["m2", "b"]);
            assert_eq!(out.doc.tables[0].cells.as_ref().unwrap()[0].text, "m2");
        }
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
