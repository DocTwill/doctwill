//! Packets of a workbook as Python dictionaries. Cells are most of them, so their keys and column
//! names are shared objects.
use super::{DocumentError, token_count::Counter, view};
use doctwill::workbook::Workbook;
use pyo3::{
    intern,
    prelude::*,
    types::{PyDict, PyList, PyString},
};
use std::{cell::RefCell, collections::HashMap};

/// Share only immutable strings, only within one workbook. The two pools
/// are separate so unique values cannot evict the names of later columns.
/// Cell addresses are generally unique and never go into either pool.
#[derive(Default)]
struct Strings<'py, const COUNT: usize, const BYTES: usize> {
    known: HashMap<Box<str>, Bound<'py, PyString>, foldhash::fast::RandomState>,
}

impl<'py, const COUNT: usize, const BYTES: usize> Strings<'py, COUNT, BYTES> {
    fn get(&mut self, py: Python<'py>, text: &str) -> Bound<'py, PyString> {
        // Python already shares empty strings and single ASCII characters.
        if !(2..=BYTES).contains(&text.len()) {
            return PyString::new(py, text);
        }
        if let Some(value) = self.known.get(text) {
            return value.clone();
        }
        let value = PyString::new(py, text);
        if self.known.len() < COUNT {
            self.known.insert(text.into(), value.clone());
        }
        value
    }
}

#[derive(Default)]
struct Shared<'py> {
    // At most 512 KiB of keys in each pool, independent of file size.
    names: Strings<'py, 1024, 512>,
    values: Strings<'py, 4096, 128>,
    cells: Option<(Bound<'py, PyDict>, Bound<'py, PyDict>)>,
}

/// The sheet tally caches short words. Longer words and whole units can
/// still repeat many of the same tokenizer pieces. Share those counts
/// within this workbook only, without retaining any complete rows.
pub(super) fn measure() -> impl Fn(&str) -> usize {
    let counter = RefCell::new(Counter::default());
    move |text| counter.borrow_mut().tokens(text)
}

pub(super) fn read(
    py: Python<'_>,
    loader: &doctwill::Loader,
    name: &std::path::Path,
    data: &[u8],
    size: usize,
) -> PyResult<Workbook> {
    crate::stream::detach(py, || {
        loader.workbook(name, data.to_vec(), size, &measure())
    })?
    .map_err(super::exception)
}

/// Each packet with the units to search it by. The book gives its packets away one by one, so that
/// the memory never holds all of them twice.
pub(super) fn packets<'py>(py: Python<'py>, book: &mut Workbook) -> PyResult<Bound<'py, PyList>> {
    let packets = std::mem::take(&mut book.packets);
    from_packets(py, &book.document.metadata, packets, Some(book))
}

pub(super) fn from_packets<'py>(
    py: Python<'py>,
    meta: &doctwill::Metadata,
    packets: Vec<doctwill::workbook::Packet>,
    book: Option<&Workbook>,
) -> PyResult<Bound<'py, PyList>> {
    let list = PyList::empty(py);
    let (file, digest) = (
        PyString::new(py, &meta.filename),
        PyString::new(py, &meta.sha256),
    );
    let schema = intern!(py, "doctwill.chunk.v1");
    let mut shared = Shared::default();
    // The cost of preparing a shared layout is only worthwhile for larger tables.
    if packets.iter().map(|p| p.cells.len()).sum::<usize>() >= 1024 {
        shared.cells = py
            .import("doctwill._cell_records")?
            .call_method0("templates")?
            .extract()?;
    }
    for (n, packet) in packets.into_iter().enumerate() {
        let item = PyDict::new(py);
        let document = PyDict::new(py);
        document.set_item(intern!(py, "name"), &file)?;
        document.set_item(intern!(py, "sha256"), &digest)?;
        let text = PyString::new(py, &packet.text);
        item.set_item(intern!(py, "schema"), schema)?;
        item.set_item(intern!(py, "id"), format!("c{}", n + 1))?;
        item.set_item(intern!(py, "document"), document)?;
        item.set_item(intern!(py, "category"), packet.category)?;
        item.set_item(intern!(py, "kind"), packet.kind)?;
        item.set_item(intern!(py, "context"), &packet.context)?;
        item.set_item(intern!(py, "text"), &text)?;
        item.set_item(intern!(py, "evidence"), view(py, &packet.evidence)?)?;
        item.set_item(intern!(py, "limitations"), &packet.limitations)?;
        if let Some(sheet) = &packet.sheet {
            let book =
                book.ok_or_else(|| DocumentError::new_err("worksheet packet without cell data"))?;
            let data = PyDict::new(py);
            data.set_item(intern!(py, "sheet"), shared.names.get(py, sheet))?;
            data.set_item(intern!(py, "cells"), cells(py, book, &packet, &mut shared)?)?;
            for (key, value) in &packet.data {
                data.set_item(key, view(py, value)?)?;
            }
            item.set_item(intern!(py, "data"), data)?;
        }
        if let Some(program) = &packet.program {
            item.set_item(intern!(py, "program"), view(py, program)?)?;
        }
        if let Some(figure) = packet.figure() {
            item.set_item(intern!(py, "figures"), view(py, &[figure])?)?;
        }
        item.set_item(intern!(py, "context_nodes"), view(py, &packet.nodes)?)?;
        match &packet.index {
            Some(index) => item.set_item(intern!(py, "index_text"), index)?,
            None => item.set_item(intern!(py, "index_text"), &text)?,
        }
        list.append((item, units(&packet)))?;
    }
    Ok(list)
}

/// The text of each unit, its place in the passage in characters, the identifiers it cites, and the
/// names that its reader would miss.
#[allow(clippy::type_complexity)]
fn units(packet: &doctwill::workbook::Packet) -> Vec<(&str, usize, usize, Vec<&str>, &str)> {
    let text = packet.text.as_str();
    // Characters up to the last place asked for. The units follow the passage.
    let (mut byte, mut seen) = (0, 0);
    let mut place = |at: usize| {
        if at < byte {
            (byte, seen) = (0, 0);
        }
        seen += text[byte..at].chars().count();
        byte = at;
        seen
    };
    let id = |i: usize| packet.evidence.get(i)?.get("id")?.as_str();
    packet
        .units
        .iter()
        .map(|unit| {
            let (start, end) = (place(unit.span.start), place(unit.span.end));
            let cited = unit.cites.clone().filter_map(id).collect();
            let names = unit.names.as_str();
            (unit.text.as_str(), start, end, cited, names)
        })
        .collect()
}

fn cells<'py>(
    py: Python<'py>,
    book: &Workbook,
    packet: &doctwill::workbook::Packet,
    shared: &mut Shared<'py>,
) -> PyResult<Bound<'py, PyList>> {
    let mut names: Vec<Option<Bound<'py, PyString>>> = vec![None; packet.names.len()];
    let list = PyList::empty(py);
    for (index, cell) in book.cells(packet).enumerate() {
        let item = match &shared.cells {
            Some((plain, _)) if cell.shown.is_none() && cell.source.is_none() => plain.copy()?,
            Some((_, detailed)) => detailed.copy()?,
            None => PyDict::new(py),
        };
        item.set_item(intern!(py, "cell"), cell.address)?;
        // A continued value belongs only to the last cell. The first
        // piece may have its title and column heading as evidence too.
        match &packet.part {
            Some(part) if index + 1 == packet.cells.len() => {
                item.set_item(intern!(py, "value"), part)?
            }
            _ => {
                item.set_item(intern!(py, "value"), shared.values.get(py, &cell.value))?;
                if let Some(shown) = cell.shown {
                    item.set_item(intern!(py, "shown"), shared.values.get(py, shown))?;
                }
            }
        }
        if let Some(i) = cell.name {
            let name = names
                .get_mut(i)
                .ok_or_else(|| DocumentError::new_err("invalid column name"))?
                .get_or_insert_with(|| shared.names.get(py, &packet.names[i]));
            item.set_item(intern!(py, "field"), &*name)?;
        }
        if let Some(source) = cell.source {
            item.set_item(intern!(py, "value_source"), shared.names.get(py, source))?;
        }
        list.append(item)?;
    }
    Ok(list)
}
