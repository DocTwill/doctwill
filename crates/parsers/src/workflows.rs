//! Static evidence only. Never invoke Excel, follow external links or publish VBA source.
use crate::{
    sheet_media::links,
    sheet_shapes::Shape,
    visibility::{Hidden, flagged},
};
mod analysis;
mod describe;
mod lex;
mod places;
mod project;
mod values;
use doctwill_core::{Builder, Error, Result, invalid, quietly};
use places::Context;
use regex::Regex;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap},
    io::{Cursor, Read},
    sync::LazyLock,
};
use zip::ZipArchive;

type Package<'a> = ZipArchive<Cursor<&'a [u8]>>;
const MAX_PART: usize = 8 << 20;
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

fn read_part(zip: &mut Package<'_>, path: &str) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    zip.by_name(path)
        .map_err(invalid)?
        .take(MAX_PART as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_PART {
        return Err(invalid("large workflow part"));
    }
    Ok(bytes)
}

/// Keep the caption and the exact anchor of a visible control with the procedure
/// it starts. The XML name, not the caption, determines an ActiveX Click handler.
fn controls(
    names: &[String],
    shapes: &[Vec<Shape>],
    context: &Context,
    procedures: &mut [analysis::Procedure],
    symbols: &analysis::Symbols,
) -> Vec<Value> {
    let mut buttons = vec![];
    for (sheet, shapes) in names.iter().zip(shapes) {
        let module = context.sheet_modules.get(&sheet.to_lowercase());
        for shape in shapes {
            let (target, index, kind) = if let Some(action) = &shape.action {
                let target = action.strip_prefix("[0]!").unwrap_or(action);
                let index = symbols.lookup("", target);
                (
                    target.to_owned(),
                    index,
                    shape.kind.as_deref().unwrap_or("Shape"),
                )
            } else if let (Some(control), Some(module)) = (&shape.control, module) {
                let target = format!("{module}.{control}_Click");
                let Some(index) = symbols.lookup("", &target) else {
                    continue;
                };
                (target, Some(index), "ActiveX")
            } else {
                continue;
            };
            let cell = shape.at.map(|(r, c)| crate::spreadsheet::address(r, c));
            let label = shape.label();
            let mut button =
                json!({"sheet":sheet,"label":label,"target":target,"cell":cell,"kind":kind});
            if let Some(i) = index {
                let proc = &mut procedures[i];
                button["module"] = json!(proc.module);
                button["procedure"] = json!(proc.name);
                let at = cell.map(|s| format!(" at {s}")).unwrap_or_default();
                let what = if kind == "Button" {
                    "button"
                } else {
                    "control"
                };
                proc.triggers.push(format!(
                    "when you click the {what} “{label}”{at} on sheet {sheet}"
                ));
            }
            buttons.push(button);
        }
    }
    buttons
}

/// `shapes` is what stands on each of the sheets in `names`. `whole` says that nothing of it was
/// left out, because it could not be read.
pub(super) fn inspect(
    out: &mut Builder,
    bytes: &[u8],
    visible: &HashMap<String, Hidden>,
    names: &[String],
    shapes: &[Vec<Shape>],
    whole: bool,
) {
    let Ok(mut zip) = ZipArchive::new(Cursor::new(bytes)) else {
        return;
    };
    let mut modules = vec![];
    let mut procedures = vec![];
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
    let project = links(&mut zip, "xl/workbook.xml", "vbaProject")
        .ok()
        .and_then(|parts| parts.into_values().next())
        .or_else(|| {
            zip.index_for_name("xl/vbaProject.bin")
                .map(|_| "xl/vbaProject.bin".to_string())
        });
    if let Some(path) = project {
        let source = read_part(&mut zip, &path)
            .ok()
            .and_then(|bytes| quietly(|| project::read(bytes)).ok().flatten());
        if let Some(modules) = &source {
            context.forms = modules
                .iter()
                .filter(|m| m.form)
                .map(|m| m.name.to_lowercase())
                .collect();
        }
        if let Some(source) = source
            && let Some((found, defs)) = analysis::procedures(&source, &context, limit)
        {
            modules = source.into_iter().map(|m| m.name).collect();
            procedures = found;
            symbols = defs;
            status = "parsed";
        } else {
            status = "unreadable"
        }
    }
    let mut buttons = controls(names, shapes, &context, &mut procedures, &symbols);
    if describe::describe(&mut procedures, &context, limit).is_none() {
        procedures.clear();
        buttons = controls(
            names,
            shapes,
            &context,
            &mut procedures,
            &analysis::Symbols::default(),
        );
        status = "unreadable";
    }
    if status == "parsed" && symbols.1 {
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
    out.field("workflows",json!({"analysis":"static","vba":status,"partial":partial,
        "code_names":code_names,"modules":modules,"procedures":procedures,"controls":buttons,"named_ranges":ranges,"macro_sheets":macro_sheets}));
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
