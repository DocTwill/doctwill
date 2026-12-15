use csv::{ReaderBuilder, StringRecord};
use doctwill_core::{Builder, Error, Format, Kind, Options, Result, Source, invalid};
use doctwill_renderers::table_row;
use std::io::{BufRead, BufReader, Read};

fn reader<R: Read>(source: R, delimiter: u8, tsv: bool) -> csv::Reader<R> {
    ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .delimiter(delimiter)
        .quoting(!tsv)
        .from_reader(source)
}

// Score consistency across complete records, keeping quoted separators out of the count.
fn detect(sample: &[u8]) -> u8 {
    let mut best = (0, 0);
    let mut chosen = b',';
    for delimiter in *b",;\t|" {
        let mut sizes = std::collections::BTreeMap::new();
        for row in reader(sample, delimiter, false)
            .byte_records()
            .take(32)
            .flatten()
        {
            if row.len() > 1 {
                *sizes.entry(row.len()).or_insert(0) += 1;
            }
        }
        if let Some(score) = sizes.into_iter().map(|(width, count)| (count, width)).max()
            && score > best
        {
            best = score;
            chosen = delimiter;
        }
    }
    chosen
}

/// Forward-only reader. The sniffing sample stays in the buffered reader.
pub struct Rows<R: Read> {
    input: csv::Reader<BufReader<R>>,
    pub delimiter: u8,
    cells: usize,
    max_cells: usize,
}
impl<R: Read> Rows<R> {
    pub fn new(source: R, format: Format, options: Options) -> Result<Self> {
        if !matches!(format, Format::Csv | Format::Tsv) {
            return Err(Error::Unsupported(
                "row streaming requires CSV or TSV".into(),
            ));
        }
        let mut input = BufReader::with_capacity(65536, source);
        let tsv = format == Format::Tsv;
        let delimiter = if tsv {
            b'\t'
        } else if let Some(d) = options.delimiter {
            if !d.is_ascii() || matches!(d, 0 | b'\n' | b'\r' | b'"') {
                return Err(Error::Option("expected a single ASCII delimiter".into()));
            }
            d
        } else {
            detect(input.fill_buf()?)
        };
        Ok(Self {
            input: reader(input, delimiter, tsv),
            delimiter,
            cells: 0,
            max_cells: options.limits.max_cells,
        })
    }
    pub fn read(&mut self, record: &mut StringRecord) -> Result<bool> {
        let more = self.input.read_record(record).map_err(invalid)?;
        self.cells = self.cells.saturating_add(record.len());
        if self.cells > self.max_cells {
            return Err(Error::Limit("max_cells", self.max_cells));
        }
        Ok(more)
    }
}
impl<R: Read> Iterator for Rows<R> {
    type Item = Result<Vec<String>>;
    fn next(&mut self) -> Option<Self::Item> {
        let mut record = StringRecord::new();
        match self.read(&mut record) {
            Ok(true) => Some(Ok(record.iter().map(str::to_owned).collect())),
            Ok(false) => None,
            Err(e) => Some(Err(e)),
        }
    }
}

pub fn delimited(out: &mut Builder, bytes: &[u8], options: Options) -> Result<()> {
    let format = out.doc.metadata.format;
    let mut rows = Rows::new(bytes, format, options)?;
    let delimiter = rows.delimiter;
    out.field("delimiter", (delimiter as char).to_string());
    // First pass finds the true width, even when a late row is wider than the header.
    // Only one row is live. The second pass writes straight into the Markdown buffer.
    let mut record = StringRecord::new();
    let mut width = 0;
    let mut count = 0usize;
    while rows.read(&mut record)? {
        width = width.max(record.len());
        count += 1;
        if count > out.limits.max_blocks {
            return Err(Error::Limit("max_blocks", out.limits.max_blocks));
        }
    }
    if count.saturating_mul(width) > out.limits.max_cells {
        return Err(Error::Limit("max_cells", out.limits.max_cells));
    }
    let mut rows = Rows::new(
        bytes,
        format,
        Options {
            delimiter: Some(delimiter),
            ..options
        },
    )?;
    let mut headers = vec![];
    let mut cells = options.include_table_cells.then(Vec::new);
    let mut row = 0;
    while rows.read(&mut record)? {
        row += 1;
        if row == 1 {
            headers = record.iter().map(str::to_owned).collect();
        }
        if let Some(cells) = &mut cells {
            for (c, value) in record.iter().enumerate().filter(|(_, v)| !v.is_empty()) {
                cells.push(doctwill_core::TableCell::single(row, c + 1, value));
            }
        }
        table_row(out, record.iter(), width, row == 1, Source::Row { row })?;
    }
    if count > 0 {
        out.doc.tables.push(doctwill_core::Table {
            source: Source::Document,
            parent_cell: None,
            start_block: 0,
            end_block: count,
            rows: count,
            columns: width,
            headers,
            merges: vec![],
            cells,
            range: None,
        });
    }
    out.field("row_count", count);
    out.field("column_count", width);
    Ok(())
}

pub fn json(out: &mut Builder, text: &str, strict: bool) -> Result<()> {
    if out.doc.metadata.format == Format::Json {
        let value: serde_json::Value = serde_json::from_str(text).map_err(invalid)?;
        out.field(
            "item_count",
            match &value {
                serde_json::Value::Array(a) => a.len(),
                serde_json::Value::Object(m) => m.len(),
                _ => 1,
            },
        );
        // Keep the original pretty-printed array byte-for-byte, while giving
        // each object a parseable span and its one-based source position.
        if let Some(items) = value.as_array()
            && !items.is_empty()
            && items.iter().all(serde_json::Value::is_object)
        {
            out.append("```json\n[\n")?;
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.append(",\n")?;
                }
                out.append("  ")?;
                let start = out.start_block()?;
                let object = serde_json::to_string_pretty(item).map_err(invalid)?;
                for (line, body) in object.lines().enumerate() {
                    if line > 0 {
                        out.append("\n  ")?;
                    }
                    out.append(body)?;
                }
                out.finish_block(
                    start,
                    Kind::Record,
                    Source::Element { element: index + 1 },
                    None,
                )?;
            }
            out.append("\n]\n```")?;
            out.field("record_count", items.len());
            return Ok(());
        }
        out.block(
            &format!(
                "```json\n{}\n```",
                serde_json::to_string_pretty(&value).map_err(invalid)?
            ),
            Kind::Record,
            Source::Document,
            None,
        )?;
    } else {
        let mut count = 0;
        for (i, line) in text.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            // Validate without constructing a tree or changing numeric precision.
            if let Err(error) = serde_json::from_str::<serde::de::IgnoredAny>(line) {
                let message = format!("JSONL line {}: {error}", i + 1);
                if strict {
                    return Err(invalid(message));
                }
                out.warn(message);
                continue;
            }
            let first = i + 1;
            out.block(
                line,
                Kind::Record,
                Source::Lines { first, last: first },
                None,
            )?;
            count += 1;
        }
        out.field("record_count", count as u64);
    }
    Ok(())
}

/// Forward-only JSON Lines reader. A bad record carries its physical line number.
/// The caller can continue after an individual parse error.
pub struct Records<R: Read> {
    lines: std::io::Lines<BufReader<R>>,
    line: usize,
}

impl<R: Read> Records<R> {
    pub fn new(reader: R) -> Self {
        Self {
            lines: BufReader::new(reader).lines(),
            line: 0,
        }
    }
}

impl<R: Read> Iterator for Records<R> {
    type Item = Result<(usize, serde_json::Value)>;
    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let raw = self.lines.next()?;
            self.line += 1;
            let line = match raw {
                Ok(v) => v,
                Err(e) => return Some(Err(e.into())),
            };
            let text = if self.line == 1 {
                line.trim_start_matches('\u{feff}')
            } else {
                &line
            };
            if text.trim().is_empty() {
                continue;
            }
            return Some(
                serde_json::from_str(text)
                    .map(|value| (self.line, value))
                    .map_err(|e| invalid(format!("JSONL line {}: {e}", self.line))),
            );
        }
    }
}
