//! Tables of a tagged PDF whose cells take several rows or columns.
//!
//! The tags state the merged cells. The Markdown of the page cannot show them, so its pipe table
//! has an empty cell for each place that a merged cell covers. Draw such a table as every other
//! table with merged cells, with the text that the page has by then.
use super::{
    compose::{Body, Part},
    crowded::Printed,
    titled,
};
use doctwill_core::{
    Builder, Document, Error, Format, Kind, Limits, Merge, Result, Source, Table, TableCell, marks,
    scripts,
};
use doctwill_pdf::{PdfDocument, structure::TableShape};
use std::path::Path;

pub(super) struct Tables(Vec<TableShape>);

impl Tables {
    pub fn of(pdf: &PdfDocument, page: usize) -> Self {
        Self(pdf.take_table_shapes(page))
    }

    /// These tables and others that the text of the page got later.
    pub fn with(mut self, others: Vec<TableShape>) -> Self {
        self.0.extend(others);
        self
    }

    /// Gives the tables that a composed page has from the first view their merged cells.
    pub fn give(&mut self, parts: &mut [Part]) {
        for part in parts {
            if let Body::Table(rows, merges) = &mut part.body
                && merges.is_empty()
                && let Some((own, _)) = self.take(rows)
            {
                *merges = own;
            }
        }
    }

    /// Leaves out a pipe table that is written as lines.
    pub fn pass(&mut self, text: &str) {
        if !self.0.is_empty() {
            let rows = fields(text);
            let at = self.0.iter().position(|shape| fits(shape, &rows));
            at.map(|at| self.0.remove(at));
        }
    }

    /// Draws a pipe table when its tags or the alignment of pairs reveal its columns.
    pub fn draw(
        &mut self,
        out: &mut Builder,
        rows: Option<Vec<Vec<String>>>,
        page: usize,
        printed: &Printed,
    ) -> Result<bool> {
        let Some(mut rows) = rows else {
            return Ok(false);
        };
        let mut shape = self.take(&rows);
        let strip = match shape.as_mut() {
            Some((merges, head)) => {
                let title = printed.strip(&mut rows, merges);
                if title.is_some() {
                    *head = head.saturating_sub(1);
                }
                title
            }
            None => printed.strip(&mut rows, &mut Vec::new()),
        };
        // A table recovered from the text can already have a shape,
        // but no declared spans or header rows.
        let ordinary = shape
            .as_ref()
            .is_none_or(|(merges, header)| merges.is_empty() && *header == 0);
        // The initial reading can put the title in the same cell as the
        // first period. The printed edges separate them before measuring
        // the title, just as they do on a composed page.
        if ordinary
            && let Some([empty, label, ..]) = rows.first().map(Vec::as_slice)
            && empty.is_empty()
            && label.split_whitespace().nth(2).is_some()
            && label
                .split_whitespace()
                .next_back()
                .is_some_and(super::several::period)
        {
            printed.part(&mut rows, &mut Vec::new());
        }
        let sparse = shape.is_none() && printed.sparse(&mut rows, &mut Vec::new());
        let compound = ordinary && printed.compound_names(&mut rows);
        let caption = strip.or_else(|| ordinary.then(|| printed.centered(&mut rows)).flatten());
        if let Some(title) = &caption {
            out.prose(title, Kind::Caption, Source::Page { page }, None)?;
        }
        let prefix = ordinary.then(|| printed.descriptions(&mut rows)).flatten();
        if let Some((first, _)) = &prefix {
            doctwill_renderers::grid(out, first, vec![], Source::Page { page })?;
        }
        // Some tags describe a group as a single cell, including its
        // subheadings. Never override explicit spans or a declared header.
        if shape.is_none() {
            let start = titled::captioned(&rows);
            if let Some(fields) = paired_columns(&rows[start..]) {
                let source = Source::Page { page };
                if let Some(title) = titled::lift(&mut rows, &mut Vec::new()) {
                    out.prose(&title, Kind::Caption, source.clone(), None)?;
                }
                doctwill_renderers::headed_grid(out, &fields, vec![], source, 1)?;
                return Ok(true);
            }
        }
        let (mut merges, header) = if let Some((mut merges, header)) = shape {
            printed.sparse(&mut rows, &mut merges);
            printed.part(&mut rows, &mut merges);
            (merges, header)
        } else {
            let mut merges = vec![];
            let wrapped = printed.wrapped(&mut rows, &merges);
            if !printed.paired(&mut rows, &mut merges)
                && !wrapped
                && !compound
                && !sparse
                && prefix.is_none()
                && caption.is_none()
            {
                return Ok(false);
            }
            (merges, 0)
        };
        let source = Source::Page { page };
        let all = rows.len();
        if let Some(caption) = titled::lift(&mut rows, &mut merges) {
            out.prose(&caption, Kind::Caption, source.clone(), None)?;
        }
        let header = header.saturating_sub(all - rows.len());
        doctwill_renderers::headed_grid(out, &rows, merges, source, header)?;
        Ok(true)
    }

    /// The merged cells of a table with these rows, and how many of them are its header.
    pub fn take(&mut self, rows: &[Vec<String>]) -> Option<(Vec<Merge>, usize)> {
        let at = self.0.iter().position(|shape| fits(shape, rows))?;
        let shape = self.0.remove(at);
        let merges = shape.merges.iter();
        let merges = merges.map(|&[row, column, rows, columns]| Merge {
            row: row + 1,
            column: column + 1,
            rowspan: rows,
            colspan: columns,
        });
        // A table of header cells only tells nothing about its rows.
        let header = shape.header_rows.checked_rem(shape.rows).unwrap_or(0);
        Some((merges.collect(), header))
    }
}

/// Repeated, separately padded labels under distinct groups, with a
/// matching pair of measurements below. A single dash in a pair is a
/// missing value. A range or a wrapped phrase is not a pair.
fn paired_columns(rows: &[Vec<String>]) -> Option<Vec<Vec<String>>> {
    let [groups, labels, _, _, ..] = rows else {
        return None;
    };
    let width = groups.len();
    if !(3..=64).contains(&width)
        || rows.len() * width > 25_000
        || rows.iter().any(|r| r.len() != width)
        || !groups[0].is_empty()
        || groups[1..].iter().any(String::is_empty)
        || labels[0].is_empty()
    {
        return None;
    }
    fn pair(s: &str) -> Option<(&str, &str)> {
        let (a, b) = s.split_once(char::is_whitespace)?;
        let b = b.trim_start();
        (!a.is_empty() && !b.is_empty() && !b.contains(char::is_whitespace)).then_some((a, b))
    }
    let mut header = vec![labels[0].clone()];
    let mut previous = None;
    let mut repeated = false;
    for (group, label) in groups[1..].iter().zip(&labels[1..]) {
        let (a, b) = pair(label)?;
        if a == b
            || !label.contains("  ")
            || !a.contains(char::is_alphabetic)
            || !b.contains(char::is_alphabetic)
        {
            return None;
        }
        header.extend([format!("{group} / {a}"), format!("{group} / {b}")]);
        repeated |= previous == Some((a, b));
        previous = Some((a, b));
    }
    if !repeated {
        return None;
    }
    let mut fields = vec![header];
    let mut records = 0;
    // Preserve a padded reading verbatim, including zeros on either
    // side of an uncertainty sign.
    let amount = |s: &str| {
        !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) || crate::ruled::subrows::amount(s)
    };
    let value = |s: &str| {
        matches!(s, "-" | "–" | "—" | "−")
            || amount(s)
            || s.split_once('±')
                .is_some_and(|(a, b)| amount(a) && amount(b))
    };
    for row in &rows[2..] {
        let mut line = vec![row[0].clone()];
        let mut padded = false;
        for cell in &row[1..] {
            if cell.is_empty() || cell.chars().all(char::is_alphabetic) {
                line.extend([cell.clone(), String::new()]);
                continue;
            }
            let (a, b) = pair(cell)?;
            if !value(a) || !value(b) {
                return None;
            }
            padded |= cell.contains("  ");
            line.extend([a.to_owned(), b.to_owned()]);
        }
        if row[1..].iter().any(|s| !s.is_empty()) {
            if !padded {
                return None;
            }
            records += 1;
        }
        fields.push(line);
    }
    (records >= 2).then_some(fields)
}

/// Record grids written as one block after the last pass that edits the
/// page text. Keep that block and its byte offsets intact for citations.
pub(super) fn register(out: &mut Builder) -> Result<()> {
    let doc = &mut out.doc;
    let mut found = Vec::new();
    let mut existing = doc.tables.iter().peekable();
    for (at, block) in doc.blocks.iter().enumerate() {
        if block.kind != Kind::Table || block.reading.is_some() {
            continue;
        }
        while existing.next_if(|t| t.end_block <= at).is_some() {}
        if existing.peek().is_some_and(|t| t.start_block <= at) {
            continue;
        }
        let Some(text) = doc.plain_text(at) else {
            continue;
        };
        let Some((rows, columns)) = dimensions(&text) else {
            continue;
        };
        if rows.saturating_mul(columns) > out.limits.max_cells {
            return Err(Error::Limit("max_cells", out.limits.max_cells));
        }
        let mut header = doctwill_renderers::Header::default();
        let mut values = out.include_table_cells.then(Vec::new);
        let mut sample = Vec::new();
        for (i, line) in text.lines().enumerate().filter(|(i, _)| *i != 1) {
            let row = i.max(1);
            if values.is_none() && row > doctwill_renderers::Header::ROWS {
                break;
            }
            let mut fields = cells(line);
            for (c, field) in fields.iter_mut().enumerate() {
                let plain = scripts::plain_of(field);
                let words = marks::unlinked(&plain);
                if let Some(values) = &mut values
                    && !words.is_empty()
                {
                    values.push(TableCell::single(row, c + 1, &words));
                }
                if words.as_ref() != field {
                    *field = words.into_owned();
                }
            }
            if row <= doctwill_renderers::Header::ROWS {
                header.row(fields.iter().map(String::as_str));
                sample.push(fields);
            }
        }
        let (headers, header_rows) = header.read(&[], 0, None);
        let mut table = Table {
            source: block.source.clone(),
            start_block: at,
            end_block: at + 1,
            rows,
            columns,
            headers,
            header_rows,
            header_table: None,
            cells: values,
            merges: Vec::new(),
            range: None,
            parent_cell: None,
        };
        refine(&mut table, &sample);
        found.push(table);
    }
    if found.is_empty() {
        return Ok(());
    }
    // Ruled continuations already refer to the original table list.
    if let Some(links) = doc.metadata.fields.get_mut("table_continuations")
        && let Some(links) = links.as_array_mut()
    {
        for link in links {
            for key in ["table", "previous"] {
                if let Some(i) = link[key].as_u64().map(|i| i as usize)
                    && let Some(table) = doc.tables.get(i)
                {
                    let earlier = found.partition_point(|t| t.start_block < table.start_block);
                    link[key] = (i + earlier).into();
                }
            }
        }
    }
    doc.tables.extend(found);
    doc.tables.sort_by_key(|t| t.start_block);
    Ok(())
}

/// Only accept rectangular, framed rows with a full rule under the first.
/// Count separators before allocating cells. An escaped pipe is data.
fn dimensions(text: &str) -> Option<(usize, usize)> {
    let rule = text.lines().nth(1)?.trim();
    let rule = rule.strip_prefix('|')?.strip_suffix('|')?;
    let mut columns = 0;
    for cell in rule.split('|') {
        let dash = cell.trim();
        if dash.len() < 3 || !dash.bytes().all(|b| b == b'-') {
            return None;
        }
        columns += 1;
    }
    let mut lines = 0;
    for line in text.lines() {
        let row = line.trim().strip_prefix('|')?.strip_suffix('|')?;
        if row.ends_with('\\')
            || row.matches('|').count() - row.matches("\\|").count() + 1 != columns
        {
            return None;
        }
        lines += 1;
    }
    (columns >= 2 && lines >= 3).then_some((lines - 1, columns))
}

/// A table that a page shows only in its Markdown, below its caption in a document of its own. Its
/// passages are then cut like those of every other table. Markdown puts the first row above a rule,
/// whether it names the columns or not, and here its rows are looked at.
pub fn page_table(text: &str, caption: Option<&str>) -> Result<Document> {
    let mut out = Builder::new(Path::new(""), Format::Pdf, &[], Limits::default())?;
    let source = Source::Page { page: 1 };
    if let Some(caption) = caption {
        out.block(caption, Kind::Caption, source.clone(), None)?;
    }
    // By now its raised and lowered text has tags.
    let rows = fields(&scripts::untagged(text));
    doctwill_renderers::grid(&mut out, &rows, Vec::new(), source)?;
    if let Some(table) = out.doc.tables.last_mut() {
        refine(table, &rows);
    }
    Ok(out.doc)
}

fn refine(table: &mut Table, rows: &[Vec<String>]) {
    if table.header_rows.len() > 1 {
        let (names, last) = tiers(rows, &table.header_rows, table.columns);
        let plain = |name: &String| scripts::plain(name).into_owned();
        table.headers = names.iter().map(plain).collect();
        table.header_rows.drain(..table.header_rows.len() - last);
    }
}

/// The names of columns with several rows of them, and how many of these rows they take, from the
/// last one up. Where the columns are is a guess from the places of the words, so a name that stands
/// over several columns can be in any of them. It belongs to a column if no other one can be meant:
/// if each has its own name in the row, or if the names below are the same ones again and again,
/// once for each name in the row. Any other row stays a line above the names.
fn tiers(rows: &[Vec<String>], header: &[usize], columns: usize) -> (Vec<String>, usize) {
    let mut names = vec![String::new(); columns];
    let mut sure = 0;
    for &row in header.iter().rev() {
        let row = &rows[row - 1];
        let over: Vec<_> = (0..row.len()).filter(|&c| !row[c].is_empty()).collect();
        let below: Vec<_> = (0..columns).filter(|&c| !names[c].is_empty()).collect();
        let start = runs(&names, &below, &over).unwrap_or(columns);
        let (run, alone): (Vec<_>, Vec<_>) = below.into_iter().partition(|&c| c >= start);
        // A column at the left of all names in the row, such as that of the labels, can have none.
        let first = over.first().copied().unwrap_or(columns);
        if !alone.iter().all(|c| *c < first || over.contains(c)) {
            // What stands over nothing else is the name of its column.
            for c in over.into_iter().filter(|c| !alone.contains(c)) {
                names[c].clone_from(&row[c]);
            }
            break;
        }
        sure += 1;
        let (own, groups) = over.split_at(over.partition_point(|&c| c < start));
        let size = run.len() / groups.len().max(1);
        let reached = run.iter().enumerate().map(|(n, &c)| (groups[n / size], c));
        for (from, c) in own.iter().map(|&c| (c, c)).chain(reached) {
            let name = &row[from];
            names[c] = match names[c].as_str() {
                "" => name.clone(),
                below if below == name => continue,
                below => format!("{name} / {below}"),
            };
        }
    }
    (names, sure)
}

/// The column from which on the names `below` are the same two or more again and again, once for each
/// column of `over` from there on. None of these stands behind its own.
fn runs(names: &[String], below: &[usize], over: &[usize]) -> Option<usize> {
    let repeats = |start: &usize| {
        let over = &over[over.partition_point(|c| c < start)..];
        let run = &below[below.partition_point(|c| c < start)..];
        let size = run.len() / over.len().max(1);
        over.len() > 1
            && size > 1
            && run.len() == size * over.len()
            && (run[size..].iter().zip(run)).all(|(&c, &before)| names[c] == names[before])
            && (over.iter().zip(run.chunks(size))).all(|(c, own)| own.last() >= Some(c))
    };
    below.iter().copied().find(repeats)
}

/// The cells of each row of a table in Markdown. Its second line is the rule below the names. A row
/// further down can look like one, as where `---` stands for each value that nobody measured.
pub(crate) fn fields(text: &str) -> Vec<Vec<String>> {
    let rows = text.lines().enumerate();
    rows.filter(|&(n, line)| n != 1 || !rule(line))
        .map(|(_, line)| cells(line))
        .collect()
}

/// Whether a line is the rule below the names of a table, or looks like it.
pub(crate) fn rule(line: &str) -> bool {
    line.contains("---") && line.trim_matches(['|', '-', ' ']).is_empty()
}

pub(crate) fn cells(line: &str) -> Vec<String> {
    let line = line.trim();
    let line = line.strip_prefix('|').unwrap_or(line);
    let mut cells = vec![String::new()];
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.next_if_eq(&'|').is_some() => cells.last_mut().unwrap().push('|'),
            '|' => cells.push(String::new()),
            _ => cells.last_mut().unwrap().push(c),
        }
    }
    // Behind the last bar.
    if cells.last().is_some_and(|cell| cell.trim().is_empty()) {
        cells.pop();
    }
    cells.iter().map(|cell| cell.trim().to_owned()).collect()
}

/// Whether the merged cells of a table cover empty places only.
fn fits(shape: &TableShape, rows: &[Vec<String>]) -> bool {
    rows.len() == shape.rows
        && rows.iter().all(|row| row.len() == shape.columns)
        && shape.merges.iter().all(|&[row, column, high, wide]| {
            row + high <= shape.rows
                && column + wide <= shape.columns
                && (row..row + high).all(|r| {
                    let mut covered = (column..column + wide).filter(|&c| (r, c) != (row, column));
                    covered.all(|c| rows[r][c].is_empty())
                })
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_rectangular_table_blocks_add_entries_and_continuations_keep_their_targets() {
        let mut out = Builder::new(Path::new(""), Format::Pdf, &[], Limits::default()).unwrap();
        let page = Source::Page { page: 1 };
        let grid = "| Port | Rent |\n|---|---|\n| Bay | 17 |";
        out.block(grid, Kind::Text, page.clone(), None).unwrap();
        for text in [
            "| short | fragment |\n| longer | fragment |",
            "| Label |\n|---|\n| Value |",
            "| Item | Value |\n|---|---|\n| Missing |",
            "| Item | Value |\n|---| |\n| Day | 3 |",
            "| Item | Value |\n|---|---|",
        ] {
            out.block(text, Kind::Table, page.clone(), None).unwrap();
        }
        let first = out.doc.blocks.len();
        out.block(grid, Kind::Table, page, None).unwrap();
        for page in [2, 3] {
            doctwill_renderers::grid(&mut out, &fields(grid), vec![], Source::Page { page })
                .unwrap();
        }
        out.field(
            "table_continuations",
            serde_json::json!([{"table": 1, "previous": 0}]),
        );
        let original = out.doc.content.clone();
        register(&mut out).unwrap();
        register(&mut out).unwrap();
        assert_eq!(out.doc.content, original);
        assert_eq!(out.doc.tables.len(), 3);
        assert_eq!(out.doc.tables[0].start_block, first);
        let links = &out.doc.metadata.fields["table_continuations"];
        assert_eq!(links[0]["table"], 2);
        assert_eq!(links[0]["previous"], 1);
    }
}
