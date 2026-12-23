//! Direct BIFF8 input for the typed workbook reader. Calamine decodes
//! the cell records. The companion pass keeps the XF and visibility
//! information that is absent from a calamine Range.
use super::{
    unseen::Unseen,
    worksheet::{Across, across},
    xls_records::style,
    xls_texts::{Fonts, Pieces},
};
use calamine::{Data, DataRef, Reader, SheetType, SheetVisible, Xls, XlsError, XlsOptions};
use doctwill_core::{Error, Result, invalid};
use ooxml_numfmt::{DateSystem, FormatOptions};
use std::collections::{BTreeSet, HashMap};
use std::io::{Cursor, Read};

pub struct Book {
    pub date1904: bool,
    pub formats: HashMap<u16, String>,
    pub sheets: Vec<Sheet>,
}

pub type Cell = (u32, &'static str, u16, String);

pub struct Sheet {
    pub name: String,
    pub state: &'static str,
    pub hidden_rows: BTreeSet<u32>,
    pub hidden_columns: Vec<(u32, u32)>,
    /// The texts that go on over the blank cells after them
    pub across: Vec<Across>,
    pub merges: Vec<String>,
    pub rows: Vec<(u32, Vec<Cell>)>,
    /// The cells that do not show their value.
    pub unseen: Vec<String>,
}

fn word(bytes: &[u8], pos: usize) -> Result<u16> {
    let b = bytes
        .get(pos..pos + 2)
        .ok_or_else(|| invalid("truncated BIFF record"))?;
    Ok(u16::from_le_bytes([b[0], b[1]]))
}

pub(super) fn record<'a>(bytes: &'a [u8], pos: &mut usize) -> Result<(u16, &'a [u8])> {
    let tag = word(bytes, *pos)?;
    let size = word(bytes, *pos + 2)? as usize;
    *pos += 4;
    let data = bytes
        .get(*pos..*pos + size)
        .ok_or_else(|| invalid("truncated BIFF payload"))?;
    *pos += size;
    Ok((tag, data))
}

fn format_code(bytes: &[u8]) -> Result<Option<String>> {
    let chars = word(bytes, 2)? as usize;
    let Some(&flag) = bytes.get(4) else {
        return Err(invalid("missing format flags"));
    };
    if flag > 1 {
        return Ok(None);
    }
    if flag == 0 {
        Ok(bytes
            .get(5..5 + chars)
            .map(|v| v.iter().copied().map(char::from).collect()))
    } else {
        Ok(bytes.get(5..5 + chars * 2).and_then(|v| {
            String::from_utf16(
                &v.as_chunks::<2>()
                    .0
                    .iter()
                    .map(|b| u16::from_le_bytes([b[0], b[1]]))
                    .collect::<Vec<_>>(),
            )
            .ok()
        }))
    }
}

#[derive(Default)]
struct Metadata {
    hidden_rows: BTreeSet<u32>,
    /// Where rows without a record of their own are hidden, the rows that have one.
    own: Option<BTreeSet<u32>>,
    hidden_columns: Vec<(u32, u32)>,
    formats: HashMap<(u32, u32), u16>,
    centered: BTreeSet<(u32, u32)>,
}

impl Metadata {
    fn read(
        bytes: &[u8],
        mut pos: usize,
        xf: &[(u16, bool)],
        limit: usize,
    ) -> Result<Option<Self>> {
        let (tag, header) = record(bytes, &mut pos)?;
        if tag != 0x0809 || word(header, 0)? != 0x0600 || word(header, 2)? != 0x0010 {
            return Ok(None);
        }
        let mut result = Metadata::default();
        let mut count = 0usize;
        // The columns that their records show. The others have the usual width, which can be none.
        let (mut open, mut bare) = ([false; 256], false);
        loop {
            let (tag, body) = record(bytes, &mut pos)?;
            match tag {
                0x000a => break,
                // Formulas, annotations, drawings, and nested substreams
                // require the rich reader. Never silently flatten them.
                0x0006 | 0x001c | 0x005d | 0x00ec | 0x01b8 | 0x0809 | 0x0221 | 0x04bc => {
                    return Ok(None);
                }
                0x0225 if word(body, 0)? & 2 != 0 => result.own = Some(BTreeSet::new()),
                0x0208 => {
                    let row = word(body, 0)? as u32 + 1;
                    if word(body, 12)? & 0x20 != 0 {
                        result.hidden_rows.insert(row);
                    }
                    if let Some(own) = &mut result.own {
                        own.insert(row);
                    }
                }
                // A column without a width does not show either.
                0x007d if word(body, 8)? & 1 != 0 || word(body, 4)? == 0 => {
                    let (first, last) = (word(body, 0)? as u32, word(body, 2)? as u32);
                    if first > last || last > 256 {
                        return Err(invalid("invalid BIFF column range"));
                    }
                    result.hidden_columns.push((first + 1, last.min(255) + 1));
                }
                0x007d => {
                    let (first, last) = (word(body, 0)? as usize, word(body, 2)? as usize);
                    let columns = open.get_mut(first..=last.min(255));
                    columns.into_iter().for_each(|columns| columns.fill(true));
                }
                // STANDARDWIDTH, behind the cells
                0x0099 => bare = word(body, 0).is_ok_and(|width| width == 0),
                // Blank and MulBlank cells can extend a visual header
                // across columns. They are not extra values or real merges.
                0x0201 | 0x00be => {
                    let r = word(body, 0)? as u32 + 1;
                    let c = word(body, 2)? as u32 + 1;
                    let n = if tag == 0x0201 {
                        1
                    } else {
                        if body.len() < 8 || body.len() % 2 != 0 {
                            return Err(invalid("invalid MulBlank record"));
                        }
                        (body.len() - 6) / 2
                    };
                    if c + n as u32 > 257 {
                        return Err(invalid("BIFF blank outside bounds"));
                    }
                    for j in 0..n {
                        if xf.get(word(body, 4 + 2 * j)? as usize).is_some_and(|x| x.1) {
                            result.centered.insert((r, c + j as u32));
                        }
                    }
                    if result.centered.len() > limit {
                        return Err(Error::Limit("max_cells", limit));
                    }
                }
                0x0203 | 0x0204 | 0x0205 | 0x027e | 0x00fd | 0x00d6 | 0x00bd => {
                    let row = word(body, 0)? as u32;
                    let col = word(body, 2)? as u32;
                    let n = if tag == 0x00bd {
                        if body.len() < 12 || (body.len() - 6) % 6 != 0 {
                            return Err(invalid("invalid MulRK record"));
                        }
                        (body.len() - 6) / 6
                    } else {
                        1
                    };
                    if col + n as u32 > 256 {
                        return Err(invalid("BIFF column outside bounds"));
                    }
                    count += n;
                    if count > limit {
                        return Err(Error::Limit("max_cells", limit));
                    }
                    for j in 0..n {
                        let id = word(body, 4 + j * 6)? as usize;
                        let Some(&(fmt, center)) = xf.get(id) else {
                            return Err(invalid("a cell has no style"));
                        };
                        if center {
                            result.centered.insert((row + 1, col + j as u32 + 1));
                        }
                        if fmt != 0 {
                            result.formats.insert((row, col + j as u32), fmt);
                        }
                    }
                }
                _ => {}
            }
        }
        if bare {
            let others = (1..).zip(open).filter(|(_, open)| !open);
            let others = others.map(|(column, _)| (column, column));
            result.hidden_columns.extend(others);
        }
        Ok(Some(result))
    }
}

fn number(n: f64) -> String {
    if n == 0. {
        return "0".to_owned();
    }
    n.to_string()
}

/// None explicitly selects the compatibility route for rich BIFF records.
/// Malformed data, encryption and budget errors remain hard failures.
pub fn read(
    bytes: &[u8],
    max_sheets: usize,
    max_cells: usize,
    max_value: usize,
    max_merges: usize,
) -> Result<Option<Book>> {
    // Only claim standard little-endian compound files (major version
    // 3 or 4). An OLE magic prefix alone is not a BIFF8 workbook.
    if bytes.len() < 512 || !matches!(word(bytes, 26)?, 3 | 4) || word(bytes, 28)? != 0xfffe {
        return Ok(None);
    }
    let mut container = cfb::CompoundFile::open(Cursor::new(bytes)).map_err(invalid)?;
    if !container.is_stream("Workbook") {
        return Ok(None);
    }
    let mut raw = Vec::new();
    container
        .open_stream("Workbook")?
        .take(bytes.len() as u64 + 1)
        .read_to_end(&mut raw)?;
    if raw.len() > bytes.len() {
        return Err(invalid("invalid BIFF stream size"));
    }
    let mut pos = 0;
    let (tag, head) = record(&raw, &mut pos)?;
    if tag != 0x0809 || word(head, 0)? != 0x0600 || word(head, 2)? != 0x0005 {
        return Ok(None);
    }
    let mut xf = Vec::new();
    let mut fonts = Fonts::default();
    let mut formats = HashMap::new();
    let mut offsets = Vec::new();
    let mut clear = None;
    loop {
        let (tag, b) = record(&raw, &mut pos)?;
        match tag {
            0x000a => break,
            0x002f => {
                let copy = super::xls_filepass::open(bytes, &mut raw, "Workbook")
                    .ok_or_else(|| invalid("password-protected workbook"))?;
                clear = Some(copy);
            }
            0x0085 => {
                if offsets.len() >= max_sheets {
                    return Err(Error::Limit("max_sheets", max_sheets));
                }
                offsets.push((word(b, 0)? as usize) | ((word(b, 2)? as usize) << 16));
            }
            0x0031 => fonts.add(b, None),
            0x00e0 => xf.push((word(b, 2)?, word(b, 6)? & 7 == 6)),
            // The reader used here tells nothing of the fonts in a text.
            0x00fc if fonts.raise(Pieces::new(&raw, &mut pos, b)) => return Ok(None),
            0x041e => {
                formats.insert(word(b, 0)?, format_code(b)?);
            }
            _ => {}
        }
    }
    let mut unique = std::collections::HashSet::new();
    let mut details = Vec::new();
    for offset in offsets {
        if !unique.insert(offset) || offset < pos {
            return Err(invalid("invalid BIFF sheet offset"));
        }
        let Some(meta) = Metadata::read(&raw, offset, &xf, max_cells)? else {
            return Ok(None);
        };
        details.push(meta);
    }
    drop(raw);
    let bytes = clear.as_deref().unwrap_or(bytes);
    let mut options = XlsOptions::default();
    options.max_cells = max_cells;
    let mut reader = Xls::new_with_options(Cursor::new(bytes), options).map_err(|e| match e {
        XlsError::CellLimitExceeded { .. } => Error::Limit("max_cells", max_cells),
        _ => invalid(e),
    })?;
    let names = reader.sheets_metadata().to_vec();
    if names.len() != details.len() {
        return Err(invalid("inconsistent BIFF sheet directory"));
    }
    // This reader knows a sheet by its name alone.
    let mut each = std::collections::HashSet::new();
    if !(names.iter()).all(|sheet| each.insert(sheet.name.to_lowercase())) {
        return Ok(None);
    }
    let options = FormatOptions {
        date_system: match reader.has_1904_epoch() {
            true => DateSystem::Date1904,
            false => DateSystem::Date1900,
        },
        ..Default::default()
    };
    let mut styles = HashMap::new();
    let mut sheets = Vec::new();
    let mut merges = 0;
    for (sheet, mut meta) in names.into_iter().zip(details) {
        if sheet.typ != SheetType::WorkSheet {
            return Ok(None);
        }
        let area = reader.worksheet_range(&sheet.name).map_err(invalid)?;
        let (first, left) = area.start().unwrap_or_default();
        let mut spans = reader
            .merge_cells_by_sheet_name(&sheet.name)
            .map_err(invalid)?;
        spans.sort_by_key(|span| span.start);
        let mut unseen = Unseen::new(spans.clone(), Vec::new());
        let mut told = Vec::new();
        let mut rows = Vec::new();
        for (i, row) in area.rows().enumerate() {
            let mut cells = Vec::new();
            let r = first + i as u32;
            for (j, data) in row.iter().enumerate() {
                let c = left + j as u32;
                let (ty, text, value) = match data {
                    Data::Empty => continue,
                    Data::Int(n) => ("n", n.to_string(), DataRef::Int(*n)),
                    Data::Float(n) if n.is_finite() => ("n", number(*n), DataRef::Float(*n)),
                    Data::DateTime(n) => ("n", number(n.as_f64()), DataRef::DateTime(*n)),
                    Data::Bool(b) => ("b", u8::from(*b).to_string(), DataRef::Bool(*b)),
                    Data::Error(e) => ("e", e.to_string(), DataRef::Error(e.clone())),
                    Data::String(s) => ("literal", s.clone(), DataRef::SharedString(s)),
                    _ => return Ok(None),
                };
                if text.len() > max_value {
                    return Err(Error::Limit("max_value_bytes", max_value));
                }
                let fmt = meta.formats.get(&(r, c)).copied().unwrap_or_default();
                let shown = styles.entry(fmt).or_insert_with(|| style(fmt, &formats));
                match shown {
                    Some(shown) => {
                        unseen.text((r, c), Some(&value), 0, Some(shown), &options);
                    }
                    // The file does not say how the cell shows, and it could show nothing.
                    None => _ = unseen.cells.insert((r, c)),
                }
                cells.push((c + 1, ty, fmt, text));
            }
            if !cells.is_empty() {
                if meta.own.as_ref().is_some_and(|own| !own.contains(&(r + 1))) {
                    meta.hidden_rows.insert(r + 1);
                }
                let row = r + 1;
                let blank = |column| cells.binary_search_by_key(&column, |cell| cell.0).is_err();
                let centered = meta.centered.range((row, 0)..(row + 1, 0));
                told.extend(across(
                    row,
                    centered.map(|&(_, column)| (column, blank(column))),
                ));
                told.truncate(max_merges);
                rows.push((row, cells));
            }
        }
        let state = match sheet.visible {
            SheetVisible::Visible => "visible",
            SheetVisible::Hidden => "hidden",
            SheetVisible::VeryHidden => "veryHidden",
        };
        merges += spans.len();
        if merges > max_merges {
            return Err(Error::Limit("max_merges", max_merges));
        }
        let ranges = spans
            .into_iter()
            .map(|s| {
                format!(
                    "{}:{}",
                    super::spreadsheet::address(s.start.0, s.start.1),
                    super::spreadsheet::address(s.end.0, s.end.1)
                )
            })
            .collect();
        sheets.push(Sheet {
            name: sheet.name,
            state,
            rows,
            merges: ranges,
            hidden_rows: meta.hidden_rows,
            hidden_columns: meta.hidden_columns,
            across: told,
            unseen: std::mem::take(&mut unseen.silent()[0]),
        });
    }
    let formats = formats.into_iter();
    Ok(Some(Book {
        date1904: reader.has_1904_epoch(),
        formats: formats.filter_map(|(id, code)| Some((id, code?))).collect(),
        sheets,
    }))
}
