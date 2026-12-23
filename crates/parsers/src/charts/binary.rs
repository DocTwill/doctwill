//! What the sheets of a workbook in the binary format hide.
//!
//! Such a workbook (`.xlsb`) is the package of the other ones with a stream of records in place of
//! each XML part, and charts of presentations and documents embed it as well. Only the list of the
//! sheets, the columns and the heads of the rows are looked at, as [MS-XLSB] lays them out.
use crate::visibility::Hidden;
use doctwill_core::{Result, invalid};
use std::io::{BufRead, BufReader, Read, copy, sink};

/// The part with the list of the sheets.
pub(super) const WORKBOOK: &str = "xl/workbook.bin";

/// Types of records, by their names in the specification.
const BRT_ROW_HDR: u16 = 0;
const BRT_COL_INFO: u16 = 60;
const BRT_BEGIN_SHEET: u16 = 129;
const BRT_BEGIN_BOOK: u16 = 131;
const BRT_END_BUNDLE_SHS: u16 = 144;
const BRT_END_SHEET_DATA: u16 = 146;
const BRT_BUNDLE_SH: u16 = 156;
const BRT_WS_FMT_INFO: u16 = 485;

/// Bytes of one record to look at. The longest one of interest names a sheet and its relation, of
/// 31 and 255 characters at most.
const SEEN: u64 = 1024;

struct Records<R> {
    input: BufReader<R>,
    /// The content of the last record, up to so many bytes.
    data: Vec<u8>,
}

impl<R: Read> Records<R> {
    /// A part that begins with a record of this type.
    fn open(input: R, first: u16) -> Result<Self> {
        let mut records = Self {
            input: BufReader::new(input),
            data: Vec::new(),
        };
        match records.next()? == Some(first) {
            true => Ok(records),
            false => Err(invalid("its records cannot be followed")),
        }
    }

    fn byte(&mut self) -> Result<Option<u8>> {
        let byte = self.input.fill_buf()?.first().copied();
        self.input.consume(usize::from(byte.is_some()));
        Ok(byte)
    }

    /// Goes to the next record and tells its type. Nothing at the end of the part.
    fn next(&mut self) -> Result<Option<u16>> {
        let cut = || invalid("a record is cut off");
        let Some(first) = self.byte()? else {
            return Ok(None);
        };
        let mut kind = u16::from(first);
        if first & 0x80 != 0 {
            let high = self.byte()?.ok_or_else(cut)?;
            kind = u16::from(first & 0x7f) | (u16::from(high & 0x7f) << 7);
        }
        let mut size = 0;
        for n in 0..4 {
            let byte = self.byte()?.ok_or_else(cut)?;
            size |= u64::from(byte & 0x7f) << (7 * n);
            if byte & 0x80 == 0 {
                break;
            }
        }
        self.data.clear();
        let seen = size.min(SEEN);
        let mut read = (&mut self.input).take(seen).read_to_end(&mut self.data)? as u64;
        if size > seen {
            read += copy(&mut (&mut self.input).take(size - seen), &mut sink())?;
        }
        match read == size {
            true => Ok(Some(kind)),
            false => Err(cut()),
        }
    }

    fn bytes<const N: usize>(&self, at: usize) -> Result<[u8; N]> {
        let found = self.data.get(at..).and_then(|data| data.first_chunk());
        let found = found.copied();
        found.ok_or_else(|| invalid("a record is shorter than its type"))
    }

    fn number(&self, at: usize) -> Result<u32> {
        self.bytes(at).map(u32::from_le_bytes)
    }

    /// A text behind its length, and where it ends. Nothing for one that is missing.
    fn text(&self, at: usize) -> Result<(Option<String>, usize)> {
        let (length, at) = (self.number(at)?, at + 4);
        if length == u32::MAX {
            return Ok((None, at));
        }
        let end = at.saturating_add((length as usize).saturating_mul(2));
        let text = self.data.get(at..end);
        let text = text.ok_or_else(|| invalid("a text is longer than its record"))?;
        let (units, _) = text.as_chunks();
        let units: Vec<_> = units.iter().copied().map(u16::from_le_bytes).collect();
        Ok((Some(String::from_utf16_lossy(&units)), end))
    }
}

/// The name of each sheet, and the relation that leads to its part.
pub(super) fn sheets(part: &[u8]) -> Result<Vec<(String, String)>> {
    let mut records = Records::open(part, BRT_BEGIN_BOOK)?;
    let mut sheets = Vec::new();
    loop {
        match records.next()? {
            Some(BRT_BUNDLE_SH) => {
                let (relation, end) = records.text(8)?;
                let (name, _) = records.text(end)?;
                sheets.extend(name.zip(relation));
            }
            Some(BRT_END_BUNDLE_SHS) => return Ok(sheets),
            Some(_) => (),
            None => return Err(invalid("the list of its sheets has no end")),
        }
    }
}

/// The rows and columns of a sheet that do not show.
pub(super) fn scan(part: impl Read) -> Result<Hidden> {
    let mut records = Records::open(part, BRT_BEGIN_SHEET)?;
    let mut hidden = Hidden::default();
    // A column without a record of its own has the usual width, and that is none.
    let mut bare = false;
    loop {
        match records.next()? {
            Some(BRT_WS_FMT_INFO) => bare = records.number(0)? == 0,
            Some(BRT_ROW_HDR) => {
                let row = records.number(0)?;
                let height = u16::from_le_bytes(records.bytes(8)?);
                let [flags] = records.bytes(11)?;
                let (zero, set) = (flags & 0x10 != 0, flags & 0x20 != 0);
                // The height says nothing unless somebody set it.
                if zero || set && height == 0 {
                    match row < 1_048_576 {
                        true => _ = hidden.rows.insert(row),
                        false => hidden.unclear = true,
                    }
                }
            }
            Some(BRT_COL_INFO) => {
                let (first, last) = (records.number(0)?, records.number(4)?);
                let width = records.number(8)?;
                let [flags] = records.bytes(16)?;
                let shows = flags & 1 == 0 && width > 0;
                match first <= last && last < 16_384 {
                    true if shows => hidden.show_columns(first..last + 1),
                    true => hidden.hide_columns(first..last + 1),
                    false => hidden.unclear |= !shows,
                }
            }
            // The columns stand in front of the cells.
            Some(BRT_END_SHEET_DATA) => {
                if bare {
                    hidden.hide_other_columns();
                }
                return Ok(hidden);
            }
            Some(_) => (),
            None => return Err(invalid("its cells have no end")),
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A record of this type with this content.
    pub fn record(kind: u16, data: &[u8]) -> Vec<u8> {
        let mut bytes = match kind {
            0..0x80 => vec![kind as u8],
            _ => vec![kind as u8 | 0x80, (kind >> 7) as u8],
        };
        let mut size = data.len();
        while size > 0x7f {
            bytes.push(size as u8 | 0x80);
            size >>= 7;
        }
        bytes.push(size as u8);
        bytes.extend_from_slice(data);
        bytes
    }

    fn text(text: &str) -> Vec<u8> {
        let units: Vec<u16> = text.encode_utf16().collect();
        let mut bytes = (units.len() as u32).to_le_bytes().to_vec();
        bytes.extend(units.iter().flat_map(|unit| unit.to_le_bytes()));
        bytes
    }

    /// A workbook with these sheets and relations to their parts.
    pub fn book(sheets: &[(&str, Option<&str>)]) -> Vec<u8> {
        let mut bytes = [record(131, b""), record(143, b"")].concat();
        for (n, (name, relation)) in (1u32..).zip(sheets) {
            let missing = || u32::MAX.to_le_bytes().to_vec();
            let relation = relation.map_or_else(missing, text);
            let state = [0u32.to_le_bytes(), n.to_le_bytes()].concat();
            bytes.extend(record(156, &[state, relation, text(name)].concat()));
        }
        bytes.extend([record(144, b""), record(132, b"")].concat());
        bytes
    }

    pub fn row(row: u32, height: u16, flags: u8) -> Vec<u8> {
        let mut data = [row.to_le_bytes(), 0u32.to_le_bytes()].concat();
        data.extend(height.to_le_bytes());
        data.extend([0, flags, 0, 0, 0, 0, 0]);
        record(0, &data)
    }

    pub fn column(first: u32, last: u32, width: u32, flags: u8) -> Vec<u8> {
        let numbers = [first, last, width, 0].map(u32::to_le_bytes);
        record(60, &[&numbers.concat()[..], &[flags, 0]].concat())
    }

    /// A worksheet with these columns and rows.
    pub fn sheet(columns: &[Vec<u8>], rows: &[Vec<u8>]) -> Vec<u8> {
        let columns = [record(390, b""), columns.concat(), record(391, b"")].concat();
        let rows = [record(145, b""), rows.concat(), record(146, b"")].concat();
        [record(129, b""), columns, rows, record(130, b"")].concat()
    }

    fn lines(part: &[u8]) -> (Vec<u32>, Vec<u32>, bool) {
        let hidden = scan(part).unwrap();
        let sorted = |lines: &std::collections::HashSet<u32>| {
            let mut lines: Vec<_> = lines.iter().copied().collect();
            lines.sort_unstable();
            lines
        };
        (
            sorted(&hidden.rows),
            sorted(&hidden.columns),
            hidden.unclear,
        )
    }

    #[test]
    fn sheets_are_listed_with_their_relations() {
        let long = "名".repeat(31);
        let found = sheets(&book(&[("Data", Some("rId1")), (&long, Some("rId2"))])).unwrap();
        let expected = [("Data", "rId1"), (&long, "rId2")];
        let expected = expected.map(|(name, id)| (name.to_owned(), id.to_owned()));
        assert_eq!(found, expected);
        // A sheet of old macros has no part.
        let found = sheets(&book(&[("Module", None), ("Data", Some("a"))])).unwrap();
        assert_eq!(found, [("Data".to_owned(), "a".to_owned())]);
    }

    #[test]
    fn rows_and_columns_hide_by_their_flag_or_their_size() {
        let part = sheet(
            &[
                column(0, 1, 2304, 2),
                column(2, 3, 2304, 1),
                column(5, 5, 0, 2),
            ],
            &[
                row(0, 300, 0),
                row(1, 300, 0x10),
                // Nobody set this height.
                row(2, 0, 0),
                row(3, 0, 0x20),
                // An outline that is closed below this row.
                row(4, 300, 0x0f),
                row(5, 0, 0x30),
            ],
        );
        assert_eq!(lines(&part), (vec![1, 3, 5], vec![2, 3, 5], false));
        // Long records in between are passed over.
        let long = record(0x2f0, &vec![7; 40_000]);
        let part = [&record(129, b"")[..], &long, &row(8, 1, 0x10), &long].concat();
        assert_eq!(
            lines(&[part, record(146, b"")].concat()),
            (vec![8], vec![], false)
        );
    }

    #[test]
    fn a_column_of_no_usual_width_shows_only_by_a_record_of_its_own() {
        let part = |width: u32| {
            let usual = [&width.to_le_bytes()[..], &[8, 0, 44, 1, 0, 0, 0, 0]].concat();
            let columns = [
                column(0, 1, 2304, 2),
                column(3, 16_383, 2304, 1),
                column(4, 4, 9, 2),
            ];
            let columns = [record(390, b""), columns.concat(), record(391, b"")].concat();
            let cells = [record(145, b""), row(0, 300, 0), record(146, b"")].concat();
            [
                record(129, b""),
                record(485, &usual),
                columns,
                cells,
                record(130, b""),
            ]
            .concat()
        };
        for (width, first) in [(0, 2), (1, 3), (2304, 3), (u32::MAX, 3)] {
            let (_, columns, unclear) = lines(&part(width));
            assert_eq!(
                (columns[0], columns.len() as u32, unclear),
                (first, 16_384 - first, false)
            );
        }
    }

    #[test]
    fn a_sheet_that_does_not_say_what_it_hides_is_unclear() {
        for part in [
            sheet(&[], &[row(1_048_576, 300, 0x10)]),
            sheet(&[column(3, 2, 2304, 1)], &[]),
            sheet(&[column(0, 16_384, 0, 0)], &[]),
        ] {
            assert_eq!(lines(&part), (vec![], vec![], true));
        }
        // Entries that name all columns again and again.
        let part = sheet(&vec![column(0, 16_383, 2304, 1); 65], &[]);
        assert!(lines(&part).2);
        // What shows does not matter.
        let part = sheet(&[column(3, 2, 2304, 0)], &[row(u32::MAX, 300, 0)]);
        assert_eq!(lines(&part), (vec![], vec![], false));
    }

    #[test]
    fn damaged_records_are_refused() {
        let whole = sheet(&[column(1, 1, 0, 1)], &[row(1, 1, 0x10)]);
        let end = whole.len() - record(146, b"").len() - record(130, b"").len();
        for length in 0..=end {
            assert!(scan(&whole[..length]).is_err(), "{length}");
        }
        let list = book(&[("Data", Some("rId1"))]);
        let end = list.len() - record(144, b"").len() - record(132, b"").len();
        for length in 0..=end {
            assert!(sheets(&list[..length]).is_err(), "{length}");
        }
        for part in [
            &b"records"[..],
            // Lengths that go beyond the record and the part.
            &[0x81, 1, 0, 0, 0xff, 0xff, 0xff, 0x7f, 1],
            &[record(129, b""), record(0, b"short")].concat(),
            &[record(129, b""), record(60, &[0; 16])].concat(),
        ] {
            assert!(scan(part).is_err() && sheets(part).is_err());
        }
        let text = [&[0; 8][..], &[0xfe, 0xff, 0xff, 0xff], b"rId1"].concat();
        assert!(sheets(&[record(131, b""), record(156, &text)].concat()).is_err());
    }
}
