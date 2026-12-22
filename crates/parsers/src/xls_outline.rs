//! What office_oxide tells about a legacy workbook apart from its cells.
//!
//! Its own tree holds a paragraph with a span for every cell. The tables are written from the cells
//! themselves, see `xls`, so all that is needed of them here is where one stands.
use office_oxide::{
    ir::{
        DocumentIR, Element, Heading, Image, ImageFormat, InlineContent, Metadata, Note, Paragraph,
        Section, Table, TextSpan,
    },
    xls::{CellValue, Sheet, XlsDocument},
};

/// So many cells under merged ones are looked at before the tree itself has to tell.
const COVERED: usize = 64;

fn span(text: &str) -> Vec<InlineContent> {
    vec![InlineContent::Text(TextSpan::plain(text))]
}

fn line(text: &str) -> Element {
    Element::Paragraph(Paragraph {
        content: span(text),
        ..Default::default()
    })
}

/// Whether a sheet has a table: some cell shows text and is not covered by a merged one. Nothing if
/// that takes more than a few looks.
fn table(sheet: &Sheet) -> Option<bool> {
    let mut covered = 0;
    for (r, row) in sheet.rows.iter().enumerate() {
        for (c, value) in row.iter().enumerate() {
            if matches!(value, CellValue::Empty)
                || (sheet.display_text(r, c)).is_none_or(|text| text.is_empty())
            {
                continue;
            }
            let hides = |&(r0, r1, c0, c1): &(u16, u16, u16, u16)| {
                let (rows, columns) = (r0.min(r1)..=r0.max(r1), c0.min(c1)..=c0.max(c1));
                let first = (usize::from(*rows.start()), usize::from(*columns.start()));
                let inside = |at: usize, all: &std::ops::RangeInclusive<u16>| {
                    u16::try_from(at).is_ok_and(|at| all.contains(&at))
                };
                first != (r, c) && inside(r, &rows) && inside(c, &columns)
            };
            if !sheet.merged_cells.iter().any(hides) {
                return Some(true);
            }
            covered += 1;
            if covered == COVERED {
                return None;
            }
        }
    }
    (covered == 0).then_some(false)
}

/// The name of a cell, such as `AB7`.
fn name(row: u16, column: u16) -> String {
    let (mut letters, mut rest) = (Vec::new(), u32::from(column) + 1);
    while rest > 0 {
        rest -= 1;
        letters.push(char::from(b'A' + (rest % 26) as u8));
        rest /= 26;
    }
    let letters: String = letters.into_iter().rev().collect();
    format!("{letters}{}", u32::from(row) + 1)
}

/// The tree of a workbook, with an empty table for each one that has cells.
pub(crate) fn read(book: &XlsDocument) -> Option<DocumentIR> {
    let mut sections = Vec::with_capacity(book.sheets.len() + 1);
    for sheet in &book.sheets {
        // A chart sheet has no cells. Its text is that of the chart.
        let mut elements: Vec<_> = (sheet.chart_text.iter())
            .map(|text| line(text.trim()))
            .collect();
        if table(sheet)? {
            elements.push(Element::Table(Table::default()));
        }
        elements.extend(sheet.comments.iter().enumerate().map(|(id, comment)| {
            let cell = name(comment.row, comment.col);
            Element::Endnote(Note {
                id: id as u32,
                marker: Some(match &comment.author {
                    Some(author) => format!("{cell} ({author})"),
                    None => cell,
                }),
                author: comment.author.clone(),
                content: vec![line(&comment.text)],
            })
        }));
        sections.push(Section {
            title: Some(sheet.name.clone()),
            elements,
            hidden: sheet.hidden,
            ..Default::default()
        });
    }
    // The file does not say here where its pictures stand, so they follow the last sheet.
    if sections.is_empty() && !book.images().is_empty() {
        sections.push(Section::default());
    }
    if let Some(last) = sections.last_mut() {
        last.elements.extend(book.images().iter().map(|image| {
            Element::Image(Image {
                data: Some(image.data.clone()),
                format: ImageFormat::from_blip(&image.format),
                ..Default::default()
            })
        }));
    }
    if !book.chart_text().is_empty() {
        let charts = book.chart_text().iter().enumerate();
        let charts = charts.flat_map(|(i, text)| {
            let heading = Element::Heading(Heading {
                level: 3,
                content: span(&format!("Chart {}", i + 1)),
                ..Default::default()
            });
            [heading, line(text)]
        });
        sections.push(Section {
            title: Some("Charts".to_owned()),
            elements: charts.collect(),
            ..Default::default()
        });
    }
    if sections.is_empty() && !book.notices().is_empty() {
        sections.push(Section::default());
    }
    if let Some(last) = sections.last_mut() {
        last.elements
            .extend(book.notices().iter().map(|text| line(text)));
    }
    Some(DocumentIR {
        metadata: Metadata {
            text_truncated: book.truncated(),
            warnings: book.warnings().to_vec(),
            ..Default::default()
        },
        sections,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use office_oxide::{Document, DocumentFormat};
    use std::io::{Cursor, Write};

    fn record(tag: u16, data: &[u8]) -> Vec<u8> {
        let size = (data.len() as u16).to_le_bytes();
        [&tag.to_le_bytes()[..], &size, data].concat()
    }

    fn words(tag: u16, data: &[u16]) -> Vec<u8> {
        let data: Vec<_> = data.iter().flat_map(|n| n.to_le_bytes()).collect();
        record(tag, &data)
    }

    fn cell(row: u16, column: u16, text: &str) -> Vec<u8> {
        let numbers = [row, column, 0, text.len() as u16];
        let mut data: Vec<_> = numbers.iter().flat_map(|n| n.to_le_bytes()).collect();
        data.push(0);
        data.extend(text.as_bytes());
        record(0x0204, &data)
    }

    /// A workbook with these sheets, each hidden or not.
    fn workbook(sheets: &[(bool, Vec<Vec<u8>>)]) -> Vec<u8> {
        let (first, last) = (
            |kind| words(0x0809, &[0x0600, kind, 0, 0]),
            record(0x000a, &[]),
        );
        let sheets = sheets.iter().map(|(hidden, records)| {
            let sheet = [first(0x0010), records.concat(), last.clone()].concat();
            (*hidden, sheet)
        });
        let sheets: Vec<_> = sheets.collect();
        let mut stream = first(0x0005);
        let mut place = stream.len() + 13 * sheets.len() + last.len();
        for (n, (hidden, sheet)) in sheets.iter().enumerate() {
            let mut data = (place as u32).to_le_bytes().to_vec();
            data.extend([u8::from(*hidden), 0, 1, 0, b'A' + n as u8]);
            stream.extend(record(0x0085, &data));
            place += sheet.len();
        }
        stream.extend(last);
        stream.extend(sheets.into_iter().flat_map(|(_, sheet)| sheet));
        let mut file = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
        let mut book = file.create_stream("Workbook").unwrap();
        book.write_all(&stream).unwrap();
        drop(book);
        file.flush().unwrap();
        file.into_inner().into_inner()
    }

    /// Which sheets of the outline have a table. The rest of it is what the whole tree holds.
    fn tables(file: Vec<u8>) -> Option<Vec<bool>> {
        let document = Document::from_reader(Cursor::new(file), DocumentFormat::Xls).unwrap();
        let outline = read(document.as_xls().unwrap())?;
        let mut whole = document.to_ir();
        for section in &mut whole.sections {
            section.sheet_kind = None;
            for element in &mut section.elements {
                if let Element::Table(table) = element {
                    assert!(!table.rows.is_empty());
                    *table = Table::default();
                }
            }
        }
        assert_eq!(outline.sections, whole.sections);
        assert_eq!(outline.metadata.warnings, whole.metadata.warnings);
        assert_eq!(
            outline.metadata.text_truncated,
            whole.metadata.text_truncated
        );
        let table = |section: &Section| matches!(section.elements.first(), Some(Element::Table(_)));
        Some(outline.sections.iter().map(table).collect())
    }

    #[test]
    fn an_outline_says_where_the_tables_of_a_workbook_stand() {
        let merged = words(0x00e5, &[1, 0, 1, 0, 1]);
        let file = workbook(&[
            (
                false,
                vec![cell(0, 0, "anchor"), cell(1, 1, "covered"), merged.clone()],
            ),
            (false, vec![]),
            (true, vec![cell(300, 7, "hidden")]),
            (false, vec![cell(2, 2, "")]),
            (
                false,
                vec![cell(0, 1, "covered"), cell(4, 0, "below"), merged.clone()],
            ),
        ]);
        let expected = [true, false, true, false, true];
        assert_eq!(tables(file).unwrap(), expected);
        // With nothing but covered cells the tree itself has to tell.
        let file = workbook(&[(false, vec![cell(0, 1, "covered"), merged])]);
        assert_eq!(tables(file), None);
    }

    #[test]
    fn a_cell_has_the_name_that_a_worksheet_shows() {
        let names = [(0, 0), (6, 25), (6, 26), (9, 255), (65_535, 701)];
        let names = names.map(|(row, column)| name(row, column));
        assert_eq!(names, ["A1", "Z7", "AA7", "IV10", "ZZ65536"]);
    }
}
