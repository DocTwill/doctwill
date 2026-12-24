//! What a workbook says, in passages that an index can hold.
//!
//! `spreadsheet::xlsx` reads the sheets as it does for Markdown and hands every cell that shows to
//! a `model::Book`. From that, and from parts that no cell holds, this module writes one kind of
//! passage after the other. Each says where it comes from. Nothing is calculated or run, and
//! nothing that the workbook hides is read out.
mod calculations;
pub(crate) mod commands;
mod drawn;
mod expression;
mod formatting;
pub(crate) mod formula;
mod labels;
mod layout;
mod legacy;
mod marks;
mod model;
mod notes;
mod overview;
mod package;
mod packet;
mod parts;
mod queries;
mod regions;
mod rows;
mod rules;
mod structured;
mod tally;
mod words;
pub(crate) use formula::Template;
pub(crate) use labels::{Name, label};
#[doc(hidden)]
pub use legacy::{XlsFormulas, legacy_formulas};
pub(crate) use model::Book;
pub use packet::{CellView, Packet, Unit};
pub(crate) use words::plain;

use crate::{spreadsheet::address, threads::Crew, visibility::withheld};
use doctwill_core::{Document, Result, callback, silent::clear_in};
use packet::{Maker, node};
use serde_json::json;
use std::{borrow::Cow, collections::HashMap, rc::Rc, sync::Mutex};

/// How many units of a limit a text takes, such as tokens.
pub type Count<'m> = dyn Fn(&str) -> usize + 'm;

/// Where that function comes from.
#[derive(Clone, Copy)]
pub(crate) enum Measure<'m> {
    /// The caller has one for all texts.
    Own(&'m Count<'m>),
    /// The caller makes one for each thread.
    Each(&'m (dyn Fn() -> Box<Count<'static>> + Sync)),
}

impl<'m> Measure<'m> {
    fn count(self) -> Rc<Count<'m>> {
        match self {
            Self::Own(count) => Rc::new(move |text: &str| callback(|| count(text))),
            Self::Each(make) => {
                let count = make();
                Rc::new(move |text: &str| callback(|| count(text)))
            }
        }
    }
}

/// A formula as passages print it: a local file has lost its folders.
pub fn formula_text(formula: &str) -> Cow<'_, str> {
    crate::folders::formula(formula)
}

/// The same for what a cell shows, in words about it.
pub fn value_text(value: &str) -> Cow<'_, str> {
    crate::folders::text(value)
}

/// The notes of the cells of a workbook, for its text: Excel shows a note when somebody points at
/// its cell, so the text of a sheet leaves notes out and says how many. Its passages hold them.
pub(crate) struct Notes<'a>(package::Package<'a>);

impl<'a> Notes<'a> {
    pub(crate) fn open(bytes: &'a [u8]) -> Option<Self> {
        package::Package::open(bytes).map(Self)
    }

    /// The cells of one sheet part that hold a note or a comment.
    pub(crate) fn cells(&mut self, part: &str) -> impl Iterator<Item = (u32, u32)> {
        notes::read(&mut self.0, part).into_keys()
    }
}

/// Warnings that tell how a workbook was read. All others name something that is missing.
const NOTES: [&str; 3] = [
    "Normalized a nonstandard worksheet visibility flag",
    "Excluded hidden sheet declarations",
    "No visible worksheet has a value",
];

/// A workbook read for an index.
pub struct Workbook {
    /// Metadata, warnings, charts and pictures. The cells are in the packets.
    pub document: Document,
    pub packets: Vec<Packet>,
    /// What a reader of the file can see and the packets lack.
    pub lost: Vec<String>,
    book: Book,
}

impl Workbook {
    /// Estimate storage for a workbook waiting behind earlier batch results.
    pub fn buffered_bytes(&self) -> usize {
        use doctwill_core::json_bytes;
        let mut bytes = self.document.buffered_bytes()
            + self.book.buffered_bytes()
            + self.packets.capacity() * size_of::<Packet>();
        for packet in &self.packets {
            bytes += packet.text.capacity()
                + packet.index.as_ref().map_or(0, String::capacity)
                + size_of_val(packet.cells.as_slice())
                + size_of_val(packet.units.as_slice())
                + size_of_val(packet.nodes.as_slice())
                + size_of_val(packet.evidence.as_slice())
                + packet
                    .units
                    .iter()
                    .map(|unit| unit.text.capacity())
                    .sum::<usize>()
                + packet
                    .context
                    .iter()
                    .chain(&packet.names)
                    .map(String::capacity)
                    .sum::<usize>()
                + packet
                    .evidence
                    .iter()
                    .chain(&packet.nodes)
                    .chain(packet.data.values())
                    .chain(&packet.program)
                    .map(json_bytes)
                    .sum::<usize>();
        }
        bytes
    }

    /// The cells of a packet in reading order.
    pub fn cells<'a>(&'a self, packet: &'a Packet) -> impl Iterator<Item = CellView<'a>> {
        packet.cells.iter().map(|cell| self.book.view(cell))
    }
}

/// Count only queries eligible for a passage. An empty sheet model keeps
/// the same sheet parts, names and visibility without copying their cells.
pub(crate) fn query_count(
    bytes: &[u8],
    names: &[String],
    visibility: HashMap<String, crate::visibility::Hidden>,
    limit: usize,
) -> usize {
    let Some(mut package) = package::Package::open(bytes) else {
        return 0;
    };
    if !package.has("xl/connections.xml")
        && package.custom_xml_parts().is_empty()
        && !package
            .links("xl/workbook.xml")
            .iter()
            .any(|link| !link.external && link.kind == "customXml")
    {
        return 0;
    }
    let mut book = Book::new(limit);
    for name in names {
        if let Some(sheet) = visibility.get(name) {
            book.sheet(name, sheet);
        }
    }
    book.hidden = visibility;
    let mut structured = structured::Tables::default();
    marks::read(&book, bytes, &mut structured);
    let tables: Vec<_> = book.sheets.iter().map(|_| Vec::new()).collect();
    let labels = labels::Labels::new(&book, &tables);
    let parts = parts::read(&mut package);
    let mut maker = Maker::new(4096, Measure::Own(&str::len));
    queries::passages(
        &mut maker,
        &labels,
        &parts,
        &structured,
        &mut package,
        &HashMap::new(),
        &mut Vec::new(),
    )
    .len()
}

/// Writes the passages of a workbook that `spreadsheet::xlsx` has read.
pub(crate) fn describe(
    mut document: Document,
    mut book: Book,
    bytes: &[u8],
    size: usize,
    measure: Measure<'_>,
) -> Result<Workbook> {
    let mut structured = structured::Tables::default();
    let marks = marks::read(&book, bytes, &mut structured);
    let sheets = book.sheets.iter().zip(&marks);
    let tables: Vec<_> = sheets
        .map(|(sheet, marks)| layout::tables(&book, sheet, marks))
        .collect();
    let told: Vec<_> = tables.iter().map(|_| Mutex::default()).collect();
    let (packets, lost) = packet::crew(size, measure, |crew| {
        let mut maker = Maker::new(size, measure);
        maker.tagged = book.tagged;
        let lost = tell(
            &mut maker,
            crew,
            &mut document,
            &book,
            bytes,
            &tables,
            &told,
            &structured,
        );
        (maker.packets, lost)
    });
    book.keep_evidence();
    Ok(Workbook {
        packets,
        document,
        lost,
        book,
    })
}

/// Fills in the passages, and says what they lack.
#[allow(clippy::too_many_arguments)]
fn tell<'a, 'm>(
    maker: &mut Maker<'m>,
    crew: &Crew<'_, 'a, Maker<'m>>,
    document: &mut Document,
    book: &'a Book,
    bytes: &[u8],
    tables: &'a [Vec<layout::Table<'a>>],
    told: &'a [Mutex<rows::Told>],
    structured: &structured::Tables,
) -> Vec<String> {
    let mut ids = HashMap::new();
    for (index, sheet) in book.sheets.iter().enumerate() {
        let id = maker.id();
        let first = maker.packets.len();
        for table in &tables[index] {
            rows::passages(maker, crew, book, index, &id, table, &told[index]);
        }
        maker.join(first);
        drawn::texts(maker, sheet, &id);
        if maker.packets.len() == first && sheet.drawn.is_empty() {
            // The name is all that the sheet says.
            maker.packets.push(Packet {
                category: "prose",
                kind: "sheet",
                context: vec![sheet.name.clone()],
                text: sheet.name.clone(),
                evidence: vec![json!({"id": id, "sheet": sheet.name})],
                nodes: vec![node(
                    &id,
                    "sheet",
                    &sheet.name,
                    "native",
                    json!({"sheet": sheet.name}),
                )],
                ..Default::default()
            });
        }
        ids.insert(sheet.name.as_str(), id);
    }
    drawn::passages(maker, document, &ids);
    let mut package = package::Package::open(bytes);
    let parts = package.as_mut().map(parts::read).unwrap_or_default();
    let labels = labels::Labels::new(book, tables);
    crate::workflows::name(&mut document.metadata.fields, Some(&labels));
    let dxfs = if book.sheets.iter().any(|s| {
        book.hidden
            .get(&s.name)
            .is_some_and(|h| !h.unclear && h.rest.contains("conditionalFormatting"))
    }) {
        package
            .as_mut()
            .map(formatting::read_dxfs)
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    for (index, sheet) in book.sheets.iter().enumerate() {
        let id = &ids[sheet.name.as_str()];
        if let Some(package) = &mut package {
            notes::passages(maker, &labels, package, index, id);
        }
        drawn::controls(maker, &labels, &parts, index, id);
        rules::passages(maker, &labels, &parts, structured, index, id);
        formatting::passages(maker, &labels, &parts, structured, &dxfs, index, id);
    }
    let mut untold = 0;
    let mut bytes = book.description_limit;
    if book.sheets.iter().any(|sheet| !sheet.formulas.is_empty()) {
        let calculations = calculations::Calculations::new(&labels, &parts, structured);
        crate::workflows::used(&mut document.metadata.fields, |functions| {
            calculations.callers(functions)
        });
        let mut room = calculations::MOST;
        for (index, sheet) in book.sheets.iter().enumerate() {
            let id = &ids[sheet.name.as_str()];
            untold += calculations.passages(maker, index, id, &mut room, &mut bytes);
        }
    }
    let mut query_lost = Vec::new();
    let queries = match &mut package {
        Some(package) => queries::passages(
            maker,
            &labels,
            &parts,
            structured,
            package,
            &ids,
            &mut query_lost,
        ),
        None => Vec::new(),
    };
    overview::passage(
        maker, &labels, &parts, document, tables, structured, &queries,
    );
    maker.finish(crew);
    let silent =
        document.clear() + book.silent + maker.packets.iter_mut().map(Packet::clear).sum::<usize>();
    if silent > 0 {
        maker
            .packets
            .retain(|packet| !packet.text.trim().is_empty());
        withheld(document, "characters", silent);
    }
    let fields = &document.metadata.fields;
    if ["package_recovered", "incomplete"]
        .iter()
        .any(|key| fields.contains_key(*key))
    {
        for packet in &mut maker.packets {
            packet.limitations.push("partial document".into());
        }
    }
    let mut lost = lost(document, book);
    let unread = package.into_iter().flat_map(|package| package.lost);
    lost.extend(unread.map(|part| format!("{part} cannot be read.")));
    lost.extend(query_lost);
    if untold > 0 {
        let reason = if bytes == 0 {
            format!(
                "max_output_bytes ({}) for formula descriptions",
                book.description_limit
            )
        } else {
            format!("{} different calculations", calculations::MOST)
        };
        lost.push(format!(
            "{untold} formula groups lack descriptions because this workbook reached the limit of {reason}. See the source rows."
        ));
    }
    for message in &mut lost {
        clear_in(message);
    }
    lost
}

/// What the passages lack of the things that Excel would show.
fn lost(document: &Document, book: &Book) -> Vec<String> {
    let mut lost = Vec::new();
    let missing = |sheet: &'_ model::Sheet| -> Vec<(u32, u32)> {
        let cells = sheet
            .cells
            .iter()
            .filter(|cell| cell.kind == model::Kind::Missing);
        cells.map(|cell| (cell.row, cell.column)).collect()
    };
    let (mut count, mut first) = (0, None);
    for sheet in &book.sheets {
        let cells = missing(sheet);
        count += cells.len();
        if let Some(&(row, column)) = cells.first() {
            first.get_or_insert_with(|| format!("{}!{}", sheet.name, address(row, column)));
        }
    }
    let formulas = |count| match count {
        1 => "1 formula has".to_owned(),
        _ => format!("{count} formulas have"),
    };
    if let Some(first) = first {
        lost.push(crate::uncached::notice(count, &first));
    }
    if book.dropped > 0 {
        lost.push(format!(
            "{} no text here, because all formulas together are too long.",
            formulas(book.dropped)
        ));
    }
    for sheet in &book.sheets {
        if book
            .hidden
            .get(&sheet.name)
            .is_some_and(|hidden| hidden.cut)
        {
            lost.push(format!(
                "The filters, rules and links of sheet {} are too long to read.",
                sheet.name
            ));
        }
    }
    let named = document
        .warnings
        .iter()
        .filter(|warning| !NOTES.iter().any(|note| warning.starts_with(note)));
    lost.extend(named.cloned());
    lost
}
