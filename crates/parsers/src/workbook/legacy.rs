//! Formula passages of BIFF workbooks. Use the same grouping, expression reader,
//! redaction and evidence budget as the XLSX reader. Only projected, visible
//! cells of the native document can supply values of inputs.
use super::{Book, Maker, Measure, Packet, calculations, labels, packet, parts, structured};
use crate::{
    spreadsheet::{area, position},
    visibility::Hidden,
};
use calamine::DataRef;
use doctwill_core::{Document, Format, Source};
use std::collections::BTreeMap;

/// A native inventory for an ingestion worker. Keep the coordinates as numbers,
/// and keep the sheet name once instead of building a JSON map for every cell.
#[derive(Default)]
pub struct XlsFormulas {
    sheets: Vec<Tab>,
}

struct Tab {
    name: String,
    entries: Vec<Entry>,
}

struct Entry {
    at: (u32, u32),
    expression: String,
    cached: Option<String>,
}

impl XlsFormulas {
    pub(crate) fn add(
        &mut self,
        name: &str,
        at: (u32, u32),
        expression: String,
        cached: Option<String>,
    ) {
        if self.sheets.last().is_none_or(|s| s.name != name) {
            self.sheets.push(Tab {
                name: name.into(),
                entries: Vec::new(),
            });
        }
        self.sheets.last_mut().unwrap().entries.push(Entry {
            at,
            expression,
            cached,
        });
    }

    /// Count the same characters as in the public inventory, where every
    /// entry repeats the name of its sheet.
    pub(crate) fn clear(&mut self) -> usize {
        use doctwill_core::silent::clear_in;
        let mut removed = 0;
        for sheet in &mut self.sheets {
            removed += clear_in(&mut sheet.name) * sheet.entries.len();
            for entry in &mut sheet.entries {
                removed += clear_in(&mut entry.expression);
                removed += entry.cached.as_mut().map_or(0, clear_in);
            }
        }
        removed
    }

    pub fn is_empty(&self) -> bool {
        self.sheets.is_empty()
    }

    pub fn buffered_bytes(&self) -> usize {
        let mut bytes = size_of::<Self>() + self.sheets.capacity() * size_of::<Tab>();
        for sheet in &self.sheets {
            bytes += sheet.name.capacity() + sheet.entries.capacity() * size_of::<Entry>();
            for entry in &sheet.entries {
                bytes +=
                    entry.expression.capacity() + entry.cached.as_ref().map_or(0, String::capacity);
            }
        }
        bytes
    }
}

#[derive(Default)]
struct Sheet<'a> {
    formulas: Vec<((u32, u32), &'a str, Option<&'a str>)>,
    cells: Vec<((u32, u32), &'a str, &'a str)>,
}

/// A number beside another number is not a label. A string that only looks
/// like a number must still give its exact text as the cached result. Only
/// treat it as numeric when the workbook writer would give it back unchanged.
fn input(text: &str) -> DataRef<'_> {
    if let Ok(value) = text.parse::<f64>()
        && value.is_finite()
        && super::model::number(value) == text
    {
        return DataRef::Float(value);
    }
    DataRef::SharedString(text)
}

/// The ordinary passages hold the rows, notes and pictures. Add only the calculations.
pub fn legacy_formulas(
    doc: &Document,
    size: usize,
    offset: usize,
    max_output_bytes: usize,
    stored: Option<&XlsFormulas>,
    count: &dyn Fn(&str) -> usize,
) -> (Vec<Packet>, Vec<String>) {
    if size < 4 || offset > usize::MAX / 2 {
        return (
            Vec::new(),
            vec!["The formula passage budget is out of range.".to_owned()],
        );
    }
    let mut sheets = BTreeMap::<&str, Sheet<'_>>::new();
    let mut order = Vec::new();
    if doc.metadata.format != Format::Xls {
        return (Vec::new(), Vec::new());
    }
    if let Some(stored) = stored {
        for tab in &stored.sheets {
            let name = tab.name.as_str();
            let target = sheets.entry(name).or_insert_with(|| {
                order.push(name);
                Sheet::default()
            });
            target.formulas.extend(
                tab.entries
                    .iter()
                    .map(|entry| (entry.at, entry.expression.as_str(), entry.cached.as_deref())),
            );
        }
    } else if let Some(items) = doc
        .metadata
        .fields
        .get("formulas")
        .and_then(|v| v.as_array())
    {
        // With a recording, the caller also gets the complete metadata.
        for item in items {
            if let (Some(name), Some(at), Some(formula)) = (
                item["sheet"].as_str(),
                item["cell"].as_str().and_then(position),
                item["formula"].as_str(),
            ) {
                sheets
                    .entry(name)
                    .or_insert_with(|| {
                        order.push(name);
                        Sheet::default()
                    })
                    .formulas
                    .push((at, formula, item["cached"].as_str()));
            }
        }
    }
    if sheets.is_empty() {
        return (Vec::new(), Vec::new());
    }
    for table in &doc.tables {
        let Source::Sheet { sheet, .. } = &table.source else {
            continue;
        };
        let record = sheets.entry(sheet).or_insert_with(|| {
            order.push(sheet);
            Sheet::default()
        });
        let Some(bounds) = table.range.as_deref().and_then(area) else {
            continue;
        };
        // Cells use table-local coordinates. A hidden row or column can shorten the
        // displayed grid. Never guess the address of an input in such a table.
        let (row, col) = bounds.start;
        if (bounds.end.0 - row + 1) as usize != table.rows
            || (bounds.end.1 - col + 1) as usize != table.columns
        {
            continue;
        }
        for cell in table.cells.iter().flatten() {
            if !(1..=table.rows).contains(&cell.row) || !(1..=table.columns).contains(&cell.column)
            {
                continue;
            }
            let at = (row + cell.row as u32 - 1, col + cell.column as u32 - 1);
            record
                .cells
                .push((at, cell.value.as_deref().unwrap_or(&cell.text), &cell.text));
        }
    }
    let mut book = Book::new(max_output_bytes);
    // The inventory follows the workbook's tab order, which need not be alphabetical.
    for name in order {
        let mut sheet = sheets.remove(name).unwrap();
        book.sheet(name, &Hidden::default());
        sheet.formulas.sort_unstable_by_key(|f| f.0);
        sheet.cells.sort_unstable_by_key(|c| c.0);
        sheet.cells.dedup_by_key(|c| c.0);
        let mut shown = sheet.cells.iter().peekable();
        for &(at, formula, _) in &sheet.formulas {
            book.formula(at, formula, None, 0);
        }
        let mut formulas = sheet.formulas.iter().peekable();
        while let Some(at) = shown
            .peek()
            .map(|cell| cell.0)
            .into_iter()
            .chain(formulas.peek().map(|f| f.0))
            .min()
        {
            let cell = shown.next_if(|c| c.0 == at);
            let result = formulas.next_if(|f| f.0 == at);
            let cached = result.and_then(|f| f.2);
            let raw = if result.is_some() {
                cached
            } else {
                cell.map(|c| c.1)
            };
            let value = raw.map_or(DataRef::Empty, input);
            let text = cell.map(|c| c.2).or(raw).unwrap_or("");
            book.cell(at, &value, 0, text);
        }
    }
    book.close(Default::default(), false);
    let tables: Vec<_> = book.sheets.iter().map(|_| Vec::new()).collect();
    let labels = labels::Labels::new(&book, &tables);
    let (parts, structured) = (parts::Parts::default(), structured::Tables::default());
    let all = calculations::Calculations::new(&labels, &parts, &structured);
    let measure = Measure::Own(count);
    packet::crew(size, measure, |crew| {
        let mut maker = Maker::new(size, measure);
        maker.reserve_ids(offset);
        let (mut room, mut bytes, mut untold) = (calculations::MOST, book.description_limit, 0);
        for index in 0..book.sheets.len() {
            let id = maker.id();
            untold += all.passages(&mut maker, index, &id, &mut room, &mut bytes);
        }
        maker.finish(crew);
        let mut lost = Vec::new();
        if untold > 0 {
            let reason = if bytes == 0 {
                format!("max_output_bytes ({})", book.description_limit)
            } else {
                format!("{} different calculations", calculations::MOST)
            };
            let what = if untold == 1 {
                "group lacks"
            } else {
                "groups lack"
            };
            lost.push(format!("{untold} XLS formula {what} descriptions because this workbook reached the limit of {reason}. See the source rows."));
        }
        for p in &mut maker.packets {
            p.clear();
        }
        (maker.packets, lost)
    })
}
