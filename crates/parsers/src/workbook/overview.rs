//! What a workbook is made of: its sheets with what stands on them and which sheets they take
//! values from, its buttons and macros, its names, and the other files that it reads.
//!
//! A question about the whole workbook finds one passage that says this. Everything in it is
//! counted or copied from what shows, and nothing is guessed. A workbook of a single sheet without
//! macros says as much in its other passages, but for the names that stand for a value.
use super::{
    calculations::shown,
    formula::{Token, pieces},
    labels::{Labels, Visibility},
    layout::{Line, Table},
    model::{Kind, Sheet},
    packet::{CELL, Maker, Packet, range},
    parts::{Parts, moves, unquoted},
    rows::{clip, quote},
    structured::Tables,
};
use crate::{spreadsheet::address, workflows::CALCULATES};
use doctwill_core::Document;
use serde_json::{Value, json};
use std::{
    cmp::Reverse,
    collections::{BTreeSet, HashMap, HashSet},
};

/// Bytes of a title or a description, and of a name.
const WORDS: usize = 120;
const NAME: usize = 48;
/// Column names or sheets to tell, buttons or charts of a sheet, and names of cells. Other passages
/// have all of them.
const COLUMNS: usize = 12;
const THINGS: usize = 8;
const NAMES: usize = 24;

/// The first of some things, with the number of those that are left out.
fn some(things: &[String], most: usize) -> String {
    let told = things[..things.len().min(most)].join(", ");
    match things.len().saturating_sub(most) {
        0 => told,
        more => format!("{told} and {more} more"),
    }
}

fn many(count: usize, one: &str, more: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { more })
}

fn text<'v>(value: &'v Value, key: &str) -> &'v str {
    value[key].as_str().unwrap_or_default()
}

fn list<'v>(value: &'v Value, key: &str) -> &'v [Value] {
    value[key].as_array().map_or(&[], |all| all)
}

/// What people call something to click on, as Excel's own list of controls does: one and several.
fn called(control: &Value) -> (&'static str, &'static str) {
    match text(control, "kind") {
        "Button" => ("button", "buttons"),
        "Checkbox" => ("check box", "check boxes"),
        "Drop" => ("drop-down list", "drop-down lists"),
        "GBox" => ("group box", "group boxes"),
        "List" => ("list box", "list boxes"),
        "Pict" => ("picture", "pictures"),
        "Radio" => ("option button", "option buttons"),
        "Scroll" => ("scroll bar", "scroll bars"),
        "Shape" => ("shape", "shapes"),
        "Spin" => ("spin button", "spin buttons"),
        _ => ("control", "controls"),
    }
}

/// With a large first letter, as a sentence starts.
fn first(words: &str) -> String {
    let (one, rest) = words.split_at(words.len().min(1));
    one.to_uppercase() + rest
}

/// The module and the name of a macro.
fn own(procedure: &Value) -> (&str, &str) {
    (text(procedure, "module"), text(procedure, "name"))
}

/// Things by the sheet that they are on.
fn by_sheet<'v>(
    things: &'v [Value],
    sheet: impl Fn(&'v Value) -> &'v str,
) -> HashMap<&'v str, Vec<&'v Value>> {
    let mut found: HashMap<_, Vec<_>> = HashMap::new();
    for thing in things {
        found.entry(sheet(thing)).or_default().push(thing);
    }
    found
}

/// Only actual references in visible expressions justify a source. A
/// hyperlink label containing "!" does not read the named sheet, and a
/// package relationship alone says nothing about which sheet uses it.
fn sources(
    labels: &Labels<'_>,
    parts: &Parts,
    tables: &Tables,
    index: usize,
    files: &mut std::collections::BTreeMap<String, Value>,
) -> BTreeSet<usize> {
    let own = &labels.book.sheets[index];
    let mut found = BTreeSet::new();
    // The columns whose last formula has a name or a table, which can stand for something else in
    // the next row.
    let mut named = HashSet::new();
    for formula in &own.formulas {
        let caller = (formula.row, formula.column);
        // A copy reads the same sheets and files as the formula above.
        if !named.contains(&caller.1) && own.repeats(formula) {
            continue;
        }
        named.remove(&caller.1);
        for (token, _) in pieces(own.expression(formula)) {
            if matches!(token, Token::Table(..) | Token::Name { .. }) {
                named.insert(caller.1);
            }
            let source = match token {
                Token::Place { sheet, .. } => sheet,
                Token::Table(qualifier, table) => {
                    if qualifier.is_some() {
                        qualifier
                    } else {
                        if let Some((on, area)) = tables.resolve(table, index, caller)
                            && labels.visibility(on, area) != Visibility::Hidden
                        {
                            found.insert(on);
                        }
                        continue;
                    }
                }
                Token::Name { sheet, name } => {
                    if sheet.is_some_and(|s| s.contains('[')) {
                        sheet
                    } else {
                        let scope = sheet.and_then(unquoted);
                        let Some(defined) = parts
                            .name(scope.as_deref().unwrap_or(&own.name), name)
                            .filter(|n| !n.hidden)
                        else {
                            continue;
                        };
                        let Some((source, _, _)) = defined.at(caller) else {
                            continue;
                        };
                        source
                    }
                }
                _ => continue,
            };
            let Some(source) = source else { continue };
            if let Some((file, _)) = parts.file(source) {
                files.entry(clip(file, WORDS)).or_insert_with(|| {
                    json!({
                        "sheet":own.name,"cell":address(caller.0,caller.1)
                    })
                });
            } else if let Some(on) = unquoted(source).and_then(|name| labels.sheet(&name)) {
                found.insert(on);
            }
        }
    }
    found.remove(&index);
    found
}

/// What a sheet says about itself first: the title of its first table, or its first text.
fn title(tables: &[Table<'_>]) -> Option<String> {
    let table = tables.first()?;
    let alone = |line: &&Line<'_>| line.cells.len() == 1 && line.cells[0].kind == Kind::Text;
    let first = || table.lines.first().filter(alone).map(|line| &line.cells[0]);
    let cell = table.titles.first().copied().or_else(first)?;
    let words = quote(table.sheet.shown(cell), WORDS);
    let own = words != table.sheet.name && words.contains(char::is_alphabetic);
    own.then_some(words)
}

/// The table with names for its columns that has the most values, and how many such tables there are.
fn rows(tables: &[Table<'_>]) -> Option<String> {
    let named = tables.iter().filter(|table| !table.header.is_empty());
    let values = |table: &&Table<'_>| -> usize {
        let body = table.lines[table.body..].iter();
        body.map(|line| line.cells.len()).sum()
    };
    let count = named.clone().count();
    let table = named.max_by_key(|table| (values(table), Reverse(table.lines[0].row)))?;
    // A name that several columns share is told once.
    let mut told = HashSet::new();
    let names = (0..table.columns.len()).map(|i| table.told(i, NAME));
    let names = names.filter(|name| !name.is_empty() && told.insert(name.clone()));
    let names: Vec<_> = names.collect();
    let rows = many(table.lines.len() - table.body, "row", "rows");
    let names = some(&names, COLUMNS);
    Some(match count {
        1 => format!("{rows} with {names}"),
        _ => format!("{count} tables, the largest with {rows} of {names}"),
    })
}

struct Speaker<'a> {
    sheets: &'a [Sheet],
    /// The sheets that each sheet takes values from, and those that take values from it.
    sources: Vec<BTreeSet<usize>>,
    readers: Vec<Vec<usize>>,
    charts: HashMap<&'a str, Vec<&'a Value>>,
    controls: HashMap<&'a str, Vec<&'a Value>>,
    procedures: HashMap<(&'a str, &'a str), &'a Value>,
}

impl<'a> Speaker<'a> {
    fn call<'i>(&self, indexes: impl IntoIterator<Item = &'i usize>) -> String {
        let names = indexes
            .into_iter()
            .map(|&i| clip(&self.sheets[i].name, NAME));
        some(&names.collect::<Vec<_>>(), COLUMNS)
    }

    fn sheet(&self, index: usize, tables: &[Table<'_>]) -> String {
        let sheet = &self.sheets[index];
        let mut says: Vec<String> = rows(tables).into_iter().collect();
        if !sheet.formulas.is_empty() {
            // One formula can fill many cells, so the cells are counted.
            let mut cells = sheet.formulas.len();
            if sheet.formulas.iter().any(|f| f.array_end.is_some()) {
                // Count visible stored results, never the rectangular area
                // declared by the file. The anchor has already been counted.
                cells += sheet
                    .cells
                    .iter()
                    .filter(|cell| {
                        sheet
                            .anchor(cell)
                            .is_some_and(|f| (f.row, f.column) != (cell.row, cell.column))
                    })
                    .count();
            }
            let mut line = match cells {
                1 => "a formula in 1 cell".to_owned(),
                count => format!("formulas in {count} cells"),
            };
            if !self.sources[index].is_empty() {
                line.push_str(" with values from ");
                line.push_str(&self.call(&self.sources[index]));
            }
            says.push(line);
        }
        if !self.readers[index].is_empty() {
            says.push(format!(
                "used by formulas of {}",
                self.call(&self.readers[index])
            ));
        }
        says.extend(self.charts(&sheet.name));
        match sheet.end {
            Some(0) => says.push("its rows are left out".into()),
            Some(end) => says.push(format!("read only up to row {end}")),
            None => {}
        }
        let mut line = clip(&sheet.name, WORDS);
        if let Some(title) = title(tables) {
            line = format!("{line} › {title}");
        }
        match says.is_empty() {
            true => line,
            false => format!("{line}: {}", says.join("; ")),
        }
    }

    fn charts(&self, sheet: &str) -> Option<String> {
        let charts = self.charts.get(sheet)?;
        let titles = charts.iter().map(|chart| text(chart, "title"));
        let titles = titles.filter(|title| !title.is_empty());
        let titles: Vec<_> = titles.map(|title| quote(title, WORDS)).collect();
        let count = many(charts.len(), "chart", "charts");
        Some(match charts.len() - titles.len() {
            0 => format!("{count}: {}", some(&titles, THINGS)),
            all if all == charts.len() => format!("{count} without a title"),
            rest => format!("{count}, {rest} without a title: {}", some(&titles, THINGS)),
        })
    }

    /// The buttons of a sheet with what they start. Those that cannot be told apart are one.
    fn buttons(&self, sheet: &str) -> Vec<String> {
        let mut found: Vec<(&Value, usize)> = Vec::new();
        let mut known = HashMap::new();
        for &control in self.controls.get(sheet).into_iter().flatten() {
            let kind = text(control, "kind");
            let key = (text(control, "label"), text(control, "target"), kind);
            let at = *known.entry(key).or_insert(found.len());
            match found.get_mut(at) {
                Some((_, count)) => *count += 1,
                None => found.push((control, 1)),
            }
        }
        let (told, rest) = found.split_at(found.len().min(THINGS));
        let mut says: Vec<_> = told
            .iter()
            .map(|&(control, count)| {
                let (one, several) = called(control);
                let (what, starts) = match count {
                    1 => (first(one), "starts"),
                    _ => (format!("{count} {several}"), "start"),
                };
                let name = match clip(text(control, "label"), WORDS) {
                    label if label.is_empty() => format!("{what} without a label"),
                    label => format!("{what} “{label}”"),
                };
                let target = clip(text(control, "target"), WORDS);
                let line = format!("{name} on {sheet} {starts} {target}");
                let procedure = (text(control, "module"), text(control, "procedure"));
                let does = self.procedures.get(&procedure).map(|p| does(p));
                match does.filter(|does| !does.is_empty()) {
                    Some(does) => format!("{line}. {does}"),
                    None => line,
                }
            })
            .collect();
        if !rest.is_empty() {
            let names = rest.iter().map(|(control, _)| {
                let target = clip(text(control, "target"), NAME);
                match text(control, "label") {
                    "" => target,
                    label => format!("“{}” ({target})", clip(label, NAME)),
                }
            });
            let names = some(&names.collect::<Vec<_>>(), COLUMNS);
            let same = |(control, _): &&(&Value, usize)| called(control) == called(rest[0].0);
            let (one, several) = match rest.iter().all(|thing| same(&thing)) {
                true => called(rest[0].0),
                false => ("control", "controls"),
            };
            let what = many(rest.len(), one, several).replacen(' ', " more ", 1);
            says.push(format!("{what} on {sheet}: {names}"));
        }
        says
    }
}

/// Keep the scope of a macro even when its first action quotes a long
/// message. The account of omitted actions ends with at most two counts.
fn does(procedure: &Value) -> String {
    let summary = text(procedure, "summary");
    let most = 2 * WORDS;
    if summary.len() <= most {
        return clip(summary, most);
    }
    let mut first = summary;
    for _ in 0..2 {
        let Some((head, last)) = first.rsplit_once(". ") else {
            break;
        };
        if !last.starts_with("It ") && !last.starts_with("The called procedure ")
            || ![" cell.", " cells.", " step.", " steps."]
                .iter()
                .any(|ending| last.ends_with(ending))
        {
            break;
        }
        if summary.len() - head.len() > WORDS {
            break;
        }
        first = &first[..head.len() + 1];
    }
    let counts = &summary[first.len()..];
    clip(first, most - counts.len()) + counts
}

/// What the passage says in one place, and where that stands.
struct Entry {
    line: String,
    proof: Vec<Value>,
}

impl Entry {
    fn new(line: String, proof: Value) -> Self {
        let proof = vec![proof];
        Self { line, proof }
    }
}

/// Whether a defined-name expression references any hidden sheet, cell, table or hidden name.
pub(super) fn concealed_expr(
    labels: &Labels<'_>,
    parts: &Parts,
    structured: &Tables,
    expr: &str,
) -> bool {
    let mut pending = vec![(expr, 0u8)];
    let mut left = 2048usize;
    while let Some((text, depth)) = pending.pop() {
        if depth > 8 || text.len() > 8192 {
            return true;
        }
        for (token, _) in pieces(text) {
            let Some(next) = left.checked_sub(1) else {
                return true;
            };
            left = next;
            match token {
                Token::Name { sheet, name } => {
                    let scope = sheet.and_then(unquoted);
                    if let Some(scope) = &scope
                        && parts.hides(scope)
                    {
                        return true;
                    }
                    if let Some(found) = parts.name(scope.as_deref().unwrap_or(""), name) {
                        if found.hidden {
                            return true;
                        }
                        pending.push((&found.text, depth + 1));
                    }
                }
                Token::Place { sheet, first, last } => {
                    let Some(sheet) = sheet else {
                        return true;
                    };
                    if parts.file(sheet).is_some() {
                        continue;
                    }
                    let Some(name) = unquoted(sheet) else {
                        return true;
                    };
                    if parts.hides(&name) {
                        return true;
                    }
                    let Some(on) = labels.sheet(&name) else {
                        return true;
                    };
                    let (start, end) = super::calculations::span(first, last);
                    if labels.visibility(on, calamine::Dimensions { start, end })
                        != Visibility::Visible
                    {
                        return true;
                    }
                }
                Token::Table(sheet, table) => {
                    if sheet
                        .and_then(unquoted)
                        .is_some_and(|name| parts.hides(&name))
                    {
                        return true;
                    }
                    let Some((on, area)) = structured.resolve(table, 0, (0, 0)) else {
                        return true;
                    };
                    if labels.visibility(on, area) != Visibility::Visible {
                        return true;
                    }
                }
                _ => (),
            }
        }
    }
    false
}

/// Visible defined names that hold constants or formulas rather than a fixed cell range.
fn named_formulas(labels: &Labels<'_>, parts: &Parts, structured: &Tables) -> Option<Entry> {
    let mut items = Vec::new();
    for name in parts.names() {
        let text = name.text.trim();
        if text.is_empty() || text.starts_with('#') || name.place().is_some() {
            continue;
        }
        if concealed_expr(labels, parts, structured, text) {
            continue;
        }
        items.push(format!(
            "{} ({})",
            clip(&name.name, NAME),
            clip(&shown(parts, text), WORDS)
        ));
    }
    if items.is_empty() {
        return None;
    }
    let line = format!("Named values and formulas: {}", some(&items, NAMES));
    let proof = labels
        .book
        .sheets
        .first()
        .map(|s| json!({"sheet": s.name}))
        .into_iter()
        .collect();
    Some(Entry { line, proof })
}

/// The names of cells that show, with their cells.
fn names(labels: &Labels<'_>, parts: &Parts) -> Option<Entry> {
    let names = parts.names().filter_map(|name| {
        // A name without a `$` stands for other cells in each cell that uses it.
        let (sheet, area) = name.place().filter(|_| !moves(&name.text))?;
        let index = labels.sheet(&sheet)?;
        let sheet = &labels.book.sheets[index].name;
        let cells = range(area.start, area.end);
        let said = format!("{} ({sheet}!{cells})", clip(&name.name, NAME));
        let shows = labels.visibility(index, area) != Visibility::Hidden;
        shows.then(|| (said, json!({"sheet": sheet, "range": cells})))
    });
    let (names, mut proof): (Vec<_>, Vec<_>) = names.unzip();
    proof.truncate(NAMES);
    let line = format!("Names of cells: {}", some(&names, NAMES));
    (!names.is_empty()).then_some(Entry { line, proof })
}

/// Writes the overview. Where it names all sheets, one of which the name is all that there is to say needs no passage of
/// its own.
pub(super) fn passage(
    maker: &mut Maker<'_>,
    labels: &Labels<'_>,
    parts: &Parts,
    document: &Document,
    tables: &[Vec<Table<'_>>],
    structured: &Tables,
    queries: &[super::queries::Summary],
) {
    let fields = &document.metadata.fields;
    let none = Value::Null;
    let flows = fields.get("workflows").unwrap_or(&none);
    let charts = fields.get("charts").and_then(Value::as_array);
    let charts = charts.map_or(&[][..], |charts| charts);
    let procedures = list(flows, "procedures");
    let controls = list(flows, "controls");
    let sheets = &labels.book.sheets;
    // The document's visible tab list has the worksheets first and the
    // chart sheets after them. Only the former have a grid in the model.
    let tabs = fields
        .get("sheet_names")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    let diagrams = tabs.get(sheets.len()..).unwrap_or_default();
    let count = many(sheets.len() + diagrams.len(), "sheet", "sheets");
    let head = format!("Overview of the workbook: {count}");
    let named = named_formulas(labels, parts, structured);
    if sheets.len() + diagrams.len() < 2 && procedures.is_empty() && queries.is_empty() {
        return write(maker, &head, Vec::from_iter(named));
    }
    let mut files = std::collections::BTreeMap::new();
    let sources: Vec<_> = (0..sheets.len())
        .map(|index| sources(labels, parts, structured, index, &mut files))
        .collect();
    let mut readers = vec![Vec::new(); sheets.len()];
    for (reader, sources) in sources.iter().enumerate() {
        sources
            .iter()
            .for_each(|&source| readers[source].push(reader));
    }
    let speaker = Speaker {
        sheets,
        sources,
        readers,
        charts: by_sheet(charts, |chart| text(&chart["source"], "sheet")),
        controls: by_sheet(controls, |control| text(control, "sheet")),
        procedures: procedures.iter().map(|p| (own(p), p)).collect(),
    };
    let mut entries = Vec::new();
    for (index, sheet) in sheets.iter().enumerate() {
        let proof = json!({"sheet": sheet.name});
        let says = std::iter::once(speaker.sheet(index, &tables[index]));
        let says = says.chain(speaker.buttons(&sheet.name));
        entries.extend(says.map(|line| Entry::new(line, proof.clone())));
    }
    for name in diagrams.iter().filter_map(Value::as_str) {
        let charts = speaker
            .charts(name)
            .unwrap_or_else(|| "chart sheet".to_owned());
        entries.push(Entry::new(
            format!("{name}: {charts}"),
            json!({"sheet":name}),
        ));
    }
    // Macros that start by themselves (or from Ribbon customUI) are listed in the overview.
    let bound = controls
        .iter()
        .filter(|control| !text(control, "sheet").is_empty())
        .map(|control| (text(control, "module"), text(control, "procedure")));
    let bound: HashSet<_> = bound.collect();
    let when = |p: &Value| -> Vec<String> {
        let triggers = list(p, "triggers").iter().filter_map(Value::as_str);
        triggers.map(str::to_owned).collect()
    };
    let starts = |p: &&Value| {
        !bound.contains(&own(p))
            && when(p).iter().any(|when| {
                // A function of the cells that call it belongs to their formulas.
                (when.starts_with("when ") && !when.starts_with(CALCULATES))
                    || when.starts_with("before ")
                    || when.starts_with("after ")
            })
    };
    let starts: Vec<_> = procedures.iter().filter(starts).collect();
    let (first, rest) = starts.split_at(starts.len().min(THINGS));
    let proof = |p: &&Value| json!({"module": own(p).0, "procedure": own(p).1});
    for procedure in first {
        let (module, name) = own(procedure);
        let line = format!("Macro {module}.{name} starts {}", some(&when(procedure), 2));
        let line = match does(procedure) {
            does if does.is_empty() => line,
            does => format!("{line}. {does}"),
        };
        entries.push(Entry::new(line, proof(procedure)));
    }
    if !rest.is_empty() {
        let names = rest
            .iter()
            .map(|p| clip(&format!("{}.{}", own(p).0, own(p).1), NAME));
        let names = some(&names.collect::<Vec<_>>(), COLUMNS);
        let (count, start) = match rest.len() {
            1 => ("1 more macro".to_owned(), "starts by itself"),
            more => (format!("{more} more macros"), "start by themselves"),
        };
        let line = format!("{count} {start}: {names}");
        let proof = rest.iter().take(COLUMNS).map(proof).collect();
        entries.push(Entry { line, proof });
    }
    if !procedures.is_empty() {
        let modules: BTreeSet<_> = procedures.iter().map(|p| own(p).0.to_owned()).collect();
        let proof = modules
            .iter()
            .take(COLUMNS)
            .map(|module| json!({"module": module}));
        let proof = proof.collect();
        let modules = some(&Vec::from_iter(modules), COLUMNS);
        let line = format!("{} in {modules}", many(procedures.len(), "macro", "macros"));
        entries.push(Entry { line, proof });
    }
    entries.extend(names(labels, parts));
    entries.extend(named);
    if !queries.is_empty() {
        let items: Vec<String> = queries
            .iter()
            .map(|q| match &q.target {
                Some(target) => format!("{} (to {target})", clip(&q.name, NAME)),
                None => clip(&q.name, NAME),
            })
            .collect();
        let proof: Vec<Value> = queries
            .iter()
            .take(COLUMNS)
            .map(|q| json!({"part": q.part, "query": q.name}))
            .collect();
        let line = format!(
            "Power Query and data connections: {}",
            some(&items, COLUMNS)
        );
        entries.push(Entry { line, proof });
    }
    if !files.is_empty() {
        let (files, mut proof): (Vec<_>, Vec<_>) = files.into_iter().unzip();
        let line = format!("Values from other files: {}", some(&files, COLUMNS));
        proof.truncate(COLUMNS);
        entries.push(Entry { line, proof });
    }
    // A bare list of tabs and an untitled chart add no subject to search
    // for. The chart and its sheet still have their own passage.
    let plain = |(entry, sheet): (&Entry, &Sheet)| entry.line == clip(&sheet.name, WORDS);
    if entries.len() == sheets.len() + diagrams.len()
        && entries.iter().zip(sheets).all(plain)
        && diagrams.iter().filter_map(Value::as_str).all(|name| {
            speaker
                .charts
                .get(name)
                .is_none_or(|charts| charts.iter().all(|c| text(c, "title").is_empty()))
        })
    {
        return;
    }
    maker.packets.retain(|packet| packet.kind != "sheet");
    write(maker, &head, entries);
}

/// Puts the passages with these entries in front of all others.
fn write(maker: &mut Maker<'_>, head: &str, entries: Vec<Entry>) {
    let rest = maker.packets.len();
    for entry in entries {
        for (text, _) in maker.pack(head, &[entry.line]) {
            let evidence = entry.proof.iter().cloned().map(|mut proof| {
                proof["id"] = json!(maker.id());
                proof
            });
            let evidence: Vec<_> = evidence.collect();
            let mut units = maker.units_of(&text);
            units
                .iter_mut()
                .for_each(|unit| unit.cites.end = evidence.len());
            let used = maker.count(&text) + 1;
            let proof = evidence.iter().map(|one| maker.count(&one.to_string()));
            let proof = proof.sum::<usize>();
            maker.packets.push(Packet {
                category: "prose",
                kind: "workbook",
                units,
                text,
                evidence,
                lead: head.to_owned(),
                cost: (used, 2 * used + CELL + proof),
                ..Default::default()
            });
        }
    }
    maker.join(rest);
    // It is the first thing that a reader of all passages wants.
    let own = maker.packets.len() - rest;
    maker.packets.rotate_right(own);
}
