//! Workbooks whose parts are together larger than `max_archive_bytes`.
//!
//! Mostly one sheet takes the room: a million rows, nearly all of them empty or hidden. The other
//! passes get a private copy that keeps to the limit. In it, such a sheet lacks the cells that
//! nobody can see, and where this is not enough, it ends with the last row that fits.
//!
//! What follows the cells of a sheet stays, for it tells which values lie below a merged cell and
//! whether formulas are kept back. A sheet in which that is not found within the bounds tells
//! nothing, so all its rows are left out.
use super::{
    bands::MAX_ROWS,
    office::{encoding::needs_conversion, held, names::relationship},
    sheet_media::links,
    visibility::{Line, Raw, away, local, merged},
};
use doctwill_core::{Limits, Result, cancel, invalid};
use quick_xml::{
    Reader, Writer,
    events::{BytesStart, Event},
};
use std::{
    collections::{HashMap, HashSet},
    hash::{BuildHasher, RandomState},
    io::{BufRead, BufReader, Cursor, Read, Seek, Take, Write},
    ops::Range,
    sync::LazyLock,
};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

/// Sheets that do not fit are looked through up to so many times the limit, all of them together.
pub(super) const SEARCHED: u64 = 4;
/// What stands before the cells of a sheet, what follows them, and a single tag or text may each
/// take so much.
const FRAME: usize = 16 << 20;
/// A longer row counts as one that does not fit.
pub(super) const ROW: usize = 64 << 20;
/// No sheet has so many elements in one another.
const DEEP: usize = 1000;

/// Stands behind the last row of a sheet that goes on in the file. The number in it changes with
/// each process, so that no file can hold it.
pub(super) static END: LazyLock<String> =
    LazyLock::new(|| format!("doctwill-{:x} end", RandomState::new().hash_one(0)));

/// What stands behind that mark, if this is one: the number of the first row that is missing.
pub(super) fn end(instruction: &str) -> Option<&str> {
    instruction.strip_prefix(END.as_str()).map(str::trim)
}

/// Parts that no pass reads. They can be longer than the sheets.
fn unread(name: &[u8]) -> bool {
    name.starts_with(b"xl/pivotCache/pivotCacheRecords") || name == b"xl/calcChain.xml"
}

/// The parts of the sheets in the order of the workbook, those that show first.
fn sheets<R: Read + Seek>(zip: &mut ZipArchive<R>) -> Result<Vec<(String, bool)>> {
    const WORKBOOK: &str = "xl/workbook.xml";
    let targets = links(zip, WORKBOOK, "worksheet")?;
    let xml = crate::tree::text(zip, WORKBOOK)?;
    let tree = crate::tree::parse(&xml)?;
    let sheets = tree.descendants();
    let sheets = sheets.filter(|node| node.tag_name().name() == "sheet");
    let mut parts: Vec<_> = sheets
        .filter_map(|sheet| {
            let part = targets.get(relationship(sheet, "id")?)?;
            Some((part.clone(), !away(sheet.attribute("state"))))
        })
        .collect();
    // Of two entries for one part, the one that shows counts.
    parts.sort_by_key(|(_, shows)| !shows);
    let mut seen = HashSet::new();
    parts.retain(|(part, _)| seen.insert(part.clone()));
    Ok(parts)
}

/// A copy of the workbook within the limit. Nothing if no sheet that shows can have a row in it.
pub(super) fn shorten<R: Read + Seek>(
    zip: &mut ZipArchive<R>,
    limits: &Limits,
) -> Result<Option<Vec<u8>>> {
    let sheets = sheets(zip)?;
    let (mut others, mut pictures, mut sizes) = (0u64, 0u64, HashMap::new());
    for i in 0..zip.len() {
        let part = zip.by_index_data(i).map_err(invalid)?;
        let name = part.name_raw();
        match sheets.iter().find(|(sheet, _)| sheet.as_bytes() == name) {
            Some((sheet, _)) => _ = sizes.insert(sheet.as_str(), part.size()),
            None if unread(name) => (),
            None if held::picture(name).is_some() => {
                pictures = pictures.saturating_add(part.size());
            }
            None => others = others.saturating_add(part.size()),
        }
    }
    let others = others.saturating_add(held::counted(pictures, limits));
    // Takes the place of a sheet that tells nothing.
    let empty = format!(
        "<worksheet><sheetData><?{} 1?></sheetData></worksheet>",
        *END
    );
    let size = |sheet: &str| sizes.get(sheet).copied().unwrap_or_default();
    let least = |sheet: &str| size(sheet).min(empty.len() as u64);
    // What the sheets behind the one at hand need at least, and what those that show would take.
    let mut needed: u64 = sheets.iter().map(|(sheet, _)| least(sheet)).sum();
    let shown = sheets.iter().filter(|(_, shows)| *shows);
    let mut behind = shown.fold(0u64, |sum, (sheet, _)| sum.saturating_add(size(sheet)));
    let limit = limits.max_archive_bytes as u64;
    let Some(mut left) = limit.checked_sub(others).filter(|&left| left >= needed) else {
        return Ok(None);
    };
    let mut searched = limit.saturating_mul(SEARCHED);
    let (mut parts, mut told) = (HashMap::new(), false);
    for (sheet, shows) in &sheets {
        let size = size(sheet);
        needed -= least(sheet);
        if *shows {
            behind = behind.saturating_sub(size);
        }
        let room = left - needed;
        if size <= room {
            left -= size;
            told |= *shows;
            continue;
        }
        let mut part = None;
        if size <= searched {
            searched -= size;
            // What follows gets a part of the room, too, as with the other limits.
            let room = room - (room / 8).min(behind);
            part = shortened(zip, sheet, room, *shows)?;
            told |= *shows && part.is_some();
        }
        let part = match part {
            Some(part) => part,
            None => Part::new(sheet, |out| Ok(out.write_all(empty.as_bytes())?))?,
        };
        left -= part.size;
        parts.insert(sheet.as_bytes().to_vec(), part.package);
    }
    if !told {
        return Ok(None);
    }
    let mut copy = ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..zip.len() {
        let part = zip.by_index_raw(i).map_err(invalid)?;
        if unread(part.name_raw()) {
            continue;
        }
        match parts.remove(part.name_raw()) {
            Some(own) => {
                let mut own = ZipArchive::new(Cursor::new(own)).map_err(invalid)?;
                let own = own.by_index_raw(0).map_err(invalid)?;
                copy.raw_copy_file(own).map_err(invalid)?;
            }
            None => copy.raw_copy_file(part).map_err(invalid)?,
        }
    }
    Ok(Some(copy.finish().map_err(invalid)?.into_inner()))
}

/// A part in a package of its own, from where it is copied as it is.
struct Part {
    package: Vec<u8>,
    size: u64,
}

/// Counts the bytes of a part while it is written.
struct Counted<'a> {
    package: &'a mut ZipWriter<Cursor<Vec<u8>>>,
    size: u64,
}

impl Write for Counted<'_> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let n = self.package.write(bytes)?;
        self.size += n as u64;
        Ok(n)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.package.flush()
    }
}

impl Part {
    fn new(name: &str, write: impl FnOnce(&mut Counted<'_>) -> Result<()>) -> Result<Self> {
        // The copy is read a few times and then gone.
        let options = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .compression_level(Some(1));
        let mut package = ZipWriter::new(Cursor::new(Vec::new()));
        package.start_file(name, options).map_err(invalid)?;
        let mut out = Counted {
            package: &mut package,
            size: 0,
        };
        write(&mut out)?;
        let size = out.size;
        let package = package.finish().map_err(invalid)?.into_inner();
        Ok(Self { package, size })
    }
}

/// Ends where a single tag or text is longer than any real one.
pub(super) struct Steps<R> {
    pub from: R,
    pub left: usize,
}

impl<R: BufRead> Read for Steps<R> {
    fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
        self.from.read(bytes)
    }
}

impl<R: BufRead> BufRead for Steps<R> {
    fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
        match self.left {
            0 => Err(std::io::ErrorKind::InvalidData.into()),
            _ => self.from.fill_buf(),
        }
    }
    fn consume(&mut self, n: usize) {
        self.left = self.left.saturating_sub(n);
        self.from.consume(n);
    }
}

/// What tells whether a cell stays.
#[derive(Clone, Copy, Default)]
struct Cell {
    /// Whether it names a place in its own row. Without a name, its place is the next one.
    own: Option<bool>,
    value: bool,
    formula: bool,
    /// Its value is the number of a text that stands in another part.
    shared: bool,
}

impl Cell {
    fn attribute(&mut self, name: &[u8], value: &[u8], row: &str) {
        match name {
            b"r" => {
                let column = value.strip_suffix(row.as_bytes());
                let column = column.filter(|_| !row.is_empty());
                let own = column.is_some_and(|column| {
                    matches!(column.len(), 1..=3) && column.iter().all(u8::is_ascii_uppercase)
                });
                self.own = Some(own && self.own != Some(false));
            }
            b"t" => self.shared = value == b"s",
            _ => (),
        }
    }
}

/// Goes over the attributes and the end of a tag. True if nothing stands in it, and nothing if it is
/// not written as Excel does it.
fn attributes<'a>(rest: &mut &'a [u8], mut each: impl FnMut(&'a [u8], &'a [u8])) -> Option<bool> {
    loop {
        match rest {
            [b'>', after @ ..] => {
                *rest = after;
                return Some(false);
            }
            [b'/', b'>', after @ ..] => {
                *rest = after;
                return Some(true);
            }
            [b' ', after @ ..] => {
                let letters = after.iter();
                let name = letters.take_while(|b| b.is_ascii_alphanumeric() || **b == b':');
                let (name, after) = after.split_at(name.count());
                let value = after.strip_prefix(b"=\"")?;
                let end = value.iter().position(|b| matches!(b, b'"' | b'<'))?;
                *rest = value[end..].strip_prefix(b"\"")?;
                each(name, &value[..end]);
            }
            _ => return None,
        }
    }
}

/// The cell at the start of `bytes`, its value and its place, if all of it stands there and is written
/// as Excel does it. The XML reader takes much longer.
fn usual<'a>(bytes: &'a [u8], row: &str) -> Option<(Cell, &'a [u8], Range<usize>)> {
    const FORMS: [(&[u8], &[u8]); 3] = [
        (b"<v", b"</v>"),
        (b"<f", b"</f>"),
        (b"<is><t", b"</t></is>"),
    ];
    let start = bytes.iter().position(|b| !b.is_ascii_whitespace())?;
    let mut rest = bytes[start..].strip_prefix(b"<c")?;
    let (mut cell, mut value) = (Cell::default(), &[][..]);
    if !attributes(&mut rest, |name, value| cell.attribute(name, value, row))? {
        loop {
            if let Some(after) = rest.strip_prefix(b"</c>") {
                rest = after;
                break;
            }
            let (open, close) = FORMS.iter().find(|(open, _)| rest.starts_with(open))?;
            rest = &rest[open.len()..];
            let formula = *open == b"<f";
            cell.formula |= formula;
            cell.value |= !formula;
            if !attributes(&mut rest, |_, _| ())? {
                let end = memchr::memchr(b'<', rest)?;
                if !formula {
                    value = &rest[..end];
                }
                rest = rest[end..].strip_prefix(*close)?;
            }
        }
    }
    Some((cell, value, start..bytes.len() - rest.len()))
}

/// What stays of the row at hand.
#[derive(Default)]
struct Row<'a> {
    text: Vec<u8>,
    /// Its number, if it says so.
    number: String,
    /// Its values only tell that it is not empty.
    hidden: bool,
    /// Its place, counted from one, and the hidden rows so far.
    at: u32,
    folded: Vec<Range<u32>>,
    /// Hidden rows whose values stay, in ascending order.
    begins: &'a [u32],
    /// Its sheet shows. Of another one, only the rows are of interest.
    shows: bool,
    /// The cell at hand, where it starts, and its value.
    cell: Cell,
    start: usize,
    value: Vec<u8>,
    formula: bool,
    /// The last cell that went. The one behind it can lack a name for its place.
    gone: Vec<u8>,
    /// The cells of a hidden row that stay show that it holds something. No more are needed.
    told: bool,
    /// The number of a text in a hidden row. A text can be empty, but two of them are not.
    text_number: Option<Vec<u8>>,
}

impl Row<'_> {
    fn begin(&mut self, tag: &BytesStart<'_>) -> Result<()> {
        let line = Line::of(tag)?;
        self.text.clear();
        self.gone.clear();
        self.number = line.number().map_or(String::new(), |n| n.to_string());
        self.at = line.number().unwrap_or(self.at.saturating_add(1));
        self.hidden = line.closed && self.begins.binary_search(&self.at).is_err();
        if line.closed && self.at <= MAX_ROWS {
            match self.folded.last_mut() {
                Some(rows) if rows.end == self.at => rows.end += 1,
                Some(rows) if rows.end > self.at => (),
                _ => self.folded.push(self.at..self.at + 1),
            }
        }
        (self.told, self.text_number) = (false, None);
        Ok(())
    }

    /// Nobody can see a cell that holds nothing. Of a hidden row, a value stays that shows that the
    /// row is not empty.
    fn stays(&mut self, cell: Cell, value: &[u8]) -> bool {
        // Such a cell hides the row that it names together with its own.
        if cell.own != Some(true) {
            return true;
        }
        if !self.shows || !(cell.value || cell.formula) {
            return false;
        }
        if !self.hidden {
            return true;
        }
        let mut stays = cell.formula || !self.told;
        // The spelling of a character can hide that it is a space.
        let shows = |value: &str| !value.contains(['&', '_']) && !value.trim().is_empty();
        if !self.told && str::from_utf8(value).is_ok_and(shows) {
            if !cell.shared {
                self.told = true;
            } else if let Some(other) = &self.text_number {
                self.told = other != value;
                stays = cell.formula || self.told;
            } else {
                self.text_number = Some(value.to_owned());
            }
        }
        stays
    }

    /// Takes the cells at the start of `bytes` that are written as usual, and tells their length.
    fn usual(&mut self, bytes: &[u8]) -> usize {
        let mut at = 0;
        while let Some((cell, value, place)) = usual(&bytes[at..], &self.number) {
            self.place(cell);
            let to = match self.stays(cell, value) {
                true => &mut self.text,
                false => &mut self.gone,
            };
            to.extend_from_slice(&bytes[at..][place.clone()]);
            at += place.end;
        }
        at
    }

    /// The place of the next cell. Without a name, it depends on the cell before it.
    fn place(&mut self, cell: Cell) {
        if cell.own.is_none() {
            self.text.extend_from_slice(&self.gone);
        }
        self.gone.clear();
    }

    /// Takes the next tag or text of the row, this far below it.
    fn add(&mut self, event: &Event<'_>, depth: usize) -> Result<()> {
        let mut over = false;
        match event {
            Event::Start(tag) | Event::Empty(tag) => match depth {
                0 => self.begin(tag)?,
                1 => {
                    self.cell = Cell::default();
                    for (name, value) in Raw::of(tag) {
                        let (name, value) = (name.as_bytes(), value.as_bytes());
                        self.cell.attribute(name, value, &self.number);
                    }
                    self.place(self.cell);
                    self.start = self.text.len();
                    self.value.clear();
                    over = matches!(event, Event::Empty(_));
                }
                2 => {
                    self.formula = local(tag.name().as_ref()) == "f";
                    self.cell.formula |= self.formula;
                    self.cell.value |= !self.formula;
                }
                _ => (),
            },
            Event::End(_) => over = depth == 1,
            Event::Text(text) if depth > 2 && self.hidden && !self.formula => {
                self.value.extend_from_slice(text.as_bytes());
            }
            // Nothing tells whether that is a space.
            Event::GeneralRef(_) | Event::CData(_) => self.value.push(b'&'),
            _ => (),
        }
        Writer::new(&mut self.text).write_event(event.borrow())?;
        if over {
            let value = std::mem::take(&mut self.value);
            if !self.stays(self.cell, &value) {
                self.gone.extend_from_slice(&self.text[self.start..]);
                self.text.truncate(self.start);
            }
            self.value = value;
        }
        Ok(())
    }
}

/// What is known about a sheet only behind its cells.
struct After {
    /// How many bytes stand there.
    size: u64,
    /// The hidden rows in which merged areas begin that show further down, from one, in ascending
    /// order. The texts of these areas stand there.
    begins: Vec<u32>,
}

/// A sheet in so much room. Nothing where it is not certain what follows its cells.
fn shortened<R: Read + Seek>(
    zip: &mut ZipArchive<R>,
    name: &str,
    room: u64,
    shows: bool,
) -> Result<Option<Part>> {
    // What follows the cells is mostly short, and says nothing about hidden rows. If it is not so, a
    // second copy, which has no more rows, leaves room for all of it and keeps these rows.
    let mut after = After {
        size: (room / 8).min(FRAME as u64),
        begins: Vec::new(),
    };
    for again in [false, true] {
        let Ok(file) = zip.by_name(name) else {
            return Ok(None);
        };
        // The checksum is compared by the read behind the last byte.
        let size = file.size().saturating_add(1);
        let from = BufReader::with_capacity(256 << 10, file.take(size));
        let mut found = None;
        let part = Part::new(name, |out| {
            let room = room.saturating_sub(after.size);
            found = copy(from, room, shows, &after.begins, out)?;
            Ok(())
        });
        cancel::check()?;
        // Whatever is wrong with the sheet, it is not told.
        let (Ok(part), Some(found)) = (part, found) else {
            return Ok(None);
        };
        if part.size <= room && (again || found.begins.is_empty()) {
            return Ok(Some(part));
        }
        after = After {
            size: after.size.max(found.size),
            ..found
        };
    }
    Ok(None)
}

/// Copies a sheet row by row: so many bytes, and all that follows the cells. The values of the hidden
/// rows in `begins` stay. The answer is nothing where the copy is of no use.
fn copy<R: Read>(
    mut from: BufReader<Take<R>>,
    room: u64,
    shows: bool,
    begins: &[u32],
    out: &mut Counted<'_>,
) -> Result<Option<After>> {
    if needs_conversion(from.fill_buf()?) {
        return Ok(None);
    }
    let mut xml = Reader::from_reader(Steps { from, left: FRAME });
    let mut buffer = Vec::new();
    let mut head = Writer::new(Vec::new());
    // The way to the cells
    let name = loop {
        buffer.clear();
        xml.get_mut().left = FRAME;
        let event = xml.read_event_into(&mut buffer).map_err(invalid)?;
        let name = match &event {
            Event::Eof | Event::DocType(_) => return Ok(None),
            Event::Start(tag) => Some(tag.name().as_ref().to_owned()),
            _ => None,
        };
        head.write_event(event)?;
        if head.get_ref().len() > FRAME {
            return Ok(None);
        }
        if let Some(name) = name.filter(|name| local(name) == "sheetData") {
            break name;
        }
    };
    let head = head.into_inner();
    let frame = head.len() + name.len() + END.len() + 32;
    let Some(mut left) = room.checked_sub(frame as u64) else {
        return Ok(None);
    };
    out.write_all(&head)?;
    let mut row = Row {
        shows,
        begins,
        ..Row::default()
    };
    let (mut full, mut depth, mut tag) = (false, 0usize, true);
    loop {
        cancel::check()?;
        xml.get_mut().left = FRAME;
        // Behind a text, the XML reader only takes a tag.
        if depth == 1 && tag {
            let mut cells = xml.stream();
            let bytes = cells.get_mut().from.fill_buf()?;
            let mut length = 0;
            if !full {
                length = row.usual(bytes);
            } else {
                while let Some((_, _, place)) = usual(&bytes[length..], "") {
                    length += place.end;
                }
            }
            cells.consume(length);
        }
        buffer.clear();
        let event = xml.read_event_into(&mut buffer).map_err(invalid)?;
        tag = matches!(event, Event::Start(_) | Event::Empty(_) | Event::End(_));
        let mut over = false;
        match &event {
            Event::Eof | Event::DocType(_) => return Ok(None),
            // The names of all open elements stay in memory.
            Event::Start(_) if depth == DEEP => return Ok(None),
            Event::Start(_) => depth += 1,
            Event::End(_) if depth == 0 => break,
            Event::End(_) => {
                depth -= 1;
                over = depth == 0;
            }
            Event::Empty(_) => over = depth == 0,
            // Between two rows
            _ if depth == 0 => continue,
            _ => (),
        }
        if full {
            continue;
        }
        let below = depth - usize::from(matches!(event, Event::Start(_)));
        row.add(&event, below)?;
        let long = row.text.len() > ROW;
        if !over && !long {
            continue;
        }
        match left.checked_sub(row.text.len() as u64).filter(|_| !long) {
            Some(rest) => {
                left = rest;
                out.write_all(&row.text)?;
            }
            None => {
                full = true;
                out.write_all(format!("<?{} {}?>", *END, row.number).as_bytes())?;
            }
        }
    }
    out.write_all(format!("</{name}>").as_bytes())?;
    // The rest as it is, to the last byte
    let mut rest = xml.into_inner().from;
    let mut tail = Vec::new();
    (&mut rest).take(FRAME as u64 + 1).read_to_end(&mut tail)?;
    out.write_all(&tail)?;
    let whole = tail.len() <= FRAME && rest.fill_buf()?.is_empty() && rest.get_ref().limit() == 1;
    if !whole {
        return Ok(None);
    }
    let mut begins = Vec::new();
    if shows && !row.folded.is_empty() {
        let (areas, _) = merged(str::from_utf8(&tail).map_err(invalid)?)?;
        for area in areas {
            let (first, last) = (area.start.0 + 1, area.end.0 + 1);
            let i = row.folded.partition_point(|rows| rows.end <= first);
            let rows = row.folded.get(i).filter(|rows| rows.contains(&first));
            begins.extend(rows.filter(|rows| rows.end <= last).map(|_| first));
        }
        begins.sort_unstable();
        begins.dedup();
    }
    Ok(Some(After {
        size: tail.len() as u64,
        begins,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sheet as it stands in the copy.
    fn copied(xml: &str, room: u64, shows: bool, buffer: usize) -> Option<String> {
        let from = xml.as_bytes().take(xml.len() as u64 + 1);
        let from = BufReader::with_capacity(buffer, from);
        let mut rest = None;
        let part = Part::new("sheet", |out| {
            rest = copy(from, room, shows, &[], out)?;
            Ok(())
        });
        let text = text(&mut package(part.ok()?));
        rest.map(|_| text)
    }

    fn package(part: Part) -> ZipArchive<Cursor<Vec<u8>>> {
        ZipArchive::new(Cursor::new(part.package)).unwrap()
    }

    fn text(package: &mut ZipArchive<Cursor<Vec<u8>>>) -> String {
        let mut text = String::new();
        let mut part = package.by_index(0).unwrap();
        part.read_to_string(&mut text).unwrap();
        text.replace(&*END, "END")
    }

    #[test]
    fn cells_that_nobody_can_see_go() {
        let sheet = |row: &str, cells: &str| {
            format!(
                "<worksheet><sheetData><row r=\"5\"{row}>{cells}</row></sheetData><end/></worksheet>"
            )
        };
        let (shows, hidden) = ("", " hidden=\"1\"");
        let (empty, value) = (r#"<c r="A5" s="1"/>"#, r#"<c r="B5"><v>1</v></c>"#);
        let (first, second) = (
            r#"<c r="C5" t="s"><v>7</v></c>"#,
            r#"<c r="D5" t="s"><v>8</v></c>"#,
        );
        let formula = r#"<c r="E5"><f t="shared" ref="E5:E9" si="0">A1</f><v>3</v></c>"#;
        let blank = r#"<c r="F5" t="inlineStr"><is><t> </t></is></c>"#;
        for (row, cells, left) in [
            (shows, vec![empty, value, empty, blank], vec![value, blank]),
            // The place of a cell without a name depends on the one before it.
            (shows, vec![empty, "<c/>", empty], vec![empty, "<c/>"]),
            // These hide a row that they name.
            (hidden, vec!["<c r=\"A9\"/>", empty], vec!["<c r=\"A9\"/>"]),
            (hidden, vec!["<c r=\"a5\"/>"], vec!["<c r=\"a5\"/>"]),
            // A single number shows that a hidden row is not empty. A text can be empty itself.
            (hidden, vec![value, first, value], vec![value]),
            (
                hidden,
                vec![blank, first, first, second, value],
                vec![blank, first, second],
            ),
            (hidden, vec![value, formula, second], vec![value, formula]),
        ] {
            let whole = sheet(row, &cells.concat());
            let text = copied(&whole, 1000, true, 4096);
            assert_eq!(text, Some(sheet(row, &left.concat())), "{whole}");
        }
        // Only the rows of a sheet that does not show are of interest.
        let whole = sheet(hidden, &[empty, value, formula].concat());
        assert_eq!(copied(&whole, 1000, false, 4096), Some(sheet(hidden, "")));
    }

    #[test]
    fn elements_in_elements_beyond_those_of_any_sheet_are_not_followed() {
        let sheet = |times: usize| {
            let (begin, end) = ("<a>".repeat(times), "</a>".repeat(times));
            format!("<worksheet><sheetData><row r=\"1\">{begin}{end}</row></sheetData></worksheet>")
        };
        for room in [0, 1 << 20] {
            assert!(copied(&sheet(DEEP - 1), 200 + room, true, 4096).is_some());
            assert_eq!(copied(&sheet(DEEP), 200 + room, true, 4096), None);
        }
    }

    #[test]
    fn the_short_way_for_usual_cells_changes_nothing() {
        const CELLS: [&str; 18] = [
            r#"<c r="A5"/>"#,
            r#"<c r="B5" s="1"/>"#,
            r#"<c s="1" r="C5"></c>"#,
            "<c/>",
            r#"<c s="2"><v>4</v></c>"#,
            r#"<c r="D5" t="s"><v>7</v></c>"#,
            r#"<c r="E5" t="s"><v>7</v></c>"#,
            r#"<c r="F5" t="s"><v>8</v></c>"#,
            r#"<c r="G5"><v>1.5</v></c>"#,
            r#"<c r="H5" t="str"><f>A1&amp;"b"</f><v> </v></c>"#,
            r#"<c r="I5" t="inlineStr"><is><t xml:space="preserve"> 資 </t></is></c>"#,
            r#"<c r="J5" t="inlineStr"><is><t>a&#32;b_c</t></is></c>"#,
            r#"<c r="K5"><f t="shared" ref="K5:K9" si="0">A5</f></c>"#,
            r#"<c r="L5"><f t="shared" si="0"/><v>3</v></c>"#,
            r#"<c r="M9"/>"#,
            r#"<c r="AAAA5"/>"#,
            "\n ",
            "<!-- a --><c r='N5'/>",
        ];
        const ROWS: [&str; 5] = [
            r#"<row r="5">"#,
            r#"<row r="5" hidden="1">"#,
            r#"<row r="5" ht="0">"#,
            r#"<row hidden="1">"#,
            r#"<row r="6">"#,
        ];
        let mut seed = 1u64;
        let mut any = |n: usize| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) as usize % n
        };
        for round in 0..300 {
            let mut rows = String::new();
            for _ in 0..any(6) {
                let cells: String = (0..any(12)).map(|_| CELLS[any(CELLS.len())]).collect();
                rows.push_str(&format!("{}{cells}</row>", ROWS[any(ROWS.len())]));
            }
            let sheet = format!("<worksheet><sheetData>{rows}</sheetData><end/></worksheet>");
            let (shows, room) = (round % 5 > 0, 200 + any(sheet.len()) as u64);
            // The space between two cells says nothing.
            let read = |sheet: &str, room, buffer| {
                let text = copied(sheet, room, shows, buffer).unwrap();
                text.replace("<c  ", "<c ").replace("\n ", "")
            };
            // Only the XML reader takes a tag with two spaces.
            let expected = read(&sheet.replace("<c ", "<c  "), 1 << 20, 4096);
            for buffer in [40, 90, 4096] {
                assert_eq!(read(&sheet, 1 << 20, buffer), expected, "{sheet}");
                let cut = read(&sheet, room, buffer);
                let (rows, rest) = cut.split_once("<?END").unwrap_or((&cut, ""));
                assert!(expected.starts_with(rows), "{cut}");
                assert!(rest.is_empty() || rest.ends_with("?></sheetData><end/></worksheet>"));
            }
        }
    }

    #[test]
    fn the_text_of_an_area_stays_that_shows_further_down() {
        // Of these rows, only the first value is left.
        let sheet = |reduced: &[u32]| {
            let row = |n: u32| {
                let hidden = if matches!(n, 1 | 5) {
                    ""
                } else {
                    " hidden=\"1\""
                };
                let columns = if reduced.contains(&n) { 1 } else { 3 };
                let cell = |column| format!("<c r=\"{column}{n}\"><v>{n}</v></c>");
                let cells: String = ["A", "B", "C"][..columns].iter().map(cell).collect();
                format!("<row r=\"{n}\"{hidden}>{cells}</row>")
            };
            let rows: String = (1..=7).map(row).collect();
            // The first one shows in row 5, the others nowhere.
            let areas = ["C2:C5", "B3:B4", "C6:D7"].map(|at| format!("<mergeCell ref=\"{at}\"/>"));
            let areas = areas.concat();
            format!(
                "<worksheet><sheetData>{rows}</sheetData><mergeCells>{areas}</mergeCells></worksheet>"
            )
        };
        let whole = sheet(&[]);
        let whole = Part::new("sheet", |out| Ok(out.write_all(whole.as_bytes())?)).unwrap();
        let part = shortened(&mut package(whole), "sheet", 10_000, true);
        let text = text(&mut package(part.unwrap().unwrap()));
        assert_eq!(text, sheet(&[3, 4, 6, 7]));
    }

    #[test]
    fn a_sheet_ends_with_the_last_row_that_fits() {
        let row = |n: u32| format!("<row r=\"{n}\"><c r=\"A{n}\"><v>{n}</v></c></row>");
        let sheet = |rows: &str| {
            format!("<x:worksheet><x:sheetData>{rows}</x:sheetData><end/></x:worksheet>")
        };
        let whole = sheet(&(1..=9).map(row).collect::<String>());
        let room =
            |rows: &str| (sheet(rows).len() - "</x:sheetData><end/></x:worksheet>".len()) as u64;
        // What stands before the rows and the mark needs room, too.
        let frame = ("x:sheetData".len() + END.len() + 32) as u64;
        let two = [row(1), row(2)].concat();
        for (less, last) in [(0, 2), (1, 1)] {
            let rows: String = (1..=last).map(row).collect();
            let expected = sheet(&format!("{rows}<?END {}?>", last + 1));
            let found = copied(&whole, room(&two) + frame - less, true, 50);
            assert_eq!(found, Some(expected));
        }
        assert_eq!(copied(&whole, frame, true, 50), None);
        // Nothing tells what follows the cells.
        for torn in [&whole[..whole.len() - 40], "<worksheet/>", ""] {
            assert_eq!(copied(torn, 1000, true, 50), None, "{torn}");
        }
    }
}
