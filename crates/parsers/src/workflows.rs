//! Static evidence only. Never invoke Excel, follow external links or publish VBA source.
use crate::{sheet_media::links, visibility::Hidden};
use calamine::vba::VbaProject;
use doctwill_core::{Builder, Result, invalid};
use regex::Regex;
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeSet, HashMap},
    io::{Cursor, Read},
    sync::LazyLock,
};
use zip::ZipArchive;

type Package<'a> = ZipArchive<Cursor<&'a [u8]>>;
const MAX_PART: usize = 8 << 20;
static TOKEN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#""(?:""|[^"])*"|'[^\n]*|[\p{L}_][\w]*|[0-9]+|\S"#).unwrap());
static ADDRESS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\$?[a-z]{1,3}\$?[1-9][0-9]{0,6}(:\$?[a-z]{1,3}\$?[1-9][0-9]{0,6})?$").unwrap()
});

#[derive(Serialize, Default)]
struct Procedure {
    module: String,
    name: String,
    kind: String,
    start_line: usize,
    end_line: usize,
    calls: BTreeSet<String>,
    references: Vec<Value>,
    unresolved: usize,
}

fn literal(token: &str) -> Option<&str> {
    token.strip_prefix('"')?.strip_suffix('"')
}

fn statement(tokens: &[&str], line: usize, proc: &mut Procedure) {
    let keyword = |i: usize| {
        tokens
            .get(i)
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default()
    };
    if tokens.is_empty() || keyword(0) == "rem" {
        return;
    }
    let mut i = usize::from(keyword(0) == "call");
    if let Some(name) = tokens.get(i)
        && name.starts_with(char::is_alphabetic)
        && (i == 1 || !matches!(keyword(i + 1).as_str(), "=" | "." | "("))
    {
        proc.calls.insert(name.to_string());
    }
    for (pos, word) in tokens.iter().enumerate() {
        if word.eq_ignore_ascii_case("run") && pos > 0 && tokens[pos - 1] == "." {
            proc.unresolved += 1;
        }
        if !word.eq_ignore_ascii_case("range") && !word.eq_ignore_ascii_case("cells") {
            continue;
        }
        if tokens.get(pos + 1) != Some(&"(") {
            continue;
        }
        let mut sheet = None;
        if pos >= 1 && tokens[pos - 1] == "." {
            if pos >= 5
                && matches!(keyword(pos - 5).as_str(), "worksheets" | "sheets")
                && tokens[pos - 4] == "("
                && tokens[pos - 2] == ")"
            {
                sheet = literal(tokens[pos - 3]);
            }
            if sheet.is_none() {
                proc.unresolved += 1;
                continue;
            }
        }
        let address = if word.eq_ignore_ascii_case("range") && tokens.get(pos + 3) == Some(&")") {
            i = pos + 4;
            literal(tokens[pos + 2])
                .filter(|v| ADDRESS.is_match(v))
                .map(str::to_owned)
        } else if word.eq_ignore_ascii_case("cells")
            && tokens.get(pos + 3) == Some(&",")
            && tokens.get(pos + 5) == Some(&")")
        {
            i = pos + 6;
            tokens[pos + 2]
                .parse::<u32>()
                .ok()
                .zip(tokens[pos + 4].parse::<u32>().ok())
                .filter(|(r, c)| (1..=1048576).contains(r) && (1..=16384).contains(c))
                .map(|(r, c)| crate::spreadsheet::address(r - 1, c - 1))
        } else {
            None
        };
        let Some(address) = address else {
            proc.unresolved += 1;
            continue;
        };
        if tokens.get(i) == Some(&".")
            && matches!(
                keyword(i + 1).as_str(),
                "value" | "value2" | "formula" | "formular1c1"
            )
        {
            i += 2;
        }
        // An equality in a condition is not an assignment. Never resolve an unqualified sheet by guessing.
        let mut start = if sheet.is_some() { pos - 5 } else { pos };
        if start >= 1 && tokens[start - 1] == "." {
            if start >= 2 && keyword(start - 2) == "thisworkbook" {
                start -= 2
            } else {
                proc.unresolved += 1;
                continue;
            }
        }
        let usage =
            if tokens.get(i) == Some(&"=") && (start == 0 || (start == 1 && keyword(0) == "let")) {
                "write"
            } else if tokens[..start].contains(&"=") && tokens.get(i) != Some(&".") {
                "read"
            } else {
                "reference"
            };
        proc.references
            .push(json!({"line":line,"sheet":sheet,"address":address,"access":usage}));
    }
}

fn module(name: &str, code: &str, procedures: &mut Vec<Procedure>) {
    let mut current = None;
    let mut logical = String::new();
    let mut start = 0;
    for (idx, line) in code.lines().enumerate() {
        if logical.is_empty() {
            start = idx + 1;
        }
        if let Some(part) = line.trim_end().strip_suffix(" _") {
            logical.push_str(part);
            logical.push(' ');
            continue;
        }
        logical.push_str(line);
        let tokens: Vec<_> = TOKEN
            .find_iter(&logical)
            .map(|v| v.as_str())
            .take_while(|s| !s.starts_with('\''))
            .collect();
        for mut words in tokens.split(|s| *s == ":") {
            while words.first().is_some_and(|s| {
                matches!(
                    s.to_ascii_lowercase().as_str(),
                    "public" | "private" | "friend" | "static"
                )
            }) {
                words = &words[1..];
            }
            if words.is_empty() {
                continue;
            }
            let kind = words[0].to_ascii_lowercase();
            if matches!(kind.as_str(), "sub" | "function" | "property") {
                let offset = if kind == "property" { 2 } else { 1 };
                if let Some(proc_name) = words
                    .get(offset)
                    .filter(|s| s.starts_with(char::is_alphabetic))
                {
                    procedures.push(Procedure {
                        module: name.to_owned(),
                        name: proc_name.to_string(),
                        kind,
                        start_line: start,
                        end_line: idx + 1,
                        ..Default::default()
                    });
                    current = procedures.last_mut();
                }
            } else if let Some(proc) = current.as_deref_mut() {
                proc.end_line = idx + 1;
                if kind == "end"
                    && words
                        .get(1)
                        .is_some_and(|s| s.eq_ignore_ascii_case(&proc.kind))
                {
                    current = None;
                } else {
                    statement(words, start, proc);
                }
            }
        }
        logical.clear();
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

fn project(bytes: Vec<u8>) -> Result<(Vec<String>, Vec<Procedure>)> {
    let vba = VbaProject::new(&mut Cursor::new(bytes)).map_err(invalid)?;
    let mut names = vec![];
    let mut procedures = vec![];
    let mut left = MAX_PART;
    for name in vba.get_module_names() {
        let code = vba.get_module(name).map_err(invalid)?;
        left = left
            .checked_sub(code.len())
            .ok_or_else(|| invalid("large VBA source"))?;
        names.push(name.to_owned());
        module(name, &code, &mut procedures);
    }
    let known: BTreeSet<_> = procedures.iter().map(|p| p.name.to_lowercase()).collect();
    for p in &mut procedures {
        p.calls.retain(|n| known.contains(&n.to_lowercase()));
    }
    Ok((names, procedures))
}

fn controls(zip: &mut Package<'_>, sheet: &str, part: &str) -> Result<Vec<Value>> {
    let mut buttons = vec![];
    for kind in ["vmlDrawing", "drawing"] {
        for path in links(zip, part, kind)?
            .into_values()
            .collect::<BTreeSet<_>>()
        {
            let data = read_part(zip, &path)?;
            let dom = roxmltree::Document::parse(std::str::from_utf8(&data).map_err(invalid)?)
                .map_err(invalid)?;
            for node in dom.descendants().filter(|n| n.is_element()) {
                let command = if node.tag_name().name() == "FmlaMacro" {
                    node.text()
                } else {
                    node.attribute("macro")
                };
                let Some(command) = command.map(str::trim).filter(|s| !s.is_empty()) else {
                    continue;
                };
                let shape = node
                    .ancestors()
                    .find(|el| matches!(el.tag_name().name(), "shape" | "sp" | "pic"))
                    .unwrap_or(node);
                let label = shape
                    .descendants()
                    .filter(|n| {
                        n.is_text()
                            && n.ancestors()
                                .any(|e| matches!(e.tag_name().name(), "textbox" | "txBody"))
                    })
                    .filter_map(|n| n.text())
                    .collect::<String>();
                buttons.push(json!({"sheet":sheet,"label":label.trim(),"target":command.trim_start_matches("[0]!")}));
            }
        }
    }
    Ok(buttons)
}

pub(super) fn inspect(
    out: &mut Builder,
    bytes: &[u8],
    visible: &HashMap<String, Hidden>,
    names: &[String],
) {
    let Ok(mut zip) = ZipArchive::new(Cursor::new(bytes)) else {
        return;
    };
    let mut modules = vec![];
    let mut procedures = vec![];
    let mut buttons = vec![];
    let mut status = "absent";
    let mut partial = false;
    if let Some(path) = links(&mut zip, "xl/workbook.xml", "vbaProject")
        .ok()
        .and_then(|parts| parts.into_values().next())
        .or_else(|| {
            zip.index_for_name("xl/vbaProject.bin")
                .map(|_| "xl/vbaProject.bin".to_string())
        })
    {
        let result = read_part(&mut zip, &path).and_then(|data| {
            std::panic::catch_unwind(|| project(data))
                .unwrap_or_else(|_| Err(invalid("VBA project")))
        });
        match result {
            Ok((m, p)) => {
                modules = m;
                procedures = p;
                status = "parsed";
            }
            Err(_) => {
                status = "unreadable";
                partial = true;
                out.warn("VBA source unavailable. Worksheet data retained.".into());
            }
        }
    }
    for name in names {
        if let Some(sheet) = visible.get(name) {
            match controls(&mut zip, name, &sheet.part) {
                Ok(v) => buttons.extend(v),
                Err(_) => {
                    partial = true;
                    out.warn(format!("Incomplete drawing controls on {name}"));
                }
            }
        }
    }
    let ranges = match named_ranges(&mut zip, visible) {
        Ok(v) => v,
        Err(_) => {
            partial = true;
            out.warn("Workbook names could not be resolved.".into());
            vec![]
        }
    };
    let code_names: std::collections::BTreeMap<_, _> = visible
        .iter()
        .filter_map(|(name, v)| Some((v.code_name.as_ref()?, name)))
        .collect();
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

fn named_ranges(zip: &mut Package<'_>, visible: &HashMap<String, Hidden>) -> Result<Vec<Value>> {
    let data = read_part(zip, "xl/workbook.xml")?;
    let dom = roxmltree::Document::parse(std::str::from_utf8(&data).map_err(invalid)?)
        .map_err(invalid)?;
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
            if name.starts_with("_xlnm.") || matches!(node.attribute("hidden"), Some("1" | "true"))
            {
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
mod tests {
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
        let mut p = vec![];
        module("Plan", source, &mut p);
        let row = &p[0];
        assert!(row.calls.contains("ValidateRow"));
        assert_eq!(row.references.len(), 3);
        assert_eq!(row.references[0]["sheet"], "Assembly A");
        assert_eq!(row.references[0]["access"], "write");
        assert_eq!(row.references[1]["sheet"], "Supply");
        assert_eq!(row.references[1]["address"], "D13");
        assert_eq!(row.references[1]["access"], "read");
        assert_eq!(row.references[2]["access"], "reference");
        assert!(row.references[2]["sheet"].is_null());
        assert_eq!(row.unresolved, 2);
    }
}
