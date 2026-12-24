//! Static evidence only. Never invoke Excel, follow external links or publish VBA source.
use crate::{
    folders,
    sheet_media::links,
    sheet_shapes::Shape,
    visibility::{Hidden, flagged},
};
mod analysis;
mod container;
mod describe;
mod forms;
mod lex;
mod paths;
mod places;
mod project;
mod values;
mod words;
use doctwill_core::{Builder, Error, Result, invalid, quietly};
use places::{BELOW, Context};
use regex::Regex;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    io::{Cursor, Read},
    sync::LazyLock,
};
pub(crate) use values::{mentions, password};
use zip::ZipArchive;

type Package<'a> = ZipArchive<Cursor<&'a [u8]>>;
const MAX_PART: usize = 8 << 20;
/// A project with the pictures of its forms. Only its code counts towards the bound of `project`.
const MAX_PROJECT: usize = 64 << 20;
static ADDRESS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\$?[a-z]{1,3}\$?[1-9][0-9]{0,6}(:\$?[a-z]{1,3}\$?[1-9][0-9]{0,6})?$").unwrap()
});

/// Why a part was left out, when it was beyond the bounds of a tree.
fn bound(error: &Error) -> String {
    if crate::tree::exceeded(error) {
        format!(": {error}")
    } else {
        String::new()
    }
}

fn read_project(zip: &mut Package<'_>, path: &str) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    zip.by_name(path)
        .map_err(invalid)?
        .take(MAX_PROJECT as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_PROJECT {
        return Err(invalid("large workflow part"));
    }
    Ok(bytes)
}

fn project_name(zip: &mut Package<'_>) -> Option<String> {
    links(zip, "xl/workbook.xml", "vbaProject")
        .ok()
        .and_then(|parts| parts.into_values().next())
        .or_else(|| {
            zip.index_for_name("xl/vbaProject.bin")
                .map(|_| "xl/vbaProject.bin".to_string())
        })
}

fn counted(out: &mut Builder, project: Option<project::Project>) {
    match quietly(|| project.and_then(|p| analysis::count(&p.modules, out.limits.max_output_bytes)))
        .ok()
        .flatten()
    {
        Some(n) => out.doc.programs.macros = n,
        None => out.doc.programs.unreadable_vba = true,
    }
}

/// The project reader is bounded and never executes code. For a view of cells
/// alone stop at the declarations, before resolving calls or describing steps.
pub(super) fn count(out: &mut Builder, bytes: &[u8]) {
    let Ok(mut zip) = ZipArchive::new(Cursor::new(bytes)) else {
        return;
    };
    if let Some(path) = project_name(&mut zip) {
        let project = read_project(&mut zip, &path)
            .ok()
            .and_then(|data| quietly(|| project::read(data)).ok().flatten());
        counted(out, project);
    }
}

pub(super) fn count_xls(out: &mut Builder, bytes: &[u8]) {
    if project::has_xls_vba(bytes) {
        counted(out, quietly(|| project::read_xls(bytes)).ok().flatten());
    }
}

/// Keep the caption and the exact anchor of a visible control with the procedure
/// it starts. The XML name, not the caption, determines an ActiveX event handler.
fn controls(
    names: &[String],
    shapes: &[Vec<Shape>],
    context: &Context,
    procedures: &mut [analysis::Procedure],
    symbols: &analysis::Symbols,
) -> Vec<Value> {
    const ACTIVEX_EVENTS: &[(&str, &str)] = &[
        ("Click", "when you click the control"),
        ("DblClick", "when you double-click the control"),
        ("Change", "when you change the control"),
        ("GotFocus", "when the control gets focus"),
        ("LostFocus", "when the control loses focus"),
        ("SpinUp", "when you spin up the control"),
        ("SpinDown", "when you spin down the control"),
    ];
    let mut buttons = vec![];
    for (sheet, shapes) in names.iter().zip(shapes) {
        let module = context.sheet_modules.get(&sheet.to_lowercase());
        for shape in shapes {
            let cell = shape.at.map(|(r, c)| crate::spreadsheet::address(r, c));
            let label = shape.label();
            let at = cell
                .as_ref()
                .map(|s| format!(" at {s}"))
                .unwrap_or_default();
            if let Some(action) = &shape.action {
                let target = action.strip_prefix("[0]!").unwrap_or(action).to_owned();
                let index = symbols.lookup("", &target);
                let kind = shape.kind.as_deref().unwrap_or("Shape");
                let mut button =
                    json!({"sheet":sheet,"label":label,"target":target,"cell":cell,"kind":kind});
                if let Some(i) = index {
                    let proc = &mut procedures[i];
                    button["module"] = json!(proc.module);
                    button["procedure"] = json!(proc.name);
                    let what = if kind == "Button" {
                        "button"
                    } else {
                        "control"
                    };
                    proc.triggers.push(format!(
                        "when you click the {what} “{label}”{at} on sheet {sheet}"
                    ));
                    if !proc.sheets.contains(sheet) {
                        proc.sheets.push(sheet.clone());
                    }
                }
                buttons.push(button);
            } else if let (Some(control), Some(module)) = (&shape.control, module) {
                for &(suffix, phrase) in ACTIVEX_EVENTS {
                    let target = format!("{module}.{control}_{suffix}");
                    let Some(i) = symbols.lookup("", &target) else {
                        continue;
                    };
                    let proc = &mut procedures[i];
                    let mut button = json!({
                        "sheet": sheet,
                        "label": label,
                        "target": target,
                        "cell": cell,
                        "kind": "ActiveX",
                    });
                    button["module"] = json!(proc.module);
                    button["procedure"] = json!(proc.name);
                    proc.triggers
                        .push(format!("{phrase} “{label}”{at} on sheet {sheet}"));
                    if !proc.sheets.contains(sheet) {
                        proc.sheets.push(sheet.clone());
                    }
                    buttons.push(button);
                }
            }
        }
    }
    buttons
}

/// The buttons as the passages tell them. One can start a macro of another workbook, which it names
/// with its folders.
fn told(mut buttons: Vec<Value>) -> Vec<Value> {
    for button in &mut buttons {
        for field in ["label", "target"] {
            if let Value::String(text) = &mut button[field] {
                folders::clear(text);
            }
        }
    }
    buttons
}

/// Read Ribbon customUI callbacks (Office 2007/2010+ XML extensibility) and attach them
/// as triggers on resolved VBA procedures. Prefer Excel 2010+ (customUI14) when both exist.
fn ribbon(
    zip: &mut Package<'_>,
    procedures: &mut [analysis::Procedure],
    symbols: &analysis::Symbols,
) -> Vec<Value> {
    let Ok(rels_xml) = crate::tree::text(zip, "_rels/.rels") else {
        return vec![];
    };
    let Ok(rels_doc) = crate::tree::parse(&rels_xml) else {
        return vec![];
    };
    let (mut ui14, mut ui07) = (None, None);
    for n in rels_doc.descendants().filter(|n| n.is_element()) {
        if n.tag_name().name() != "Relationship" || n.attribute("TargetMode") == Some("External") {
            continue;
        }
        let (Some(kind), Some(target)) = (n.attribute("Type"), n.attribute("Target")) else {
            continue;
        };
        let path = target.trim_start_matches('/').to_owned();
        if kind.ends_with("/2007/relationships/ui/extensibility") {
            ui14.get_or_insert(path);
        } else if kind.ends_with("/2006/relationships/ui/extensibility") {
            ui07.get_or_insert(path);
        }
    }
    let Some(part) = ui14.or(ui07) else {
        return vec![];
    };
    let Ok(xml) = crate::tree::text(zip, &part) else {
        return vec![];
    };
    let Ok(doc) = crate::tree::parse(&xml) else {
        return vec![];
    };
    let clean = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut found = vec![];
    for node in doc.descendants().filter(|n| n.is_element()) {
        if node
            .attribute("visible")
            .is_some_and(|v| v.eq_ignore_ascii_case("false") || v == "0")
        {
            continue;
        }
        let tag = node.tag_name().name();
        if tag == "customUI"
            && let Some(on_load) = node
                .attribute("onLoad")
                .map(str::trim)
                .filter(|s| !s.is_empty())
        {
            let target = on_load.strip_prefix("[0]!").unwrap_or(on_load);
            if let Some(i) = symbols.lookup("", target) {
                let trig = "when the ribbon loads".to_owned();
                if !procedures[i].triggers.contains(&trig) {
                    procedures[i].triggers.push(trig);
                }
            }
            continue;
        }
        let Some(action) = node
            .attribute("onAction")
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let hidden_ancestor = node.ancestors().skip(1).any(|a| {
            a.attribute("visible")
                .is_some_and(|v| v.eq_ignore_ascii_case("false") || v == "0")
        });
        if hidden_ancestor {
            continue;
        }
        let label = node
            .attribute("label")
            .or_else(|| node.attribute("screentip"))
            .or_else(|| node.attribute("id"))
            .map(clean)
            .unwrap_or_default();
        let tab = node
            .ancestors()
            .find(|a| a.tag_name().name() == "tab")
            .and_then(|t| t.attribute("label"))
            .map(clean)
            .filter(|s| !s.is_empty());
        let target = action.strip_prefix("[0]!").unwrap_or(action).to_owned();
        let what = match tag {
            "button" | "splitButton" => "ribbon button",
            "toggleButton" => "ribbon toggle button",
            "checkBox" => "ribbon check box",
            "dropDown" | "comboBox" | "gallery" => "ribbon list",
            _ => "ribbon control",
        };
        let mut entry = json!({
            "sheet": "",
            "label": label,
            "target": target,
            "cell": Value::Null,
            "kind": "Ribbon",
        });
        if let Some(tab) = &tab {
            entry["tab"] = json!(tab);
        }
        if let Some(i) = symbols.lookup("", &target) {
            let proc = &mut procedures[i];
            entry["module"] = json!(proc.module);
            entry["procedure"] = json!(proc.name);
            let where_ = tab
                .as_ref()
                .map(|t| format!(" on tab {t}"))
                .unwrap_or_default();
            let trig = format!("when you click the {what} “{label}”{where_}");
            if !proc.triggers.contains(&trig) {
                proc.triggers.push(trig);
            }
        }
        found.push(entry);
    }
    found
}

/// What the sheets call the places that macros work on.
pub(super) trait Names {
    /// The name of one cell.
    fn cell(&self, sheet: &str, row: u32, column: u32) -> Option<String>;
    /// The name of a column between two rows, and the row where that name stands. Without rows it
    /// is the column where a new row goes, behind the last one.
    fn column(&self, sheet: &str, column: u32, rows: Option<(u32, u32)>) -> Option<(String, u32)>;
}

/// Put the names into the words of the steps. They are known only when the cells have been read.
pub(super) fn name(fields: &mut BTreeMap<String, Value>, names: Option<&dyn Names>) {
    let procedures = fields
        .get_mut("workflows")
        .and_then(|flows| flows.get_mut("procedures"))
        .and_then(Value::as_array_mut);
    let mut known = HashMap::new();
    for procedure in procedures.into_iter().flatten() {
        let mut heads = BTreeMap::<String, BTreeSet<u32>>::new();
        let mut called = |sheet: &str, columns: (u32, u32), rows: (u32, u32)| {
            let names = names.filter(|_| columns.0 == columns.1)?;
            let key = (sheet.to_owned(), columns.0, rows);
            let found = known.entry(key).or_insert_with(|| match rows {
                (BELOW, _) => names.column(sheet, columns.0, None),
                (top, bottom) if top == bottom => names
                    .cell(sheet, top, columns.0)
                    .map(|name| (name, u32::MAX)),
                rows => names.column(sheet, columns.0, Some(rows)),
            });
            let (name, head) = found.clone()?;
            if head != u32::MAX {
                heads.entry(sheet.to_owned()).or_default().insert(head + 1);
            }
            Some(name)
        };
        let mut tell = |value: &mut Value| {
            if let Value::String(text) = value
                && text.contains(places::OPEN)
            {
                *text = places::named(text, &mut called);
            }
        };
        for step in procedure["steps"].as_array_mut().into_iter().flatten() {
            tell(&mut step["text"]);
            tell(&mut step["condition"]);
        }
        tell(&mut procedure["summary"]);
        tell(&mut procedure["description"]);
        if let Value::String(text) = &mut procedure["description"] {
            let heads: Vec<_> = heads
                .into_iter()
                .flat_map(|(sheet, rows)| {
                    let row = move |row| format!("row {row} of sheet {sheet}");
                    rows.into_iter().map(row)
                })
                .collect();
            if !heads.is_empty() {
                text.push_str(&format!(
                    "\nThe names of columns stand in {}.",
                    heads.join(", ")
                ));
            }
        }
    }
}

/// How the start of a function by the cells that call it begins.
pub(super) const CALCULATES: &str = "when Excel calculates ";

/// Tell which cells start the functions of the macros: `cells` gives the words for them, by the
/// number that a function has here. Excel finds it by its name alone or behind its module.
pub(super) fn used(
    fields: &mut BTreeMap<String, Value>,
    cells: impl FnOnce(&HashMap<String, usize>) -> BTreeMap<usize, String>,
) {
    let Some(flows) = fields.get_mut("workflows") else {
        return;
    };
    // The module of a sheet can hold a function of the same name, which no cell can call.
    let sheets: BTreeSet<String> = (flows["code_names"].as_object().into_iter())
        .flat_map(|names| names.keys().cloned())
        .collect();
    let Some(procedures) = flows.get_mut("procedures").and_then(Value::as_array_mut) else {
        return;
    };
    // A name that several functions have leads to none of them.
    let mut functions: HashMap<String, Option<usize>> = HashMap::new();
    for (i, procedure) in procedures.iter().enumerate() {
        let (Some("function"), Some(module), Some(name)) = (
            procedure["kind"].as_str(),
            procedure["module"].as_str(),
            procedure["name"].as_str(),
        ) else {
            continue;
        };
        if sheets.contains(module) {
            continue;
        }
        for name in [
            name.to_lowercase(),
            format!("{module}.{name}").to_lowercase(),
        ] {
            functions
                .entry(name)
                .and_modify(|found| *found = None)
                .or_insert(Some(i));
        }
    }
    let functions: HashMap<_, _> = functions
        .into_iter()
        .filter_map(|(name, found)| Some((name, found?)))
        .collect();
    if functions.is_empty() {
        return;
    }
    for (i, places) in cells(&functions) {
        let procedure = &mut procedures[i];
        let start = format!("{CALCULATES}{places}");
        if let Value::String(text) = &mut procedure["description"] {
            let head = text.find('\n').unwrap_or(text.len());
            let line = "\nStarts ";
            if text[head..].starts_with(line) {
                let end = text[head + 1..].find('\n');
                let end = end.map_or(text.len(), |end| head + 1 + end);
                text.insert_str(end, &format!(" or {start}"));
            } else {
                text.insert_str(head, &format!("{line}{start}"));
            }
        }
        if let Value::Array(triggers) = &mut procedure["triggers"] {
            triggers.push(json!(start));
        }
        procedure["entry"] = json!(true);
    }
}

/// `shapes` is what stands on each of the sheets in `names`. `whole` says that nothing of it was
/// left out, because it could not be read. `named` says that `name` follows with the names of the
/// sheets' columns. `with_source` asks for the code itself.
#[allow(clippy::too_many_arguments)]
pub(super) fn inspect(
    out: &mut Builder,
    bytes: &[u8],
    visible: &HashMap<String, Hidden>,
    names: &[String],
    shapes: &[Vec<Shape>],
    whole: bool,
    named: bool,
    with_source: bool,
) {
    let Ok(mut zip) = ZipArchive::new(Cursor::new(bytes)) else {
        return;
    };
    let mut modules = vec![];
    let mut procedures = vec![];
    let mut declarations = vec![];
    let mut status = "absent";
    let mut partial = !whole;
    let mut context = Context::default();
    let ranges = match named_ranges(&mut zip, visible, &mut context) {
        Ok(v) => v,
        Err(error) => {
            partial = true;
            out.warn(format!(
                "Workbook names could not be resolved{}.",
                bound(&error)
            ));
            vec![]
        }
    };
    for range in &ranges {
        if let (Some(name), Some(sheet), Some(address)) = (
            range["name"].as_str(),
            range["sheet"].as_str(),
            range["address"].as_str(),
        ) {
            let value = range["scope"]
                .is_null()
                .then(|| (sheet.to_owned(), address.to_owned()));
            context
                .names
                .entry(name.to_lowercase())
                .and_modify(|v| *v = None)
                .or_insert(value);
        }
    }
    let mut code_names = BTreeMap::new();
    for name in names {
        if let Some(code) = visible.get(name).and_then(|sheet| sheet.code_name.as_ref()) {
            // No two sheets share a code name. If the file says so, the first one has it.
            code_names.entry(code).or_insert(name);
            if lex::identifier(code) && name.len() <= 1024 {
                context
                    .owners
                    .entry(code.to_lowercase())
                    .or_insert_with(|| name.clone());
                context
                    .sheet_modules
                    .insert(name.to_lowercase(), code.clone());
            }
        }
    }
    let mut symbols = analysis::Symbols::default();
    let limit = out.limits.max_output_bytes;
    let project = project_name(&mut zip);
    if let Some(path) = project {
        let loaded = read_project(&mut zip, &path)
            .ok()
            .and_then(|bytes| quietly(|| project::read(bytes)).ok().flatten());
        if let Some(loaded) = &loaded {
            register_forms(&mut context, &loaded.modules, &loaded.forms);
        }
        if let Some(loaded) = loaded
            && let Some((found, defs)) = analysis::procedures(&loaded.modules, &context, limit)
        {
            procedures = found;
            symbols = defs;
            status = "parsed";
            if with_source {
                declarations = code(
                    out,
                    &loaded.modules,
                    &loaded.access,
                    &context,
                    &mut procedures,
                );
            }
            modules = loaded.modules.into_iter().map(|m| m.name).collect();
        } else {
            status = "unreadable"
        }
    }
    let mut buttons = controls(names, shapes, &context, &mut procedures, &symbols);
    buttons.extend(ribbon(&mut zip, &mut procedures, &symbols));
    if describe::describe(&mut procedures, &context, limit).is_none() {
        procedures.clear();
        let empty = analysis::Symbols::default();
        buttons = controls(names, shapes, &context, &mut procedures, &empty);
        buttons.extend(ribbon(&mut zip, &mut procedures, &empty));
        status = "unreadable";
    }
    if status == "parsed" && symbols.incomplete {
        partial = true;
        out.warn("Some VBA procedures were incomplete or beyond the analysis limits.".into());
    }
    if status == "unreadable" {
        partial = true;
        out.warn(
            "VBA source unavailable, damaged or over the analysis limit. Worksheet data retained."
                .into(),
        );
    }
    let macro_sheets = zip
        .file_names()
        .flatten()
        .any(|path| path.starts_with("xl/macrosheets/"));
    if macro_sheets {
        partial = true;
        out.warn("Legacy macro sheets are not interpreted.".into());
    }
    out.doc.programs.macros = procedures.len();
    out.doc.programs.unreadable_vba = status == "unreadable";
    out.field("workflows",json!({"analysis":"static","vba":status,"partial":partial,
        "code_names":code_names,"modules":modules,"procedures":procedures,"controls":told(buttons),"named_ranges":ranges,"macro_sheets":macro_sheets}));
    if with_source && let Some(flows) = out.doc.metadata.fields.get_mut("workflows") {
        flows["declarations"] = json!(declarations);
    }
    if !named {
        name(&mut out.doc.metadata.fields, None);
    }
}

/// Static VBA workflow analysis for legacy BIFF8 `.xls` workbooks (`_VBA_PROJECT_CUR/`).
pub(super) fn inspect_xls(
    out: &mut Builder,
    bytes: &[u8],
    workbook_code: Option<&str>,
    visible_sheets: &[(String, Option<String>)],
    macro_sheets: bool,
    with_source: bool,
) {
    let has_vba = project::has_xls_vba(bytes);
    let mut modules = vec![];
    let mut procedures = vec![];
    let mut declarations = vec![];
    let mut status = "absent";
    let mut partial = false;
    let mut context = Context {
        workbook: workbook_code
            .filter(|code| lex::identifier(code))
            .map(str::to_lowercase)
            .unwrap_or_else(|| "thisworkbook".to_owned()),
        ..Context::default()
    };
    let mut code_names = BTreeMap::new();
    for (sheet_name, code) in visible_sheets {
        if let Some(code) = code {
            code_names
                .entry(code.as_str())
                .or_insert(sheet_name.as_str());
            if lex::identifier(code) && sheet_name.len() <= 1024 {
                context
                    .owners
                    .entry(code.to_lowercase())
                    .or_insert_with(|| sheet_name.clone());
                context
                    .sheet_modules
                    .insert(sheet_name.to_lowercase(), code.clone());
            }
        }
    }
    let mut symbols = analysis::Symbols::default();
    let limit = out.limits.max_output_bytes;
    if has_vba {
        let loaded = quietly(|| project::read_xls(bytes)).ok().flatten();
        if let Some(loaded) = &loaded {
            register_forms(&mut context, &loaded.modules, &loaded.forms);
        }
        if let Some(loaded) = loaded
            && let Some((found, defs)) = analysis::procedures(&loaded.modules, &context, limit)
        {
            procedures = found;
            symbols = defs;
            status = "parsed";
            if with_source {
                declarations = code(
                    out,
                    &loaded.modules,
                    &loaded.access,
                    &context,
                    &mut procedures,
                );
            }
            modules = loaded.modules.into_iter().map(|m| m.name).collect();
        } else {
            status = "unreadable";
        }
    }
    if describe::describe(&mut procedures, &context, limit).is_none() {
        procedures.clear();
        status = "unreadable";
    }
    if status == "parsed" && symbols.incomplete {
        partial = true;
        out.warn("Some VBA procedures were incomplete or beyond the analysis limits.".into());
    }
    if status == "unreadable" {
        partial = true;
        out.warn(
            "VBA source unavailable, damaged or over the analysis limit. Worksheet data retained."
                .into(),
        );
    }
    if macro_sheets {
        partial = true;
        out.warn("Legacy macro sheets are not interpreted.".into());
    }
    out.doc.programs.macros = procedures.len();
    out.doc.programs.unreadable_vba = status == "unreadable";
    out.field(
        "workflows",
        json!({
            "analysis": "static",
            "vba": status,
            "partial": partial,
            "code_names": code_names,
            "modules": modules,
            "procedures": procedures,
            "controls": [],
            "named_ranges": [],
            "macro_sheets": macro_sheets,
        }),
    );
    if with_source && let Some(flows) = out.doc.metadata.fields.get_mut("workflows") {
        flows["declarations"] = json!(declarations);
    }
    name(&mut out.doc.metadata.fields, None);
}

fn register_forms(
    context: &mut Context,
    modules: &[project::Module],
    designs: &HashMap<String, forms::FormDesign>,
) {
    context.forms = modules
        .iter()
        .filter(|m| m.form)
        .map(|m| m.name.to_lowercase())
        .collect();
    for (form_key, design) in designs {
        if let Some(cap) = &design.caption {
            context.form_titles.insert(form_key.clone(), cap.clone());
        }
        for ctrl in &design.controls {
            if let Some(cap) = &ctrl.caption {
                context
                    .form_captions
                    .insert((form_key.clone(), ctrl.name.to_lowercase()), cap.clone());
            }
        }
    }
}

/// Give each procedure its source, and return what the modules say outside of them.
fn code(
    out: &mut Builder,
    modules: &[project::Module],
    access: &project::Access,
    context: &Context,
    procedures: &mut [analysis::Procedure],
) -> Vec<Value> {
    if access.locked {
        out.warn("The VBA project is locked for viewing. Its source code is left out.".into());
        return vec![];
    }
    let mut hidden = 0;
    let mut room = out.limits.max_output_bytes.min(MAX_PART);
    let mut rest = procedures.iter_mut().peekable();
    let mut declarations = vec![];
    for module in modules {
        let key = module.name.to_lowercase();
        let closed = access.documents.contains(&key)
            && key != context.workbook
            && !context.owners.contains_key(&key);
        hidden += usize::from(closed);
        let lines: Vec<_> = module.code.lines().collect();
        let mut told = vec![false; lines.len()];
        while let Some(procedure) = rest.next_if(|p| p.module == module.name) {
            let (first, last) = procedure.lines();
            let Some(text) = lines.get(first - 1..last.min(lines.len())) else {
                continue;
            };
            told[first - 1..last.min(lines.len())].fill(true);
            let size = text.iter().map(|line| line.len() + 1).sum::<usize>();
            if closed || size > room {
                continue;
            }
            room -= size;
            procedure.source = Some(text.join("\n"));
        }
        let mut from = 0;
        while from < lines.len() && !closed {
            let end = (from..lines.len())
                .find(|&i| told[i])
                .unwrap_or(lines.len());
            let text = lines[from..end].iter();
            // Excel keeps these lines for itself and does not show them.
            let own = |line: &str| line.starts_with("Attribute VB_");
            let shown: Vec<_> = text.skip_while(|line| own(line)).copied().collect();
            let size = shown.iter().map(|line| line.len() + 1).sum::<usize>();
            if shown.iter().any(|line| !line.trim().is_empty()) && size <= room {
                room -= size;
                let first = end - shown.len() + 1;
                declarations.push(json!({
                    "module": module.name, "lines": [first, end], "source": shown.join("\n")
                }));
            }
            from = (end..lines.len())
                .find(|&i| !told[i])
                .unwrap_or(lines.len());
        }
    }
    if hidden > 0 {
        out.warn(format!(
            "Left out the source code of {hidden} hidden sheet{}.",
            if hidden == 1 { "" } else { "s" }
        ));
    }
    declarations
}

fn named_ranges(
    zip: &mut Package<'_>,
    visible: &HashMap<String, Hidden>,
    context: &mut Context,
) -> Result<Vec<Value>> {
    let data = crate::tree::text(zip, "xl/workbook.xml")?;
    let dom = crate::tree::parse(&data)?;
    context.workbook = dom
        .descendants()
        .find(|n| n.tag_name().name() == "workbookPr")
        .and_then(|n| n.attribute("codeName"))
        .unwrap_or("ThisWorkbook")
        .to_lowercase();
    // localSheetId indexes the original workbook, including hidden sheets.
    let sheets: Vec<_> = dom
        .descendants()
        .filter(|n| n.tag_name().name() == "sheet")
        .map(|n| n.attribute("name"))
        .collect();
    Ok(dom
        .descendants()
        .filter(|n| n.tag_name().name() == "definedName")
        .filter_map(|node| {
            let name = node.attribute("name")?;
            if name.starts_with("_xlnm.") || node.attribute("hidden").is_some_and(flagged) {
                return None;
            }
            let scope = match node.attribute("localSheetId") {
                None => None,
                Some(index) => {
                    let s = sheets.get(index.parse::<usize>().ok()?)?.as_ref()?;
                    if !visible.contains_key(*s) {
                        return None;
                    }
                    Some(s)
                }
            };
            let expr = node.text()?.trim().trim_start_matches('=');
            let (sheet, area) = expr.rsplit_once('!')?;
            let sheet = sheet.trim_matches('\'').replace("''", "'");
            if !visible.contains_key(&sheet) || !ADDRESS.is_match(area) {
                return None;
            }
            Some(json!({"name":name,"scope":scope,"sheet":sheet,"address":area}))
        })
        .collect())
}

#[cfg(test)]
mod simulate;
#[cfg(test)]
mod tests;

#[cfg(test)]
mod lineage {
    use super::*;

    #[test]
    fn capture_literals_and_lineage_without_treating_comments_as_code() {
        let source = r#"Private Sub Worksheet_Change(ByVal Target As Range)
   ' Never log literal data
   Call ValidateRow
   ThisWorkbook.Worksheets("Assembly A").Range("$B$12").Value = _
       Sheets("Supply").Cells(13, 4).Value2
   If Range("C2").Value = 1 Then
      Application.Run taskName
   End If
   s = "Range(""F1"").Value"
   Rem Range("F9").Value
   Workbooks("Other").Sheets("Other").Range("B2").Value = 3
End Sub"#;
        let module = project::Module {
            name: "Plan".into(),
            standard: false,
            form: false,
            code: source.into(),
        };
        let (procedures, _) =
            analysis::procedures(&[module], &Context::default(), MAX_PART).unwrap();
        let row = serde_json::to_value(&procedures[0]).unwrap();
        let refs = row["references"].as_array().unwrap();
        assert_eq!(refs.len(), 3);
        assert_eq!(refs[0]["sheet"], "Assembly A");
        assert_eq!(refs[0]["access"], "write");
        assert_eq!(refs[1]["sheet"], "Supply");
        assert_eq!(refs[1]["address"], "D13");
        assert_eq!(refs[1]["access"], "read");
        assert_eq!(refs[2]["access"], "read");
        assert!(refs[2]["sheet"].is_null());
        assert_eq!(row["dynamic_lines"], json!([3, 7, 11]));
    }
}
