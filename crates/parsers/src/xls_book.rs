//! An old workbook, written as a new one.
//!
//! The reader of typed tables knows one kind of workbook, the package of XLSX parts. What it does
//! with links, notes, formulas, pictures, charts and hidden cells holds for the workbooks of Excel 2
//! to 2003 as well when they come to it as such a package. So the records are written as parts here,
//! in memory. No other program runs and nothing is calculated: the value of a formula is the one
//! that the file stores.
mod charts;
mod drawings;
pub(crate) mod formulas;
mod graph;
pub(crate) mod inventory;
mod parts;
pub(crate) mod plots;
pub(crate) mod sheets;
use super::visibility::tell_apart;
use super::{
    bands::Hiding,
    xls_flat,
    xls_pages::Page,
    xls_records::{Records, Shown, builtin, characters, long, record, whole, word},
    xls_texts::{Fonts, Pieces},
};
use charts::Chart;
use doctwill_core::{Error, Result, invalid, scripts};
use formulas::{Links, Version, letters};
use office_oxide::cfb::CfbReader;
use parts::Parts;
use std::{
    borrow::Cow,
    collections::{BTreeMap, HashMap, HashSet},
    io::Cursor,
};

const BOF: u16 = 0x0809;
/// The version of the records of Microsoft Graph, which are those of Excel 97 but for its sheet.
const GRAPH: u16 = 0x0680;
const EOF: u16 = 0x000a;
/// The format of a cell whose own one the file should name and does not. It could be one that shows
/// nothing, so the cell counts as one that does.
const SILENT: &str = ";;;";
/// The first number of a format that a workbook defines itself.
const OWN: u16 = 164;
const SHEETS: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const LINKS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
/// More folders than the path of a file can have
const FOLDERS: u16 = 255;

/// How much a workbook may hold.
#[derive(Clone, Copy)]
pub struct Caps {
    pub sheets: usize,
    pub cells: usize,
    pub merges: usize,
    /// Links, notes, formulas and drawings, each kind by itself.
    pub annotations: usize,
    /// The bytes of all parts together.
    pub bytes: usize,
    /// The points of each series of a chart.
    pub points: usize,
}

/// Takes something from the room for what a file repeats: a name in many formulas, a text at many
/// points of a chart. A few bytes say that it stands there once more, so a small file could fill the
/// memory. When the room is not enough nothing is left of it: then this and what follows is left out.
pub(crate) fn spend(room: &mut usize, size: usize) -> bool {
    let left = room.checked_sub(size);
    *room = left.unwrap_or_default();
    left.is_some()
}

/// A workbook as a package.
pub struct Book {
    pub package: Vec<u8>,
    /// What damaged records cost.
    pub warnings: Vec<String>,
}

/// How the cells of one XF look.
#[derive(Clone, Copy)]
struct Look {
    format: u16,
    /// The text goes on over the blank cells after it.
    centered: bool,
    /// The sheet does not tell the formula once it is protected.
    secret: bool,
}

/// An entry in the directory of sheets.
struct Entry {
    name: Option<String>,
    place: Option<usize>,
    state: Option<u8>,
    /// Whether it is one of cells, a chart or macros in cells, and no module of a program.
    leaf: bool,
}

/// What a workbook says before its first sheet.
struct Globals {
    version: Version,
    page: Page,
    fonts: Fonts,
    looks: Vec<Option<Look>>,
    codes: HashMap<u16, Option<String>>,
    date1904: bool,
    entries: Vec<Entry>,
    links: Links,
    /// The number of shared texts, and whether some are missing.
    texts: u32,
    cut: bool,
    /// The program that wrote the file leaves the results of formulas out.
    lazy: bool,
    /// Excel 2 before version 2.1: each cell names its format, and there is no table of looks.
    direct: bool,
    /// So it is on the sheet of Microsoft Graph too.
    graph: bool,
    /// How many points of a series of a chart are read.
    points: usize,
}

impl Globals {
    /// `texts` takes the texts that cells share, and says whether charts may need them again.
    fn read(
        stream: &[u8],
        version: Version,
        caps: &Caps,
        mut texts: Option<(&mut Parts, bool)>,
    ) -> Result<Self> {
        let old = version < Version::Five;
        let page = match version {
            Version::Eight => Page::default(),
            _ => Page::of(stream),
        };
        let mut globals = Self {
            version,
            page,
            fonts: Fonts::default(),
            looks: Vec::new(),
            codes: HashMap::new(),
            date1904: false,
            entries: Vec::new(),
            links: Links::new(version, page),
            texts: 0,
            cut: false,
            lazy: false,
            direct: false,
            graph: word(stream, 4) == Some(GRAPH),
            points: caps.points,
        };
        let mut formats = 0;
        let mut at = 0;
        while let Some((tag, data)) = record(stream, &mut at) {
            match tag {
                EOF => break,
                0x0022 => globals.date1904 = word(data, 0) == Some(1),
                // FONT
                0x0031 => {
                    let name = globals.brief(data.get(14..));
                    globals.fonts.add(data, name.as_deref());
                }
                // The name of who wrote it. xlwt, which calculates nothing, leaves out its length.
                0x005c => {
                    let count = word(data, 0).map_or(0, usize::from);
                    globals.lazy = version == Version::Eight && count > data.len();
                }
                0x0085 if !old => {
                    if globals.entries.len() >= caps.sheets {
                        return Err(Error::Limit("max_sheets", caps.sheets));
                    }
                    globals.entries.push(globals.entry(data));
                }
                // XF
                0x00e0 => {
                    let look = word(data, 2).zip(word(data, 4)).zip(word(data, 6));
                    let look = look.map(|((format, kind), place)| Look {
                        format,
                        centered: place & 7 == 6,
                        secret: kind & 2 != 0,
                    });
                    globals.add(look);
                }
                0x0043 if version == Version::Two => {
                    let look = data.get(2).map(|&format| Look {
                        format: OWN + u16::from(format & 0x3f),
                        centered: false,
                        secret: format & 0x80 != 0,
                    });
                    globals.add(look);
                }
                0x0243 | 0x0443 if old => {
                    let look = data.get(1).zip(data.get(2)).zip(data.get(4));
                    let look = look.map(|((&format, kind), place)| Look {
                        format: OWN + u16::from(format),
                        centered: place & 7 == 6,
                        secret: kind & 2 != 0,
                    });
                    globals.add(look);
                }
                // FORMAT. Before Excel 5 they are numbered in the order of the file.
                0x041e if !old => {
                    if let Some(id) = word(data, 0) {
                        let code = match version {
                            Version::Eight => {
                                let count = word(data, 2).zip(data.get(4));
                                count.and_then(|(count, &flags)| {
                                    let text = data.get(5..).filter(|_| flags <= 1)?;
                                    characters(text, count.into(), flags == 1)
                                })
                            }
                            _ => globals.brief(data.get(2..)),
                        };
                        globals.codes.insert(id, code);
                    }
                }
                0x001e | 0x041e if old => {
                    let start = if tag == 0x001e { 0 } else { 2 };
                    let code = globals.brief(data.get(start..));
                    globals.codes.insert(OWN + formats, code);
                    formats = (formats + 1).min(255);
                }
                // SST
                0x00fc if version == Version::Eight => {
                    if let Some((parts, keep)) = &mut texts {
                        globals.shared(Pieces::new(stream, &mut at, data), parts, *keep)?;
                    }
                }
                0x0018 | 0x0218 | 0x0017 | 0x0023 | 0x0223 | 0x01ae => {
                    let data = whole(stream, &mut at, data);
                    globals.links.record(tag, &data);
                }
                _ => {}
            }
        }
        // The format that Excel 3 and 4 name first is the usual one where the file has no word for it.
        if old {
            let usual = || Some("General".to_owned());
            globals.codes.entry(OWN).or_insert_with(usual);
        }
        if version == Version::Two && globals.looks.is_empty() {
            globals.direct = true;
            globals.looks = (0..64)
                .map(|format| {
                    Some(Look {
                        format: OWN + format,
                        centered: false,
                        secret: false,
                    })
                })
                .collect();
        }
        Ok(globals)
    }

    /// Cells name their look in two bytes. Those that no cell can name are left out.
    fn add(&mut self, look: Option<Look>) {
        if self.looks.len() <= usize::from(u16::MAX) {
            self.looks.push(look);
        }
    }

    /// Text behind one byte with its length. From Excel 97 on another one tells how wide it is,
    /// before that it is in the code page of the workbook.
    fn brief(&self, data: Option<&[u8]>) -> Option<String> {
        let (&count, text) = data?.split_first()?;
        match self.version {
            Version::Eight => {
                let (flags, text) = text.split_first()?;
                characters(text, count.into(), flags & 1 != 0)
            }
            _ => Some(self.page.letters(text.get(..count.into())?)),
        }
    }

    /// Text in that code page behind two bytes with its length.
    fn long(&self, data: &[u8]) -> Option<String> {
        let text = data.get(2..)?.get(..word(data, 0)?.into())?;
        Some(self.page.letters(text))
    }

    fn look(&self, look: u16) -> Option<Look> {
        if self.graph {
            return Some(Look {
                format: look,
                centered: false,
                secret: false,
            });
        }
        self.looks.get(usize::from(look)).copied().flatten()
    }

    /// The code of a number format. Nobody sees a number whose own one cannot be read.
    fn code(&self, format: u16) -> &str {
        match (self.codes.get(&format), builtin(format)) {
            (_, Some(code)) if matches!(format, 14 | 22) => code,
            (Some(code), _) => code.as_deref().unwrap_or(SILENT),
            (None, Some(code)) => code,
            (None, None) if format >= OWN => SILENT,
            (None, None) => "General",
        }
    }

    /// BOUNDSHEET
    fn entry(&self, data: &[u8]) -> Entry {
        let name = match self.version {
            Version::Eight => data.get(6).zip(data.get(7)).and_then(|(&count, flags)| {
                characters(data.get(8..)?, count.into(), flags & 1 != 0)
            }),
            _ => self.brief(data.get(6..)),
        };
        Entry {
            name,
            place: long(data, 0).map(|place| place as usize),
            state: data.get(4).map(|state| state & 3),
            leaf: data.get(5).is_some_and(|&kind| kind < 3),
        }
    }

    /// The table of the texts that cells share (MS-XLS 2.4.265).
    fn shared(&mut self, mut pieces: Pieces<'_>, parts: &mut Parts, keep: bool) -> Result<()> {
        parts.begin("xl/sharedStrings.xml".into());
        parts.write(format_args!("<sst xmlns=\"{SHEETS}\">"));
        self.texts = 0;
        _ = pieces.skip(4);
        let count = pieces.bytes().map_or(0, u32::from_le_bytes);
        // Some programs write a smaller count than there are.
        while let Some((text, runs)) = pieces.rich() {
            let text = self.fonts.plain(text, &runs);
            parts.raw(b"<si><t xml:space=\"preserve\">");
            if keep {
                parts.mark();
            }
            parts.text(&text);
            parts.raw(b"</t></si>");
            parts.check()?;
            self.texts += 1;
        }
        self.cut = self.texts < count;
        parts.raw(b"</sst>");
        parts.end()
    }

    /// The table of the looks of cells. Behind those of the file stands one for the cells whose own
    /// one is missing. It shows nothing, unless the file has none at all: then every cell is usual.
    fn styles(&self, parts: &mut Parts) -> Result<()> {
        let mut own: Vec<&str> = vec![SILENT];
        let mut numbers: HashMap<&str, usize> = HashMap::from([(SILENT, 0)]);
        let ids: Vec<usize> = (self.looks.iter())
            .map(|look| {
                let Some(look) = look else { return OWN.into() };
                let code = match (self.codes.get(&look.format), builtin(look.format)) {
                    // Excel writes these two in the order of the reader whatever the file says.
                    (_, Some(_)) if matches!(look.format, 14 | 22) => None,
                    (Some(code), _) => Some(code.as_deref().unwrap_or(SILENT)),
                    (None, None) if look.format >= OWN => Some(SILENT),
                    (None, _) => None,
                };
                let Some(code) = code else {
                    return look.format.into();
                };
                let number = *numbers.entry(code).or_insert_with(|| {
                    own.push(code);
                    own.len() - 1
                });
                usize::from(OWN) + number
            })
            .collect();
        parts.begin("xl/styles.xml".into());
        parts.write(format_args!("<styleSheet xmlns=\"{SHEETS}\"><numFmts>"));
        for (number, code) in (OWN.into()..).zip(own) {
            let number: usize = number;
            parts.write(format_args!("<numFmt numFmtId=\"{number}\" formatCode=\""));
            parts.value(code);
            parts.raw(b"\"/>");
        }
        parts.raw(b"</numFmts><cellXfs>");
        for (id, look) in ids.into_iter().zip(&self.looks) {
            parts.write(format_args!(
                "<xf numFmtId=\"{id}\" applyNumberFormat=\"1\""
            ));
            let Some(look) = look.filter(|look| look.centered || look.secret) else {
                parts.raw(b"/>");
                continue;
            };
            parts.raw(b" applyAlignment=\"1\" applyProtection=\"1\">");
            if look.centered {
                parts.raw(b"<alignment horizontal=\"centerContinuous\"/>");
            }
            if look.secret {
                parts.raw(b"<protection hidden=\"1\"/>");
            }
            parts.raw(b"</xf>");
        }
        let plain =
            self.looks.is_empty() && (self.version < Version::Five || self.codes.is_empty());
        let last = if plain { 0 } else { OWN };
        parts.write(format_args!(
            "<xf numFmtId=\"{last}\" applyNumberFormat=\"1\"/></cellXfs></styleSheet>"
        ));
        parts.end()
    }

    /// The style of a cell in that table.
    fn style(&self, look: u16) -> usize {
        usize::from(look).min(self.looks.len())
    }
}

/// What a cell holds, and for a formula its last result.
#[derive(Clone)]
pub(crate) enum Value {
    Number(f64),
    Shared(u32),
    Text(Box<str>),
    Bool(bool),
    Error(u8),
    /// A formula whose result is an empty text
    Empty,
    /// A formula that nobody has calculated yet
    Unknown,
}

struct Cell {
    row: u16,
    column: u16,
    look: u16,
    /// The place of its formula in the list of them, from 1.
    formula: u32,
    value: Value,
}

/// A link on some cells: the first and last row and column, and where it leads.
pub(super) struct Link {
    pub area: [u32; 4],
    pub address: Option<String>,
    place: Option<String>,
}

impl Link {
    /// Where it leads outside of the workbook
    pub fn outside(&self) -> Option<String> {
        let address = self.address.as_ref()?;
        Some(match &self.place {
            Some(place) if !address.contains('#') => format!("{address}#{place}"),
            _ => address.clone(),
        })
    }
}

/// A formula that belongs to an area of cells.
struct Common<'a> {
    kind: u16,
    area: [u16; 4],
    /// Its tokens and what follows them.
    tokens: (&'a [u8], &'a [u8]),
}

/// The records of a sheet.
#[derive(Default)]
struct Sheet<'a> {
    cells: Vec<Cell>,
    /// The tokens of each formula and what follows them.
    formulas: Vec<(&'a [u8], &'a [u8])>,
    common: HashMap<(u16, u16), Common<'a>>,
    /// The blank cells that a text before them can be centred over, in their order
    blank: Vec<(u16, u16)>,
    merges: Vec<[u16; 4]>,
    links: Vec<Link>,
    protected: bool,
    dialog: bool,
    cut: bool,
}

/// Puts cells into the order of their places. Of two records for one cell the later one counts.
fn settle(cells: &mut Vec<Cell>) {
    let place = |cell: &Cell| (cell.row, cell.column);
    if !cells.is_sorted_by(|a, b| place(a) < place(b)) {
        cells.reverse();
        cells.sort_by_key(place);
        cells.dedup_by_key(|cell| place(cell));
    }
}

/// The tokens of a formula behind a word with their length, and what follows them.
fn tokens(data: &[u8], at: usize) -> Option<(&[u8], &[u8])> {
    let size = word(data, at)?;
    data.get(at + 2..)?.split_at_checked(size.into())
}

fn float(data: &[u8]) -> Option<Value> {
    let number = f64::from_le_bytes(data.first_chunk().copied()?);
    Some(match number.is_finite() {
        true => Value::Number(number),
        // Excel has no such number.
        false => Value::Error(0x24),
    })
}

/// A number in four bytes (MS-XLS 2.5.217).
fn packed(data: &[u8]) -> Option<Value> {
    let bits = u32::from_le_bytes(data.first_chunk().copied()?);
    let number = match bits & 2 != 0 {
        true => f64::from(bits as i32 >> 2),
        false => f64::from_bits(u64::from(bits & !3) << 32),
    };
    float(&(if bits & 1 != 0 { number / 100. } else { number }).to_le_bytes())
}

fn four(data: &[u8]) -> Option<[u16; 4]> {
    Some([
        word(data, 0)?,
        word(data, 2)?,
        word(data, 4)?,
        word(data, 6)?,
    ])
}

/// The first and last row and the first and last column of an area, the columns in one byte each.
fn narrow(data: &[u8]) -> Option<[u16; 4]> {
    let columns = [*data.get(4)?, *data.get(5)?];
    let [left, right] = columns.map(u16::from);
    Some([word(data, 0)?, word(data, 2)?, left, right])
}

impl<'a> Sheet<'a> {
    /// The records from the first one of a sheet to its last one. `room` is how many cells may
    /// follow.
    fn read(
        stream: &'a [u8],
        mut at: usize,
        globals: &Globals,
        caps: &Caps,
        room: &mut usize,
    ) -> Result<Self> {
        let mut sheet = Self::default();
        let version = globals.version;
        let (old, wide) = (version < Version::Five, version == Version::Eight);
        _ = record(stream, &mut at);
        // The records of charts stand between a first and a last one of their own.
        let mut depth = 0usize;
        // The last formula, and whether its text follows.
        let mut last = None;
        let mut waits = false;
        // A BIFF2 cell can hide its formula even without an XF table.
        // The protection record may come after the cells.
        let mut protected = Vec::new();
        // The look of the cells of Excel 2 whose own number is too small for it
        let mut large = u16::MAX;
        loop {
            let Some((tag, data)) = record(stream, &mut at) else {
                sheet.cut = true;
                break;
            };
            match tag {
                BOF => depth += 1,
                EOF if depth > 0 => depth -= 1,
                EOF => break,
                _ if depth > 0 => {}
                // LABELSST
                0x00fd if wide => {
                    let index = long(data, 6);
                    let known = index.filter(|&index| index < globals.texts);
                    sheet.cut |= known.is_none();
                    sheet.cell(data, known.map(Value::Shared), room, caps)?;
                }
                // Some programs write the cells of a later version into a workbook of Excel 2.
                0x0203 => sheet.cell(data, data.get(6..).and_then(float), room, caps)?,
                0x027e => sheet.cell(data, data.get(6..).and_then(packed), room, caps)?,
                // MULRK
                0x00bd => {
                    let (row, first) = (word(data, 0), word(data, 2));
                    let cells = data.get(4..).unwrap_or_default().as_chunks::<6>().0;
                    for (cell, step) in cells.iter().zip(0..) {
                        let place = row.zip(first.and_then(|first| first.checked_add(step)));
                        let look = word(cell, 0).unwrap_or_default();
                        sheet.put(place, look, packed(&cell[2..]), room, caps)?;
                    }
                }
                // LABEL and RSTRING
                0x0204 | 0x00d6 => {
                    let text = data.get(6..).and_then(|text| match wide {
                        true => Pieces::new(stream, &mut at, text).string(),
                        false => globals.long(text),
                    });
                    let text = text.map(|text| Value::Text(text.into()));
                    sheet.cell(data, text, room, caps)?;
                }
                // BOOLERR
                0x0205 => sheet.cell(data, data.get(6..).and_then(truth), room, caps)?,
                // BLANK and MULBLANK
                0x0201 | 0x00be => {
                    let end = if tag == 0x0201 {
                        6
                    } else {
                        data.len().max(2) - 2
                    };
                    let looks = data.get(4..end).unwrap_or_default().as_chunks::<2>().0;
                    let place = word(data, 0).zip(word(data, 2));
                    if let Some((row, first)) = place {
                        for (look, column) in looks.iter().zip(first..256) {
                            sheet.center(globals, row, column, u16::from_le_bytes(*look), caps)?;
                        }
                    }
                }
                0x0206 | 0x0406 | 0x0006 if tag != 0x0006 || version != Version::Two => {
                    let value = data.get(6..14).and_then(|data| globals.result(data));
                    waits = matches!(value, Some(Value::Text(_)));
                    last = word(data, 0).zip(word(data, 2));
                    let formula = tokens(data, if old { 16 } else { 20 });
                    let formula = formula.unwrap_or_default();
                    let next = sheet.cells.len();
                    sheet.cell(data, value, room, caps)?;
                    if let Some(cell) = sheet.cells.get_mut(next) {
                        sheet.formulas.push(formula);
                        cell.formula = sheet.formulas.len() as u32;
                    } else {
                        // A short record must not attach its expression to the preceding cell.
                        waits = false;
                        last = None;
                    }
                }
                // The text of the last formula
                0x0207 => {
                    let text = match wide {
                        true => Pieces::new(stream, &mut at, data).string(),
                        false => globals.long(data),
                    };
                    sheet.said(std::mem::take(&mut waits), text);
                }
                // Excel 2 names the look of a cell in three bytes.
                0x0002..=0x0006 if version == Version::Two => {
                    let value = data.get(7..).and_then(|rest| match tag {
                        0x0002 => word(rest, 0).map(|n| Value::Number(n.into())),
                        0x0003 => float(rest),
                        0x0004 => globals.brief(Some(rest)).map(|s| Value::Text(s.into())),
                        0x0005 => truth(rest),
                        _ => rest.get(..8).and_then(|rest| globals.result(rest)),
                    });
                    waits = tag == 0x0006 && matches!(value, Some(Value::Text(_)));
                    let look = data.get(if globals.direct { 5 } else { 4 });
                    let look = match look.map(|look| look & 0x3f) {
                        Some(0x3f) if !globals.direct => large,
                        look => look.map_or(u16::MAX, u16::from),
                    };
                    let place = word(data, 0).zip(word(data, 2));
                    let next = sheet.cells.len();
                    sheet.put(place, look, value, room, caps)?;
                    if tag == 0x0006 {
                        let Some(cell) = sheet.cells.get_mut(next) else {
                            // A following STRING must never fill the preceding cell.
                            waits = false;
                            last = None;
                            continue;
                        };
                        // In BIFF2 the result is followed by one flag byte,
                        // a one-byte expression length and the token array.
                        let formula = data.get(16..).and_then(|rest| {
                            let (&size, body) = rest.split_first()?;
                            body.split_at_checked(usize::from(size))
                        });
                        sheet.formulas.push(formula.unwrap_or_default());
                        cell.formula = sheet.formulas.len() as u32;
                        last = place;
                        if data[4] & 0x80 != 0
                            || globals.look(look).is_none_or(|style| style.secret)
                        {
                            protected.push(next);
                        }
                    }
                }
                // IXFE
                0x0044 if version == Version::Two => large = word(data, 0).unwrap_or(u16::MAX),
                0x0007 if version == Version::Two => {
                    sheet.said(std::mem::take(&mut waits), globals.brief(Some(data)));
                }
                // ARRAY, SHRFMLA and TABLE
                0x0221 | 0x04bc | 0x0236 => {
                    let at = match tag {
                        0x04bc => 8,
                        _ if old => 8,
                        _ => 12,
                    };
                    let tokens = match tag {
                        0x0236 => Some(Default::default()),
                        _ => tokens(data, at),
                    };
                    if let Some(((area, tokens), place)) = narrow(data).zip(tokens).zip(last) {
                        let common = Common {
                            kind: tag,
                            area,
                            tokens,
                        };
                        sheet.common.insert(place, common);
                    }
                }
                0x00e5 => {
                    let areas = data.get(2..).unwrap_or_default().as_chunks::<8>().0;
                    let count = word(data, 0).map_or(0, usize::from);
                    for area in areas.iter().take(count) {
                        sheet.merges.extend(four(area).filter(|&area| proper(area)));
                    }
                    if sheet.merges.len() > caps.merges {
                        return Err(Error::Limit("max_merges", caps.merges));
                    }
                }
                0x01b8 => {
                    if sheet.links.len() >= caps.annotations {
                        return Err(Error::Limit("max_annotations", caps.annotations));
                    }
                    sheet
                        .links
                        .extend(link(data).filter(|link| proper(link.area)));
                }
                0x0012 => sheet.protected |= word(data, 0) != Some(0),
                // WSBOOL
                0x0081 => sheet.dialog |= data.first().is_some_and(|flags| flags & 0x10 != 0),
                _ => {}
            }
        }
        if sheet.protected {
            for i in protected {
                sheet.cells[i].formula = 0;
            }
        }
        settle(&mut sheet.cells);
        sheet
            .merges
            .sort_unstable_by_key(|&[top, _, left, _]| (top, left));
        sheet.blank.sort_unstable();
        sheet.blank.dedup();
        Ok(sheet)
    }

    /// A cell whose record begins with its place and the number of its look.
    fn cell(
        &mut self,
        data: &[u8],
        value: Option<Value>,
        room: &mut usize,
        caps: &Caps,
    ) -> Result<()> {
        let place = word(data, 0).zip(word(data, 2));
        self.put(place, word(data, 4).unwrap_or(u16::MAX), value, room, caps)
    }

    fn put(
        &mut self,
        place: Option<(u16, u16)>,
        look: u16,
        value: Option<Value>,
        room: &mut usize,
        caps: &Caps,
    ) -> Result<()> {
        let (Some((row, column @ 0..256)), Some(value)) = (place, value) else {
            self.cut = true;
            return Ok(());
        };
        *room = (room.checked_sub(1)).ok_or(Error::Limit("max_cells", caps.cells))?;
        self.cells.push(Cell {
            row,
            column,
            look,
            formula: 0,
            value,
        });
        Ok(())
    }

    /// The text that the last formula has for a result.
    fn said(&mut self, waits: bool, text: Option<String>) {
        self.cut |= waits && text.is_none();
        if let (true, Some(cell), Some(text)) = (waits, self.cells.last_mut(), text) {
            cell.value = Value::Text(text.into());
        }
    }

    /// A blank cell that a text before it can lie over.
    fn center(
        &mut self,
        globals: &Globals,
        row: u16,
        column: u16,
        look: u16,
        caps: &Caps,
    ) -> Result<()> {
        if column < 256 && globals.look(look).is_some_and(|look| look.centered) {
            if self.blank.len() >= caps.cells {
                return Err(Error::Limit("max_cells", caps.cells));
            }
            self.blank.push((row, column));
        }
        Ok(())
    }
}

/// Whether an area is one of a sheet.
fn proper<T: Into<u32>>(area: [T; 4]) -> bool {
    let [top, bottom, left, right] = area.map(Into::into);
    top <= bottom && left <= right && right < 256
}

/// A truth value or an error, with the byte that tells which of them.
fn truth(data: &[u8]) -> Option<Value> {
    Some(match data {
        [value, 0, ..] => Value::Bool(*value != 0),
        [code, _, ..] => Value::Error(*code),
        _ => return None,
    })
}

impl Globals {
    /// The stored result of a formula (MS-XLS 2.5.133). A text follows in a record of its own.
    fn result(&self, data: &[u8]) -> Option<Value> {
        if data.get(6..8)? != [0xff, 0xff] {
            return float(data);
        }
        Some(match data[0] {
            0 => Value::Text("".into()),
            1 => Value::Bool(data[2] != 0),
            2 => Value::Error(data[2]),
            _ if self.lazy => Value::Unknown,
            _ => Value::Empty,
        })
    }
}

/// A link (MS-XLS 2.4.140 and MS-OSHARED 2.3.7.1): the text that it shows and the name of a window
/// come first, then its address and the place inside the file.
pub(super) fn link(data: &[u8]) -> Option<Link> {
    /// Text up to its first zero.
    fn text(bytes: &[u8]) -> String {
        let units = bytes.as_chunks::<2>().0.iter();
        let units = units.map(|&unit| u16::from_le_bytes(unit));
        String::from_utf16_lossy(&units.take_while(|&unit| unit != 0).collect::<Vec<_>>())
    }
    fn take<'a>(rest: &mut &'a [u8], count: usize) -> Option<&'a [u8]> {
        let (data, more) = rest.split_at_checked(count)?;
        *rest = more;
        Some(data)
    }
    fn size(rest: &mut &[u8]) -> Option<usize> {
        Some(long(take(rest, 4)?, 0)? as usize)
    }
    fn string(rest: &mut &[u8]) -> Option<String> {
        let count = size(rest)?;
        take(rest, count.checked_mul(2)?).map(text)
    }
    /// The class of an object that names a file or an address, in its bytes.
    const URL: &[u8] = b"\xe0\xc9\xea\x79\xf9\xba\xce\x11\x8c\x82\0\xaa\0\x4b\xa9\x0b";
    const FILE: &[u8] = b"\x03\x03\0\0\0\0\0\0\xc0\0\0\0\0\0\0\x46";
    fn moniker(rest: &mut &[u8]) -> Option<String> {
        match take(rest, 16)? {
            URL => {
                let count = size(rest)?;
                take(rest, count).map(text)
            }
            FILE => {
                let up = word(take(rest, 2)?, 0).filter(|&up| up <= FOLDERS)?;
                let count = size(rest)?;
                let short = take(rest, count)?;
                take(rest, 24)?;
                let path = match size(rest)? {
                    0 => {
                        let end = short.iter().position(|&b| b == 0).unwrap_or(count);
                        Page::default().letters(&short[..end])
                    }
                    more => {
                        let mut more = take(rest, more)?;
                        let count = size(&mut more)?;
                        text(more.get(2..2 + count)?)
                    }
                };
                // As Excel writes it in a new workbook
                Some(
                    match path.starts_with("\\\\") || path.as_bytes().get(1) == Some(&b':') {
                        true => format!("file:///{path}"),
                        false => "../".repeat(up.into()) + &path.replace('\\', "/"),
                    },
                )
            }
            _ => None,
        }
    }
    let area = four(data)?.map(u32::from);
    let mut rest = data.get(24..)?;
    if size(&mut rest)? != 2 {
        return None;
    }
    let flags = size(&mut rest)?;
    for flag in [0x10, 0x80] {
        if flags & flag != 0 {
            string(&mut rest)?;
        }
    }
    let address = match flags & 0x101 {
        0x101 => Some(string(&mut rest)?),
        0x001 => Some(moniker(&mut rest)?),
        _ => None,
    };
    let place = match flags & 0x08 {
        0 => None,
        _ => string(&mut rest),
    };
    let some = |text: Option<String>| text.filter(|text| !text.is_empty());
    let link = Link {
        area,
        address: some(address),
        place: some(place),
    };
    (link.address.is_some() || link.place.is_some()).then_some(link)
}

/// A relation of one part to another one, or to an address outside.
struct Relation<'a> {
    kind: &'a str,
    target: Cow<'a, str>,
    outside: bool,
}

/// The relations of a part, numbered from 1.
fn relations(parts: &mut Parts, name: String, list: &[Relation<'_>]) -> Result<()> {
    if list.is_empty() {
        return Ok(());
    }
    parts.begin(name);
    parts.raw(
        b"<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">",
    );
    for (relation, id) in list.iter().zip(1..) {
        let kind = relation.kind;
        parts.write(format_args!(
            "<Relationship Id=\"rId{id}\" Type=\"{LINKS}/{kind}\" Target=\""
        ));
        parts.value(&relation.target);
        parts.raw(match relation.outside {
            true => b"\" TargetMode=\"External\"/>",
            false => b"\"/>",
        });
    }
    parts.raw(b"</Relationships>");
    parts.end()
}

fn inside<'a>(kind: &'a str, target: String) -> Relation<'a> {
    Relation {
        kind,
        target: target.into(),
        outside: false,
    }
}

fn address(row: u32, column: u32) -> String {
    format!("{}{}", letters(column), row + 1)
}

fn range<T: Into<u32>>(area: [T; 4]) -> String {
    let [top, bottom, left, right] = area.map(Into::into);
    match (top, left) == (bottom, right) {
        true => address(top, left),
        false => format!("{}:{}", address(top, left), address(bottom, right)),
    }
}

/// What follows the rows of a sheet: its protection, its merged areas and its links.
fn tail(
    parts: &mut Parts,
    protected: bool,
    merges: &[[u32; 4]],
    links: &[Link],
) -> Vec<Relation<'static>> {
    let mut list = Vec::new();
    if protected {
        parts.raw(b"<sheetProtection sheet=\"1\"/>");
    }
    if !merges.is_empty() {
        parts.raw(b"<mergeCells>");
        let areas = merges.iter().map(|&area| range(area));
        for area in areas.filter(|area| area.contains(':')) {
            parts.write(format_args!("<mergeCell ref=\"{area}\"/>"));
        }
        parts.raw(b"</mergeCells>");
    }
    if !links.is_empty() {
        parts.raw(b"<hyperlinks>");
        for link in links {
            let area = range(link.area);
            parts.write(format_args!("<hyperlink ref=\"{area}\""));
            if let Some(address) = &link.address {
                list.push(Relation {
                    kind: "hyperlink",
                    target: address.clone().into(),
                    outside: true,
                });
                parts.write(format_args!(" r:id=\"rId{}\"", list.len()));
            }
            if let Some(place) = &link.place {
                parts.raw(b" location=\"");
                parts.value(place);
                parts.raw(b"\"");
            }
            parts.raw(b"/>");
        }
        parts.raw(b"</hyperlinks>");
    }
    list
}

/// The part with the notes of a sheet.
fn comments<'t>(
    parts: &mut Parts,
    number: usize,
    notes: impl Iterator<Item = ((u32, u32), &'t str)>,
) -> Result<()> {
    parts.begin(format!("xl/comments{number}.xml"));
    parts.write(format_args!(
        "<comments xmlns=\"{SHEETS}\"><authors><author/></authors><commentList>"
    ));
    for ((row, column), text) in notes {
        let cell = address(row, column);
        parts.write(format_args!(
            "<comment ref=\"{cell}\" authorId=\"0\"><text><t xml:space=\"preserve\">"
        ));
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        parts.text(&scripts::plain(&text));
        parts.raw(b"</t></text></comment>");
    }
    parts.raw(b"</commentList></comments>");
    parts.end()
}

/// The parts of one sheet.
struct Writer<'a> {
    parts: &'a mut Parts,
    globals: &'a Globals,
    /// Whether the formulas are wanted, and not only those without a result.
    formulas: bool,
    missing: usize,
    room: &'a mut usize,
    columns: &'a [String],
}

impl Sheet<'_> {
    /// A formula and its tag. Nothing for a cell whose result belongs to
    /// another cell's array. For a count alone, skip decoding the tokens.
    fn formula(
        &self,
        cell: &Cell,
        links: Option<&Links>,
        room: &mut usize,
    ) -> Option<(Cow<'static, str>, String)> {
        let at = (cell.row, cell.column);
        let &(tokens, extra) = self.formulas.get(cell.formula.checked_sub(1)? as usize)?;
        // A token that points to the cell with the formula of an area
        let common = match tokens {
            [1 | 2, place @ ..] => {
                let place = word(place, 0).zip(word(place, 2));
                Some(place.and_then(|place| Some((place, self.common.get(&place)?))))
            }
            _ => None,
        };
        if let Some(Some((origin, area))) = common
            && area.kind != 0x04bc
            && origin != at
        {
            return None;
        }
        let Some(links) = links else {
            return Some((Cow::Borrowed("<f>"), String::new()));
        };
        let (tag, text) = match common {
            None => (Cow::Borrowed("<f>"), links.text(tokens, extra, None, room)),
            Some(None) => (Cow::Borrowed("<f>"), None),
            Some(Some((_, common))) if common.kind == 0x04bc => {
                let (tokens, extra) = common.tokens;
                let text = links.text(tokens, extra, Some(at), room);
                (Cow::Borrowed("<f>"), text)
            }
            Some(Some((_, common))) => {
                let area = range(common.area);
                let (tokens, extra) = common.tokens;
                match common.kind {
                    0x0236 => (format!("<f t=\"dataTable\" ref=\"{area}\">").into(), None),
                    _ => (
                        format!("<f t=\"array\" ref=\"{area}\">").into(),
                        links.text(tokens, extra, Some(at), room),
                    ),
                }
            }
        };
        Some((tag, text.unwrap_or_default()))
    }
}

impl Writer<'_> {
    fn cell(&mut self, sheet: &Sheet<'_>, cell: &Cell, visible: bool) {
        let unknown = matches!(cell.value, Value::Unknown);
        let formula = match self.formulas || unknown {
            true => sheet.formula(cell, Some(&self.globals.links), self.room),
            false => None,
        };
        let formula = formula.filter(|(_, text)| {
            if self.globals.version == Version::Two && text.is_empty() {
                self.missing += usize::from(visible);
                return false;
            }
            true
        });
        if unknown && formula.is_none() {
            return;
        }
        let kind = match cell.value {
            Value::Number(_) | Value::Unknown => "",
            Value::Shared(_) => "\" t=\"s",
            Value::Text(_) | Value::Empty => "\" t=\"str",
            Value::Bool(_) => "\" t=\"b",
            Value::Error(_) => "\" t=\"e",
        };
        let column = &self.columns[usize::from(cell.column)];
        let (row, style) = (u32::from(cell.row) + 1, self.globals.style(cell.look));
        let parts = &mut *self.parts;
        parts.write(format_args!("<c r=\"{column}{row}\" s=\"{style}{kind}\">"));
        if let Some((tag, text)) = formula {
            parts.raw(tag.as_bytes());
            parts.text(&text);
            parts.raw(b"</f>");
        }
        if !unknown {
            parts.raw(b"<v>");
            match &cell.value {
                Value::Number(number) => parts.raw(formulas::number(*number).as_bytes()),
                Value::Shared(index) => parts.write(format_args!("{index}")),
                Value::Text(text) => parts.text(text),
                Value::Bool(value) => parts.raw(if *value { b"1" } else { b"0" }),
                Value::Error(code) => parts.raw(formulas::error(*code).as_bytes()),
                Value::Empty | Value::Unknown => {}
            }
            parts.raw(b"</v>");
        }
        parts.raw(b"</c>");
    }

    /// The part of a sheet of cells. `drawing` tells whether pictures or charts lie on it.
    fn sheet(
        &mut self,
        number: usize,
        sheet: &Sheet<'_>,
        shown: &Shown,
        unclear: bool,
        drawing: bool,
    ) -> Result<Vec<Relation<'static>>> {
        self.parts.begin(format!("xl/worksheets/sheet{number}.xml"));
        self.parts.write(format_args!(
            "<worksheet xmlns=\"{SHEETS}\" xmlns:r=\"{LINKS}\">"
        ));
        let mut columns = shown.hidden_columns().peekable();
        if columns.peek().is_some() {
            self.parts.raw(b"<cols>");
            for (first, last) in columns {
                self.parts.write(format_args!(
                    "<col min=\"{first}\" max=\"{last}\" width=\"0\" hidden=\"1\"/>"
                ));
            }
            self.parts.raw(b"</cols>");
        }
        self.parts.raw(b"<sheetData>");
        let mut cells = sheet.cells.iter().peekable();
        let mut blank = sheet.blank.iter().peekable();
        let last = sheet.cells.last().map_or(0, |cell| u32::from(cell.row) + 1);
        for row in 0..last {
            let filled = cells.peek().is_some_and(|cell| u32::from(cell.row) == row);
            let hidden = unclear || shown.row(row);
            // Of the blank rows only those are told that have a record of their own.
            if !filled && (unclear || !shown.hides(row)) {
                continue;
            }
            let (number, flag) = (row + 1, if hidden { "\" hidden=\"1" } else { "" });
            self.parts.write(format_args!("<row r=\"{number}{flag}\">"));
            while let Some(cell) = cells.next_if(|cell| u32::from(cell.row) == row) {
                let visible = cell.formula != 0
                    && self.globals.version == Version::Two
                    && !hidden
                    && !shown.column(u32::from(cell.column));
                self.cell(sheet, cell, visible);
                // The blank cells after a text that goes on over them
                let look = self.globals.look(cell.look);
                if look.is_some_and(|look| look.centered) {
                    let mut place = (cell.row, cell.column);
                    let style = self.globals.style(cell.look);
                    while blank.next_if(|&&at| at <= place).is_some() {}
                    while blank.next_if(|&&at| at == (place.0, place.1 + 1)).is_some() {
                        place.1 += 1;
                        let column = &self.columns[usize::from(place.1)];
                        self.parts
                            .write(format_args!("<c r=\"{column}{number}\" s=\"{style}\"/>"));
                    }
                }
            }
            self.parts.raw(b"</row>");
            self.parts.check()?;
        }
        self.parts.raw(b"</sheetData>");
        let merges: Vec<_> = sheet
            .merges
            .iter()
            .map(|area| area.map(u32::from))
            .collect();
        let mut list = tail(self.parts, sheet.protected, &merges, &sheet.links);
        if drawing {
            list.push(inside(
                "drawing",
                format!("../drawings/drawing{number}.xml"),
            ));
            self.parts
                .write(format_args!("<drawing r:id=\"rId{}\"/>", list.len()));
        }
        self.parts.raw(b"</worksheet>");
        self.parts.end()?;
        Ok(list)
    }
}

/// Whether a file is a worksheet of Excel 2. Each of its cells says itself how it looks.
pub(super) fn is_of_excel_2(bytes: &[u8]) -> bool {
    word(bytes, 0) == Some(0x0009) && word(bytes, 6) == Some(0x0010)
}

/// The records of a workbook, and whether they stand alone, without a compound file.
fn stream(bytes: &[u8]) -> Result<(Cow<'_, [u8]>, Version)> {
    workbook_stream(bytes, None)
}

/// The original stream can already be in memory from the visibility pass.
fn workbook_stream(bytes: &[u8], held: Option<Vec<u8>>) -> Result<(Cow<'_, [u8]>, Version)> {
    let version = match word(bytes, 0) {
        Some(0x0009) => Some(Version::Two),
        Some(0x0209) => Some(Version::Three),
        Some(0x0409) => Some(Version::Four),
        _ => None,
    };
    if let Some(version) = version {
        return Ok((bytes.into(), version));
    }
    let stream = if let Some(stream) = held {
        stream
    } else {
        let mut file = CfbReader::new(Cursor::new(bytes)).map_err(invalid)?;
        let name = ["Workbook", "Book"].into_iter();
        let name = name.into_iter().find(|name| file.has_stream(name));
        let name = name.ok_or_else(|| invalid("the file holds no workbook"))?;
        file.open_stream(name).map_err(invalid)?
    };
    let version = match (word(&stream, 0), word(&stream, 4)) {
        (Some(BOF), Some(0x0600 | GRAPH)) => Version::Eight,
        _ => Version::Five,
    };
    Ok((stream.into(), version))
}

/// The version of a workbook that is locked with a password, or that holds nothing to read, is an
/// error. `formulas` asks for the text of all formulas; without it only those come that have no
/// result.
pub fn read(bytes: &[u8], caps: &Caps, formulas: bool) -> Result<Book> {
    let error = match read_book(bytes, caps, formulas) {
        Err(Error::Invalid(reason))
            if bytes.starts_with(crate::xls_transfer::CFB)
                && !reason.contains("password")
                && !reason.contains("encrypted") =>
        {
            reason
        }
        other => return other,
    };
    let limits = doctwill_core::Limits {
        max_input_bytes: caps.bytes,
        max_archive_bytes: caps.bytes,
        ..Default::default()
    };
    let repaired = crate::xls_transfer::repair(bytes, limits).map_err(|error| match error {
        Error::Limit(..) => Error::Limit("max_total_bytes", caps.bytes),
        other => other,
    })?;
    let Some(repair) = repaired else {
        return Err(Error::Invalid(error));
    };
    let remaining = Caps {
        bytes: caps.bytes - repair.copy.len(),
        ..*caps
    };
    let mut book = read_book(&repair.copy, &remaining, formulas)?;
    book.warnings.insert(0, repair.notice.to_owned());
    Ok(book)
}

fn read_book(bytes: &[u8], caps: &Caps, formulas: bool) -> Result<Book> {
    let settled = xls_flat::settle(bytes);
    let bytes = settled.as_deref().unwrap_or(bytes);
    let (records, clear, held) = Records::workbook(bytes, true, true);
    let bytes = clear.as_deref().unwrap_or(bytes);
    let (stream, version) = workbook_stream(bytes, held)?;
    if clear.is_none() && locked(&stream) {
        return Err(invalid("password-protected workbook"));
    }
    if records.sheets.is_empty() {
        return Err(invalid("the workbook holds no sheet that can be read"));
    }
    let mut parts = Parts::new(caps.bytes);
    let sheets_with_charts = (0..records.sheets.len()).flat_map(|index| records.charts_on(index));
    let mut starts = sheets_with_charts.peekable();
    let keep = starts.peek().is_some();
    let mut globals = Globals::read(&stream, version, caps, Some((&mut parts, keep)))?;
    let (list, missing) = sheets(&records, &mut globals);
    if list.len() > caps.sheets {
        return Err(Error::Limit("max_sheets", caps.sheets));
    }
    globals.styles(&mut parts)?;
    let mut art = drawings::Art::new(&records);
    let mut room = caps.bytes / 8;
    let mut charts = Vec::new();
    for start in starts {
        if charts.len() >= caps.annotations {
            return Err(Error::Limit("max_annotations", caps.annotations));
        }
        charts.push(Chart::read(&stream, start, &globals, &mut room));
        art.charts.insert(start, charts.len());
    }
    // The charts and series that take values from the cells of each sheet
    let mut asking: HashMap<usize, Vec<(usize, usize)>> = HashMap::new();
    for (chart, at) in charts.iter().zip(0..) {
        for (sheet, series) in chart.asks() {
            asking.entry(sheet).or_default().push((at, series));
        }
    }
    let mut warnings = Vec::new();
    if records.cut {
        warnings.push("The workbook ends early. What follows is missing.".to_owned());
    }
    if !missing.is_empty() {
        let more = if missing.len() > 5 { ", ..." } else { "" };
        let names = missing[..missing.len().min(5)].join(", ");
        warnings.push(format!(
            "Sheets that the file names and does not hold: {names}{more}."
        ));
    }
    let columns: Vec<_> = (0..256).map(letters).collect();
    let (mut cells, mut merges) = (caps.cells, 0);
    let mut kinds = Vec::new();
    for (entry, number) in list.iter().zip(1..) {
        let shown = &records.sheets[entry.index];
        let name = &entry.name;
        globals.links.here = entry.entry;
        let chart = entry.kind == Some(0x0020);
        let sheet = match chart {
            true => Sheet::default(),
            false => Sheet::read(&stream, shown.start, &globals, caps, &mut cells)?,
        };
        merges += sheet.merges.len();
        if merges > caps.merges {
            return Err(Error::Limit("max_merges", caps.merges));
        }
        if let Some((entry, asking)) = entry.entry.and_then(|at| Some((at, asking.get(&at)?))) {
            let cells = charts::Cells {
                cells: &sheet.cells,
                shown,
                globals: &globals,
            };
            for &(chart, series) in asking {
                charts[chart].fill(series, entry, &cells, &mut room);
            }
        }
        if sheet.cut && !records.cut {
            warnings.push(format!(
                "A cell record on sheet {name} is cut short. Some values may be missing."
            ));
        }
        // Excel 2 says with each cell what the reader of the records leaves open for the sheet.
        let unclear = shown
            .unclear
            .filter(|what| version != Version::Two || *what != "values");
        if let Some(what) = unclear {
            warnings.push(format!(
                "All of sheet {name} counts as hidden: it hides {what}, and the file does not say which."
            ));
        }
        let drawn = art.write(
            &mut parts,
            number,
            entry.index,
            chart.then_some(shown.start),
            caps,
            &mut room,
        )?;
        let kind = match (chart, sheet.dialog) {
            (true, _) => "chartsheet",
            (_, true) => "dialogsheet",
            _ => "worksheet",
        };
        kinds.push(kind);
        let mut writer = Writer {
            parts: &mut parts,
            globals: &globals,
            formulas,
            missing: 0,
            room: &mut room,
            columns: &columns,
        };
        let list = match kind {
            "worksheet" => {
                let mut list = writer.sheet(number, &sheet, shown, unclear.is_some(), drawn)?;
                if writer.missing > 0 {
                    let count = writer.missing;
                    let what = if count == 1 { "formula" } else { "formulas" };
                    warnings.push(format!(
                        "Left out {count} XLS {what} that could not be read."
                    ));
                }
                let notes = shown.notes.iter().filter(|note| {
                    note.cell.1 < 256
                        && !note.text.is_empty()
                        && !shown.disputed.contains(&note.cell)
                });
                let notes: BTreeMap<_, _> =
                    notes.map(|note| (note.cell, note.text.as_str())).collect();
                if !notes.is_empty() {
                    let notes = notes.into_iter();
                    let notes =
                        notes.map(|((row, column), text)| ((row.into(), column.into()), text));
                    comments(&mut parts, number, notes)?;
                    list.push(inside("comments", format!("../comments{number}.xml")));
                }
                list
            }
            _ => {
                parts.begin(format!("xl/{kind}s/sheet{number}.xml"));
                parts.write(format_args!(
                    "<{kind} xmlns=\"{SHEETS}\" xmlns:r=\"{LINKS}\">"
                ));
                let mut list = Vec::new();
                if drawn {
                    parts.raw(b"<drawing r:id=\"rId1\"/>");
                    list.push(inside(
                        "drawing",
                        format!("../drawings/drawing{number}.xml"),
                    ));
                }
                parts.write(format_args!("</{kind}>"));
                parts.end()?;
                list
            }
        };
        let folder = format!("xl/{kind}s/_rels/sheet{number}.xml.rels");
        relations(&mut parts, folder, &list)?;
    }
    if globals.cut {
        warnings.push("The table of texts ends early. Some values may be missing.".to_owned());
    }
    for (chart, number) in charts.iter().zip(1..) {
        parts.begin(format!("xl/charts/chart{number}.xml"));
        chart.write(&mut parts, &globals, &mut room)?;
        parts.end()?;
    }
    if room == 0 {
        let what = "Some formulas or values of charts are left out";
        warnings.push(format!(
            "{what}: the file repeats more than max_total_bytes={} allows.",
            caps.bytes
        ));
    }
    let sheets = list.iter().zip(&kinds);
    let frame = Frame {
        date1904: globals.date1904,
        undrawn: records.undrawn(),
        texts: globals.texts > 0,
        sheets: sheets
            .map(|(sheet, &kind)| (sheet.name.as_str(), sheet.state, kind))
            .collect(),
    };
    frame.write(&mut parts)?;
    Ok(Book {
        package: parts.finish()?,
        warnings,
    })
}

/// Whether the records are written in code.
fn locked(stream: &[u8]) -> bool {
    let mut at = 0;
    while let Some((tag, _)) = record(stream, &mut at) {
        match tag {
            0x002f => return true,
            EOF => break,
            _ => {}
        }
    }
    false
}

/// A sheet with its place among the records and in the directory.
struct Listed {
    name: String,
    state: &'static str,
    index: usize,
    entry: Option<usize>,
    kind: Option<u16>,
}

/// The sheets in the order of the directory, and the names of those that it holds no records of. A
/// sheet that no entry points to has the entry in its place, as the document converter reads it, or
/// comes last.
fn sheets(records: &Records, globals: &mut Globals) -> (Vec<Listed>, Vec<String>) {
    let starts: HashSet<_> = records.sheets.iter().map(|sheet| sheet.start).collect();
    let mut free = globals.entries.iter().enumerate();
    let mut free = free
        .by_ref()
        .filter(|(_, entry)| entry.place.is_none_or(|place| !starts.contains(&place)));
    let mut list: Vec<_> = (records.sheets.iter().enumerate())
        .map(|(index, sheet)| {
            let own = |entry: &Entry| entry.place == Some(sheet.start);
            let at = globals.entries.iter().position(own);
            let at = at.or_else(|| free.next().map(|(at, _)| at));
            let entry = at.map(|at| &globals.entries[at]);
            let state = match (sheet.open, entry.and_then(|entry| entry.state)) {
                (Some(true), _) => "visible",
                (_, Some(2)) => "veryHidden",
                _ => "hidden",
            };
            let name = entry.and_then(|entry| entry.name.clone());
            Listed {
                name: name.unwrap_or_default(),
                state,
                index,
                entry: at,
                kind: sheet.kind,
            }
        })
        .collect();
    let missing = free.filter(|(_, entry)| entry.leaf);
    let missing = missing
        .filter_map(|(_, entry)| entry.name.clone())
        .collect();
    list.sort_by_key(|sheet| sheet.entry.unwrap_or(usize::MAX));
    let names = list.iter_mut();
    tell_apart(names.map(|s| (&mut s.name, s.state == "visible")).collect());
    // Formulas count the entries of the directory, also those of modules with macros.
    let entries = globals.entries.iter();
    let mut names: Vec<_> = entries
        .map(|entry| entry.name.clone().unwrap_or_default())
        .collect();
    for sheet in &list {
        if let Some(entry) = sheet.entry {
            names[entry].clone_from(&sheet.name);
        }
    }
    globals.links.sheets(names);
    (list, missing)
}

/// What the parts that hold the others together say.
struct Frame<'a> {
    date1904: bool,
    /// No picture and no chart shows.
    undrawn: bool,
    /// Whether there are texts that cells share.
    texts: bool,
    /// Each sheet by its name, its state and its kind.
    sheets: Vec<(&'a str, &'static str, &'static str)>,
}

impl Frame<'_> {
    fn write(&self, parts: &mut Parts) -> Result<()> {
        parts.begin("xl/workbook.xml".into());
        let dates = if self.date1904 { " date1904=\"1\"" } else { "" };
        let objects = if self.undrawn {
            " showObjects=\"none\""
        } else {
            ""
        };
        parts.write(format_args!(
            "<workbook xmlns=\"{SHEETS}\" xmlns:r=\"{LINKS}\"><workbookPr{dates}{objects}/><sheets>"
        ));
        for ((name, state, _), number) in self.sheets.iter().zip(1..) {
            parts.raw(b"<sheet name=\"");
            parts.value(name);
            parts.write(format_args!(
                "\" sheetId=\"{number}\" state=\"{state}\" r:id=\"rId{number}\"/>"
            ));
        }
        parts.raw(b"</sheets></workbook>");
        parts.end()?;
        let sheets = self.sheets.iter().zip(1..);
        let mut rels: Vec<_> = sheets
            .map(|((_, _, kind), number)| inside(kind, format!("{kind}s/sheet{number}.xml")))
            .collect();
        rels.push(inside("styles", "styles.xml".into()));
        if self.texts {
            rels.push(inside("sharedStrings", "sharedStrings.xml".into()));
        }
        relations(parts, "xl/_rels/workbook.xml.rels".into(), &rels)?;
        let main = inside("officeDocument", "xl/workbook.xml".into());
        relations(parts, "_rels/.rels".into(), &[main])?;
        let types = "http://schemas.openxmlformats.org/package/2006/content-types";
        let kind = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml";
        parts.begin("[Content_Types].xml".into());
        parts.write(format_args!(
            "<Types xmlns=\"{types}\"><Default Extension=\"xml\" ContentType=\"application/xml\"/>\
             <Override PartName=\"/xl/workbook.xml\" ContentType=\"{kind}\"/></Types>"
        ));
        parts.end()
    }
}
