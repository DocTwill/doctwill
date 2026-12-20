//! Older templates store an SQL projection over a separate Power Query
//! definition. MS-QDEFF §§2.2–2.3 give the inner ZIP length and M part.
//! Only attach an exact, unique shared query of a visible table.
use super::*;
use std::collections::HashMap;

fn shared(section: &str) -> Option<HashMap<String, &str>> {
    let mut queries = HashMap::new();
    let mut chars = section.char_indices().peekable();
    let mut start = 0;
    let mut quoted = false;
    let mut header = false;
    while let Some((i, c)) = chars.next() {
        if c == '"' {
            if quoted && chars.next_if(|(_, ch)| *ch == '"').is_some() {
                continue;
            }
            quoted = !quoted;
        } else if !quoted && c == '/' {
            if chars.next_if(|(_, ch)| *ch == '/').is_some() {
                chars.find(|(_, ch)| matches!(ch, '\n' | '\r'));
            } else if chars.next_if(|(_, ch)| *ch == '*').is_some() {
                // Block comments can nest. Leave ambiguous sections out.
                return None;
            }
        } else if !quoted && c == ';' {
            let item = section[start..i].trim();
            start = i + 1;
            if !header {
                item.strip_prefix("section ")?;
                header = true;
                continue;
            }
            let Some(rest) = item.strip_prefix("shared ") else {
                continue;
            };
            let (name, body) = rest.split_once('=')?;
            let id = name.trim();
            let key = if let Some(q) = id.strip_prefix("#\"").and_then(|s| s.strip_suffix('"')) {
                q.replace("\"\"", "\"")
            } else if id
                .chars()
                .all(|c| c.is_alphanumeric() || c == '_' || c == '.')
            {
                id.to_owned()
            } else {
                continue;
            };
            if queries.insert(key, body.trim()).is_some() {
                return None;
            }
        }
    }
    (header && !quoted && section[start..].trim().is_empty()).then_some(queries)
}

pub(super) fn attach(
    out: &mut Builder,
    package: &mut Package<'_>,
    schema: &mut Value,
) -> Result<()> {
    let Some(tables) = schema
        .pointer_mut("/model/tables")
        .and_then(Value::as_array_mut)
    else {
        return Ok(());
    };
    let data = package.bytes("DataMashup")?;
    let bad = || invalid("invalid Power Query package");
    let len = u32::from_le_bytes(
        data.get(4..8)
            .ok_or_else(bad)?
            .try_into()
            .map_err(invalid)?,
    ) as usize;
    let Some(payload) = data.get(8..8usize.saturating_add(len)) else {
        return Err(bad());
    };
    let mut inner = Package::open(payload, package.remaining)?;
    let section = inner.text("Formulas/Section1.m")?;
    let Some(mut shared) = shared(&section) else {
        incomplete(
            out,
            "The Power Query section could not be separated safely.",
        );
        return Ok(());
    };
    for table in tables {
        if hidden(table) {
            continue;
        }
        let id = string(&table["name"]).to_owned();
        if id.is_empty() {
            continue;
        }
        let Some(parts) = table.get_mut("partitions").and_then(Value::as_array_mut) else {
            continue;
        };
        let matches = parts.iter().any(|p| {
            let source = &p["source"];
            !hidden(p)
                && source["dataSource"].is_string()
                && string(&source["query"])
                    .strip_prefix("SELECT * FROM [")
                    .and_then(|q| q.strip_suffix(']'))
                    == Some(id.as_str())
        });
        if matches && let Some(body) = shared.remove(&id) {
            parts.push(serde_json::json!({
                "source":{"type":"m","expression":body}
            }));
        }
    }
    if !shared.is_empty() {
        incomplete(
            out,
            "Power Query definitions without a visible table binding were omitted.",
        );
    }
    Ok(())
}
