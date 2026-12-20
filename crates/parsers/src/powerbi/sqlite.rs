//! Read-only subset of https://sqlite.org/fileformat.html §§1.3–1.7,
//! 2.1 and 2.6. Only ordinary rowid table B-trees. Schema text supplies
//! column order. Nothing in the catalogue is evaluated as SQL.
use super::*;
use std::collections::HashSet;

fn bad() -> Error {
    invalid("invalid Power BI SQLite catalogue")
}

fn u16be(bytes: &[u8], at: usize) -> Result<usize> {
    Ok(u16::from_be_bytes(
        bytes
            .get(at..at + 2)
            .ok_or_else(bad)?
            .try_into()
            .map_err(invalid)?,
    ) as usize)
}
fn u32be(bytes: &[u8], at: usize) -> Result<usize> {
    Ok(u32::from_be_bytes(
        bytes
            .get(at..at + 4)
            .ok_or_else(bad)?
            .try_into()
            .map_err(invalid)?,
    ) as usize)
}
fn varint(input: &mut &[u8]) -> Result<u64> {
    let mut value = 0;
    for n in 0..9 {
        let (&byte, tail) = input.split_first().ok_or_else(bad)?;
        *input = tail;
        if n == 8 {
            return Ok((value << 8) | u64::from(byte));
        }
        value = (value << 7) | u64::from(byte & 127);
        if byte < 128 {
            return Ok(value);
        }
    }
    Err(bad())
}
fn length(input: &mut &[u8]) -> Result<usize> {
    usize::try_from(varint(input)?).map_err(|_| bad())
}

enum Field<'a> {
    Null,
    Number(i64),
    Real(f64),
    Text(&'a [u8]),
    Other,
}
fn record(payload: &[u8]) -> Result<Vec<Field<'_>>> {
    let mut header = payload;
    let size = length(&mut header)?;
    let used = payload.len() - header.len();
    let mut header = payload.get(used..size).ok_or_else(bad)?;
    let mut data = &payload[size..];
    let mut fields = Vec::new();
    while !header.is_empty() {
        if fields.len() >= 256 {
            return Err(bad());
        }
        let serial = length(&mut header)?;
        let n = match serial {
            0 | 8 | 9 => 0,
            1..=4 => serial,
            5 => 6,
            6 | 7 => 8,
            10 | 11 => return Err(bad()),
            _ => (serial - 12) / 2,
        };
        let (raw, rest) = data.split_at_checked(n).ok_or_else(bad)?;
        data = rest;
        fields.push(match serial {
            0 => Field::Null,
            1..=6 => {
                let mut buf = [if raw[0] & 128 == 0 { 0 } else { 255 }; 8];
                buf[8 - n..].copy_from_slice(raw);
                Field::Number(i64::from_be_bytes(buf))
            }
            7 => Field::Real(f64::from_be_bytes(raw.try_into().map_err(invalid)?)),
            8 | 9 => Field::Number((serial - 8) as i64),
            n if n >= 13 && n % 2 == 1 => Field::Text(raw),
            _ => Field::Other,
        });
    }
    if !data.is_empty() {
        return Err(bad());
    }
    Ok(fields)
}

struct Pages<'a> {
    data: &'a [u8],
    size: usize,
    usable: usize,
    seen: Vec<bool>,
    cells: usize,
    payload: usize,
}

impl<'a> Pages<'a> {
    fn new(data: &'a [u8]) -> Result<Self> {
        if !data.starts_with(b"SQLite format 3\0") || data.len() < 100 {
            return Err(bad());
        }
        let mut size = u16be(data, 16)?;
        if size == 1 {
            size = 65536;
        }
        let count = u32be(data, 28)?;
        if size < 512
            || !size.is_power_of_two()
            || count == 0
            || count.checked_mul(size) != Some(data.len())
            || u32be(data, 56)? != 1
            || !matches!(data[18], 1 | 2)
            || !matches!(data[19], 1 | 2)
            || data[21..24] != [64, 32, 32]
        {
            return Err(bad());
        }
        let usable = size - data[20] as usize;
        if usable < 480 {
            return Err(bad());
        }
        Ok(Self {
            data,
            size,
            usable,
            seen: vec![false; count],
            cells: 0,
            payload: 0,
        })
    }

    fn take(&mut self, id: usize) -> Result<&'a [u8]> {
        doctwill_core::cancel::check()?;
        let index = id.checked_sub(1).ok_or_else(bad)?;
        let seen = self.seen.get_mut(index).ok_or_else(bad)?;
        if *seen {
            return Err(bad());
        }
        *seen = true;
        let start = index * self.size;
        Ok(&self.data[start..start + self.usable])
    }

    fn decode_cell(
        &mut self,
        bytes: &[u8],
        mut emit: impl FnMut(i64, &[Field<'_>]) -> Result<()>,
    ) -> Result<usize> {
        let mut rest = bytes;
        let n = length(&mut rest)?;
        let rowid = varint(&mut rest)? as i64;
        if n > 8 << 20 || n > self.data.len().saturating_sub(self.payload) {
            return Err(bad());
        }
        self.payload += n;
        let local = if n <= self.usable - 35 {
            n
        } else {
            let min = (self.usable - 12) * 32 / 255 - 23;
            let k = min + (n - min) % (self.usable - 4);
            if k <= self.usable - 35 { k } else { min }
        };
        let head = rest.get(..local).ok_or_else(bad)?;
        let used = bytes.len() - rest.len() + local;
        if n == local {
            emit(rowid, &record(head)?)?;
            return Ok(used);
        }
        let mut next = u32be(rest, local)?;
        let mut payload = Vec::with_capacity(n);
        payload.extend_from_slice(head);
        while payload.len() < n {
            let page = self.take(next)?;
            next = u32be(page, 0)?;
            let copied = (n - payload.len()).min(self.usable - 4);
            payload.extend_from_slice(&page[4..4 + copied]);
        }
        if next != 0 {
            return Err(bad());
        }
        emit(rowid, &record(&payload)?)?;
        Ok(used + 4)
    }

    fn rows(
        &mut self,
        root: usize,
        mut emit: impl FnMut(i64, &[Field<'_>]) -> Result<()>,
    ) -> Result<()> {
        let mut stack = vec![(root, 0usize)];
        let mut last = None;
        while let Some((id, depth)) = stack.pop() {
            if depth > 32 {
                return Err(bad());
            }
            let page = self.take(id)?;
            let start = if id == 1 { 100 } else { 0 };
            let header = match page[start] {
                5 => 12,
                13 => 8,
                _ => return Err(bad()),
            };
            let n = u16be(page, start + 3)?;
            self.cells += n;
            if self.cells > 200_000 {
                return Err(Error::Limit("powerbi_catalogue_rows", 200_000));
            }
            let pointers = start + header;
            let content = u16be(page, start + 5)?;
            let content = if content == 0 { 65536 } else { content };
            if content < pointers + 2 * n || content > self.usable {
                return Err(bad());
            }
            let mut spans = Vec::with_capacity(n);
            let mut children = Vec::new();
            for k in 0..n {
                let at = u16be(page, pointers + 2 * k)?;
                if at < content || at >= page.len() {
                    return Err(bad());
                }
                let cell = &page[at..];
                let used = if header == 12 {
                    children.push(u32be(cell, 0)?);
                    let mut rest = &cell[4..];
                    varint(&mut rest)?;
                    cell.len() - rest.len()
                } else {
                    self.decode_cell(cell, |key, row| {
                        if last.is_some_and(|prev| key <= prev) {
                            return Err(bad());
                        }
                        last = Some(key);
                        emit(key, row)
                    })?
                };
                spans.push(at..at + used);
            }
            spans.sort_unstable_by_key(|r| r.start);
            if spans.windows(2).any(|pair| pair[0].end > pair[1].start) {
                return Err(bad());
            }
            if header == 12 {
                children.push(u32be(page, start + 8)?);
                if children.len() + stack.len() > self.seen.len() {
                    return Err(bad());
                }
                stack.extend(children.into_iter().rev().map(|child| (child, depth + 1)));
            }
        }
        Ok(())
    }
}

// Desktop emits a flat CREATE TABLE with bracketed identifiers and an
// optional final primary key clause. Reject unfamiliar layouts rather than
// shifting an IsHidden flag or interpreting a blob as an expression.
fn columns(sql: &str) -> Result<Vec<&str>> {
    let (_, tail) = sql.split_once('(').ok_or_else(bad)?;
    let body = tail.trim().strip_suffix(')').ok_or_else(bad)?;
    let mut fields = Vec::new();
    let mut seen = HashSet::new();
    for item in body.split(',') {
        let item = item.trim();
        if item.starts_with("PRIMARY KEY(") || item.starts_with("PRIMARY KEY (") {
            continue;
        }
        let name = item
            .split_whitespace()
            .next()
            .ok_or_else(bad)?
            .trim_matches(['[', ']', '"', '\x60']);
        if name.is_empty() || name.len() > 128 || !seen.insert(name) || fields.len() >= 256 {
            return Err(bad());
        }
        fields.push(name);
    }
    Ok(fields)
}

fn utf8(raw: &[u8]) -> Result<&str> {
    std::str::from_utf8(raw).map_err(|_| bad())
}

pub(super) struct Catalog<'a> {
    pages: Pages<'a>,
    tables: BTreeMap<String, (usize, Vec<String>)>,
}
pub(super) struct Row<'a> {
    id: i64,
    fields: &'a [Field<'a>],
    names: &'a [String],
}

impl Row<'_> {
    fn get(&self, name: &str) -> Option<&Field<'_>> {
        let i = self.names.iter().position(|n| n == name)?;
        self.fields.get(i)
    }
    pub(super) fn number(&self, name: &str) -> Result<i64> {
        match self.get(name) {
            Some(Field::Number(n)) => Ok(*n),
            Some(Field::Null) if name == "ID" => Ok(self.id),
            _ => Err(bad()),
        }
    }
    pub(super) fn real(&self, name: &str) -> Result<f64> {
        match self.get(name) {
            Some(Field::Number(n)) => Ok(*n as f64),
            Some(Field::Real(n)) if n.is_finite() => Ok(*n),
            _ => Err(bad()),
        }
    }
    pub(super) fn optional(&self, name: &str) -> Result<Option<i64>> {
        match self.get(name) {
            Some(Field::Null) if name == "ID" => Ok(Some(self.id)),
            Some(Field::Number(n)) => Ok(Some(*n)),
            None | Some(Field::Null) => Ok(None),
            _ => Err(bad()),
        }
    }
    pub(super) fn text(&self, name: &str) -> Result<&str> {
        match self.get(name) {
            Some(Field::Text(b)) => utf8(b),
            None | Some(Field::Null) => Ok(""),
            _ => Err(bad()),
        }
    }
}

impl<'a> Catalog<'a> {
    pub(super) fn new(data: &'a [u8]) -> Result<Self> {
        let mut pages = Pages::new(data)?;
        let mut tables = BTreeMap::new();
        pages.rows(1, |_, row| {
            let [
                Field::Text(b"table"),
                Field::Text(name),
                Field::Text(_),
                Field::Number(root),
                Field::Text(sql),
            ] = row
            else {
                return Ok(());
            };
            let name = utf8(name)?;
            if !matches!(
                name,
                "Table"
                    | "Column"
                    | "Measure"
                    | "Partition"
                    | "Relationship"
                    | "Expression"
                    | "DataSource"
                    | "Role"
                    | "TablePermission"
                    | "ColumnPermission"
                    | "ColumnStorage"
                    | "DictionaryStorage"
                    | "ColumnPartitionStorage"
                    | "PartitionStorage"
                    | "SegmentMapStorage"
                    | "SegmentStorage"
                    | "StorageFile"
            ) {
                return Ok(());
            }
            let fields = columns(utf8(sql)?)?
                .into_iter()
                .map(str::to_owned)
                .collect();
            let root = usize::try_from(*root).map_err(|_| bad())?;
            if tables.insert(name.to_owned(), (root, fields)).is_some() {
                return Err(bad());
            }
            Ok(())
        })?;
        if !tables.contains_key("Table") || !tables.contains_key("Column") {
            return Err(bad());
        }
        Ok(Self { pages, tables })
    }

    pub(super) fn visit(
        &mut self,
        table: &str,
        mut emit: impl FnMut(Row<'_>) -> Result<()>,
    ) -> Result<()> {
        let Some((root, names)) = self.tables.get(table) else {
            return Ok(());
        };
        self.pages.rows(*root, |id, fields| {
            if fields.len() > names.len() {
                return Err(bad());
            }
            emit(Row { id, fields, names })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn page() -> Vec<u8> {
        let mut b = vec![0; 1024];
        b[..16].copy_from_slice(b"SQLite format 3\0");
        b[16..24].copy_from_slice(&[2, 0, 1, 1, 0, 64, 32, 32]);
        b[31] = 2;
        b[59] = 1;
        b
    }
    #[test]
    fn reject_cycles_counts_and_sliced_records() {
        let mut b = page();
        b[100] = 5;
        b[105] = 2;
        b[111] = 1;
        assert!(Pages::new(&b).unwrap().rows(1, |_, _| Ok(())).is_err());
        b[103] = 255;
        assert!(Pages::new(&b).unwrap().rows(1, |_, _| Ok(())).is_err());
        b[28] = 255;
        assert!(Pages::new(&b).is_err());
        for record_data in [&[255u8; 9][..], &[2, 10], &[2, 127], &[0], &[3, 1]] {
            assert!(record(record_data).is_err());
        }
    }
    #[test]
    fn overflow_pages_must_end_and_be_unique() {
        let mut b = page();
        b[515] = 2;
        let mut cell = vec![0x88, 0, 1];
        cell.resize(3 + 39, 0);
        cell.extend(2u32.to_be_bytes());
        assert!(
            Pages::new(&b)
                .unwrap()
                .decode_cell(&cell, |_, _| Ok(()))
                .is_err()
        );
    }
}
