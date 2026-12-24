//! The expressions behind the visible cells of a legacy workbook. Share the
//! token decoder with the typed reader, without building a second workbook.
use super::{
    Caps, Globals, Records, Sheet, Shown, Value, formulas, sheets, spend, workbook_stream,
};
use crate::{bands::Hiding, spreadsheet::address, unseen::Unseen, visibility::left_out};
use doctwill_core::{Builder, Result};
use serde_json::json;

pub(crate) struct Inventory {
    listed: bool,
    count: usize,
    stream: Vec<u8>,
    globals: Globals,
    entries: Vec<Option<usize>>,
    caps: Caps,
    cells: usize,
    room: usize,
    items: Vec<serde_json::Value>,
    blocks: usize,
    stored: usize,
    uncached: crate::uncached::Uncached,
    missing: usize,
    limited: usize,
    hidden: usize,
}

fn warn(out: &mut Builder, count: usize, reason: &str) {
    let what = if count == 1 { "formula" } else { "formulas" };
    out.warn(format!("Left out {count} XLS {what}: {reason}."));
    out.field("incomplete", true);
}

impl Inventory {
    pub(crate) fn new(
        out: &mut Builder,
        bytes: &[u8],
        held: Option<Vec<u8>>,
        records: &Records,
        listed: bool,
    ) -> Option<Self> {
        let count = records
            .sheets
            .iter()
            .filter(|s| s.open == Some(true) && s.unclear.is_none())
            .map(|s| s.formulas)
            .sum();
        if count == 0 {
            return None;
        }
        let caps = Caps {
            sheets: out.limits.max_entries,
            cells: out.limits.max_cells,
            merges: out.limits.max_cells,
            annotations: out.limits.max_cells,
            bytes: out.limits.max_archive_bytes,
            points: 0,
        };
        let read = || -> Result<Self> {
            let (raw, version) = workbook_stream(bytes, held)?;
            let mut globals = Globals::read(&raw, version, &caps, None)?;
            let mut entries = vec![None; records.sheets.len()];
            for sheet in sheets(records, &mut globals).0 {
                entries[sheet.index] = sheet.entry;
            }
            Ok(Self {
                listed,
                count: 0,
                stream: raw.into_owned(),
                globals,
                entries,
                caps,
                cells: caps.cells,
                room: out.limits.max_output_bytes,
                items: Vec::new(),
                blocks: out.limits.max_blocks,
                stored: 0,
                uncached: crate::uncached::Uncached::new(&out.limits),
                missing: 0,
                limited: 0,
                hidden: 0,
            })
        };
        match read() {
            Ok(book) => Some(book),
            Err(_) if !listed => {
                out.doc.programs.uncounted_formulas = true;
                None
            }
            Err(_) => {
                warn(
                    out,
                    count,
                    "the workbook directory could not be read within the limits",
                );
                None
            }
        }
    }

    pub(crate) fn sheet(
        &mut self,
        mut direct: Option<&mut crate::workbook::XlsFormulas>,
        index: usize,
        name: &str,
        shown: &Shown,
        unseen: &Unseen,
        mut visible: impl FnMut((u32, u32), u16, bool) -> bool,
    ) {
        if shown.formulas == 0 || shown.open != Some(true) || shown.unclear.is_some() {
            return;
        }
        self.globals.links.here = self.entries[index];
        let Ok(sheet) = Sheet::read(
            &self.stream,
            shown.start,
            &self.globals,
            &self.caps,
            &mut self.cells,
        ) else {
            self.limited += shown.formulas;
            return;
        };
        for cell in sheet.cells.iter().filter(|c| c.formula != 0) {
            let at = (u32::from(cell.row), u32::from(cell.column));
            let empty = matches!(cell.value, Value::Unknown | Value::Empty)
                || matches!(&cell.value, Value::Text(s) if s.is_empty());
            if shown.row(at.0) || shown.column(at.1) {
                continue;
            }
            let secret = sheet.protected
                && self
                    .globals
                    .looks
                    .get(usize::from(cell.look))
                    .and_then(Option::as_ref)
                    .is_none_or(|look| look.secret);
            if secret || !unseen.tells(at) || !visible(at, cell.look, empty) {
                self.hidden += 1;
                continue;
            }
            let full = self.items.len() + self.stored >= self.blocks || self.room == 0;
            let links = (self.listed && !full).then_some(&self.globals.links);
            let Some((_, formula)) = sheet.formula(cell, links, &mut self.room) else {
                continue;
            };
            self.count += 1;
            if !self.listed {
                continue;
            }
            if full {
                self.limited += 1;
                continue;
            }
            if formula.is_empty() {
                if self.room == 0 {
                    self.limited += 1;
                } else {
                    self.missing += 1;
                }
                continue;
            }
            let cached = match &cell.value {
                _ if unseen.blank.contains(&at) => Some(String::new()),
                _ if unseen.words.contains_key(&at) => unseen.words.get(&at).cloned(),
                Value::Number(n) => Some(formulas::number(*n)),
                Value::Text(text) => Some(text.to_string()),
                Value::Bool(b) => Some(b.to_string()),
                Value::Error(code) => Some(formulas::error(*code).into()),
                Value::Empty => Some(String::new()),
                Value::Unknown | Value::Shared(_) => None,
            };
            if !spend(
                &mut self.room,
                name.len() + cached.as_ref().map_or(0, String::len) + 1,
            ) {
                self.limited += 1;
                continue;
            }
            if cached.is_none() {
                self.uncached.add(name, || address(at.0, at.1), 1);
            }
            if let Some(direct) = &mut direct {
                direct.add(name, at, formula, cached);
                self.stored += 1;
            } else {
                self.items.push(json!({
                    "sheet": name, "cell": address(at.0, at.1),
                    "formula": format!("={}", formula.trim_start_matches('=')), "cached": cached
                }));
            }
        }
    }

    pub(crate) fn finish(self, out: &mut Builder) {
        // The cells-only view gets just an advisory. It never exposes
        // expressions, results or hidden counts in the serialized document.
        if !self.listed && self.limited != 0 {
            out.doc.programs.uncounted_formulas = true;
            return;
        }
        out.doc.programs.formulas = self.count;
        if !self.listed {
            return;
        }
        left_out(out, "formulas", self.hidden);
        self.uncached.report(out);
        if self.missing != 0 {
            warn(out, self.missing, "their expressions could not be decoded");
        }
        if self.limited != 0 {
            warn(out, self.limited, "the reading limit was reached");
        }
        if self.stored == 0 {
            out.field("formulas", serde_json::Value::Array(self.items));
        }
    }
}
