//! Excel Power Query definitions (`customXml/item*.xml` `<DataMashup>`) and workbook data
//! connections (`xl/connections.xml`, `xl/queryTables/*.xml`).
//!
//! Queries are never refreshed or executed. Credentials, private parameters, inline entered
//! datasets, local user/server folder prefixes, and queries touching hidden sheets, hidden tables,
//! or hidden defined names are redacted or withheld.
use super::{
    labels::Labels,
    overview::concealed_expr,
    package::Package,
    packet::{CELL, Maker, Packet, node},
    parts::Parts,
    rows::clip,
    structured::Tables,
};
use crate::{
    powerbi::model::{parameter, private_parameter, redact, sensitive},
    sheet_media::attribute,
    visibility::away,
};
use base64::Engine;
use regex::Regex;
use serde_json::json;
use std::{
    collections::{HashMap, HashSet},
    io::Cursor,
    sync::LazyLock,
};
use zip::ZipArchive;

/// Maximum customXml parts scanned and maximum queries emitted for one workbook.
const MAX_CUSTOM_PARTS: usize = 64;
const MAX_QUERIES: usize = 128;
/// Cap on base64 payload decoded for one DataMashup part (16 MiB).
const MAX_MASHUP_B64: usize = 16 << 20;
/// Cap on one M expression or SQL command retained in passages.
const MAX_BODY: usize = 16_384;
const NAME_CLIP: usize = 120;
const DESC_CLIP: usize = 240;

const OMITTED: &str = "A Power Query expression was withheld because it may contain credentials.";
const PARAM_OMITTED: &str =
    "A Power Query parameter value was withheld because it may contain credentials.";
const LITERAL_REDACTED: &str =
    "A Power Query literal was withheld because it may contain credentials.";
const INLINE_OMITTED: &str =
    "A Power Query contained entered data. Only its source operation was retained.";
const UNSAFE_SECTION: &str = "The Power Query section could not be separated safely.";
const CONN_OMITTED: &str =
    "A workbook data connection was withheld because it may contain credentials.";

/// Summary of an emitted Power Query or data connection for the workbook overview.
#[derive(Clone, Debug)]
pub(super) struct Summary {
    pub name: String,
    pub target: Option<String>,
    pub part: String,
}

#[derive(Clone, Debug)]
struct SharedQuery {
    name: String,
    description: Option<String>,
    body: String,
}

#[derive(Clone, Debug)]
struct Destination {
    sheet: String,
    table: Option<String>,
}

impl Destination {
    fn label(&self) -> String {
        match &self.table {
            Some(table) if !table.is_empty() && !table.eq_ignore_ascii_case(&self.sheet) => {
                format!("{} › {}", clip(&self.sheet, 60), clip(table, 60))
            }
            _ => clip(&self.sheet, 60),
        }
    }
}

#[derive(Clone, Debug)]
struct StandaloneConnection {
    id: String,
    name: String,
    description: Option<String>,
    command: Option<String>,
    url: Option<String>,
}

#[derive(Default)]
struct Connections {
    /// Lowercased Power Query name -> connection IDs targeting it.
    mashup_ids: HashMap<String, Vec<String>>,
    /// Lowercased Power Query name -> optional non-boilerplate description.
    mashup_desc: HashMap<String, String>,
    standalone: Vec<StandaloneConnection>,
}

#[derive(Default)]
struct Bindings {
    /// Connection ID -> visible sheet/table load destinations.
    visible: HashMap<String, Vec<Destination>>,
    /// Connection IDs bound to at least one hidden sheet.
    hidden_connections: HashSet<String>,
    /// Lowercased table names residing on hidden sheets.
    hidden_tables: HashSet<String>,
}

/// Emit passages for Power Query definitions and safe workbook data connections.
pub(super) fn passages(
    maker: &mut Maker<'_>,
    labels: &Labels<'_>,
    parts: &Parts,
    structured: &Tables,
    package: &mut Package<'_>,
    ids: &HashMap<&str, String>,
    lost: &mut Vec<String>,
) -> Vec<Summary> {
    let wb_links = package.links("xl/workbook.xml");
    let mashup_candidates = custom_xml_candidates(package, &wb_links);
    let has_connections = package.has("xl/connections.xml");
    if mashup_candidates.is_empty() && !has_connections {
        return Vec::new();
    }

    let mut mashups: Vec<(String, Vec<SharedQuery>)> = Vec::new();
    let mut warned = HashSet::new();
    for path in mashup_candidates.into_iter().take(MAX_CUSTOM_PARTS) {
        let Some(xml) = package.optional_xml(&path) else {
            continue;
        };
        if !xml.contains("DataMashup") {
            continue;
        }
        let Ok(tree) = crate::tree::parse(&xml) else {
            continue;
        };
        let Some(node) = tree
            .descendants()
            .find(|n| n.is_element() && n.tag_name().name() == "DataMashup")
        else {
            continue;
        };
        let b64: String = node.children().filter_map(|child| child.text()).collect();
        if b64.trim().is_empty() {
            continue;
        }
        let Some(section) = decode_mashup(&b64, package.remaining()) else {
            push_once(
                lost,
                &mut warned,
                format!("{path} Power Query package could not be read."),
            );
            continue;
        };
        match parse_section(&section) {
            Some(queries) if !queries.is_empty() => mashups.push((path, queries)),
            Some(_) => {}
            None => push_once(lost, &mut warned, UNSAFE_SECTION.to_owned()),
        }
    }

    let connections = if has_connections {
        read_connections(package)
    } else {
        Connections::default()
    };

    if mashups.is_empty() && connections.standalone.is_empty() {
        return Vec::new();
    }

    let bindings = read_bindings(labels, parts, package, &wb_links);
    let hidden_queries =
        propagate_hidden_queries(labels, parts, structured, &bindings, &connections, &mashups);
    let mut summaries = Vec::new();
    let mut emitted = 0usize;

    for (part, queries) in mashups {
        for query in queries {
            if emitted >= MAX_QUERIES {
                push_once(
                    lost,
                    &mut warned,
                    format!("Power Query passages were capped at {MAX_QUERIES} queries."),
                );
                break;
            }
            let key = query.name.to_lowercase();
            if hidden_queries.contains(&key) {
                continue;
            }
            let conn_ids = connections.mashup_ids.get(&key);
            let mut dests = Vec::new();
            if let Some(cids) = conn_ids {
                for cid in cids {
                    if let Some(found) = bindings.visible.get(cid) {
                        for d in found {
                            if !dests.iter().any(|old: &Destination| {
                                old.sheet == d.sheet && old.table == d.table
                            }) {
                                dests.push(d.clone());
                            }
                        }
                    }
                }
            }

            let Some(clean_body) = sanitize_m(&query.name, &query.body, lost, &mut warned) else {
                continue;
            };
            let clean_body = clip_body(&clean_body);

            let desc = query
                .description
                .as_deref()
                .or_else(|| connections.mashup_desc.get(&key).map(String::as_str))
                .and_then(|d| {
                    let d = d.split_whitespace().collect::<Vec<_>>().join(" ");
                    (!d.is_empty() && !sensitive(&d) && !is_boilerplate_desc(&d, &query.name))
                        .then(|| clip(&d, DESC_CLIP))
                });

            let target_str = (!dests.is_empty()).then(|| {
                dests
                    .iter()
                    .take(4)
                    .map(Destination::label)
                    .collect::<Vec<_>>()
                    .join(", ")
            });
            let head = match &target_str {
                Some(target) => format!(
                    "Power Query “{}” (loaded to {target})",
                    clip(&query.name, NAME_CLIP)
                ),
                None => format!("Power Query “{}”", clip(&query.name, NAME_CLIP)),
            };

            let mut lines = Vec::new();
            if let Some(desc) = desc {
                lines.push(desc);
            }
            if let Some(summary) = summarize_m(&clean_body) {
                lines.push(summary);
            }
            lines.extend(
                clean_body
                    .lines()
                    .map(|line| line.trim_end_matches('\r').to_owned()),
            );

            let single_sheet = (dests.len() == 1).then(|| dests[0].sheet.as_str());
            let context = match single_sheet {
                Some(sheet) => vec![sheet.to_owned(), "Power Query".to_owned()],
                None => vec!["Power Query".to_owned()],
            };
            let nodes = single_sheet
                .and_then(|sheet| ids.get(sheet).map(|id| (sheet, id)))
                .map(|(sheet, id)| {
                    vec![node(id, "sheet", sheet, "native", json!({"sheet": sheet}))]
                })
                .unwrap_or_default();

            let packed = maker.pack(&head, &lines);
            for (n, (text, _)) in packed.into_iter().enumerate() {
                let mut evidence = json!({
                    "id": maker.id(),
                    "part": part,
                    "query": query.name,
                });
                if let Some(sheet) = single_sheet {
                    evidence["sheet"] = json!(sheet);
                }
                if n > 0 {
                    evidence["part_number"] = json!(n + 1);
                }
                let units = maker.units_of(&text);
                let used = maker.count(&text) + 1;
                let proof = maker.count(&evidence.to_string());
                maker.packets.push(Packet {
                    category: "program",
                    kind: "code",
                    context: context.clone(),
                    units,
                    text,
                    evidence: vec![evidence],
                    nodes: nodes.clone(),
                    lead: head.clone(),
                    cost: (used, 2 * used + CELL + proof),
                    ..Default::default()
                });
            }

            summaries.push(Summary {
                name: clip(&query.name, NAME_CLIP),
                target: target_str,
                part: part.clone(),
            });
            emitted += 1;
        }
    }

    // Standalone SQL / Web connections from xl/connections.xml (non-Mashup).
    for conn in connections.standalone {
        if emitted >= MAX_QUERIES {
            break;
        }
        let dests = bindings.visible.get(&conn.id).cloned().unwrap_or_default();
        if bindings.hidden_connections.contains(&conn.id) && dests.is_empty() {
            continue;
        }
        if sensitive(&conn.name) {
            push_once(lost, &mut warned, CONN_OMITTED.to_owned());
            continue;
        }
        let mut lines = Vec::new();
        if let Some(desc) = &conn.description {
            let clean = desc.split_whitespace().collect::<Vec<_>>().join(" ");
            if !clean.is_empty() && !sensitive(&clean) {
                lines.push(clip(&clean, DESC_CLIP));
            }
        }
        let mut had_sensitive = false;
        if let Some(cmd) = &conn.command {
            let trimmed = cmd.trim();
            if !trimmed.is_empty() {
                if sensitive(trimmed) {
                    had_sensitive = true;
                } else {
                    let body = clip_body(trimmed);
                    lines.push("Query command:".to_owned());
                    lines.extend(body.lines().map(|l| l.trim_end_matches('\r').to_owned()));
                }
            }
        }
        if let Some(url) = &conn.url {
            let trimmed = url.trim();
            if !trimmed.is_empty() {
                if sensitive(trimmed) {
                    had_sensitive = true;
                } else {
                    lines.push(format!("Web source: {}", clip(trimmed, 512)));
                }
            }
        }
        if had_sensitive {
            push_once(lost, &mut warned, CONN_OMITTED.to_owned());
        }
        if lines.is_empty() {
            continue;
        }

        let target_str = (!dests.is_empty()).then(|| {
            dests
                .iter()
                .take(4)
                .map(Destination::label)
                .collect::<Vec<_>>()
                .join(", ")
        });
        let head = match &target_str {
            Some(target) => format!(
                "Data connection “{}” (loaded to {target})",
                clip(&conn.name, NAME_CLIP)
            ),
            None => format!("Data connection “{}”", clip(&conn.name, NAME_CLIP)),
        };
        let single_sheet = (dests.len() == 1).then(|| dests[0].sheet.as_str());
        let context = match single_sheet {
            Some(sheet) => vec![sheet.to_owned(), "Data Connection".to_owned()],
            None => vec!["Data Connection".to_owned()],
        };
        let nodes = single_sheet
            .and_then(|sheet| ids.get(sheet).map(|id| (sheet, id)))
            .map(|(sheet, id)| vec![node(id, "sheet", sheet, "native", json!({"sheet": sheet}))])
            .unwrap_or_default();

        for (n, (text, _)) in maker.pack(&head, &lines).into_iter().enumerate() {
            let mut evidence = json!({
                "id": maker.id(),
                "part": "xl/connections.xml",
                "connection": conn.name,
            });
            if let Some(sheet) = single_sheet {
                evidence["sheet"] = json!(sheet);
            }
            if n > 0 {
                evidence["part_number"] = json!(n + 1);
            }
            let units = maker.units_of(&text);
            let used = maker.count(&text) + 1;
            let proof = maker.count(&evidence.to_string());
            maker.packets.push(Packet {
                category: "program",
                kind: "code",
                context: context.clone(),
                units,
                text,
                evidence: vec![evidence],
                nodes: nodes.clone(),
                lead: head.clone(),
                cost: (used, 2 * used + CELL + proof),
                ..Default::default()
            });
        }
        summaries.push(Summary {
            name: clip(&conn.name, NAME_CLIP),
            target: target_str,
            part: "xl/connections.xml".to_owned(),
        });
        emitted += 1;
    }

    summaries
}

fn push_once(lost: &mut Vec<String>, warned: &mut HashSet<String>, note: String) {
    if warned.insert(note.clone()) {
        lost.push(note);
    }
}

fn custom_xml_candidates(package: &Package<'_>, wb_links: &[super::package::Link]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for link in wb_links {
        if !link.external && link.kind == "customXml" {
            let key = link.target.to_ascii_lowercase();
            if seen.insert(key) {
                out.push(link.target.clone());
            }
        }
    }
    for path in package.custom_xml_parts() {
        let key = path.to_ascii_lowercase();
        if seen.insert(key) {
            out.push(path);
        }
    }
    out
}

/// Propagate hidden-sheet/hidden-table/hidden-name taint across chained M queries.
fn propagate_hidden_queries(
    labels: &Labels<'_>,
    parts: &Parts,
    structured: &Tables,
    bindings: &Bindings,
    connections: &Connections,
    mashups: &[(String, Vec<SharedQuery>)],
) -> HashSet<String> {
    let mut hidden: HashSet<String> = HashSet::new();
    let mut hidden_names: Vec<String> = Vec::new();
    for (_, queries) in mashups {
        for query in queries {
            let key = query.name.to_lowercase();
            let hidden_only = connections.mashup_ids.get(&key).is_some_and(|cids| {
                let any_hidden = cids
                    .iter()
                    .any(|cid| bindings.hidden_connections.contains(cid));
                let any_visible = cids.iter().any(|cid| bindings.visible.contains_key(cid));
                any_hidden && !any_visible
            });
            if (hidden_only
                || references_hidden(
                    labels,
                    parts,
                    structured,
                    &bindings.hidden_tables,
                    &query.body,
                ))
                && hidden.insert(key)
            {
                hidden_names.push(query.name.clone());
            }
        }
    }
    let mut cursor = 0;
    while cursor < hidden_names.len() {
        let target = hidden_names[cursor].clone();
        cursor += 1;
        for (_, queries) in mashups {
            for query in queries {
                let key = query.name.to_lowercase();
                if !hidden.contains(&key)
                    && references_query(&query.body, &target)
                    && hidden.insert(key)
                {
                    hidden_names.push(query.name.clone());
                }
            }
        }
    }
    hidden
}

/// Whether an M expression references another query by plain identifier or `#"Quoted Name"`.
fn references_query(body: &str, name: &str) -> bool {
    if name.is_empty() {
        return false;
    }
    let quoted = format!("#\"{}\"", name.replace('"', "\"\""));
    if body.contains(&quoted) {
        return true;
    }
    if !name
        .chars()
        .all(|c| c.is_alphanumeric() || c == '_' || c == '.')
    {
        return false;
    }
    let mut pos = 0;
    while let Some(rel) = body[pos..].find(name) {
        let start = pos + rel;
        let end = start + name.len();
        let left_ok = body[..start]
            .chars()
            .next_back()
            .is_none_or(|c| !is_m_ident_char(c));
        let right_ok = body[end..]
            .chars()
            .next()
            .is_none_or(|c| !is_m_ident_char(c));
        if left_ok && right_ok {
            return true;
        }
        pos = end;
    }
    false
}

fn is_m_ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Decode MS-QDEFF base64 payload and read `Formulas/Section1.m` from its inner OPC ZIP.
fn decode_mashup(b64: &str, budget: usize) -> Option<String> {
    let cap = MAX_MASHUP_B64.min(budget.saturating_mul(2).max(64 * 1024));
    if b64.len() > cap {
        return None;
    }
    let clean: Vec<u8> = b64.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if clean.is_empty() {
        return None;
    }
    let data = base64::engine::general_purpose::STANDARD
        .decode(&clean)
        .ok()?;
    let len = u32::from_le_bytes(data.get(4..8)?.try_into().ok()?) as usize;
    let payload = data.get(8..8usize.saturating_add(len))?;
    let mut inner = ZipArchive::new(Cursor::new(payload)).ok()?;
    let index = crate::sheet_media::find(&inner, "Formulas/Section1.m")?;
    let path = inner.name_for_index(index)?.ok()?.into_owned();
    crate::tree::text(&mut inner, &path).ok()
}

/// Strip leading whitespace and `//` line comments from an M fragment.
fn strip_leading_comments(mut s: &str) -> &str {
    loop {
        s = s.trim_start();
        if let Some(rest) = s.strip_prefix("//") {
            match rest.find(['\n', '\r']) {
                Some(end) => s = &rest[end + 1..],
                None => return "",
            }
        } else {
            return s;
        }
    }
}

/// Strip an optional leading M metadata bracket `[ ... ]` before `shared`, extracting a simple
/// `Description = "..."` literal when present.
fn strip_metadata_prefix(s: &str) -> Option<(Option<String>, &str)> {
    let s = strip_leading_comments(s);
    if !s.starts_with('[') {
        return Some((None, s));
    }
    let mut chars = s.char_indices().peekable();
    let mut depth = 0usize;
    let mut quoted = false;
    let mut close = None;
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
                return None;
            }
        } else if !quoted && c == '[' {
            depth += 1;
        } else if !quoted && c == ']' {
            depth = depth.checked_sub(1)?;
            if depth == 0 {
                close = Some(i);
                break;
            }
        }
    }
    let end = close?;
    let meta = &s[1..end];
    static DESC: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?i)\bDescription\s*=\s*"((?:[^"]|"")*)""#).unwrap());
    let desc = DESC
        .captures(meta)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().replace("\"\"", "\""));
    Some((desc, strip_leading_comments(&s[end + 1..])))
}

/// Parse `Formulas/Section1.m` into shared queries in source order.
/// Returns `None` on ambiguous syntax (nested block comments, duplicate names, malformed section).
fn parse_section(section: &str) -> Option<Vec<SharedQuery>> {
    let section = section.strip_prefix('\u{feff}').unwrap_or(section);
    let mut queries = Vec::new();
    let mut seen = HashSet::new();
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
                // Block comments can nest in M. Leave ambiguous sections out.
                return None;
            }
        } else if !quoted && c == ';' {
            let item = strip_leading_comments(&section[start..i]).trim_end();
            start = i + 1;
            if !header {
                item.strip_prefix("section ")?;
                header = true;
                continue;
            }
            let (description, rest) = strip_metadata_prefix(item)?;
            let Some(rest) = rest
                .strip_prefix("shared")
                .filter(|r| r.starts_with(char::is_whitespace))
            else {
                continue;
            };
            let (name, body) = rest.split_once('=')?;
            let id = name.trim();
            let key = if let Some(q) = id.strip_prefix("#\"").and_then(|s| s.strip_suffix('"')) {
                q.replace("\"\"", "\"")
            } else if !id.is_empty()
                && id
                    .chars()
                    .all(|ch| ch.is_alphanumeric() || ch == '_' || ch == '.')
            {
                id.to_owned()
            } else {
                continue;
            };
            if !seen.insert(key.clone()) {
                return None;
            }
            let body = body.trim();
            if !body.is_empty() {
                queries.push(SharedQuery {
                    name: key,
                    description,
                    body: body.to_owned(),
                });
            }
        }
    }
    let tail = strip_leading_comments(&section[start..]);
    (header && !quoted && tail.is_empty()).then_some(queries)
}

fn read_connections(package: &mut Package<'_>) -> Connections {
    let mut out = Connections::default();
    let Some(xml) = package.text("xl/connections.xml") else {
        return out;
    };
    let Ok(tree) = crate::tree::parse(&xml) else {
        return out;
    };
    for node in tree
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "connection")
    {
        let Some(id) = node.attribute("id") else {
            continue;
        };
        let name = node.attribute("name").unwrap_or_default().trim().to_owned();
        let description = node
            .attribute("description")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let db_pr = node
            .children()
            .find(|c| c.is_element() && c.tag_name().name() == "dbPr");
        let web_pr = node
            .children()
            .find(|c| c.is_element() && c.tag_name().name() == "webPr");

        let conn_str = db_pr.and_then(|n| n.attribute("connection")).unwrap_or("");
        let command = db_pr.and_then(|n| n.attribute("command")).map(str::trim);
        let url = web_pr.and_then(|n| n.attribute("url")).map(str::trim);

        if let Some(target) = mashup_location(conn_str, command) {
            let key = target.to_lowercase();
            out.mashup_ids
                .entry(key.clone())
                .or_default()
                .push(id.to_owned());
            if let Some(desc) = description {
                out.mashup_desc.entry(key).or_insert(desc);
            }
            continue;
        }

        let has_cmd = command.is_some_and(|s| !s.is_empty());
        let has_url = url.is_some_and(|s| !s.is_empty());
        if has_cmd || has_url {
            out.standalone.push(StandaloneConnection {
                id: id.to_owned(),
                name: if name.is_empty() {
                    format!("Connection {id}")
                } else {
                    name
                },
                description,
                command: command.filter(|s| !s.is_empty()).map(str::to_owned),
                url: url.filter(|s| !s.is_empty()).map(str::to_owned),
            });
        }
    }
    out
}

/// Extract the Power Query name referenced by an Excel Mashup OLE DB connection.
fn mashup_location(conn_str: &str, command: Option<&str>) -> Option<String> {
    let lower = conn_str.to_ascii_lowercase();
    if !lower.contains("microsoft.mashup.oledb") && !lower.contains("data source=$workbook$") {
        return None;
    }
    for part in conn_str.split(';') {
        if let Some((key, val)) = part.split_once('=')
            && key.trim().eq_ignore_ascii_case("Location")
        {
            let val = val.trim();
            let val = val
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .unwrap_or(val);
            if !val.is_empty() {
                return Some(val.to_owned());
            }
        }
    }
    if let Some(cmd) = command {
        let trimmed = cmd.trim();
        for prefix in ["SELECT * FROM [", "select * from ["] {
            if let Some(rest) = trimmed.strip_prefix(prefix)
                && let Some(inner) = rest.strip_suffix(']')
                && !inner.is_empty()
            {
                return Some(inner.to_owned());
            }
        }
    }
    None
}

/// Inspect visible sheets (and hidden sheets when present) to map connection IDs to sheets/tables
/// and collect hidden table names.
fn read_bindings(
    labels: &Labels<'_>,
    parts: &Parts,
    package: &mut Package<'_>,
    wb_links: &[super::package::Link],
) -> Bindings {
    let mut bindings = Bindings::default();

    for sheet in &labels.book.sheets {
        if sheet.part.is_empty() {
            continue;
        }
        collect_sheet_bindings(package, &sheet.part, Some(&sheet.name), &mut bindings);
    }

    if parts.has_hidden_sheets()
        && let Some(xml) = package.text("xl/workbook.xml")
        && let Ok(tree) = crate::tree::parse(&xml)
    {
        let rels: HashMap<_, _> = wb_links
            .iter()
            .filter(|l| !l.external)
            .map(|l| (l.id.as_str(), l.target.as_str()))
            .collect();
        for node in tree
            .descendants()
            .filter(|n| n.is_element() && n.tag_name().name() == "sheet")
        {
            if away(node.attribute("state"))
                && let Some(rid) = attribute(node, "id")
                && let Some(target) = rels.get(rid)
            {
                collect_sheet_bindings(package, target, None, &mut bindings);
            }
        }
    }

    bindings
}

fn collect_sheet_bindings(
    package: &mut Package<'_>,
    sheet_part: &str,
    visible_sheet: Option<&str>,
    bindings: &mut Bindings,
) {
    let links = package.links(sheet_part);
    for link in links {
        if link.external {
            continue;
        }
        match link.kind.as_str() {
            "table" => {
                let Some(xml) = package.text(&link.target) else {
                    continue;
                };
                let Ok(tree) = crate::tree::parse(&xml) else {
                    continue;
                };
                let root = tree.root_element();
                if root.tag_name().name() != "table" {
                    continue;
                }
                let table_name = root
                    .attribute("displayName")
                    .or_else(|| root.attribute("name"))
                    .map(str::to_owned);
                if visible_sheet.is_none()
                    && let Some(name) = &table_name
                {
                    bindings.hidden_tables.insert(name.to_lowercase());
                }
                let mut conn_id = root.attribute("connectionId").map(str::to_owned);
                if conn_id.is_none() {
                    for tlink in package.links(&link.target) {
                        if !tlink.external
                            && tlink.kind == "queryTable"
                            && let Some((cid, _)) = read_query_table(package, &tlink.target)
                        {
                            conn_id = Some(cid);
                            break;
                        }
                    }
                }
                if let Some(cid) = conn_id {
                    match visible_sheet {
                        Some(sheet) => bindings.visible.entry(cid).or_default().push(Destination {
                            sheet: sheet.to_owned(),
                            table: table_name,
                        }),
                        None => {
                            bindings.hidden_connections.insert(cid);
                        }
                    }
                }
            }
            "queryTable" => {
                if let Some((cid, qt_name)) = read_query_table(package, &link.target) {
                    match visible_sheet {
                        Some(sheet) => bindings.visible.entry(cid).or_default().push(Destination {
                            sheet: sheet.to_owned(),
                            table: qt_name,
                        }),
                        None => {
                            bindings.hidden_connections.insert(cid);
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

fn read_query_table(package: &mut Package<'_>, part: &str) -> Option<(String, Option<String>)> {
    let xml = package.text(part)?;
    let tree = crate::tree::parse(&xml).ok()?;
    let root = tree.root_element();
    if root.tag_name().name() != "queryTable" {
        return None;
    }
    let cid = root.attribute("connectionId")?.to_owned();
    let name = root
        .attribute("name")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    Some((cid, name))
}

/// Whether an M query references a hidden sheet, a table on a hidden sheet, or a hidden /
/// concealed defined name in this workbook.
fn references_hidden(
    labels: &Labels<'_>,
    parts: &Parts,
    structured: &Tables,
    hidden_tables: &HashSet<String>,
    body: &str,
) -> bool {
    static REF: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?i)\b(?:Name|Item)\s*=\s*"((?:[^"]|"")*)""#).unwrap());
    let current_wb = body.to_ascii_lowercase().contains("excel.currentworkbook");
    for cap in REF.captures_iter(body) {
        let Some(raw) = cap.get(1) else {
            continue;
        };
        let target = raw.as_str().replace("\"\"", "\"");
        if parts.hides(&target) || hidden_tables.contains(&target.to_lowercase()) {
            return true;
        }
        if current_wb {
            for def in parts.named(&target) {
                if def.hidden || concealed_expr(labels, parts, structured, &def.text) {
                    return true;
                }
            }
        }
    }
    false
}

/// Apply the same credential redaction and inline-dataset discipline as Power BI M queries, plus
/// strip OS directory prefixes from `File.Contents` / `Folder.Files`.
fn sanitize_m(
    name: &str,
    body: &str,
    lost: &mut Vec<String>,
    warned: &mut HashSet<String>,
) -> Option<String> {
    if sensitive(name) {
        push_once(lost, warned, OMITTED.to_owned());
        return None;
    }
    if parameter(body) && private_parameter(name, body) {
        push_once(lost, warned, PARAM_OMITTED.to_owned());
        return None;
    }
    let body = if sensitive(body) {
        let Some(safe) = redact(body) else {
            push_once(lost, warned, OMITTED.to_owned());
            return None;
        };
        push_once(lost, warned, LITERAL_REDACTED.to_owned());
        safe
    } else {
        body.to_owned()
    };
    let lower = body.to_ascii_lowercase();
    for op in [
        "Table.FromRecords",
        "Table.FromRows",
        "Binary.FromText",
        "#table",
    ] {
        if lower.contains(&op.to_ascii_lowercase()) {
            push_once(lost, warned, INLINE_OMITTED.to_owned());
            return Some(op.to_owned());
        }
    }
    Some(strip_local_paths(&body))
}

/// Strip local user/server directory prefixes from `File.Contents(...)` and `Folder.Files(...)`
/// while preserving the file name itself.
fn strip_local_paths(body: &str) -> String {
    static CALL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?i)\b(File\.Contents|Folder\.Files)\s*\(\s*"((?:[^"]|"")*)"\s*\)"#).unwrap()
    });
    CALL.replace_all(body, |caps: &regex::Captures<'_>| {
        let func = &caps[1];
        let literal = &caps[2];
        let is_path = literal.contains('\\')
            || literal.starts_with('/')
            || literal.to_ascii_lowercase().starts_with("file://");
        if !is_path {
            return caps[0].to_owned();
        }
        if func.eq_ignore_ascii_case("Folder.Files") {
            format!(r#"{func}("[folder]")"#)
        } else {
            let file = literal.rsplit(['/', '\\']).next().unwrap_or(literal);
            format!(r#"{func}("{file}")"#)
        }
    })
    .into_owned()
}

fn is_boilerplate_desc(desc: &str, name: &str) -> bool {
    desc.eq_ignore_ascii_case(&format!(
        "Connection to the '{name}' query in the workbook."
    ))
}

fn clip_body(body: &str) -> String {
    if body.len() <= MAX_BODY {
        return body.to_owned();
    }
    let mut end = MAX_BODY;
    while end > 0 && !body.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", body[..end].trim_end())
}

/// Produce a factual one-sentence summary of an M query's sources and table transformations.
fn summarize_m(body: &str) -> Option<String> {
    static NAME_REF: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?i)\bName\s*=\s*"((?:[^"]|"")*)""#).unwrap());
    let lower = body.to_ascii_lowercase();
    let mut sources = Vec::new();
    if lower.contains("excel.currentworkbook") {
        let mut names = Vec::new();
        for cap in NAME_REF.captures_iter(body) {
            if let Some(m) = cap.get(1) {
                let n = m.as_str().replace("\"\"", "\"");
                if !n.is_empty() && !names.contains(&n) {
                    names.push(n);
                }
            }
        }
        if names.is_empty() {
            sources.push("reads data from this workbook".to_owned());
        } else {
            let quoted: Vec<_> = names
                .iter()
                .take(4)
                .map(|n| format!("“{}”", clip(n, 48)))
                .collect();
            let noun = if quoted.len() == 1 { "table" } else { "tables" };
            sources.push(format!("reads workbook {noun} {}", join_and(&quoted)));
        }
    } else if lower.contains("csv.document") {
        sources.push("reads CSV data".to_owned());
    } else if lower.contains("excel.workbook") {
        sources.push("reads an Excel workbook".to_owned());
    } else if lower.contains("json.document") {
        sources.push("reads JSON data".to_owned());
    } else if lower.contains("xml.tables") || lower.contains("xml.document") {
        sources.push("reads XML data".to_owned());
    } else if lower.contains("sql.database")
        || lower.contains("odbc.datasource")
        || lower.contains("oledb.datasource")
    {
        sources.push("reads a database source".to_owned());
    } else if lower.contains("web.contents") {
        sources.push("reads web data".to_owned());
    } else if lower.contains("folder.files") {
        sources.push("reads files from a folder".to_owned());
    }

    const OPS: &[(&str, &str)] = &[
        ("table.promoteheaders", "promotes headers"),
        ("table.selectrows", "filters rows"),
        ("table.addcolumn", "adds columns"),
        ("table.transformcolumns", "transforms values"),
        ("table.replacevalue", "replaces values"),
        ("table.transformcolumntypes", "sets column types"),
        ("table.selectcolumns", "selects columns"),
        ("table.removecolumns", "removes columns"),
        ("table.renamecolumns", "renames columns"),
        ("table.group", "groups rows"),
        ("table.nestedjoin", "joins tables"),
        ("table.join", "joins tables"),
        ("table.combine", "combines tables"),
        ("table.expandtablecolumn", "expands nested tables"),
        ("table.expandrecordcolumn", "expands records"),
        ("table.pivot", "pivots rows"),
        ("table.unpivot", "unpivots columns"),
        ("table.sort", "sorts rows"),
        ("table.distinct", "removes duplicates"),
    ];
    let mut found: Vec<(usize, &'static str)> = Vec::new();
    for &(token, phrase) in OPS {
        if let Some(pos) = lower.find(token)
            && !found.iter().any(|(_, existing)| *existing == phrase)
        {
            found.push((pos, phrase));
        }
    }
    found.sort_by_key(|&(pos, _)| pos);
    let verbs: Vec<String> = found.into_iter().map(|(_, p)| p.to_owned()).collect();

    let mut parts = Vec::new();
    if !sources.is_empty() {
        parts.push(sources.join(", "));
    }
    if !verbs.is_empty() {
        parts.push(join_and(&verbs));
    }
    if parts.is_empty() {
        return None;
    }
    let joined = parts.join("; ");
    let (first, rest) = joined.split_at(joined.len().min(1));
    Some(format!("{}{rest}.", first.to_ascii_uppercase()))
}

fn join_and(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [a, b] => format!("{a} and {b}"),
        [most @ .., last] => format!("{}, and {last}", most.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_section_with_comments_bom_and_metadata() {
        let m = "\u{feff}// Generated by Excel\nsection Section1;\n\
            [ Description = \"Active high-value orders\" ]\n\
            shared FilteredOrders = let\n\
                Source = Excel.CurrentWorkbook(){[Name=\"RawOrders\"]}[Content],\n\
                Filtered = Table.SelectRows(Source, each [Amount] >= 100)\n\
            in\n\
                Filtered;\n\
            shared #\"Sales Q1\" = let X = 1 in X;\n";
        let queries = parse_section(m).expect("valid M section");
        assert_eq!(queries.len(), 2);
        assert_eq!(queries[0].name, "FilteredOrders");
        assert_eq!(
            queries[0].description.as_deref(),
            Some("Active high-value orders")
        );
        assert!(queries[0].body.contains("Table.SelectRows"));
        assert_eq!(queries[1].name, "Sales Q1");
    }

    #[test]
    fn rejects_block_comments_and_duplicate_names() {
        assert!(parse_section("section Section1; /* comment */ shared A = 1;").is_none());
        assert!(parse_section("section Section1; shared A = 1; shared A = 2;").is_none());
    }

    #[test]
    fn strips_os_paths_in_file_and_folder_calls() {
        let m = r#"Excel.Workbook(File.Contents("C:\Users\alice\secret\orders.xlsx"))"#;
        assert_eq!(
            strip_local_paths(m),
            r#"Excel.Workbook(File.Contents("orders.xlsx"))"#
        );
        let f = r#"Folder.Files("\\corp-srv\finance\payroll")"#;
        assert_eq!(strip_local_paths(f), r#"Folder.Files("[folder]")"#);
        let plain = r#"Csv.Document(File.Contents("sales.csv"))"#;
        assert_eq!(strip_local_paths(plain), plain);
    }

    #[test]
    fn summarizes_m_source_and_steps() {
        let m = r#"let
            Source = Excel.CurrentWorkbook(){[Name="RawOrders"]}[Content],
            Filtered = Table.SelectRows(Source, each [Status] <> "Cancelled"),
            Added = Table.AddColumn(Filtered, "NetAmount", each [Amount] * 0.9)
        in
            Added"#;
        assert_eq!(
            summarize_m(m).as_deref(),
            Some("Reads workbook table “RawOrders”; filters rows and adds columns.")
        );
    }

    #[test]
    fn parses_mashup_connection_location() {
        assert_eq!(
            mashup_location(
                "Provider=Microsoft.Mashup.OleDb.1;Data Source=$Workbook$;Location=FilteredOrders",
                Some("SELECT * FROM [FilteredOrders]"),
            )
            .as_deref(),
            Some("FilteredOrders")
        );
        assert_eq!(
            mashup_location("Provider=SQLOLEDB;Server=db", Some("SELECT 1")),
            None
        );
    }
}
