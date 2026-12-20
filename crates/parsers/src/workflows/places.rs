//! Resolve only paths with a known Excel receiver. A suffix of an unknown
//! object (notably another workbook) cannot become a reference into this file.
use super::{
    lex::{Syntax, Words, identifier},
    values::{Values, public},
};
use crate::spreadsheet::{address, area};
use std::collections::HashMap;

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
    pub fn display(&self) -> String {
        match self {
            Self::This => "this workbook".into(),
            Self::Opened(name) => format!("workbook {name}"),
            Self::New => "the new workbook".into(),
            Self::Unknown => "the active workbook".into(),
        }
    }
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
    fn location(&self) -> String {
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
                if (label.starts_with("column ") || label.starts_with("row "))
                    && let Some((axis, detail)) = label.split_once(", ")
                {
                    return format!("{axis} of sheet {sheet}, {detail}");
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
    fn relative(mut self, label: String) -> Self {
        self.address = None;
        self.label = Some(label);
        self.dynamic = true;
        self
    }
    fn shifted(&self, row: i32, col: i32) -> Option<Self> {
        let rect = area(self.address.as_deref()?)?;
        let moved = |(r, c): (u32, u32)| {
            let (r, c) = (r.checked_add_signed(row)?, c.checked_add_signed(col)?);
            (r < 1_048_576 && c < 16_384).then(|| address(r, c))
        };
        let (a, b) = (moved(rect.start)?, moved(rect.end)?);
        Some(Self {
            address: Some(if a == b { a } else { format!("{a}:{b}") }),
            ..self.clone()
        })
    }
}

#[derive(Default)]
pub(super) struct Context {
    pub owners: HashMap<String, String>,
    pub forms: std::collections::HashSet<String>,
    pub sheet_modules: HashMap<String, String>,
    pub workbook: String,
    pub names: HashMap<String, Option<(String, String)>>,
}

#[derive(Default)]
pub(super) struct Places {
    pub values: Values,
    pub aliases: HashMap<String, Place>,
    pub append_rows: HashMap<String, (Book, Option<String>, String)>,
    pub with: Vec<Option<Place>>,
    pub active: Option<String>,
    pub each: bool,
    pub book: Book,
    pub selection: Option<Place>,
    pub owner: Option<String>,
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
        location.address = Some(s.to_string());
    } else if identifier(s) || s.contains('[') && s.ends_with(']') {
        if !location.each
            && location.book == Book::This
            && let Some(Some((sheet, _))) = context.names.get(&s.to_lowercase())
        {
            if location
                .sheet
                .as_ref()
                .is_some_and(|v| !v.eq_ignore_ascii_case(sheet))
            {
                return None;
            }
            location.sheet = Some(sheet.clone());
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
        self.selection
            .clone()
            .unwrap_or_else(|| self.current().relative("the selection".into()))
    }
    fn cell(&self) -> Place {
        let mut selected = self.selected();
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
        selected = selected.relative("the active cell".into());
        selected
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

    /// The standard append idiom searches up from the bottom of one column.
    /// Do not transfer that explanation to a different sheet or column.
    pub fn append_source(&self, t: &Words) -> Option<(Book, Option<String>, String)> {
        let mut inner = None;
        let adjusted;
        let t = if t.len() == 19 && t.key(0) == "." && t.key(3) == "." {
            let p = self.with.last()?.as_ref()?.clone();
            if !p.is_sheet() {
                return None;
            }
            inner = Some(p);
            adjusted = t
                .iter()
                .enumerate()
                .filter(|(i, _)| !matches!(i, 0 | 3))
                .map(|(_, v)| v.clone())
                .collect::<Vec<_>>();
            adjusted.as_slice()
        } else {
            t
        };
        if t.len() != 17
            || ![
                "cells", "(", "rows", ".", "count", ",", "", ")", ".", "end", "(", "xlup", ")",
                ".", "row", "+", "1",
            ]
            .iter()
            .enumerate()
            .all(|(i, k)| k.is_empty() || t.key(i) == k.trim())
        {
            return None;
        }
        let col = self.letters(&t[6..7])?;
        if let Some(p) = inner {
            return Some((p.book, p.sheet, col));
        }
        if self.owner.is_some() {
            Some((Book::This, self.owner.clone(), col))
        } else {
            Some((self.book.clone(), self.active.clone(), col))
        }
    }
    fn column(&self, base: Place, col: String, row: &Words) -> Option<Place> {
        if row.len() != 1 || !identifier(row.raw(0)) {
            return None;
        }
        let last = self
            .append_rows
            .get(row.key(0))
            .is_some_and(|(book, sheet, source)| {
                *book == base.book && *sheet == base.sheet && sheet.is_some() && *source == col
            });
        let detail = if last {
            "below the last filled row found by searching upward"
        } else {
            "in a row found at run time"
        };
        Some(base.relative(format!("column {col}, {detail}")))
    }
    fn range(&self, mut base: Place, args: &Words, context: &Context) -> Option<Place> {
        if !base.is_sheet() {
            return None;
        }
        let first = args.first_arg();
        if first.len() == args.len() {
            if let Some(text) = self.values.text(first) {
                address_or_name(&mut base, &text, context)?
            } else if first.len() == 3 && first.key(0) == "string literal" && first.key(1) == "&" {
                let letters = first.raw(0).trim_matches('"');
                if !letters.bytes().all(|c| c.is_ascii_alphabetic()) {
                    return None;
                }
                let col = self.letters(&first[..1])?;
                return self.column(base, col, &first[2..]);
            } else {
                return None;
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
            let a = self.values.text(first)?;
            let b = self.values.text(second)?;
            let value = format!("{a}:{b}");
            area(&value)?;
            base.address = Some(value);
        }
        Some(base)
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
            "sheets" | "worksheets" if base.workbook => {
                // A number is the position of a sheet and says nothing about its name.
                if self.values.number(args).is_some() {
                    return None;
                }
                let name = self.values.text(args)?;
                if !public(&name) || name.trim().is_empty() {
                    return None;
                }
                base.sheet = Some(name);
                base.workbook = false;
            }
            "range" if base.is_sheet() => base = self.range(base, args, context)?,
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
                            base.address = Some(format!("{letters}{n}"));
                        } else if row.len() == 3
                            && row.key(0) == "rows"
                            && row.key(1) == "."
                            && row.key(2) == "count"
                        {
                            base = base.relative(format!("the bottom cell of column {letters}"));
                        } else {
                            return self.column(base, letters, row);
                        }
                    } else if let Some(n) = r
                        && (1..=1_048_576).contains(&n)
                        && col.len() == 1
                        && identifier(col.raw(0))
                    {
                        base = base.relative(format!("row {n}, in a column found at run time"));
                    } else {
                        return None;
                    }
                }
            }
            "rows" | "columns" if base.is_sheet() => {
                let mut axis = self.values.text(args)?;
                // A number counts columns here, while an address has their letters.
                if word == "columns"
                    && let Ok(n) = axis.parse::<u32>()
                {
                    let column = n.checked_sub(1).filter(|&c| c < 16_384)?;
                    axis = address(0, column);
                    axis.pop();
                }
                let axis = if axis.contains(':') {
                    axis
                } else {
                    format!("{axis}:{axis}")
                };
                if !whole_axis(&axis) {
                    return None;
                }
                base.address = Some(axis)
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
            "end" if args.len() == 1 => {
                if let Some(label) = &base.label
                    && let Some(col) = label.strip_prefix("the bottom cell of column ")
                    && args.key(0) == "xlup"
                {
                    let label =
                        format!("the last filled row of column {col} found by searching upward");
                    base = base.relative(label);
                } else {
                    let at = base.address.as_deref()?;
                    let direction = match args.key(0) {
                        "xldown" => "down",
                        "xlup" => "up",
                        "xltoright" => "right",
                        "xltoleft" => "left",
                        _ => return None,
                    };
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
            "offset" => {
                let amount = |index| {
                    let arg = args.arg(
                        if index == 0 {
                            "rowoffset"
                        } else {
                            "columnoffset"
                        },
                        index,
                    );
                    if arg.is_empty() {
                        Some(0)
                    } else {
                        self.values.number(arg)
                    }
                };
                if base.address.is_some() {
                    base = base.shifted(amount(0)?, amount(1)?)?
                } else if base.dynamic {
                    let label = if let Some(at) = &base.label
                        && (at.starts_with("the end of the list")
                            || at.starts_with("the last filled row"))
                    {
                        match (amount(0), amount(1)) {
                            (Some(1), Some(0)) => format!("the cell below {at}"),
                            (Some(0), Some(1)) => format!("the cell to the right of {at}"),
                            (Some(n), Some(0)) if n > 1 => format!("the cell {n} rows below {at}"),
                            _ => "a range at an offset".into(),
                        }
                    } else {
                        "a range at an offset".into()
                    };
                    base = base.relative(label)
                } else {
                    return None;
                }
            }
            "resize" if !base.is_sheet() && !base.workbook => {
                base = base.relative("a resized range".into())
            }
            _ => return None,
        }
        Some(base)
    }

    /// Consume the longest supported object path. The remaining tokens must
    /// describe an exact method or property before an action can be asserted.
    pub fn path(&self, t: &Words, context: &Context) -> Option<(Place, usize)> {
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
