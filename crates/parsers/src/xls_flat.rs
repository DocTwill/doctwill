//! Excel records without a compound file around them.
//!
//! Excel 2 to 4 stored their one sheet in this way, and `office_oxide` takes the records as they
//! are. Many web programs print the records of Excel 5 or 97 in the same way, for a page has to add
//! nothing but the first and the last one. Excel opens these files. They are brought into the form
//! that every reader here knows: a compound file whose workbook lists its sheets.
use std::{
    borrow::Cow,
    io::{Cursor, Write},
};

const BOF: u16 = 0x0809;
const EOF: u16 = 0x000a;
/// No version writes a longer record without a continuation.
const LONGEST: usize = 8228;
/// The first number for a format of the file itself (MS-XLS 2.4.126).
const OWN: u16 = 164;

fn word(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(data.get(at..at + 2)?.try_into().ok()?))
}

/// The records from `at` on, each with its number and its content. The last one may be cut short.
fn records(data: &[u8], mut at: usize) -> impl Iterator<Item = (u16, &[u8])> {
    std::iter::from_fn(move || {
        let (tag, size) = (word(data, at)?, word(data, at + 2)?);
        let start = at + 4;
        at = data.len().min(start + usize::from(size));
        Some((tag, &data[start..at]))
    })
}

/// Whether bare Excel records begin here. A first record of one of four numbers and a few sizes,
/// and a whole second one after it, leave little room for chance: every text has a byte other than
/// zero where the size of a first record has its upper half.
pub(super) fn begins(data: &[u8]) -> bool {
    let first = word(data, 0).filter(|tag| matches!(tag, 0x0009 | 0x0209 | 0x0409 | &BOF));
    let size = word(data, 2).filter(|size| (4..=16).contains(size));
    let (Some(_), Some(size)) = (first, size) else {
        return false;
    };
    let next = 4 + usize::from(size);
    word(data, next + 2)
        .map(usize::from)
        .is_some_and(|size| size <= LONGEST && data.len().saturating_sub(next + 4) >= size)
}

/// The compound file for bare records of Excel 5 and later. Nothing for all other data.
pub(super) fn settle(data: &[u8]) -> Option<Vec<u8>> {
    if word(data, 0) != Some(BOF) || !begins(data) {
        return None;
    }
    // Programs that write the first record from memory leave the version out.
    let wide = word(data, 4) == Some(0x0600);
    let stream = match word(data, 6) {
        Some(0x0005) => Cow::Borrowed(data),
        _ => Cow::Owned(listed(data, wide)),
    };
    let file = Cursor::new(Vec::with_capacity(stream.len() + 4096));
    let mut file = cfb::CompoundFile::create(file).ok()?;
    let name = if wide { "/Workbook" } else { "/Book" };
    file.create_stream(name).ok()?.write_all(&stream).ok()?;
    file.flush().ok()?;
    Some(file.into_inner().into_inner())
}

fn push(out: &mut Vec<u8>, tag: u16, data: &[u8]) {
    out.extend(tag.to_le_bytes());
    out.extend((data.len() as u16).to_le_bytes());
    out.extend(data);
}

fn words<const N: usize>(words: [u16; N]) -> Vec<u8> {
    words.map(u16::to_le_bytes).concat()
}

/// A cell of Excel 2 in the form of Excel 3 to 95: two bytes for the number of its looks, and all
/// numbers of one kind. Nothing for all other records.
fn newer(tag: u16, body: &[u8]) -> Option<(u16, Vec<u8>)> {
    let (place, rest) = body.split_at_checked(4)?;
    let (looks, value) = rest.split_at_checked(3)?;
    let cell = |value: &[u8]| [place, &[looks[0] & 0x3f, 0], value].concat();
    Some(match tag {
        0x0002 => (0x0203, cell(&f64::from(word(value, 0)?).to_le_bytes())),
        0x0003 => (0x0203, cell(value)),
        0x0004 => {
            let (&size, text) = value.split_first()?;
            (0x0204, cell(&[&[size, 0], text].concat()))
        }
        0x0005 => (0x0205, cell(value)),
        _ => return None,
    })
}

/// One sheet alone. A workbook that lists it goes before it, with the tables that a workbook keeps
/// for its sheets: the code page, the dates, the fonts, the number formats and the looks of cells.
fn listed(data: &[u8], wide: bool) -> Vec<u8> {
    let version = if wide { 0x0600 } else { 0x0500 };
    let mut out = Vec::with_capacity(data.len() + 1024);
    push(&mut out, BOF, &words([version, 0x0005, 0, 0]));
    let mut formats = 0;
    // Excel 3 and 4 number their formats in the order of the file and have another record of looks.
    let old = records(data, 0).any(|(tag, _)| matches!(tag, 0x0243 | 0x0443));
    for (tag, body) in records(data, 0) {
        match tag {
            // FORMAT
            0x001e | 0x041e if old => {
                let text = body
                    .get(if tag == 0x001e { 0 } else { 2 }..)
                    .unwrap_or_default();
                push(
                    &mut out,
                    0x041e,
                    &[&words([OWN + formats])[..], text].concat(),
                );
                formats = (formats + 1).min(255);
            }
            // XF: the font and the format have one byte each.
            0x0243 | 0x0443 => {
                let [font, format] = [0, 1].map(|at| u16::from(*body.get(at).unwrap_or(&0)));
                push(
                    &mut out,
                    0x00e0,
                    &words([font, OWN + format, 0, 0, 0, 0, 0, 0]),
                );
            }
            // DATEMODE, CODEPAGE, FONT, FORMAT and XF
            0x0022 | 0x0042 | 0x0031 | 0x041e | 0x00e0 => push(&mut out, tag, body),
            _ => {}
        }
    }
    let name = b"Sheet1";
    let head = if wide { &[6, 0][..] } else { &[6][..] };
    let place = (out.len() + 4 + 6 + head.len() + name.len() + 4) as u32;
    push(
        &mut out,
        0x0085,
        &[&place.to_le_bytes()[..], &[0, 0], head, name].concat(),
    );
    push(&mut out, EOF, &[]);
    debug_assert_eq!(out.len(), place as usize);
    let sheet = out.len();
    // A program can print the cells in the form of Excel 2 all the same.
    match !wide && records(data, 0).any(|(tag, _)| matches!(tag, 0x0002..=0x0005)) {
        true => records(data, 0).for_each(|(tag, body)| match newer(tag, body) {
            Some((tag, body)) => push(&mut out, tag, &body),
            None => push(&mut out, tag, body),
        }),
        false => out.extend(data),
    }
    out[sheet + 4..sheet + 6].copy_from_slice(&u16::to_le_bytes(version));
    // A chart or a sheet of macros says so. Everything else is a sheet of cells.
    if !matches!(word(data, 6), Some(0x0020 | 0x0040)) {
        out[sheet + 6..sheet + 8].copy_from_slice(&u16::to_le_bytes(0x0010));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use office_oxide::xls::XlsDocument;

    fn record(tag: u16, data: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        push(&mut out, tag, data);
        out
    }

    fn label(row: u16, text: &[u8]) -> Vec<u8> {
        let head = words([row, 0, 0, text.len() as u16]);
        record(0x0204, &[&head, text].concat())
    }

    fn number(row: u16, look: u16, value: f64) -> Vec<u8> {
        let head = words([row, 1, look]);
        record(0x0203, &[&head[..], &value.to_le_bytes()].concat())
    }

    /// The names and the cells of the sheets that come out.
    fn cells(data: &[u8]) -> Vec<(String, Vec<Vec<String>>)> {
        let file = settle(data).expect("bare records");
        let book = XlsDocument::from_reader(Cursor::new(file)).unwrap();
        let sheet = |sheet: office_oxide::xls::Sheet| {
            let rows = 0..sheet.rows.len();
            let row = |r: usize| 0..sheet.rows[r].len();
            let text = |r, c| sheet.display_text(r, c).unwrap_or_default().into_owned();
            let cells = rows.map(|r| row(r).map(|c| text(r, c)).collect()).collect();
            (sheet.name.clone(), cells)
        };
        book.sheets.into_iter().map(sheet).collect()
    }

    /// The first record as web programs print it: without a version, or with one, and with what
    /// begins there in its place or not.
    #[test]
    fn a_page_can_print_the_records_of_a_sheet() {
        for head in [[0, 0x0010, 0, 0], [0x0500, 0x0010, 0, 0], [0, 0x1000, 0, 0]] {
            let sheet = [
                record(BOF, &words(head)),
                label(0, b"Bolt"),
                number(0, 0, 12.0),
                record(EOF, &[]),
            ];
            let data = sheet.concat();
            assert!(begins(&data));
            let rows = vec![vec!["Bolt".to_owned(), "12".to_owned()]];
            assert_eq!(cells(&data), [("Sheet1".to_owned(), rows)], "{head:?}");
        }
    }

    #[test]
    fn cells_of_excel_2_can_stand_among_newer_ones() {
        let cell = |column: u16| [&words([0, column])[..], &[0, 0, 0]].concat();
        let sheet = [
            record(BOF, &words([0, 0x0010, 0])),
            record(0x0004, &[&cell(0)[..], b"\x04Bolt"].concat()),
            record(0x0002, &[&cell(1)[..], &[12, 0]].concat()),
            record(0x0003, &[&cell(2)[..], &3.5f64.to_le_bytes()].concat()),
            record(0x0005, &[&cell(3)[..], &[1, 0]].concat()),
            label(1, b"Nut"),
            number(1, 0, 40.0),
            record(EOF, &[]),
        ];
        let row = |cells: &[&str]| cells.iter().map(|&cell| cell.to_owned()).collect();
        let rows = vec![row(&["Bolt", "12", "3.5", "TRUE"]), row(&["Nut", "40"])];
        assert_eq!(cells(&sheet.concat()), [("Sheet1".to_owned(), rows)]);
    }

    #[test]
    fn a_whole_workbook_can_lack_its_container() {
        let name = [&40u32.to_le_bytes()[..], &[0, 0, 2, 0, b'O', b'n']].concat();
        let head = [
            record(BOF, &words([0x0600, 5, 0, 0])),
            record(0x0085, &name),
            record(EOF, &[]),
        ]
        .concat();
        let data = [
            &record(BOF, &words([0x0600, 5, 0, 0]))[..],
            &record(
                0x0085,
                &[&(head.len() as u32).to_le_bytes()[..], &name[4..]].concat(),
            ),
            &record(EOF, &[]),
            &record(BOF, &words([0x0600, 0x0010, 0, 0])),
            &number(0, 0, 7.0),
            &record(EOF, &[]),
        ]
        .concat();
        assert_eq!(
            cells(&data),
            [("On".to_owned(), vec![vec![String::new(), "7".to_owned()]])]
        );
    }

    /// The looks of Excel 4 inside of a sheet of Excel 5: the second format is a date.
    #[test]
    fn formats_keep_their_numbers() {
        let data = [
            record(BOF, &words([0, 0x0010, 0, 0])),
            record(0x041e, b"\0\0\x07General"),
            record(0x041e, b"\0\0\x0ayyyy-mm-dd"),
            record(0x0443, &[0, 0, 1, 4]),
            record(0x0443, &[0, 1, 1, 4]),
            number(0, 1, 43831.0),
            record(EOF, &[]),
        ]
        .concat();
        assert_eq!(cells(&data)[0].1, [["", "2020-01-01"]]);
    }

    #[test]
    fn other_data_is_no_workbook() {
        let sheet = [record(BOF, &words([0, 0x0010, 0, 0])), label(0, b"Bolt")].concat();
        assert!(begins(&sheet));
        for end in 0..sheet.len() {
            assert!(!begins(&sheet[..end]), "{end}");
        }
        // Excel 2 to 4 need no help, and the rest is not Excel.
        for data in [
            &b"\x09\x04\x06\0\0\0\x10\0\0\0\x0a\0\0\0"[..],
            b"\t\x08 and more text than this",
            b"",
        ] {
            assert!(settle(data).is_none());
        }
        assert!(!begins(b"\t\0\t\0a table in UTF-16"));
        assert!(!begins(&[9; 64]));
    }

    /// No damage makes a panic or a file that grows.
    #[test]
    fn damaged_records_stay_harmless() {
        let whole = [
            record(BOF, &words([0, 0x0010, 0, 0])),
            record(0x041e, b"\0\0\x07General"),
            record(0x0443, &[0, 0, 1, 4]),
            label(0, "Schraube für Gerät".as_bytes()),
            number(1, 0, 1.0),
            record(EOF, &[]),
        ]
        .concat();
        for at in 0..whole.len() {
            for byte in [0, 1, 0x7f, 0xff] {
                let mut data = whole.clone();
                data[at] = byte;
                if let Some(file) = settle(&data) {
                    assert!(file.len() < 32 << 10);
                    let _ = XlsDocument::from_reader(Cursor::new(file));
                }
                let _ = settle(&data[..at]);
            }
        }
    }
}
