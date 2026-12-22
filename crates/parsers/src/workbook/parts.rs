//! What the workbook says about itself: all its sheets with their state, its names, and the other
//! files that it takes values from.
use super::{
    formula::{Axis, Corner, Token, pieces},
    package::Package,
};
use crate::{
    folders,
    sheet_media::attribute,
    spreadsheet::area,
    visibility::{away, flagged},
};
use calamine::Dimensions;
use std::collections::{HashMap, HashSet};

/// A name that somebody gave to cells, a value or a formula.
#[derive(Clone, Debug)]
pub(super) struct Name {
    pub name: String,
    /// What it stands for, without the sign of equality.
    pub text: String,
    pub hidden: bool,
}

impl Name {
    /// A defined name stores relative axes with respect to A1. Excel applies those
    /// offsets at the cell using the name. A dollar sign fixes only its own axis.
    pub fn at(&self, caller: (u32, u32)) -> Option<(Option<&str>, Corner, Corner)> {
        let mut tokens = pieces(&self.text);
        let (Token::Place { sheet, first, last }, _) = tokens.next()? else {
            return None;
        };
        if tokens.next().is_some() {
            return None;
        }
        Some((sheet, first.shifted(caller)?, last.shifted(caller)?))
    }

    /// The sheet and the cells, when the name stands for nothing else.
    pub fn place(&self) -> Option<(String, Dimensions)> {
        place(&self.text)
    }
}

/// The sheet and the cells of a reference such as `'My sheet'!$A$2:$A$9`.
pub(super) fn place(text: &str) -> Option<(String, Dimensions)> {
    let (sheet, cells) = text.rsplit_once('!')?;
    Some((unquoted(sheet)?, area(cells)?))
}

/// Whether a formula means other cells when it stands in another cell, for want of a `$`.
pub(super) fn moves(formula: &str) -> bool {
    let free = |axis: Option<Axis>| axis.is_some_and(|axis| !axis.fixed);
    pieces(formula).any(|(token, _)| match token {
        Token::Place { first, last, .. } => [first.row, first.column, last.row, last.column]
            .into_iter()
            .any(free),
        _ => false,
    })
}

/// The name of a sheet from a reference. Nothing for a sheet of another file.
pub(super) fn unquoted(sheet: &str) -> Option<String> {
    let name = match sheet.strip_prefix('\'') {
        Some(rest) => rest.strip_suffix('\'')?.replace("''", "'"),
        None => sheet.to_owned(),
    };
    // Excel allows none of the first three in the name of a sheet. The others part a list.
    let plain = !name.is_empty() && !name.contains(['[', ']', ':']);
    (plain && (sheet.starts_with('\'') || !name.contains([',', '(', ')', '\'']))).then_some(name)
}

#[derive(Default)]
pub(super) struct Parts {
    /// Local names count hidden sheets too. Sheet names are case insensitive in Excel.
    tabs: HashMap<String, usize>,
    away: HashSet<String>,
    names: Vec<Name>,
    /// Names by their text in small letters, for one sheet or for all of them.
    known: HashMap<(Option<usize>, String), usize>,
    /// The names of other files, in the order that `[1]` in a formula counts.
    files: Vec<std::sync::Arc<str>>,
}

const BOOK: &str = "xl/workbook.xml";

impl Parts {
    /// Whether the workbook has a hidden sheet with this name.
    pub fn hides(&self, sheet: &str) -> bool {
        self.away.contains(&sheet.to_lowercase())
    }

    /// Whether the workbook hides any sheet.
    pub fn has_hidden_sheets(&self) -> bool {
        !self.away.is_empty()
    }

    /// Every defined name matching `name` regardless of scope or visibility.
    pub fn named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Name> {
        self.names
            .iter()
            .filter(move |item| item.name.eq_ignore_ascii_case(name))
    }

    /// What a name stands for in a formula of this sheet, or after the name of this sheet.
    pub fn name(&self, sheet: &str, name: &str) -> Option<&Name> {
        let own = self.tabs.get(&sheet.to_lowercase());
        let name = name.to_lowercase();
        let found = own.and_then(|&own| self.known.get(&(Some(own), name.clone())));
        let found = found.or_else(|| self.known.get(&(None, name)))?;
        self.names.get(*found)
    }

    /// The names that a person can see in the list of names.
    pub fn names(&self) -> impl Iterator<Item = &Name> {
        let all = self.names.iter();
        all.filter(|name| !name.hidden && !name.name.starts_with("_xl"))
    }

    /// The name of another file and its sheet, from `[1]Sheet` in a formula.
    pub fn file<'s>(&self, sheet: &'s str) -> Option<(&str, &'s str)> {
        let inner = sheet.strip_prefix('\'').unwrap_or(sheet);
        let (index, sheet) = inner.strip_prefix('[')?.split_once(']')?;
        let index: usize = index.parse().ok()?;
        let file = self.files.get(index.checked_sub(1)?)?;
        let sheet = sheet.strip_suffix('\'').unwrap_or(sheet);
        (!file.is_empty()).then_some((file.as_ref(), sheet))
    }
}

pub(super) fn read(package: &mut Package<'_>) -> Parts {
    let mut parts = Parts::default();
    let Some(xml) = package.text(BOOK) else {
        return parts;
    };
    let Ok(tree) = crate::tree::parse(&xml) else {
        package.lost.push(BOOK.to_owned());
        return parts;
    };
    // Multiple ids can target one part, and several slots can name the
    // same id. Read each external relationship part just once.
    let links: HashMap<_, _> = package
        .links(BOOK)
        .into_iter()
        .filter(|link| !link.external && link.kind == "externalLink")
        .map(|link| (link.id, link.target))
        .collect();
    let mut files = HashMap::<&str, std::sync::Arc<str>>::new();
    let mut sheets = 0;
    // A local name on a hidden sheet is itself out of view, even when it
    // points back to a cell on a visible sheet.
    let mut concealed = HashSet::new();
    for node in tree.descendants().filter(|node| node.is_element()) {
        match node.tag_name().name() {
            "sheet" => {
                if let Some(name) = node.attribute("name") {
                    let name = name.to_lowercase();
                    if away(node.attribute("state")) {
                        parts.away.insert(name.clone());
                        concealed.insert(sheets);
                    }
                    parts.tabs.entry(name).or_insert(sheets);
                }
                sheets += 1;
            }
            "definedName" => {
                let (Some(name), Some(text)) = (node.attribute("name"), node.text()) else {
                    continue;
                };
                let scope = node
                    .attribute("localSheetId")
                    .and_then(|id| id.parse().ok());
                let key = (scope, name.to_lowercase());
                parts.known.entry(key).or_insert(parts.names.len());
                parts.names.push(Name {
                    name: name.to_owned(),
                    text: folders::formula(text.trim().trim_start_matches('=')).into_owned(),
                    hidden: node.attribute("hidden").is_some_and(flagged)
                        || scope.is_some_and(|id| concealed.contains(&id)),
                });
            }
            "externalReference" => {
                let target = attribute(node, "id").and_then(|id| links.get(id));
                let name = target.map(|part| {
                    files
                        .entry(part)
                        .or_insert_with(|| {
                            let links = package.links(part);
                            let path = links
                                .iter()
                                .find(|link| link.external && link.kind == "externalLinkPath");
                            path.map_or_else(String::new, |link| file(&link.target))
                                .into()
                        })
                        .clone()
                });
                parts.files.push(name.unwrap_or_default());
            }
            _ => (),
        }
    }
    parts
}

/// The name of a file without its folder, which can tell about people and servers.
fn file(path: &str) -> String {
    let name = path.rsplit(['/', '\\']).next().unwrap_or_default();
    let mut bytes = Vec::with_capacity(name.len());
    let mut rest = name.as_bytes();
    while let Some((&byte, after)) = rest.split_first() {
        let code = after.get(..2).filter(|_| byte == b'%');
        let code = code.and_then(|code| std::str::from_utf8(code).ok());
        let code = code.and_then(|code| u8::from_str_radix(code, 16).ok());
        bytes.push(code.unwrap_or(byte));
        rest = if code.is_some() { &after[2..] } else { after };
    }
    String::from_utf8(bytes).unwrap_or_else(|_| name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formulas_without_a_dollar_move_with_the_cell() {
        for fixed in [
            "$A$2",
            "Plan!$A$2:$B$9",
            "$B:$B",
            "$2:$4",
            "Rate*2",
            "\"A1\"",
            "SUM($A$1)",
        ] {
            assert!(!moves(fixed), "{fixed}");
        }
        for free in [
            "A2",
            "$A2",
            "A$2",
            "Plan!$A$2:B$9",
            "B:B",
            "2:$4",
            "LEN(A2)<9",
        ] {
            assert!(moves(free), "{free}");
        }
    }

    #[test]
    fn names_of_sheets_and_files_are_read_from_references() {
        assert_eq!(unquoted("Data").as_deref(), Some("Data"));
        assert_eq!(unquoted("'It''s (2)'").as_deref(), Some("It's (2)"));
        for other in ["'[1]Data'", "[1]Data", "First:Last", "'", "", "SUM(Data"] {
            assert_eq!(unquoted(other), None, "{other}");
        }
        let path = "file:///C:\\Users\\someone\\Price%20list%202.xlsx";
        assert_eq!(file(path), "Price list 2.xlsx");
        assert_eq!(file("50%.xlsx"), "50%.xlsx");
        let parts = Parts {
            files: vec!["a.xlsx".into(), "".into()],
            ..Default::default()
        };
        assert_eq!(parts.file("[1]Soy"), Some(("a.xlsx", "Soy")));
        assert_eq!(parts.file("'[1]My data'"), Some(("a.xlsx", "My data")));
        for other in ["[2]Soy", "[3]Soy", "[0]Soy", "Soy", "[x]Soy", "["] {
            assert_eq!(parts.file(other), None, "{other}");
        }
    }
}
