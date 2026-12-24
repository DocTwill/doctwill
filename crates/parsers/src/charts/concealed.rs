//! Points that a chart does not draw because their cells are hidden.
//!
//! A chart plots the visible cells of its sources only, unless its setting `plotVisOnly` is off:
//! the points whose values stand in a hidden row or column are left out of the drawing, though
//! the cache in the chart part can still hold them. A chart without the setting plots visible
//! cells only, as the value of a boolean chart setting defaults to on, except in a file of Office
//! 2007: it left the setting out when a chart plots hidden cells too. LibreOffice 25 reads both
//! cases the same way.
//!
//! Where the workbook of a chart is there and cannot be read, nothing tells its hidden cells from
//! the others. Then no point that stands in it is told, and a warning says so.
use super::{binary, part_text};
use crate::{
    bands::Hiding,
    sheet_media::{find, links},
    visibility::Hidden,
    xls_records::Cover,
};
use doctwill_core::{Error, Result, invalid};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    io::{Cursor, Read, Seek},
};
use zip::ZipArchive;

const WORKBOOK: &str = "xl/workbook.xml";

/// A sheet that is there and cannot be read.
pub(crate) struct Everything;

impl Hiding for Everything {
    fn row(&self, _: u32) -> bool {
        true
    }
    fn column(&self, _: u32) -> bool {
        true
    }
}

/// The hidden rows and columns of the sheets that series refer to.
pub(crate) trait Lines {
    /// The sheet of this name, written as in a reference. One that cannot be read hides all its
    /// cells. Nothing when the chart has no workbook, or the workbook no such sheet.
    fn sheet(&mut self, name: &str) -> Option<&dyn Hiding>;

    /// Whether a chart without `plotVisOnly` plots hidden cells too.
    fn plotted_without_setting(&mut self) -> bool;

    /// Warnings about parts that were too large to read, once.
    fn skipped(&mut self) -> Vec<String>;
}

/// Whether Office 2007 wrote the package: it leaves `plotVisOnly` out of a chart that plots hidden
/// cells too. Later versions write the setting either way. `skipped` gets a warning about a part
/// that is too large to read.
pub(crate) fn office_2007<R: Read + Seek>(
    zip: &mut ZipArchive<R>,
    skipped: &mut Vec<String>,
) -> bool {
    const PART: &str = "docProps/app.xml";
    let read = |zip: &mut ZipArchive<R>| -> Result<bool> {
        let xml = part_text(zip, PART)?;
        let doc = crate::tree::parse(&xml)?;
        let text = |name| {
            let node = doc.descendants().find(|n| n.tag_name().name() == name);
            node.and_then(|n| n.text()).unwrap_or("").trim().to_owned()
        };
        let version = text("AppVersion");
        Ok(text("Application").starts_with("Microsoft") && version.starts_with("12."))
    };
    read(zip).unwrap_or_else(|error| {
        if matches!(error, Error::Limit(..)) {
            skipped.push(format!("{PART} skipped: {error}"));
        }
        false
    })
}

/// A warning that charts lack the points that stand in this part.
fn unread(part: &str, error: &Error) -> String {
    format!("Left out the points of charts on {part}, which cannot be read: {error}")
}

/// The sheets of a workbook, scanned when a series first refers to them.
pub(crate) struct Workbook<'a, R> {
    zip: ZipArchive<R>,
    /// Sheets that the reader of the workbook scanned already, by name.
    known: Option<&'a HashMap<String, Hidden>>,
    /// Name and part by the lowercase name, as Excel compares names. A part that the file does not
    /// name is empty. The inner map is missing when the list of sheets cannot be read.
    parts: Option<Option<HashMap<String, (String, String)>>>,
    /// Nothing for a sheet that cannot be read.
    scanned: HashMap<String, Option<Hidden>>,
    /// Bytes of sheet parts that may still be scanned, of `limit`.
    pub budget: u64,
    limit: u64,
    /// Office 2007 wrote the charts that refer to this workbook. Known once asked.
    office_2007: Option<bool>,
    /// The part that embeds the workbook, for warnings.
    embedded: Option<String>,
    skipped: Vec<String>,
}

impl<'a, R: Read + Seek> Workbook<'a, R> {
    pub fn new(
        zip: ZipArchive<R>,
        known: Option<&'a HashMap<String, Hidden>>,
        budget: u64,
    ) -> Self {
        Self {
            zip,
            known,
            parts: None,
            scanned: HashMap::new(),
            budget,
            limit: budget,
            office_2007: None,
            embedded: None,
            skipped: Vec::new(),
        }
    }

    /// The part with the list of the sheets.
    fn list(&self) -> &'static str {
        let there = |part| find(&self.zip, part).is_some();
        match there(binary::WORKBOOK) && !there(WORKBOOK) {
            true => binary::WORKBOOK,
            false => WORKBOOK,
        }
    }

    fn unread(&mut self, part: &str, error: &Error) {
        let place = self.embedded.as_ref().map(|p| format!(" of {p}"));
        let place = place.unwrap_or_default();
        self.skipped.push(unread(&format!("{part}{place}"), error));
    }

    fn index(&mut self) -> Result<HashMap<String, (String, String)>> {
        let list = self.list();
        let targets = links(&mut self.zip, list, "worksheet")?;
        let sheet = |(name, id): (String, String)| {
            let part = targets.get(&id).cloned().unwrap_or_default();
            (name.to_lowercase(), (name, part))
        };
        // Nothing tells which of two sheets with one name a chart means.
        let mut all: HashMap<_, (String, String)> = HashMap::new();
        let mut add = |(name, sheet)| {
            let known = all.entry(name).and_modify(|(_, part)| part.clear());
            known.or_insert(sheet);
        };
        if list == binary::WORKBOOK {
            let part = crate::tree::bytes(&mut self.zip, list)?;
            binary::sheets(&part)?
                .into_iter()
                .map(sheet)
                .for_each(&mut add);
            return Ok(all);
        }
        let xml = part_text(&mut self.zip, list)?;
        let doc = crate::tree::parse(&xml)?;
        let sheets = doc.descendants().filter(|n| n.tag_name().name() == "sheet");
        let sheets = sheets.filter_map(|node| {
            let id = crate::office::names::relationship(node, "id").unwrap_or_default();
            Some((node.attribute("name")?.to_owned(), id.to_owned()))
        });
        sheets.map(sheet).for_each(&mut add);
        Ok(all)
    }

    fn scan(&mut self, part: &str) -> Result<Hidden> {
        let binary = self.list() == binary::WORKBOOK;
        let file = self.zip.by_name(part).map_err(invalid)?;
        let size = file.size();
        self.budget = self
            .budget
            .checked_sub(size)
            .ok_or(Error::Limit("max_archive_bytes", self.limit as usize))?;
        match binary {
            true => binary::scan(file.take(size)),
            false => crate::visibility::scan(file.take(size)),
        }
    }
}

impl<R: Read + Seek> Lines for Workbook<'_, R> {
    fn sheet(&mut self, name: &str) -> Option<&dyn Hiding> {
        if self.parts.is_none() {
            let index = self.index();
            if let Err(error) = &index {
                self.unread(self.list(), error);
            }
            self.parts = Some(index.ok());
        }
        let Some(parts) = self.parts.as_ref()? else {
            return Some(&Everything);
        };
        let (name, part) = parts.get(&name.to_lowercase())?.clone();
        if let Some(hidden) = self.known.and_then(|known| known.get(&name)) {
            return Some(hidden);
        }
        if !self.scanned.contains_key(&part) {
            let hidden = self.scan(&part);
            match &hidden {
                Err(error) => {
                    let place = if part.is_empty() { "a sheet" } else { &part };
                    self.unread(place, error);
                }
                Ok(Hidden { end: Some(row), .. }) => {
                    let limit = Error::Limit("max_archive_bytes", self.limit as usize);
                    self.unread(&format!("{part} from row {} on", row + 1), &limit);
                }
                Ok(_) => (),
            }
            self.scanned.insert(part.clone(), hidden.ok());
        }
        Some(match self.scanned.get(&part)? {
            Some(hidden) => hidden,
            None => &Everything,
        })
    }

    fn plotted_without_setting(&mut self) -> bool {
        if self.office_2007.is_none() {
            let mut skipped = Vec::new();
            self.office_2007 = Some(office_2007(&mut self.zip, &mut skipped));
            self.skipped.append(&mut skipped);
        }
        self.office_2007 == Some(true)
    }

    fn skipped(&mut self) -> Vec<String> {
        std::mem::take(&mut self.skipped)
    }
}

/// What a chart of a document or presentation brings along for its numbers.
enum Book {
    Package(Box<Workbook<'static, Cursor<Vec<u8>>>>),
    /// A workbook as Excel wrote it before 2007, by the lowercase names of its sheets.
    Old(HashMap<String, Cover>),
    /// It is there and cannot be read.
    Unread,
}

/// Why the sheets of a workbook from before 2007 cannot be told.
fn lost() -> Error {
    invalid("its records cannot be followed")
}

fn old(bytes: &[u8]) -> Result<Book> {
    let sheets = crate::xls_records::hiding(bytes)
        .ok_or_else(lost)?
        .into_iter();
    let sheets = sheets.map(|(sheet, hidden)| (sheet.to_lowercase(), hidden));
    Ok(Book::Old(sheets.collect()))
}

/// The workbooks that the charts of a document or presentation embed as their sources. Each is
/// opened when a series first refers to one of its sheets, once for all the charts that share it,
/// and one budget bounds the bytes read of all of them.
pub(crate) struct Embedded<R> {
    package: ZipArchive<R>,
    /// The chart whose series are read, and the part with its workbook once looked up.
    chart: String,
    source: Option<Option<String>>,
    entries: usize,
    /// Bytes of embedded workbooks and their sheets that may still be read, of `limit`.
    budget: u64,
    limit: u64,
    office_2007: bool,
    /// Nothing for a part that holds no workbook.
    books: BTreeMap<String, Option<Book>>,
    skipped: Vec<String>,
}

impl<R: Read + Seek> Embedded<R> {
    pub fn new(package: ZipArchive<R>, budget: u64, entries: usize, office_2007: bool) -> Self {
        Self {
            package,
            chart: String::new(),
            source: None,
            entries,
            budget,
            limit: budget,
            office_2007,
            books: BTreeMap::new(),
            skipped: Vec::new(),
        }
    }

    /// The series that follow are those of this chart part.
    pub fn chart(&mut self, chart: &str) {
        chart.clone_into(&mut self.chart);
        self.source = None;
    }

    /// The part that holds the workbook of the chart. A linked one is not in the package.
    fn find(&mut self) -> Result<Option<String>> {
        for kind in ["package", "oleObject"] {
            let links = links(&mut self.package, &self.chart, kind)?;
            let there = links.into_values();
            let there = there.filter(|part| find(&self.package, part).is_some());
            if let Some(part) = there.min() {
                return Ok(Some(part));
            }
        }
        Ok(None)
    }

    /// The part with the workbook of the chart that was read last.
    pub fn workbook(&mut self) -> Option<String> {
        if self.source.is_none() {
            self.source = Some(self.find().ok()?);
        }
        self.source.clone().flatten()
    }

    /// Nothing when the part is an object without any content.
    fn open(&mut self, name: &str) -> Result<Option<Book>> {
        let file = self.package.by_name(name).map_err(invalid)?;
        // A workbook that deflates as no real one does is not opened.
        let size = crate::tree::check(&file)?;
        self.budget = self
            .budget
            .checked_sub(size)
            .ok_or(Error::Limit("max_archive_bytes", self.limit as usize))?;
        let mut bytes = Vec::new();
        file.take(size).read_to_end(&mut bytes)?;
        if bytes.starts_with(&[0xd0, 0xcf, 0x11, 0xe0]) {
            let mut file = cfb::CompoundFile::open(Cursor::new(&bytes)).map_err(invalid)?;
            if !file.walk().any(|entry| entry.is_stream()) {
                return Ok(None);
            }
            if !file.is_stream("Package") {
                return old(&bytes).map(Some);
            }
            let mut inner = Vec::new();
            let stream = file.open_stream("Package")?;
            stream.take(size).read_to_end(&mut inner)?;
            bytes = inner;
        }
        let zip = ZipArchive::new(Cursor::new(bytes)).map_err(invalid)?;
        if zip.len() > self.entries {
            return Err(Error::Limit("max_entries", self.entries));
        }
        let mut book = Workbook::new(zip, None, 0);
        book.limit = self.limit;
        book.office_2007 = Some(self.office_2007);
        book.embedded = Some(name.to_owned());
        Ok(Some(Book::Package(Box::new(book))))
    }
}

impl<R: Read + Seek> Lines for Embedded<R> {
    fn sheet(&mut self, name: &str) -> Option<&dyn Hiding> {
        if self.source.is_none() {
            let found = self.find().unwrap_or_else(|error| {
                // Nothing says whether the chart has a workbook.
                let chart = self.chart.clone();
                self.skipped.push(unread(&chart, &error));
                self.books.insert(chart.clone(), Some(Book::Unread));
                Some(chart)
            });
            self.source = Some(found);
        }
        let source = self.source.clone().flatten()?;
        if !self.books.contains_key(&source) {
            let book = self.open(&source).unwrap_or_else(|error| {
                self.skipped.push(unread(&source, &error));
                Some(Book::Unread)
            });
            self.books.insert(source.clone(), book);
        }
        match self.books.get_mut(&source)?.as_mut()? {
            Book::Unread => Some(&Everything),
            Book::Old(sheets) => {
                let sheet = sheets.get_mut(&name.to_lowercase())?;
                if sheet.is_none() {
                    let place = format!("a sheet of {source}");
                    self.skipped.push(unread(&place, &lost()));
                }
                Some(&**sheet.get_or_insert_with(|| Box::new(Everything)))
            }
            Book::Package(book) => {
                // A sheet is scanned once, from the budget of all workbooks.
                book.budget = self.budget;
                let found = book.sheet(name).is_some();
                self.budget = book.budget;
                found.then(|| book.sheet(name))?
            }
        }
    }

    fn plotted_without_setting(&mut self) -> bool {
        self.office_2007
    }

    fn skipped(&mut self) -> Vec<String> {
        let mut skipped = std::mem::take(&mut self.skipped);
        for book in self.books.values_mut().flatten() {
            if let Book::Package(book) = book {
                skipped.extend(book.skipped());
            }
        }
        skipped
    }
}

/// A row or column of cells on one sheet, zero-based and inclusive.
struct Line {
    sheet: String,
    from: (u32, u32),
    to: (u32, u32),
}

impl Line {
    fn len(&self) -> u64 {
        u64::from(self.to.0 - self.from.0) + u64::from(self.to.1 - self.from.1) + 1
    }

    fn cell(&self, offset: u64) -> (u32, u32) {
        let offset = u32::try_from(offset).unwrap_or(u32::MAX);
        if self.from.0 == self.to.0 {
            (self.from.0, self.from.1.saturating_add(offset))
        } else {
            (self.from.0.saturating_add(offset), self.from.1)
        }
    }
}

/// A cell such as `$B$12`, zero-based.
fn cell(text: &str) -> Option<(u32, u32)> {
    let text = text.trim().replace('$', "");
    let split = text.find(|c: char| c.is_ascii_digit())?;
    let (letters, digits) = text.split_at(split);
    if letters.is_empty() || letters.len() > 3 || !letters.bytes().all(|b| b.is_ascii_alphabetic())
    {
        return None;
    }
    let column = letters.bytes().fold(0u32, |column, b| {
        column * 26 + u32::from(b.to_ascii_uppercase() - b'A' + 1)
    });
    let row: u32 = digits.parse().ok()?;
    ((1..=1_048_576).contains(&row) && (1..=16_384).contains(&column))
        .then(|| (row - 1, column - 1))
}

/// The rows and columns of cells that a reference such as `'Q1 Sales'!$B$2:$B$9` or
/// `(Data!$B$2:$B$4,Data!$B$7)` names, in their order. None for a name, a rectangle, a whole
/// column or another workbook.
fn lines(reference: &str) -> Option<Vec<Line>> {
    let reference = reference.trim();
    let mut rest = reference
        .strip_prefix('(')
        .and_then(|r| r.strip_suffix(')'))
        .unwrap_or(reference);
    let mut lines = Vec::new();
    loop {
        let (sheet, after) = match rest.strip_prefix('\'') {
            Some(quoted) => {
                let mut name = String::new();
                let mut chars = quoted.char_indices().peekable();
                let end = loop {
                    let (at, c) = chars.next()?;
                    if c != '\'' {
                        name.push(c);
                    } else if chars.next_if(|(_, c)| *c == '\'').is_some() {
                        name.push('\'');
                    } else {
                        break at + 1;
                    }
                };
                (name, &quoted[end..])
            }
            None => {
                let bang = rest.find('!')?;
                (rest[..bang].to_owned(), &rest[bang..])
            }
        };
        if sheet.is_empty() || sheet.contains('[') {
            return None;
        }
        let after = after.strip_prefix('!')?;
        let (area, next) = match after.split_once(',') {
            Some((area, next)) => (area, Some(next)),
            None => (after, None),
        };
        let (from, to) = area.split_once(':').unwrap_or((area, area));
        let (from, to) = (cell(from)?, cell(to)?);
        if to.0 < from.0 || to.1 < from.1 || (to.0 != from.0 && to.1 != from.1) {
            return None;
        }
        lines.push(Line { sheet, from, to });
        match next {
            Some(next) => rest = next.trim_start(),
            None => return Some(lines),
        }
    }
}

/// The numbers among `points` whose cells in `reference` stand in a hidden row or column. None
/// when the reference does not name cells of the workbook, or when the cache does not count one
/// point for each of its cells: such a cache may already leave the hidden ones out.
pub(super) fn hidden(
    reference: &str,
    count: Option<usize>,
    points: impl IntoIterator<Item = usize>,
    sheets: &mut dyn Lines,
) -> Option<HashSet<usize>> {
    let lines = lines(reference)?;
    let total = lines
        .iter()
        .try_fold(0u64, |sum, l| sum.checked_add(l.len()))?;
    if count.map(|count| count as u64) != Some(total) {
        return None;
    }
    let mut points = points.into_iter().peekable();
    let mut found = HashSet::new();
    let mut start = 0u64;
    for line in &lines {
        let end = start + line.len();
        let hidden = sheets.sheet(&line.sheet)?;
        while let Some(point) = points.next_if(|&p| (p as u64) < end) {
            let Some(offset) = (point as u64).checked_sub(start) else {
                continue;
            };
            let (row, column) = line.cell(offset);
            if hidden.row(row) || hidden.column(column) {
                found.insert(point);
            }
        }
        start = end;
    }
    Some(found)
}

/// Whether the row or the column that all these cells share is hidden, so that the chart draws none
/// of them.
pub(super) fn gone(reference: &str, sheets: &mut dyn Lines) -> bool {
    let lines = lines(reference).unwrap_or_default();
    let away = |line: &Line| {
        let ((row, column), to) = (line.from, line.to);
        (sheets.sheet(&line.sheet)).is_some_and(|hidden| {
            row == to.0 && hidden.row(row) || column == to.1 && hidden.column(column)
        })
    };
    !lines.is_empty() && lines.iter().all(away)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn references_name_rows_and_columns_of_cells() {
        let named = |reference: &str| {
            let lines = lines(reference)?;
            Some(
                lines
                    .iter()
                    .map(|l| (l.sheet.clone(), l.from, l.to))
                    .collect::<Vec<_>>(),
            )
        };
        assert_eq!(
            named("'Q1 ''24'!$B$2:$B$9"),
            Some(vec![("Q1 '24".into(), (1, 1), (8, 1))])
        );
        assert_eq!(
            named("(Data!$B$2:$B$4,Data!C7)"),
            Some(vec![
                ("Data".into(), (1, 1), (3, 1)),
                ("Data".into(), (6, 2), (6, 2))
            ])
        );
        assert_eq!(
            named("Data!$A$1:$D$1"),
            Some(vec![("Data".into(), (0, 0), (0, 3))])
        );
        for other in [
            "Sales",
            "Data!$A$1:$B$2",
            "Data!$B:$B",
            "[1]Data!$A$1",
            "'[Book.xlsx]Data'!$A$1",
            "Data!$B$4:$B$2",
            "Data!$XFE$1",
            "Data!$A$0",
            "!$A$1",
            "'Data!$A$1",
        ] {
            assert!(named(other).is_none(), "{other}");
        }
    }

    struct Sheet(Hidden);

    impl Lines for Sheet {
        fn sheet(&mut self, name: &str) -> Option<&dyn Hiding> {
            (name == "Data").then_some(&self.0)
        }

        fn plotted_without_setting(&mut self) -> bool {
            false
        }

        fn skipped(&mut self) -> Vec<String> {
            Vec::new()
        }
    }

    #[test]
    fn points_are_hidden_by_their_row_or_column() {
        let scanned = crate::visibility::scan(
            &br#"<worksheet><cols><col min="3" max="3" hidden="1"/></cols><sheetData>
            <row r="3" hidden="1"/></sheetData></worksheet>"#[..],
        );
        let mut sheet = Sheet(scanned.unwrap());
        let mut found = |reference, count| hidden(reference, count, 0..4, &mut sheet);
        assert_eq!(found("Data!$B$2:$B$5", Some(4)), Some(HashSet::from([1])));
        assert_eq!(found("Data!$A$1:$D$1", Some(4)), Some(HashSet::from([2])));
        assert_eq!(
            found("(Data!$B$2,Data!$C$9:$C$10,Data!B3)", Some(4)),
            Some(HashSet::from([1, 2, 3]))
        );
        // A cache without one point for each cell, another sheet or no cells at all.
        assert_eq!(found("Data!$B$2:$B$5", Some(3)), None);
        assert_eq!(found("Data!$B$2:$B$5", None), None);
        assert_eq!(found("Other!$B$2:$B$5", Some(4)), None);
        assert_eq!(found("Total", Some(4)), None);
    }

    type Package = ZipArchive<Cursor<Vec<u8>>>;

    fn zip(parts: &[(&str, &[u8])]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, bytes) in parts {
            let options = zip::write::SimpleFileOptions::default();
            zip.start_file(*name, options).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    /// A presentation whose chart refers to this part, if it has one.
    fn deck(kind: &str, part: Option<&[u8]>) -> Package {
        let link = format!(
            r#"<Relationships><Relationship Id="a" Type="x/{kind}" Target="../embeddings/book"/></Relationships>"#
        );
        let mut parts = vec![("ppt/charts/_rels/chart1.xml.rels", link.as_bytes())];
        parts.extend(part.map(|part| ("ppt/embeddings/book", part)));
        ZipArchive::new(Cursor::new(zip(&parts))).unwrap()
    }

    /// The third row of its sheet is hidden.
    fn workbook() -> Vec<u8> {
        listed(
            br#"<workbook><sheets><sheet name="Data" r:id="r" xmlns:r="r"/></sheets></workbook>"#,
        )
    }
    fn listed(sheets: &[u8]) -> Vec<u8> {
        zip(&[
            ("xl/workbook.xml", sheets),
            (
                "xl/_rels/workbook.xml.rels",
                br#"<Relationships><Relationship Id="r" Type="x/worksheet" Target="sheet.xml"/></Relationships>"#,
            ),
            (
                "xl/sheet.xml",
                br#"<worksheet><sheetData><row r="3" hidden="1"/></sheetData></worksheet>"#,
            ),
        ])
    }

    fn object(streams: &[(&str, &[u8])]) -> Vec<u8> {
        let mut file = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
        for (name, bytes) in streams {
            file.create_stream(name).unwrap().write_all(bytes).unwrap();
        }
        file.into_inner().into_inner()
    }

    /// The points of four rows that are not told, and the warnings.
    fn left_out(package: Package) -> (Option<Vec<usize>>, Vec<String>) {
        let mut books = Embedded::new(package, 1 << 20, 100, false);
        books.chart("ppt/charts/chart1.xml");
        let found = hidden("Data!$B$2:$B$5", Some(4), 0..4, &mut books);
        let found = found.map(|found| {
            let mut found: Vec<_> = found.into_iter().collect();
            found.sort_unstable();
            found
        });
        (found, books.skipped())
    }

    #[test]
    fn a_workbook_inside_an_object_is_read() {
        let package = workbook();
        for (kind, part) in [
            ("package", package.clone()),
            ("oleObject", object(&[("Package", &package)])),
        ] {
            let found = left_out(deck(kind, Some(&part)));
            assert_eq!(found, (Some(vec![1]), Vec::new()), "{kind}");
        }
    }

    #[test]
    fn a_workbook_in_the_binary_format_is_read() {
        use super::super::binary::tests::{book, column, row, sheet};
        let links = br#"<Relationships><Relationship Id="rId1" Type="x/worksheet" Target="sheet.bin"/></Relationships>"#;
        let package = |sheet: &[u8]| {
            zip(&[
                ("xl/workbook.bin", &book(&[("DATA", Some("rId1"))])),
                ("xl/_rels/workbook.bin.rels", links),
                ("xl/sheet.bin", sheet),
            ])
        };
        for (part, expected) in [
            (sheet(&[], &[row(1, 300, 0), row(2, 300, 0x10)]), vec![1]),
            (sheet(&[], &[row(2, 0, 0x20), row(4, 0, 0x30)]), vec![1, 3]),
            (sheet(&[column(1, 2, 2304, 1)], &[]), vec![0, 1, 2, 3]),
            (sheet(&[column(2, 2, 2304, 1)], &[]), vec![]),
        ] {
            let found = left_out(deck("package", Some(&package(&part))));
            assert_eq!(found, (Some(expected), Vec::new()));
        }
        // A workbook with both lists is one in XML, as its readers take it.
        let mut parts = workbook();
        let mut both = zip::ZipWriter::new_append(Cursor::new(&mut parts)).unwrap();
        let options = zip::write::SimpleFileOptions::default();
        both.start_file("xl/workbook.bin", options).unwrap();
        both.write_all(b"records").unwrap();
        both.finish().unwrap();
        let found = left_out(deck("package", Some(&parts)));
        assert_eq!(found, (Some(vec![1]), Vec::new()));
    }

    #[test]
    fn a_workbook_that_is_there_and_cannot_be_read_tells_no_point() {
        let mut cut = workbook();
        cut.truncate(cut.len() / 2);
        let binary = zip(&[("xl/workbook.bin", b"records")]);
        // Its list names a sheet that the file does not have.
        let list = binary::tests::book(&[("Data", Some("rId1"))]);
        let alone = zip(&[("xl/workbook.bin", &list)]);
        let sealed = object(&[("EncryptedPackage", b"secret")]);
        let twice = listed(
            br#"<workbook><sheets><sheet name="Data" r:id="r" xmlns:r="r"/><sheet name="data"/></sheets></workbook>"#,
        );
        for part in [
            &b"no workbook"[..],
            &cut,
            &twice,
            &binary,
            &alone,
            &sealed,
            b"\xd0\xcf\x11\xe0",
        ] {
            let (points, warnings) = left_out(deck("package", Some(part)));
            assert_eq!(points, Some(vec![0, 1, 2, 3]));
            assert!(
                warnings.len() == 1 && warnings[0].contains("ppt/embeddings/book"),
                "{warnings:?}"
            );
        }
        // Nothing says whether this chart has one.
        let broken = zip(&[("ppt/charts/_rels/chart1.xml.rels", b"<Relationships")]);
        let (points, warnings) = left_out(ZipArchive::new(Cursor::new(broken)).unwrap());
        assert_eq!((points, warnings.len()), (Some(vec![0, 1, 2, 3]), 1));
    }

    #[test]
    fn a_chart_without_a_workbook_keeps_its_points() {
        let empty = object(&[]);
        for package in [
            deck("package", None),
            deck("oleObject", Some(&empty)),
            deck("image", Some(b"no workbook")),
            ZipArchive::new(Cursor::new(zip(&[("other", b"")]))).unwrap(),
        ] {
            assert_eq!(left_out(package), (None, Vec::new()));
        }
    }
}
