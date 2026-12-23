//! Resolve only paths with a known Excel receiver. A suffix of an unknown
//! object (notably another workbook) cannot become a reference into this file.
use super::{
    analysis::Symbols,
    lex::{Syntax, Words, identifier},
    paths::Masks,
    values::{Values, public},
    words::Teller,
};
use crate::{
    folders::{self, Last},
    spreadsheet::{address, area},
};
use std::collections::{HashMap, HashSet};

/// An unqualified Range in a worksheet module belongs to that sheet. Global
/// references instead follow Excel's active workbook, which can change mid-call.
#[derive(Clone, Default, Debug, PartialEq)]
pub(super) enum Book {
    #[default]
    This,
    Opened(String),
    New,
    Unknown,
}
impl Book {
    fn inside(&self) -> String {
        format!(" in {}", self.display())
    }
    pub fn display(&self) -> String {
        match self {
            Self::This => "this workbook".into(),
            Self::Opened(name) => format!("workbook {}", folders::path(name, Last::File)),
            Self::New => "the new workbook".into(),
            Self::Unknown => "the active workbook".into(),
        }
    }
}

/// What a declared variable can hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Held {
    Sheet,
    Cells,
    /// A list of keys with their entries, or a collection.
    List,
    /// True or false.
    Flag,
    /// Something of another program or of a library. What happens to it moves nothing in Excel.
    Foreign,
    Outlook,
    Mail,
    Value,
}

/// Marks around words for which the sheet may have a better name: the sheet, the first and the last
/// column, the first and the last row, what stands beside such a name, and what stands alone
/// without one. No source can hold them, because no text with control characters is told.
pub const OPEN: char = '\u{1}';
const NEXT: char = '\u{2}';
const CLOSE: char = '\u{3}';
/// A row behind the last one that is filled.
pub const BELOW: u32 = u32::MAX;
/// Stands among the variables of a step that names the active cell or the selection. A step that
/// selects cells sets it. No variable has this name.
pub const CELL: &str = "the active cell";

/// The active cell is always in the active workbook, so that a reader needs no word for that.
pub(super) fn nearer(text: &str) -> String {
    [CELL, SELECTION]
        .iter()
        .fold(text.to_owned(), |text, cell| {
            text.replace(&format!("{cell}{}", Book::Unknown.inside()), cell)
        })
}

/// Say on which sheet the cells are that have none.
pub(super) fn on_sheet(text: &str, sheet: &str) -> String {
    text.replace(&format!("{OPEN}{NEXT}"), &format!("{OPEN}{sheet}{NEXT}"))
}

/// Gives the name of columns and rows of a sheet, both counted from 0 and with their ends.
type Naming<'a> = dyn FnMut(&str, (u32, u32), (u32, u32)) -> Option<String> + 'a;

/// Replace each mark by what `name` calls these columns and rows, or take it out.
pub(super) fn named(text: &str, name: &mut Naming<'_>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, mark)) = rest.split_once(OPEN) {
        out.push_str(before);
        let (mark, after) = mark.split_once(CLOSE).unwrap_or((mark, ""));
        rest = after;
        let parts: Vec<_> = mark.split(NEXT).collect();
        let [sheet, left, right, top, bottom, beside, alone] = parts[..] else {
            continue;
        };
        let at = |s: &str| s.parse().unwrap_or(0);
        match name(sheet, (at(left), at(right)), (at(top), at(bottom))) {
            Some(name) => {
                // Brackets that only hold the place say nothing where it has a name. Those behind a
                // word belong to a call.
                let call = |c: char| c.is_alphanumeric() || c == '_';
                let group = out.strip_suffix('(').is_some_and(|s| !s.ends_with(call));
                if group && let Some(after) = rest.strip_prefix(')') {
                    out.pop();
                    rest = after;
                }
                out.push_str(&format!("{name} ({beside})"))
            }
            None => out.push_str(alone),
        }
    }
    out + rest
}

/// Where a place lies on its sheet, for its name. Rows and columns count from 0.
#[derive(Clone, Copy, Debug)]
pub(super) struct Spot {
    columns: (u32, u32),
    rows: (u32, u32),
}

#[derive(Clone, Default, Debug)]
pub(super) struct Place {
    pub sheet: Option<String>,
    pub address: Option<String>,
    pub label: Option<String>,
    pub workbook: bool,
    pub book: Book,
    pub dynamic: bool,
    pub each: bool,
    /// The variable that holds the sheet, or its position, where no more than that is known.
    pub holder: Option<String>,
    /// Its words leave something open, such as the row.
    pub vague: bool,
    /// The variables that its words name.
    pub uses: Vec<String>,
    /// It comes from a variable, so that its workbook is open.
    pub loose: bool,
    /// Not the cells themselves, but their fill, font or borders.
    pub facet: Option<String>,
    pub spot: Option<Spot>,
    /// The column and the row in words, for a place in a row that only the macro knows.
    pub line: Option<(u32, String)>,
}

impl Place {
    pub fn sheet(name: Option<String>) -> Self {
        Self {
            sheet: name,
            ..Default::default()
        }
    }
    pub fn is_sheet(&self) -> bool {
        !self.workbook && self.label.is_none() && self.address.is_none()
    }
    /// Whether it is one place of this workbook, whatever the values of variables are.
    pub fn certain(&self) -> bool {
        self.uses.is_empty() && self.book == Book::This && self.sheet.is_some() && !self.dynamic
    }
    pub fn display(&self) -> String {
        if self.workbook {
            return self.book.display();
        }
        let name = self.location();
        if self.book == Book::This {
            name
        } else {
            format!("{name} in {}", self.book.display())
        }
    }
    /// Whether it is on the sheet that is active, without more words about which one that is.
    pub fn somewhere(&self) -> bool {
        let cells = self.address.is_some() || self.label.is_some();
        self.sheet.is_none()
            && self.holder.is_none()
            && self.book == Book::This
            && cells
            && !self.loose
            && !self.each
    }
    /// The place with marks for what the sheet calls it.
    pub fn words(&self) -> String {
        let alone = self.display();
        let (Some(spot), Book::This) = (self.spot, &self.book) else {
            return alone;
        };
        // Cells of the active sheet get their names where one button says which sheet that is.
        let sheet = match &self.sheet {
            Some(sheet) => sheet.as_str(),
            None if self.somewhere() => "",
            None => return alone,
        };
        let beside = match self
            .label
            .as_ref()
            .and_then(|s| s.strip_prefix("named range "))
        {
            Some(name) => {
                let name = name.split_once(" (").map_or(name, |(name, _)| name);
                format!("named range {name}, {sheet}!{}", self.area_words(spot))
            }
            None => alone.clone(),
        };
        let (left, right) = spot.columns;
        let (top, bottom) = spot.rows;
        format!(
            "{OPEN}{sheet}{NEXT}{left}{NEXT}{right}{NEXT}{top}{NEXT}{bottom}{NEXT}{beside}{NEXT}{alone}{CLOSE}"
        )
    }
    fn area_words(&self, spot: Spot) -> String {
        let a = address(spot.rows.0, spot.columns.0);
        let b = address(spot.rows.1, spot.columns.1);
        if a == b { a } else { format!("{a}:{b}") }
    }
    /// The place with the names of its columns, for values that go into an array. There a column is
    /// only a number.
    pub fn columns(&self) -> String {
        let words = self.words();
        let (Some(spot), Some(sheet), Book::This) = (self.spot, &self.sheet, &self.book) else {
            return words;
        };
        let (left, right) = spot.columns;
        if !(left + 1..left + 24).contains(&right) {
            return words;
        }
        let (top, bottom) = spot.rows;
        let names = (left..=right).map(|column| {
            let mut letters = address(0, column);
            letters.pop();
            format!(
                "{OPEN}{sheet}{NEXT}{column}{NEXT}{column}{NEXT}{top}{NEXT}{bottom}{NEXT}{letters}{NEXT}{letters}{CLOSE}"
            )
        });
        format!(
            "{words}, with the columns {}",
            names.collect::<Vec<_>>().join(", ")
        )
    }
    /// A column of an area by its number in there, with a mark for its name. The area has its
    /// headings in the first row, as a filter needs them. One cell alone stands for all around it.
    pub fn field(&self, n: u32) -> Option<String> {
        let spot = self.spot?;
        let (left, right) = spot.columns;
        let column = left.checked_add(n.checked_sub(1)?)?;
        (left < right && column <= right && self.book == Book::This).then_some(())?;
        let sheet = self.sheet.as_deref().unwrap_or("");
        let mut letters = address(0, column);
        letters.pop();
        let top = spot.rows.0.saturating_add(1).min(END);
        let name = format!("column {letters}");
        Some(format!(
            "{OPEN}{sheet}{NEXT}{column}{NEXT}{column}{NEXT}{top}{NEXT}{END}{NEXT}{name}{NEXT}{name}{CLOSE}"
        ))
    }
    /// The column of a key to sort by, with a mark for its name.
    pub fn one_column(&self) -> Option<String> {
        let (left, right) = self.spot?.columns;
        (left == right && self.book == Book::This).then_some(())?;
        let mut letters = address(0, left);
        letters.pop();
        let name = format!("column {letters}");
        let sheet = self.sheet.as_deref().unwrap_or("");
        let (top, _) = self.spot?.rows;
        Some(format!(
            "{OPEN}{sheet}{NEXT}{left}{NEXT}{right}{NEXT}{top}{NEXT}{END}{NEXT}{name}{NEXT}{name}{CLOSE}"
        ))
    }
    /// The number of the last filled row, where this place was found by searching for it.
    pub fn last_row(&self) -> Option<String> {
        let column = self
            .label
            .as_ref()?
            .strip_prefix(LAST)?
            .strip_suffix(UPWARD)?;
        Some(self.with_sheet(format!("{LAST}{column}")))
    }
    /// The same for the last filled column of a row.
    pub fn last_column(&self) -> Option<String> {
        let row = self.label.as_ref()?.strip_prefix(RIGHTMOST)?;
        Some(self.with_sheet(format!("the last filled column of row {row}")))
    }
    fn with_sheet(&self, text: String) -> String {
        let of = match (&self.sheet, &self.holder) {
            (Some(sheet), _) => format!(" of sheet {sheet}"),
            (_, Some(holder)) => format!(" of the sheet {holder}"),
            _ => String::new(),
        };
        let book = match &self.book {
            Book::This => String::new(),
            book => format!(" in {}", book.display()),
        };
        format!("{text}{of}{book}")
    }
    fn location(&self) -> String {
        if let Some(holder) = &self.holder {
            let sheet = format!("the sheet {holder}");
            return match (&self.address, &self.label) {
                (Some(where_), _) => format!("{where_} of {sheet}"),
                (_, Some(label)) => match label.split_once(", ") {
                    Some((axis, detail)) => format!("{axis} of {sheet}, {detail}"),
                    None => format!("{label} of {sheet}"),
                },
                _ => sheet,
            };
        }
        if self.each {
            let scope = "each worksheet of this workbook";
            return self
                .address
                .as_ref()
                .or(self.label.as_ref())
                .map_or_else(|| scope.to_owned(), |where_| format!("{where_} of {scope}"));
        }
        let mut location = self
            .sheet
            .as_ref()
            .map(|s| format!("{s}!"))
            .unwrap_or_default();
        if let Some(range) = &self.address {
            location.push_str(range);
        } else if let Some(label) = &self.label {
            if let Some(sheet) = &self.sheet {
                if label.starts_with("column ") || label.starts_with("row ") {
                    return match label.split_once(", ") {
                        Some((axis, detail)) => format!("{axis} of sheet {sheet}, {detail}"),
                        None => format!("{label} of sheet {sheet}"),
                    };
                }
                if label.starts_with("named range ") && label.ends_with(')') {
                    return label.clone();
                }
                return format!("{label} on {sheet}");
            }
            return label.clone();
        } else {
            return self
                .sheet
                .as_ref()
                .map_or_else(|| "the active sheet".into(), |name| format!("sheet {name}"));
        }
        location
    }
    /// Whether it is whole columns without one address.
    fn columns_already(&self) -> bool {
        let label = self.label.as_deref().unwrap_or("");
        label.starts_with("the columns given by ")
            || label.starts_with("column ") && !label.contains(", ")
    }
    fn relative(mut self, label: String) -> Self {
        self.address = None;
        self.label = Some(label);
        self.dynamic = true;
        self.spot = None;
        self.line = None;
        self
    }
    fn open(mut self, label: String) -> Self {
        self.vague = true;
        self.relative(label)
    }
    /// A fixed address, and what the sheet may call it.
    fn fixed(mut self, text: String) -> Self {
        // A whole column has no rows in its address.
        let whole = || {
            let (a, b) = text.split_once(':')?;
            let one = |letters: &str| area(&format!("{letters}1"));
            Some((one(a)?.start.1, one(b)?.start.1))
        };
        self.spot = match area(&text) {
            Some(area) => Some(Spot {
                columns: (area.start.1, area.end.1),
                rows: (area.start.0, area.end.0),
            }),
            None => whole().map(|columns| Spot {
                columns,
                rows: (0, END),
            }),
        };
        self.address = Some(text);
        self
    }
    /// One cell of a column, which a variable holds.
    pub fn one_of(self, name: &str) -> Option<Self> {
        let spot = self.spot.filter(|spot| spot.columns.0 == spot.columns.1)?;
        let row = Row {
            text: format!("of {name}"),
            rows: spot.rows,
            uses: vec![name.to_lowercase()],
        };
        Some(self.in_row(spot.columns.0, &row))
    }
    /// A cell of one column, in a row that the macro computes.
    fn in_row(self, column: u32, row: &Row) -> Self {
        let mut letters = address(0, column);
        letters.pop();
        let mut place = self.relative(format!("column {letters}, row {}", row.text));
        place.spot = Some(Spot {
            columns: (column, column),
            rows: row.rows,
        });
        place.line = Some((column, row.text.clone()));
        place.uses.extend(row.uses.iter().cloned());
        place
    }
    fn shifted(&self, row: i32, col: i32) -> Option<Self> {
        let rect = area(self.address.as_deref()?)?;
        let moved = |(r, c): (u32, u32)| {
            let (r, c) = (r.checked_add_signed(row)?, c.checked_add_signed(col)?);
            (r < 1_048_576 && c < 16_384).then(|| address(r, c))
        };
        let (a, b) = (moved(rect.start)?, moved(rect.end)?);
        let text = if a == b { a } else { format!("{a}:{b}") };
        Some(self.clone().fixed(text))
    }
}

/// A row in words, with the rows that it can be, as far as that is known.
struct Row {
    text: String,
    rows: (u32, u32),
    uses: Vec<String>,
}

const LAST: &str = "the last filled row of column ";
const UPWARD: &str = " found by searching upward";
const RIGHTMOST: &str = "the last filled cell of row ";
/// The cell behind all columns, from which a macro searches to the left.
const EDGE: &str = "the right end of row ";
const SELECTION: &str = "the selection";
/// The last row of a sheet.
const END: u32 = 1_048_575;

/// Variables of modules: what they hold, and how the code writes their names.
pub(super) type Outer = HashMap<String, (Held, String)>;

#[derive(Default)]
pub(super) struct Context {
    pub owners: HashMap<String, String>,
    pub forms: std::collections::HashSet<String>,
    /// UserForm caption from `\x03VBFrame`, keyed by lowercased form module name.
    pub form_titles: HashMap<String, String>,
    /// Visible UserForm control captions from MS-OFORMS, keyed by `(form_lower, control_lower)`.
    pub form_captions: HashMap<(String, String), String>,
    pub sheet_modules: HashMap<String, String>,
    pub workbook: String,
    pub names: HashMap<String, Option<(String, String)>>,
}

#[derive(Default)]
pub(super) struct Places {
    pub values: Values,
    /// How the words show the texts of local paths on this line.
    pub masks: Masks,
    pub aliases: HashMap<String, Place>,
    /// For a variable, the aliases whose words may name it.
    pub users: HashMap<String, Vec<String>>,
    pub append_rows: HashMap<String, (Book, Option<String>, String)>,
    pub with: Vec<Option<Place>>,
    /// For each `With`, whether it names the functions of the worksheet.
    pub functions: Vec<bool>,
    /// For each `With`, what it names where that has no words of its own.
    pub things: Vec<Option<super::words::Thing>>,
    /// Variables whose cells have moved since they were set.
    pub moved: HashSet<String>,
    /// Declared variables and what they hold, and those of the module.
    pub held: HashMap<String, Held>,
    pub outer: std::rc::Rc<Outer>,
    /// Variables of modules that others name with their module, as `module.variable`.
    pub qualified: std::rc::Rc<HashSet<String>>,
    /// The least row that a counter of this procedure can be.
    pub floors: HashMap<String, u32>,
    /// Its texts speak of a password, so that a text with which it compares what people type can be
    /// one, and the variables that get what they type.
    pub login: bool,
    pub typed: HashSet<String>,
    /// How many expressions may still be put into words.
    pub work: std::cell::Cell<usize>,
    pub active: Option<String>,
    pub each: bool,
    pub book: Book,
    pub selection: Option<Place>,
    pub owner: Option<String>,
    /// The code belongs to a form of the user.
    pub form: bool,
}

fn address_or_name(location: &mut Place, s: &str, context: &Context) -> Option<()> {
    if !public(s) || s.is_empty() {
        return None;
    }
    let s = if let Some((sheet, addr)) = s.rsplit_once('!') {
        let sheet = sheet.trim_matches('\'').replace("''", "'");
        if sheet.is_empty() || sheet.contains(['[', ']', '!', ':', ',']) || addr.contains('!') {
            return None;
        }
        location.sheet = Some(sheet);
        location.each = false;
        addr
    } else {
        s
    };
    if s.split(',')
        .all(|part| area(part.trim()).is_some() || whole_axis(part.trim()))
    {
        *location = location.clone().fixed(s.to_string());
    } else if identifier(s) || s.contains('[') && s.ends_with(']') {
        if !location.each
            && location.book == Book::This
            && let Some(Some((sheet, cells))) = context.names.get(&s.to_lowercase())
        {
            if location
                .sheet
                .as_ref()
                .is_some_and(|v| !v.eq_ignore_ascii_case(sheet))
            {
                return None;
            }
            location.sheet = Some(sheet.clone());
            let cells = cells.replace('$', "");
            if let Some(area) = area(&cells) {
                location.spot = Some(Spot {
                    columns: (area.start.1, area.end.1),
                    rows: (area.start.0, area.end.0),
                });
                location.label = Some(format!("named range {s} ({sheet}!{cells})"));
                return Some(());
            }
        }
        location.label = Some(if s.contains('[') {
            format!("table range {s}")
        } else {
            format!("named range {s}")
        });
    } else {
        return None;
    }
    Some(())
}

fn whole_axis(s: &str) -> bool {
    let Some((a, b)) = s.split_once(':') else {
        return false;
    };
    let column = |v: &str| {
        !v.is_empty()
            && v.trim_start_matches('$')
                .bytes()
                .all(|c| c.is_ascii_alphabetic())
            && area(&format!("{v}1")).is_some()
    };
    let row = |v: &str| {
        v.trim_start_matches('$')
            .parse::<u32>()
            .is_ok_and(|n| (1..=1_048_576).contains(&n))
    };
    column(a) && column(b) || row(a) && row(b)
}

impl Places {
    pub fn switch(&mut self, book: Book) {
        self.book = book;
        self.forget_selection();
    }
    fn current(&self) -> Place {
        Place {
            book: self.book.clone(),
            sheet: self.active.clone(),
            each: self.each,
            ..Place::default()
        }
    }
    pub fn forget_selection(&mut self) {
        self.selection = None;
        self.active = None;
        self.each = false;
    }
    fn selected(&self) -> Place {
        self.selection.clone().unwrap_or_else(|| {
            let mut place = self.current().relative(SELECTION.into());
            place.uses.push(CELL.into());
            place
        })
    }
    fn cell(&self) -> Place {
        let selected = self.selected();
        if selected
            .label
            .as_ref()
            .is_some_and(|s| s.starts_with("the end of the list"))
        {
            return selected;
        }
        if let Some(rect) = selected.address.as_deref().and_then(area)
            && rect.start == rect.end
        {
            return selected;
        }
        let mut cell = selected.relative(CELL.into());
        cell.uses.push(CELL.into());
        cell
    }
    pub fn path_text(&self, t: &Words) -> Option<String> {
        if t.key(1) == "."
            && t.key(2) == "path"
            && t.key(3) == "&"
            && self
                .aliases
                .get(t.key(0))
                .is_some_and(|p| p.workbook && p.book == Book::This)
        {
            return Some(format!(
                "{}{}",
                super::values::HOME,
                self.values.path(&t[4..])?
            ));
        }
        self.values.path(t)
    }
    fn letters(&self, t: &Words) -> Option<String> {
        let col = self.values.number(t).or_else(|| {
            let letters = self.values.text(t)?;
            if !letters.bytes().all(|c| c.is_ascii_alphabetic()) {
                return None;
            }
            Some(area(&format!("{letters}1"))?.start.1 as i32 + 1)
        })?;
        if !(1..=16_384).contains(&col) {
            return None;
        }
        let mut text = address(0, col as u32 - 1);
        text.pop();
        Some(text)
    }

    /// The number behind the last filled row of a column, as it is written into a variable.
    /// Do not transfer that explanation to a different sheet or column.
    pub fn append_source(
        &self,
        t: &Words,
        context: &Context,
    ) -> Option<(Book, Option<String>, String)> {
        let (place, n) = self.path(t, context)?;
        let column = place
            .label
            .as_ref()?
            .strip_prefix(LAST)?
            .strip_suffix(UPWARD)?;
        let tail = [".", "row", "+", "1"];
        (t.len() == n + tail.len() && tail.iter().enumerate().all(|(i, k)| t.key(n + i) == *k))
            .then(|| (place.book, place.sheet, column.to_owned()))
    }
    /// A control of the form to which the code belongs, and where its name ends. Such a name is
    /// declared nowhere in the code.
    pub fn control(&self, t: &Words) -> Option<(String, usize)> {
        let at = match (t.key(0), t.key(1)) {
            ("me", ".") => 2,
            _ => 0,
        };
        let own = !matches!(
            t.key(at),
            "application" | "err" | "debug" | "selection" | "me" | "excel" | "vba" | "userform"
        ) && !t.key(at).starts_with("active");
        let name = identifier(t.raw(at)) && t.key(at + 1) == "." && self.holds(t.key(at)).is_none();
        (self.form && own && name && !self.aliases.contains_key(t.key(at)))
            .then(|| (t.raw(at).to_owned(), at + 1))
    }
    /// What a declared variable holds. Names of procedures and of Excel are none.
    pub fn holds(&self, key: &str) -> Option<Held> {
        let outer = || self.outer.get(key).map(|(held, _)| held);
        self.held.get(key).or_else(outer).copied()
    }
    /// Whether an index is a number and not a name: a number itself, or a counter of a loop.
    fn numeric(&self, t: &Words, _: &Context) -> bool {
        let digits = |t: &Words| {
            t.len() == 1 && t.raw(0).bytes().all(|c| c.is_ascii_digit()) && !t.raw(0).is_empty()
        };
        digits(t) || t.len() == 1 && self.floors.contains_key(t.key(0))
    }
    /// An expression in words, while there is room for that.
    pub fn teller<'a>(
        &'a self,
        context: &'a Context,
        symbols: &'a Symbols,
        module: &'a str,
    ) -> Teller<'a> {
        Teller::new(self, context, symbols, module)
    }
    /// The last row or column of a sheet, as `Rows.Count` and `Columns.Count` of any sheet give it.
    fn bottom(&self, t: &Words, context: &Context) -> bool {
        self.outermost(t, "rows", context)
    }
    fn outermost(&self, t: &Words, axis: &str, context: &Context) -> bool {
        let Some(at) = t.len().checked_sub(3) else {
            return false;
        };
        if t.key(at) != axis || t.key(at + 1) != "." || t.key(at + 2) != "count" {
            return false;
        }
        match at {
            0 => true,
            1 => {
                t.key(0) == "."
                    && self
                        .with
                        .last()
                        .is_some_and(|w| w.as_ref().is_some_and(Place::is_sheet))
            }
            _ if t.key(at - 1) == "." => self
                .path(&t[..at - 1], context)
                .is_some_and(|(place, n)| n == at - 1 && place.is_sheet() && !place.workbook),
            _ => false,
        }
    }
    /// The words of a row, and which rows it can be.
    fn row(&self, t: &Words, add: i64, context: &Context) -> Option<Row> {
        let left = self.work.get().checked_sub(t.len() + 1)?;
        self.work.set(left);
        let symbols = Symbols::default();
        let mut teller = self.teller(context, &symbols, "");
        let mut text = teller.say(t).filter(|text| teller.open(text))?;
        let uses: Vec<_> = teller.used.into_iter().collect();
        if add != 0 {
            let simple = t.len() == 1;
            let sign = if add < 0 { '−' } else { '+' };
            text = match simple {
                true => format!("{text} {sign} {}", add.unsigned_abs()),
                false => format!("({text}) {sign} {}", add.unsigned_abs()),
            };
        }
        // `r`, `r + 1` and `r - 1` of a counter that starts at a known row.
        let shift = match (t.len(), t.key(1)) {
            (1, _) => Some(0),
            (3, "+") => t.raw(2).parse::<i64>().ok(),
            (3, "-") => t.raw(2).parse::<i64>().ok().map(|n| -n),
            _ => None,
        };
        let floor = shift
            .and_then(|shift| Some(i64::from(*self.floors.get(t.key(0))?) + shift + add))
            .and_then(|n| u32::try_from(n.max(1) - 1).ok());
        Some(Row {
            text,
            rows: (floor.unwrap_or(0), END),
            uses,
        })
    }
    fn column(&self, base: Place, col: String, row: &Words, context: &Context) -> Option<Place> {
        if row.is_empty() {
            return None;
        }
        let last = row.len() == 1
            && self
                .append_rows
                .get(row.key(0))
                .is_some_and(|(book, sheet, source)| {
                    *book == base.book && *sheet == base.sheet && sheet.is_some() && *source == col
                });
        let letters = area(&format!("{col}1"))?.start.1;
        if let Some(mut words) = self.row(row, 0, context) {
            if last {
                words.rows = (BELOW, BELOW);
                let mut place = base.in_row(letters, &words);
                let label = place.label.as_mut()?;
                label.push_str(" (below the last filled row)");
                return Some(place);
            }
            return Some(base.in_row(letters, &words));
        }
        let detail = if last {
            "below the last filled row found by searching upward"
        } else {
            "in a row found at run time"
        };
        Some(base.open(format!("column {col}, {detail}")))
    }
    /// An address that the macro puts together: `"D" & r & ":G" & r`.
    fn joined(&self, base: Place, t: &Words, context: &Context) -> Option<Place> {
        enum Part {
            Text(String),
            Row(Row),
            Bottom,
        }
        let mut parts = vec![];
        let mut rest = t;
        while !rest.is_empty() {
            let part = &rest[..rest.position("&").unwrap_or(rest.len())];
            parts.push(if let Some(text) = self.values.text(part) {
                Part::Text(text)
            } else if self.bottom(part, context) {
                Part::Bottom
            } else {
                Part::Row(self.row(part, 0, context)?)
            });
            rest = rest.get(part.len() + 1..).unwrap_or_default();
        }
        // Corners: letters, then a row as digits or in words.
        let mut corners: Vec<(u32, Result<u32, Option<Row>>)> = vec![];
        let mut letters = String::new();
        let mut digits = String::new();
        let mut open = true;
        let column = |letters: &str| Some(area(&format!("{letters}1"))?.start.1);
        for part in parts {
            match part {
                Part::Text(text) => {
                    for c in text.chars().filter(|c| *c != '$') {
                        match c {
                            'a'..='z' | 'A'..='Z' if open && digits.is_empty() => letters.push(c),
                            '0'..='9' if open && !letters.is_empty() => digits.push(c),
                            ':' if corners.is_empty() && !digits.is_empty() => {
                                let row: u32 = digits.parse().ok()?;
                                corners.push((column(&letters)?, Ok(row.checked_sub(1)?)));
                                (letters, digits) = Default::default();
                            }
                            ':' if corners.len() == 1 && !open => open = true,
                            _ => return None,
                        }
                    }
                }
                Part::Row(row) if open && digits.is_empty() && !letters.is_empty() => {
                    corners.push((column(&letters)?, Err(Some(row))));
                    letters.clear();
                    open = false;
                }
                Part::Bottom if open && digits.is_empty() && !letters.is_empty() => {
                    corners.push((column(&letters)?, Err(None)));
                    letters.clear();
                    open = false;
                }
                _ => return None,
            }
        }
        if open && !digits.is_empty() {
            let row: u32 = digits.parse().ok()?;
            corners.push((column(&letters)?, Ok(row.checked_sub(1)?)));
        } else if !letters.is_empty() {
            return None;
        }
        let name = |column: u32| {
            let mut name = address(0, column);
            name.pop();
            name
        };
        match &mut corners[..] {
            [(column, Err(None))] => {
                Some(base.relative(format!("the bottom cell of column {}", name(*column))))
            }
            [(column, Err(Some(row)))] => Some(base.in_row(*column, row)),
            [a, b] => {
                let mut uses = vec![];
                let mut corner = |(column, row): &(u32, Result<u32, Option<Row>>)| {
                    Some(match row {
                        Ok(row) => address(*row, *column),
                        Err(None) => format!("{}[the last row of the sheet]", name(*column)),
                        Err(Some(row)) => {
                            uses.extend(row.uses.iter().cloned());
                            format!("{}[{}]", name(*column), row.text)
                        }
                    })
                };
                let (left, right) = (a.0.min(b.0), a.0.max(b.0));
                let top =
                    a.1.as_ref()
                        .map_or_else(|row| row.as_ref().map_or(0, |row| row.rows.0), |row| *row);
                let (a, b) = (corner(a)?, corner(b)?);
                let spot = Spot {
                    columns: (left, right),
                    rows: (top, END),
                };
                let mut place = base.relative(String::new());
                place.label = None;
                place.address = Some(format!("{a}:{b}"));
                place.spot = Some(spot);
                place.uses.extend(uses);
                Some(place)
            }
            _ => None,
        }
    }
    fn range(&self, mut base: Place, args: &Words, context: &Context) -> Option<Place> {
        if !base.is_sheet() {
            return None;
        }
        let first = args.first_arg();
        if first.len() == args.len() {
            if let Some(text) = self.values.text(first) {
                address_or_name(&mut base, &text, context)?
            } else if first.len() == 3
                && first.key(0) == "string literal"
                && first.key(1) == "&"
                && identifier(first.raw(2))
                && let Some(col) = self.letters(&first[..1])
            {
                return self.column(base, col, &first[2..], context);
            } else {
                let given = base.clone();
                let joined = self.joined(base, first, context);
                return joined.or_else(|| self.given(given, "cells", first, context));
            }
        } else {
            let second = &args[first.len() + 1..];
            if first.len() == 1
                && first.key(0) == "activecell"
                && second.len() == 6
                && second.key(0) == "activecell"
                && second.key(1) == "."
                && second.key(2) == "end"
                && second.key(3) == "("
            {
                let cell = self.cell();
                if base.book != cell.book || base.sheet.is_some() && cell.sheet != base.sheet {
                    return None;
                }
                let dir = match second.key(4) {
                    "xldown" => "down",
                    "xlup" => "up",
                    "xltoright" => "right",
                    "xltoleft" => "left",
                    _ => return None,
                };
                let start = cell.address.as_deref().unwrap_or("the active cell");
                let label = format!("the range from {start} {dir} to the end of the region");
                return Some(cell.relative(label));
            }
            if let (Some(a), Some(b)) = (self.values.text(first), self.values.text(second)) {
                let value = format!("{a}:{b}");
                area(&value)?;
                return Some(base.fixed(value));
            }
            return self.between(base, first, second, context);
        }
        Some(base)
    }
    /// Cells, rows or columns whose address only the macro knows.
    fn given(&self, base: Place, what: &str, t: &Words, context: &Context) -> Option<Place> {
        let row = self.row(t, 0, context)?;
        let mut place = base.relative(format!("the {what} given by {}", row.text));
        place.uses.extend(row.uses);
        Some(place)
    }
    /// The area between two cells, each in a row or at an address that is known in words.
    fn between(&self, base: Place, a: &Words, b: &Words, context: &Context) -> Option<Place> {
        // The words of a corner, whether they can stand in an address, and the variables in them.
        let corner = |t: &Words| {
            if let Some(text) = self.values.text(t) {
                return area(&text).map(|_| (text.replace('$', ""), true, vec![]));
            }
            let (place, n) = self.path(t, context)?;
            let same =
                place.sheet == base.sheet && place.book == base.book && place.holder == base.holder;
            if n != t.len() || !same || place.vague || place.facet.is_some() {
                return None;
            }
            if let Some(text) = &place.address {
                return Some((text.clone(), area(text).is_some(), place.uses));
            }
            let letters = |column: u32| {
                let mut letters = address(0, column);
                letters.pop();
                letters
            };
            if let Some((column, row)) = &place.line {
                return Some((format!("{}[{row}]", letters(*column)), true, place.uses));
            }
            if let Some(row) = place.last_row() {
                let label = place.label.as_ref()?.strip_prefix(LAST)?;
                let column = label.strip_suffix(UPWARD)?;
                return Some((format!("{column}[{row}]"), true, place.uses));
            }
            let label = place.label.filter(|s| !s.starts_with("named range "))?;
            Some((label, false, place.uses))
        };
        let ((a, first, one), (b, second, two)) = (corner(a)?, corner(b)?);
        if !first || !second {
            let mut place = base.relative(format!("the cells from {a} to {b}"));
            place.uses.extend(one.into_iter().chain(two));
            return Some(place);
        }
        if let Some(fixed) = area(&format!("{a}:{b}")) {
            let text = format!(
                "{}:{}",
                address(fixed.start.0, fixed.start.1),
                address(fixed.end.0, fixed.end.1)
            );
            return Some(base.fixed(text));
        }
        let mut place = base.relative(String::new());
        place.label = None;
        place.address = Some(format!("{a}:{b}"));
        place.uses.extend(one.into_iter().chain(two));
        Some(place)
    }
    /// A cell counted from the upper left corner of an area, as `.Cells(i, 3)` of a named range.
    fn inside(&self, base: Place, row: &Words, col: &Words, context: &Context) -> Option<Place> {
        let spot = base.spot?;
        let n = u32::try_from(self.values.number(col)?)
            .ok()?
            .checked_sub(1)?;
        let column = spot.columns.0.checked_add(n).filter(|&c| c < 16_384)?;
        let sheet = Place {
            address: None,
            label: None,
            spot: None,
            ..base
        };
        if let Some(n) = self.values.number(row) {
            let at = spot
                .rows
                .0
                .checked_add(u32::try_from(n).ok()?.checked_sub(1)?)?;
            return (at <= END).then(|| sheet.fixed(address(at, column)));
        }
        let mut words = self.row(row, i64::from(spot.rows.0), context)?;
        words.rows = match column <= spot.columns.1 {
            true => spot.rows,
            false => (spot.rows.0, END),
        };
        Some(sheet.in_row(column, &words))
    }
    /// A cell so many rows and columns away.
    fn away(&self, base: Place, rows: &Words, columns: &Words, context: &Context) -> Option<Place> {
        let number = |t: &Words| {
            if t.is_empty() {
                Some(0)
            } else {
                self.values.number(t)
            }
        };
        if let (Some(rows), Some(columns)) = (number(rows), number(columns)) {
            if base.address.is_some() && base.spot.is_some() {
                return base.shifted(rows, columns);
            }
            if let Some((column, row)) = &base.line {
                let column = column.checked_add_signed(columns).filter(|&c| c < 16_384)?;
                let sign = if rows < 0 { '−' } else { '+' };
                let text = match rows {
                    0 => row.clone(),
                    n => format!("{row} {sign} {}", n.unsigned_abs()),
                };
                let rows = base.spot.map_or((0, END), |spot| spot.rows);
                let row = Row {
                    text,
                    rows,
                    uses: vec![],
                };
                return Some(base.clone().in_row(column, &row));
            }
            if base.address.is_some() || !base.dynamic {
                return None;
            }
        }
        let at = base.label.clone()?;
        if base.vague || at.starts_with("a r") {
            return Some(base.open("a range at an offset".into()));
        }
        let mut uses = vec![];
        let mut way = |t: &Words, one: &str, many: &str, ahead: [&str; 2]| -> Option<String> {
            Some(match number(t) {
                Some(0) => String::new(),
                Some(1) => ahead[1].to_owned(),
                Some(-1) => ahead[0].to_owned(),
                Some(n) => {
                    let way = if n < 0 { ahead[0] } else { ahead[1] };
                    format!("{} {many} {way}", n.unsigned_abs())
                }
                None => {
                    let row = self.row(t, 0, context)?;
                    uses.extend(row.uses);
                    format!("{} {one}s {}", row.text, ahead[1])
                }
            })
        };
        let down = way(rows, "row", "rows", ["above", "below"]);
        let across = way(
            columns,
            "column",
            "columns",
            ["to the left of", "to the right of"],
        );
        let (Some(down), Some(across)) = (down, across) else {
            return Some(base.open("a range at an offset".into()));
        };
        let label = match (down.is_empty(), across.is_empty()) {
            (true, true) => return Some(base),
            (false, true) => format!("the cell {down} {at}"),
            (true, false) => format!("the cell {across} {at}"),
            (false, false) => format!("the cell {down} and {across} {at}"),
        };
        let mut place = base.relative(label);
        place.uses.extend(uses);
        Some(place)
    }

    fn member(
        &self,
        mut base: Place,
        word: &str,
        raw: &str,
        args: &Words,
        context: &Context,
    ) -> Option<Place> {
        match word {
            // A number is a position, which says nothing about the name.
            "sheets" | "worksheets"
                if base.workbook && !args.is_empty() && self.numeric(args, context) =>
            {
                let row = self.row(args, 0, context)?;
                base.workbook = false;
                base.holder = Some(format!("at position {}", row.text));
                base.uses.extend(row.uses);
                base.dynamic = true;
            }
            "sheets" | "worksheets" if base.workbook => {
                base.workbook = false;
                if let Some(name) = self.values.text(args) {
                    if !public(&name) || name.trim().is_empty() {
                        return None;
                    }
                    base.sheet = Some(name);
                } else {
                    // A name that the macro puts together, or a variable with a name or a position.
                    if args.is_empty() || args.key(0) == "array" {
                        return None;
                    }
                    let row = self.row(args, 0, context)?;
                    base.holder = Some(format!("given by {}", row.text));
                    base.uses.extend(row.uses);
                    base.dynamic = true;
                }
            }
            "range" if base.is_sheet() => base = self.range(base, args, context)?,
            "range"
                if !base.is_sheet()
                    && !base.workbook
                    && base.facet.is_none()
                    && self
                        .values
                        .text(args)
                        .is_some_and(|s| s.eq_ignore_ascii_case("A1")) =>
            {
                if let Some(a) = base.address.as_deref().and_then(area) {
                    base = base.fixed(address(a.start.0, a.start.1));
                }
            }
            "bracket" if base.is_sheet() => {
                address_or_name(&mut base, &raw[1..raw.len() - 1], context)?
            }
            "cells" if base.is_sheet() => {
                if args.is_empty() {
                    base.label = Some("all cells".into())
                } else {
                    let row = args.arg("rowindex", 0);
                    let col = args.arg("columnindex", 1);
                    let r = self.values.number(row);
                    if let Some(letters) = self.letters(col) {
                        if let Some(n) = r {
                            if !(1..=1_048_576).contains(&n) {
                                return None;
                            }
                            return Some(base.fixed(format!("{letters}{n}")));
                        } else if self.bottom(row, context) {
                            base = base.relative(format!("the bottom cell of column {letters}"));
                        } else {
                            return self.column(base, letters, row, context);
                        }
                    } else if self.outermost(col, "columns", context) {
                        let row = self.row(row, 0, context)?;
                        base = base.relative(format!("{EDGE}{}", row.text));
                        base.uses.extend(row.uses);
                    } else if col.is_empty() || col.key(0) == "string literal" {
                        return None;
                    } else {
                        let across = self.row(col, 0, context);
                        let down = match r {
                            Some(n) if (1..=1_048_576).contains(&n) => Some(Row {
                                text: n.to_string(),
                                rows: (0, 0),
                                uses: vec![],
                            }),
                            Some(_) => return None,
                            None => self.row(row, 0, context),
                        };
                        return Some(match (down, across) {
                            (Some(down), Some(across)) => {
                                let label = format!("row {}, column {}", down.text, across.text);
                                let mut place = base.relative(label);
                                place.uses.extend(down.uses.into_iter().chain(across.uses));
                                place
                            }
                            (Some(down), None) if r.is_some() => base
                                .open(format!("row {}, in a column found at run time", down.text)),
                            _ => return None,
                        });
                    }
                }
            }
            "cells" if base.spot.is_some() && !args.is_empty() => {
                let (row, col) = (args.arg("rowindex", 0), args.arg("columnindex", 1));
                return self.inside(base, row, col, context);
            }
            "rows" | "columns" if base.is_sheet() => {
                let Some(axis) = self.values.text(args) else {
                    // A variable can hold a number, letters or both ends of an area.
                    let counter = word == "rows" || self.numeric(args, context);
                    if args.is_empty() {
                        return None;
                    } else if !counter || args.position("&").is_some() {
                        return self.given(base, word, args, context);
                    }
                    let row = self.row(args, 0, context)?;
                    let axis = word.trim_end_matches('s');
                    let mut place = base.relative(format!("{axis} {}", row.text));
                    place.uses.extend(row.uses);
                    return Some(place);
                };
                // A number counts columns here, while an address has their letters.
                let axis = match axis.parse::<u32>() {
                    Ok(n) if word == "columns" => {
                        let mut letters = address(0, n.checked_sub(1).filter(|&c| c < 16_384)?);
                        letters.pop();
                        letters
                    }
                    _ => axis,
                };
                let axis = if axis.contains(':') {
                    axis
                } else {
                    format!("{axis}:{axis}")
                };
                if !whole_axis(&axis) {
                    return None;
                }
                return Some(base.fixed(axis));
            }
            "interior" | "font" | "borders"
                if base.facet.is_none() && !base.is_sheet() && !base.workbook =>
            {
                base.facet = Some(word.to_owned());
            }
            // Nothing that a fill or a font has is a place.
            _ if base.facet.is_some() => return None,
            // A part of an area, counted from its first row or column.
            "rows" | "columns" if base.address.is_some() && !args.is_empty() => {
                let area = area(base.address.as_deref()?)?;
                let n = u32::try_from(self.values.number(args)?)
                    .ok()?
                    .checked_sub(1)?;
                let (a, b) = match word {
                    "rows" => {
                        let row = area.start.0.checked_add(n).filter(|&row| row <= END)?;
                        ((row, area.start.1), (row, area.end.1))
                    }
                    _ => {
                        let column = area.start.1.checked_add(n).filter(|&c| c < 16_384)?;
                        ((area.start.0, column), (area.end.0, column))
                    }
                };
                let (a, b) = (address(a.0, a.1), address(b.0, b.1));
                let text = if a == b { a } else { format!("{a}:{b}") };
                return Some(base.fixed(text));
            }
            "entirecolumn" if args.is_empty() && base.columns_already() => {}
            "entirecolumn" if base.spot.is_some() && args.is_empty() => {
                let (left, right) = base.spot?.columns;
                let name = |column: u32| {
                    let mut name = address(0, column);
                    name.pop();
                    name
                };
                let mut sheet = base;
                (sheet.address, sheet.label, sheet.line) = (None, None, None);
                return Some(sheet.fixed(format!("{}:{}", name(left), name(right))));
            }
            "entirerow" if !base.is_sheet() && !base.workbook && args.is_empty() => {
                if let Some((_, row)) = &base.line {
                    let label = format!("row {row}");
                    base = base.relative(label);
                } else if let Some(area) = base.address.as_deref().and_then(area) {
                    let (a, b) = (area.start.0 + 1, area.end.0 + 1);
                    base.address = Some(format!("{a}:{b}"));
                    base.spot = None;
                } else {
                    let label = format!("the whole row of {}", base.label.as_ref()?);
                    base = base.relative(label);
                }
            }
            "listobjects" | "pivottables" if base.is_sheet() => {
                let name = self.values.text(args).filter(|s| public(s))?;
                base.label = Some(if word == "listobjects" {
                    format!("table {name}")
                } else {
                    format!("pivot table {name}")
                });
            }
            "names" if base.workbook || base.is_sheet() => {
                base.workbook = false;
                address_or_name(&mut base, &self.values.text(args)?, context)?;
            }
            "referstorange"
                if base
                    .label
                    .as_ref()
                    .is_some_and(|s| s.starts_with("named range ")) => {}
            "range" | "databodyrange" | "headerrowrange"
                if base.label.as_ref().is_some_and(|s| s.starts_with("table "))
                    && args.is_empty() =>
            {
                if word != "range" {
                    let part = if word == "databodyrange" {
                        "data rows"
                    } else {
                        "header"
                    };
                    base.label = Some(format!("{part} of {}", base.label?))
                }
            }
            "end" if args.len() == 1 || args.len() == 2 && args.key(0) == "-" => {
                // Code that runs without the names of Excel's constants has their numbers.
                let direction = match (args.len(), args.key(args.len() - 1)) {
                    (1, "xldown") | (2, "4121") => "down",
                    (1, "xlup") | (2, "4162") => "up",
                    (1, "xltoright") | (2, "4161") => "right",
                    (1, "xltoleft") | (2, "4159") => "left",
                    _ => return None,
                };
                if let Some(label) = &base.label
                    && let Some(col) = label.strip_prefix("the bottom cell of column ")
                    && direction == "up"
                {
                    let label = format!("{LAST}{col}{UPWARD}");
                    base = base.relative(label);
                } else if let Some(label) = &base.label
                    && let Some(row) = label.strip_prefix(EDGE)
                    && direction == "left"
                {
                    let label = format!("{RIGHTMOST}{row}");
                    base = base.relative(label);
                } else if let Some(label) = &base.label
                    && base.address.is_none()
                    && !base.vague
                {
                    let label = if label == CELL
                        || label == SELECTION
                        || (!label.starts_with("the end of the list") && label.len() <= 80)
                    {
                        format!("the end of the list from {label} going {direction}")
                    } else {
                        format!("the end of the list going {direction}")
                    };
                    base = base.relative(label);
                } else {
                    let at = base.address.as_deref()?;
                    // Searching upward from below all data finds the last filled row.
                    let bottom = area(at).filter(|area| {
                        area.start == area.end && matches!(area.start.0, 65_535 | END)
                    });
                    if let Some(area) = bottom.filter(|_| direction == "up") {
                        let mut letters = address(0, area.start.1);
                        letters.pop();
                        return Some(base.relative(format!("{LAST}{letters}{UPWARD}")));
                    }
                    // The same to the left, from behind all columns of the old or the new format.
                    let edge = area(at).filter(|area| {
                        area.start == area.end && matches!(area.start.1, 255 | 16_383)
                    });
                    if let Some(area) = edge.filter(|_| direction == "left") {
                        let row = area.start.0 + 1;
                        return Some(base.relative(format!("{RIGHTMOST}{row}")));
                    }
                    let label = format!("the end of the list from {at} going {direction}");
                    base = base.relative(label);
                }
            }
            "pivotcache"
                if base
                    .label
                    .as_ref()
                    .is_some_and(|s| s.starts_with("pivot table ")) => {}
            "usedrange" if base.is_sheet() => base = base.relative("the used range".into()),
            "currentregion" if !base.is_sheet() && !base.workbook => {
                let at = base.address.as_deref().unwrap_or("the selection");
                let label = format!("the region around {at}");
                base = base.relative(label);
            }
            "offset" if !base.is_sheet() && !base.workbook => {
                let (rows, columns) = (args.arg("rowoffset", 0), args.arg("columnoffset", 1));
                base = self.away(base, rows, columns, context)?;
            }
            "resize" if !base.is_sheet() && !base.workbook => {
                let size = |t: &Words| match t.is_empty() {
                    true => Some(None),
                    false => self.values.number(t).map(Some),
                };
                let area = base.address.as_deref().and_then(area);
                let sizes = (
                    size(args.arg("rowsize", 0)),
                    size(args.arg("columnsize", 1)),
                );
                if let (Some(area), (Some(rows), Some(columns))) = (area, sizes) {
                    let end = |start: u32, end: u32, size: Option<i32>, most: u32| match size {
                        None => Some(end),
                        Some(n) => start
                            .checked_add(u32::try_from(n).ok()?.checked_sub(1)?)
                            .filter(|&n| n < most),
                    };
                    let bottom = end(area.start.0, area.end.0, rows, 1_048_576)?;
                    let right = end(area.start.1, area.end.1, columns, 16_384)?;
                    let (a, b) = (address(area.start.0, area.start.1), address(bottom, right));
                    let text = if a == b { a } else { format!("{a}:{b}") };
                    return Some(base.fixed(text));
                }
                // So many columns of a row that only the macro knows.
                if let (Some((left, row)), Some(spot)) = (&base.line, base.spot)
                    && let (Some(None | Some(1)), Some(Some(n))) = sizes
                {
                    let right = left.checked_add(u32::try_from(n).ok()?.checked_sub(1)?)?;
                    let right = (right < 16_384).then_some(right)?;
                    let letters = |column: u32| {
                        let mut letters = address(0, column);
                        letters.pop();
                        letters
                    };
                    let text = format!("{}[{row}]:{}[{row}]", letters(*left), letters(right));
                    let columns = (*left, right);
                    let mut place = base.relative(String::new());
                    place.label = None;
                    place.address = Some(text);
                    place.spot = Some(Spot { columns, ..spot });
                    return Some(place);
                }
                // A size that the macro computes, from one cell on.
                let (rows, columns) = (args.arg("rowsize", 0), args.arg("columnsize", 1));
                let from = area
                    .filter(|area| area.start == area.end)
                    .map(|_| base.address.clone());
                let size = |t: &Words| match t.is_empty() {
                    true => Some(Row {
                        text: "1".into(),
                        rows: (0, 0),
                        uses: vec![],
                    }),
                    false => self.row(t, 0, context),
                };
                let words = from
                    .flatten()
                    .and_then(|at| Some((at, size(rows)?, size(columns)?)));
                let Some((at, rows, columns)) = words else {
                    return Some(base.open("a resized range".into()));
                };
                let apart = |text: &str| match text.contains(' ') {
                    true => format!("({text})"),
                    false => text.to_owned(),
                };
                let label = format!(
                    "{} rows and {} columns from {at}",
                    apart(&rows.text),
                    apart(&columns.text)
                );
                base = base.relative(label);
                base.uses.extend(rows.uses.into_iter().chain(columns.uses))
            }
            _ => return None,
        }
        Some(base)
    }

    /// Consume the longest supported object path. The remaining tokens must
    /// describe an exact method or property before an action can be asserted.
    pub fn path(&self, t: &Words, context: &Context) -> Option<(Place, usize)> {
        // Excel's own name in front changes nothing.
        if t.key(0) == "application"
            && t.key(1) == "."
            && matches!(
                t.key(2),
                "range"
                    | "cells"
                    | "rows"
                    | "columns"
                    | "activecell"
                    | "selection"
                    | "activesheet"
                    | "activeworkbook"
                    | "thisworkbook"
                    | "worksheets"
                    | "sheets"
                    | "workbooks"
                    | "names"
            )
        {
            return self.path(&t[2..], context).map(|(place, n)| (place, n + 2));
        }
        let (mut base, mut i) = match t.key(0) {
            "." => (self.with.last()?.clone()?, 0),
            "activeworkbook" => (
                Place {
                    book: self.book.clone(),
                    workbook: true,
                    ..Place::default()
                },
                1,
            ),
            "thisworkbook" => (
                Place {
                    workbook: true,
                    ..Place::default()
                },
                1,
            ),
            "me" => (Place::sheet(Some(self.owner.clone()?)), 1),
            "activesheet" => (self.current(), 1),
            "selection" => (self.selected(), 1),
            "activecell" => (self.cell(), 1),
            k if self.aliases.contains_key(k) => (self.aliases[k].clone(), 1),
            // A variable whose type says that it holds a sheet or cells, but not which ones.
            k if t.key(1) != "(" && self.holds(k) == Some(Held::Sheet) => (
                Place {
                    holder: Some(format!("in {}", t.raw(0))),
                    uses: vec![k.to_owned()],
                    dynamic: true,
                    loose: true,
                    ..Place::default()
                },
                1,
            ),
            k if t.key(1) != "(" && self.holds(k) == Some(Held::Cells) => (
                Place {
                    label: Some(t.raw(0).to_owned()),
                    uses: vec![k.to_owned()],
                    dynamic: true,
                    loose: true,
                    ..Place::default()
                },
                1,
            ),
            k if context.owners.contains_key(k) => {
                (Place::sheet(Some(context.owners[k].clone())), 1)
            }
            k => {
                let mut sheet = self.owner.clone().or_else(|| self.active.clone());
                if k == "range"
                    && t.key(1) == "("
                    && let Some(name) = self.values.text(t[1..].arguments().0)
                    && context.names.contains_key(&name.to_lowercase())
                {
                    sheet = None;
                }
                let start = match k {
                    "sheets" | "worksheets" | "names" => Place {
                        workbook: true,
                        book: self.book.clone(),
                        ..Place::default()
                    },
                    "bracket" | "range" | "cells" | "columns" | "rows" | "listobjects"
                    | "pivottables" | "usedrange" => Place {
                        book: if self.owner.is_some() {
                            Book::This
                        } else {
                            self.book.clone()
                        },
                        sheet,
                        each: self.owner.is_none() && self.each,
                        ..Place::default()
                    },
                    _ => return None,
                };
                let (args, rest) = t[1..].arguments();
                (
                    self.member(start, k, t.raw(0), args, context)?,
                    t.len() - rest.len(),
                )
            }
        };
        while t.key(i) == "." && i + 1 < t.len() {
            let (args, rest) = t[i + 2..].arguments();
            let Some(place) = self.member(base.clone(), t.key(i + 1), t.raw(i + 1), args, context)
            else {
                break;
            };
            base = place;
            i = t.len() - rest.len();
        }
        Some((base, i))
    }
}
