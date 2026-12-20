//! Normalize the tabular catalogue into the same visible definitions as
//! DataModelSchema. Numeric IDs are only used to resolve local references.
use super::*;
use serde_json::json;
use std::collections::{HashMap, HashSet};

fn bad() -> Error {
    invalid("inconsistent Power BI catalogue references")
}

fn data_type(kind: i64) -> &'static str {
    match kind {
        2 => "string",
        6 => "int64",
        8 => "double",
        9 => "dateTime",
        10 => "decimal",
        11 => "boolean",
        17 => "binary",
        20 => "variant",
        _ => "unknown",
    }
}
fn cardinality(value: Option<i64>) -> &'static str {
    match value {
        Some(1) => "one",
        Some(2) => "many",
        _ => "",
    }
}

fn name(s: &str) -> Result<&str> {
    if s.trim().is_empty() || s.len() > 1024 {
        return Err(bad());
    }
    Ok(s)
}

pub(super) fn read(
    package: &mut Package<'_>,
    selected: Option<&str>,
) -> Result<(Value, storage::Plan)> {
    let (sql, directory) = backup::catalogue(package)?;
    let mut plan = storage::Plan::new(directory);
    let mut db = sqlite::Catalog::new(&sql)?;
    let mut tables = BTreeMap::new();
    let mut ids = HashMap::new();
    let mut table_names = HashSet::new();
    db.visit("Table", |row| {
        let id = row.number("ID")?;
        let system = row.optional("SystemFlags")?.unwrap_or_default() & 1 != 0;
        let hidden = row.number("IsHidden")? != 0
            || row.optional("IsPrivate")?.unwrap_or_default() != 0
            || row.optional("ShowAsVariationsOnly")?.unwrap_or_default() != 0;
        let value = if system {
            // Keep a parent marker while resolving its children, but
            // never count a storage object as an author-hidden table.
            Value::Null
        } else if hidden {
            json!({"isHidden":true})
        } else {
            let title = name(row.text("Name")?)?;
            if !table_names.insert(title.to_lowercase()) {
                return Err(bad());
            }
            plan.table(id, title);
            json!({"name":title,"description":row.text("Description")?,"columns":[],"measures":[],"partitions":[]})
        };
        if tables.insert(id, value).is_some() {
            return Err(bad());
        }
        Ok(())
    })?;
    db.visit("Column", |row| {
        let parent = row.number("TableID")?;
        let t = tables.get_mut(&parent).ok_or_else(bad)?;
        if t.is_null() || hidden(t) {
            return Ok(());
        }
        let columns = t["columns"].as_array_mut().ok_or_else(bad)?;
        if row.number("IsHidden")? != 0 || row.optional("Type")? == Some(3) {
            columns.push(json!({"isHidden":true}));
            return Ok(());
        }
        let title = match row.text("ExplicitName")? {
            "" => name(row.text("InferredName")?)?,
            explicit => name(explicit)?,
        };
        let ty = match row.optional("ExplicitDataType")? {
            None | Some(1) => row.number("InferredDataType")?,
            Some(ty) => ty,
        };
        if ids
            .insert((parent, row.number("ID")?), title.to_owned())
            .is_some()
        {
            return Err(bad());
        }
        plan.column(parent, title, ty, &row)?;
        let mut col =
            json!({"name":title,"description":row.text("Description")?,"dataType":data_type(ty),"formatString":row.text("FormatString")?});
        let expr = row.text("Expression")?;
        if !expr.is_empty() {
            col["expression"] = expr.into();
        }
        columns.push(col);
        Ok(())
    })?;
    db.visit("Measure", |row| {
        let table = tables.get_mut(&row.number("TableID")?).ok_or_else(bad)?;
        if table.is_null() || hidden(table) {
            return Ok(());
        }
        let measures = table["measures"].as_array_mut().ok_or_else(bad)?;
        if row.number("IsHidden")? != 0 {
            measures.push(json!({"isHidden": true}));
        } else {
            let expr = row.text("Expression")?;
            measures.push(json!({
                "name": name(row.text("Name")?)?,
                "description": row.text("Description")?,
                "expression": (!expr.is_empty()).then_some(expr),
                "formatString": row.text("FormatString")?,
                "dataType": data_type(row.optional("DataType")?.unwrap_or(0)),
            }));
        }
        Ok(())
    })?;
    let mut sources = HashSet::new();
    db.visit("Partition", |row| {
        let table = tables.get_mut(&row.number("TableID")?).ok_or_else(bad)?;
        if table.is_null() || hidden(table) {
            return Ok(());
        }
        plan.partition(row.number("TableID")?, &row)?;
        let src = row.text("QueryDefinition")?;
        let kind = row.number("Type")?;
        let source = match kind {
            1 => {
                let id = row.optional("DataSourceID")?.unwrap_or(0);
                sources.insert(id);
                json!({"type":"query","dataSource":id.to_string(),"query":src})
            }
            2 => json!({"type":"calculated","expression":src}),
            4 => json!({"type":"m","expression":src}),
            _ => Value::Null,
        };
        table["partitions"]
            .as_array_mut()
            .ok_or_else(bad)?
            .push(json!({"source":source}));
        Ok(())
    })?;
    let mut data_sources = Vec::new();
    db.visit("DataSource", |row| {
        let id = row.number("ID")?;
        if sources.contains(&id) {
            // An opaque provider blob is not a connection string. Never
            // attempt to open the protected credential fields.
            let location = row.text("ConnectionString")?;
            if location.contains('=') && location.contains(';') {
                data_sources.push(json!({"name":id.to_string(),"connectionString":location}));
            }
        }
        Ok(())
    })?;
    let mut expressions = Vec::new();
    db.visit("Expression", |row| {
        if row.number("Kind")? == 0 {
            expressions.push(json!({
                "name": name(row.text("Name")?)?, "kind": "m",
                "expression": row.text("Expression")?,
            }));
        }
        Ok(())
    })?;
    let mut relationships = Vec::new();
    let mut total = 0usize;
    db.visit("Relationship", |row| {
        let from = (row.number("FromTableID")?, row.number("FromColumnID")?);
        let to = (row.number("ToTableID")?, row.number("ToColumnID")?);
        let (Some(a), Some(b)) = (ids.get(&from), ids.get(&to)) else {
            relationships.push(Value::Null);
            return Ok(());
        };
        let left = tables[&from.0]["name"].as_str().ok_or_else(bad)?;
        let right = tables[&to.0]["name"].as_str().ok_or_else(bad)?;
        total += left.len() + right.len() + a.len() + b.len();
        if total > 16 << 20 {
            return Err(Error::Limit("powerbi_relationship_bytes", 16 << 20));
        }
        let both = row.optional("CrossFilteringBehavior")? == Some(2);
        relationships.push(json!({
            "fromTable": left, "fromColumn": a, "toTable": right, "toColumn": b,
            "fromCardinality": cardinality(row.optional("FromCardinality")?),
            "toCardinality": cardinality(row.optional("ToCardinality")?),
            "isActive": row.number("IsActive")? != 0,
            "crossFilteringBehavior": if both {"bothDirections"} else {"oneDirection"},
        }));
        Ok(())
    })?;
    let mut roles = 0usize;
    db.visit("Role", |_| {
        roles += 1;
        Ok(())
    })?;
    // Move the arrays into the shared representation, without making
    // another copy of the catalogue or any of its expressions.
    let mut root = json!({"model":{}});
    let m = &mut root["model"];
    m["tables"] = Value::Array(tables.into_values().filter(|v| !v.is_null()).collect());
    m["relationships"] = Value::Array(relationships);
    m["dataSources"] = Value::Array(data_sources);
    m["expressions"] = Value::Array(expressions);
    m["roles"] = Value::Array(vec![Value::Null; roles]);
    plan.resolve(&mut db, selected)?;
    Ok((root, plan))
}
