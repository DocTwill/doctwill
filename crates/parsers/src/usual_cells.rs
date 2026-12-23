//! The values and formulas of a worksheet whose cells all have the [`usual`] form.
//!
//! A sheet is read twice, for its values and formulas and for its styles, and calamine takes most of
//! the time of a large workbook for that. [`Cells`] gives the same for such a sheet: the scan of the
//! sheet has looked at all of its cells before. Should one be otherwise all the same, this reader
//! gives up, and calamine reads the workbook from the beginning.
use super::{
    office::encoding::needs_conversion,
    spreadsheet::Book,
    threads,
    usual::{self, Cell, Group, Kind, Miss, Tag, Window},
    visibility::{Hidden, Usual, local},
};
use calamine::{
    CellErrorType, DataRef, ExcelDateTime, ExcelDateTimeType, Style, XlsxCellFormulaMetadataRecord,
    XlsxCellReader, XlsxError, XlsxFormulaMetadata,
};
use doctwill_core::{Result, invalid};
use quick_xml::{
    Reader,
    escape::unescape,
    events::{BytesStart, BytesText, Event},
};
use std::{
    borrow::Cow,
    cell::{self, OnceCell},
    collections::{HashMap, HashSet, VecDeque},
    io::{self, BufRead, BufReader, Cursor, Read},
};
use zip::{CompressionMethod, ZipArchive};

/// Where the workbook and its shared texts usually are. Calamine looks for the texts beside the
/// workbook.
const WORKBOOK: &str = "xl/workbook.xml";
const STRINGS: &str = "xl/sharedStrings.xml";

/// Cells that take fewer bytes are left to calamine: to open the package costs more than they do.
const WORTH: usize = 16 << 10;
/// Cells that take more bytes than this are read on several threads, up to so many others, in pieces
/// of this size. A cell seldom takes fewer bytes than these.
const MANY: usize = 512 << 10;
const OTHERS: usize = 3;
const PIECE: usize = 64 << 10;
const LEAST: usize = 16;
/// Calamine keeps the shared texts as well. A larger table, or one so many times larger than the cells
/// that use it, is not worth to be kept twice.
const TEXTS: u64 = 64 << 20;
const TIMES: u64 = 16;

/// Opens the sheets of a workbook.
pub(super) struct Sheets<'a> {
    bytes: &'a [u8],
    /// The part of the shared texts, and the size of the cells that use it.
    shared: Option<String>,
    needed: u64,
    is_1904: bool,
    table: OnceCell<Option<Table<'a>>>,
    gave_up: &'a cell::Cell<bool>,
}

impl<'a> Sheets<'a> {
    /// `bytes` is the package that `book` reads, and `shared` the part of its shared texts. Where
    /// this reader gives up, it says so in `gave_up`, and nothing that was read counts.
    pub fn new(
        bytes: &'a [u8],
        shared: Option<String>,
        sheets: &HashMap<String, Hidden>,
        book: &Book<'_>,
        gave_up: &'a cell::Cell<bool>,
    ) -> Self {
        let needs = |sheet: &Hidden| {
            let cells = sheet.cells.as_ref().filter(|_| sheet.uses_strings);
            cells.map_or(0, |cells| cells.span.len() as u64)
        };
        Self {
            bytes,
            shared,
            needed: sheets.values().map(needs).sum(),
            is_1904: book.has_1904_epoch(),
            table: OnceCell::new(),
            gave_up,
        }
    }

    /// The cells of a sheet, from their beginning.
    pub fn cells<'t, 'b>(
        &'t self,
        book: &'t mut Book<'b>,
        name: &str,
        sheet: &'t Hidden,
    ) -> Result<Source<'t, 'b>> {
        // It also looks at what stands before the cells, and it has the styles.
        let calamine = book.worksheet_cells_reader(name).map_err(invalid)?;
        let usual = sheet.cells.as_ref();
        let usual = usual.filter(|usual| usual.span.len() >= WORTH);
        let own = usual.and_then(|usual| {
            let table = || Table::new(self, calamine.styles());
            let table = self.table.get_or_init(table).as_ref()?;
            let texts = !sheet.uses_strings || table.strings.is_some();
            texts.then(|| table.cells(&sheet.part, usual)).flatten()
        });
        Ok(Source {
            calamine,
            own,
            gave_up: self.gave_up,
        })
    }
}

/// The cells of a sheet, in the order of the file.
pub(super) struct Source<'a, 'b> {
    calamine: XlsxCellReader<'a, Cursor<&'b [u8]>>,
    own: Option<Cells<'a>>,
    gave_up: &'a cell::Cell<bool>,
}

/// Gives the cells one after the other.
pub(super) type Next<'n, T> = dyn FnMut() -> Result<Option<T>> + 'n;

impl<'a, 'b> Source<'a, 'b> {
    pub fn styles(&self) -> &[Style] {
        self.calamine.styles()
    }

    /// Lets `read` ask for the values and formulas.
    pub fn formulas<R>(
        self,
        read: impl FnOnce(&mut Next<'_, XlsxCellFormulaMetadataRecord<'a>>) -> R,
    ) -> R {
        self.each(
            XlsxCellReader::next_cell_with_formula_metadata,
            |cell, table, at| {
                let formula = match &cell.formula {
                    Some(formula) => Some(metadata(&formula.group, formula.text)?),
                    None => None,
                };
                Some(XlsxCellFormulaMetadataRecord {
                    pos: at,
                    value: table.value(cell)?,
                    formula,
                })
            },
            read,
        )
    }

    /// Lets `read` ask for the values, each with the number of its style.
    pub fn styled<R>(
        self,
        read: impl FnOnce(&mut Next<'_, (calamine::Cell<DataRef<'a>>, usize)>) -> R,
    ) -> R {
        self.each(
            XlsxCellReader::next_cell_with_style_id,
            |cell, table, at| {
                let value = calamine::Cell::new(at, table.value(cell)?);
                Some((value, cell.style.unwrap_or(0) as usize))
            },
            read,
        )
    }

    fn each<T: Send, R>(
        mut self,
        other: impl Fn(
            &mut XlsxCellReader<'a, Cursor<&'b [u8]>>,
        ) -> std::result::Result<Option<T>, XlsxError>,
        take: impl Fn(&Cell<'_>, &'a Table<'a>, (u32, u32)) -> Option<T> + Sync,
        read: impl FnOnce(&mut Next<'_, T>) -> R,
    ) -> R {
        let gives_up = || {
            self.gave_up.set(true);
            invalid("a cell of another form")
        };
        match self.own {
            None => read(&mut || other(&mut self.calamine).map_err(invalid)),
            Some(own) if own.many && threads::free(OTHERS) > 0 => {
                let (table, prefix) = (own.table, own.prefix);
                let mut pieces = Pieces::new(own.input, own.size, prefix, PIECE);
                threads::flow(
                    OTHERS,
                    || Piece::new(PIECE),
                    |piece| pieces.next(piece),
                    |piece| piece.lex(prefix, |cell, at| take(cell, table, at)),
                    |next| {
                        let mut piece = Piece::new(0);
                        read(&mut || {
                            loop {
                                if let Some(cell) = piece.found.pop_front() {
                                    return Ok(Some(cell));
                                }
                                let before = piece.end;
                                match (next(&mut piece), piece.end, before) {
                                    (true, End::Other, _) => return Err(gives_up()),
                                    (true, ..) => (),
                                    (false, _, End::Seen) => return Ok(None),
                                    (false, ..) => return Err(gives_up()),
                                }
                            }
                        })
                    },
                )
            }
            Some(own) => {
                let mut cells = own.one_by_one();
                read(&mut || cells.next(&take).map_err(|Other| gives_up()))
            }
        }
    }
}

/// What the cells of a workbook refer to.
struct Table<'a> {
    bytes: &'a [u8],
    package: ZipArchive<Cursor<&'a [u8]>>,
    /// The shared texts, if a sheet needs them and they are not too long.
    strings: Option<Strings>,
    /// For each style whether its numbers are dates or lengths of time.
    clocks: Vec<Option<ExcelDateTimeType>>,
    is_1904: bool,
}

impl<'a> Table<'a> {
    /// Nothing if some of it cannot be told as calamine tells it.
    fn new(sheets: &Sheets<'a>, styles: &[Style]) -> Option<Self> {
        let mut package = ZipArchive::new(Cursor::new(sheets.bytes)).ok()?;
        // For calamine two names are one if they differ in the case of letters or in the kind of
        // slashes.
        let plain = |byte: &u8| match byte {
            b'\\' => b'/',
            byte => byte.to_ascii_lowercase(),
        };
        let mut names = HashSet::new();
        let mut new = |name: &[u8]| names.insert(name.iter().map(plain).collect::<Vec<u8>>());
        if !package.file_names_raw().all(&mut new) {
            return None;
        }
        let relations = crate::tree::text(&mut package, "_rels/.rels").ok()?;
        let relations = crate::tree::parse(&relations).ok()?;
        let mut main = relations.descendants().filter(|relation| {
            let kind = relation.attribute("Type");
            kind.is_some_and(|kind| kind.ends_with("/relationships/officeDocument"))
        });
        let usual = |target: &str| target.strip_prefix('/').unwrap_or(target) == WORKBOOK;
        if !main.all(|relation| relation.attribute("Target").is_some_and(usual)) {
            return None;
        }
        let mut table = Self {
            bytes: sheets.bytes,
            package,
            strings: None,
            clocks: Vec::new(),
            is_1904: sheets.is_1904,
        };
        table.clocks = table.clocks(styles)?;
        if sheets.needed > 0 {
            let part = sheets.shared.as_deref()?;
            if !part.eq_ignore_ascii_case(STRINGS) {
                return None;
            }
            let size = table.package.clone().by_name(part).ok()?.size();
            if size <= TEXTS.min(TIMES * sheets.needed) {
                // One that is longer than it says ends too early, and then nothing comes of it.
                table.strings = Some(Strings::read(table.part(part)?.take(size))?);
            }
        }
        Some(table)
    }

    /// A part as it is unpacked. Its checksum was compared when the workbook was looked at first.
    fn part(&self, name: &str) -> Option<Box<dyn Read + Send + 'a>> {
        let mut package = self.package.clone();
        let file = package.by_name(name).ok()?;
        let start = usize::try_from(file.data_start()?).ok()?;
        let size = usize::try_from(file.compressed_size()).ok()?;
        let packed = self.bytes.get(start..start.checked_add(size)?)?;
        match file.compression() {
            CompressionMethod::Stored => Some(Box::new(packed)),
            CompressionMethod::Deflated => {
                Some(Box::new(flate2::bufread::DeflateDecoder::new(packed)))
            }
            _ => None,
        }
    }

    fn cells<'t>(&'t self, part: &str, cells: &'t Usual) -> Option<Cells<'t>> {
        let mut input = self.part(part)?;
        let before = cells.span.start as u64;
        let read = io::copy(&mut (&mut input).take(before), &mut io::sink()).ok()?;
        (read == before).then(|| Cells {
            input,
            size: cells.span.len(),
            many: cells.placed && cells.span.len() >= MANY,
            prefix: cells.prefix.as_bytes(),
            table: self,
        })
    }

    /// The stored value of a cell.
    fn value(&self, cell: &Cell<'_>) -> Option<DataRef<'_>> {
        Some(match (cell.kind, cell.value) {
            (_, None) => DataRef::Empty,
            (Kind::Text, Some(text)) => DataRef::String(unescaped(&plain(text)?).into_owned()),
            (Kind::Inline(kept), Some(text)) => {
                DataRef::String(unescaped(trimmed(&plain(text)?, kept)).into_owned())
            }
            (Kind::Error, Some(text)) => {
                let error = text.parse();
                DataRef::Error(error.unwrap_or_else(|_| CellErrorType::Other(text.to_owned())))
            }
            (_, Some("")) => DataRef::Empty,
            (Kind::Shared, Some(text)) => {
                DataRef::SharedString(self.strings.as_ref()?.get(text.parse().ok()?)?)
            }
            (Kind::Truth, Some(text)) => DataRef::Bool(text == "1"),
            (Kind::Number, Some(text)) => {
                let number = text.parse().ok()?;
                let clock = cell
                    .style
                    .and_then(|style| *self.clocks.get(style as usize)?);
                match clock {
                    Some(clock) => {
                        DataRef::DateTime(ExcelDateTime::new(number, clock, self.is_1904))
                    }
                    None => DataRef::Float(number),
                }
            }
        })
    }

    /// For each style whether its numbers are dates or lengths of time.
    fn clocks(&self, styles: &[Style]) -> Option<Vec<Option<ExcelDateTimeType>>> {
        let own = OnceCell::new();
        let own = || own.get_or_init(|| self.formats()).as_ref();
        let clock = |(at, style): (usize, &Style)| {
            let Some(format) = style.number_format.as_ref() else {
                // A style that names no format shows a number as it is. Where the name of the format is
                // no number, calamine has not told which one it takes.
                let (_, named) = own()?;
                return (!named.get(at)?).then_some(None);
            };
            // These have a code of their own in each country, and calamine takes all of them for
            // dates, unless the workbook sets a code. It tells the code `General` for them, which is
            // also one that a workbook can set.
            if let Some(id @ (27..=36 | 50..=58)) = format.format_id
                && format.format_code == "General"
            {
                let (formats, _) = own()?;
                let date = !formats.contains(&id.to_string());
                return Some(date.then_some(ExcelDateTimeType::DateTime));
            }
            Some(dated(&format.format_code))
        };
        styles.iter().enumerate().map(clock).collect()
    }

    /// The numbers of the formats that the workbook sets, and for each style of its cells whether it
    /// names a format.
    fn formats(&self) -> Option<(HashSet<String>, Vec<bool>)> {
        let part = self.part("xl/styles.xml")?;
        let mut xml = Reader::from_reader(BufReader::new(part));
        let (mut buf, mut formats, mut named) = (Vec::new(), HashSet::new(), Vec::new());
        let mut inside = false;
        loop {
            buf.clear();
            match xml.read_event_into(&mut buf).ok()? {
                Event::Start(tag) | Event::Empty(tag) => match local(tag.name().as_ref()) {
                    "numFmt" if !inside => {
                        let id = tag.try_get_attribute("numFmtId").ok()?;
                        formats.extend(id.map(|id| id.value.into_owned()));
                    }
                    "cellXfs" => inside = true,
                    "xf" if inside => {
                        named.push(tag.try_get_attribute("numFmtId").ok()?.is_some());
                    }
                    _ => (),
                },
                Event::End(tag) if local(tag.name().as_ref()) == "cellXfs" => {
                    return Some((formats, named));
                }
                Event::Eof => return Some((formats, named)),
                _ => (),
            }
        }
    }
}

/// The cells of a sheet that nobody has read yet.
struct Cells<'a> {
    /// The part from its first cell on, and what the cells take of it.
    input: Box<dyn Read + Send + 'a>,
    size: usize,
    /// Whether they are worth several threads. For that, each has to say where it stands.
    many: bool,
    prefix: &'a [u8],
    table: &'a Table<'a>,
}

impl<'a> Cells<'a> {
    fn one_by_one(self) -> OneByOne<'a> {
        OneByOne {
            input: Window::new(self.input),
            prefix: self.prefix,
            table: self.table,
            at: (0, 0),
            over: false,
        }
    }
}

/// A cell has another form than the scan has found.
struct Other;

struct OneByOne<'a> {
    input: Window<Box<dyn Read + Send + 'a>>,
    prefix: &'a [u8],
    table: &'a Table<'a>,
    /// Where a cell stands that does not say it.
    at: (u32, u32),
    over: bool,
}

impl<'a> OneByOne<'a> {
    /// What `take` makes of the next cell and its place.
    #[inline]
    fn next<T>(
        &mut self,
        take: impl Fn(&Cell<'_>, &'a Table<'a>, (u32, u32)) -> Option<T>,
    ) -> std::result::Result<Option<T>, Other> {
        let (table, prefix) = (self.table, self.prefix);
        while !self.over {
            let next = self.at;
            let cell = self.input.look(|seen| {
                let cell = usual::cell(seen, prefix)?;
                let at = cell.place.unwrap_or(next);
                let found = take(&cell, table, at).ok_or(Miss::Other)?;
                Ok((found, at.1, cell.size))
            });
            if let Some((found, column, size)) = cell {
                self.input.consume(size);
                self.at.1 = column + 1;
                return Ok(Some(found));
            }
            let tag = self.input.look(|seen| usual::between(seen, prefix));
            let (tag, size) = tag.ok_or(Other)?;
            self.input.consume(size);
            match tag {
                Tag::Row(row, empty) => {
                    self.at.0 = row.map_or(self.at.0, |row| row - 1);
                    if empty {
                        self.at = (self.at.0 + 1, 0);
                    }
                }
                Tag::RowEnd => self.at = (self.at.0 + 1, 0),
                Tag::End => self.over = true,
            }
        }
        Ok(None)
    }
}

/// A piece of the text of the cells, and what was made of its cells.
struct Piece<T> {
    text: Vec<u8>,
    found: VecDeque<T>,
    end: End,
}

/// Whether the end of all cells is in a piece, or something that is no usual cell.
#[derive(Debug, Clone, Copy, PartialEq)]
enum End {
    Open,
    Seen,
    Other,
}

impl<T> Piece<T> {
    /// It has room for a text of this size, with some bytes that the one before it leaves, and for its
    /// cells.
    fn new(size: usize) -> Self {
        Self {
            text: Vec::with_capacity(size + size / 8),
            found: VecDeque::with_capacity(size / LEAST),
            end: End::Open,
        }
    }

    /// Finds what `take` makes of the cells in the text.
    fn lex(&mut self, prefix: &[u8], take: impl Fn(&Cell<'_>, (u32, u32)) -> Option<T>) {
        self.found.clear();
        let mut text = &self.text[..];
        self.end = loop {
            if let Ok(cell) = usual::cell(text, prefix) {
                let Some(found) = cell.place.and_then(|at| take(&cell, at)) else {
                    break End::Other;
                };
                self.found.push_back(found);
                text = &text[cell.size..];
            } else if let Ok((tag, size)) = usual::between(text, prefix) {
                if tag == Tag::End {
                    break End::Seen;
                }
                text = &text[size..];
            } else {
                let blank = |b: &u8| matches!(b, b' ' | b'\t' | b'\r' | b'\n');
                break match text.iter().all(blank) {
                    true => End::Open,
                    false => End::Other,
                };
            }
        };
        if self.end == End::Other {
            self.found.clear();
        }
    }
}

/// The text of the cells in pieces. Each ends where a cell or a row begins.
struct Pieces<R> {
    input: R,
    /// The bytes that are still to be read, and the size of a piece.
    left: usize,
    size: usize,
    /// What stood behind the end of the last piece.
    kept: Vec<u8>,
    /// How the tag of a cell begins, and that of a row.
    marks: [Vec<u8>; 2],
}

impl<R: Read> Pieces<R> {
    fn new(input: R, left: usize, prefix: &[u8], size: usize) -> Self {
        Self {
            input,
            left,
            size,
            kept: Vec::new(),
            marks: ["c", "row"].map(|name| [b"<", prefix, name.as_bytes()].concat()),
        }
    }

    /// Puts the next piece in the place of another one. Whether there was one. Where the part ends
    /// too early, the piece with the end of the cells is missing.
    fn next<T>(&mut self, piece: &mut Piece<T>) -> bool {
        /// A longer cell is no usual one. Excel ends a text after 32,767 characters.
        const LONGEST: usize = 1 << 20;
        let piece = &mut piece.text;
        piece.clear();
        piece.append(&mut self.kept);
        loop {
            let (from, more) = (piece.len(), self.left.min(self.size));
            piece.resize(from + more, 0);
            if self.input.read_exact(&mut piece[from..]).is_err() {
                break;
            }
            self.left -= more;
            if self.left == 0 {
                return !piece.is_empty();
            }
            // The last mark in the new bytes, which may have begun in the old ones.
            let last = |mark: &Vec<u8>| {
                let start = (from + 1).saturating_sub(mark.len());
                memchr::memmem::rfind(&piece[start..], mark).map(|at| start + at)
            };
            match self.marks.iter().filter_map(last).max() {
                Some(end) if end > 0 => {
                    self.kept.extend_from_slice(&piece[end..]);
                    piece.truncate(end);
                    return true;
                }
                // Without such a tag it has no usual end. Then nobody can read it.
                None if from == 0 => return true,
                // A cell that is longer than a piece
                _ if piece.len() < LONGEST => (),
                _ => break,
            }
        }
        self.left = 0;
        false
    }
}

fn metadata(group: &Group, text: &str) -> Option<XlsxFormulaMetadata> {
    Some(match *group {
        Group::None | Group::Array(_) | Group::Table => XlsxFormulaMetadata::Normal {
            formula: plain(text)?.into_owned(),
        },
        Group::Shared(index, None) => XlsxFormulaMetadata::SharedDerived {
            shared_index: index as usize,
        },
        Group::Shared(index, range) => XlsxFormulaMetadata::Shared {
            shared_index: index as usize,
            range,
            formula: plain(text)?.into_owned(),
        },
    })
}

/// A text of a part without its references, and with the line ends that XML asks for.
fn plain(text: &str) -> Option<Cow<'_, str>> {
    if memchr::memchr2(b'&', b'\r', text.as_bytes()).is_none() {
        return Some(text.into());
    }
    let text = BytesText::from_escaped(text).xml10_content();
    Some(unescape(&text).ok()?.into_owned().into())
}

/// The blanks around a text count only where the file says so.
fn trimmed(text: &str, kept: bool) -> &str {
    match kept {
        true => text,
        false => text.trim_matches([' ', '\t', '\r', '\n']),
    }
}

/// Excel writes a character that XML has no room for by its number in UTF-16, such as `_x000D_`.
fn unescaped(text: &str) -> Cow<'_, str> {
    let bytes = text.as_bytes();
    let unit = |at: usize| match bytes.get(at..at + 7) {
        Some([b'_', b'x', digits @ .., b'_']) if digits.iter().all(u8::is_ascii_hexdigit) => {
            u16::from_str_radix(str::from_utf8(digits).ok()?, 16).ok()
        }
        _ => None,
    };
    let (mut out, mut copied, mut from) = (String::new(), 0, 0);
    while let Some(at) = memchr::memchr(b'_', &bytes[from..]).map(|at| from + at) {
        let mut units = Vec::new();
        while let Some(unit) = unit(at + 7 * units.len()) {
            units.push(unit);
        }
        from = at + 1;
        if !units.is_empty() {
            out.push_str(&text[copied..at]);
            let characters = char::decode_utf16(units.iter().copied());
            out.extend(characters.map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)));
            copied = at + 7 * units.len();
            from = copied;
        }
    }
    match copied {
        0 => text.into(),
        _ => (out + &text[copied..]).into(),
    }
}

/// The shared texts, one behind the other, and the end of each.
#[derive(Default)]
struct Strings {
    text: String,
    ends: Vec<usize>,
}

impl Strings {
    fn get(&self, at: usize) -> Option<&str> {
        let end = *self.ends.get(at)?;
        let begin = at.checked_sub(1).map_or(0, |before| self.ends[before]);
        self.text.get(begin..end)
    }

    fn add(&mut self, text: &str, kept: bool) {
        self.text.push_str(&unescaped(trimmed(text, kept)));
    }

    /// The texts of the table, in the order of the part.
    fn read(input: impl Read) -> Option<Self> {
        let mut input = Window::new(input);
        if needs_conversion(input.fill_buf().ok()?) {
            return None;
        }
        let mut xml = Reader::from_reader(input);
        let config = xml.config_mut();
        config.check_end_names = false;
        config.expand_empty_elements = true;
        let (mut strings, mut buf) = (Self::default(), Vec::new());
        // The prefix of all names, once the table has begun.
        let mut prefix: Option<String> = None;
        let mut behind_tag = false;
        loop {
            if let Some(prefix) = prefix.as_ref().filter(|_| behind_tag) {
                let mut next = |seen: &[u8]| -> std::result::Result<usize, Miss> {
                    let (text, kept, size) = usual::shared(seen, prefix.as_bytes())?;
                    strings.add(&plain(text).ok_or(Miss::Other)?, kept);
                    strings.ends.push(strings.text.len());
                    Ok(size)
                };
                while let Some(size) = xml.get_mut().look(&mut next) {
                    xml.stream().consume(size);
                }
            }
            buf.clear();
            let event = xml.read_event_into(&mut buf).ok()?;
            behind_tag = matches!(event, Event::Start(_) | Event::End(_));
            match event {
                Event::Start(tag) if prefix.is_none() => {
                    if local(tag.name().as_ref()) == "sst" {
                        prefix = Some(usual::prefix(tag.name().as_ref())?.to_owned());
                    }
                }
                Event::Start(tag) if local(tag.name().as_ref()) == "si" => {
                    strings.joined(&mut xml, &tag)?;
                }
                Event::End(tag) if prefix.is_some() && local(tag.name().as_ref()) == "sst" => {
                    return Some(strings);
                }
                Event::Eof => return None,
                _ => (),
            }
        }
    }

    /// Adds a text of several looks, up to its end.
    fn joined(&mut self, xml: &mut Reader<impl BufRead>, item: &BytesStart<'_>) -> Option<()> {
        let (mut buf, mut spoken) = (Vec::new(), true);
        loop {
            buf.clear();
            match xml.read_event_into(&mut buf).ok()? {
                Event::End(tag) if tag.name() == item.name() => {
                    self.ends.push(self.text.len());
                    return Some(());
                }
                Event::Start(tag) if local(tag.name().as_ref()) == "rPh" => spoken = false,
                Event::End(tag) if local(tag.name().as_ref()) == "rPh" => spoken = true,
                Event::Start(tag) if local(tag.name().as_ref()) == "t" && spoken => {
                    let space = tag.try_get_attribute("xml:space").ok()?;
                    let kept = space.is_some_and(|space| space.value == "preserve");
                    let (mut text, mut inner) = (String::new(), Vec::new());
                    loop {
                        inner.clear();
                        match xml.read_event_into(&mut inner).ok()? {
                            Event::Text(part) => text += &part.xml10_content(),
                            Event::CData(part) => text += &part.xml10_content(),
                            Event::GeneralRef(name) => {
                                text += &unescape(&format!("&{};", name.as_ref())).ok()?;
                            }
                            Event::End(end) if end.name() == tag.name() => break,
                            Event::Eof => return None,
                            _ => (),
                        }
                    }
                    self.add(&text, kept);
                }
                Event::Eof => return None,
                _ => (),
            }
        }
    }
}

/// Whether the numbers of a format are dates or lengths of time. This is what
/// `detect_custom_number_format` of calamine 0.40 finds (Copyright 2016-2026, Johann Tuffe, MIT
/// License).
fn dated(format: &str) -> Option<ExcelDateTimeType> {
    let (mut escaped, mut quoted, mut brackets) = (false, false, 0u8);
    let (mut before, mut span, mut half) = (' ', false, false);
    // How often an `a` stands in a row, and what is left of the word `General`.
    let (mut days, mut skip) = (0, 0);
    for (at, c) in format.char_indices() {
        if skip > 0 {
            skip -= 1;
            continue;
        }
        let free = !escaped && !quoted && brackets == 0;
        days = if free && matches!(c, 'a' | 'A') {
            days + 1
        } else {
            0
        };
        if days == 3 {
            return Some(ExcelDateTimeType::DateTime);
        }
        let general = || {
            let word = format.get(at..at + 7);
            word.is_some_and(|word| word.eq_ignore_ascii_case("general"))
        };
        let signed = || format[at + 1..].starts_with(['+', '-']);
        match c {
            _ if escaped => escaped = false,
            '"' => quoted = !quoted,
            _ if quoted => (),
            '_' | '\\' | '*' => escaped = true,
            // The first of the formats counts.
            ';' => return None,
            '[' => brackets = brackets.wrapping_add(1),
            ']' if span && brackets == 1 => return Some(ExcelDateTimeType::TimeDelta),
            ']' => brackets = brackets.saturating_sub(1),
            'a' | 'A' if !half && brackets == 0 => half = true,
            'p' | 'm' | '/' | 'P' | 'M' if half && brackets == 0 => {
                return Some(ExcelDateTimeType::DateTime);
            }
            'd' | 'm' | 'h' | 'y' | 's' | 'b' | 'D' | 'M' | 'H' | 'Y' | 'S' | 'B'
                if !half && brackets == 0 =>
            {
                return Some(ExcelDateTimeType::DateTime);
            }
            'g' | 'G' if brackets == 0 && general() => skip = 6,
            'e' | 'E' if !half && brackets == 0 && !signed() => {
                return Some(ExcelDateTimeType::DateTime);
            }
            'g' | 'G' if !half && brackets == 0 => return Some(ExcelDateTimeType::DateTime),
            _ if span && c.eq_ignore_ascii_case(&before) => (),
            _ => span = before == '[' && matches!(c, 'm' | 'h' | 's' | 'M' | 'H' | 'S'),
        }
        before = c;
    }
    None
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::visibility::worksheets;
    use calamine::{Reader as _, Xlsx};
    use std::io::Write;

    /// A workbook with one sheet, `S`.
    pub(crate) fn package(sheet: &str, strings: &str, styles: &str) -> Vec<u8> {
        const RELATIONS: &str =
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
        let relations = |all: &[(&str, &str, &str)]| {
            let one = |&(id, kind, target): &(&str, &str, &str)| {
                format!(r#"<Relationship Id="{id}" Type="{RELATIONS}/{kind}" Target="{target}"/>"#)
            };
            let all: String = all.iter().map(one).collect();
            format!("<Relationships>{all}</Relationships>")
        };
        let mut package = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, text) in [
            (
                "_rels/.rels",
                relations(&[("r1", "officeDocument", "/xl/workbook.xml")]),
            ),
            (
                "xl/_rels/workbook.xml.rels",
                relations(&[
                    ("r1", "worksheet", "worksheets/sheet1.xml"),
                    ("r2", "sharedStrings", "sharedStrings.xml"),
                    ("r3", "styles", "styles.xml"),
                ]),
            ),
            (
                WORKBOOK,
                format!(
                    r#"<workbook xmlns:r="{RELATIONS}"><sheets><sheet name="S" sheetId="1" r:id="r1"/></sheets></workbook>"#
                ),
            ),
            ("xl/worksheets/sheet1.xml", sheet.to_owned()),
            (STRINGS, strings.to_owned()),
            ("xl/styles.xml", styles.to_owned()),
        ] {
            let options = zip::write::SimpleFileOptions::default();
            package.start_file(name, options).unwrap();
            package.write_all(text.as_bytes()).unwrap();
        }
        package.finish().unwrap().into_inner()
    }

    /// Stands for a style that names no format.
    const NONE: u32 = u32::MAX;

    /// Styles for the formats with these numbers, of which some have a code.
    fn styles(numbers: &[u32], codes: &[(u32, &str)]) -> String {
        let code = |(number, code): &(u32, &str)| {
            let code = quick_xml::escape::escape(*code);
            format!(r#"<numFmt numFmtId="{number}" formatCode="{code}"/>"#)
        };
        let codes: String = codes.iter().map(code).collect();
        let style = |&number: &u32| match number {
            NONE => "<xf/>".to_owned(),
            number => format!(r#"<xf numFmtId="{number}"/>"#),
        };
        let styles: String = numbers.iter().map(style).collect();
        // Others have styles of the same name before those of the cells.
        let others = r#"<cellStyleXfs><xf numFmtId="9"/></cellStyleXfs>"#;
        format!(
            "<styleSheet><numFmts>{codes}</numFmts>{others}<cellXfs>{styles}</cellXfs></styleSheet>"
        )
    }

    /// Reads the sheet with both readers and compares each cell. How many there are.
    fn same(bytes: &[u8], case: &str) -> usize {
        let index = worksheets(bytes).unwrap();
        let sheet = &index.sheets["S"];
        assert!(sheet.cells.is_some(), "{case}");
        let open = || -> Book<'_> { Xlsx::new(Cursor::new(bytes)).unwrap() };
        let (mut book, mut other) = (open(), open());
        let gave_up = Default::default();
        let sheets = Sheets::new(bytes, index.shared_part, &index.sheets, &book, &gave_up);
        let mut count = 0;
        // One after the other, and in pieces if each cell says where it stands.
        let placed = sheet.cells.as_ref().is_some_and(|cells| cells.placed);
        for many in [false, true] {
            count = 0;
            let mut calamine = other.worksheet_cells_reader("S").unwrap();
            let mut own = sheets.cells(&mut book, "S", sheet).unwrap();
            own.own.as_mut().unwrap().many = many && placed;
            own.formulas(|next| {
                while let Some(expected) = calamine.next_cell_with_formula_metadata().unwrap() {
                    assert_eq!(next().unwrap(), Some(expected), "{case}, cell {count}");
                    count += 1;
                }
                assert_eq!(next().unwrap(), None, "{case}");
            });
            drop(calamine);
            let mut calamine = other.worksheet_cells_reader("S").unwrap();
            let mut own = sheets.cells(&mut book, "S", sheet).unwrap();
            own.own.as_mut().unwrap().many = many && placed;
            own.styled(|next| {
                while let Some((expected, style)) = calamine.next_cell_with_style_id().unwrap() {
                    let (found, own) = next().unwrap().unwrap();
                    assert_eq!(found.get_position(), expected.get_position(), "{case}");
                    assert_eq!(found.get_value(), expected.get_value(), "{case}");
                    assert_eq!(own, style, "{case}");
                }
                assert!(next().unwrap().is_none(), "{case}");
            });
        }
        assert!(!gave_up.get());
        count
    }

    /// What the scan of a sheet tells, except where its cells stand.
    fn told(sheet: &str) -> String {
        let hidden = crate::visibility::scan(sheet.as_bytes()).unwrap();
        let sorted = hidden.sorted();
        let mut arrays: Vec<_> = hidden.arrays.into_iter().collect();
        arrays.sort_unstable();
        let marks = [
            hidden.disordered,
            hidden.unclear,
            hidden.guessed,
            hidden.odd,
            hidden.vague,
            hidden.unfinished,
            hidden.uses_strings,
            hidden.rich_text,
        ];
        let (rich, tables, rest) = (hidden.rich, hidden.data_tables, hidden.rest);
        format!("{sorted:?} {arrays:?} {marks:?} {rich:?} {tables} {rest}")
    }

    /// Numbers that look like chance and are the same in each run.
    fn chance(seed: u64) -> impl FnMut(usize) -> usize {
        let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
        move |below| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 11) as usize % below
        }
    }

    /// `@` is the place of the cell, `#` a style and `$` a shared text.
    const CELLS: [&str; 37] = [
        r##"<c r="@"/>"##,
        r##"<c r="@" s="#"/>"##,
        r##"<c r="@" s="#"></c>"##,
        r##"<c/>"##,
        r##"<c s="#"><v>17</v></c>"##,
        r##"<c r="@"><v>0</v></c>"##,
        r##"<c r="@" s="#"><v>44197.25</v></c>"##,
        r##"<c r="@" s="#"><v>-0.1</v></c>"##,
        r##"<c r="@" s="#" t="n"><v>1.7976931348623157E+308</v></c>"##,
        r##"<c r="@" s="#"><v>123456789012345678901234567890.12345678901234567890e-12</v></c>"##,
        r##"<c r="@" s="99999"><v>3</v></c>"##,
        r##"<c r="@"><v></v></c>"##,
        r##"<c r="@" s="#"><v/></c>"##,
        r##"<c r="@" t="str"><f ca="1"/><v /></c>"##,
        r##"<c r="@" t="str"><v xml:space="preserve"> a </v></c>"##,
        r##"<c r="@" t="s"><v>$</v></c>"##,
        r##"<c r="@" s="#" t="s"><v>$</v></c>"##,
        r##"<c r="@" s="#" t="s"><v>$</v></c>"##,
        r##"<c r="@" t="s"/>"##,
        r##"<c r="@" t="str"><f>A1&amp;" &lt;&#65;&gt; "</f><v> a&amp;b _x000D_&#10;_x0041_x0042_</v></c>"##,
        r##"<c r="@" t="str"><f>"a"</f><v></v></c>"##,
        "<c r=\"@\" t=\"str\">\r\n  <f>A1\r\n+\rB1</f>\r\n  <v>a\r\nb\rc</v>\r\n</c>",
        r##"<c r="@" t="b"><v>1</v></c>"##,
        r##"<c r="@" t="b"><f>TRUE()</f><v>0</v></c>"##,
        r##"<c r="@" t="e"><f>1/0</f><v>#DIV/0!</v></c>"##,
        r##"<c r="@" t="e"><v>#SPILL!</v></c>"##,
        r##"<c r="@" t="e"><v></v></c>"##,
        r##"<c r="@" t="inlineStr"><is><t> a _x005F_ä </t></is></c>"##,
        r##"<c r="@" t="inlineStr"><is><t xml:space="preserve"> a&amp;b </t></is></c>"##,
        r##"<c r="@" t="inlineStr"><is><t/></is></c>"##,
        r##"<c r="@"><f/></c>"##,
        r##"<c r="@" s="#"><f>SUM(A1:B2)</f><v>12.5</v></c>"##,
        r##"<c r="@"><f t="shared" ref="A1:C9" si="1">B1*2</f><v>1</v></c>"##,
        r##"<c r="@"><f t="shared" si="1"/><v>1</v></c>"##,
        r##"<c r="@" cm="1"><f t="array" ref="C9:A1">B1*2</f><v>1</v></c>"##,
        r##"<c r="@" vm="1"><f t="dataTable" ref="A1:B2" dt2D="1" dtr="0" r1="A1" r2="B1"/><v>1</v></c>"##,
        r##"<c r="@" ph="1"><f ca="1">NOW()</f></c>"##,
    ];

    #[test]
    fn usual_cells_are_read_as_calamine_reads_them() {
        let long = format!("<si><t>{} _x0009_</t></si>", "long ä&amp; ".repeat(9000));
        let texts = [
            "<si><t>plain</t></si>",
            "<si><t> blanks \r\n</t></si>",
            "<si><t xml:space=\"preserve\"> blanks \r\n</t></si>",
            "<si><t xml:space=\"default\"> blanks </t></si>",
            "<si><t>a &amp; b &lt;&#x263A;&#13;&gt;</t></si>\r\n",
            "<si><t>_x000D__x005F_x0041_ _xD83D__xDCF7_ _xD83D_ _xDCF7__x00_</t></si>",
            "<si><t/></si><si/><si></si> <si><t></t></si>",
            "<!-- <si><t>none</t></si> --><si><t><![CDATA[a<b]]> c</t></si>",
            "<si><r><rPr><b/></rPr><t>two </t></r><r><t xml:space=\"preserve\"> looks</t></r></si>",
            "<si><t>\u{6f22}\u{5b57}</t><rPh sb=\"0\" eb=\"2\"><t>kanji</t></rPh><phoneticPr fontId=\"1\"/></si>",
            long.as_str(),
        ];
        let count = texts.len() + 3;
        let numbers: Vec<_> = (0..60).chain(164..168).chain([NONE]).collect();
        let codes = [
            (28, "General"),
            (52, "0.0"),
            (164, "yyyy\\-mm\\-dd"),
            (165, "[h]:mm"),
            (166, "0.0\"h\""),
            (167, "[Red]General;d"),
        ];
        let styles = styles(&numbers, &codes);
        let mut cells = 0;
        for seed in 0..12 {
            let mut chance = chance(seed + 1);
            // Of one kind of sheet all names have a prefix.
            let prefix = ["", "", "x:"][seed as usize % 3];
            let strings: String = std::iter::repeat_n(texts.concat(), 3).collect();
            let strings = format!("<?xml version=\"1.0\"?>\n<sst count=\"9\">{strings}</sst>");
            let mut sheet = String::new();
            let mut row = 0;
            for _ in 0..90 {
                row += 1 + chance(3);
                sheet += &match chance(6) {
                    0 => "<row>".to_owned(),
                    1 => format!("<row r=\"{row}\"/>\n<row spans=\"1:4\" r=\"{}\" >", row + 1),
                    2 => format!("<row r=\"{row}\" hidden=\"1\">"),
                    _ => format!("<row r=\"{row}\" ht=\"15.75\" x14ac:dyDescent=\"0.2\">"),
                };
                let mut column = 0;
                for _ in 0..chance(12) {
                    column += 1 + chance(40) as u32;
                    // Now and then a cell says that it stands somewhere else.
                    let at = match chance(40) {
                        0 => (chance(200) as u32, chance(100) as u32),
                        _ => (row as u32 - 1, column),
                    };
                    let cell = CELLS[chance(CELLS.len())];
                    let cell = cell.replace('@', &crate::spreadsheet::address(at.0, at.1));
                    let cell = cell.replace("s=\"#\"", &format!("s=\"{}\"", chance(66)));
                    sheet += &cell.replace('$', &chance(3 * count).to_string());
                    sheet += ["", "", "", "\n    "][chance(4)];
                }
                sheet += "</row>";
            }
            let sheet = sheet
                .replace("</", "\u{1}")
                .replace('<', &format!("<{prefix}"));
            let sheet = sheet.replace('\u{1}', &format!("</{prefix}"));
            let mark = ["", "\u{feff}"][seed as usize % 2];
            let sheet = format!(
                "{mark}<{prefix}worksheet><{prefix}sheetData>{sheet}</{prefix}sheetData></{prefix}worksheet>"
            );
            cells += same(&package(&sheet, &strings, &styles), &format!("seed {seed}"));
            // A tab means the same as a blank, and the quick look takes no cell with it.
            let names = [" ", "/", ">"].map(|end| format!("<{prefix}c{end}"));
            let slow = names.iter().fold(sheet.clone(), |sheet, name| {
                let (start, end) = name.split_at(name.len() - 1);
                sheet.replace(name.as_str(), &format!("{start}\t{}", end.trim_start()))
            });
            assert!(
                crate::visibility::scan(slow.as_bytes())
                    .unwrap()
                    .cells
                    .is_none()
            );
            assert_eq!(told(&sheet), told(&slow), "seed {seed}");
        }
        assert!(cells > 5000, "{cells}");
    }

    #[test]
    fn dates_are_told_by_the_formats_that_calamine_takes_for_dates() {
        // Pieces of codes in any order, among them all letters that mean something.
        let pieces = [
            "General", "general", "a", "A", "aaa", "am/pm", "A/P", "b", "d", "e", "E+", "E-", "g",
            "G", "h", "m", "s", "y", "0", "0.00", "#", "?", "@", ";", "[", "]", "[h]", "[mm",
            "[ss]", "[Red]", "[$-404]", "[>=100]", "\"", "\"m\"", "\\", "_", "*", " ", "/", ":",
            "\u{e4}",
        ];
        let mut chance = chance(7);
        let codes: Vec<String> = (0..4000)
            .map(|_| {
                let size = 1 + chance(6);
                (0..size).map(|_| pieces[chance(pieces.len())]).collect()
            })
            .collect();
        let numbers: Vec<_> = (200..).take(codes.len()).collect();
        let codes = codes.iter().map(String::as_str);
        let codes: Vec<_> = numbers.iter().copied().zip(codes).collect();
        let cell = |style| format!("<c s=\"{style}\"><v>1.5</v></c>");
        let cells: String = (0..numbers.len()).map(cell).collect();
        let package = package(&sheet(&cells), "<sst/>", &styles(&numbers, &codes));
        assert_eq!(same(&package, "formats"), codes.len());
    }

    fn sheet(cells: &str) -> String {
        format!("<worksheet><sheetData><row>{cells}</row></sheetData></worksheet>")
    }

    /// What the quick reader makes of a sheet with a thousand cells of this kind: whether it reads
    /// them, and whether it gives up on the way.
    fn tried(cell: &str, strings: &str, change: impl Fn(Vec<u8>) -> Vec<u8>) -> (bool, bool) {
        let bytes = change(package(
            &sheet(&cell.repeat(1000)),
            strings,
            &styles(&[0], &[]),
        ));
        let index = worksheets(&bytes).unwrap();
        let mut book: Book<'_> = Xlsx::new(Cursor::new(&bytes[..])).unwrap();
        let gave_up = Default::default();
        let sheets = Sheets::new(&bytes, index.shared_part, &index.sheets, &book, &gave_up);
        let cells = sheets.cells(&mut book, "S", &index.sheets["S"]).unwrap();
        let own = cells.own.is_some();
        cells.styled(|next| while let Ok(Some(_)) = next() {});
        (own, gave_up.get())
    }

    /// Where a cell stands, its style and its value
    type Found = ((u32, u32), Option<u32>, Option<String>);

    /// The cells of a sheet, read in pieces of this size, and the length of the longest piece.
    fn in_pieces(cells: &[u8], prefix: &str, size: usize) -> (Option<Vec<Found>>, usize) {
        let take = |cell: &Cell<'_>, at| Some((at, cell.style, cell.value.map(str::to_owned)));
        let behind = [cells, b"<c r=\"A1\"/> behind the end"].concat();
        let mut pieces = Pieces::new(&behind[..], cells.len(), prefix.as_bytes(), size);
        let (mut piece, mut all, mut longest) = (Piece::new(size), Vec::new(), 0);
        while pieces.next(&mut piece) {
            longest = longest.max(piece.text.len());
            piece.lex(prefix.as_bytes(), take);
            if piece.end == End::Other {
                return (None, longest);
            }
            all.extend(piece.found.drain(..));
        }
        ((piece.end == End::Seen).then_some(all), longest)
    }

    #[test]
    fn rows_without_cells_and_a_cell_can_be_longer_than_a_piece() {
        let cell = |row: u32, text: &str| {
            format!("<row r=\"{row}\"><c r=\"A{row}\" t=\"str\"><v>{text}</v></c></row>")
        };
        let (rows, long) = ("<row r=\"2\" ht=\"15\"/>".repeat(100), "a".repeat(2000));
        for (cells, count) in [
            ([cell(1, "a"), rows.clone(), cell(3, "b")], 2),
            ([rows.clone(), rows.clone(), cell(3, "b")], 1),
            ([cell(1, "a"), rows.clone(), rows.clone()], 1),
            ([cell(1, &long), cell(2, "a"), cell(3, &long)], 3),
            ([cell(1, &long), rows, cell(3, &long)], 2),
        ] {
            let text = cells.concat() + "</sheetData>";
            let (all, _) = in_pieces(text.as_bytes(), "", 1 << 20);
            assert_eq!(all.as_ref().unwrap().len(), count);
            for size in 60..300 {
                assert_eq!(in_pieces(text.as_bytes(), "", size).0, all, "{size}");
            }
        }
        let text = cell(1, &"a".repeat(2 << 20)) + "</sheetData>";
        assert_eq!(in_pieces(text.as_bytes(), "", 1000), (None, 11));
    }

    #[test]
    fn the_cells_of_a_sheet_are_the_same_in_pieces_of_any_size() {
        let mut chance = chance(11);
        for prefix in ["", "x:"] {
            let mut text = String::new();
            for row in 1..60 {
                let blank = ["", "\r\n  "][chance(2)];
                text += &format!("{blank}<{prefix}row r=\"{row}\" spans=\"1:9\"");
                if chance(5) == 0 {
                    text += "/>";
                    continue;
                }
                text += ">";
                for column in 0..chance(9) {
                    let place = crate::spreadsheet::address(row - 1, column as u32);
                    text += &match chance(4) {
                        0 => format!("{blank}<{prefix}c r=\"{place}\" s=\"3\"/>"),
                        1 => format!(
                            "<{prefix}c r=\"{place}\" t=\"str\"><{prefix}f>row({row})</{prefix}f><{prefix}v>&lt;c</{prefix}v></{prefix}c>"
                        ),
                        _ => format!(
                            "{blank}<{prefix}c r=\"{place}\"><{prefix}v>{row}</{prefix}v></{prefix}c>"
                        ),
                    };
                }
                text += &format!("{blank}</{prefix}row>");
            }
            text += &format!("</{prefix}sheetData>");
            let read = |size: usize, bytes: &[u8]| {
                let (all, longest) = in_pieces(bytes, prefix, size);
                assert!(longest <= size * 2, "{size}: {longest}");
                all
            };
            let all = read(1 << 20, text.as_bytes()).unwrap();
            assert!(all.len() > 100, "{}", all.len());
            for size in [120, 121, 150, 200, 333, 500, 1000, 4000] {
                assert_eq!(read(size, text.as_bytes()).as_ref(), Some(&all), "{size}");
            }
            // Without its end it does not count, wherever it breaks off.
            for _ in 0..200 {
                let bytes = &text.as_bytes()[..chance(text.len())];
                assert_eq!(read(200, bytes), None, "{}", bytes.len());
            }
            let mut early = Pieces::new(&text.as_bytes()[..500], text.len(), b"", 400);
            let mut piece = Piece::<()>::new(0);
            assert!(early.next(&mut piece) && !early.next(&mut piece) && !early.next(&mut piece));
        }
    }

    #[test]
    fn a_large_sheet_with_another_cell_at_its_end_is_given_up() {
        let cells = |count: u32| -> String {
            let cell = |at| {
                let place = crate::spreadsheet::address(at / 50, at % 50);
                format!("<c r=\"{place}\" t=\"s\"><v>{}</v></c>", at % 2)
            };
            (0..count).map(cell).collect()
        };
        let strings = "<sst><si><t>a</t></si><si><t>b</t></si></sst>";
        let whole = package(&sheet(&cells(40_000)), strings, &styles(&[0], &[]));
        assert_eq!(same(&whole, "large"), 40_000);
        // The last cell asks for a text that the table does not have.
        let last = "<c r=\"A1000\" t=\"s\"><v>2</v></c>";
        let bytes = package(&sheet(&(cells(40_000) + last)), strings, &styles(&[0], &[]));
        let index = worksheets(&bytes).unwrap();
        let mut book: Book<'_> = Xlsx::new(Cursor::new(&bytes[..])).unwrap();
        let gave_up = Default::default();
        let sheets = Sheets::new(&bytes, index.shared_part, &index.sheets, &book, &gave_up);
        let cells = sheets.cells(&mut book, "S", &index.sheets["S"]).unwrap();
        assert!(cells.own.as_ref().unwrap().many);
        let count = cells.styled(|next| {
            let count = std::iter::from_fn(|| next().ok().flatten()).count();
            assert!(next().is_err() && gave_up.get());
            count
        });
        assert!((30_000..=40_000).contains(&count), "{count}");
    }

    #[test]
    fn what_calamine_could_read_otherwise_is_left_to_it() {
        let same = |bytes| bytes;
        let text = "<c t=\"s\"><v>1</v></c>";
        let strings = "<sst><si><t>a</t></si><si><t>b</t></si></sst>";
        assert_eq!(tried(text, strings, same), (true, false));
        // The table has no such text.
        assert_eq!(tried(text, "<sst><si/></sst>", same), (true, true));
        // A cell of another form
        let other = "<c t='s'><v>1</v></c>";
        assert_eq!(tried(other, strings, same), (false, false));
        // A table that is much longer than the cells is not kept twice, and other sheets do without it.
        let long = format!("<sst>{}</sst>", "<si><t>a</t></si>".repeat(30_000));
        assert_eq!(tried(text, &long, same), (false, false));
        assert_eq!(tried("<c><v>1.25</v></c>", &long, same), (true, false));
        // Another part with the same name for calamine, and another place of the workbook
        let twin = |name: &'static str| {
            move |bytes| {
                let mut package = zip::ZipWriter::new_append(Cursor::new(bytes)).unwrap();
                let options = zip::write::SimpleFileOptions::default();
                package.start_file(name, options).unwrap();
                package.write_all(b"<sst><si/></sst>").unwrap();
                package.finish().unwrap().into_inner()
            }
        };
        assert_eq!(tried(text, strings, twin("xl/other.xml")), (true, false));
        let names = ["XL/sharedstrings.xml", "xl\\worksheets\\sheet1.xml"];
        for name in names {
            let bytes = twin(name)(package(
                &sheet(&text.repeat(1000)),
                strings,
                &styles(&[0], &[]),
            ));
            let index = worksheets(&bytes).unwrap();
            let gave_up = Default::default();
            let book: Book<'_> = Xlsx::new(Cursor::new(&bytes[..])).unwrap();
            let sheets = Sheets::new(&bytes, index.shared_part, &index.sheets, &book, &gave_up);
            assert!(Table::new(&sheets, &[]).is_none(), "{name}");
        }
    }
}
