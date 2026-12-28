//! The blocks of a document read back into places and items for the HTML, XML
//! and text writers. The Markdown stays the one rendering of record: this only
//! reads what it says, so every output shows the same words in the same order. Only a table in a cell
//! of another one stands behind that one in Markdown, and in its cell in HTML and XML.
use crate::definitions::Definitions;
use crate::inline::{self, Marks, Span};
use doctwill_core::{
    Block, Document, Format, Kind, Result, Source, comments::Comments, plain::described, scripts,
};
use serde_json::Value;
use std::borrow::Cow;
use std::collections::HashMap;
use std::mem;
use std::ops::Range;

/// The page, sheet, slide or drawing layout a block belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place<'a> {
    Document,
    Page(usize),
    Sheet(&'a str),
    Slide(usize),
    Layout(&'a str),
}

impl<'a> Place<'a> {
    fn of(source: &'a Source) -> Self {
        match source {
            Source::Page { page } => Self::Page(*page),
            Source::Slide { slide } => Self::Slide(*slide),
            Source::Sheet { sheet, .. } | Source::Cell { sheet, .. } => Self::Sheet(sheet),
            Source::Cad { layout, .. } => Self::Layout(layout),
            Source::Lines { .. }
            | Source::Row { .. }
            | Source::Element { .. }
            | Source::Header { .. }
            | Source::Footer { .. }
            | Source::Document => Self::Document,
        }
    }
}

/// The drawing object a text or table was read from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Object<'a> {
    pub entity: &'a str,
    pub layer: &'a str,
    pub handle: Option<&'a str>,
    pub block: Option<&'a str>,
}

impl<'a> Object<'a> {
    fn of(source: &'a Source) -> Option<Self> {
        match source {
            Source::Cad {
                entity,
                layer,
                handle,
                block,
                ..
            } => Some(Self {
                entity,
                layer,
                handle: handle.as_deref(),
                block: block.as_deref(),
            }),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Plain,
    Caption,
    Ocr,
    Quote,
}

impl Role {
    pub fn name(self) -> Option<&'static str> {
        match self {
            Self::Plain => None,
            Self::Caption => Some("caption"),
            Self::Ocr => Some("ocr"),
            Self::Quote => Some("quote"),
        }
    }
}

#[derive(Debug)]
pub enum Item<'a> {
    Heading {
        level: u8,
        spans: Vec<Span<'a>>,
    },
    Paragraph {
        role: Role,
        spans: Vec<Span<'a>>,
        object: Option<Object<'a>>,
    },
    List {
        ordered: bool,
        entries: Vec<Entry<'a>>,
    },
    Table(Grid<'a>),
    Quote(Vec<Item<'a>>),
    Rule,
    Code {
        language: Cow<'a, str>,
        text: Cow<'a, str>,
        place: Option<usize>,
    },
    Figure {
        spans: Vec<Span<'a>>,
        size: Option<(u32, u32)>,
    },
}

impl Item<'_> {
    /// The same item with a text of its own.
    fn owned(self) -> Item<'static> {
        let spans = inline::owned;
        match self {
            Item::Heading {
                level,
                spans: words,
            } => Item::Heading {
                level,
                spans: spans(words),
            },
            Item::Paragraph {
                role, spans: words, ..
            } => Item::Paragraph {
                role,
                spans: spans(words),
                object: None,
            },
            Item::List { ordered, entries } => Item::List {
                ordered,
                entries: entries.into_iter().map(Entry::owned).collect(),
            },
            Item::Table(grid) => Item::Table(grid.owned()),
            Item::Quote(items) => Item::Quote(items.into_iter().map(Item::owned).collect()),
            Item::Rule => Item::Rule,
            Item::Code {
                language,
                text,
                place,
            } => Item::Code {
                language: language.into_owned().into(),
                text: text.into_owned().into(),
                place,
            },
            Item::Figure { spans: words, size } => Item::Figure {
                spans: spans(words),
                size,
            },
        }
    }
}

/// The number of an entry, also as the file writes it: `12` and `)`.
type Number<'a> = (u64, Cow<'a, str>, char);

#[derive(Debug)]
pub struct Entry<'a> {
    pub number: Option<Number<'a>>,
    pub spans: Vec<Span<'a>>,
    /// What stands below its words and still belongs to it: lists, paragraphs, code and tables.
    pub below: Vec<Item<'a>>,
}

impl Entry<'_> {
    fn owned(self) -> Entry<'static> {
        let number = self.number;
        Entry {
            number: number.map(|(value, digits, sign)| (value, digits.into_owned().into(), sign)),
            spans: inline::owned(self.spans),
            below: self.below.into_iter().map(Item::owned).collect(),
        }
    }
}

#[derive(Debug)]
pub struct Grid<'a> {
    pub range: Option<&'a str>,
    pub columns: usize,
    pub object: Option<Object<'a>>,
    pub rows: Vec<Row<'a>>,
}

#[derive(Debug)]
pub struct Row<'a> {
    /// The row of the sheet or of the delimited file, when the source names it.
    pub number: Option<usize>,
    /// Whether it names the columns or is a title right above such rows.
    pub header: bool,
    pub cells: Vec<Cell<'a>>,
}

#[derive(Debug)]
pub struct Cell<'a> {
    /// One-based column of the table grid.
    pub column: usize,
    pub rowspan: usize,
    pub colspan: usize,
    /// The A1 address in the sheet, where the table maps onto it column by column.
    pub address: Option<String>,
    pub formula: Option<&'a str>,
    pub spans: Vec<Span<'a>>,
    /// The tables that stand in it, each below its caption.
    pub items: Vec<Item<'a>>,
}

/// Tables stand in cells of each other down to this depth. The writers call themselves for each step.
const DEEPEST: usize = 32;

impl Grid<'_> {
    fn owned(self) -> Grid<'static> {
        let cell = |cell: Cell<'_>| Cell {
            column: cell.column,
            rowspan: cell.rowspan,
            colspan: cell.colspan,
            address: cell.address,
            formula: None,
            spans: inline::owned(cell.spans),
            items: cell.items.into_iter().map(Item::owned).collect(),
        };
        let row = |row: Row<'_>| Row {
            number: row.number,
            header: row.header,
            cells: row.cells.into_iter().map(cell).collect(),
        };
        Grid {
            range: None,
            columns: self.columns,
            object: None,
            rows: self.rows.into_iter().map(row).collect(),
        }
    }
}

/// The items of one place, in reading order.
pub struct Part<'a> {
    pub place: Place<'a>,
    pub items: Vec<Item<'a>>,
    /// From each item index on, the reading (an index in `Document.readings`)
    /// whose picture gave the items their text, or none.
    pub readings: Vec<(usize, Option<usize>)>,
}

impl Part<'_> {
    /// The reading whose picture gave item `item` its text.
    pub fn reading(&self, item: usize) -> Option<usize> {
        let runs = self.readings.partition_point(|&(start, _)| start <= item);
        runs.checked_sub(1).and_then(|run| self.readings[run].1)
    }
}

/// Which formats wrote Markdown marks into their text.
pub fn marks(format: Format) -> Marks {
    use Format::*;
    match format {
        Txt | Csv | Tsv | Json | Jsonl | Dxf | Dwg => Marks::None,
        Xlsx | Xlsm | Xls | Ods => Marks::Scripts,
        Md => Marks::Person,
        _ => Marks::Markdown,
    }
}

/// Read the document place by place and hand each place to `emit`. With `inside`, a table in a cell of
/// another one stands in that cell.
pub fn walk<'a>(
    doc: &'a Document,
    inside: bool,
    emit: impl FnMut(Part<'a>) -> Result<()>,
) -> Result<()> {
    collect(doc, inside, false, emit)
}

pub(crate) fn page<'a>(doc: &'a Document, emit: impl FnMut(Part<'a>) -> Result<()>) -> Result<()> {
    collect(doc, true, true, emit)
}

fn collect<'a>(
    doc: &'a Document,
    inside: bool,
    page: bool,
    mut emit: impl FnMut(Part<'a>) -> Result<()>,
) -> Result<()> {
    let mut walker = Walker::new(doc);
    walker.page = page;
    let mut starts: Vec<(usize, usize)> = doc
        .tables
        .iter()
        .enumerate()
        .map(|(i, t)| (t.start_block, i))
        .collect();
    starts.sort_unstable();
    let mut next_table = 0;
    let mut i = 0;
    while i < doc.blocks.len() {
        if next_table < starts.len() && starts[next_table].0 <= i {
            // A table and any table that begins inside it, each in full.
            let mut end = i;
            while let Some(&(start, number)) = starts.get(next_table) {
                let above = end.max(i)..start;
                if !above.is_empty() && !(inside && walker.captioned(above.clone(), number)) {
                    break;
                }
                walker.table(number, above, inside, &mut emit)?;
                end = end.max(doc.tables[number].end_block);
                next_table += 1;
            }
            walker.close_tables();
            i = end.max(i + 1);
            continue;
        }
        walker.block(i, &mut emit)?;
        i += 1;
    }
    walker.finish(&mut emit)
}

struct Walker<'a> {
    doc: &'a Document,
    page: bool,
    marks: Marks,
    formulas: HashMap<(&'a str, &'a str), &'a str>,
    place: Place<'a>,
    items: Vec<Item<'a>>,
    paragraph: Option<Run<'a>>,
    lists: Vec<Level<'a>>,
    /// Lines of a pipe table being read, and whether a table block wrote them.
    pipes: Vec<(usize, usize, Option<usize>)>,
    pipes_are_table: bool,
    /// The last table of the text and those in its cells, in their order.
    tables: Vec<Inner<'a>>,
    coding: Option<(usize, usize)>,
    /// The page on which a row of backticks began code that has not ended.
    fenced: Option<(usize, usize)>,
    /// The end of the last line read, to tell a continued paragraph from a new one.
    last: usize,
    /// The comments of a Markdown file, and the addresses that stand apart from their links.
    comments: Option<Comments<'a>>,
    definitions: Option<Definitions<'a>>,
    /// The reading of the blocks being read, and where each reading starts in `items`.
    reading: Option<usize>,
    runs: Vec<(usize, Option<usize>)>,
}

struct Run<'a> {
    start: usize,
    end: usize,
    object: Option<Object<'a>>,
}

struct Inner<'a> {
    /// Its place in `Document.tables`.
    number: usize,
    captions: Vec<Item<'a>>,
    grid: Grid<'a>,
    /// The place of the table around it in `Walker::tables`, and its row and cell there.
    cell: Option<[usize; 3]>,
    depth: usize,
}

struct Level<'a> {
    indent: usize,
    /// The column in which the words of its last entry begin. What begins there or further in, below
    /// these words, is part of the entry.
    inside: usize,
    ordered: bool,
    entries: Vec<Entry<'a>>,
    /// The entry still growing: its number and text range.
    open: Option<(Option<Number<'a>>, usize, usize)>,
}

impl<'a> Walker<'a> {
    fn new(doc: &'a Document) -> Self {
        let mut formulas = HashMap::new();
        if let Some(Value::Array(list)) = doc.metadata.fields.get("formulas") {
            for item in list {
                if let (Some(sheet), Some(cell), Some(formula)) = (
                    item.get("sheet").and_then(Value::as_str),
                    item.get("cell").and_then(Value::as_str),
                    item.get("formula").and_then(Value::as_str),
                ) {
                    formulas.insert((sheet, cell), formula);
                }
            }
        }
        let file = (doc.metadata.format == Format::Md).then_some(doc.content.as_str());
        Self {
            doc,
            marks: marks(doc.metadata.format),
            page: false,
            formulas,
            place: Place::Document,
            items: Vec::new(),
            paragraph: None,
            lists: Vec::new(),
            pipes: Vec::new(),
            pipes_are_table: false,
            tables: Vec::new(),
            coding: None,
            fenced: None,
            last: usize::MAX,
            comments: file.map(Comments::new),
            definitions: file.and_then(Definitions::of),
            reading: None,
            runs: Vec::new(),
        }
    }

    /// Text read from a picture, or no longer read from one, starts new items.
    fn read_from(&mut self, reading: Option<usize>) {
        if reading == self.reading {
            return;
        }
        self.close();
        self.reading = reading;
        let at = self.items.len();
        if self.runs.last().is_some_and(|&(start, _)| start == at) {
            self.runs.pop();
        }
        self.runs.push((at, reading));
    }

    /// The items read so far, with their readings; the next ones go on with the current reading.
    fn part(&mut self) -> Part<'a> {
        let readings = std::mem::take(&mut self.runs);
        if self.reading.is_some() {
            self.runs.push((0, self.reading));
        }
        Part {
            place: self.place,
            items: std::mem::take(&mut self.items),
            readings,
        }
    }

    fn spans(&self, text: &'a str) -> Vec<Span<'a>> {
        spans(text, self.marks, self.definitions.as_ref())
    }

    fn cell(&self, text: Cow<'a, str>) -> Vec<Span<'a>> {
        cell_spans(text, self.marks, self.definitions.as_ref())
    }

    /// How to read words that are no Markdown in any format.
    fn typed(&self) -> Marks {
        match self.marks {
            marks if marks.markdown() => Marks::None,
            marks => marks,
        }
    }

    /// Start a new place when the source moves to another page, sheet or layout.
    fn enter(
        &mut self,
        place: Place<'a>,
        emit: &mut impl FnMut(Part<'a>) -> Result<()>,
    ) -> Result<()> {
        if place != self.place {
            self.close();
            if !self.items.is_empty() {
                emit(self.part())?;
            }
            self.place = place;
        }
        Ok(())
    }

    fn finish(mut self, emit: &mut impl FnMut(Part<'a>) -> Result<()>) -> Result<()> {
        self.close();
        if !self.items.is_empty() {
            emit(self.part())?;
        }
        Ok(())
    }

    /// End every open paragraph, list, pipe table and code block.
    fn close(&mut self) {
        self.close_paragraph();
        self.close_lists();
        self.close_pipes();
        self.close_code();
    }

    fn close_paragraph(&mut self) {
        if let Some(run) = self.paragraph.take() {
            let content = &self.doc.content;
            // Such a line is code for a viewer, which shows the comments in it.
            let inside = self.lists.last().map_or(0, |list| list.inside);
            let code = self.marks == Marks::Person && self.column(run.start) >= inside + 4;
            let marks = match run.object {
                Some(_) => self.typed(),
                None if code => Marks::Markdown,
                None => self.marks,
            };
            if self.page
                && marks == Marks::Person
                && let Some(grid) = self.raw_table(&content[run.start..run.end])
            {
                self.push(Item::Table(grid));
                return;
            }
            let definitions = self.definitions.as_ref();
            let spans = match at_margin(content, run.start, run.end) {
                Some(text) => inline::owned(spans(&text, marks, definitions)),
                None => spans(&content[run.start..run.end], marks, definitions),
            };
            self.push(Item::Paragraph {
                role: Role::Plain,
                spans,
                object: run.object,
            });
        }
    }

    fn close_code(&mut self) {
        if let Some((mut start, end)) = self.coding.take() {
            let content = &self.doc.content;
            let text = content[start..end].trim_start_matches(' ');
            // The lines between two fences stand as far in as the first one does.
            if text.starts_with("```") || text.starts_with("~~~") {
                start = end - text.len();
            }
            match at_margin(content, start, end) {
                Some(text) => {
                    let mut items = Vec::new();
                    fenced(&text, None, "", &mut items);
                    items.into_iter().for_each(|item| self.push(item.owned()));
                }
                None => self.code(&content[start..end]),
            }
        }
    }

    /// Adds the blocks of code in a text.
    fn code(&mut self, text: &'a str) {
        let mut items = Vec::new();
        fenced(text, None, "", &mut items);
        items.into_iter().for_each(|item| self.push(item));
    }

    /// Adds an item, to the entry of a list that is still open or to the place.
    fn push(&mut self, item: Item<'a>) {
        match self.lists.last_mut().and_then(|l| l.entries.last_mut()) {
            Some(entry) => entry.below.push(item),
            None => self.items.push(item),
        }
    }

    /// Ends the lists that something in this column is no part of. What stands below the words of an
    /// entry, and not further out than they, belongs to it.
    fn within(&mut self, column: usize) {
        self.close_paragraph();
        self.close_pipes();
        self.close_code();
        while self.lists.last().is_some_and(|list| column < list.inside) {
            self.pop_list();
        }
        if let Some(level) = self.lists.last_mut() {
            close_entry(level, self.doc, self.marks, self.definitions.as_ref());
        }
    }

    /// The fence of a PDF listing can span two blocks of a page.
    /// A shorter line of backticks inside the listing cannot close it.
    fn coded(&mut self, block: &Block, text: &str) -> bool {
        let open = self.fenced.take();
        let Source::Page { page } = block.source else {
            return false;
        };
        let open = open.filter(|&(at, _)| at == page).map(|(_, width)| width);
        let row = |line: Option<&str>| {
            let mark = line?;
            (mark.len() >= 3 && mark.bytes().all(|b| b == b'`')).then_some(mark.len())
        };
        let ours = block.kind == Kind::Text
            && matches!(self.marks, Marks::Markdown | Marks::Pdf | Marks::Formulas);
        let Some(width) = open
            .or_else(|| row(text.split('\n').next()))
            .filter(|_| ours)
        else {
            return false;
        };
        let ends = row(text.rsplit('\n').next()).is_some_and(|size| size >= width)
            && (open.is_some() || text.len() > width);
        self.fenced = (!ends).then_some((page, width));
        true
    }

    fn block(&mut self, index: usize, emit: &mut impl FnMut(Part<'a>) -> Result<()>) -> Result<()> {
        let doc = self.doc;
        let block = &doc.blocks[index];
        let Some(text) = doc.block_text(block) else {
            return Ok(());
        };
        self.enter(Place::of(&block.source), emit)?;
        self.read_from(block.reading);
        let marks = match marks(doc.metadata.format) {
            Marks::Markdown
                if doc.metadata.format == Format::Pdf
                    && block.reading.is_none()
                    && text.contains("<u>") =>
            {
                Marks::Pdf
            }
            Marks::Markdown
                if block.reading.is_none() && doc.metadata.fields.contains_key("math") =>
            {
                Marks::Formulas
            }
            marks => marks,
        };
        let marks = match doc.unescaped.contains_key(&index) {
            true => marks.escaped(),
            false => marks,
        };
        if marks != self.marks {
            self.close();
            self.marks = marks;
        }
        let kind = match self.coded(block, text) {
            true => Kind::Code,
            false => block.kind,
        };
        if kind != Kind::Code {
            self.close_code();
        }
        match kind {
            Kind::Heading => {
                self.within(self.column(block.start));
                let title = heading_text(text);
                let level = block
                    .level
                    .unwrap_or_else(|| (text.len() - text.trim_start_matches('#').len()) as u8)
                    .clamp(1, 6);
                self.push(Item::Heading {
                    level,
                    spans: self.spans(title),
                });
            }
            Kind::Text if Object::of(&block.source).is_some() => {
                self.close();
                self.items.push(Item::Paragraph {
                    role: Role::Plain,
                    spans: inline::spans(text.trim(), self.typed()),
                    object: Object::of(&block.source),
                });
            }
            Kind::Text => {
                let object = None;
                let mut at = block.start;
                for line in text.split('\n') {
                    let end = at + line.len();
                    if self
                        .definitions
                        .as_ref()
                        .is_some_and(|known| known.hold(at))
                    {
                        self.close_paragraph();
                        at = end + 1;
                        continue;
                    }
                    let trimmed = line.strip_suffix('\r').map_or(end, |l| at + l.len());
                    let shown = match &mut self.comments {
                        Some(comments) => comments.shown(at..trimmed),
                        None => at..trimmed,
                    };
                    if shown.start > at {
                        self.close_paragraph();
                    }
                    if shown.start == at || !doc.content[shown.clone()].trim().is_empty() {
                        self.line(shown.start, shown.end, object);
                    }
                    at = end + 1;
                }
            }
            Kind::Table | Kind::TableHeader | Kind::TableRow => {
                // Rows outside any recorded table: a PDF grid or rows on their own.
                if !self.pipes_are_table || block.kind != Kind::TableRow {
                    self.within(self.column(block.start));
                }
                self.pipes_are_table = true;
                let number = row_number(&block.source);
                let mut at = block.start;
                for line in text.split('\n') {
                    if line.contains('|') {
                        self.pipes.push((at, at + line.len(), number));
                    }
                    at += line.len() + 1;
                }
                if block.kind == Kind::Table {
                    self.close_pipes();
                }
            }
            Kind::Code => {
                if self.coding.is_none() {
                    self.within(self.column(block.start));
                }
                // Words above a listing in the same block.
                if block.kind == Kind::Code
                    && let Some(text) = doc.unescaped.get(&index)
                {
                    self.close_code();
                    self.code(text);
                    self.last = block.end;
                    return Ok(());
                }
                self.coding = Some(match self.coding {
                    Some((start, _)) => (start, block.end),
                    None => (block.start, block.end),
                });
            }
            Kind::Record => {
                self.close();
                let place = match block.source {
                    Source::Lines { first, .. } => Some(first),
                    Source::Element { element } => Some(element),
                    _ => None,
                };
                let text = doc.unescaped.get(&index).map_or(text, String::as_str);
                fenced(text, place, "json", &mut self.items);
            }
            Kind::Image => {
                self.within(self.column(block.start));
                self.push(match described(text) {
                    // The sign of a picture holds the words themselves, without marks.
                    Some(words) => Item::Figure {
                        spans: inline::spans(words, Marks::None),
                        size: None,
                    },
                    None => Item::Figure {
                        spans: self.spans(text),
                        size: picture_size(text),
                    },
                });
            }
            Kind::Ocr | Kind::Caption => {
                self.close();
                let role = if block.kind == Kind::Ocr {
                    Role::Ocr
                } else {
                    Role::Caption
                };
                let marks = if block.kind == Kind::Ocr {
                    self.typed()
                } else {
                    self.marks
                };
                self.items.push(Item::Paragraph {
                    role,
                    spans: inline::spans(text.trim(), marks),
                    object: None,
                });
            }
        }
        if block.kind != Kind::Text {
            self.last = block.end;
        }
        Ok(())
    }

    /// The column in which the text at `start` begins, counted from the start of its line. A tab reaches to
    /// the next fourth column.
    fn column(&self, start: usize) -> usize {
        let content = &self.doc.content;
        let blank = |c: char| matches!(c, ' ' | '\t');
        let before = content[..start].trim_end_matches(blank).len();
        let text = &content[start..];
        let words = start + text.len() - text.trim_start_matches(blank).len();
        match before == 0 || content.as_bytes()[before - 1] == b'\n' {
            true => columns(&content[before..words], 0),
            false => 0,
        }
    }

    /// Rebuild a simple Markdown HTML table as native rows. Attribute
    /// strings and other tags never go to the output writer. The two
    /// numeric spans are bounded and the contents use normal inline
    /// parsing, including the usual URL checks.
    fn raw_table(&self, text: &'a str) -> Option<Grid<'a>> {
        let (_, body) = table_tag(text.trim(), "table")?;
        let mut rest = body.trim_start();
        let mut rows = Vec::new();
        let mut columns = 0;
        loop {
            if let Some((_, after)) = table_tag(rest, "/table") {
                if !after.trim().is_empty() {
                    return None;
                }
                break;
            }
            let sections = ["thead", "/thead", "tbody", "/tbody", "tfoot", "/tfoot"];
            if let Some((_, after)) = sections.iter().find_map(|tag| table_tag(rest, tag)) {
                rest = after.trim_start();
                continue;
            }
            rest = table_tag(rest, "tr")?.1.trim_start();
            let mut cells = Vec::new();
            let mut header = true;
            let mut column = 1;
            while table_tag(rest, "/tr").is_none() {
                let (attrs, content, end) = if let Some((attrs, body)) = table_tag(rest, "th") {
                    (attrs, body, "/th")
                } else {
                    header = false;
                    let (attrs, body) = table_tag(rest, "td")?;
                    (attrs, body, "/td")
                };
                let (body, tail) = table_body(content, end)?;
                let rowspan = cell_extent(attrs, "rowspan");
                let colspan = cell_extent(attrs, "colspan");
                cells.push(Cell {
                    column,
                    rowspan,
                    colspan,
                    address: None,
                    formula: None,
                    spans: self.spans(body.trim()),
                    items: Vec::new(),
                });
                column = column.checked_add(colspan)?;
                rest = tail.trim_start();
            }
            if cells.is_empty() {
                return None;
            }
            rest = table_tag(rest, "/tr")?.1.trim_start();
            columns = columns.max(column - 1);
            rows.push(Row {
                number: None,
                header,
                cells,
            });
        }
        (!rows.is_empty()).then_some(Grid {
            range: None,
            columns,
            object: None,
            rows,
        })
    }

    /// Consecutive quoted lines form one block. Within it a blank line
    /// parts paragraphs, and adjacent list markers share a list.
    fn quote(&mut self, text: &'a str, joined: bool, broken: bool) {
        let mut item = if let Some((number, offset)) = list_marker(text, true) {
            let entry = Entry {
                number,
                spans: self.spans(&text[offset..]),
                below: Vec::new(),
            };
            Item::List {
                ordered: entry.number.is_some(),
                entries: vec![entry],
            }
        } else if rule(text) {
            Item::Rule
        } else {
            Item::Paragraph {
                role: Role::Plain,
                spans: self.spans(text),
                object: None,
            }
        };
        let previous = match self
            .lists
            .last_mut()
            .and_then(|list| list.entries.last_mut())
        {
            Some(entry) => entry.below.last_mut(),
            None => self.items.last_mut(),
        };
        if joined && let Some(Item::Quote(items)) = previous {
            match (items.last_mut(), &mut item) {
                (
                    Some(Item::List { ordered, entries }),
                    Item::List {
                        ordered: next,
                        entries: more,
                    },
                ) if ordered == next => entries.append(more),
                (Some(Item::Paragraph { spans, .. }), Item::Paragraph { spans: more, .. })
                    if !spans.is_empty() && !more.is_empty() =>
                {
                    spans.push(if broken {
                        Span::Break
                    } else {
                        Span::Text(" ".into())
                    });
                    spans.append(more);
                }
                _ => items.push(item),
            }
        } else {
            self.push(Item::Quote(vec![item]));
        }
    }

    /// One line of a text block: a list entry, a quote, a row of a pipe table,
    /// or part of a paragraph. `start..end` is the line without its line break.
    fn line(&mut self, start: usize, end: usize, object: Option<Object<'a>>) {
        let doc = self.doc;
        let content = &doc.content;
        let gap = content.get(self.last..start).unwrap_or_default();
        let joined = gap.trim_start_matches(' ') == "\n";
        // Two blanks before the end of a line: only the line ends there. They can stand between two
        // blocks, because each line of an HTML file is one.
        let broken = joined && (gap.len() > 2 || content[..self.last].ends_with("  "));
        self.last = end;
        let text = &content[start..end];
        let trimmed = text.trim_start();
        let indent = text.len() - trimmed.len();
        if trimmed.trim_end().is_empty() {
            self.close_paragraph();
            self.close_pipes();
            return;
        }
        let markdown = self.marks.markdown();
        if object.is_none()
            && trimmed.starts_with('|')
            && trimmed.trim_end().ends_with('|')
            && trimmed.trim_end().len() > 1
        {
            if !joined || self.pipes_are_table || self.pipes.is_empty() {
                self.within(self.column(start));
            }
            self.pipes.push((start, end, None));
            return;
        }
        self.close_pipes();
        // A number that is held back goes on with a list, or it begins a paragraph.
        let below = self.paragraph.is_none() && !self.lists.is_empty();
        let begins = !joined || (!broken && below);
        if object.is_none()
            && let Some((number, offset)) = list_marker(trimmed, markdown)
                .or_else(|| self.held_number(trimmed).filter(|_| begins))
        {
            self.close_paragraph();
            let column = self.column(start);
            let (mut number, mut from) = (number, indent + offset);
            let mut at = column;
            let mut inside = columns(&text[indent..from], column);
            // An item can begin with the first item of another list: `- - one`.
            while markdown
                && self.lists.len() < 16
                && let Some((next, offset)) = list_marker(&text[from..], markdown)
            {
                self.entry(at, inside, number, start + from, start + from);
                at = inside;
                inside = columns(&text[from..from + offset], inside);
                (number, from) = (next, from + offset);
            }
            self.entry(at, inside, number, start + from, end);
            return;
        }
        if markdown && object.is_none() {
            if let Some(rest) = trimmed.strip_prefix('>') {
                self.within(self.column(start));
                let body = rest.trim();
                if self.page {
                    self.quote(body, joined, broken);
                    return;
                }
                self.push(Item::Paragraph {
                    role: Role::Quote,
                    spans: self.spans(body),
                    object: None,
                });
                return;
            }
            if rule(trimmed) {
                self.within(self.column(start));
                if self.page {
                    self.push(Item::Rule);
                }
                return;
            }
            // Four columns further in than the words of its item it is code.
            let column = self.column(start);
            let inside = self.lists.last().map_or(0, |list| list.inside);
            if column < inside + 4
                && let Some((level, title)) = titled(trimmed)
            {
                self.within(column);
                self.push(Item::Heading {
                    level,
                    spans: self.spans(title),
                });
                return;
            }
        }
        // An indented line right below a list entry continues it, and so does one behind a line break. In a
        // Markdown file every such line does.
        if joined
            && (indent > 0 || broken || self.marks == Marks::Person)
            && object.is_none()
            && let Some(level) = self.lists.last_mut()
            && let Some(open) = &mut level.open
        {
            open.2 = end;
            return;
        }
        match &mut self.paragraph {
            Some(run) if joined && run.object.is_none() && object.is_none() => run.end = end,
            _ => {
                self.within(self.column(start));
                self.paragraph = Some(Run {
                    start: start + indent,
                    end,
                    object,
                });
            }
        }
    }

    /// The number of an item behind which our Markdown has a backslash, `5\\. five`, because a viewer
    /// would count it otherwise. A year, a date and a number behind a line break inside a paragraph have
    /// one too, and are no items.
    fn held_number(&self, line: &'a str) -> Option<(Option<Number<'a>>, usize)> {
        // In every other text the backslash is one of the file.
        let ours = matches!(
            self.marks,
            Marks::Markdown | Marks::Pdf | Marks::Formulas | Marks::Escapes | Marks::EscapedScripts
        );
        ours.then_some(())?;
        let count = |text: &str| text.bytes().take_while(u8::is_ascii_digit).count();
        let digits = count(line);
        let rest = line[digits..].strip_prefix('\\')?;
        let text = rest.strip_prefix(['.', ')'])?;
        let body = text.trim_start();
        let begins = body.trim_start_matches(|c: char| c.is_ascii_digit());
        let date = begins.len() < body.len() && begins.starts_with(['.', ')']);
        let item = (1..=3).contains(&digits) && body.len() < text.len() && !body.is_empty();
        (item && !date).then_some(())?;
        let sign = rest.chars().next()?;
        let number = (line[..digits].parse().ok()?, line[..digits].into(), sign);
        Some((Some(number), line.len() - body.len()))
    }

    /// Begins an entry with the text `start..end`. Its marker stands in the column `indent`, its words begin
    /// in the column `inside`.
    fn entry(
        &mut self,
        indent: usize,
        inside: usize,
        number: Option<Number<'a>>,
        start: usize,
        end: usize,
    ) {
        let ordered = number.is_some();
        while self.lists.len() > 1 && self.lists.last().is_some_and(|l| indent < l.indent) {
            self.pop_list();
        }
        // The other kind of list at this depth ends the one before.
        while (self.lists.last()).is_some_and(|l| indent < l.indent + 2 && l.ordered != ordered) {
            self.pop_list();
        }
        let open = Some((number, start, end));
        let (doc, marks, definitions) = (self.doc, self.marks, self.definitions.as_ref());
        if let Some(level) = self.lists.last_mut() {
            close_entry(level, doc, marks, definitions);
            if indent < level.indent + 2 {
                level.open = open;
                level.inside = inside;
                return;
            }
        }
        self.lists.push(Level {
            indent,
            inside,
            ordered,
            entries: Vec::new(),
            open,
        });
    }

    fn pop_list(&mut self) {
        let Some(mut level) = self.lists.pop() else {
            return;
        };
        close_entry(&mut level, self.doc, self.marks, self.definitions.as_ref());
        self.push(Item::List {
            ordered: level.ordered,
            entries: level.entries,
        });
    }

    fn close_lists(&mut self) {
        while !self.lists.is_empty() {
            self.pop_list();
        }
    }

    fn close_pipes(&mut self) {
        if self.pipes.is_empty() {
            self.pipes_are_table = false;
            return;
        }
        let lines = std::mem::take(&mut self.pipes);
        let table = std::mem::replace(&mut self.pipes_are_table, false);
        let doc = self.doc;
        let content = &doc.content;
        let separator = lines
            .get(1)
            .is_some_and(|&(s, e, _)| is_separator(&content[s..e]));
        if !table && !separator {
            // Lines that merely begin and end with a bar are text.
            for (start, end, _) in lines {
                self.push(Item::Paragraph {
                    role: Role::Plain,
                    spans: self.spans(&content[start..end]),
                    object: None,
                });
            }
            return;
        }
        let mut rows = Vec::new();
        let mut columns = 0;
        for (i, &(start, end, number)) in lines.iter().enumerate() {
            let line = &content[start..end];
            if i == 1 && separator {
                continue;
            }
            let fields = pipe_fields(line);
            columns = columns.max(fields.len());
            let cells = fields
                .into_iter()
                .enumerate()
                .map(|(c, raw)| Cell {
                    column: c + 1,
                    rowspan: 1,
                    colspan: 1,
                    address: None,
                    formula: None,
                    spans: self.cell(pipe_text(raw, self.marks)),
                    items: Vec::new(),
                })
                .collect();
            rows.push(Row {
                number,
                header: i == 0 && separator,
                cells,
            });
        }
        self.push(Item::Table(Grid {
            range: None,
            columns,
            object: None,
            rows,
        }));
    }

    /// Where a table stands, and the picture that it was read from.
    fn stands(&self, number: usize) -> (Place<'a>, Option<usize>) {
        let doc = self.doc;
        let table = &doc.tables[number];
        let blocks = table.start_block..table.end_block;
        let first = doc.blocks.get(blocks.start).filter(|_| !blocks.is_empty());
        let place = match &table.source {
            Source::Document
            | Source::Element { .. }
            | Source::Lines { .. }
            | Source::Row { .. } => first.map_or(Place::Document, |b| Place::of(&b.source)),
            source => Place::of(source),
        };
        (place, first.and_then(|b| b.reading))
    }

    /// The cell around a table that follows the one of this cell or the last one in its cells: the place
    /// of its table in `tables`, its row and itself, and how deep the table in it stands.
    fn around(&self, number: usize) -> Option<([usize; 3], usize)> {
        let cell = self.doc.tables[number].parent_cell.as_ref()?;
        let before = self.tables.last()?.number < number;
        let at = (self.tables).binary_search_by_key(&cell.table_index, |table| table.number);
        let at = at.ok().filter(|_| before)?;
        let around = &self.tables[at];
        let row = cell.row.checked_sub(1)?;
        let cells = &around.grid.rows.get(row)?.cells;
        let place = cells.binary_search_by_key(&cell.column, |cell| cell.column);
        let (place, depth) = (place.ok()?, around.depth + 1);
        let here = self.stands(number) == (self.place, self.reading);
        (here && depth <= DEEPEST).then_some(([at, row, place], depth))
    }

    /// Whether these blocks behind a table are the caption of the next one, which stands in a cell.
    fn captioned(&self, blocks: Range<usize>, number: usize) -> bool {
        let here = |block: &Block| {
            block.kind == Kind::Caption
                && (Place::of(&block.source), block.reading) == (self.place, self.reading)
        };
        self.doc.blocks[blocks].iter().all(here) && self.around(number).is_some()
    }

    /// Puts the tables in cells into their cells, and the one around them into the text.
    fn close_tables(&mut self) {
        let inner = self.tables.len() > 1;
        // A table stands behind the one around it, so nothing is missing in the last one.
        while let Some(mut table) = self.tables.pop() {
            if inner {
                let cells = table.grid.rows.iter_mut().flat_map(|row| &mut row.cells);
                cells.for_each(|cell| cell.items.reverse());
            }
            let grid = Item::Table(table.grid);
            match table.cell {
                Some([at, row, cell]) => {
                    let cell = &mut self.tables[at].grid.rows[row].cells[cell];
                    cell.items.push(grid);
                    cell.items.extend(table.captions.into_iter().rev());
                }
                None => self.push(grid),
            }
        }
    }

    /// A table recorded in `Document.tables`, read from its row blocks. The blocks `above` are the caption
    /// of one that stands in a cell.
    fn table(
        &mut self,
        number: usize,
        above: Range<usize>,
        inside: bool,
        emit: &mut impl FnMut(Part<'a>) -> Result<()>,
    ) -> Result<()> {
        let doc = self.doc;
        let table = &doc.tables[number];
        let end = table.end_block.min(doc.blocks.len());
        let start = table.start_block.min(end);
        let blocks = &doc.blocks[start..end];
        let around = inside.then(|| self.around(number)).flatten();
        let mut captions = Vec::new();
        if around.is_some() {
            // The entry of a list with these tables stays open.
            let (at, lists) = (self.items.len(), mem::take(&mut self.lists));
            above.into_iter().try_for_each(|b| self.block(b, emit))?;
            captions = self.items.split_off(at);
            self.lists = lists;
        } else {
            let (place, reading) = self.stands(number);
            self.close_tables();
            self.enter(place, emit)?;
            self.read_from(reading);
            self.within(blocks.first().map_or(0, |b| self.column(b.start)));
            if !inside
                && let Some(cell) = &table.parent_cell
                && let Some(first) = blocks.first()
            {
                let label = format!(
                    "Table {}, row {}, column {}",
                    cell.table_index + 1,
                    cell.row,
                    cell.column
                );
                if doc.content[..first.start].ends_with(&format!("<!-- {label} -->\n\n")) {
                    self.push(Item::Paragraph {
                        role: Role::Plain,
                        spans: vec![Span::Text(label.into())],
                        object: None,
                    });
                }
            }
        }
        let sheet = match &table.source {
            Source::Sheet { sheet, .. } | Source::Cell { sheet, .. } => Some(sheet.as_str()),
            _ => None,
        };
        // Addresses only where the grid maps onto the sheet column for column.
        let origin = table
            .range
            .as_deref()
            .and_then(range)
            .filter(|r| r.2 + 1 - r.0 == table.columns);
        let merges: HashMap<(usize, usize), (usize, usize)> = table
            .merges
            .iter()
            .map(|m| ((m.row, m.column), (m.rowspan, m.colspan)))
            .collect();
        // Markdown makes the first row of each table its header, also a title or a row of values. The
        // names that a table repeats from the page before stand in a row that `rows` does not count.
        let repeats = table.header_rows.is_empty() && blocks.len() > table.rows;
        // The lines above the names of a worksheet's table end with their last text.
        let titles = match (&table.source, table.header_rows.first()) {
            (Source::Sheet { .. }, Some(names)) => names.saturating_sub(1),
            _ => 0,
        };
        let mut covered = vec![0usize; table.columns + 2];
        let mut rows = Vec::new();
        let mut r = 0;
        for block in blocks {
            if !matches!(block.kind, Kind::TableHeader | Kind::TableRow | Kind::Table) {
                continue;
            }
            let Some(text) = doc.block_text(block) else {
                continue;
            };
            let number = row_number(&block.source);
            for written in row_texts(text) {
                r += 1;
                let mut cells = Vec::new();
                let mut column = 0;
                match written {
                    Written::Html(fields) => {
                        for (rowspan, colspan, body) in fields {
                            column += 1;
                            while column <= table.columns && covered[column] >= r {
                                column += 1;
                            }
                            // The native cell writer emits real anchors.
                            // Markdown in a label or in a different cell
                            // is literal. Model readings stay on their own path.
                            let spans = if block.reading.is_none()
                                && (self.marks.markdown() || self.marks == Marks::Scripts)
                            {
                                anchored(body)
                            } else {
                                self.cell(html_text(body, self.marks))
                            };
                            cells.push((column, rowspan, colspan, spans));
                            column += colspan.max(1) - 1;
                        }
                    }
                    Written::Pipes(mut fields) => {
                        // The Markdown header of a CSV file can have padding to
                        // protect wider rows. XML and HTML use actual cells.
                        if r == 1
                            && matches!(table.source, Source::Document)
                            && let Some(n) = doc
                                .metadata
                                .fields
                                .get("first_row_fields")
                                .and_then(Value::as_u64)
                        {
                            fields.truncate(n as usize);
                        } else if r <= titles && fields.len() < table.columns {
                            fields.resize(table.columns, "");
                        }
                        // The Markdown grid style has a sign behind the words of a merged cell and in
                        // each other place of it. Everywhere else these signs are words of the file.
                        let mut reached = 0;
                        for (column, field) in (1..).zip(fields) {
                            let mut field = field.trim();
                            let merge = merges.get(&(r, column)).copied();
                            let above = covered.get(column).is_some_and(|last| *last >= r);
                            if merge.is_some() {
                                field = field.strip_suffix('⊕').map_or(field, str::trim_end);
                            } else if (column <= reached || above) && matches!(field, "↓" | "→")
                            {
                                continue;
                            }
                            let (rowspan, colspan) = merge.unwrap_or((1, 1));
                            reached = reached.max(column + colspan.max(1) - 1);
                            let spans = match self.marks {
                                // The link on a cell of a worksheet. Its writer puts a backslash before
                                // each sign of the cell itself that would be Markdown.
                                Marks::Scripts if field.contains("](") => {
                                    let text = pipe_text(field, Marks::Markdown);
                                    cell_spans(text, Marks::Markdown, None)
                                }
                                marks => self.cell(pipe_text(field, marks)),
                            };
                            cells.push((column, rowspan, colspan, spans));
                        }
                    }
                }
                let mut out = Vec::with_capacity(cells.len());
                for (column, rowspan, colspan, spans) in cells {
                    let rowspan = rowspan.max(1);
                    let colspan = colspan.max(1);
                    let last = (column + colspan).min(table.columns + 1);
                    for end in covered.iter_mut().take(last).skip(column) {
                        *end = (*end).max(r + rowspan - 1);
                    }
                    let address = origin.map(|(left, top, _, _)| {
                        let row = match number {
                            Some(n) if sheet.is_some() => n,
                            _ => top + r - 1,
                        };
                        format!("{}{row}", letters(left + column - 1))
                    });
                    let formula = match (sheet, &address) {
                        (Some(sheet), Some(address)) => {
                            self.formulas.get(&(sheet, address.as_str())).copied()
                        }
                        _ => None,
                    };
                    out.push(Cell {
                        column,
                        rowspan,
                        colspan,
                        address,
                        formula,
                        spans,
                        items: Vec::new(),
                    });
                }
                rows.push(Row {
                    number,
                    header: repeats && r == 1 || table.heads(r),
                    cells: out,
                });
            }
        }
        let grid = Grid {
            range: table.range.as_deref(),
            columns: table.columns,
            object: Object::of(&table.source),
            rows,
        };
        let (cell, depth) = around.unzip();
        self.tables.push(Inner {
            number,
            captions,
            grid,
            cell,
            depth: depth.unwrap_or(0),
        });
        self.last = blocks.last().map_or(self.last, |b| b.end);
        Ok(())
    }
}

fn spans<'a>(text: &'a str, marks: Marks, definitions: Option<&Definitions<'a>>) -> Vec<Span<'a>> {
    match marks {
        Marks::Person => inline::person(text, definitions),
        marks => inline::spans(text, marks),
    }
}

fn close_entry<'a>(
    level: &mut Level<'a>,
    doc: &'a Document,
    marks: Marks,
    definitions: Option<&Definitions<'a>>,
) {
    if let Some((number, start, end)) = level.open.take() {
        let spans = match at_margin(&doc.content, start, end) {
            Some(text) => inline::owned(entry_spans(&text, marks, definitions)),
            None => entry_spans(&doc.content[start..end], marks, definitions),
        };
        level.entries.push(Entry {
            number,
            spans,
            below: Vec::new(),
        });
    }
}

/// The text at `start..end` without the blanks that only put its further lines below the first one, which
/// begins further in. None if there are none.
fn at_margin(content: &str, start: usize, end: usize) -> Option<String> {
    let text = &content[start..end];
    text.contains("\n ").then_some(())?;
    let margin = start - content[..start].rfind('\n').map_or(0, |at| at + 1);
    (margin > 0).then_some(())?;
    let lines = text.split('\n').map(|line| {
        let blanks = line.bytes().take(margin).take_while(|b| *b == b' ');
        &line[blanks.count()..]
    });
    Some(lines.collect::<Vec<_>>().join("\n"))
}

/// The words of an item, which can begin with a heading.
fn entry_spans<'a>(
    text: &'a str,
    marks: Marks,
    definitions: Option<&Definitions<'a>>,
) -> Vec<Span<'a>> {
    let line = text.split('\n').next().unwrap_or(text);
    let Some((_, title)) = titled(line).filter(|_| marks.markdown()) else {
        return spans(text, marks, definitions);
    };
    let mut words = vec![Span::Strong(spans(title, marks, definitions))];
    let rest = text[line.len()..].trim_start();
    if !rest.is_empty() {
        words.push(Span::Break);
        words.extend(spans(rest, marks, definitions));
    }
    words
}

/// The level and the title of a line that is a heading.
fn titled(line: &str) -> Option<(u8, &str)> {
    let depth = line.bytes().take_while(|b| *b == b'#').count();
    let words = &line[depth..];
    let title = (1..=6).contains(&depth) && words.starts_with([' ', '\t']);
    (title && !words.trim().is_empty()).then(|| (depth as u8, heading_text(line)))
}

fn row_number(source: &Source) -> Option<usize> {
    match source {
        Source::Sheet { row, .. } => *row,
        Source::Row { row } | Source::Cell { row, .. } => Some(*row),
        _ => None,
    }
}

/// The title of a heading block without its `#` marks.
fn heading_text(text: &str) -> &str {
    let text = text.trim();
    let rest = text.trim_start_matches('#');
    if rest.len() == text.len() || !(rest.is_empty() || rest.starts_with([' ', '\t'])) {
        return text;
    }
    let rest = rest.trim();
    // An optional closing sequence of `#` after a space.
    match rest.trim_end_matches('#') {
        body if body.len() < rest.len() && (body.is_empty() || body.ends_with([' ', '\t'])) => {
            body.trim_end()
        }
        _ => rest,
    }
}

/// A list marker at the start of a line: its number, if it has one, and where the text starts.
fn list_marker(line: &str, markdown: bool) -> Option<(Option<Number<'_>>, usize)> {
    let bytes = line.as_bytes();
    let gap = |at: usize| -> Option<usize> {
        if !matches!(bytes.get(at), Some(b' ' | b'\t')) {
            return None;
        }
        let rest = &line[at..];
        let body = rest.trim_start();
        (!body.trim_end().is_empty()).then_some(at + rest.len() - body.len())
    };
    if matches!(bytes.first(), Some(b'-' | b'*' | b'+')) {
        if markdown && rule(line) {
            return None;
        }
        return gap(1).map(|at| (None, at));
    }
    let digits = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
    if (1..=9).contains(&digits) && matches!(bytes.get(digits), Some(b'.' | b')')) {
        let at = gap(digits + 1)?;
        let sign = char::from(bytes[digits]);
        let number = (line[..digits].parse().ok()?, line[..digits].into(), sign);
        return Some((Some(number), at));
    }
    None
}

/// The column behind a text that begins in the column `from`.
fn columns(text: &str, from: usize) -> usize {
    let next = |at: usize, c: char| match c {
        '\t' => at / 4 * 4 + 4,
        _ => at + 1,
    };
    text.chars().fold(from, next)
}

/// A thematic break: three or more of one of `-`, `*` or `_`, with spaces between.
fn rule(line: &str) -> bool {
    let line = line.trim();
    let Some(mark) = line.chars().next().filter(|c| matches!(c, '-' | '*' | '_')) else {
        return false;
    };
    line.chars().filter(|&c| c == mark).count() >= 3
        && line.chars().all(|c| c == mark || c == ' ' || c == '\t')
}

fn is_separator(line: &str) -> bool {
    let fields = pipe_fields(line);
    !fields.is_empty()
        && fields.iter().all(|f| {
            let f = f.trim();
            let body = f.trim_start_matches(':').trim_end_matches(':');
            !body.is_empty() && body.bytes().all(|b| b == b'-')
        })
}

/// The fields of a pipe row, still escaped. A bar after a backslash is text.
pub(crate) fn pipe_fields(line: &str) -> Vec<&str> {
    let line = line.trim();
    let line = line.strip_prefix('|').unwrap_or(line);
    let bytes = line.as_bytes();
    let mut fields = Vec::new();
    let mut from = 0;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'|' => {
                fields.push(&line[from..i]);
                i += 1;
                from = i;
            }
            _ => i += 1,
        }
    }
    let tail = &line[from.min(line.len())..];
    if !tail.trim().is_empty() {
        fields.push(tail);
    }
    fields.iter_mut().for_each(|f| *f = f.trim());
    fields
}

/// Undo what the pipe-row writer escaped: `\|` and `<br>`. The inline reader takes every other
/// backslash, unless the text has no `marks` for it to read.
fn pipe_unescape(field: &str, marks: Marks) -> Cow<'_, str> {
    if !field.contains(['\\', '<']) {
        return Cow::Borrowed(field);
    }
    let mut out = String::with_capacity(field.len());
    let mut rest = field;
    while let Some(at) = rest.find(['\\', '<']) {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        let sign = tail.as_bytes().get(1).filter(|b| b.is_ascii_punctuation());
        let (text, len) = match sign {
            _ if tail.starts_with("<br>") => ("\n", 4),
            Some(sign) if tail.starts_with('\\') => match marks {
                marks if marks.markdown() && *sign != b'|' => (&tail[..2], 2),
                _ => (&tail[1..2], 2),
            },
            _ => (&tail[..1], 1),
        };
        out.push_str(text);
        rest = &tail[len..];
    }
    out.push_str(rest);
    Cow::Owned(out)
}

/// The text of a cell between two bars without what its writer escaped. The tags of raised and lowered
/// text in a workbook become marks first: then a tag that the cell itself holds is no other sign than
/// any. Its writer puts a backslash before that one.
fn pipe_text(field: &str, marks: Marks) -> Cow<'_, str> {
    let tagged = matches!(marks, Marks::Scripts | Marks::EscapedScripts);
    match tagged.then(|| scripts::untagged_markdown(field)) {
        Some(Cow::Owned(text)) => pipe_unescape(&text, marks).into_owned().into(),
        _ => pipe_unescape(field, marks),
    }
}

/// The same of a cell in HTML, where a tag of the cell is written with `&lt;`.
fn html_text(body: &str, marks: Marks) -> Cow<'_, str> {
    let tagged = matches!(marks, Marks::Scripts | Marks::EscapedScripts);
    match tagged.then(|| scripts::untagged(body)) {
        Some(Cow::Owned(text)) => html_unescape(&text).into_owned().into(),
        _ => html_unescape(body),
    }
}

/// No Markdown delimiters are active in an HTML cell. The only links
/// are the anchors the cell writer supplied.
fn anchored(mut body: &str) -> Vec<Span<'_>> {
    fn plain(text: &str) -> Vec<Span<'_>> {
        cell_spans(html_text(text, Marks::Scripts), Marks::Scripts, None)
    }
    let mut spans = Vec::new();
    while let Some((before, href, label, after)) = doctwill_core::plain::html_link(body) {
        spans.extend(plain(before));
        spans.push(Span::Link {
            href: href.into(),
            title: "".into(),
            text: plain(label),
        });
        body = after;
    }
    spans.extend(plain(body));
    spans
}

/// The spans of a cell without what its writer escaped, borrowing its text where nothing was.
fn cell_spans<'a>(
    text: Cow<'a, str>,
    marks: Marks,
    definitions: Option<&Definitions<'a>>,
) -> Vec<Span<'a>> {
    fn cell<'t>(
        text: &'t str,
        marks: Marks,
        definitions: Option<&Definitions<'t>>,
    ) -> Vec<Span<'t>> {
        match marks {
            // No cell has a formula, so a dollar sign in it is one of the file.
            Marks::Pdf | Marks::Formulas => spans(text, Marks::Markdown, definitions),
            Marks::Markdown | Marks::Person => spans(text, marks, definitions),
            Marks::Scripts | Marks::EscapedScripts => inline::scripted(text),
            Marks::None | Marks::Escapes => inline::spans(text, Marks::None),
        }
    }
    match text {
        Cow::Borrowed(text) => cell(text, marks, definitions),
        Cow::Owned(text) => inline::owned(cell(&text, marks, definitions)),
    }
}

/// What the span-bearing writer escaped in a cell: `&amp;`, `&lt;` and `<br> `, and `&gt;` in documents
/// of releases before 0.3.3.
pub(crate) fn html_unescape(body: &str) -> Cow<'_, str> {
    let mut out = String::with_capacity(body.len());
    let mut rest = body;
    while let Some(at) = rest.find(['&', '<']) {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        let (text, len) = if tail.starts_with("&amp;") {
            ("&", 5)
        } else if tail.starts_with("&lt;") {
            ("<", 4)
        } else if tail.starts_with("&gt;") {
            (">", 4)
        } else if tail.starts_with("&quot;") {
            ("\"", 6)
        } else if tail.starts_with("<br> ") {
            ("\n", 5)
        } else if tail.starts_with("<br>") {
            ("\n", 4)
        } else {
            (&tail[..1], 1)
        };
        out.push_str(text);
        rest = &tail[len..];
    }
    out.push_str(rest);
    out.into()
}

enum Written<'t> {
    /// Cells of an HTML row: row span, column span and escaped text.
    Html(Vec<(usize, usize, &'t str)>),
    Pipes(Vec<&'t str>),
}

/// The rows a table block writes: one HTML row, or pipe rows without the rule below the names. A
/// Markdown file can leave out the bars at both ends of a row.
fn row_texts(text: &str) -> Vec<Written<'_>> {
    if let Some(at) = text.find("<tr>") {
        return vec![Written::Html(html_cells(&text[at + 4..]))];
    }
    // The Markdown grid style has a line about the merged cells above them.
    let lines = text.split('\n').filter(|line| line.contains('|'));
    lines
        .enumerate()
        .filter(|(at, line)| *at != 1 || !is_separator(line))
        .map(|(_, line)| Written::Pipes(pipe_fields(line)))
        .collect()
}

fn html_cells(mut rest: &str) -> Vec<(usize, usize, &str)> {
    let mut cells = Vec::new();
    while let Some((attributes, body, after)) = doctwill_core::plain::html_cell(rest) {
        cells.push((
            attribute(attributes, "rowspan"),
            attribute(attributes, "colspan"),
            body,
        ));
        rest = after;
    }
    cells
}

/// Consume one structural tag. Attribute text is never copied to
/// the output. Quotes may enclose a greater-than sign.
fn table_tag<'a>(text: &'a str, name: &str) -> Option<(&'a str, &'a str)> {
    let text = text.strip_prefix('<')?;
    if !text.get(..name.len())?.eq_ignore_ascii_case(name) {
        return None;
    }
    let rest = &text[name.len()..];
    if let Some(tail) = rest.strip_prefix('>') {
        return Some(("", tail));
    }
    if !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let mut quote = None;
    for (i, b) in rest.bytes().take(4096).enumerate() {
        if let Some(mark) = quote {
            if b == mark {
                quote = None;
            }
        } else if b == b'>' {
            return Some((&rest[..i], &rest[i + 1..]));
        } else if b == b'<' {
            return None;
        } else if b == b'"' || b == b'\'' {
            quote = Some(b);
        }
    }
    None
}

/// The beginning of the next cell or the end of the row may
/// stand for an omitted cell end tag.
fn table_body<'a>(input: &'a str, end: &str) -> Option<(&'a str, &'a str)> {
    for (at, _) in input.match_indices('<') {
        let rest = &input[at..];
        if let Some((_, tail)) = table_tag(rest, end) {
            return Some((&input[..at], tail));
        }
        if ["th", "td", "/tr"]
            .iter()
            .any(|tag| table_tag(rest, tag).is_some())
        {
            return Some((&input[..at], rest));
        }
        if ["table", "/table", "tr", "/td", "/th"]
            .iter()
            .any(|tag| table_tag(rest, tag).is_some())
        {
            return None;
        }
    }
    None
}

/// Only column and row counts have a meaning in a rebuilt grid.
fn cell_extent(attrs: &str, key: &str) -> usize {
    for field in attrs.split_ascii_whitespace() {
        if let Some((name, value)) = field.split_once('=')
            && name.eq_ignore_ascii_case(key)
        {
            let digits = value.trim_matches(['\'', '"']);
            return digits.parse::<usize>().unwrap_or(1).clamp(1, 1000);
        }
    }
    1
}

fn attribute(attributes: &str, name: &str) -> usize {
    attributes
        .find(&format!("{name}=\""))
        .and_then(|at| {
            let value = &attributes[at + name.len() + 2..];
            value[..value.find('"')?].parse().ok()
        })
        .unwrap_or(1)
}

/// `B3:F20` as (left column, top row, right column, bottom row), one-based.
fn range(range: &str) -> Option<(usize, usize, usize, usize)> {
    let (from, to) = range.split_once(':').unwrap_or((range, range));
    let (left, top) = reference(from)?;
    let (right, bottom) = reference(to)?;
    (left <= right && top <= bottom).then_some((left, top, right, bottom))
}

pub(super) fn reference(text: &str) -> Option<(usize, usize)> {
    let text = text.trim().trim_start_matches('$');
    let split = text.find(|c: char| !c.is_ascii_alphabetic())?;
    let (letters, digits) = text.split_at(split);
    if letters.is_empty() || letters.len() > 3 {
        return None;
    }
    let column = letters.bytes().fold(0usize, |n, b| {
        n * 26 + usize::from(b.to_ascii_uppercase() - b'A' + 1)
    });
    let row = digits.trim_start_matches('$').parse().ok()?;
    Some((column, row))
}

/// Column letters of a one-based column number: 1 is A, 27 is AA.
pub fn letters(mut column: usize) -> String {
    let mut out = Vec::new();
    while column > 0 {
        let rest = (column - 1) % 26;
        out.push(b'A' + rest as u8);
        column = (column - 1) / 26;
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}

/// Code fenced in Markdown, or text that is code as a whole.
fn fenced<'a>(text: &'a str, place: Option<usize>, plain: &'a str, items: &mut Vec<Item<'a>>) {
    let mut language = plain;
    let mut body: Option<usize> = None;
    let mut fence: Option<(u8, usize)> = None;
    let mut at = 0;
    let mut loose = 0;
    for line in text.split_inclusive('\n') {
        let start = at;
        at += line.len();
        let bare = line.trim();
        let mark = bare
            .as_bytes()
            .first()
            .copied()
            .filter(|&b| b == b'`' || b == b'~');
        let run = mark.map_or(0, |m| bare.bytes().take_while(|&b| b == m).count());
        match fence {
            None if run >= 3 => {
                if !text[loose..start].trim().is_empty() {
                    items.push(Item::Code {
                        language: plain.into(),
                        text: text[loose..start].trim_end_matches(['\n', '\r']).into(),
                        place,
                    });
                }
                fence = Some((mark.unwrap_or(b'`'), run));
                language = match bare[run..].trim() {
                    "" => plain,
                    named => named,
                };
                body = Some(at);
            }
            Some((m, n)) if mark == Some(m) && run >= n && bare[run..].trim().is_empty() => {
                let from = body.take().unwrap_or(start);
                items.push(Item::Code {
                    language: language.into(),
                    text: text[from.min(start)..start]
                        .trim_end_matches(['\n', '\r'])
                        .into(),
                    place,
                });
                fence = None;
                loose = at;
            }
            _ => {}
        }
    }
    if let Some(from) = body {
        items.push(Item::Code {
            language: language.into(),
            text: text[from.min(text.len())..]
                .trim_end_matches(['\n', '\r'])
                .into(),
            place,
        });
    } else if !text[loose..].trim().is_empty() {
        items.push(Item::Code {
            language: plain.into(),
            text: text[loose..].trim_end_matches(['\n', '\r']).into(),
            place,
        });
    }
}

/// `[Image 640 × 480]` and the like: the picture's size in pixels.
fn picture_size(text: &str) -> Option<(u32, u32)> {
    let at = text.find('×')?;
    let width = text[..at].trim_end();
    let width = &width[width
        .rfind(|c: char| !c.is_ascii_digit())
        .map_or(0, |i| i + 1)..];
    let height = text[at + '×'.len_utf8()..].trim_start();
    let height = &height[..height
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(height.len())];
    Some((width.parse().ok()?, height.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers() {
        assert_eq!(letters(1), "A");
        assert_eq!(letters(26), "Z");
        assert_eq!(letters(27), "AA");
        assert_eq!(letters(16384), "XFD");
        assert_eq!(range("B3:F20"), Some((2, 3, 6, 20)));
        assert_eq!(range("$A$1"), Some((1, 1, 1, 1)));
        assert_eq!(heading_text("## Costs ##"), "Costs");
        assert_eq!(heading_text("# C#"), "C#");
        assert_eq!(list_marker("- item", true), Some((None, 2)));
        assert_eq!(
            list_marker("12) item", true),
            Some((Some((12, "12".into(), ')')), 4))
        );
        assert_eq!(list_marker("---", true), None);
        assert_eq!(list_marker("-5 degrees", true), None);
        assert_eq!(pipe_fields(r"| a \| b | c\\ |"), vec![r"a \| b", r"c\\"]);
        let field = r"a \| b &lt;c<br>e \* \\ C:\d \<br>";
        assert_eq!(
            pipe_unescape(field, Marks::Markdown),
            "a | b &lt;c\ne \\* \\\\ C:\\d \\<br>"
        );
        assert_eq!(
            pipe_unescape(field, Marks::None),
            "a | b &lt;c\ne * \\ C:\\d <br>"
        );
        // In a workbook a tag stands for raised text, and one behind a backslash for itself.
        for marks in [Marks::Scripts, Marks::EscapedScripts] {
            assert_eq!(
                pipe_text(r"10<sup>3</sup> \<sup>2\</sup> \\<sup>4</sup> \*", marks),
                "10\u{fdd2}3\u{fdd3} <sup>2</sup> \\\u{fdd2}4\u{fdd3} *"
            );
            assert_eq!(
                html_text("10<sup>3</sup> &lt;sup>2&lt;/sup> \\*", marks),
                "10\u{fdd2}3\u{fdd3} <sup>2</sup> \\*"
            );
        }
        // The backslashes of a cell are taken off once, whatever the text before the table has.
        for marks in [Marks::None, Marks::Escapes] {
            let text = pipe_text(r"C:\\\* <sup>2</sup>", marks);
            assert_eq!(
                cell_spans(text, marks, None),
                vec![Span::Text(r"C:\* <sup>2</sup>".into())]
            );
        }
        assert!(is_separator("| --- | :---: |") && is_separator(":-|-"));
        assert!(!is_separator("| --- | |") && !is_separator("| : | - |"));
        assert_eq!(picture_size("[Image 640 × 480]"), Some((640, 480)));
        let mut items = Vec::new();
        fenced("```json\n{\"a\": 1}\n```", Some(3), "", &mut items);
        let [
            Item::Code {
                language,
                text,
                place: Some(3),
            },
        ] = &items[..]
        else {
            panic!("{items:?}");
        };
        assert_eq!((&**language, &**text), ("json", "{\"a\": 1}"));
    }
}
