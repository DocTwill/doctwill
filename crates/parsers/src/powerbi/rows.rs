//! Validate a complete column before publishing any of its rows. Store
//! run lengths and data IDs in one anonymous spool per table, then merge
//! the columns with small read-ahead buffers. No materialized cell matrix.
use super::{
    dictionary::Values,
    segments::bad,
    storage::{Column, Map, Plan, Table},
    *,
};
use doctwill_core::TableCell;
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};

const VERSION: &str = "Stored Power BI rows were omitted because the backup does not declare BackupRestoreSyncVersion 140.";
const PERMISSIONS: &str = "The model has row or object permissions. Stored rows are read as saved, without applying those permissions.";

struct Cursor {
    name: String,
    at: u64,
    end: u64,
    buffer: Vec<u8>,
    pos: usize,
    count: usize,
    id: u32,
    values: Values,
}

impl Cursor {
    fn read(&mut self, file: &mut Spool, mut dst: &mut [u8]) -> Result<()> {
        while !dst.is_empty() {
            if self.pos == self.buffer.len() {
                if self.at >= self.end {
                    return Err(bad());
                }
                file.seek(SeekFrom::Start(self.at))?;
                let n = (self.end - self.at).min(8192) as usize;
                self.buffer.resize(n, 0);
                file.read_exact(&mut self.buffer)?;
                self.pos = 0;
                self.at += n as u64;
            }
            let n = dst.len().min(self.buffer.len() - self.pos);
            dst[..n].copy_from_slice(&self.buffer[self.pos..self.pos + n]);
            self.pos += n;
            dst = &mut dst[n..];
        }
        Ok(())
    }

    fn next(&mut self, file: &mut Spool) -> Result<Option<String>> {
        if self.count == 0 {
            let mut header = [0; 8];
            self.read(file, &mut header)?;
            self.count = segments::word(&header, 0)? as usize;
            self.id = segments::word(&header, 4)?;
            if self.count == 0 {
                return Err(bad());
            }
        }
        self.count -= 1;
        Ok(self.values.value(self.id)?.map(|s| s.into_owned()))
    }
}

fn write_column(
    files: &mut backup::Directory,
    col: &Column,
    map: Map,
    writer: &mut BufWriter<Spool>,
    budget: &mut usize,
) -> Result<Values> {
    let stored = col.stored.as_ref().ok_or_else(bad)?;
    let values = Values::new(
        col.ty,
        stored.encoding,
        stored
            .dictionary
            .as_ref()
            .map(|part| files.bytes(part))
            .transpose()?
            .as_deref(),
        map.rows,
    )?;
    let data = files.bytes(&stored.data)?;
    let meta = files.bytes(&stored.meta)?;
    let mut write_run = |id: u32, count: u32| -> Result<()> {
        // A failed column also consumes its writes. Never refund on seek.
        *budget = budget
            .checked_sub(8)
            .ok_or(Error::Limit("max_archive_bytes", 0))?;
        writer.write_all(&count.to_le_bytes())?;
        writer.write_all(&id.to_le_bytes())?;
        Ok(())
    };
    let mut run = None;
    segments::visit(&data, &meta, map, |id, count| {
        let count = u32::try_from(count).map_err(invalid)?;
        if let Some((previous, n)) = run {
            if previous == id
                && let Some(total) = count.checked_add(n)
            {
                run = Some((id, total));
                return Ok(());
            }
            write_run(previous, n)?;
        }
        // Validate the whole column before making its first row available.
        values.value(id)?;
        run = Some((id, count));
        Ok(())
    })?;
    if let Some((id, count)) = run {
        write_run(id, count)?;
    }
    Ok(values)
}

/// What to say when the name of a table selects none, or no name selects one of several. Only
/// names of visible tables are told, those that resemble the wanted one first.
fn choice(plan: &Plan, wanted: Option<&str>) -> String {
    let readable = plan.tables.values().filter(|t| !t.columns.is_empty());
    let mut names: Vec<&str> = readable.map(|t| t.name.as_str()).collect();
    if let Some(wanted) = wanted {
        let wanted = wanted.to_lowercase();
        names.sort_by_key(|name| {
            let name = name.to_lowercase();
            !(name.contains(&wanted) || wanted.contains(&name))
        });
    }
    let start = match wanted {
        Some(wanted) => format!("No visible table is named '{}'.", brief(wanted)),
        None if names.is_empty() => String::new(),
        None => "Choose one of the visible tables by name.".into(),
    };
    let tables = match names.len() {
        0 => "The model has no visible table with stored rows.".into(),
        count => {
            let shown: Vec<_> = names.iter().take(20).map(|name| brief(name)).collect();
            let more = match count - shown.len() {
                0 => String::new(),
                more => format!(" and {more} more"),
            };
            format!("Visible tables: {}{more}.", shown.join(", "))
        }
    };
    [start, tables].join(" ").trim_start().to_owned()
}

/// Stored rows, with the header first and nulls represented explicitly.
pub struct ModelRows {
    file: Spool,
    columns: Vec<Cursor>,
    header: bool,
    remaining: usize,
    max_row: usize,
    pub warnings: Vec<String>,
}

impl ModelRows {
    fn prepare(
        files: &mut backup::Directory,
        table: &Table,
        map: Map,
        limits: Limits,
        budget: &mut usize,
    ) -> Result<Self> {
        let mut writer = BufWriter::new(spool()?);
        let mut columns = Vec::new();
        let mut warnings = Vec::new();
        for col in &table.columns {
            doctwill_core::cancel::check()?;
            let start = writer.stream_position()?;
            match write_column(files, col, map, &mut writer, budget) {
                Ok(values) => columns.push(Cursor {
                    name: col.name.clone(),
                    at: start,
                    end: writer.stream_position()?,
                    buffer: Vec::new(),
                    pos: 0,
                    count: 0,
                    id: 0,
                    values,
                }),
                Err(e @ (Error::Invalid(_) | Error::Limit("max_archive_bytes", _))) => {
                    writer.seek(SeekFrom::Start(start))?;
                    if warnings.len() < 100 {
                        let reason = if matches!(e, Error::Limit(..)) {
                            "the row spool would exceed max_archive_bytes"
                        } else {
                            "the data or encoding could not be verified"
                        };
                        warnings.push(format!(
                            "Stored column {}[{}] was omitted because {reason}.",
                            table.name, col.name
                        ));
                    }
                }
                Err(e) => return Err(e),
            }
        }
        writer.flush()?;
        Ok(Self {
            file: writer.into_inner().map_err(|e| e.into_error())?,
            columns,
            header: true,
            remaining: map.rows,
            max_row: limits.max_output_bytes,
            warnings,
        })
    }

    fn row(&mut self) -> Result<Option<Vec<Option<String>>>> {
        doctwill_core::cancel::check()?;
        if self.header {
            self.header = false;
            return Ok(Some(
                self.columns.iter().map(|c| Some(c.name.clone())).collect(),
            ));
        }
        if self.remaining == 0 {
            return Ok(None);
        }
        self.remaining -= 1;
        let mut bytes = 0;
        let mut fields = Vec::with_capacity(self.columns.len());
        for column in &mut self.columns {
            let cell = column.next(&mut self.file)?;
            bytes += cell.as_ref().map_or(0, String::len);
            if bytes > self.max_row {
                return Err(Error::Limit("max_output_bytes", self.max_row));
            }
            fields.push(cell);
        }
        Ok(Some(fields))
    }

    /// A single eligible table needs no selector. Never substitute one
    /// table for another when the requested name is absent or hidden.
    pub fn open(data: &[u8], table: Option<&str>, limits: Limits) -> Result<Self> {
        doctwill_core::reading("Power BI stored rows", || {
            if data.len() > limits.max_input_bytes {
                return Err(Error::Limit("max_input_bytes", limits.max_input_bytes));
            }
            let mut package = Package::open(data, limits)?;
            let (mut schema, mut plan) = binary::read(&mut package, table)?;
            if !plan.directory.rows_supported {
                return Err(invalid(VERSION));
            }
            let mut matches = plan
                .tables
                .values()
                .filter(|t| !t.columns.is_empty() && table.is_none_or(|name| name == t.name));
            let (Some(t), None) = (matches.next(), matches.next()) else {
                return Err(Error::Option(choice(&plan, table)));
            };
            let map = t
                .map
                .ok_or_else(|| invalid("the Power BI table has no verified import partition"))?;
            let mut reader = Self::prepare(
                &mut plan.directory,
                t,
                map,
                limits,
                &mut package.remaining.max_archive_bytes,
            )?;
            if reader.columns.is_empty() {
                return Err(invalid(
                    reader
                        .warnings
                        .first()
                        .map(String::as_str)
                        .unwrap_or("the Power BI table has no verified columns"),
                ));
            }
            if plan.permissions {
                reader.warnings.insert(0, PERMISSIONS.to_owned());
            }
            // Rows are the one view without the model. Use the same visibility and
            // redaction pass that writes the model, never names from the raw catalogue.
            // An unreadable model description must not prevent a row stream.
            let count = || -> Result<Option<String>> {
                let mut out = Builder::new(
                    std::path::Path::new("model.pbix"),
                    Format::Pbix,
                    &[],
                    limits,
                )?;
                if package.has("DataMashup") {
                    let _ = mashup::attach(&mut out, &mut package, &mut schema);
                }
                model::read(&mut out, &schema)?;
                let Some(model) = out.doc.metadata.fields.get("powerbi_model") else {
                    return Ok(None);
                };
                let count = |key: &str| model[key].as_u64().unwrap_or_default() as usize;
                let omitted = doctwill_core::Programs {
                    queries: count("query_count"),
                    measures: count("measure_count"),
                    ..Default::default()
                };
                Ok(omitted.notice())
            };
            if let Ok(Ok(Some(note))) = doctwill_core::quietly(count) {
                reader.warnings.push(note);
            }
            Ok(reader)
        })
    }
}
impl Iterator for ModelRows {
    type Item = Result<Vec<Option<String>>>;
    fn next(&mut self) -> Option<Self::Item> {
        let result = doctwill_core::reading("Power BI row", || self.row());
        if result.is_err() {
            self.remaining = 0;
            self.header = false;
        }
        result.transpose()
    }
}

pub(super) fn render(
    out: &mut Builder,
    mut plan: Plan,
    ingest: bool,
    mut budget: usize,
) -> Result<()> {
    if plan.permissions {
        out.field("powerbi_permissions", true);
        out.warn(PERMISSIONS.into());
    }
    if !plan.directory.rows_supported {
        incomplete(out, VERSION);
    }
    let mut left = out.limits.max_cells;
    // Keep counts by the visible catalogue name. Display order can differ.
    let mut counts = BTreeMap::new();
    for table in plan.tables.values() {
        let read = counts
            .entry(table.name.as_str())
            .or_insert((table.total, 0usize));
        if !plan.directory.rows_supported
            || table.columns.is_empty()
            || table.total == Some(0)
            || (ingest && table.calculated)
        {
            continue;
        }
        let Some(map) = table.map else {
            for column in &table.columns {
                incomplete(
                    out,
                    &format!(
                        "Stored column {}[{}] in the binary model was omitted (no verified import partition).",
                        table.name, column.name
                    ),
                );
            }
            continue;
        };
        let mut emitted = 0;
        if left > 0 && out.doc.blocks.len() < out.limits.max_blocks {
            let mut stream =
                ModelRows::prepare(&mut plan.directory, table, map, out.limits, &mut budget)?;
            for warning in &stream.warnings {
                incomplete(out, warning);
            }
            let width = stream.columns.len();
            if width > 0 && left >= width && out.doc.blocks.len() + 2 <= out.limits.max_blocks {
                let heading = marks::own("# ") + "Stored data · " + &table.name;
                if heading.len() + 2
                    > out
                        .limits
                        .max_output_bytes
                        .saturating_sub(out.doc.content.len())
                {
                    incomplete(
                        out,
                        &format!(
                            "{} has {} stored rows. All rows omitted at max_output_bytes.",
                            table.name, map.rows
                        ),
                    );
                    continue;
                }
                out.prose(&heading, Kind::Heading, Source::Document, Some(1))?;
                let source = Source::Sheet {
                    sheet: table.name.clone(),
                    row: None,
                };
                let start = out.doc.blocks.len();
                let mut cells = out.include_table_cells.then(Vec::new);
                let headers = stream
                    .columns
                    .iter()
                    .map(|c| c.name.clone())
                    .collect::<Vec<_>>();
                let mut row = 0;
                // Row zero is the header, outside the ingestion row budget.
                while left >= width
                    && out.doc.blocks.len() < out.limits.max_blocks
                    && (!ingest || row <= 1000)
                {
                    let fields = match stream.next() {
                        Some(Ok(fields)) => fields,
                        Some(Err(Error::Limit("max_output_bytes", _))) | None => break,
                        Some(Err(e)) => return Err(e),
                    };
                    let at = out.doc.content.len();
                    let result = doctwill_renderers::table_row(
                        out,
                        fields.iter().map(|s| s.as_deref().unwrap_or("")),
                        width,
                        row == 0,
                        Source::Sheet {
                            sheet: table.name.clone(),
                            row: Some(row + 1),
                        },
                    );
                    if let Err(Error::Limit(..)) = result {
                        out.doc.content.truncate(at);
                        break;
                    }
                    result?;
                    row += 1;
                    left -= width;
                    if let Some(cells) = &mut cells {
                        for (i, value) in fields.into_iter().enumerate() {
                            if let Some(value) = value {
                                cells.push(TableCell::single(row, i + 1, &value));
                            }
                        }
                    }
                }
                if row > 0 {
                    emitted = row - 1;
                    out.doc.tables.push(doctwill_core::Table {
                        source,
                        start_block: start,
                        end_block: out.doc.blocks.len(),
                        rows: row,
                        columns: width,
                        headers,
                        header_rows: vec![1],
                        header_table: None,
                        merges: Vec::new(),
                        range: None,
                        cells,
                        parent_cell: None,
                    });
                }
            }
        }
        read.1 = emitted;
        if emitted < map.rows {
            incomplete(
                out,
                &format!(
                    "{} has {} stored rows. {} rows omitted. Use Loader.rows() for the full table.",
                    table.name,
                    map.rows,
                    map.rows - emitted
                ),
            );
        }
    }
    if let Some(tables) = out
        .doc
        .metadata
        .fields
        .get_mut("powerbi_model")
        .and_then(|m| m["tables"].as_array_mut())
    {
        for table in tables {
            if let Some((total, read)) = table["name"].as_str().and_then(|name| counts.get(name)) {
                if let Some(total) = total {
                    table["row_count"] = (*total).into();
                }
                table["rows_read"] = (*read).into();
            }
        }
    }
    Ok(())
}
