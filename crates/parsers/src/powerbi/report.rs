//! One reading order and visibility policy for the old Layout and split PBIR.
use super::*;
use std::collections::{HashMap, HashSet};

const VALUES: &str = "Visual values are computed when Power BI displays the report. The file does not store those results.";
const DAMAGED: &str = "Power BI pages or visuals with unreadable settings were omitted";
const INCOMPLETE: &str = "Some Power BI fields or dynamic text could not be read";

fn config(v: &Value) -> Result<Value> {
    match v.get("config") {
        Some(Value::String(text)) if !text.is_empty() => json(text),
        Some(c) if c.is_object() => Ok(c.clone()),
        None => Ok(Value::Null),
        _ => Err(invalid("invalid Power BI configuration")),
    }
}

fn shown(page: &Value) -> bool {
    !hidden(page)
        && page
            .get("visibility")
            .is_none_or(|v| v.as_u64() == Some(0) || v == "AlwaysVisible")
}

/// A page whose settings cannot be read may be a hidden one, so it is told by its number alone.
fn visible_page(out: &mut Builder, p: &Value, number: usize, damaged: &mut Places) -> Result<bool> {
    let c = match config(p) {
        Err(Error::Invalid(ref reason)) if reason != PROTECTED => {
            damaged.add(format!("page {number}"));
            return Ok(false);
        }
        other => other?,
    };
    if !shown(p) || !shown(&c) {
        left_out(out, "pages", 1);
        return Ok(false);
    }
    record_label(out, &c);
    Ok(true)
}

#[derive(Default)]
struct Report {
    pages: usize,
    visuals: usize,
    names: HashMap<String, String>,
    /// Pages and visuals left out, which may be hidden ones: told without their names.
    damaged: Places,
    /// What shown visuals have and the file does not give in words.
    unread: Places,
}

impl Report {
    fn new(package: &mut Package<'_>) -> Self {
        // Only the package manifest supplies a name. Never load visual code.
        let mut report = Self::default();
        let manifests: Vec<_> = package
            .names
            .keys()
            .filter(|path| {
                path.starts_with("Report/CustomVisuals/") && path.ends_with("/package.json")
            })
            .cloned()
            .collect();
        for path in manifests {
            let Ok(manifest) = package.json(&path) else {
                continue;
            };
            let id = string(&manifest["visual"]["guid"]);
            let name = string(&manifest["visual"]["displayName"]);
            if !id.is_empty()
                && !id.contains('/')
                && !name.is_empty()
                && name.len() <= 1024
                && path == format!("Report/CustomVisuals/{id}/package.json")
            {
                report.names.insert(id.to_owned(), name.to_owned());
            }
        }
        report
    }

    fn kind<'a>(&'a self, id: &'a str) -> &'a str {
        match id {
            "tableEx" | "table" => "Table",
            "pivotTable" => "Matrix",
            "card" | "cardVisual" => "Card",
            "multiRowCard" => "Multi-row card",
            "slicer" => "Slicer",
            "advancedSlicerVisual" => "Button slicer",
            "actionButton" => "Button",
            "pageNavigator" => "Page navigator",
            "bookmarkNavigator" => "Bookmark navigator",
            "image" => "Image",
            "textbox" => "Text box",
            "basicShape" | "shape" => "Shape",
            "barChart" => "Stacked bar chart",
            "columnChart" => "Stacked column chart",
            "clusteredBarChart" => "Clustered bar chart",
            "clusteredColumnChart" => "Clustered column chart",
            "hundredPercentStackedBarChart" => "100% stacked bar chart",
            "hundredPercentStackedColumnChart" => "100% stacked column chart",
            "lineChart" => "Line chart",
            "lineClusteredColumnComboChart" => "Line and clustered column chart",
            "lineStackedColumnComboChart" => "Line and stacked column chart",
            "scatterChart" => "Scatter chart",
            "areaChart" => "Area chart",
            "stackedAreaChart" => "Stacked area chart",
            "pieChart" => "Pie chart",
            "donutChart" => "Donut chart",
            "waterfallChart" => "Waterfall chart",
            "ribbonChart" => "Ribbon chart",
            "decompositionTreeVisual" => "Decomposition tree",
            "keyDriversVisual" => "Key influencers",
            "qnaVisual" => "Q&A",
            "map" => "Map",
            "shapeMap" => "Shape map",
            "filledMap" => "Filled map",
            "treemap" => "Treemap",
            "funnel" => "Funnel",
            "gauge" => "Gauge",
            "kpi" => "KPI",
            _ => self.names.get(id).map_or(id, String::as_str),
        }
    }

    /// Writes a page. `lost` counts its visuals whose settings could not be read before.
    fn page(
        &mut self,
        out: &mut Builder,
        number: usize,
        name: &str,
        items: Vec<Visual>,
        mut lost: usize,
    ) -> Result<()> {
        self.pages += 1;
        let place = match name {
            "" => format!("page {number}"),
            name => format!("page \"{}\"", brief(name)),
        };
        let source = Source::Page { page: number };
        let heading = if name.is_empty() {
            format!("Page {number}")
        } else {
            name.to_owned()
        };
        let heading = marks::own("# ") + &heading;
        out.prose(&heading, Kind::Heading, source.clone(), Some(1))?;
        out.block(VALUES, Kind::Text, source.clone(), None)?;
        let mut groups = HashMap::new();
        for item in &items {
            if item.group && groups.insert(item.name.as_str(), item).is_some() {
                return Err(invalid("duplicate Power BI group"));
            }
        }
        let mut placed = Vec::new();
        for visual in &items {
            // Count the same objects as powerbi_visuals, including the
            // individual visuals omitted because an ancestor is hidden.
            if visual.group {
                continue;
            }
            if visual.hidden {
                left_out(out, "shapes", 1);
                continue;
            }
            // Missing parents and cycles cannot prove visibility. Bound the
            // walk separately from the depth of the JSON tree.
            let mut parent = visual.parent.as_str();
            let mut visible = true;
            let (mut x, mut y) = (visual.x, visual.y);
            for _ in 0..64 {
                if parent.is_empty() {
                    break;
                }
                let Some(group) = groups.get(parent) else {
                    break;
                };
                if group.hidden {
                    visible = false;
                    break;
                }
                x += group.x;
                y += group.y;
                parent = &group.parent;
            }
            if !visible {
                left_out(out, "shapes", 1);
                continue;
            }
            if !parent.is_empty() {
                lost += 1;
                continue;
            }
            placed.push((x, y, visual));
        }
        // Overlap is not transitive. Use a fixed topmost anchor for
        // each row, then read that row from left to right.
        placed.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.total_cmp(&b.0)));
        let mut rest = placed.as_mut_slice();
        while let Some(&(_, top, anchor)) = rest.first() {
            let n = 1 + rest[1..]
                .iter()
                .take_while(|&&(_, y, v)| {
                    y == top
                        || (top + anchor.height - y).min(v.height)
                            > 0.5 * anchor.height.min(v.height)
                })
                .count();
            rest[..n].sort_by(|a, b| a.0.total_cmp(&b.0));
            rest = &mut rest[n..];
        }
        let mut decorations = 0;
        for (_, _, visual) in placed {
            let Some((line, unread)) = visual.describe(self) else {
                lost += 1;
                continue;
            };
            for what in unread {
                self.unread.add(format!("{what} on {place}"));
            }
            self.visuals += 1;
            let kind = string(&visual.body["visualType"]);
            if matches!(kind, "image" | "basicShape" | "shape" | "actionButton")
                && line == self.kind(kind)
            {
                decorations += 1;
                continue;
            }
            out.prose(&line, Kind::Text, source.clone(), None)?;
        }
        if decorations > 0 {
            let suffix = if decorations == 1 { "" } else { "s" };
            out.block(
                &format!("{decorations} decorative visual{suffix}."),
                Kind::Text,
                source,
                None,
            )?;
        }
        match lost {
            0 => {}
            1 => self.damaged.add(format!("a visual on {place}")),
            _ => self.damaged.add(format!("{lost} visuals on {place}")),
        }
        Ok(())
    }

    fn finish(self, out: &mut Builder) {
        self.damaged.report(out, DAMAGED);
        self.unread.report(out, INCOMPLETE);
        out.field("powerbi_pages", self.pages);
        out.field("powerbi_visuals", self.visuals);
    }
}

pub(super) fn legacy(
    out: &mut Builder,
    package: &mut Package<'_>,
    path: &str,
    markers: bool,
) -> Result<()> {
    let layout = package.json(path)?;
    record_label(out, &layout);
    let mut pages: Vec<_> = layout["sections"]
        .as_array()
        .ok_or_else(|| invalid("missing Power BI sections"))?
        .iter()
        .collect();
    pages.sort_by_key(|p| p["ordinal"].as_u64().unwrap_or(0));
    let mut report = Report::new(package);
    for (index, page) in pages.into_iter().enumerate() {
        if !visible_page(out, page, index + 1, &mut report.damaged)? {
            continue;
        }
        let mut visuals = Vec::new();
        let mut lost = 0;
        for v in list(&page["visualContainers"]) {
            match config(v) {
                Ok(c) => visuals.push(Visual::new(v, &c)),
                Err(Error::Invalid(ref reason)) if reason != PROTECTED => lost += 1,
                Err(e) => return Err(e),
            }
        }
        if markers {
            out.mark("page", index + 1);
        }
        let name = string(&page["displayName"]);
        report.page(out, index + 1, name, visuals, lost)?;
    }
    report.finish(out);
    Ok(())
}

pub(super) fn split(
    out: &mut Builder,
    package: &mut Package<'_>,
    prefix: &str,
    markers: bool,
) -> Result<()> {
    let order = package.json(&format!("{prefix}pages.json"))?;
    let ids = order["pageOrder"]
        .as_array()
        .ok_or_else(|| invalid("missing Power BI page order"))?;
    let mut seen = HashSet::new();
    let mut report = Report::new(package);
    for (index, id) in ids.iter().enumerate() {
        let id = string(id);
        if id.is_empty() || id.contains(['/', '\\']) || !seen.insert(id) {
            return Err(invalid("invalid Power BI page order"));
        }
        let dir = format!("{prefix}{id}/");
        let name = format!("{dir}page.json");
        if !package.has(&name) {
            report.damaged.add(format!("page {}", index + 1));
            continue;
        }
        let page = package.json(&name)?;
        if !visible_page(out, &page, index + 1, &mut report.damaged)? {
            continue;
        }
        let root = format!("{dir}visuals/");
        let files: Vec<_> = package
            .names
            .range(root.clone()..)
            .take_while(|(p, _)| p.starts_with(&root))
            .filter(|(p, _)| {
                p[root.len()..]
                    .split_once('/')
                    .is_some_and(|(_, part)| part == "visual.json")
            })
            .map(|(p, _)| p.clone())
            .collect();
        let mut visuals = Vec::new();
        for path in files {
            let v = package.json(&path)?;
            visuals.push(Visual::new(&v, &v));
        }
        if markers {
            out.mark("page", index + 1);
        }
        let name = string(&page["displayName"]);
        report.page(out, index + 1, name, visuals, 0)?;
    }
    report.finish(out);
    Ok(())
}

struct Visual {
    name: String,
    parent: String,
    x: f64,
    y: f64,
    height: f64,
    hidden: bool,
    group: bool,
    body: Value,
}

impl Visual {
    fn new(item: &Value, c: &Value) -> Self {
        let body = c.get("singleVisual").unwrap_or(&c["visual"]);
        let pos = item.get("position").unwrap_or(item);
        let layouts = list(&c["layouts"]);
        let desktop = layouts.iter().find(|l| l["id"].as_u64().unwrap_or(0) == 0);
        let concealed = |v: &Value| {
            v.pointer("/display/mode").is_some_and(|mode| {
                mode.as_u64() != Some(0) && !string(mode).eq_ignore_ascii_case("visible")
            })
        };
        Self {
            name: string(&c["name"]).to_owned(),
            parent: string(&c["parentGroupName"]).to_owned(),
            x: pos["x"].as_f64().unwrap_or_default(),
            y: pos["y"].as_f64().unwrap_or_default(),
            height: pos["height"].as_f64().unwrap_or_default().max(0.),
            hidden: desktop.is_some_and(concealed)
                || concealed(body)
                || hidden(item)
                || hidden(c)
                || hidden(body)
                || hidden(&c["singleVisualGroup"])
                || hidden(&c["visualGroup"]),
            group: c.get("singleVisualGroup").is_some() || c.get("visualGroup").is_some(),
            body: body.clone(),
        }
    }

    /// What the visual shows, and what it has beside that and the file does not give in words.
    fn describe(&self, report: &Report) -> Option<(String, Vec<String>)> {
        let v = &self.body;
        let kind = string(&v["visualType"]);
        if kind.is_empty() {
            return None;
        }
        let mut lines = vec![report.kind(kind).to_owned()];
        let mut titled = false;
        let mut unread = Vec::new();
        let props = v.get("vcObjects").unwrap_or(&v["visualContainerObjects"]);
        for title in list(&props["title"]) {
            let t = &title["properties"];
            if t.get("show").is_some() && literal(&t["show"]).as_deref() != Some("true") {
                continue;
            }
            if let Some(text) = literal(&t["text"]) {
                lines[0].push_str(" — ");
                lines[0].push_str(&text);
                titled = true;
                break;
            } else if t.get("text").is_some() {
                unread.push("the title".to_owned());
            }
        }
        if matches!(kind, "actionButton" | "shape" | "basicShape") {
            // A separately styled hover or pressed state can have different
            // text. Read only the default, when the master switch allows it.
            let mut label = None;
            for item in list(&v["objects"]["text"]) {
                if !matches!(string(&item["selector"]["id"]), "" | "default") {
                    continue;
                }
                let p = &item["properties"];
                if p.get("show").is_some() && literal(&p["show"]).as_deref() != Some("true") {
                    label = None;
                    break;
                }
                if p.get("text").is_some() {
                    label = literal(&p["text"]);
                }
            }
            if let Some(label) = label {
                lines.push(label);
            }
        } else if kind == "textbox" {
            for general in list(&v["objects"]["general"]) {
                for para in list(&general["properties"]["paragraphs"]) {
                    let mut line = String::new();
                    for run in list(&para["textRuns"]) {
                        if let Some(s) = run["value"].as_str() {
                            line.push_str(s);
                        } else {
                            unread.push("a part of the text".to_owned());
                        }
                    }
                    if !line.trim().is_empty() {
                        lines.push(line);
                    }
                }
            }
        }
        let mut first = None;
        if let Some(roles) = v
            .get("projections")
            .unwrap_or(&v["query"]["queryState"])
            .as_object()
        {
            for (role, projections) in roles {
                let mut fields = Vec::new();
                for field in list(projections.get("projections").unwrap_or(projections)) {
                    if hidden(field) {
                        continue;
                    }
                    if let Some(name) = field_name(field) {
                        first.get_or_insert_with(|| brief(&name));
                        fields.push(name);
                    } else {
                        unread.push(format!("a field under {}", brief(role)));
                    }
                }
                if !fields.is_empty() {
                    lines.push(format!("{role} · {}", fields.join(", ")));
                }
            }
        } else {
            for field in list(&v["prototypeQuery"]["Select"]) {
                let name = string(&field["Name"]);
                if !name.is_empty() && !hidden(field) {
                    lines.push(name.to_owned());
                }
            }
        }
        // A page often has several visuals of one kind. One without a title is told by a field of it.
        let mut name = brief(&lines[0]);
        if let Some(field) = first.filter(|_| !titled) {
            name = format!("{name} ({field})");
        }
        let unread = unread
            .iter()
            .map(|what| format!("{what} of the visual {name}"));
        Some((lines.join("  \n"), unread.collect()))
    }
}

fn field_name(field: &Value) -> Option<String> {
    let reference = string(&field["queryRef"]);
    if !reference.is_empty() {
        return Some(reference.to_owned());
    }
    let expr = &field["field"];
    let member = expr.get("Column").or_else(|| expr.get("Measure"))?;
    let table = string(&member["Expression"]["SourceRef"]["Entity"]);
    let name = string(&member["Property"]);
    (!table.is_empty() && !name.is_empty()).then(|| format!("{table}.{name}"))
}

fn literal(value: &Value) -> Option<String> {
    let raw = value
        .pointer("/expr/Literal/Value")
        .or_else(|| value.get("value"))
        .unwrap_or(value)
        .as_str()?;
    Some(
        if let Some(s) = raw.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) {
            s.replace("''", "'")
        } else {
            raw.to_owned()
        },
    )
}
