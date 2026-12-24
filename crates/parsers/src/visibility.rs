//! Calamine exposes cell values but not hidden row and column flags.
//! Resolve worksheet parts by relationship id, then stream the visibility attributes.
use crate::tree::Node;
use crate::{
    bands::{DIGIT, LINE, MAX_COLUMNS},
    spreadsheet::{area, position},
    usual::{self, Group, Kind, Miss, Window},
};
use calamine::Dimensions;
use doctwill_core::{Builder, Document, Result, invalid, scripts::Script};
use quick_xml::{
    Reader,
    events::{BytesStart, Event},
};
use std::{
    collections::{HashMap, HashSet},
    io::{BufRead, Cursor, Read, Seek},
};
use zip::ZipArchive;

/// Levels between a drawing object and its sheet or slide. Groups are rarely nested at all. The
/// bound keeps hostile nesting linear.
pub(crate) const NESTING: usize = 64;
/// What follows the cells is kept up to this size for all sheets together. The longest of the
/// development files has 0.8 MB, and 0.9 MB in all its sheets.
const REST: usize = 16 << 20;

/// What a workbook shows of the objects above its cells. Excel switches with Ctrl+6.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum Objects {
    #[default]
    All,
    /// A gray box stands in the place of each picture and each chart.
    Boxes,
    None,
}
impl Objects {
    /// What the workbook says, and whether it says that clearly. Any other word does not say that
    /// the objects show.
    fn of(book: Node<'_, '_>) -> (Self, bool) {
        let mut properties = book.children();
        let properties = properties.find(|n| n.tag_name().name() == "workbookPr");
        match properties.and_then(|n| n.attribute("showObjects")) {
            None | Some("all") => (Objects::All, true),
            Some("placeholders") => (Objects::Boxes, true),
            Some(word) => (Objects::None, word == "none"),
        }
    }
}

/// Columns of a sheet, a bit for each. An entry of a few letters can name all of them.
#[derive(Default)]
pub(crate) struct Columns(Vec<u64>);

impl Columns {
    fn add(&mut self, columns: std::ops::Range<u32>) {
        let end = columns.end.min(MAX_COLUMNS) as usize;
        let start = columns.start as usize;
        if start >= end {
            return;
        }
        let words = start / 64..(end - 1) / 64 + 1;
        if self.0.len() < words.end {
            self.0.resize(words.end, 0);
        }
        for word in words {
            // The columns of this word in front of the first one and behind the last one stay.
            let (from, to) = (start.max(64 * word), end.min(64 * word + 64));
            self.0[word] |= u64::MAX >> (64 - (to - from)) << (from - 64 * word);
        }
    }

    /// All that these are not.
    fn others(&self) -> Self {
        let words = self.0.iter().map(|word| !word);
        let words = words.chain(std::iter::repeat(u64::MAX));
        Self(words.take(MAX_COLUMNS.div_ceil(64) as usize).collect())
    }

    fn join(&mut self, others: &Self) {
        if self.0.len() < others.0.len() {
            self.0.resize(others.0.len(), 0);
        }
        self.0.iter_mut().zip(&others.0).for_each(|(a, b)| *a |= b);
    }

    pub fn contains(&self, column: u32) -> bool {
        let word = self.0.get(column as usize / 64);
        word.is_some_and(|word| word >> (column % 64) & 1 == 1)
    }

    /// In ascending order.
    pub fn iter(&self) -> impl Iterator<Item = u32> + '_ {
        let words = (0..).step_by(64).zip(&self.0);
        words
            .filter(|(_, word)| **word != 0)
            .flat_map(|(from, word)| {
                let set = (0..64).filter(move |bit| word >> bit & 1 == 1);
                set.map(move |bit| from + bit)
            })
    }

    /// The bytes that they take.
    pub fn size(&self) -> usize {
        self.0.capacity() * size_of::<u64>()
    }
}

#[derive(Default)]
pub(crate) struct Hidden {
    pub part: String,
    pub objects: Objects,
    pub code_name: Option<String>,
    pub rich: Vec<(usize, u32, u32)>,
    pub rows: HashSet<u32>,
    pub columns: Columns,
    /// How many columns the entries of the hidden ones have named in all.
    named: u32,
    /// The columns of the entries that show.
    open: Vec<std::ops::Range<u32>>,
    /// Rows and columns that show and are thinner than `bands::LINE`, in points.
    low: HashMap<u32, f32>,
    narrow: HashMap<u32, f32>,
    pub frames: crate::frames::Frames,
    /// Rows that the file leaves out of a sheet whose other rows are hidden unless it has them, as
    /// stretches in ascending order, each with the row behind it. They are empty.
    absent: Vec<(u32, u32)>,
    /// ISO 29500-1 §18.3.1.40: an array has one formula at the upper
    /// left and one ref for its entire result, including empty positions.
    pub arrays: HashMap<(u32, u32), (u32, u32)>,
    pub data_tables: usize,
    /// Its rows or cells do not stand in their order, or the file states one of them again.
    pub disordered: bool,
    /// The sheet hides a row or a column, and the file does not say which. So none of its cells is
    /// told: a cell that shows cannot be told from one that does not.
    pub unclear: bool,
    /// A row or a column counts as hidden, because its flag does not say whether it shows.
    pub guessed: bool,
    /// The reader of the cells would take a value of this sheet for another one without a word.
    pub odd: bool,
    /// So it is with a format. It can be one that shows nothing.
    pub vague: bool,
    dimension: Option<std::ops::Range<usize>>,
    /// Rows that stay in view while the sheet scrolls.
    pub frozen: u32,
    /// The part after the cells: filters, validation, controls and links to other parts.
    pub rest: String,
    /// The relations of a sheet that has links in that part
    pub relations: String,
    /// What follows the cells is too long to keep.
    pub cut: bool,
    /// The member ended with an unfinished worksheet, or the tail
    /// after the cells could not be parsed to the end of the root.
    pub unfinished: bool,
    pub uses_strings: bool,
    /// Whether the sheet's relationships declare a notes or threaded comments part.
    pub has_notes: bool,
    /// Whether a cell has rich text of its own of which the reader of the cells would lose something.
    pub rich_text: bool,
    /// The first of the rows that this copy of the sheet lacks, because the whole one is too long.
    /// Nothing tells whether they show.
    pub end: Option<u32>,
    /// Only if all cells have the [`usual`] form.
    pub cells: Option<Usual>,
}

/// The cells of a sheet that all have the usual form.
pub(crate) struct Usual {
    /// Where they stand in the part.
    pub span: std::ops::Range<usize>,
    /// The prefix of all names.
    pub prefix: String,
    /// Whether each cell says where it stands.
    pub placed: bool,
}

impl Hidden {
    /// Hides the columns that one entry of a sheet names. No column stands in two entries of a sound file,
    /// but a small file can hold millions of entries, each for all columns.
    pub(super) fn hide_columns(&mut self, columns: std::ops::Range<u32>) {
        self.named = self.named.saturating_add(columns.end - columns.start);
        match self.named <= 64 * MAX_COLUMNS {
            true => self.columns.add(columns),
            false => self.unclear = true,
        }
    }

    /// Keeps the columns of one entry that shows. A sound file has no more entries than columns.
    pub(super) fn show_columns(&mut self, columns: std::ops::Range<u32>) {
        let known = !columns.is_empty() && columns.end <= MAX_COLUMNS;
        if known && self.open.len() < MAX_COLUMNS as usize {
            self.open.push(columns);
        }
    }

    /// Hides each column without an entry that shows, in a sheet whose usual width is none.
    pub(super) fn hide_other_columns(&mut self) {
        let mut open = Columns::default();
        self.open.drain(..).for_each(|columns| open.add(columns));
        self.columns.join(&open.others());
    }

    /// Takes in what a cell of the usual form says. `row` is the number of the row that it stands in,
    /// `closed` says whether that is hidden, and `before` are the letters of the cell before it.
    fn cell(&mut self, cell: &usual::Cell<'_>, row: u32, closed: bool, before: &mut u32) {
        self.uses_strings |= cell.kind == Kind::Shared;
        match cell.formula.as_ref().map(|formula| &formula.group) {
            Some(Group::Array(Some(area))) => _ = self.arrays.insert(area.start, area.end),
            Some(Group::Table) => self.data_tables += 1,
            _ => (),
        }
        if let Some((own, column)) = cell.place {
            self.disordered |= cell.letters <= *before;
            *before = cell.letters;
            // A hidden row hides its cells, also one that says it stands in another row.
            if closed && own + 1 != row {
                self.rows.insert(own);
            }
            if !closed {
                let filled = cell.value.is_some_and(|text| !text.is_empty());
                self.frames.cell((own, column), cell.style, filled);
            }
            if row > 0
                && let Some(id) = cell.rich.and_then(|id| id.parse().ok())
            {
                self.rich.push((id, row - 1, column));
            }
        }
    }
    /// Hidden rows and hidden columns, each in ascending order.
    pub fn sorted(&self) -> [Vec<u32>; 2] {
        let mut rows: Vec<_> = self.rows.iter().copied().collect();
        rows.sort_unstable();
        [rows, self.columns.iter().collect()]
    }
    /// The row behind the absent ones that this one is among.
    fn absent(&self, row: u32) -> Option<u32> {
        let next = self.absent.partition_point(|&(_, end)| end <= row);
        let &(from, end) = self.absent.get(next)?;
        (from <= row).then_some(end)
    }
    pub fn contains(&self, row: u32, col: u32) -> bool {
        self.away(row) || self.columns.contains(col)
    }

    /// Whether a row is hidden, or nothing tells that it is not.
    fn away(&self, row: u32) -> bool {
        self.unclear || self.rows.contains(&row) || self.end.is_some_and(|end| row >= end)
    }
    /// The merged areas of the sheet, and the number of those whose place cannot be read. Nothing
    /// when the part after the cells was too long to keep.
    pub fn merges(&self) -> Result<Option<(Vec<Dimensions>, usize)>> {
        match self.cut {
            true => Ok(None),
            false => merged(&self.rest).map(Some),
        }
    }
    /// Whether the sheet is protected, so that its cells can keep their formulas to themselves.
    pub fn protected(&self) -> bool {
        // Where the part after the cells is too long to keep, nothing says that it is not.
        let on = |value: &str| matches!(value, "1" | "true");
        self.cut
            || self.unfinished
            || attribute(&self.rest, "sheetProtection", "sheet").is_some_and(on)
    }
    /// What hides text boxes, other shapes and controls.
    pub fn folds(&self) -> Folds {
        self.stretches(self.objects == Objects::None)
    }
    /// What hides pictures and charts.
    pub fn folds_of_pictures(&self) -> Folds {
        self.stretches(self.objects != Objects::All)
    }
    /// The hidden rows and the hidden columns as stretches.
    fn stretches(&self, all: bool) -> Folds {
        let lines = self.sorted().map(|lines| {
            let mut stretches: Vec<[u32; 2]> = Vec::new();
            for line in lines {
                match stretches.last_mut() {
                    Some(stretch) if stretch[1] + 1 == line => stretch[1] = line,
                    _ => stretches.push([line, line]),
                }
            }
            stretches
        });
        let mut lines = lines;
        if let Some(end) = self.end {
            lines[0].push([end, u32::MAX]);
        }
        Folds {
            all,
            lines,
            unclear: self.unclear,
        }
    }
}

/// What a sheet hides, to be asked about each object above its cells.
pub(crate) struct Folds {
    /// The workbook shows no object of this kind.
    all: bool,
    lines: [Vec<[u32; 2]>; 2],
    unclear: bool,
}
impl Folds {
    /// Whether nothing is to be seen of an object. One that moves and sizes with its cells comes
    /// with their rows and columns.
    pub fn hide(&self, cells: Option<([u32; 2], [u32; 2])>) -> bool {
        self.all || cells.is_some_and(|(rows, columns)| self.cover(rows, columns))
    }
    /// Whether every row, or every column, of a stretch of cells is hidden, or
    /// may be: a sheet that does not say what it hides tells no cell.
    fn cover(&self, rows: [u32; 2], columns: [u32; 2]) -> bool {
        let mut pairs = self.lines.iter().zip([rows, columns]);
        self.unclear
            || pairs.any(|(stretches, [first, last])| {
                let next = stretches.partition_point(|stretch| stretch[1] < first);
                let hidden = stretches.get(next);
                first <= last && hidden.is_some_and(|&[from, to]| from <= first && last <= to)
            })
    }
}
impl super::bands::Hiding for Hidden {
    fn row(&self, row: u32) -> bool {
        self.away(row) || self.absent(row).is_some()
    }
    fn column(&self, column: u32) -> bool {
        self.unclear || self.columns.contains(column)
    }
    fn behind(&self, row: u32) -> u32 {
        match self.unclear || self.end.is_some_and(|end| row >= end) {
            true => u32::MAX,
            false => self.absent(row).unwrap_or(row + 1),
        }
    }
    fn low(&self, row: u32) -> Option<f32> {
        self.low.get(&row).copied()
    }
    fn narrow(&self, column: u32) -> Option<f32> {
        self.narrow.get(&column).copied()
    }
    fn lines(&self, row: u32, columns: &[u32]) -> usize {
        self.frames.lines(row, columns)
    }
}

/// What an attribute says, if it is a truth value as the file formats write them.
pub(crate) fn truth(value: &str) -> Option<bool> {
    let is = |words: [&str; 3]| {
        let mut words = words.iter();
        words.any(|word| value.trim().eq_ignore_ascii_case(word))
    };
    match is(["1", "true", "on"]) {
        false if is(["0", "false", "off"]) => Some(false),
        true => Some(true),
        false => None,
    }
}

/// Whether the value of an attribute `hidden` hides. One that is no truth value does, for nothing
/// says that the thing shows.
pub(crate) fn flagged(value: &str) -> bool {
    truth(value) != Some(false)
}

/// Whether a sheet in this state is hidden. A state that no workbook has counts as hidden too.
pub(crate) fn away(state: Option<&str>) -> bool {
    // Some programs write `show`. An empty state says nothing, and Excel shows the sheet.
    !matches!(state.map(str::trim), None | Some("visible" | "show" | ""))
}

/// Whether a drawing object is hidden itself, and with it what it holds. One with a style that is
/// too long to read counts as hidden.
fn hides_itself(shape: Node<'_, '_>) -> bool {
    const STYLE: usize = 4096;
    // The properties come first. Comments before them are not passed over without end.
    fn first<'a, 'i>(node: Node<'a, 'i>) -> Option<Node<'a, 'i>> {
        node.children().take(16).find(|n| n.is_element())
    }
    let own = first(shape).filter(|n| n.tag_name().name().starts_with("nv"));
    let own = own.and_then(first).and_then(|n| n.attribute("hidden"));
    // VML says it in a style, such as `position:absolute;visibility:hidden`.
    let style = shape.attribute("style").unwrap_or("");
    own.is_some_and(flagged)
        || style.len() > STYLE
        || style.split(';').any(|rule| {
            rule.split_once(':').is_some_and(|(key, value)| {
                key.trim().eq_ignore_ascii_case("visibility")
                    && value.trim().eq_ignore_ascii_case("hidden")
            })
        })
}

/// Whether the author hid a drawing object, or a group around it. One that is nested too deep to
/// look at all groups around it counts as hidden.
pub(crate) fn hides(node: Node<'_, '_>) -> bool {
    let mut around = node.ancestors();
    around.by_ref().take(NESTING).any(hides_itself) || around.next().is_some()
}

/// What hides a drawing object, so that a hidden group counts once whatever it holds: the outermost
/// object that is hidden itself. `anchor` is the place on the sheet that holds the object. It
/// answers where its cells are `folded` away, and for an object that is nested too deep to tell.
pub(crate) fn hider<'a, 'i>(
    node: Node<'a, 'i>,
    anchor: Node<'a, 'i>,
    folded: bool,
) -> Option<Node<'a, 'i>> {
    if !folded && !hides(node) {
        return None;
    }
    let around = node.ancestors().take_while(|n| *n != anchor && !folded);
    let outer = around.take(NESTING).filter(|n| hides_itself(*n)).last();
    Some(outer.unwrap_or(anchor))
}

/// The value of an attribute of the first tag with this name.
pub(crate) fn attribute<'a>(xml: &'a str, tag: &str, key: &str) -> Option<&'a str> {
    let mut from = 0;
    loop {
        let at = from + xml[from..].find(tag)?;
        from = at + tag.len();
        let opens = xml[..at].ends_with('<') || xml[..at].ends_with(':');
        if opens && xml[from..].starts_with([' ', '/', '>', '\n', '\r', '\t']) {
            let inside = &xml[from..from + xml[from..].find('>')?];
            return inside.match_indices(key).find_map(|(at, _)| {
                let value = inside[at + key.len()..].trim_start().strip_prefix('=')?;
                let value = value.trim_start();
                let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''))?;
                let own = inside[..at].ends_with(|c: char| c.is_ascii_whitespace());
                own.then(|| value[1..].split(quote).next()).flatten()
            });
        }
    }
}

/// A name without its prefix. Names are too short for a search that has to be set up.
pub(crate) fn local(name: &str) -> &str {
    let prefix = name.bytes().position(|b| b == b':');
    prefix.map_or(name, |prefix| &name[prefix + 1..])
}

/// The attributes of a tag as they stand in the file, up to one that is malformed. Those of the XML
/// reader compare each one with all before it, which takes longer than the rest of a scan.
pub(crate) struct Raw<'a>(&'a str);

impl<'a> Raw<'a> {
    pub fn of(tag: &'a BytesStart<'_>) -> Self {
        Self(tag.attributes_raw())
    }
}

impl<'a> Iterator for Raw<'a> {
    type Item = (&'a str, &'a str);

    fn next(&mut self) -> Option<Self::Item> {
        let bytes = self.0.as_bytes();
        // Most cell attributes have one ASCII letter, with no spaces
        // around the equals sign. Keep the general spelling below.
        if let [b' ', b'a'..=b'z', b'=', b'"', rest @ ..] = bytes {
            let close = 4 + rest.iter().position(|&b| b == b'"')?;
            let pair = (&self.0[1..2], &self.0[4..close]);
            self.0 = &self.0[close + 1..];
            return Some(pair);
        }
        let start = bytes.iter().position(|b| !b.is_ascii_whitespace())?;
        let equals = start + bytes[start..].iter().position(|&b| b == b'=')?;
        let space = bytes[equals + 1..].iter();
        let open = equals + 1 + space.take_while(|b| b.is_ascii_whitespace()).count();
        let quote = *bytes.get(open).filter(|b| matches!(b, b'"' | b'\''))?;
        let close = open + 1 + bytes[open + 1..].iter().position(|&b| b == quote)?;
        let found = (
            self.0[start..equals].trim_ascii_end(),
            &self.0[open + 1..close],
        );
        self.0 = &self.0[close + 1..];
        Some(found)
    }
}

/// What the tag of a row or a column says.
#[derive(Default)]
pub(crate) struct Line<'a> {
    /// The number of the row, or of the first column, and that of the last column.
    first: Option<&'a str>,
    last: Option<&'a str>,
    /// It does not show: the file marks it as hidden, or gives it no height or no width, which is
    /// the same to Excel.
    pub closed: bool,
    /// The mark is no truth value.
    guessed: bool,
    /// Its height or width, if that is small.
    size: Option<f32>,
}

impl<'a> Line<'a> {
    /// The number of a row. Without one, it is the next row.
    pub fn number(&self) -> Option<u32> {
        // Where a number is none, the copy without damage loses the whole tag of the row.
        let text = self.first.filter(|text| digits(text));
        text.and_then(|text| text.parse().ok())
    }

    pub fn of(tag: &'a BytesStart<'_>) -> Result<Self> {
        let mut line = Self::default();
        let mut raw = Raw::of(tag);
        for (key, value) in &mut raw {
            match key {
                "r" | "min" => line.first = Some(value),
                "max" => line.last = Some(value),
                // An empty flag says nothing, and a line without a flag shows.
                "hidden" if !value.trim().is_empty() => {
                    line.closed |= flagged(value);
                    line.guessed |= truth(value).is_none();
                }
                // Few sizes are small ones, with a single digit before the point.
                "ht" | "width"
                    if matches!(
                        value.trim_start().as_bytes(),
                        [b'0' | b'.' | b'-' | b'+', ..] | [_] | [_, b'.', ..]
                    ) =>
                {
                    let size: Option<f64> = value.parse().ok();
                    line.closed |= size == Some(0.0);
                    line.size = size.map(|size| size as f32).filter(|size| *size > 0.0);
                }
                _ => (),
            }
        }
        match raw.0.trim_ascii().is_empty() {
            true => Ok(line),
            // It could have been the mark.
            false => Err(invalid("a malformed attribute of a row or column")),
        }
    }
}

/// The attributes of a cell that its reader looks at.
#[derive(Default)]
struct Marks<'a> {
    place: Option<&'a str>,
    kind: Option<&'a str>,
    style: Option<&'a str>,
    rich: Option<&'a str>,
}

impl<'a> Marks<'a> {
    fn of(tag: &'a BytesStart<'_>, malformed: &mut bool) -> Self {
        let mut marks = Self::default();
        let mut attrs = Raw::of(tag);
        for (key, value) in &mut attrs {
            match key {
                "r" => marks.place = Some(value),
                "t" => marks.kind = Some(value),
                "s" => marks.style = Some(value),
                "vm" => marks.rich = Some(value),
                _ => (),
            }
        }
        *malformed |= !attrs.0.trim_ascii().is_empty();
        marks
    }
}

/// The letters of the place of a cell as a number. It grows to the right.
fn letters(place: &str) -> u32 {
    match *place.as_bytes() {
        [a, b, c, ..] if b.is_ascii_alphabetic() && c.is_ascii_alphabetic() => {
            u32::from_be_bytes([0, a, b, c])
        }
        [a, b, ..] if b.is_ascii_alphabetic() => u32::from_be_bytes([0, 0, a, b]),
        [a, ..] => a.into(),
        [] => 0,
    }
}

/// A number without a sign, as the places of texts and formats are written.
pub(crate) fn digits(text: &str) -> bool {
    !text.is_empty() && text.len() < 19 && text.bytes().all(|b| b.is_ascii_digit())
}

/// The value of the cell that is read now. The reader of the cells takes some for others without a
/// word. The place of a shared text that is no number becomes that of the first text, which can
/// stand on a hidden sheet. Of a value in pieces it takes the first one, and what comes behind a
/// value takes it away.
#[derive(Default)]
struct Value {
    /// The place of a shared text.
    shared: bool,
    /// A text of its own, which can have several pieces.
    text: bool,
    /// The text stands in an element `is`, and `v` only repeats it.
    inline: bool,
    open: bool,
    done: bool,
}

impl Value {
    fn of(kind: Option<&str>) -> Self {
        Self {
            shared: kind == Some("s"),
            text: !matches!(kind, None | Some("n" | "s" | "b")),
            inline: matches!(kind, Some("inlineStr" | "is")),
            ..Self::default()
        }
    }

    /// What is known behind a cell of the usual form.
    fn behind(cell: &usual::Cell<'_>) -> Self {
        let inline = matches!(cell.kind, Kind::Inline(_));
        Self {
            shared: cell.kind == Kind::Shared,
            text: inline || matches!(cell.kind, Kind::Text | Kind::Error),
            inline,
            open: false,
            done: cell.value.is_some_and(|text| inline || !text.is_empty()),
        }
    }

    /// Whether the reader goes wrong at this element.
    fn element(&mut self, name: &str, empty: bool) -> bool {
        if self.open {
            return !self.inline;
        }
        let behind = self.done;
        match name {
            "v" => self.open = !empty,
            "is" => self.done = true,
            "f" => (),
            _ => return false,
        }
        behind
    }

    /// Whether the reader goes wrong at what stands inside of the value.
    fn inside(&mut self, event: &Event<'_>) -> bool {
        match event {
            _ if self.inline => false,
            Event::Text(text) => {
                self.done = true;
                self.shared && !digits(text.trim_ascii())
            }
            Event::CData(_) => true,
            _ => !self.text,
        }
    }
}

/// What makes the reader of the cells keep the blanks at both ends of a text.
const SPACE: &str = " xml:space=\"preserve\"";

/// Follows rich text, an `<is>` or `<si>` with `<r>` runs. The reader of the cells joins the texts of
/// the runs and tells nothing of their looks, so that `10³` would read `103`. It also trims a `<t>`
/// without the attribute `xml:space`, which glues the words of two runs where a writer left it out.
/// Both are put right in the private copy that it gets.
struct RichText {
    container: &'static str,
    in_item: bool,
    item_depth: u32,
    runs: u32,
    in_run: bool,
    run_depth: u32,
    /// How the run at hand is set, which it says in front of its text.
    script: Option<Script>,
    in_text: bool,
    /// The end of the start tag of the text at hand.
    text_start: Option<usize>,
    spaced: bool,
    first_ws: Option<bool>,
    last_ws: bool,
    /// Whether the text at hand has more than blanks.
    speaks: bool,
    item_needs: bool,
    item_inserts: Vec<(usize, &'static str)>,
    /// What to add to the part, in the order of the places.
    inserts: Vec<(usize, &'static str)>,
    found: bool,
}

impl RichText {
    fn new(container: &'static str) -> Self {
        Self {
            container,
            in_item: false,
            item_depth: 0,
            runs: 0,
            in_run: false,
            run_depth: 0,
            script: None,
            in_text: false,
            text_start: None,
            spaced: false,
            first_ws: None,
            last_ws: false,
            speaks: false,
            item_needs: false,
            item_inserts: Vec::new(),
            inserts: Vec::new(),
            found: false,
        }
    }

    fn start(&mut self, name: &str, empty: bool, tag: &BytesStart<'_>, tag_end: Option<usize>) {
        if !self.in_item {
            if !empty && name == self.container {
                self.in_item = true;
                self.item_depth = 0;
                self.runs = 0;
                self.in_run = false;
                self.run_depth = 0;
                self.in_text = false;
                self.item_needs = false;
                self.item_inserts.clear();
            }
            return;
        }
        if !self.in_run {
            if self.item_depth == 0 && name == "r" {
                self.runs = self.runs.saturating_add(1);
                self.script = None;
                if !empty {
                    self.in_run = true;
                    self.run_depth = 0;
                }
            } else if !empty {
                self.item_depth += 1;
            }
            return;
        }
        if self.run_depth == 1 && !self.in_text && name == "vertAlign" {
            let value = tag.try_get_attribute("val").ok().flatten();
            self.script = value.and_then(|value| Script::named(value.value.as_ref()));
        }
        if !empty {
            self.run_depth += 1;
            if self.run_depth == 1 && name == "t" {
                self.spaced = tag.try_get_attribute("xml:space").ok().flatten().is_some();
                self.in_text = true;
                self.text_start = tag_end;
                self.first_ws = None;
                self.last_ws = false;
                self.speaks = false;
            }
        }
    }

    fn note_slice(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let first = text.as_bytes()[0].is_ascii_whitespace();
        let last = text.as_bytes()[text.len() - 1].is_ascii_whitespace();
        self.first_ws.get_or_insert(first);
        self.last_ws = last;
        self.speaks = self.speaks || !text.trim().is_empty();
    }

    fn content(&mut self, event: &Event<'_>) {
        if !self.in_text {
            return;
        }
        match event {
            Event::Text(text) => self.note_slice(text.as_ref()),
            Event::CData(text) => self.note_slice(text.as_ref()),
            Event::GeneralRef(name) => {
                if let Ok(decoded) = quick_xml::escape::unescape(&format!("&{};", name.as_ref())) {
                    self.note_slice(&decoded);
                }
            }
            _ => (),
        }
    }

    /// `at` is where the end tag begins.
    fn end(&mut self, name: &str, at: usize) {
        if !self.in_item {
            return;
        }
        if self.in_run {
            if self.run_depth == 0 {
                if name == "r" {
                    self.in_run = false;
                    self.in_text = false;
                }
                return;
            }
            if self.in_text && self.run_depth == 1 && name == "t" {
                self.text_ends(at);
                self.in_text = false;
            }
            self.run_depth -= 1;
            return;
        }
        if self.item_depth > 0 {
            self.item_depth -= 1;
            return;
        }
        if name == self.container {
            // One run alone has no word beside it that a blank could keep apart.
            let spaces = self.runs >= 2 && self.item_needs;
            self.found |= spaces;
            let own = self.item_inserts.drain(..);
            (self.inserts).extend(own.filter(|(_, text)| spaces || *text != SPACE));
            self.in_item = false;
        }
    }

    fn text_ends(&mut self, at: usize) {
        if !self.spaced && (self.first_ws == Some(true) || self.last_ws) {
            self.item_needs = true;
            let place = self.text_start.map(|start| (start, SPACE));
            self.item_inserts.extend(place);
        }
        // A cell with a raised blank and nothing else stays empty.
        if let Some(script) = self.script.filter(|_| self.speaks) {
            self.found = true;
            if let Some(start) = self.text_start {
                let [open, close] = script.marks();
                self.item_inserts.extend([(start + 1, open), (at, close)]);
            }
        }
    }
}

fn shared_has_rich_text<R: Read + Seek>(archive: &mut ZipArchive<R>, part: &str) -> bool {
    let Ok(file) = archive.by_name(part) else {
        return false;
    };
    let size = file.size();
    if size > crate::tree::allowed(file.compressed_size()) {
        return false;
    }
    let mut raw = Vec::new();
    if file
        .take(size.saturating_add(1))
        .read_to_end(&mut raw)
        .is_err()
        || raw.len() as u64 != size
        || crate::office::encoding::needs_conversion(&raw)
    {
        return false;
    }
    let has_run_tag = memchr::memmem::find(&raw, b"<r>").is_some()
        || memchr::memmem::find(&raw, b"<r ").is_some()
        || memchr::memmem::find(&raw, b":r>").is_some()
        || memchr::memmem::find(&raw, b":r ").is_some();
    if !has_run_tag {
        return false;
    }
    let mut xml = Reader::from_reader(raw.as_slice());
    let mut buf = Vec::new();
    let mut rich = RichText::new("si");
    loop {
        buf.clear();
        match xml.read_event_into(&mut buf) {
            Ok(Event::Start(tag)) => rich.start(local(tag.name().as_ref()), false, &tag, None),
            Ok(Event::Empty(tag)) => rich.start(local(tag.name().as_ref()), true, &tag, None),
            Ok(Event::End(tag)) => rich.end(local(tag.name().as_ref()), 0),
            Ok(Event::Eof) | Err(_) => return rich.found,
            Ok(event) => rich.content(&event),
        }
        if rich.found {
            return true;
        }
    }
}

/// The part with marks around the raised and lowered text of its runs, and with the attribute that
/// keeps the blanks between them.
fn with_rich_text(xml: String, container: &'static str) -> Result<String> {
    let mut reader = Reader::from_str(&xml);
    let mut rich = RichText::new(container);
    loop {
        let at = reader.buffer_position() as usize;
        match reader.read_event().map_err(invalid)? {
            Event::Start(tag) => {
                let end = (reader.buffer_position() as usize).checked_sub(1);
                rich.start(local(tag.name().as_ref()), false, &tag, end);
            }
            Event::Empty(tag) => rich.start(local(tag.name().as_ref()), true, &tag, None),
            Event::End(tag) => rich.end(local(tag.name().as_ref()), at),
            Event::Eof => break,
            event => rich.content(&event),
        }
    }
    if rich.inserts.is_empty() {
        return Ok(xml);
    }
    let more: usize = rich.inserts.iter().map(|(_, text)| text.len()).sum();
    let mut out = String::with_capacity(xml.len() + more);
    let mut pos = 0;
    for (at, text) in rich.inserts {
        let fits = text != SPACE || xml.as_bytes().get(at) == Some(&b'>');
        if at >= pos && fits {
            out.push_str(&xml[pos..at]);
            out.push_str(text);
            pos = at;
        }
    }
    out.push_str(&xml[pos..]);
    Ok(out)
}

pub(crate) fn scan(input: impl Read) -> Result<Hidden> {
    let mut input = Window::new(input);
    let head = input.fill_buf()?;
    if crate::office::encoding::needs_conversion(head) {
        return Err(invalid("worksheet requires XML decoding"));
    }
    // The XML reader does not count the mark of the encoding.
    let mark = [0, 3][usize::from(head.starts_with(b"\xef\xbb\xbf"))];
    let mut xml = Reader::from_reader(input);
    let mut buf = Vec::new();
    let mut hidden = Hidden::default();
    let mut row = 0u32;
    // The letters of the last column in this row, as a number.
    let mut before = 0u32;
    let mut inside = false;
    let mut folded = false;
    // A column without an entry of its own has the usual width, and that is none.
    let mut bare = false;
    let mut value = Value::default();
    // The cell that has begun, unless its row is hidden: its place and its style.
    let mut begun = None;
    let mut rich = RichText::new("is");
    let mut sheet_data = false;
    // Where the cells begin, with the prefix of all names.
    let mut cells: Option<(usize, String)> = None;
    // Whether everything behind that has the usual form, which is so up to `known`.
    let (mut usual, mut known) = (true, 0);
    let mut placed = true;
    let mut behind_tag = false;
    loop {
        // Between two tags stands no cell that has begun.
        if behind_tag
            && !value.open
            && !rich.in_item
            && let Some((_, prefix)) = &cells
        {
            let prefix = prefix.as_bytes();
            let mut next = |seen: &[u8]| -> std::result::Result<usize, Miss> {
                let cell = usual::cell(seen, prefix)?;
                hidden.cell(&cell, row, inside, &mut before);
                placed &= cell.place.is_some();
                value = Value::behind(&cell);
                Ok(cell.size)
            };
            while let Some(size) = xml.get_mut().look(&mut next) {
                xml.stream().consume(size);
            }
            let tag = xml.get_mut().look(|seen| usual::between(seen, prefix));
            known = xml.buffer_position() as usize + tag.map_or(0, |(_, size)| size);
        }
        buf.clear();
        let start = xml.buffer_position() as usize;
        let event = xml.read_event_into(&mut buf).map_err(invalid)?;
        behind_tag = matches!(event, Event::Start(_) | Event::Empty(_) | Event::End(_));
        usual &= start < known;
        let (tag, empty) = match event {
            Event::Start(tag) => (tag, false),
            // A sheet without a cell.
            Event::Empty(tag) if local(tag.name().as_ref()) == "sheetData" => {
                sheet_data = true;
                break;
            }
            Event::Empty(tag) => (tag, true),
            Event::End(_) if value.open => {
                value.open = false;
                continue;
            }
            Event::End(tag) if local(tag.name().as_ref()) == "sheetData" => {
                sheet_data = true;
                break;
            }
            Event::End(tag) => {
                let name = tag.name();
                let kind = local(name.as_ref());
                if rich.in_item {
                    rich.end(kind, start);
                }
                if kind == "c"
                    && let Some((place, style)) = begun.take()
                {
                    hidden.frames.cell(place, style, value.done);
                }
                continue;
            }
            Event::Eof => break,
            event => {
                if let Event::PI(mark) = &event
                    && let Some(next) = crate::long_sheets::end(mark)
                {
                    let end = next.parse().map_or(row, |next: u32| next.max(1) - 1);
                    // Behind the end there can be rows that belong above it, so no row is told then.
                    hidden.end = Some(if hidden.disordered { 0 } else { end });
                    continue;
                }
                if rich.in_text {
                    rich.content(&event);
                }
                hidden.odd |= value.open && value.inside(&event);
                continue;
            }
        };
        let name = tag.name();
        let kind = local(name.as_ref());
        if rich.in_item || kind == "is" {
            rich.start(kind, empty, &tag, None);
        }
        match kind {
            "f" => {
                hidden.odd |= value.element("f", empty);
                if let Some(kind) = tag.try_get_attribute("t").map_err(invalid)? {
                    match kind.value.as_ref() {
                        "array" => {
                            let reference = tag.try_get_attribute("ref").map_err(invalid)?;
                            if let Some(area) = reference.and_then(|a| area(&a.value)) {
                                hidden.arrays.insert(area.start, area.end);
                            }
                        }
                        "dataTable" => hidden.data_tables += 1,
                        _ => (),
                    }
                }
            }
            "c" => {
                let marks = Marks::of(&tag, &mut hidden.unfinished);
                hidden.uses_strings |= marks.kind == Some("s");
                value = Value::of(marks.kind);
                hidden.vague |= !empty && marks.style.is_some_and(|style| !digits(style));
                if let Some(place) = marks.place {
                    let column = letters(place);
                    hidden.disordered |= column <= before;
                    before = column;
                }
                let place = marks.place.and_then(position);
                // A hidden row hides its cells, also one that says it stands in another row.
                if inside
                    && let Some((own, _)) = place
                    && own + 1 != row
                {
                    hidden.rows.insert(own);
                }
                let style = marks.style.and_then(|style| style.parse().ok());
                begun = place.filter(|_| !inside).map(|place| (place, style));
                if empty && let Some((place, style)) = begun.take() {
                    hidden.frames.cell(place, style, false);
                }
                if let Some(id) = marks.rich.and_then(|id| id.parse().ok())
                    && let Some(reference) = marks.place
                {
                    let col = reference
                        .bytes()
                        .take_while(u8::is_ascii_alphabetic)
                        .take(4)
                        .fold(0u32, |acc, b| {
                            acc * 26 + u32::from(b.to_ascii_uppercase() - b'A' + 1)
                        });
                    if col > 0 && row > 0 {
                        hidden.rich.push((id, row - 1, col - 1));
                    }
                }
            }
            name @ ("row" | "col") => {
                let line = Line::of(&tag)?;
                // Where a number is none, the copy without damage loses the whole tag of the row.
                let number = |text: Option<&str>| {
                    let text = text.filter(|text| digits(text));
                    text.and_then(|text| text.parse().ok())
                };
                let first = number(line.first);
                let is_row = name == "row";
                if is_row {
                    let above = row;
                    row = first.unwrap_or(row.saturating_add(1));
                    before = 0;
                    if row <= above {
                        hidden.disordered = true;
                        // Which ones are absent is not known then.
                        folded = false;
                        hidden.absent.clear();
                    } else if folded && row > above + 1 {
                        hidden.absent.push((above, row - 1));
                    }
                }
                inside = is_row && line.closed;
                hidden.guessed |= line.guessed;
                if inside {
                    let known = line.first.is_none() || first.is_some();
                    match known && (1..=1_048_576).contains(&row) {
                        true => _ = hidden.rows.insert(row - 1),
                        false => hidden.unclear = true,
                    }
                } else if line.closed {
                    match (first, number(line.last)) {
                        (Some(min), Some(max)) if 1 <= min && min <= max && max <= 16384 => {
                            hidden.hide_columns(min - 1..max);
                        }
                        _ => hidden.unclear = true,
                    }
                } else if !is_row || line.size.is_some() {
                    let room = MAX_COLUMNS as usize - hidden.narrow.len();
                    match (first, number(line.last)) {
                        _ if is_row => {
                            if let Some(size) = line.size.filter(|size| *size < LINE && row > 0) {
                                hidden.low.insert(row - 1, size);
                            }
                        }
                        (Some(min), Some(max)) if min <= max => {
                            let columns = min.max(1) - 1..max.min(MAX_COLUMNS);
                            let points = line.size.map(|size| size * DIGIT);
                            if let Some(points) = points.filter(|points| *points < LINE) {
                                let columns = columns.clone().take(room);
                                hidden.narrow.extend(columns.map(|c| (c, points)));
                            }
                            hidden.show_columns(columns);
                        }
                        _ => (),
                    }
                }
            }
            // Then a row or a column without an entry of its own does not show.
            "sheetFormatPr" => {
                let zero = tag.try_get_attribute("zeroHeight").map_err(invalid)?;
                folded = zero.is_some_and(|a| truth(&a.value) == Some(true));
                let width = tag.try_get_attribute("defaultColWidth").map_err(invalid)?;
                bare = width.is_some_and(|a| a.value.trim().parse::<f64>() == Ok(0.0));
            }
            // The bounds of a sheet are a hint. Each cell says itself where it stands, so bounds
            // that cannot be read, such as `A:C` or none at all, cost nothing.
            "dimension" => {
                let place = tag.try_get_attribute("ref").map_err(invalid)?;
                if place.is_none_or(|place| !plain(&place.value)) {
                    hidden.dimension = Some(start..xml.buffer_position() as usize);
                }
            }
            "sheetPr" => {
                hidden.code_name = tag
                    .try_get_attribute("codeName")
                    .map_err(invalid)?
                    .map(|a| a.value.into_owned());
            }
            "pane"
                if tag
                    .try_get_attribute("state")
                    .map_err(invalid)?
                    .is_some_and(|a| a.value.starts_with("frozen")) =>
            {
                hidden.frozen = tag
                    .try_get_attribute("ySplit")
                    .map_err(invalid)?
                    .and_then(|a| a.value.parse::<f64>().ok())
                    .map_or(0, |rows| rows.clamp(0.0, 1_048_576.0) as u32);
            }
            name => {
                hidden.odd |= value.element(name, empty);
                if name == "sheetData" && cells.is_none() {
                    let begin = xml.buffer_position() as usize + mark;
                    let name = tag.name();
                    let prefix = usual::prefix(name.as_ref());
                    cells = prefix.map(|prefix| (begin, prefix.to_owned()));
                    usual = true;
                }
            }
        }
    }
    if bare {
        hidden.hide_other_columns();
    }
    hidden.open = Vec::new();
    hidden.frames.end_row();
    let end = xml.buffer_position() as usize + mark;
    hidden.cells = cells.map(|(begin, prefix)| Usual {
        span: begin..end,
        prefix,
        placed,
    });
    hidden.cells.take_if(|_| !(usual && sheet_data));
    hidden.odd |= hidden.vague;
    hidden.rich_text = rich.found;
    // Nothing after the cells hides a row or a column.
    let (mut rest, more) = (Vec::new(), REST as u64 + 1);
    xml.into_inner().take(more).read_to_end(&mut rest)?;
    hidden.rest = String::from_utf8(rest)
        .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned());
    if sheet_data && hidden.rest.len() <= REST {
        hidden.unfinished |= !worksheet_end(&hidden.rest);
    }
    Ok(hidden)
}

// The value reader stops at sheetData. Notes, rules and merged areas
// follow it. A literal closing tag in a comment does not close the root.
fn worksheet_end(rest: &str) -> bool {
    let mut xml = Reader::from_str(rest);
    xml.config_mut().allow_unmatched_ends = true;
    let mut depth = 0usize;
    let mut closed = false;
    loop {
        match xml.read_event() {
            Ok(Event::Comment(_) | Event::PI(_)) => (),
            Ok(Event::Text(text)) if text.trim_ascii().is_empty() => (),
            Ok(Event::Eof) => return closed,
            Err(_) => return false,
            _ if closed => return false,
            Ok(Event::End(tag)) if depth == 0 => {
                if tag.local_name().as_ref() != "worksheet" {
                    return false;
                }
                closed = true;
            }
            Ok(Event::End(_)) => depth -= 1,
            Ok(ref event @ (Event::Start(ref tag) | Event::Empty(ref tag))) => {
                if tag.name().as_ref().contains(['<', '&'])
                    || tag
                        .attributes()
                        .with_checks(false)
                        .any(|a| a.is_err() || a.is_ok_and(|a| a.value.contains('<')))
                {
                    return false;
                }
                depth += usize::from(matches!(event, Event::Start(_)));
            }
            _ => (),
        }
    }
}

/// The merged areas in the text behind the cells of a sheet, and the number of those whose place
/// cannot be read. Excel opens a sheet without such an area.
pub(super) fn merged(rest: &str) -> Result<(Vec<Dimensions>, usize)> {
    let (mut merges, mut lost) = (Vec::new(), 0);
    if !rest.contains("mergeCell") {
        return Ok((merges, lost));
    }
    let mut xml = Reader::from_str(rest);
    // The text begins behind the end of the cells and goes on to the end of the part.
    xml.config_mut().allow_unmatched_ends = true;
    loop {
        match xml.read_event().map_err(invalid)? {
            Event::Start(tag) | Event::Empty(tag) if tag.local_name().as_ref() == "mergeCell" => {
                let place = tag.try_get_attribute("ref").map_err(invalid)?;
                match place.and_then(|place| area(&place.value)) {
                    Some(area) => merges.push(area),
                    None => lost += 1,
                }
            }
            Event::End(tag) if tag.local_name().as_ref() == "mergeCells" => break,
            Event::Eof => break,
            _ => (),
        }
    }
    Ok((merges, lost))
}

/// Whether the reader of the cells knows this area. It takes no `$` and no spaces.
pub(crate) fn plain(place: &str) -> bool {
    let known = |b: u8| b.is_ascii_alphanumeric() || b == b':';
    place.bytes().all(known) && area(place).is_some()
}

pub(super) struct WorksheetIndex {
    /// The ordinary cell view need not reopen a package without these parts.
    pub has_project: bool,
    pub may_have_queries: bool,
    pub sheets: HashMap<String, Hidden>,
    pub shared_part: Option<String>,
    /// Visible sheets whose complete stream did not match the directory.
    pub damaged: Vec<String>,
    /// Visible sheets whose cells are those of one before them.
    pub again: Vec<String>,
    /// The list of a workbook in which some sheets have no name of their own.
    pub names: Option<Names>,
    pub repaired: Option<Vec<u8>>,
    /// Whether workbook sheet visibility flags or worksheet dimensions were normalized.
    pub metadata_repaired: bool,
    /// The sheets that the workbook hides.
    pub hidden: usize,
    /// A sheet counts as hidden, because the workbook does not say whether it shows.
    pub guessed: bool,
    /// So it is with the objects above the cells of all sheets.
    pub unsure: bool,
}

/// The list of a workbook with a name of its own for each sheet.
pub(super) struct Names {
    main: String,
    /// The new names of sheets that show.
    new: Vec<String>,
}

impl Names {
    /// The workbook with this list.
    pub fn copy<R: Read + Seek>(&self, zip: ZipArchive<R>) -> Result<Vec<u8>> {
        let as_it_is = |_: &str, part: String| Ok(part);
        rewrite(zip, Some(&self.main), &HashSet::new(), as_it_is)
    }
    pub fn warning(&self) -> Option<String> {
        named_anew(&self.new)
    }
}

fn named_anew(names: &[String]) -> Option<String> {
    let first = names.first()?;
    Some(match names.len() {
        1 => {
            format!("Gave a sheet the name {first}, because the workbook gives it none of its own.")
        }
        n => format!(
            "Gave {n} sheets names such as {first}, because the workbook gives them none of their own."
        ),
    })
}

/// Gives each sheet a name that no other has, by which all passes find what it holds and hides. None
/// is empty. Those that show keep theirs before the hidden ones.
pub(crate) fn tell_apart(mut sheets: Vec<(&mut String, bool)>) {
    // Excel compares names without regard to capitals.
    let taken = sheets.iter().map(|(name, _)| name.to_lowercase());
    let taken: HashSet<_> = taken.collect();
    let mut order: Vec<_> = (0..sheets.len()).collect();
    order.sort_by_key(|&at| !sheets[at].1);
    let mut used = HashSet::new();
    let mut next: HashMap<String, usize> = HashMap::new();
    for at in order {
        let name = &mut *sheets[at].0;
        if name.is_empty() {
            *name = format!("Sheet{}", at + 1);
        } else if used.insert(name.to_lowercase()) {
            continue;
        }
        let base = name.clone();
        let more = next.entry(base.to_lowercase()).or_insert(2);
        while taken.contains(&name.to_lowercase()) || !used.insert(name.to_lowercase()) {
            *name = format!("{base}_{more}");
            *more += 1;
        }
    }
}

/// The same for a reader with a list of its own: the names, and a warning about the new ones.
/// `sheets` are the names and the states in the list.
pub fn sheet_names(sheets: Vec<(String, String)>) -> (Vec<String>, Option<String>) {
    let shows = |state: &String| !away(Some(state));
    let (mut names, states): (Vec<_>, Vec<_>) = sheets.into_iter().unzip();
    let old = names.clone();
    tell_apart(names.iter_mut().zip(states.iter().map(shows)).collect());
    let new = names.iter().zip(&old).zip(&states);
    let new = new.filter(|((new, old), state)| new != old && shows(state));
    let new: Vec<_> = new.map(|((new, _), _)| new.clone()).collect();
    let warning = named_anew(&new);
    (names, warning)
}

/// Count content that the file hides and the reader leaves out, in the
/// metadata field `hidden_content`, by kind: sheets, rows, columns, cells,
/// formulas, slides, shapes, tables, text or characters. It holds counts only,
/// never a name or a value of what is hidden, and it is absent when nothing is.
pub(crate) fn left_out(out: &mut Builder, kind: &str, count: usize) {
    withheld(&mut out.doc, kind, count);
}

/// The same for a document that is written already.
pub(crate) fn withheld(doc: &mut Document, kind: &str, count: usize) {
    if count == 0 {
        return;
    }
    let fields = &mut doc.metadata.fields;
    let field = fields
        .entry("hidden_content".to_owned())
        .or_insert_with(|| serde_json::Value::Object(Default::default()));
    if let serde_json::Value::Object(counts) = field {
        let before = counts.get(kind).and_then(serde_json::Value::as_u64);
        let sum = before.unwrap_or(0).saturating_add(count as u64);
        counts.insert(kind.to_owned(), sum.into());
    }
}

/// A text with others in these places of it.
fn spliced(text: &str, edits: &[(std::ops::Range<usize>, String)]) -> String {
    let (mut all, mut from) = (String::with_capacity(text.len()), 0);
    for (place, new) in edits {
        all.push_str(&text[from..place.start]);
        all.push_str(new);
        from = place.end;
    }
    all + &text[from..]
}

/// The index of a workbook. One whose index is beyond the bounds of a tree is
/// refused: without it, hidden sheets cannot be told apart.
pub(super) fn worksheets(bytes: &[u8]) -> Result<WorksheetIndex> {
    index(ZipArchive::new(Cursor::new(bytes)).map_err(invalid)?)
}

pub(super) fn index<R: Read + Seek>(mut archive: ZipArchive<R>) -> Result<WorksheetIndex> {
    let workbook = crate::tree::text(&mut archive, "xl/workbook.xml")?;
    let rels = crate::tree::text(&mut archive, "xl/_rels/workbook.xml.rels")?;
    if [&workbook, &rels]
        .iter()
        .any(|xml| crate::office::encoding::needs_conversion(xml.as_bytes()))
    {
        return Err(invalid("workbook requires XML decoding"));
    }
    let relations = crate::tree::parse(&rels)?;
    let linked = |kind: &str| {
        relations
            .descendants()
            .any(|rel| rel.attribute("Type").and_then(|s| s.rsplit('/').next()) == Some(kind))
    };
    let has_project = archive.index_for_name("xl/vbaProject.bin").is_some() || linked("vbaProject");
    let may_have_queries = linked("customXml")
        || archive.file_names().flatten().any(|name| {
            let part = name.trim_start_matches('/');
            part.eq_ignore_ascii_case("xl/connections.xml")
                || part
                    .get(..10)
                    .is_some_and(|prefix| prefix.eq_ignore_ascii_case("customXml/"))
        });
    let shared_part = relations.root_element().children().find_map(|rel| {
        if rel.attribute("Type")?.ends_with("/sharedStrings")
            && matches!(rel.attribute("TargetMode"), None | Some("Internal"))
        {
            crate::sheet_media::relative("xl/workbook.xml", rel.attribute("Target")?)
        } else {
            None
        }
    });
    let targets: HashMap<_, _> = relations
        .descendants()
        .filter_map(|rel| {
            if !rel.attribute("Type")?.ends_with("/worksheet") {
                return None;
            }
            Some((rel.attribute("Id")?, rel.attribute("Target")?))
        })
        .collect();
    let mut result = HashMap::new();
    let doc = crate::tree::parse(&workbook)?;
    let (objects, sure) = Objects::of(doc.root_element());
    let mut state_edits = Vec::new();
    let mut dimensions = HashMap::new();
    let mut damaged = Vec::new();
    let (mut hidden, mut kept, mut guessed) = (0, 0, false);
    let sheets: Vec<_> = doc
        .descendants()
        .filter(|n| n.tag_name().name() == "sheet")
        .collect();
    let own = |sheet: &Node| sheet.attribute("name").unwrap_or_default().to_owned();
    let mut names: Vec<_> = sheets.iter().map(own).collect();
    let shows = sheets.iter().map(|sheet| !away(sheet.attribute("state")));
    tell_apart(names.iter_mut().zip(shows).collect());
    let (mut name_edits, mut anew) = (Vec::new(), Vec::new());
    // A part is one sheet, however many entries name it. A small file could name a large one so often
    // that nobody could wait for the end.
    let (mut read, mut again) = (HashSet::new(), Vec::new());
    for (sheet, name) in sheets.into_iter().zip(names) {
        let own = sheet.attribute_node("name");
        let renamed = own.filter(|own| own.value() != name);
        if let Some(own) = renamed {
            let new = quick_xml::escape::escape(&name).into_owned();
            name_edits.push((own.range_value(), new));
        }
        let state = sheet.attribute_node("state");
        let away = away(state.map(|state| state.value()));
        if let Some(state) = state
            && !matches!(state.value(), "visible" | "hidden" | "veryHidden")
        {
            guessed |= away;
            let known = if away { "hidden" } else { "visible" };
            state_edits.push((state.range_value(), known.to_owned()));
        }
        if away {
            hidden += 1;
            continue;
        }
        if own.is_none() {
            return Err(invalid("sheet without name"));
        }
        let Some(id) = crate::office::names::relationship(sheet, "id").filter(|id| !id.is_empty())
        else {
            // Keep its original index. Only the private copy used by
            // the cell reader drops this unlinked declaration.
            continue;
        };
        let Some(path) = targets.get(id) else {
            continue;
        };
        let part = match path.strip_prefix('/') {
            Some(full) => full.to_owned(),
            None => format!("xl/{}", path.trim_start_matches("./")),
        };
        if !read.insert(part.to_ascii_lowercase()) {
            again.push(name);
            continue;
        }
        if renamed.is_some() {
            anew.push(name.clone());
        }
        // ZIP checks the CRC on the read after the last byte. A Take of
        // exactly the declared length reports EOF without that final read,
        // letting a corrupt but syntactically valid number reach the reader.
        let file = archive.by_name(&part).map_err(invalid)?;
        let declared = file.size();
        let mut stream = file.take(declared.saturating_add(1));
        let mut info = match scan(&mut stream).and_then(|info| {
            if stream.limit() > 1 {
                // The tail after the cells may exceed the retained prefix.
                std::io::copy(&mut stream, &mut std::io::sink())?;
            }
            if stream.limit() != 1 {
                return Err(invalid("mismatched worksheet length"));
            }
            Ok(info)
        }) {
            Ok(info) => info,
            Err(doctwill_core::Error::Io(_)) => {
                damaged.push(name);
                continue;
            }
            Err(error) => return Err(error),
        };
        if info.rest.len() > REST - kept {
            (info.rest, info.cut) = (String::new(), true);
        }
        kept += info.rest.len();
        if let Some(span) = info.dimension.take() {
            dimensions.insert(part.clone(), span);
        }
        drop(stream);
        info.has_notes = part
            .rsplit_once('/')
            .map(|(folder, name)| format!("{folder}/_rels/{name}.rels"))
            .filter(|rels_part| crate::sheet_media::find(&archive, rels_part).is_some())
            .is_some_and(
                |rels_part| match crate::tree::text(&mut archive, &rels_part) {
                    Ok(xml) => {
                        let notes = xml.contains("/comments") || xml.contains("/threadedComment");
                        if crate::sheet_links::names_links(&info.rest) {
                            info.relations = xml;
                        }
                        notes
                    }
                    Err(_) => info.cut || info.rest.contains("legacyDrawing"),
                },
            );
        info.part = part;
        info.objects = objects;
        result.insert(name, info);
    }
    if !damaged.is_empty() && result.is_empty() {
        return Err(invalid(
            "no visible worksheet passed its ZIP checksum and length checks",
        ));
    }
    let mut rich_parts: HashSet<String> = result
        .values()
        .filter(|info| info.rich_text)
        .map(|info| info.part.clone())
        .collect();
    if result.values().any(|info| info.uses_strings)
        && let Some(ref shared) = shared_part
        && shared_has_rich_text(&mut archive, shared)
    {
        rich_parts.insert(shared.clone());
    }
    let metadata_repaired = !state_edits.is_empty() || !dimensions.is_empty();
    let repaired = if !metadata_repaired && rich_parts.is_empty() {
        None
    } else {
        let wb_xml = (!state_edits.is_empty()).then(|| spliced(&workbook, &state_edits));
        let shared_name = shared_part.clone();
        let edit = |part: &str, mut xml: String| {
            if let Some(span) = dimensions.get(part) {
                let tag = xml.get(span.clone()).unwrap_or_default();
                let name = tag.trim_start_matches('<');
                let name = &name[..name.find([' ', '\t', '\r', '\n', '/', '>']).unwrap_or(0)];
                if !name.ends_with("dimension") {
                    return Err(invalid("invalid worksheet dimension offset"));
                }
                let end = if tag.ends_with("/>") { "/>" } else { ">" };
                let plain = format!("<{name} ref=\"A1\"{end}");
                xml.replace_range(span.clone(), &plain);
            }
            if rich_parts.contains(part) {
                let container = if shared_name.as_deref() == Some(part) {
                    "si"
                } else {
                    "is"
                };
                xml = with_rich_text(xml, container)?;
            }
            Ok(xml)
        };
        let mut parts: HashSet<String> = dimensions.keys().cloned().collect();
        parts.extend(rich_parts.iter().cloned());
        // The cells of the copy stand somewhere else.
        for info in result
            .values_mut()
            .filter(|info| parts.contains(&info.part))
        {
            info.cells = None;
        }
        Some(rewrite(archive, wb_xml.as_deref(), &parts, edit)?)
    };
    let names = (!name_edits.is_empty()).then(|| Names {
        main: spliced(&workbook, &name_edits),
        new: anew,
    });
    Ok(WorksheetIndex {
        has_project,
        may_have_queries,
        sheets: result,
        shared_part,
        damaged,
        again,
        names,
        repaired,
        metadata_repaired,
        hidden,
        guessed,
        unsure: !sure,
    })
}

/// Make a private value-reader view on a missing relationship. The original
/// workbook remains the source for names, sheet indices, signatures and hashes.
pub(super) fn without_unlinked(bytes: &[u8], missing: &mut Vec<String>) -> Result<Option<Vec<u8>>> {
    let mut zip = ZipArchive::new(Cursor::new(bytes)).map_err(invalid)?;
    let main = crate::tree::text(&mut zip, "xl/workbook.xml")?;
    let rels = crate::tree::text(&mut zip, "xl/_rels/workbook.xml.rels")?;
    let registry = crate::tree::parse(&rels)?;
    let known: HashSet<_> = registry
        .descendants()
        .filter_map(|n| n.attribute("Id"))
        .collect();
    let wb = crate::tree::parse(&main)?;
    let mut cleaned = String::new();
    let mut pos = 0;
    let mut kept = false;
    let mut dropped_visible = false;
    for node in wb.descendants().filter(|n| {
        n.tag_name().name() == "sheet"
            && n.parent_element()
                .is_some_and(|p| p.tag_name().name() == "sheets")
    }) {
        let linked = crate::office::names::relationship(node, "id")
            .is_some_and(|id| !id.is_empty() && known.contains(id));
        let visible = !away(node.attribute("state"));
        if linked {
            kept |= visible;
            continue;
        }
        dropped_visible |= visible;
        if visible && let Some(name) = node.attribute("name") {
            missing.push(name.to_owned());
        }
        let span = node.range();
        cleaned.push_str(&main[pos..span.start]);
        pos = span.end;
    }
    if pos == 0 || (dropped_visible && !kept) {
        return Ok(None);
    }
    cleaned.push_str(&main[pos..]);
    let as_it_is = |_: &str, part: String| Ok(part);
    rewrite(zip, Some(&cleaned), &HashSet::new(), as_it_is).map(Some)
}

/// A copy of a package for the reader of the cells only, kept in memory. `main` is the new text of
/// the workbook part, and `edit` gives that of each of the `parts`. All source identities and links
/// come from the original.
pub(super) fn rewrite<R: Read + Seek>(
    zip: ZipArchive<R>,
    main: Option<&str>,
    parts: &HashSet<String>,
    edit: impl FnMut(&str, String) -> Result<String>,
) -> Result<Vec<u8>> {
    replace(zip, main.map(|body| ("xl/workbook.xml", body)), parts, edit)
}

/// A replacement has already been checked by its own parser. Its
/// original may end halfway through a UTF-8 character. Never decode
/// that discarded suffix a second time.
pub(super) fn replace<R: Read + Seek>(
    mut zip: ZipArchive<R>,
    replacement: Option<(&str, &str)>,
    parts: &HashSet<String>,
    mut edit: impl FnMut(&str, String) -> Result<String>,
) -> Result<Vec<u8>> {
    use std::io::Write;
    use zip::{ZipWriter, write::SimpleFileOptions};
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..zip.len() {
        let file = zip.by_index(i).map_err(invalid)?;
        let name = file.name().map_err(invalid)?;
        if let Some((target, body)) = replacement.filter(|(target, _)| name == *target) {
            writer
                .start_file(target, SimpleFileOptions::default())
                .map_err(invalid)?;
            writer.write_all(body.as_bytes())?;
        } else if parts.contains(name.as_ref()) {
            let name = name.into_owned();
            let size = file.size();
            let mut raw = Vec::new();
            file.take(size.saturating_add(1)).read_to_end(&mut raw)?;
            if raw.len() as u64 != size {
                return Err(invalid(format!("mismatched length of {name}")));
            }
            let mut part = String::from_utf8(raw).map_err(invalid)?;
            // Places in a part count from behind its byte order mark.
            if part.starts_with('\u{feff}') {
                part.remove(0);
            }
            let part = edit(&name, part)?;
            writer
                .start_file(name, SimpleFileOptions::default())
                .map_err(invalid)?;
            writer.write_all(part.as_bytes())?;
        } else {
            writer.raw_copy_file(file).map_err(invalid)?;
        }
    }
    Ok(writer.finish().map_err(invalid)?.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_copy_for_the_cells_marks_raised_runs_and_keeps_blanks() {
        // `^` and `~` for the marks, `@` for the attribute that keeps the blanks
        let shown = |xml: String| {
            let [up, down] = [Script::Raised, Script::Lowered].map(Script::marks);
            let shown = up.iter().fold(xml, |xml, mark| xml.replace(mark, "^"));
            let shown = down.iter().fold(shown, |xml, mark| xml.replace(mark, "~"));
            shown.replace(SPACE, "@")
        };
        let set = |value: &str| format!("<rPr><b/><vertAlign val=\"{value}\"/></rPr>");
        let (up, down) = (set("superscript"), set("subscript"));
        for (item, expected) in [
            // The runs of `10³ kg H₂O`
            (
                format!(
                    "<r><t>10</t></r><r>{up}<t>3</t></r><r><t> kg H</t></r><r>{down}<t>2</t></r><r><rPr/><t>O</t></r>"
                ),
                format!(
                    "<r><t>10</t></r><r>{up}<t>^3^</t></r><r><t@> kg H</t></r><r>{down}<t>~2~</t></r><r><rPr/><t>O</t></r>"
                ),
            ),
            // One run alone. Nothing says that its blanks matter.
            (
                format!("<r>{up}<t> 1 </t></r>"),
                format!("<r>{up}<t>^ 1 ^</t></r>"),
            ),
            ("<r><t> 1 </t></r>".into(), "<r><t> 1 </t></r>".into()),
            // A raised blank is nothing to see.
            (
                format!("<r>{up}<t> </t></r>"),
                format!("<r>{up}<t> </t></r>"),
            ),
            // Text in pieces of several kinds, none, and one that is no text of the cell
            (
                format!(
                    "<r>{up}<t>a&amp;<![CDATA[b]]></t></r><r>{up}<t/></r><r>{up}<t></t></r><rPh><t>x</t></rPh>"
                ),
                format!(
                    "<r>{up}<t>^a&amp;<![CDATA[b]]>^</t></r><r>{up}<t/></r><r>{up}<t></t></r><rPh><t>x</t></rPh>"
                ),
            ),
            (
                format!(
                    "<r>{}<t>a</t></r><r><rPr><vertAlign/></rPr><t>b</t></r>",
                    set("baseline")
                ),
                format!(
                    "<r>{}<t>a</t></r><r><rPr><vertAlign/></rPr><t>b</t></r>",
                    set("baseline")
                ),
            ),
        ] {
            // The next text of the list has a look of its own.
            let list = |item: &str| format!("<sst><si>{item}</si><si><r><t>c</t></r></si></sst>");
            let found = with_rich_text(list(&item), "si").unwrap();
            assert_eq!(shown(found), list(&expected));
        }
    }

    #[test]
    fn an_attribute_of_the_first_tag_with_a_name() {
        let xml = "<sheetProtectionX sheet=\"0\"/><x:sheetProtection\n hash='a=\"b' sheet = '1' \
                   subsheet=\"2\"/><autoFilter ref=\"A1:B2\"/><table/>";
        assert_eq!(attribute(xml, "sheetProtection", "sheet"), Some("1"));
        assert_eq!(attribute(xml, "sheetProtection", "hash"), Some("a=\"b"));
        assert_eq!(attribute(xml, "autoFilter", "ref"), Some("A1:B2"));
        assert_eq!(attribute(xml, "autoFilter", "sheet"), None);
        assert_eq!(attribute(xml, "table", "ref"), None);
        assert_eq!(attribute("<autoFilter ref=", "autoFilter", "ref"), None);
        assert_eq!(attribute("<autoFilter ref=>", "autoFilter", "ref"), None);
    }

    #[test]
    fn each_sheet_gets_a_name_of_its_own() {
        for (old, new) in [
            ("A B C", "A B C"),
            ("A A A", "A A_2 A_3"),
            // A name that the file gives stays with its sheet, and capitals make no other name.
            ("A A A_2 a", "A A_3 A_2 a_4"),
            // The sheet that shows keeps the name.
            ("-A -A A", "-A_2 -A_3 A"),
            ("-A B -B A", "-A_2 B -B_2 A"),
            ("+ + Sheet1", "+Sheet1_2 +Sheet2 Sheet1"),
        ] {
            let list = old.split(' ').map(|name| match name.strip_prefix('-') {
                Some(name) => (name.to_owned(), "hidden".to_owned()),
                None => (name.trim_matches('+').to_owned(), String::new()),
            });
            let (names, warning) = sheet_names(list.collect());
            let new = new.split(' ').map(|name| name.trim_matches(['-', '+']));
            assert_eq!(names, new.collect::<Vec<_>>());
            let hidden = old.starts_with('-');
            assert_eq!(
                warning.is_some(),
                !hidden && names.join(" ") != old,
                "{old}"
            );
        }
        let (_, warning) = sheet_names(vec![("A".into(), String::new()); 3]);
        let warning = warning.unwrap();
        assert!(warning.starts_with("Gave 2 sheets names such as A_2, because"));
    }

    #[test]
    fn lines_without_a_size_do_not_show() {
        let sheet = scan(
            &br#"<worksheet><cols><col min="1" max="1" width="9.1"/><col min="2" max="3" width="0"/>
            <col min="5" max="5" hidden="true"/></cols><sheetData><row r="1" ht="15"/>
            <row r="2" ht="0.0"/><row r="3" hidden="0"/><row hidden="1"/><row r="6" ht="none"/>
            </sheetData></worksheet>"#[..],
        )
        .unwrap();
        assert_eq!(sheet.sorted(), [vec![1, 3], vec![1, 2, 4]]);
        assert!(!sheet.protected());
    }

    #[test]
    fn a_sheet_can_hide_something_and_not_say_what() {
        let part =
            |inner: &str| scan(format!("<worksheet>{inner}</worksheet>").as_bytes()).unwrap();
        for inner in [
            r#"<cols><col min="x" max="3" hidden="1"/></cols>"#,
            r#"<cols><col min="1" max="3 " width="0"/></cols>"#,
            r#"<cols><col hidden="true"/></cols>"#,
            r#"<cols><col min="3" max="2" hidden="1"/></cols>"#,
            r#"<cols><col min="0" max="2" hidden="1"/></cols>"#,
            r#"<cols><col min="1" max="16385" hidden="1"/></cols>"#,
            r#"<sheetData><row r="0" hidden="1"/></sheetData>"#,
            r#"<sheetData><row r="+5" hidden="1"/></sheetData>"#,
            r#"<sheetData><row r="A5" ht="0"/></sheetData>"#,
            r#"<sheetData><row r="1048577" ht="0"/></sheetData>"#,
            r#"<sheetData><row r="2"/><row r="three" hidden="true"><c r="A3"/></row></sheetData>"#,
        ] {
            let sheet = part(inner);
            assert!(sheet.unclear && sheet.contains(7, 7), "{inner}");
        }
        for inner in [
            r#"<cols><col min="x" max="3" width="9"/><col min="1" max="16384" hidden="1"/></cols>"#,
            r#"<sheetData><row r="three" hidden="0"/><row hidden="1"/></sheetData>"#,
        ] {
            assert!(!part(inner).unclear, "{inner}");
        }
    }

    #[test]
    fn a_flag_that_is_no_truth_value_hides() {
        for value in ["1", "true", "TRUE", " on ", "-1", "x", "", "2"] {
            assert!(flagged(value), "{value:?}");
        }
        for value in ["0", "false", "False", " off "] {
            assert!(!flagged(value), "{value:?}");
        }
        let sheet = scan(
            &br#"<worksheet><cols><col min="1" max="1" hidden="-1"/><col min="3" max="3" hidden="0"/>
            </cols><sheetData><row r="1" hidden="x"/><row r="2" hidden="false"/></sheetData>
            </worksheet>"#[..],
        )
        .unwrap();
        assert_eq!(sheet.sorted(), [vec![0], vec![0]]);
        assert!(sheet.guessed && !sheet.unclear);
        let sheet = scan(&br#"<sheetData><row r="1" hidden="1"/></sheetData>"#[..]).unwrap();
        assert!(!sheet.guessed);
        assert!(!away(None) && !away(Some("visible")) && !away(Some("show")));
        assert!(!away(Some("")) && !away(Some(" ")));
        assert!(away(Some("hidden")) && away(Some("veryHidden")) && away(Some("-1")));
    }

    /// PHP writes its `false` as an empty text. Excel and LibreOffice show such rows and columns.
    #[test]
    fn an_empty_flag_of_a_row_or_a_column_hides_nothing() {
        let sheet = scan(
            &br#"<worksheet><cols><col min="1" max="2" hidden=""/><col min="4" max="4" hidden=" "/>
            <col min="5" max="5" hidden="" width="0"/></cols><sheetData>
            <row collapsed="" customHeight="1" hidden="" ht="19" r="1"/><row r="2" hidden="1"/>
            <row r="3" hidden="" ht="0"/></sheetData></worksheet>"#[..],
        )
        .unwrap();
        assert_eq!(sheet.sorted(), [vec![1, 2], vec![4]]);
        assert!(!sheet.guessed && !sheet.unclear);
    }

    #[test]
    fn a_set_of_columns_holds_what_was_added() {
        let ends = [
            0, 1, 2, 63, 64, 65, 127, 128, 200, 16_320, 16_383, 16_384, 16_385,
        ];
        for start in ends {
            for end in ends {
                let mut columns = Columns::default();
                columns.add(70..72);
                columns.add(start..end);
                let expected = |column: &u32| {
                    (70..72).contains(column)
                        || (start..end).contains(column) && *column < MAX_COLUMNS
                };
                let all: Vec<u32> = (0..MAX_COLUMNS).filter(expected).collect();
                assert_eq!(columns.iter().collect::<Vec<_>>(), all, "{start}..{end}");
                assert!(!columns.contains(MAX_COLUMNS) && !columns.contains(u32::MAX));
                let others: Vec<u32> = columns.others().iter().collect();
                assert_eq!(all.len() + others.len(), MAX_COLUMNS as usize);
                assert!(others.iter().all(|column| !expected(column)));
                assert!(columns.size() <= 4096);
                columns.join(&columns.others());
                assert_eq!(columns.iter().count(), MAX_COLUMNS as usize);
            }
        }
        // Whoever names the wrong places gets no large list.
        let mut far = Columns::default();
        far.add(4_000_000_000..4_000_000_005);
        assert_eq!((far.iter().count(), far.size()), (0, 0));
    }

    #[test]
    fn a_column_of_no_usual_width_shows_only_by_an_entry_of_its_own() {
        let closed = |format: &str, columns: &str| {
            let xml = format!("<x><sheetFormatPr {format}/><cols>{columns}</cols><sheetData/></x>");
            let sheet = scan(xml.as_bytes()).unwrap();
            assert!(!sheet.unclear && !sheet.guessed && sheet.open.is_empty());
            let columns: Vec<_> = (0..9).filter(|&c| sheet.contains(0, c)).collect();
            assert_eq!(
                sheet.contains(0, MAX_COLUMNS - 1),
                columns.contains(&8),
                "{xml}"
            );
            columns
        };
        let entries = r#"<col min="1" max="2" width="12"/><col min="4" max="4" width="0.4"/>
            <col min="6" max="7" width="9" hidden="1"/>"#;
        for zero in ["0", "0.0", " 0 "] {
            let format = format!(r#"defaultColWidth="{zero}" zeroHeight="0""#);
            assert_eq!(closed(&format, entries), [2, 4, 5, 6, 7, 8]);
            assert_eq!(closed(&format, ""), (0..9).collect::<Vec<_>>());
            let all = r#"<col min="1" max="16384" width="9"/>"#;
            assert_eq!(closed(&format, all), Vec::<u32>::new());
        }
        // Any other width shows, and so does a sheet that states none.
        for format in [
            "",
            r#"defaultColWidth="0.1""#,
            r#"defaultColWidth="9""#,
            r#"baseColWidth="0""#,
        ] {
            assert_eq!(closed(format, entries), [5, 6]);
        }
        // Nobody writes more entries than there are columns. The ones behind them prove nothing.
        let many = r#"<col min="1" max="1" width="9"/>"#.repeat(16_384);
        let more = many + r#"<col min="2" max="2" width="9"/>"#;
        assert_eq!(
            closed(r#"defaultColWidth="0""#, &more),
            [1, 2, 3, 4, 5, 6, 7, 8]
        );
    }

    #[test]
    fn thin_rows_and_columns_have_a_size() {
        use crate::bands::Hiding;
        let sheet = scan(
            &br#"<worksheet><sheetFormatPr zeroHeight="1"/><cols><col min="1" max="2" width="0.5"/>
            <col min="3" max="3" width="1.2"/><col min="4" max="4" width="0.4" hidden="1"/>
            <col min="9" max="20000" width="1"/></cols><sheetData>
            <row r="2" ht="3.75"/><row r="3" ht="6"/><row r="4" ht="5.99"/><row r="5" ht="1" hidden="1"/>
            <row r="9" ht="12.75"/><row/><row r="1048576"/></sheetData></worksheet>"#[..],
        )
        .unwrap();
        let low = (0..10).filter_map(|row| Some((row, sheet.low(row)?)));
        assert_eq!(low.collect::<Vec<_>>(), [(1, 3.75), (3, 5.99)]);
        let narrow = (0..8).filter_map(|column| Some((column, sheet.narrow(column)?)));
        assert_eq!(narrow.collect::<Vec<_>>(), [(0, 2.625), (1, 2.625)]);
        assert_eq!((sheet.narrow(8), sheet.narrow(16_384)), (Some(5.25), None));
        // The file says that a row without an entry does not show.
        let hidden = (0..12).filter(|&row| sheet.row(row));
        assert_eq!(hidden.collect::<Vec<_>>(), [0, 4, 5, 6, 7, 10, 11]);
        assert_eq!(
            sheet.shown(0..1 << 20).collect::<Vec<_>>(),
            [1, 2, 3, 8, 9, 1_048_575]
        );
        assert_eq!(sheet.sorted(), [vec![4], vec![3]]);
        for (folded, rows) in [
            ("", r#"<row r="5"/>"#),
            (
                r#"zeroHeight="1""#,
                r#"<row r="5"/><row r="3"/><row r="9"/>"#,
            ),
            (
                r#"zeroHeight="1""#,
                r#"<row r="5"/><row r="0" ht="1"/><row r="9"/>"#,
            ),
        ] {
            let xml = format!("<x><sheetFormatPr {folded}/><sheetData>{rows}</sheetData></x>");
            let sheet = scan(xml.as_bytes()).unwrap();
            assert!((0..12).all(|row| !sheet.row(row)), "{xml}");
        }
    }

    #[test]
    fn values_that_the_reader_would_take_for_others_are_seen() {
        let seen = |cell: &str| {
            let xml = format!("<sheetData><row>{cell}<c><v>1</v></c></row></sheetData>");
            let sheet = scan(xml.as_bytes()).unwrap();
            (sheet.odd, sheet.vague)
        };
        for cell in [
            r#"<c t="s"><v>x</v></c>"#,
            r#"<c t='s'><v>-1</v></c>"#,
            r#"<c r="A1" t = "s" ><v>+1</v></c>"#,
            r#"<c t="s"><v>1.0</v></c>"#,
            r#"<c t="s"><v> </v></c>"#,
            r#"<c t="s"><v>99999999999999999999999</v></c>"#,
            r#"<c t="s"><v><![CDATA[1]]></v></c>"#,
            r#"<c t="str"><v><![CDATA[one]]></v></c>"#,
            r#"<c><v>1<!-- -->5</v></c>"#,
            r#"<c><v>1&#46;5</v></c>"#,
            r#"<c t="b"><v><x/>1</v></c>"#,
            r#"<c><v>5</v><f>A1</f></c>"#,
            r#"<c><v>5</v><v/></c>"#,
            r#"<c t="inlineStr"><is><t>y</t></is><v>y</v></c>"#,
        ] {
            assert_eq!(seen(cell), (true, false), "{cell}");
        }
        for cell in [r#"<c s="x"><v>1</v></c>"#, r#"<c s=""><v>1</v></c>"#] {
            assert_eq!(seen(cell), (true, true), "{cell}");
        }
        for cell in [
            r#"<c r="A1" s="4" t="s"><v>12</v></c>"#,
            r#"<c t="s"><v> 3 </v></c>"#,
            r#"<c t="s"><f>"a"&amp;1</f><v>3</v></c>"#,
            r#"<c s="x"/>"#,
            r#"<c t="s"/>"#,
            r#"<c t="s"><v/></c>"#,
            r#"<c s="4"><f t="shared" si="0"/><v>-1.5E-3</v></c>"#,
            r#"<c t="str"><f>A1</f><v>a &amp; b<!-- c --></v></c>"#,
            r#"<c t="inlineStr"><v>y<!-- --></v><is><r><t>y &lt;</t></r></is></c>"#,
            r#"<c t="e"><v>#REF!</v></c>"#,
        ] {
            assert_eq!(seen(cell), (false, false), "{cell}");
        }
    }

    #[test]
    fn a_hidden_row_hides_each_cell_in_it() {
        let sheet = scan(
            &br#"<worksheet><sheetData><row r="2" hidden="1"><c r="A5"/><c r="B2"/><c r="?"/></row>
            <row r="3"><c r="A9"/></row><row r="4" hidden="1"/><row r="6"><c r="A7"/></row>
            </sheetData></worksheet>"#[..],
        )
        .unwrap();
        assert_eq!(sheet.sorted(), [vec![1, 3, 4], vec![]]);
    }

    #[test]
    fn merged_areas_stand_behind_the_cells() {
        let merges = |rest: &str| {
            let xml = format!("<x:worksheet><x:sheetData></x:sheetData>{rest}</x:worksheet>");
            let (areas, lost) = scan(xml.as_bytes()).unwrap().merges().unwrap().unwrap();
            let areas: Vec<_> = areas.iter().map(|a| (a.start, a.end)).collect();
            (areas, lost)
        };
        assert_eq!(
            merges(
                r#"<x:autoFilter ref="A1:B9"/><x:mergeCells count="9"><x:mergeCell ref="A1:B2"/>
                <x:mergeCell ref="$D$9:C3"></x:mergeCell><x:mergeCell ref="A0:ZZZZZ9"/>
                <x:mergeCell/></x:mergeCells><x:mergeCell ref="F1:G1"/>"#
            ),
            (vec![((0, 0), (1, 1)), ((2, 2), (8, 3))], 2)
        );
        assert_eq!(merges(r#"<x:autoFilter ref="A1:B9"/>"#), (vec![], 0));
        // A sheet without a cell closes them at once.
        let empty = r#"<worksheet><sheetData/><sheetProtection sheet="1"/></worksheet>"#;
        let empty = scan(empty.as_bytes()).unwrap();
        assert!(empty.rest.starts_with("<sheetProtection") && empty.protected());
        let cut = Hidden {
            cut: true,
            ..Default::default()
        };
        assert!(cut.merges().unwrap().is_none());
    }

    #[test]
    fn a_stretch_is_covered_when_all_its_rows_or_all_its_columns_are_hidden() {
        let mut hidden = Hidden {
            rows: [4, 5, 9, 10, 11].into(),
            ..Default::default()
        };
        hidden.hide_columns(3..4);
        let folds = hidden.folds();
        for rows in [[4, 5], [5, 5], [9, 11]] {
            assert!(folds.cover(rows, [0, 0]), "{rows:?}");
        }
        for rows in [[3, 4], [5, 6], [4, 11], [12, 12], [5, 4], [0, 20]] {
            assert!(!folds.cover(rows, [0, 0]), "{rows:?}");
            assert!(folds.cover(rows, [3, 3]), "{rows:?}");
        }
        assert!(!Hidden::default().folds().cover([0, 0], [0, 0]));
        let unclear = Hidden {
            unclear: true,
            ..Default::default()
        };
        assert!(unclear.folds().cover([0, 0], [0, 0]));
    }

    #[test]
    fn a_workbook_can_hide_all_objects_or_only_pictures_and_charts() {
        for (xml, shapes, pictures, sure) in [
            ("<workbook/>", false, false, true),
            ("<workbook><workbookPr/></workbook>", false, false, true),
            (
                r#"<workbook><workbookPr showObjects="all"/></workbook>"#,
                false,
                false,
                true,
            ),
            (
                r#"<workbook><workbookPr showObjects="placeholders"/></workbook>"#,
                false,
                true,
                true,
            ),
            (
                r#"<workbook><workbookPr showObjects="none"/></workbook>"#,
                true,
                true,
                true,
            ),
            (
                r#"<workbook><workbookPr showObjects="All"/></workbook>"#,
                true,
                true,
                false,
            ),
            // What a view of a single person says does not count.
            (
                r#"<workbook><customWorkbookViews><customWorkbookView showObjects="none"/></customWorkbookViews></workbook>"#,
                false,
                false,
                true,
            ),
        ] {
            let doc = crate::tree::Document::parse(xml).unwrap();
            let (objects, clear) = Objects::of(doc.root_element());
            let hidden = Hidden {
                objects,
                ..Default::default()
            };
            assert_eq!(clear, sure, "{xml}");
            for cells in [None, Some(([0, 1], [0, 1]))] {
                assert_eq!(hidden.folds().hide(cells), shapes, "{xml}");
                assert_eq!(hidden.folds_of_pictures().hide(cells), pictures, "{xml}");
            }
        }
    }

    #[test]
    fn a_shape_is_hidden_by_its_properties_its_style_or_its_group() {
        let hidden = |xml: &str| {
            let doc = crate::tree::Document::parse(xml).unwrap();
            let shape = doc.descendants().find(|n| n.has_tag_name("here"));
            hides(shape.unwrap())
        };
        for xml in [
            r#"<pic><nvPicPr><cNvPr id="2" hidden="1"/></nvPicPr><here/></pic>"#,
            r#"<pic><nvPicPr><cNvPr id="2" hidden="-1"/></nvPicPr><here/></pic>"#,
            r#"<grpSp><nvGrpSpPr><cNvPr hidden="true"/></nvGrpSpPr><sp><nvSpPr><cNvPr id="3"/></nvSpPr><here/></sp></grpSp>"#,
            r#"<shape style="position:absolute; Visibility : HIDDEN;width:9pt"><here/></shape>"#,
        ] {
            assert!(hidden(xml), "{xml}");
        }
        for xml in [
            r#"<pic><nvPicPr><cNvPr id="2" hidden="0"/></nvPicPr><here/></pic>"#,
            r#"<anchor><sp><nvSpPr><cNvPr hidden="1"/></nvSpPr></sp><sp><nvSpPr><cNvPr/></nvSpPr><here/></sp></anchor>"#,
            r#"<shape style="visibility:visible;;overflow:hidden;visibility"><here/></shape>"#,
            "<here/>",
        ] {
            assert!(!hidden(xml), "{xml}");
        }
        // What cannot be looked through counts as hidden.
        let nested = |depth| "<grpSp>".repeat(depth) + "<here/>" + &"</grpSp>".repeat(depth);
        assert!(!hidden(&nested(60)) && hidden(&nested(70)));
        let long = format!(
            r#"<shape style="width:9pt;{}"><here/></shape>"#,
            "a:b;".repeat(2000)
        );
        assert!(hidden(&long));
    }
}
