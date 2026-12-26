use crate::data_cut;
use crate::data_tables::Tables;
use crate::room::{self, Limit};
use crate::salvage;
use csv::{ReaderBuilder, StringRecord};
use doctwill_core::{Builder, Error, Format, Kind, Options, Result, Source, invalid};
use std::{
    borrow::Cow,
    io::{BufRead, BufReader, Read},
    mem,
};

fn reader<R: Read>(source: R, delimiter: u8, tsv: bool) -> csv::Reader<R> {
    ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .delimiter(delimiter)
        .quoting(!tsv)
        .from_reader(source)
}

/// Excel writes a leading `sep=<char>` (or `"sep=<char>"`) line on CSV exports
/// to declare the single-byte ASCII delimiter. Returns `(delimiter, bytes_to_skip)`.
fn sep_directive(sample: &[u8]) -> Option<(u8, usize)> {
    let line_end = sample.iter().position(|&b| b == b'\n' || b == b'\r')?;
    let mut skip = line_end + 1;
    if sample[line_end] == b'\r' && sample.get(line_end + 1) == Some(&b'\n') {
        skip += 1;
    }
    let mut line = &sample[..line_end];
    if line.starts_with(b"\xef\xbb\xbf") {
        line = &line[3..];
    }
    if line.len() >= 2 && line.first() == Some(&b'"') && line.last() == Some(&b'"') {
        line = &line[1..line.len() - 1];
    }
    if line.len() == 5 && line[..4].eq_ignore_ascii_case(b"sep=") {
        let sep = line[4];
        if sep.is_ascii() && !matches!(sep, 0 | b'\n' | b'\r' | b'"') {
            return Some((sep, skip));
        }
    }
    None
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
    // The iterator returns owned fields, so the next row can reuse
    // the decoder's byte and field-position buffers.
    record: Option<StringRecord>,
    pub delimiter: u8,
    cells: usize,
    max_cells: usize,
    stopped: bool,
}
impl<R: Read> Rows<R> {
    pub fn new(source: R, format: Format, options: Options) -> Result<Self> {
        doctwill_core::reading("delimited rows", || Self::open(source, format, options))
    }
    fn open(source: R, format: Format, options: Options) -> Result<Self> {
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
            let sample = input.fill_buf()?;
            if let Some((sep, skip)) = sep_directive(sample) {
                input.consume(skip);
                sep
            } else {
                detect(sample)
            }
        };
        Ok(Self {
            input: reader(input, delimiter, tsv),
            record: None,
            delimiter,
            cells: 0,
            max_cells: options.limits.max_cells,
            stopped: false,
        })
    }
    pub fn read(&mut self, record: &mut StringRecord) -> Result<bool> {
        if self.stopped {
            return Ok(false);
        }
        // Do not re-enter a partially advanced decoder after an unwind.
        self.stopped = true;
        doctwill_core::reading("delimited row", || {
            let result = self.read_row(record);
            self.stopped = false;
            result
        })
    }
    fn read_row(&mut self, record: &mut StringRecord) -> Result<bool> {
        doctwill_core::cancel::check()?;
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
        let mut record = self.record.take().unwrap_or_default();
        let result = self.read(&mut record);
        let row = match result {
            Ok(true) => Some(Ok(record.iter().map(str::to_owned).collect())),
            Ok(false) => None,
            Err(e) => Some(Err(e)),
        };
        self.record = Some(record);
        row
    }
}

/// The rows of a file that there is room for.
#[derive(Debug, Default, PartialEq, Eq)]
struct Fit {
    rows: usize,
    /// The most cells of a row, and whether others have fewer.
    width: usize,
    ragged: bool,
    /// Whether the file ends within a quoted cell.
    unclosed: bool,
    /// What the next row needs more of.
    full: Option<Limit>,
}

/// Find the Markdown width before emitting the first line. Use the
/// streaming reader's own tokenizer with fixed buffers, so even a single
/// over-wide record ends at the field limit without allocating its tail.
fn dimensions(
    bytes: &mut &[u8],
    delimiter: u8,
    tab: bool,
    limits: doctwill_core::Limits,
) -> Result<Fit> {
    use csv_core::ReadRecordResult;
    let mut reader = csv_core::ReaderBuilder::new()
        .delimiter(delimiter)
        .quoting(!tab)
        .build();
    let mut buffer = [0; 8192];
    let mut ends = [0; 256];
    let (mut fit, mut row) = (Fit::default(), 0);
    let mut left = limits.max_cells;
    let full = |fit, limit| Fit {
        full: Some(limit),
        ..fit
    };
    let (cells, blocks) = (
        ("max_cells", limits.max_cells),
        ("max_blocks", limits.max_blocks),
    );
    loop {
        doctwill_core::cancel::check()?;
        let n = ends.len().min(left.saturating_add(1));
        let (state, used, _, fields) = reader.read_record(bytes, &mut buffer, &mut ends[..n]);
        *bytes = &bytes[used..];
        let Some(rest) = left.checked_sub(fields) else {
            return Ok(full(fit, cells));
        };
        left = rest;
        row += fields;
        if fit.rows == limits.max_blocks && (fields > 0 || state == ReadRecordResult::OutputFull) {
            return Ok(full(fit, blocks));
        }
        match state {
            ReadRecordResult::End => return Ok(fit),
            ReadRecordResult::InputEmpty if !tab => {
                // csv-core accepts EOF even inside a quoted field. Only in
                // that state would a further newline be part of the value.
                let (_, _, copied, fields) = reader.read_record(b"\n", &mut buffer, &mut ends);
                if fields > left || (copied != 0 && left == 0) {
                    return Ok(full(fit, cells));
                }
                if copied != 0 {
                    fit.unclosed = true;
                    return Ok(fit);
                }
                if fields != 0 {
                    if fit.rows == limits.max_blocks {
                        return Ok(full(fit, blocks));
                    }
                    fit.row(row + fields);
                }
                return Ok(fit);
            }
            ReadRecordResult::Record => fit.row(mem::take(&mut row)),
            _ => {}
        }
    }
}

impl Fit {
    fn row(&mut self, cells: usize) {
        self.ragged |= self.rows > 0 && self.width != cells;
        self.width = self.width.max(cells);
        self.rows += 1;
    }
}

pub fn delimited(out: &mut Builder, bytes: &[u8], options: Options, infer: bool) -> Result<()> {
    let format = out.doc.metadata.format;
    let mut options = options;
    let bytes = if format == Format::Csv
        && options.delimiter.is_none()
        && let Some((sep, skip)) = sep_directive(bytes)
    {
        options.delimiter = Some(sep);
        &bytes[skip..]
    } else {
        bytes
    };
    // The whole document is already guarded. Streaming readers instead
    // enter the guard on each independent read.
    let mut rows = Rows::open(bytes, format, options)?;
    let delimiter = rows.delimiter;
    out.field("delimiter", (delimiter as char).to_string());
    let mut rest = bytes;
    let fit = dimensions(&mut rest, delimiter, format == Format::Tsv, options.limits)?;
    let width = fit.width;
    let mut full = fit.full;
    let mut record = StringRecord::new();
    let mut tables = Tables::new(out, bytes, width);
    let mut tail = None;
    for row in 0..fit.rows {
        match rows.read_row(&mut record) {
            Ok(true) => {}
            Ok(false) => break,
            Err(error @ Error::Invalid(_)) if infer => {
                tail = Some(record.position().ok_or(error)?.byte() as usize);
                break;
            }
            Err(error) => return Err(error),
        }
        // Its line is padded. Preserve the original length for structured output.
        if row == 0 && record.len() < width {
            out.field("first_row_fields", record.len());
        }
        if let Err(error) = tables.row(out, &record) {
            full = Some(room::reached(&error).ok_or(error)?);
            break;
        }
    }
    let (row, settled) = tables.close(out);
    if let Err(error) = settled {
        full = Some(room::reached(&error).ok_or(error)?);
    }
    if fit.ragged {
        out.field("ragged_rows", true);
    }
    out.field("row_count", row);
    out.field("column_count", if row == 0 { 0 } else { width });
    if let Some(limit) = full {
        return room::ends_after(out, "row", row, limit);
    }
    let unclosed = || rows.input.position().byte() as usize;
    if let Some(start) = tail.or_else(|| fit.unclosed.then(unclosed)) {
        salvage::csv(out, bytes, start, delimiter, infer)?;
    }
    Ok(())
}

fn hex4(bytes: &[u8]) -> Option<u16> {
    let chunk: &[u8; 4] = bytes.get(..4)?.try_into().ok()?;
    let mut value = 0u16;
    for &b in chunk {
        let digit = match b {
            b'0'..=b'9' => b - b'0',
            b'a'..=b'f' => b - b'a' + 10,
            b'A'..=b'F' => b - b'A' + 10,
            _ => return None,
        };
        value = (value << 4) | u16::from(digit);
    }
    Some(value)
}

/// Decode printable `\uXXXX` (and UTF-16 surrogate pair) escapes inside string
/// literals of a validated JSON line without constructing a DOM or changing
/// numbers, whitespace, or JSON validity.
fn decode_json_unicode(line: &str) -> Cow<'_, str> {
    if !line.contains("\\u") {
        return Cow::Borrowed(line);
    }
    let bytes = line.as_bytes();
    let mut out = String::new();
    let mut in_string = false;
    let mut i = 0;
    let mut copy_from = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if !in_string {
            if b == b'"' {
                in_string = true;
            }
            i += 1;
            continue;
        }
        if b == b'"' {
            in_string = false;
            i += 1;
            continue;
        }
        if b == b'\\' {
            if bytes.get(i + 1) == Some(&b'u')
                && let Some(code) = hex4(&bytes[i + 2..])
            {
                if (0xD800..=0xDBFF).contains(&code)
                    && bytes.get(i + 6..i + 8) == Some(b"\\u")
                    && let Some(low) = hex4(&bytes[i + 8..])
                    && (0xDC00..=0xDFFF).contains(&low)
                {
                    let scalar =
                        0x10000 + ((u32::from(code - 0xD800) << 10) | u32::from(low - 0xDC00));
                    if let Some(ch) = char::from_u32(scalar) {
                        if out.is_empty() {
                            out.reserve(line.len());
                        }
                        out.push_str(&line[copy_from..i]);
                        out.push(ch);
                        i += 12;
                        copy_from = i;
                        continue;
                    }
                } else if !(0xD800..=0xDFFF).contains(&code)
                    && code >= 0x20
                    && !matches!(code, 0x22 | 0x5C | 0x7F)
                    && let Some(ch) = char::from_u32(u32::from(code))
                {
                    if out.is_empty() {
                        out.reserve(line.len());
                    }
                    out.push_str(&line[copy_from..i]);
                    out.push(ch);
                    i += 6;
                    copy_from = i;
                    continue;
                }
                i += 6;
                continue;
            }
            i = (i + 2).min(bytes.len());
            continue;
        }
        i += 1;
    }
    if copy_from == 0 {
        return Cow::Borrowed(line);
    }
    out.push_str(&line[copy_from..]);
    Cow::Owned(out)
}

pub fn json(out: &mut Builder, text: &str, strict: bool, raw: Option<&[u8]>) -> Result<()> {
    if out.doc.metadata.format == Format::Json {
        let value: serde_json::Value = match serde_json::from_str(text) {
            Ok(value) => value,
            Err(error) if error.to_string().starts_with("recursion limit exceeded") => {
                // IgnoredAny validates with an explicit stack. Keep the
                // original JSON in a single record instead of building,
                // indenting and dropping a deeply recursive Value.
                if let Err(error) = serde_json::from_str::<serde::de::IgnoredAny>(text) {
                    return salvage::json(out, text, raw, error);
                }
                out.warn("Deeply nested JSON was read as one record without reformatting.".into());
                return match room::whole(out, |out| verbatim(out, &[text.trim()]))? {
                    Some(limit) => data_cut::json(out, text, limit),
                    None => Ok(()),
                };
            }
            Err(error) => return salvage::json(out, text, raw, error),
        };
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
            const END: &str = "\n]\n```";
            out.append("```json\n[\n")?;
            let mut write = |index: usize, item: &serde_json::Value| {
                room::whole(out, |out| {
                    if index > 0 {
                        out.append(",\n")?;
                    }
                    out.append("  ")?;
                    let start = out.start_block()?;
                    let object = over_lines(item, out)?;
                    for (line, body) in object.lines().enumerate() {
                        if line > 0 {
                            out.append("\n  ")?;
                        }
                        out.append(body)?;
                    }
                    room::has(out, END.len())?;
                    out.finish_block(
                        start,
                        Kind::Record,
                        Source::Element { element: index + 1 },
                        None,
                    )
                })
            };
            let mut full = None;
            for (index, item) in items.iter().enumerate() {
                if let Some(limit) = write(index, item)? {
                    full = Some((index, limit));
                    break;
                }
            }
            out.append(END)?;
            out.field("record_count", full.map_or(items.len(), |(read, _)| read));
            return match full {
                Some((read, limit)) => room::ends_after(out, "record", read, limit),
                None => Ok(()),
            };
        }
        let lines = over_lines(&value, out);
        let whole = match &lines {
            Ok(lines) => room::whole(out, |out| verbatim(out, &[lines]))?.is_none(),
            Err(error) if room::reached(error).is_some() => false,
            Err(_) => return lines.map(drop),
        };
        if !whole {
            if let Some(limit) = room::whole(out, |out| verbatim(out, &[text.trim()]))? {
                return data_cut::json(out, text, limit);
            }
            out.warn("JSON that is too long with a line for each value was read as one record without reformatting.".into());
        }
    } else {
        let (mut count, mut fault, mut end) = (0, None, None);
        for (i, line) in text.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            // Validate without constructing a tree or changing numeric precision.
            let error = serde_json::from_str::<serde::de::IgnoredAny>(line).err();
            if strict && let Some(error) = &error {
                return Err(invalid(format!("JSONL line {}: {error}", i + 1)));
            }
            let full = room::whole(out, |out| {
                if error.is_none() {
                    let first = i + 1;
                    let source = Source::Lines { first, last: first };
                    return record(out, &decode_json_unicode(line), source, "json");
                }
                if !out.doc.content.is_empty() {
                    out.append("\n\n")?;
                }
                salvage::line(out, line, i + 1)
            })?;
            if let Some(limit) = full {
                end = Some((i, limit));
                break;
            }
            match error {
                None => count += 1,
                Some(error) => _ = fault.get_or_insert((i + 1, error.column().max(1))),
            }
        }
        out.field("record_count", count as u64);
        if let Some((line, column)) = fault {
            out.field("incomplete", true);
            out.warn(format!(
                "Invalid JSONL at line {line} column {column}. Read damaged lines as text. Records may be incomplete."
            ));
        }
        if let Some((read, limit)) = end {
            return room::ends_after(out, "line", read, limit);
        }
    }
    Ok(())
}

/// Write the fences outside the record span so JSON Lines still
/// gives a parseable object and CAD citations keep their original text.
pub(crate) fn record(out: &mut Builder, raw: &str, source: Source, language: &str) -> Result<()> {
    if !out.doc.content.is_empty() {
        out.append("\n\n")?;
    }
    out.start_block()?;
    let width = crate::markup::fence_width(raw);
    room::has(out, 2 * width + language.len() + 2 + raw.len())?;
    let fence = "`".repeat(width);
    out.append(&fence)?;
    out.append(language)?;
    out.append("\n")?;
    let start = out.doc.content.len();
    out.append(raw)?;
    out.finish_block(start, Kind::Record, source, None)?;
    out.append("\n")?;
    out.append(&fence)
}

/// JSON as it is, as one record.
pub(crate) fn verbatim(out: &mut Builder, parts: &[&str]) -> Result<()> {
    let start = out.start_block()?;
    out.append("```json\n")?;
    for part in parts {
        out.append(part)?;
    }
    out.append("\n```")?;
    out.finish_block(start, Kind::Record, Source::Document, None)
}

/// A value with a line for each of its members. Indented, a few bytes of a file can become hundreds,
/// so this stops where the document has no room for more.
fn over_lines(value: &serde_json::Value, out: &Builder) -> Result<String> {
    struct Text(Vec<u8>, usize);
    impl std::io::Write for Text {
        fn write(&mut self, more: &[u8]) -> std::io::Result<usize> {
            if more.len() > self.1.saturating_sub(self.0.len()) {
                return Err(std::io::ErrorKind::StorageFull.into());
            }
            self.0.extend_from_slice(more);
            Ok(more.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let most = out.limits.max_output_bytes;
    let mut text = Text(Vec::new(), most.saturating_sub(out.doc.content.len()));
    match serde_json::to_writer_pretty(&mut text, value) {
        Ok(()) => String::from_utf8(text.0).map_err(invalid),
        Err(error) if error.is_io() => Err(Error::Limit("max_output_bytes", most)),
        Err(error) => Err(invalid(error)),
    }
}

/// Forward-only JSON Lines reader. A bad record carries its physical line number.
/// The caller can continue after an individual parse error.
pub struct Records<R: Read> {
    input: BufReader<R>,
    buffer: String,
    line: usize,
    stopped: bool,
}

impl<R: Read> Records<R> {
    pub fn new(reader: R) -> Self {
        Self {
            input: BufReader::new(reader),
            buffer: String::new(),
            line: 0,
            stopped: false,
        }
    }
}

impl<R: Read> Iterator for Records<R> {
    type Item = Result<(usize, serde_json::Value)>;
    fn next(&mut self) -> Option<Self::Item> {
        if self.stopped {
            return None;
        }
        self.stopped = true;
        doctwill_core::reading("JSONL record", || {
            let result = self.next_record();
            // A normal syntax error leaves the following line readable.
            self.stopped = false;
            result.transpose()
        })
        .transpose()
    }
}

impl<R: Read> Records<R> {
    fn next_record(&mut self) -> Option<Result<(usize, serde_json::Value)>> {
        loop {
            self.buffer.clear();
            let raw = self.input.read_line(&mut self.buffer);
            if matches!(raw, Ok(0)) {
                return None;
            }
            self.line += 1;
            if let Err(error) = raw {
                return Some(Err(error.into()));
            }
            // Match BufRead::lines, which removes LF or CRLF only.
            let line = self
                .buffer
                .strip_suffix('\n')
                .map_or(self.buffer.as_str(), |s| s.strip_suffix('\r').unwrap_or(s));
            let text = if self.line == 1 {
                line.trim_start_matches('\u{feff}')
            } else {
                line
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

#[cfg(test)]
mod tests {
    use super::*;
    use doctwill_core::Limits;

    #[test]
    fn streaming_results_own_their_values_across_buffer_reuse() {
        let mut rows =
            Rows::new(&b"left\tright\nnext\n"[..], Format::Tsv, Options::default()).unwrap();
        let first = rows.next().unwrap().unwrap();
        assert_eq!(rows.next().unwrap().unwrap(), ["next"]);
        assert_eq!(first, ["left", "right"]);
        let mut lines = Records::new("\u{feff}\"first\"\r\n\r\n12\n\"last\"".as_bytes());
        let first = lines.next().unwrap().unwrap();
        assert_eq!(lines.next().unwrap().unwrap(), (3, serde_json::json!(12)));
        assert_eq!(
            lines.next().unwrap().unwrap(),
            (4, serde_json::json!("last"))
        );
        assert!(lines.next().is_none());
        assert_eq!(first, (1, serde_json::json!("first")));
    }

    #[test]
    fn a_panicking_stream_reports_its_own_part() {
        struct Broken;
        impl Read for Broken {
            fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
                panic!("private record");
            }
        }
        let rows = Rows::new(Broken, Format::Csv, Options::default());
        assert!(
            matches!(rows, Err(Error::Invalid(reason)) if reason == "internal error while reading delimited rows")
        );
        let mut rows = Rows::new(Broken, Format::Tsv, Options::default()).unwrap();
        assert!(
            matches!(rows.next(), Some(Err(Error::Invalid(reason))) if reason == "internal error while reading delimited row")
        );
        let mut records = Records::new(Broken);
        assert!(
            matches!(records.next(), Some(Err(Error::Invalid(reason))) if reason == "internal error while reading JSONL record")
        );
        assert!(rows.next().is_none());
        assert!(records.next().is_none());
        let mut lines = Records::new(&b"broken\n42\n"[..]);
        assert!(lines.next().unwrap().is_err());
        assert_eq!(lines.next().unwrap().unwrap().0, 2);
    }

    #[test]
    fn field_and_record_limits_stop_before_the_tail() {
        for (data, blocks, cells, kind, rows) in [
            ("a,b\n".repeat(100_000), 3, usize::MAX, "max_blocks", 3),
            ("a,b\n".repeat(100_000), 9, 7, "max_cells", 3),
            ("a,".repeat(100_000), usize::MAX, 5, "max_cells", 0),
        ] {
            let mut input = data.as_bytes();
            let limits = Limits {
                max_blocks: blocks,
                max_cells: cells,
                ..Default::default()
            };
            let fit = dimensions(&mut input, b',', false, limits).unwrap();
            assert_eq!((fit.rows, fit.full.unwrap().0), (rows, kind));
            assert!(data.len() - input.len() <= 16);
        }
    }
}
