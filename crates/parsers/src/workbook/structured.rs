//! Excel table references (ISO/IEC 29500-1, tables and structured references).
//! Only the sheet's own table definitions determine which cells a column denotes.
//! The first and last rows may be headers and totals. Neither belongs to #Data.
use super::formula::bracket;
use crate::spreadsheet::area;
use crate::tree::Node;
use calamine::Dimensions;
use std::collections::HashMap;

type Position = (u32, u32);

struct Table {
    sheet: usize,
    bounds: Dimensions,
    header: u32,
    total: u32,
    columns: HashMap<String, u32>,
}

#[derive(Default)]
pub(super) struct Tables {
    tables: Vec<Table>,
    names: HashMap<String, Option<usize>>,
    // Tables in a column cannot overlap. There is one entry per tableColumn in the file.
    columns: HashMap<(usize, u32), Vec<(u32, usize)>>,
}

impl Tables {
    pub fn add(&mut self, sheet: usize, node: Node<'_, '_>) -> Option<()> {
        let bounds = area(node.attribute("ref")?)?;
        let header = node
            .attribute("headerRowCount")
            .unwrap_or("1")
            .parse()
            .ok()?;
        let total = node
            .attribute("totalsRowCount")
            .unwrap_or("0")
            .parse()
            .ok()?;
        if header > 1 || total > 1 || bounds.end.0 + 1 - bounds.start.0 < header + total {
            return None;
        }
        let name = node
            .attribute("displayName")
            .or_else(|| node.attribute("name"))?;
        let list = node
            .children()
            .find(|n| n.tag_name().name() == "tableColumns")?;
        let mut columns = HashMap::new();
        let mut col = bounds.start.1;
        for field in list
            .children()
            .filter(|n| n.tag_name().name() == "tableColumn")
        {
            let label = field.attribute("name")?.to_lowercase();
            if col > bounds.end.1 || columns.insert(label, col).is_some() {
                return None;
            }
            col += 1;
        }
        if col != bounds.end.1 + 1 {
            return None;
        }
        let id = self.tables.len();
        for column in bounds.start.1..=bounds.end.1 {
            self.columns
                .entry((sheet, column))
                .or_default()
                .push((bounds.start.0, id));
        }
        self.names
            .entry(name.to_lowercase())
            .and_modify(|id| *id = None)
            .or_insert(Some(id));
        self.tables.push(Table {
            sheet,
            bounds,
            header,
            total,
            columns,
        });
        Some(())
    }

    pub fn finish(&mut self) {
        for tables in self.columns.values_mut() {
            tables.sort_unstable();
        }
    }

    /// An unqualified [Column] only has meaning inside a table.
    fn at(&self, sheet: usize, (row, col): Position) -> Option<usize> {
        let tables = self.columns.get(&(sheet, col))?;
        let end = tables.partition_point(|&(from, _)| from <= row);
        let &(_, id) = tables[..end].last()?;
        (row <= self.tables[id].bounds.end.0).then_some(id)
    }

    pub fn resolve(&self, text: &str, own: usize, caller: Position) -> Option<(usize, Dimensions)> {
        let reference = Reference::parse(text)?;
        let id = if reference.table.is_empty() {
            self.at(own, caller)?
        } else {
            (*self.names.get(&reference.table.to_lowercase())?)?
        };
        let table = &self.tables[id];
        let mut bounds = table.bounds;
        let (top, bottom) = (bounds.start.0, bounds.end.0);
        let data = top + table.header..bottom + 1 - table.total;
        let rows = match reference.rows {
            Rows::All => top..bottom + 1,
            Rows::Data => data,
            Rows::This if data.contains(&caller.0) => caller.0..caller.0 + 1,
            Rows::Header if table.header == 1 => top..top + 1,
            Rows::Total if table.total == 1 => bottom..bottom + 1,
            Rows::HeaderData if table.header == 1 => top..data.end,
            Rows::DataTotal if table.total == 1 => data.start..bottom + 1,
            _ => return None,
        };
        if rows.is_empty() {
            return None;
        }
        bounds.start.0 = rows.start;
        bounds.end.0 = rows.end - 1;
        if let Some(first) = reference.columns.first() {
            let column = |s: &str| table.columns.get(&s.to_lowercase()).copied();
            let (a, b) = (column(first)?, column(reference.columns.last()?)?);
            bounds.start.1 = a.min(b);
            bounds.end.1 = a.max(b);
        }
        Some((table.sheet, bounds))
    }
}

#[derive(Clone, Copy)]
enum Rows {
    Data,
    Header,
    Total,
    HeaderData,
    DataTotal,
    This,
    All,
}

struct Reference<'a> {
    table: &'a str,
    rows: Rows,
    columns: Vec<String>,
}

impl<'a> Reference<'a> {
    fn parse(text: &'a str) -> Option<Self> {
        let (table, inner) = text.split_once('[')?;
        let inner = inner.strip_suffix(']')?;
        let mut rest = inner.strip_prefix('@').unwrap_or(inner);
        let mut rows = inner.starts_with('@').then_some(Rows::This);
        let mut columns = Vec::new();
        let mut through = false;
        while !rest.is_empty() {
            let part = if rest.starts_with('[') {
                let end = bracket(rest)?;
                let part = &rest[1..end - 1];
                rest = rest[end..].trim_start();
                part
            } else {
                std::mem::take(&mut rest)
            };
            if part.starts_with('#') && columns.is_empty() {
                rows = Some(match (rows, part.to_ascii_lowercase().as_str()) {
                    (None, "#all") => Rows::All,
                    (None, "#this row") => Rows::This,
                    (None, "#data") => Rows::Data,
                    (None, "#headers") => Rows::Header,
                    (None, "#totals") => Rows::Total,
                    (Some(Rows::Header), "#data") | (Some(Rows::Data), "#headers") => {
                        Rows::HeaderData
                    }
                    (Some(Rows::Data), "#totals") | (Some(Rows::Total), "#data") => Rows::DataTotal,
                    _ => return None,
                });
            } else {
                if columns.len() != usize::from(through) || part.is_empty() {
                    return None;
                }
                let mut name = String::new();
                let mut chars = part.chars();
                while let Some(c) = chars.next() {
                    // A single quote escapes a literal punctuation mark in a column name.
                    name.push(if c == '\'' { chars.next()? } else { c });
                }
                columns.push(name);
            }
            if rest.is_empty() {
                break;
            }
            through = rest.starts_with(':');
            if through != (columns.len() == 1) || !(through || rest.starts_with(',')) {
                return None;
            }
            rest = rest[1..].trim_start();
            if !rest.starts_with('[') {
                return None;
            }
        }
        Some(Self {
            table,
            rows: rows.unwrap_or(Rows::Data),
            columns,
        })
    }
}

pub(super) fn words(text: &str) -> String {
    let Some(reference) = Reference::parse(text) else {
        return text.to_owned();
    };
    let where_ = match reference.rows {
        Rows::Data => "",
        Rows::Header => "the header of ",
        Rows::Total => "the total row of ",
        Rows::HeaderData => "the header and data of ",
        Rows::DataTotal => "the data and total row of ",
        Rows::This => "this row of ",
        Rows::All => "all of ",
    };
    let table = match reference.table {
        "" => "its table".to_owned(),
        name => format!("the table {name}"),
    };
    if reference.columns.is_empty() {
        format!("{where_}{table}")
    } else {
        format!("{} ({where_}{table})", reference.columns.join(" to "))
    }
}
