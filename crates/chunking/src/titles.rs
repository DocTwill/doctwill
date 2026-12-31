//! Which table or picture a title belongs to.
//!
//! Between two tables only the habit of the author says which of them a title names. So all titles
//! of tables in a document go the same way: to the table below or to the one above, whichever fits
//! more of those that have a table on one side only. Titles of pictures go their own way. Where
//! tables and titles take turns, their first and last ones can say it for themselves.
use crate::{
    grid::{Cell, Rows},
    index, same_area,
    sheets::Sheets,
    table::{LABEL, Tagged, short},
};
use doctwill_core::{
    Document, Kind, Source, Table, is_amount,
    titles::{Named, caption, caption_number, is_line, is_sentence, title},
};
use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    ops::Range,
};

/// The titles of a document. Each belongs to one table or picture, and none of these has two.
#[derive(Debug, Default)]
pub struct Titles {
    tables: Vec<Vec<usize>>,
    inside: HashMap<usize, String>,
    sheets: Sheets,
    /// In the order of the document.
    pub pairs: Vec<Pair>,
}

/// A title and what it names, as blocks of the document.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Pair {
    /// The first block of a table, or a picture.
    pub shown: usize,
    pub title: usize,
    /// Short lines between the title and its table: the words of a title that says "Table 3" alone, and
    /// the unit of the values.
    pub lines: [Option<usize>; LINES],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Table(usize),
    /// A table that holds pictures, or only their letters: "(a)", "(b)".
    Frame(usize),
    /// A table with a title of its own in its first row.
    Titled,
    /// A picture, or a chart that is told by its first table.
    Picture(Option<usize>),
    /// The line of a chart without values, in a paragraph of its own.
    Chart,
    /// What a title says that it numbers. The style of a caption alone says nothing of it.
    Title(Named),
    /// A short text. Below a title it can be the second line of it, or the unit of the values.
    Line,
    /// One that reads like a sentence of the running text.
    Sentence,
    Other,
}

struct Place<'a> {
    part: Part,
    /// Its first block, if it says anything: not that of a picture without words or of a rule.
    block: Option<usize>,
    /// The number of its element, where the format has these.
    element: Option<usize>,
    source: &'a Source,
}

impl Place<'_> {
    /// Whether it can stand between a title and what that names.
    fn short(&self) -> bool {
        matches!(self.part, Part::Line | Part::Sentence)
    }

    fn holds(&self, named: Named) -> bool {
        match self.part {
            Part::Table(_) => named != Named::Picture,
            Part::Picture(_) | Part::Chart => named != Named::Table,
            Part::Frame(_) => true,
            _ => false,
        }
    }
}

/// How many short lines can stand between a title and its table.
const LINES: usize = 3;
/// How far from a title a table of its own can stand, in paragraphs.
const FAR: usize = 3;
/// The most bytes of a table that holds nothing but letters.
const FRAME: usize = 2000;

impl Titles {
    pub fn read(doc: &Document) -> Self {
        let mut titles = Self {
            tables: vec![Vec::new(); doc.tables.len()],
            inside: inside(doc),
            sheets: Sheets::read(doc),
            pairs: Vec::new(),
        };
        if !doc.blocks.iter().any(|block| block.kind == Kind::Caption) {
            return titles;
        }
        let charts = Charts::read(doc);
        let row = Row {
            places: places(doc, &charts),
            sure: doc.pictures.is_some(),
        };
        let mut taken = HashSet::new();
        let kinds = [Named::Table, Named::Picture, Named::Either, Named::Text];
        let sides = kinds.map(|named| Some((named, true))).into_iter();
        let rest = kinds.map(|named| Some((named, false)));
        for round in std::iter::once(None).chain(sides).chain(rest) {
            let pairs = match round {
                None => row.certain(doc),
                Some((named, true)) => row.pairs(named, &taken),
                Some((named, false)) => row.left(named, &taken),
            };
            for (title, at) in pairs {
                if !taken.contains(&title) && taken.insert(at) {
                    taken.insert(title);
                    titles.give(doc, &charts, &row.places, title, at);
                }
            }
        }
        // A chart says itself what it shows.
        for (&table, &line) in &charts.lines {
            if titles.tables[table].is_empty() {
                titles.add(doc, table, line, [None; LINES]);
            }
        }
        titles.pairs.sort_unstable();
        titles
    }

    fn give(&mut self, doc: &Document, charts: &Charts, places: &[Place], from: usize, at: usize) {
        let place = &places[at];
        let Some(title) = places[from].block else {
            return;
        };
        // The next text of a slide can be any other text box.
        let slide = matches!(place.source, Source::Slide { .. });
        let between = places.get(from + 1..at).filter(|_| !slide);
        let short = between.filter(|between| between.iter().all(Place::short));
        let mut lines = [None; LINES];
        for (line, place) in lines.iter_mut().zip(short.unwrap_or_default()) {
            *line = place.block;
        }
        match place.part {
            Part::Table(table) | Part::Frame(table) => self.add(doc, table, title, lines),
            Part::Picture(Some(first)) => {
                for &table in &charts.tables[&first] {
                    self.add(doc, table, title, lines);
                }
            }
            _ => self.pairs.extend(place.block.map(|shown| Pair {
                shown,
                title,
                lines: [None; LINES],
            })),
        }
    }

    fn add(&mut self, doc: &Document, table: usize, title: usize, lines: [Option<usize>; LINES]) {
        let between = lines.into_iter().flatten();
        self.tables[table] = [title].into_iter().chain(between).collect();
        self.pairs.push(Pair {
            shown: doc.tables[table].start_block,
            title,
            lines,
        });
    }

    /// The blocks of the title of `doc.tables[at]`. None for a table without a title.
    pub fn of(&self, at: usize) -> &[usize] {
        self.tables.get(at).map_or(&[], Vec::as_slice)
    }

    /// The title of the sheet, from the outside in, where it is that of `doc.tables[at]` as well: a
    /// table below the first one that has no title.
    pub fn sheet(&self, at: usize) -> &[String] {
        self.sheets.of(at)
    }

    /// Where `doc.tables[at]` stands in the table around it: `North › Bergen › Trade` for the labels
    /// of the row and the name of the column. None for a table that is not part of a cell.
    pub fn inside(&self, at: usize) -> Option<&str> {
        self.inside.get(&at).map(String::as_str)
    }
}

/// Names the tables that stand in a cell by the labels at the left of it and by its column. Each
/// table around others is read once. One with a single row only lays out a page and names nothing.
fn inside(doc: &Document) -> HashMap<usize, String> {
    let mut outer: BTreeMap<usize, Vec<(usize, usize, usize)>> = BTreeMap::new();
    for (at, table) in doc.tables.iter().enumerate() {
        if let Some(cell) = &table.parent_cell {
            let place = (cell.row, cell.column, at);
            outer.entry(cell.table_index).or_default().push(place);
        }
    }
    let mut inside: HashMap<usize, String> = HashMap::new();
    for (index, mut inner) in outer {
        let Some(table) = doc.tables.get(index) else {
            continue;
        };
        let Some(blocks) = doc.blocks.get(table.start_block..table.end_block) else {
            continue;
        };
        inner.sort_unstable();
        let mut inner = inner.into_iter().peekable();
        // A pair in the first row is often a label and its value. In two columns the label says enough.
        let names: HashSet<_> = (table.headers.iter())
            .map(|name| name.trim())
            .filter(|name| !name.is_empty())
            .collect();
        let named = !table.header_rows.is_empty() && names.len() > 2;
        let last = table.header_rows.last().copied().unwrap_or_default();
        let mut tagged = Tagged::default();
        let mut rows = Rows::new(table);
        let mut found = Vec::new();
        let mut told = 0;
        for (row, block) in (1..).zip(blocks) {
            let cells = rows.read(doc.block_text(block).unwrap_or_default());
            if row <= last {
                tagged.read(&cells);
            }
            let mut cells = cells.iter().peekable();
            let mut labels = Labels::default();
            let before = found.len();
            while let Some((_, column, at)) = inner.next_if(|place| place.0 <= row) {
                while let Some(cell) = cells.next_if(|cell| cell.right + 1 < column) {
                    labels.add(cell);
                }
                let end = cells.peek().map_or(column, |cell| cell.right + 1);
                let columns = column.saturating_sub(1)..end;
                let names = named.then_some(&tagged);
                found.push((at, labels.title(table, row, columns, names)));
            }
            told += usize::from(found.len() > before || cells.any(Cell::filled));
        }
        if told < 2 {
            continue;
        }
        for (at, mut title) in found.into_iter().filter(|(_, title)| !title.is_empty()) {
            if let Some(place) = inside.get(&index).filter(|place| short(place)) {
                title = format!("{place} › {title}");
            }
            inside.insert(at, title);
        }
    }
    inside
}

/// The last short texts of a row so far, together no longer than a title. An amount is no label.
#[derive(Default)]
struct Labels {
    texts: VecDeque<String>,
    size: usize,
}

impl Labels {
    fn add(&mut self, cell: &Cell) {
        // One cell can hold several amounts.
        let amounts = |text: &str| text.split_whitespace().all(|part| is_amount(part, false));
        let amount = is_amount(cell.words(), false) || amounts(cell.words());
        if !cell.filled() || !short(cell.words()) || amount {
            return;
        }
        // With the sign between two labels
        let size = |text: &str| text.chars().count() + 3;
        let text = index::plain(cell.words()).trim().to_owned();
        self.size += size(&text);
        self.texts.push_back(text);
        while self.size > LABEL + 3 {
            let first = self.texts.pop_front().unwrap_or_default();
            self.size -= size(&first);
        }
    }

    /// The labels before a cell of a row and, where columns have `names`, that of its columns if
    /// these have one in common.
    fn title(
        &self,
        table: &Table,
        row: usize,
        columns: Range<usize>,
        names: Option<&Tagged>,
    ) -> String {
        // What stands beside a name is another name.
        if (table.header_rows.last()).is_some_and(|last| row <= *last) {
            return String::new();
        }
        let name = names.and_then(|names| {
            let own = table.headers.get(columns.clone())?;
            let first = own.first().filter(|first| !first.trim().is_empty())?;
            let same = own.iter().all(|name| name == first);
            same.then(|| names.name(columns.start, first.trim()))
        });
        let mut texts: Vec<&str> = self.texts.iter().map(String::as_str).collect();
        texts.extend(name.as_deref().filter(|name| short(name)));
        texts.dedup();
        texts.join(" › ")
    }
}

/// The tables, pictures and titles of a document in their order.
struct Row<'a> {
    places: Vec<Place<'a>>,
    /// Whether the reader says where pictures without words stand.
    sure: bool,
}

impl Row<'_> {
    /// The place below or above another one.
    fn next(&self, at: usize, up: bool) -> Option<usize> {
        let next = if up { at.checked_sub(1)? } else { at + 1 };
        let place = self.places.get(next)?;
        same_area(place.source, self.places[at].source).then_some(next)
    }

    /// The table or picture right above a title, or the one below it. There a short line can stand between
    /// them, or a few where none of them reads like a sentence.
    fn beside(&self, at: usize, named: Named, up: bool) -> Option<usize> {
        let mut next = self.next(at, up)?;
        if !up && self.places[next].short() {
            let first = next;
            let line = |at: usize| self.places[at].part == Part::Line;
            next = self.next(next, up)?;
            while line(first) && line(next) && next - first < LINES {
                next = self.next(next, up)?;
            }
        }
        self.places[next].holds(named).then_some(next)
    }

    /// Whether a place is a table or a picture that has no title yet.
    fn holds_no_title(&self, at: usize, taken: &HashSet<usize>) -> bool {
        self.places[at].holds(Named::Either) && !taken.contains(&at)
    }

    /// The few places below or above another one.
    fn far(&self, at: usize, up: bool) -> impl Iterator<Item = usize> {
        std::iter::successors(self.next(at, up), move |&next| self.next(next, up)).take(FAR)
    }

    /// The table or picture without a title that touches a title on this side.
    fn free(&self, at: usize, up: bool, taken: &HashSet<usize>) -> Option<usize> {
        self.next(at, up)
            .filter(|&next| self.holds_no_title(next, taken))
    }

    /// The titles of this kind.
    fn titles(&self, named: Named) -> impl Iterator<Item = usize> {
        let titles = self.places.iter().enumerate();
        titles.filter_map(move |(at, place)| (place.part == Part::Title(named)).then_some(at))
    }

    /// A paragraph-relative table can precede the short text beside
    /// it. An explicit table title or a caption-styled line can follow.
    /// Never reach past prose or a competing table.
    fn anchored(&self, doc: &Document, at: usize) -> Option<(usize, usize)> {
        let place = &self.places[at];
        let Part::Table(table) = place.part else {
            return None;
        };
        if doc.floating_tables.binary_search(&table).is_err()
            || (at.saturating_sub(LINES + 1)..at).any(|before| {
                matches!(
                    self.places[before].part,
                    Part::Title(Named::Table | Named::Either)
                ) && self.beside(before, Named::Table, false) == Some(at)
            })
        {
            return None;
        }
        let anchor = self.next(at, false)?;
        let line = &self.places[anchor];
        if line.part != Part::Line || line.element? != place.element?.checked_add(1)? {
            return None;
        }
        let text = doc.plain_text(line.block?)?;
        let text = text.trim();
        if text.split_whitespace().count() > 8 || text.ends_with(['.', '!', '?', '。', '？', '！'])
        {
            return None;
        }
        let title = self.next(anchor, false)?;
        if !matches!(
            self.places[title].part,
            Part::Title(Named::Table | Named::Either)
        ) || self.places[title].element? != line.element?.checked_add(1)?
            || self.beside(title, Named::Table, false).is_some()
            || self
                .next(title, false)
                .is_some_and(|next| self.places[next].holds(Named::Picture))
        {
            return None;
        }
        Some((title, at))
    }

    /// The titles that are part of a table or stand in one paragraph with a picture or a chart.
    fn certain(&self, doc: &Document) -> Vec<(usize, usize)> {
        let pair = |at: usize| {
            let (one, next) = (&self.places[at - 1], &self.places[at]);
            // A Markdown caption immediately below a table belongs to that grid,
            // even between two grids in a document whose numbered captions stand above.
            if matches!(one.part, Part::Table(_) | Part::Frame(_))
                && matches!(next.part, Part::Title(_))
                && doc.metadata.format == doctwill_core::Format::Md
                && let Some(text) = doc.plain_text(next.block?)
                && doctwill_core::titles::table_caption(&text)
            {
                return Some((at, at - 1));
            }
            let (a, b) = (one.element?, next.element?);
            match (one.part, next.part) {
                // The shared reader puts a picture behind its own paragraph.
                (Part::Title(_), Part::Picture(None)) if self.sure && a + 1 == b => {
                    Some((at - 1, at))
                }
                (Part::Title(_), _) if next.holds(Named::Either) && a == b => Some((at - 1, at)),
                (_, Part::Title(_)) if one.holds(Named::Either) && a == b => Some((at, at - 1)),
                _ => None,
            }
        };
        let mut certain: Vec<_> = (1..self.places.len()).filter_map(pair).collect();
        if !doc.floating_tables.is_empty() {
            certain.extend((0..self.places.len()).filter_map(|at| self.anchored(doc, at)));
        }
        certain
    }

    /// Whether the titles of this kind stand below what they name, and whether anything says so.
    fn habit(&self, named: Named, taken: &HashSet<usize>) -> (bool, bool) {
        let mut above = 0;
        let mut below = 0;
        // Titles that touch a table above them, with a sentence between them and the one below.
        let mut near = 0;
        for at in self.titles(named) {
            // A picture can be made as a table.
            let has = |up: bool| {
                self.beside(at, named, up).is_some()
                    || named == Named::Picture && self.free(at, up, taken).is_some()
            };
            match (has(true), has(false)) {
                (true, false) => above += 1,
                (false, true) => below += 1,
                (true, true) => {
                    let next = self.next(at, false).map(|next| self.places[next].part);
                    near += usize::from(next == Some(Part::Sentence));
                }
                _ => {}
            }
        }
        if above == below {
            above += near;
        }
        // Where nothing tells, the title of a table stands above it and that of a picture below.
        let up = above > below || above == below && named == Named::Picture;
        (up, above != below)
    }

    /// The titles that take turns with tables, and whether they stand below these. If a table comes
    /// first and a title last, each title has a table above it. If a title comes first and a table
    /// last, each has one below. On the other side one title would find nothing, and one table would
    /// have no title.
    fn turns(&self, named: Named) -> HashMap<usize, bool> {
        let mut sides = HashMap::new();
        let mut run = Vec::new();
        let mut ends = (None, None);
        for at in self.titles(named).map(Some).chain([None]) {
            let beside = |up| self.beside(at?, named, up);
            let above = beside(true);
            if above.is_none() || above != ends.1 {
                let up = ends.0.is_some();
                let end = if up { run.last() } else { run.first() };
                // What the title at the end names can stand behind a text.
                let far = end.into_iter().flat_map(|&end| self.far(end, !up));
                let mut far = far.take_while(|&at| !matches!(self.places[at].part, Part::Title(_)));
                if run.len() > 1
                    && up != ends.1.is_some()
                    && !far.any(|at| self.places[at].holds(named))
                {
                    sides.extend(run.iter().map(|&title| (title, up)));
                }
                run.clear();
                ends.0 = above;
            }
            run.extend(at);
            ends.1 = beside(false);
        }
        sides
    }

    /// The titles of this kind, each with the table or picture that it names.
    fn pairs(&self, named: Named, taken: &HashSet<usize>) -> Vec<(usize, usize)> {
        let slides = self
            .places
            .iter()
            .any(|p| matches!(p.source, Source::Slide { .. }));
        if slides {
            return self.alone(named);
        }
        let (habit, told) = self.habit(named, taken);
        let turns = self.turns(named);
        let choose = |at: usize| {
            let turn = turns.get(&at).copied();
            let (up, told) = (turn.unwrap_or(habit), told || turn.is_some());
            let (above, below) = (self.beside(at, named, true), self.beside(at, named, false));
            let part = |place: Option<usize>| place.map(|place| self.places[place].part);
            let (above, below) = match (part(above), part(below)) {
                // The title of a table names no pictures if it can name a table.
                (Some(Part::Table(_)), Some(Part::Frame(_))) if !told && named == Named::Table => {
                    (above, above)
                }
                // The words do not say which of the two kinds they number.
                (Some(Part::Picture(_) | Part::Chart), Some(_))
                    if !told && named != Named::Picture =>
                {
                    (None, None)
                }
                _ => (above, below),
            };
            Some((at, if up { above } else { below }?))
        };
        self.titles(named).filter_map(choose).collect()
    }

    /// The titles of slides that have one title of this kind and one table or picture for it. The
    /// order of the blocks does not say what stands above and what below on a slide.
    fn alone(&self, named: Named) -> Vec<(usize, usize)> {
        let mut slides: HashMap<usize, (Vec<usize>, Vec<usize>)> = HashMap::new();
        for (at, place) in self.places.iter().enumerate() {
            let Source::Slide { slide } = place.source else {
                continue;
            };
            if place.part == Part::Title(named) {
                slides.entry(*slide).or_default().0.push(at);
            } else if place.holds(named) {
                slides.entry(*slide).or_default().1.push(at);
            }
        }
        let pairs = slides.into_values();
        pairs
            .filter_map(|(titles, shown)| match (&titles[..], &shown[..]) {
                ([title], [shown]) => Some((*title, *shown)),
                _ => None,
            })
            .collect()
    }

    /// The titles that name nothing yet although something without a title touches them. Only where
    /// the reader shows every picture is it sure that none stands between.
    fn left(&self, named: Named, taken: &HashSet<usize>) -> Vec<(usize, usize)> {
        if !self.sure {
            return Vec::new();
        }
        let (up, _) = self.habit(named, taken);
        let choose = |at: usize| {
            // A picture can be made as a table, and a table can be a picture.
            if let Some(next) = self.free(at, up, taken) {
                return Some((at, next));
            }
            // This title stands on the other side than the rest, so nothing for it is on theirs.
            let mut far = self.far(at, up);
            let alone = !far.any(|next| self.holds_no_title(next, taken));
            Some((at, self.free(at, !up, taken).filter(|_| alone)?))
        };
        let left = self.titles(named).filter(|at| !taken.contains(at));
        left.filter_map(choose).collect()
    }
}

/// The charts of a document with values. A line of their own stands above these.
#[derive(Default)]
struct Charts {
    /// All tables of a chart, by the first.
    tables: HashMap<usize, Vec<usize>>,
    /// The first table of each table of a chart.
    first: HashMap<usize, usize>,
    /// The block with the line, by the first table.
    lines: HashMap<usize, usize>,
    /// How the lines of the charts without values begin, up to the word "chart".
    bare: HashSet<String>,
}

impl Charts {
    /// Whether this is the line of a chart without values, such as "Bar chart: Boats".
    fn tells(&self, text: &str) -> bool {
        const CHART: &str = "chart";
        !self.bare.is_empty() && {
            let line = text.to_lowercase();
            let end = line.find(CHART).map(|at| at + CHART.len());
            end.is_some_and(|end| self.bare.contains(&line[..end]))
        }
    }

    fn read(doc: &Document) -> Self {
        let mut charts = Self::default();
        let records = doc.metadata.fields.get("charts");
        for record in records.and_then(|v| v.as_array()).into_iter().flatten() {
            let tables = record.get("tables").and_then(|v| v.as_array());
            let tables = tables.into_iter().flatten();
            let tables: Vec<_> = tables
                .filter_map(|v| usize::try_from(v.as_u64()?).ok())
                .filter(|&table| table < doc.tables.len())
                .collect();
            let Some(&first) = tables.first() else {
                let kinds = record.get("kind").and_then(|v| v.as_str());
                let kinds = kinds.unwrap_or_default().to_lowercase();
                let kinds = match kinds.rsplit_once(", ") {
                    Some((most, last)) => format!("{most} and {last}"),
                    None => kinds,
                };
                charts.bare.insert(format!("{kinds} chart").trim().into());
                continue;
            };
            let line = doc.tables[first].start_block.checked_sub(1);
            if let Some(line) = line.filter(|&line| doc.blocks[line].kind == Kind::Caption) {
                charts.lines.insert(first, line);
            }
            charts
                .first
                .extend(tables.iter().map(|&table| (table, first)));
            charts.tables.insert(first, tables);
        }
        charts
    }
}

/// The tables, pictures and titles of a document in their order, and what stands between them.
fn places<'a>(doc: &'a Document, charts: &Charts) -> Vec<Place<'a>> {
    let lines: HashSet<_> = charts.lines.values().copied().collect();
    let mut places: Vec<Place> = Vec::new();
    let mut tables = doc
        .tables
        .iter()
        .enumerate()
        .filter(|(_, t)| !t.single_block_grid(doc))
        .peekable();
    let mut pictures = doc.pictures.iter().flatten().copied().peekable();
    let mut pictured = None;
    // Whether the block before was the number of a title alone.
    let mut number = false;
    let mut next = 0;
    while let Some(block) = doc.blocks.get(next) {
        let at = next;
        next += 1;
        let bare = std::mem::take(&mut number);
        let element = match block.source {
            Source::Element { element } => Some(element),
            _ => None,
        };
        let mut place = |part: Part, block: Option<usize>, element: Option<usize>, source| {
            places.push(Place {
                part,
                block,
                element,
                source,
            });
        };
        while let Some(picture) = pictures.next_if(|&picture| Some(picture) <= element) {
            pictured = Some(picture);
            if Some(picture) < element {
                place(Part::Picture(None), None, Some(picture), &block.source);
            }
        }
        // Whether it stands in an element with a picture, and is the first block of it.
        let own = element.is_some() && pictured == element;
        let first = own
            && !matches!(at.checked_sub(1).map(|at| &doc.blocks[at].source), Some(Source::Element { element: before }) if Some(*before) == element);
        while tables.next_if(|(_, t)| t.start_block < at).is_some() {}
        let table = tables.next_if(|(_, t)| t.start_block == at && t.end_block > at);
        let part = if let Some((index, table)) = table {
            next = table.end_block;
            // A table in a cell belongs to the table around it.
            if table.parent_cell.is_some() {
                continue;
            }
            match charts.first.get(&index) {
                Some(first) if *first == index => Part::Picture(Some(index)),
                Some(_) => continue,
                None if titled(doc, table) => Part::Titled,
                None if own || frames(doc, table) => Part::Frame(index),
                None => Part::Table(index),
            }
        } else {
            let text = doc.block_text(block).unwrap_or_default().trim();
            // The sign of a picture stands for it.
            if first && block.kind != Kind::Image {
                place(Part::Picture(None), None, element, &block.source);
            }
            match block.kind {
                _ if lines.contains(&at) => continue,
                Kind::Image => Part::Picture(None),
                Kind::Caption => {
                    number = caption_number(text);
                    match title(text) {
                        _ if charts.tells(text) => Part::Chart,
                        Some((named, _)) => Part::Title(named),
                        // A sentence that begins with "Table 1".
                        None if caption(text) => Part::Other,
                        None => Part::Title(Named::Either),
                    }
                }
                // The words of a picture, and what stands in the flow of the text where a section
                // begins or ends.
                _ if own
                    || matches!(block.source, Source::Header { .. } | Source::Footer { .. }) =>
                {
                    continue;
                }
                Kind::Text if is_line(text) => {
                    let says = text.contains(char::is_alphanumeric);
                    // Below "Table 3" alone stand the words of the title, whatever they are.
                    let part = match is_sentence(text) && !bare {
                        true => Part::Sentence,
                        false => Part::Line,
                    };
                    place(part, says.then_some(at), element, &block.source);
                    continue;
                }
                _ => Part::Other,
            }
        };
        place(part, Some(at), element, &block.source);
    }
    if matches!(
        doc.metadata.format,
        doctwill_core::Format::Doc | doctwill_core::Format::Docx
    ) {
        part_at_unit(doc, &mut places);
    }
    places
}

/// In Word, units can end a complete caption. A new, independent line
/// behind them need not give that caption to the next table. Keep bare
/// numbers open, and captions whose units come last.
fn part_at_unit(doc: &Document, places: &mut [Place<'_>]) {
    let unit = |line: &str| {
        let line = line.trim();
        let line = line
            .strip_prefix('(')
            .and_then(|s| s.strip_suffix(')'))
            .unwrap_or(line);
        let mut words = line.split_whitespace();
        let Some(intro) = words.next() else {
            return false;
        };
        let Some(measure) = words.next() else {
            return false;
        };
        ["in", "en", "em", "per", "par", "por"]
            .iter()
            .any(|word| intro.eq_ignore_ascii_case(word))
            && measure.contains(char::is_alphabetic)
            && measure.chars().all(|c| c.is_alphanumeric() || c == '/')
            && words.next().is_none()
    };
    for at in 0..places.len() {
        if places[at].part != Part::Title(Named::Table) {
            continue;
        }
        let Some(title) = places[at].block.and_then(|i| doc.plain_text(i)) else {
            continue;
        };
        if caption_number(&title) {
            continue;
        }
        let after = &places[at + 1..];
        let count = after
            .iter()
            .take(LINES)
            .take_while(|line| line.part == Part::Line)
            .count();
        if count < 2
            || !after.get(count).is_some_and(|last| {
                matches!(last.part, Part::Table(_)) && same_area(places[at].source, last.source)
            })
        {
            continue;
        }
        let text = |i: usize| after[i].block.and_then(|i| doc.plain_text(i));
        if text(count - 2).is_some_and(|line| unit(&line))
            && text(count - 1).is_some_and(|line| {
                let line = line.trim();
                line.starts_with(char::is_uppercase)
                    && (1..=5).contains(&line.split_whitespace().count())
                    && line
                        .chars()
                        .all(|c| c.is_alphanumeric() || " -'’".contains(c))
            })
        {
            places[at + count].part = Part::Other;
        }
    }
}

/// Whether the cells of a table hold nothing but letters, each another one.
fn frames(doc: &Document, table: &Table) -> bool {
    let ends = (
        doc.blocks[table.start_block].start,
        doc.blocks[table.end_block - 1].end,
    );
    let Some(text) = doc
        .content
        .get(ends.0..ends.1)
        .filter(|text| text.len() <= FRAME)
    else {
        return false;
    };
    let mut seen = HashSet::new();
    lines(text).all(|line| {
        let letters = line.trim_matches(|c: char| !c.is_alphanumeric());
        letters.is_empty()
            || letters.chars().all(char::is_alphabetic)
                && letters.chars().nth(3).is_none()
                && seen.insert(letters)
    })
}

/// Whether the first words in a table are the title of a table.
fn titled(doc: &Document, table: &Table) -> bool {
    let text = doc.block_text(&doc.blocks[table.start_block]);
    let first = lines(text.unwrap_or_default()).find(|line| !line.trim().is_empty());
    first
        .and_then(title)
        .is_some_and(|title| title.0 == Named::Table)
}

/// The lines in the cells of a table that is written in Markdown or HTML.
fn lines(text: &str) -> impl Iterator<Item = &str> {
    // Any other `<` is text, as in `p < 0.05`.
    let begins = |c: char| c.is_ascii_alphabetic() || c == '/';
    let texts = text
        .split('<')
        .enumerate()
        .map(move |(at, part)| match part.split_once('>') {
            Some((tag, text)) if at > 0 && tag.starts_with(begins) => text,
            _ => part,
        });
    texts.flat_map(|text| text.split(['|', '\n']))
}
