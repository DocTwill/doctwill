//! Reading Power BI's saved report and model definitions. Never refresh a source,
//! evaluate an expression, run a custom visual or open an external reference.
mod backup;
mod binary;
mod dictionary;
mod rows;
mod segments;
mod spool;
mod storage;
use spool::{Spool, spool};
pub use rows::ModelRows;
mod mashup;
pub(crate) mod model;
mod project;
mod report;
mod sqlite;
mod tmdl;
mod xpress;
pub use project::{
    ArchiveProjects, is_model_dir, project_input, referenced_sibling, standalone_model,
};

use crate::{office, route, tree, visibility::left_out};
use doctwill_core::{Builder, Error, Format, Kind, Limits, Result, Source, invalid, marks};
use serde_json::Value;
use std::{collections::BTreeMap, io::Cursor};
use zip::ZipArchive;

/// The router checks central directory names first. A Power BI package
/// must be distinguished from an ordinary ZIP before batch expansion.
#[derive(Default)]
pub(super) struct Signature {
    layout: bool,
    legacy: bool,
    version: bool,
    model: bool,
    schema: bool,
    project: bool,
    report: bool,
    report_body: bool,
    report_dir: Option<Vec<u8>>,
    model_dir: Option<Vec<u8>>,
    model_body: bool,
    other: bool,
}

impl Signature {
    pub(super) fn part(&mut self, name: &[u8]) {
        match name {
            b"Report/Layout" => {
                self.layout = true;
                self.legacy = true;
            }
            b"Report/definition/report.json" | b"Report/definition/pages/pages.json" => {
                self.layout = true
            }
            b"Version" => self.version = true,
            b"DataModel" | b"Connections" => self.model = true,
            b"DataModelSchema" => self.schema = true,
            _ => (),
        }
        if self.other {
            return;
        }
        if name.ends_with(b".pbip") && !name.contains(&b'/') {
            self.other = self.project;
            self.project = true;
            return;
        }
        let Some(slash) = name.iter().position(|b| *b == b'/') else {
            self.other = true;
            return;
        };
        let (dir, path) = (&name[..slash], &name[slash + 1..]);
        let slot = if dir.ends_with(b".Report") {
            self.report |= path == b"definition.pbir";
            self.report_body |= matches!(path, b"report.json" | b"definition/pages/pages.json");
            &mut self.report_dir
        } else if dir.ends_with(b".SemanticModel") || dir.ends_with(b".Dataset") {
            self.model_body |= project::model_file(path);
            &mut self.model_dir
        } else {
            self.other = true;
            return;
        };
        match slot {
            Some(root) => self.other = root != dir,
            None => *slot = Some(dir.to_owned()),
        }
    }

    // Version and Report/Layout alone are common words. Only use the
    // layout as evidence if it describes a report. Leave encrypted or
    // over-limit packages to the reader to report the precise failure.
    pub(super) fn identify(&self, types: bool, data: &[u8], entries: u64) -> Option<Format> {
        let format = self.format(types)?;
        if self.legacy
            && !types
            && !self.schema
            && !self.model
            && entries <= office::PACKAGE_ENTRIES as u64
            && let Ok(mut zip) = ZipArchive::new(Cursor::new(data))
            && zip
                .by_name("Report/Layout")
                .is_ok_and(|p| p.size() <= 32 << 20)
            && let Ok(bytes) = tree::bytes(&mut zip, "Report/Layout")
        {
            match decode(&bytes).and_then(|text| json(&text)) {
                Ok(layout) if layout["sections"].is_array() => (),
                Err(Error::Limit(..)) => (),
                _ => return None,
            }
        }
        Some(format)
    }

    pub(super) fn format(&self, types: bool) -> Option<Format> {
        let standalone = !self.other && (self.model_dir.is_none() || self.model_body);
        if standalone && self.project && self.report {
            Some(Format::Pbip)
        } else if standalone && self.report && self.report_body {
            Some(Format::Pbir)
        } else if !self.other && self.model_body && self.report_dir.is_none() && !self.project {
            Some(Format::Tmdl)
        } else if self.layout && (self.version || self.model || self.schema || types)
            || (self.version && self.schema)
        {
            Some(if self.schema {
                Format::Pbit
            } else {
                Format::Pbix
            })
        } else {
            None
        }
    }
}

pub(super) fn definition(head: &str) -> Option<Format> {
    if head.starts_with('{') {
        if head.contains(r#""datasetReference""#)
            && (head.contains(r#""byConnection""#) || head.contains(r#""byPath""#))
        {
            return Some(Format::Pbir);
        }
        if head.contains(r#""compatibilityLevel""#)
            && head.contains(r#""model""#)
            && (head.contains(r#""tables""#) || head.contains(r#""dataSources""#))
        {
            return Some(Format::Bim);
        }
        if head.contains(r#""artifacts""#)
            && head.contains(r#""report""#)
            && head.contains(".Report\"")
        {
            return Some(Format::Pbip);
        }
    }
    if let Some(table) = head
        .lines()
        .find(|line| !line.trim().is_empty() && !line.starts_with("///"))
        && table.starts_with("table ")
    {
        let typed = head.contains("dataType:");
        if head.lines().any(|line| {
            let field = line.trim_start();
            field.len() < line.len()
                && (field.starts_with("measure ") && field.contains('=')
                    || typed && field.starts_with("column "))
        }) {
            return Some(Format::Tmdl);
        }
    }
    None
}

const PROTECTED: &str = "Power BI content is encrypted and cannot be read.";

pub(super) fn protected() -> Error {
    invalid(PROTECTED)
}

fn incomplete(out: &mut Builder, warning: &str) {
    out.field("incomplete", true);
    if !out.doc.warnings.iter().any(|s| s == warning) {
        out.warn(warning.into());
    }
}

/// A name from the file in a message: on one line and not longer than a line.
fn brief(name: &str) -> String {
    const LONGEST: usize = 80;
    let mut line = String::new();
    for (i, word) in name.split_whitespace().enumerate() {
        if i > 0 {
            line.push(' ');
        }
        line.push_str(word);
        if let Some((end, _)) = line.char_indices().nth(LONGEST) {
            line.truncate(end);
            line.push('…');
            break;
        }
    }
    line
}

/// What was not read, for one sentence: the first places by name, the rest by number.
#[derive(Default)]
struct Places {
    named: Vec<String>,
    more: usize,
}

impl Places {
    const NAMED: usize = 5;

    fn add(&mut self, place: String) {
        if self.named.contains(&place) {
            return;
        }
        if self.named.len() < Self::NAMED {
            self.named.push(place);
        } else {
            self.more += 1;
        }
    }

    /// Reports the places after `what`, which ends without a full stop. Nothing if there are none.
    fn report(self, out: &mut Builder, what: &str) {
        if self.named.is_empty() {
            return;
        }
        let more = match self.more {
            0 => String::new(),
            more => format!("; and {more} more"),
        };
        incomplete(out, &format!("{what}: {}{more}.", self.named.join("; ")));
    }
}

fn decode(data: &[u8]) -> Result<String> {
    let enc = encoding_rs::Encoding::for_bom(data)
        .map(|(e, _)| e)
        .unwrap_or_else(|| {
            if data.get(1) == Some(&0) {
                encoding_rs::UTF_16LE
            } else {
                encoding_rs::UTF_8
            }
        });
    let (s, bad) = enc.decode_with_bom_removal(data);
    if bad {
        return Err(invalid("invalid text encoding in Power BI definition"));
    }
    Ok(s.into_owned())
}

// Bound tree size before allocating serde_json objects. Each array element
// contributes a separator or opening delimiter, each field a colon. Ignore
// punctuation inside strings. Apply the same bounds to embedded config JSON.
fn json(text: &str) -> Result<Value> {
    const DEPTH: usize = 64;
    const ITEMS: usize = 1_000_000;
    let mut depth = 0usize;
    let mut items = 0;
    let mut quoted = false;
    let mut bytes = text.bytes();
    while let Some(b) = bytes.next() {
        match b {
            b'\\' if quoted => {
                bytes.next();
            }
            b'"' => quoted = !quoted,
            _ if quoted => (),
            b'[' | b'{' => {
                depth += 1;
                items += 1;
                if depth > DEPTH {
                    return Err(Error::Limit("powerbi_json_depth", DEPTH));
                }
            }
            b']' | b'}' => depth = depth.saturating_sub(1),
            b',' | b':' => items += 1,
            _ => (),
        }
        if items > ITEMS {
            return Err(Error::Limit("powerbi_json_items", ITEMS));
        }
    }
    let v: Value =
        serde_json::from_str(text).map_err(|_| invalid("invalid JSON in Power BI definition"))?;
    if !v.is_object() {
        return Err(invalid("expected a Power BI definition object"));
    }
    Ok(v)
}

fn label(v: &Value) -> Option<&str> {
    match v {
        Value::Array(values) => values.iter().find_map(label),
        Value::Object(obj) => obj.iter().find_map(|(key, value)| {
            // The report reader checks page visibility separately. Neither
            // its visuals nor saved bookmark states supply document labels.
            if matches!(key.as_str(), "sections" | "visualContainers" | "bookmarks") {
                return None;
            }
            if [
                "sensitivityLabel",
                "sensitivityLabelId",
                "informationProtectionLabel",
            ]
            .iter()
            .any(|k| key.eq_ignore_ascii_case(k))
            {
                return value.as_str().or_else(|| {
                    ["name", "id", "labelId", "Name", "Id"]
                        .iter()
                        .find_map(|k| value[k].as_str())
                });
            }
            label(value)
        }),
        _ => None,
    }
}

fn record_label(out: &mut Builder, v: &Value) {
    if let Some(s) = label(v).filter(|s| !s.is_empty() && s.len() <= 1024) {
        out.field("sensitivity_label", s);
    }
}

fn list(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

fn string(v: &Value) -> &str {
    v.as_str().unwrap_or("").trim()
}

fn hidden(value: &Value) -> bool {
    ["isHidden", "isPrivate", "hidden"].iter().any(|k| {
        value
            .get(k)
            .is_some_and(|v| !matches!(v, Value::Bool(false)) && v.as_u64() != Some(0))
    })
}

struct Package<'a> {
    zip: ZipArchive<Cursor<&'a [u8]>>,
    names: BTreeMap<String, usize>,
    remaining: Limits,
    label: Option<String>,
}

impl<'a> Package<'a> {
    fn open(data: &'a [u8], limits: Limits) -> Result<Self> {
        let dir =
            route::directory(data).ok_or_else(|| invalid("missing Power BI ZIP directory"))?;
        let limit = office::package_limit(&limits);
        if dir.entries > limit as u64 {
            return Err(Error::Limit("max_entries", limit));
        }
        let mut zip = ZipArchive::new(Cursor::new(data)).map_err(invalid)?;
        if zip.len() > limit {
            return Err(Error::Limit("max_entries", limit));
        }
        if zip.has_duplicate_names()
            || zip.len() as u64 != dir.entries
            || route::embedded(data, zip.offset())
        {
            return Err(invalid("ambiguous Power BI ZIP directory"));
        }
        let mut remaining = limits.max_archive_bytes as u64;
        let mut names = BTreeMap::new();
        let mut properties = Vec::new();
        for i in 0..zip.len() {
            let part = zip.by_index_data(i).map_err(invalid)?;
            remaining = remaining
                .checked_sub(part.size())
                .ok_or(Error::Limit("max_archive_bytes", limits.max_archive_bytes))?;
            let name = std::str::from_utf8(part.name_raw())
                .map_err(|_| invalid("invalid Power BI part name"))?;
            if name.len() > 4096
                || name.starts_with('/')
                || name.contains(['\\', '\0'])
                || name.split('/').any(|p| matches!(p, "." | ".."))
            {
                return Err(invalid("unsafe Power BI part name"));
            }
            let lower = name.to_ascii_lowercase();
            if part.encrypted() || matches!(lower.as_str(), "encryptedpackage") {
                return Err(protected());
            }
            if matches!(
                lower.as_str(),
                "docprops/custom.xml"
                    | "labelinfo.xml"
                    | "docmetadata/labelinfo.xml"
                    | "sensitivitylabel"
            ) {
                properties.push(name.to_owned());
            }
            names.insert(name.to_owned(), i);
        }
        if zip.has_overlapping_entries().map_err(invalid)? {
            return Err(invalid("overlapping Power BI ZIP parts"));
        }
        let mut budget = limits;
        budget.max_archive_bytes = remaining as usize;
        budget.max_package_entries = Some(limit - zip.len());
        let mut package = Self {
            zip,
            names,
            remaining: budget,
            label: None,
        };
        for name in properties {
            let xml = package.text(&name)?;
            if name.eq_ignore_ascii_case("sensitivitylabel") {
                if let Ok(value) = json(&xml) {
                    package.label = label(&value).map(str::to_owned);
                }
                continue;
            }
            let Ok(props) = tree::parse(&xml) else {
                continue;
            };
            for node in props.descendants().filter(|n| n.is_element()) {
                let property = node.attribute("name").unwrap_or_default();
                let id = if let Some(key) = property
                    .strip_prefix("MSIP_Label_")
                    .and_then(|s| s.strip_suffix("_Enabled"))
                {
                    node.descendants()
                        .filter_map(|n| n.is_text().then(|| n.text()).flatten())
                        .any(|v| matches!(v.trim(), "true" | "1"))
                        .then_some(key)
                } else if node.tag_name().name() == "label"
                    && !matches!(node.attribute("enabled"), Some("false" | "0"))
                {
                    node.attribute("id")
                } else {
                    None
                };
                if let Some(id) = id.filter(|s| !s.is_empty() && s.len() <= 1024) {
                    package.label = Some(id.to_owned());
                    break;
                }
            }
        }
        // Early versions store binary settings and metadata. Later files
        // use JSON and can declare protection there as well.
        for name in ["Metadata", "Settings"] {
            if package.has(name) {
                let bytes = package.bytes(name)?;
                let head = bytes
                    .strip_prefix(b"\xef\xbb\xbf")
                    .or_else(|| bytes.strip_prefix(b"\xff\xfe"))
                    .unwrap_or(&bytes);
                if head.iter().find(|b| !b.is_ascii_whitespace() && **b != 0) == Some(&b'{') {
                    let v = json(&decode(&bytes)?)?;
                    if package.label.is_none() {
                        package.label = label(&v).filter(|s| s.len() <= 1024).map(str::to_owned);
                    }
                }
            }
        }
        Ok(package)
    }

    fn has(&self, name: &str) -> bool {
        self.names.contains_key(name)
    }

    fn bytes(&mut self, name: &str) -> Result<Vec<u8>> {
        let i = *self
            .names
            .get(name)
            .ok_or_else(|| invalid("missing Power BI definition part"))?;
        const MAX: usize = 32 << 20;
        if self.zip.by_index_data(i).map_err(invalid)?.size() > MAX as u64 {
            return Err(Error::Limit("powerbi_part_bytes", MAX));
        }
        tree::bytes(&mut self.zip, name).map_err(|e| match e {
            Error::Io(_) => invalid("unreadable Power BI definition part"),
            _ => e,
        })
    }

    fn text(&mut self, name: &str) -> Result<String> {
        decode(&self.bytes(name)?)
    }

    fn json(&mut self, name: &str) -> Result<Value> {
        json(&self.text(name)?)
    }
}

pub(super) fn parse(out: &mut Builder, data: &[u8], markers: bool, ingest: bool) -> Result<()> {
    let format = out.doc.metadata.format;
    if format == Format::Bim {
        return model::read(out, &json(&decode(data)?)?);
    }
    if format == Format::Tmdl && !data.starts_with(b"PK") {
        let mut model = tmdl::Model::default();
        model.add(&decode(data)?)?;
        return model.render(out);
    }
    if format == Format::Pbip && !data.starts_with(b"PK") {
        return Err(invalid(
            "A Power BI project needs a local .pbip path or a ZIP with its report and model folders.",
        ));
    }
    if format == Format::Pbir && !data.starts_with(b"PK") {
        let def = json(&decode(data)?)?;
        record_label(out, &def);
        let reference = def
            .get("datasetReference")
            .ok_or_else(|| invalid("missing Power BI dataset reference"))?;
        model::connections(out, &reference["byConnection"])?;
        incomplete(
            out,
            "A detached Power BI definition has no report pages. Supply the local definition.pbir path in its report directory.",
        );
        return Ok(());
    }
    let mut package = Package::open(data, out.limits)?;
    if let Some(id) = package.label.take() {
        out.field("sensitivity_label", id);
    }
    let mut signature = Signature::default();
    for name in package.names.keys() {
        signature.part(name.as_bytes());
    }
    if signature.format(package.has("[Content_Types].xml")) != Some(format) {
        return Err(invalid("missing Power BI report or model definition"));
    }
    if format == Format::Tmdl {
        let dir = signature
            .model_dir
            .as_deref()
            .and_then(|s| std::str::from_utf8(s).ok())
            .ok_or_else(|| invalid("invalid model directory"))?;
        return project::read_model(out, &mut package, dir);
    }
    if matches!(format, Format::Pbip | Format::Pbir) {
        return project::read(out, &mut package, markers);
    }
    if package.has("Version") {
        let version = package.text("Version")?;
        if version.len() <= 32 && version.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
            out.field("powerbi_version", version);
        }
    }
    if package.has("Report/definition/report.json") {
        record_label(out, &package.json("Report/definition/report.json")?);
    }
    if package.has("Report/Layout") {
        report::legacy(out, &mut package, "Report/Layout", markers)?;
    } else if package.has("Report/definition/pages/pages.json") {
        report::split(out, &mut package, "Report/definition/pages/", markers)?;
    } else {
        incomplete(out, "The Power BI report has no readable page definitions.");
    }
    let mut rows = None;
    let schema = if package.has("DataModelSchema") {
        Some(package.json("DataModelSchema")?)
    } else if package.has("DataModel") {
        match binary::read(&mut package, None) {
            Ok((schema, plan)) => {
                rows = Some(plan);
                Some(schema)
            }
            Err(Error::Invalid(reason)) if reason != PROTECTED => {
                incomplete(
                    out,
                    &format!("The Power BI binary model could not be decoded ({reason})."),
                );
                None
            }
            Err(e) => return Err(e),
        }
    } else {
        None
    };
    if let Some(mut schema) = schema {
        if package.has("DataMashup") {
            match mashup::attach(out, &mut package, &mut schema) {
                Err(Error::Invalid(ref reason)) if reason != PROTECTED => {
                    incomplete(
                        out,
                        "The Power Query mashup was unreadable. Its definitions were omitted.",
                    );
                }
                result => result?,
            }
        }
        model::read(out, &schema)?;
    } else if package.has("DataMashup") {
        incomplete(
            out,
            "The separate Power Query mashup was omitted because its queries can include hidden data.",
        );
    }
    if let Some(plan) = rows {
        rows::render(out, plan, ingest, package.remaining.max_archive_bytes)?;
    }
    if package.has("Connections") {
        model::connections(out, &package.json("Connections")?)?;
    }
    Ok(())
}
