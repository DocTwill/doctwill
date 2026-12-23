//! Model definitions shared by templates, TMSL and TMDL. Formulas and
//! queries have code blocks of their own. Never publish raw source objects.
use super::*;
use crate::{
    folders::{self, Last},
    workbook::commands,
};
use regex::Regex;
use serde_json::json;
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    sync::LazyLock,
};

const OMITTED: &str = "A Power BI expression was withheld because it may contain credentials.";
const LITERAL: &str = "A Power BI query literal was withheld because it may contain credentials.";
const MISSING: &str = "Power BI model definitions were incomplete or unsupported";
const UNSAVED: &str = "Power BI measures have no saved formula";

// Spaces inside a stored identifier or number format are significant.
fn exact(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}

fn expression(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Array(lines) => Some(
            lines
                .iter()
                .map(Value::as_str)
                .collect::<Option<Vec<_>>>()?
                .join("\n"),
        ),
        _ => None,
    }
}

// Connection properties and query text can both contain credentials.
pub(crate) fn sensitive(s: &str) -> bool {
    static SECRET: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?i)pass(word|wd|phrase)|\bpwd\b|secret|credentials?\b|credential\w*[\s\x22'\]]*[:=]|authorization|bearer\s|token\b|signature\b|",
            r"(api|account|access|private|subscription|client)[\s_-]*key|sharedaccess|connectionstring|",
            r"\b(key|sig|sas|auth|uid|user[\s_-]*id)\b\s*[\x22'\]]*\s*[:=]|",
            r"://[^\s/]*@|data:[^,]*;base64"
        )).unwrap()
    });
    // "Signature" is also an M navigation field. A URL containing
    // arguments is safe to retain only for known presentation properties.
    static URL: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)https?://[^\s\x22'<>]*[?#][^\s\x22'<>]*").unwrap());
    let clean = s.replace("Signature=\"table\"", "");
    SECRET.is_match(&clean)
        || URL.find_iter(s).any(|url| {
            let Some((_, query)) = url.as_str().split_once('?') else {
                return true;
            };
            query.split('&').any(|part| {
                !part.split_once('=').is_some_and(|(key, _)| {
                    matches!(
                        key,
                        "filter"
                            | "color"
                            | "width"
                            | "height"
                            | "w"
                            | "h"
                            | "q"
                            | "family"
                            | "display"
                    )
                })
            })
        })
}

pub(crate) fn parameter(body: &str) -> bool {
    static MARK: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\bIsParameterQuery\s*=\s*true\b").unwrap());
    MARK.is_match(body)
}

pub(crate) fn private_parameter(caption: &str, body: &str) -> bool {
    let mut words = String::new();
    let mut lower = false;
    for c in caption.chars() {
        if !c.is_ascii_alphabetic() || (lower && c.is_ascii_uppercase()) {
            words.push(' ');
        }
        if c.is_ascii_alphabetic() {
            words.push(c.to_ascii_lowercase());
        }
        lower = c.is_ascii_lowercase();
    }
    let compact = words.split_whitespace().collect::<String>();
    if [
        "key",
        "token",
        "secret",
        "password",
        "pwd",
        "credential",
        "auth",
        "connectionstring",
    ]
    .iter()
    .any(|word| compact.contains(word))
        || words
            .split_whitespace()
            .any(|word| matches!(word, "pat" | "sas"))
    {
        return true;
    }
    body.trim_start()
        .strip_prefix('"')
        .and_then(|s| s.split_once('"'))
        .is_some_and(|(literal, _)| {
            let location = ["database", "server", "path", "file"]
                .iter()
                .any(|s| compact.ends_with(s))
                && literal.contains(['-', '.', '/', '\\']);
            !location
                && literal.len() >= 20
                && !literal.contains(char::is_whitespace)
                && literal.bytes().any(|c| c.is_ascii_digit())
                && literal.bytes().any(|c| c.is_ascii_alphabetic())
        })
}

// A second, unmarked literal can be another credential. Only retain
// unambiguous locations and named model fields alongside a masked value.
fn plain_literal(prefix: &str, key: Option<&str>, literal: &str) -> bool {
    static URL: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"^"https?://[\w.-]+(:[0-9]+)?(/[\w./%~-]*)?"$"#).unwrap());
    let prefix = prefix.trim_end();
    let label =
        |s: &str| !s.is_empty() && s.chars().all(|c| c.is_alphanumeric() || " ._-".contains(c));
    if let Some(key) = key {
        return matches!(key, "Table" | "Column")
            && literal
                .split_once('"')
                .and_then(|(_, s)| s.strip_suffix('"'))
                .is_some_and(label);
    }
    let Some(value) = literal.strip_prefix('"').and_then(|s| s.strip_suffix('"')) else {
        return false;
    };
    if prefix.ends_with("File.Contents(") {
        return !value.contains(['"', '?', '#', '\r', '\n'])
            && (value.starts_with('/') || value.as_bytes().get(1..3) == Some(b":\\"));
    }
    if prefix.ends_with("Sql.Database(") || prefix.ends_with("Sql.Databases(") {
        return label(value);
    }
    URL.is_match(literal) && prefix.ends_with('(')
}

// Only redact complete, isolated M literals. Doubled quotes are part of a
// literal. Fall back to withholding the expression on ambiguous syntax.
pub(crate) fn redact(body: &str) -> Option<String> {
    static LITERAL: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?:(?P<key>\w+)\s*=\s*)?"(?:[^"]|"")*""#).unwrap());
    if body.contains("/*") {
        return None;
    }
    let mut result = String::new();
    let mut unchecked = 0;
    let mut previous = 0;
    for cap in LITERAL.captures_iter(body) {
        let matched = cap.get(0)?;
        let prefix = &body[previous..matched.start()];
        if prefix.contains(['"', '&']) || prefix.contains("//") {
            return None;
        }
        result.push_str(prefix);
        if sensitive(matched.as_str()) {
            if !body[matched.end()..]
                .trim_start()
                .starts_with([',', ']', ')', '}'])
                && !body[matched.end()..].trim().is_empty()
            {
                return None;
            }
            if sensitive(&result[unchecked..]) {
                return None;
            }
            if let Some(key) = cap.name("key") {
                result.push_str(key.as_str());
                result.push('=');
            }
            unchecked = result.len();
            result.push_str("\"[withheld]\"");
        } else if plain_literal(
            prefix,
            cap.name("key").map(|m| m.as_str()),
            matched.as_str(),
        ) {
            result.push_str(matched.as_str());
        } else {
            return None;
        }
        previous = matched.end();
    }
    result.push_str(&body[previous..]);
    (!body[previous..].contains(['"', '&'])
        && !body[previous..].contains("//")
        && !sensitive(&result[unchecked..]))
    .then_some(result)
}

// Only printed M programs and parameter declarations can bring a shared
// expression into the document. Remove names when queued to bound cycles.
#[derive(Default)]
struct Shared<'a> {
    available: HashMap<&'a str, &'a Value>,
    pending: Vec<&'a Value>,
    /// What all of them say about their names.
    names: folders::Queries,
}

impl<'a> Shared<'a> {
    fn new(m: &'a Value) -> Self {
        let mut shared = Self::default();
        let expressions = list(&m["expressions"]);
        let own = expressions
            .iter()
            .map(|expr| (exact(&expr["name"]), expression(&expr["expression"])));
        let tables = list(&m["tables"]).iter().flat_map(|t| {
            let sources = list(&t["partitions"]).iter().map(|p| &p["source"]);
            let queries = sources.filter(|s| s["type"] == "m");
            queries.map(|s| (exact(&t["name"]), expression(&s["expression"])))
        });
        let all: Vec<_> = own
            .chain(tables)
            .filter_map(|(name, body)| Some((name, body?)))
            .collect();
        let all: Vec<_> = all.iter().map(|(name, body)| (*name, &**body)).collect();
        shared.names = folders::queries(&all);
        for expr in expressions {
            let name = exact(&expr["name"]);
            if hidden(expr) || name.is_empty() || !string(&expr["kind"]).eq_ignore_ascii_case("m") {
                continue;
            }
            if expression(&expr["expression"]).is_some_and(|body| parameter(&body)) {
                shared.pending.push(expr);
            } else {
                shared.available.insert(name, expr);
            }
        }
        shared
    }

    fn follow(&mut self, body: &str) {
        if self.available.is_empty() {
            return;
        }
        // Tokenize identifiers (including #"a ""quoted"" name") separately
        // from strings and comments. A local step/record key is not a source.
        static TOKEN: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r#"//[^\r\n]*|(?s:/\*.*?(?:\*/|\z))|#?"(?:[^"]|"")*(?:"|\z)|[\w.]+|[^\s]"#)
                .unwrap()
        });
        let mut referenced = BTreeSet::new();
        let mut bound = BTreeSet::new();
        let mut tokens = TOKEN
            .find_iter(body)
            .map(|m| m.as_str())
            .filter(|t| !t.starts_with("//") && !t.starts_with("/*"))
            .peekable();
        let mut previous = "";
        while let Some(token) = tokens.next() {
            let unquoted;
            let id = if let Some(name) = token.strip_prefix("#\"").and_then(|s| s.strip_suffix('"'))
            {
                unquoted = name.replace("\"\"", "\"");
                unquoted.as_str()
            } else {
                token
            };
            if let Some((&name, _)) = self.available.get_key_value(id) {
                if tokens.peek() == Some(&"=") {
                    bound.insert(name);
                } else if previous != "[" && !id.starts_with('"') {
                    referenced.insert(name);
                }
            }
            previous = token;
        }
        for name in referenced.difference(&bound) {
            if let Some(expr) = self.available.remove(name) {
                self.pending.push(expr);
            }
        }
    }
}

/// What an expression is written in.
enum Code<'a, 'm> {
    /// The name of a measure, a column or a table.
    Dax(&'a str),
    /// A query in M, with all others and its name.
    M(&'a mut Shared<'m>, &'a str),
    /// A command in SQL, with the connection that takes it.
    Sql(&'a str),
}

fn program(
    out: &mut Builder,
    caption: &str,
    code: Code<'_, '_>,
    value: &Value,
    missing: &mut Places,
) -> Result<Option<usize>> {
    let (lang, name) = match code {
        Code::Dax(name) => ("dax", name),
        Code::M(_, name) => ("m", name),
        Code::Sql(_) => ("sql", ""),
    };
    let shown = folders::text(caption);
    let Some(body) = expression(value) else {
        // A name can itself be a secret, and then is not told.
        missing.add(match sensitive(caption) {
            true => "an expression".into(),
            false => brief(&shown),
        });
        return Ok(None);
    };
    let body = body.as_str();
    if body.trim().is_empty() {
        return Ok(None);
    }
    if lang == "m" && parameter(body) && private_parameter(caption, body)
        || commands::is_one(name, body, lang)
    {
        incomplete(
            out,
            "A Power BI parameter value was withheld because it may contain credentials.",
        );
        return Ok(None);
    }
    let cleaned;
    let body = if sensitive(caption) {
        incomplete(out, OMITTED);
        return Ok(None);
    } else if sensitive(body) {
        let Some(safe) = (lang == "m").then(|| redact(body)).flatten() else {
            incomplete(out, OMITTED);
            return Ok(None);
        };
        incomplete(out, LITERAL);
        cleaned = safe;
        cleaned.as_str()
    } else {
        body
    };
    // Literal records can include hidden columns and unfiltered values.
    // Keep the source operation, without copying the inline dataset.
    let lower = body.to_ascii_lowercase();
    let body = if lang == "m"
        && let Some(operation) = [
            "Table.FromRecords",
            "Table.FromRows",
            "Binary.FromText",
            "#table",
        ]
        .into_iter()
        .find(|op| lower.contains(&op.to_ascii_lowercase()))
    {
        // Only a PBIX model has a row reader. It reports missing columns,
        // unsupported partitions and row limits at the point of extraction.
        if out.doc.metadata.format != Format::Pbix {
            incomplete(
                out,
                "The query contains entered data. Only its source operation was retained because the model has no stored rows.",
            );
        }
        operation
    } else {
        body
    };
    // Neither the value of a password nor the folders of a local path.
    let clean = match code {
        Code::M(..) => Some(commands::query(body)),
        Code::Sql(_) => commands::command(body),
        Code::Dax(_) => Some(commands::formula(body)),
    };
    let Some(clean) = clean else {
        incomplete(out, OMITTED);
        return Ok(None);
    };
    if clean != body {
        incomplete(out, LITERAL);
    }
    let body = match code {
        Code::M(shared, name) => {
            shared.follow(&clean);
            folders::query(name, &clean, &shared.names)
        }
        Code::Sql(connection) => folders::statement(&clean, connection),
        Code::Dax(_) => folders::dax(&clean),
    };
    let ticks = body.split(|c| c != '~').map(str::len).max().unwrap_or(0);
    let fence = "~".repeat((ticks + 1).max(3));
    let index = out.doc.blocks.len();
    let code = marks::own(&format!("{fence}{lang}\n{body}\n{fence}"));
    out.prose(
        &format!("{shown}\n\n{code}"),
        Kind::Code,
        Source::Document,
        None,
    )?;
    Ok(Some(index))
}

fn description(out: &mut Builder, item: &Value) -> String {
    let Some(value) = expression(&item["description"]) else {
        return String::new();
    };
    if sensitive(&value) || commands::tells(&value) {
        incomplete(
            out,
            "A Power BI description was withheld because it may contain credentials.",
        );
        return String::new();
    }
    let text = value.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        text
    } else {
        format!(" — {}", folders::text(&text))
    }
}

fn text(out: &mut Builder, line: &str) -> Result<()> {
    out.prose(line, Kind::Text, Source::Document, None)
}

fn location(out: &mut Builder, key: &str, raw: &str) -> Result<()> {
    let value = raw.trim();
    if !value.is_empty()
        && !value.contains([';', '\n', '\r', '=', '@', '?', '#'])
        && !sensitive(value)
    {
        let last = match key {
            "file" | "file name" | "database" | "data source" => Last::File,
            _ => Last::Unknown,
        };
        text(out, &format!("{key} · {}", folders::path(value, last)))?;
    }
    Ok(())
}

fn source(out: &mut Builder, v: &Value) -> Result<()> {
    let address = &v["connectionDetails"]["address"];
    for key in ["server", "database", "path", "file", "url"] {
        location(out, key, string(&address[key]))?;
    }
    let s = v
        .get("connectionString")
        .or_else(|| v.get("ConnectionString"))
        .and_then(Value::as_str)
        .unwrap_or("");
    // Only simple, unquoted property values are safe. Stop at an
    // opening quote or brace, even in an ignored property.
    for pair in s.split(';') {
        if pair.contains(['"', '\'', '{', '}']) {
            break;
        }
        let Some((key, value)) = pair.split_once('=') else {
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        if matches!(
            key.as_str(),
            "server"
                | "data source"
                | "database"
                | "initial catalog"
                | "file"
                | "file name"
                | "path"
                | "location"
        ) {
            location(out, &key, value)?;
        }
    }
    Ok(())
}

pub(super) fn connections(out: &mut Builder, v: &Value) -> Result<()> {
    for c in list(&v["Connections"])
        .iter()
        .chain(list(&v["connections"]))
    {
        source(out, c)?;
    }
    source(out, v)
}

pub(super) fn read(out: &mut Builder, root: &Value) -> Result<()> {
    record_label(out, root);
    let m = root
        .get("model")
        .or_else(|| root.pointer("/createOrReplace/database/model"))
        .or_else(|| root.pointer("/create/database/model"))
        .filter(|v| v.is_object())
        .ok_or_else(|| invalid("missing Power BI semantic model"))?;
    left_out(out, "roles", list(&m["roles"]).len());
    out.block("# Semantic model", Kind::Heading, Source::Document, Some(1))?;
    let mut dictionary = Vec::new();
    let mut endpoints = HashSet::new();
    let mut measures = 0;
    let mut queries = Vec::new();
    let mut shared = Shared::new(m);
    // Only what is visible reaches these two.
    let (mut missing, mut unsaved) = (Places::default(), Places::default());
    let mut withheld_sources = HashSet::new();
    let mut visible_sources = HashSet::new();
    for t in list(&m["tables"]) {
        for partition in list(&t["partitions"]) {
            let id = string(&partition["source"]["dataSource"]);
            if !id.is_empty() {
                if hidden(t) || hidden(partition) {
                    withheld_sources.insert(id);
                } else {
                    visible_sources.insert(id);
                }
            }
        }
        if hidden(t) {
            left_out(out, "tables", 1);
            continue;
        }
        let table = exact(&t["name"]);
        if table.is_empty() {
            missing.add("a table without a name".into());
            continue;
        }
        let note = description(out, t);
        out.prose(
            &(marks::own("## ") + table + &note),
            Kind::Heading,
            Source::Document,
            Some(2),
        )?;
        let mut columns = Vec::new();
        let mut programs = Vec::new();
        for c in list(&t["columns"]) {
            if hidden(c) || c["type"] == "rowNumber" {
                left_out(out, "columns", 1);
                continue;
            }
            let name = exact(&c["name"]);
            if name.is_empty() {
                missing.add(format!("a column of {}", brief(table)));
                continue;
            }
            let ty = string(&c["dataType"]);
            let mut line = format!("Column · {name}");
            if !ty.is_empty() {
                line.push_str(&format!(" ({ty})"));
            }
            let fmt = exact(&c["formatString"]);
            if !fmt.is_empty() {
                line.push_str(&format!(" · format {fmt}"));
            }
            line.push_str(&description(out, c));
            text(out, &line)?;
            let mut entry = json!({"name":name,"data_type":ty, "format":fmt});
            endpoints.insert((table, name));
            if let Some(expr) = c.get("expression")
                && let Some(block) = program(
                    out,
                    &format!("Calculated column {table}[{name}]"),
                    Code::Dax(name),
                    expr,
                    &mut missing,
                )?
            {
                entry["block"] = block.into();
            }
            columns.push(entry);
        }
        for measure in list(&t["measures"]) {
            if hidden(measure) {
                left_out(out, "measures", 1);
                continue;
            }
            let name = exact(&measure["name"]);
            if name.is_empty() {
                missing.add(format!("a measure of {}", brief(table)));
                continue;
            }
            let note = description(out, measure);
            if measure["expression"].is_null() && !sensitive(name) {
                unsaved.add(brief(&format!("{table}[{name}]")));
                text(
                    out,
                    &format!("Measure {table}[{name}] (no saved formula){note}"),
                )?;
                measures += 1;
                programs.push(json!({"name": name}));
                continue;
            }
            let fmt = exact(&measure["formatString"]);
            let mut title = format!("Measure {table}[{name}]");
            if !fmt.is_empty() {
                title.push_str(&format!(" · format {fmt}"));
            }
            title.push_str(&note);
            let formula = &measure["expression"];
            if let Some(block) = program(out, &title, Code::Dax(name), formula, &mut missing)? {
                measures += 1;
                programs.push(json!({"name":name,"block":block,"format":fmt,"data_type":string(&measure["dataType"])}));
            }
        }
        for partition in list(&t["partitions"]) {
            if hidden(partition) {
                continue;
            }
            let s = &partition["source"];
            let mut sources = list(&m["dataSources"]).iter();
            let source = sources.find(|source| source["name"] == s["dataSource"]);
            let connection = source.map_or("", |source| string(&source["connectionString"]));
            let (lang, code, body) = match string(&s["type"]) {
                "m" => ("m", Code::M(&mut shared, table), &s["expression"]),
                "calculated" => ("dax", Code::Dax(table), &s["expression"]),
                "query" | "" if s.get("query").is_some() => {
                    ("sql", Code::Sql(connection), &s["query"])
                }
                _ => {
                    missing.add(format!("the source of {}", brief(table)));
                    continue;
                }
            };
            let caption = if lang == "dax" {
                format!("Calculated table {table}")
            } else {
                format!("Query for {table}")
            };
            if let Some(block) = program(out, &caption, code, body, &mut missing)? {
                queries.push(json!({"table":table,"language":lang,"block":block}));
            }
        }
        dictionary.push(json!({"name":table,"columns":columns,"measures":programs}));
    }
    let mut relations = Vec::new();
    for r in list(&m["relationships"]) {
        if hidden(r) {
            continue;
        }
        let from = (exact(&r["fromTable"]), exact(&r["fromColumn"]));
        let to = (exact(&r["toTable"]), exact(&r["toColumn"]));
        if !endpoints.contains(&from) || !endpoints.contains(&to) {
            left_out(out, "relationships", 1);
            continue;
        }
        if relations.is_empty() {
            out.block("## Relationships", Kind::Heading, Source::Document, Some(2))?;
        }
        let active = r["isActive"] != false;
        let a = format!("{}.{}", from.0, from.1);
        let b = format!("{}.{}", to.0, to.1);
        let mut line = format!("{a} → {b}");
        if !active {
            line.push_str(" (inactive)");
        }
        if r["crossFilteringBehavior"] == "bothDirections" {
            line.push_str(" (both directions)");
        }
        text(out, &line)?;
        relations.push(json!({"from":a, "to":b, "active":active,
            "from_cardinality":string(&r["fromCardinality"]), "to_cardinality":string(&r["toCardinality"]),
            "cross_filtering":string(&r["crossFilteringBehavior"])}));
    }
    if !shared.pending.is_empty() || !list(&m["dataSources"]).is_empty() {
        out.block(
            "## Queries and sources",
            Kind::Heading,
            Source::Document,
            Some(2),
        )?;
    }
    while let Some(expr) = shared.pending.pop() {
        let name = exact(&expr["name"]);
        if let Some(block) = program(
            out,
            &format!("Query {name}"),
            Code::M(&mut shared, name),
            &expr["expression"],
            &mut missing,
        )? {
            queries.push(json!({"name":name,"language":"m","block":block}));
        }
    }
    for ds in list(&m["dataSources"]) {
        let id = exact(&ds["name"]);
        if !hidden(ds) && (!withheld_sources.contains(id) || visible_sources.contains(id)) {
            source(out, ds)?;
        }
    }
    missing.report(out, MISSING);
    unsaved.report(out, UNSAVED);
    out.field(
        "powerbi_model",
        json!({
            "tables": dictionary, "relationships": relations, "measure_count": measures,
            "query_count": queries.len(), "queries": queries,
        }),
    );
    Ok(())
}
