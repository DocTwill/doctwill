//! Conditional formatting rules of a sheet (`<conditionalFormatting>` + `<dxfs>` in
//! `xl/styles.xml`): what highlights, colors, bars, scales, or icon sets the sheet applies and
//! under what condition, with hidden dependencies redacted just like data-validation rules.
use super::{
    labels::{Labels, Visibility},
    package::Package,
    packet::{CELL, Maker, Packet, node, range},
    parts::Parts,
    rows::clip,
    rules::{AREAS, Speaker, Stand, goes_on},
    structured::Tables,
};
use crate::{folders, spreadsheet::area, visibility::truth};
use calamine::Dimensions;
use quick_xml::{
    Reader,
    escape::unescape,
    events::{BytesStart, Event},
};
use serde_json::json;
use std::collections::HashMap;

/// Cap rules read per sheet so hostile files stay bounded.
const MAX_RULES: usize = 128;
/// Cap differential styles read from `xl/styles.xml`.
const MAX_DXFS: usize = 4096;

/// One color read from OOXML `<color>`, `<fgColor>`, or `<bgColor>`.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Color {
    Rgb(u8, u8, u8),
    Themed,
}

impl Color {
    fn from_tag(tag: &BytesStart<'_>) -> Option<Self> {
        let mut rgb = None;
        let mut indexed = None;
        let mut themed = false;
        let mut auto = false;
        for attr in tag.attributes().flatten() {
            let val = attr.value.as_ref();
            match attr.key.local_name().as_ref() {
                "rgb" => rgb = parse_rgb(val),
                "indexed" => indexed = val.parse::<usize>().ok(),
                "theme" => themed = true,
                "auto" => auto = truth(val) == Some(true),
                _ => {}
            }
        }
        if auto {
            return None;
        }
        if let Some((r, g, b)) = rgb {
            return Some(Self::Rgb(r, g, b));
        }
        if let Some(idx) = indexed
            && let Some((r, g, b)) = indexed_rgb(idx)
        {
            return Some(Self::Rgb(r, g, b));
        }
        themed.then_some(Self::Themed)
    }

    fn describe(&self) -> String {
        match *self {
            Self::Rgb(r, g, b) => format!("{} (#{r:02X}{g:02X}{b:02X})", color_name(r, g, b)),
            Self::Themed => "themed".to_owned(),
        }
    }
}

/// Differential formatting record (`<dxf>`) from `xl/styles.xml` or inline `<x14:dxf>`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Style {
    fill: Option<Color>,
    font_color: Option<Color>,
    bold: bool,
    italic: bool,
    strike: bool,
    underline: bool,
    bordered: bool,
    num_fmt: Option<String>,
}

impl Style {
    fn describe(&self) -> Option<String> {
        let mut parts = Vec::new();
        if let Some(fill) = &self.fill {
            parts.push(format!("{} fill", fill.describe()));
        }
        let mut font = Vec::new();
        if self.bold {
            font.push("bold".to_owned());
        }
        if self.italic {
            font.push("italic".to_owned());
        }
        if self.underline {
            font.push("underlined".to_owned());
        }
        if self.strike {
            font.push("strikethrough".to_owned());
        }
        if let Some(color) = &self.font_color {
            font.push(format!("{} text", color.describe()));
        } else if !font.is_empty() {
            let last = font.last_mut().unwrap();
            last.push_str(" text");
        }
        if !font.is_empty() {
            parts.push(font.join(", "));
        }
        if self.bordered {
            parts.push("bordered".to_owned());
        }
        if let Some(fmt) = &self.num_fmt {
            parts.push(format!("format “{}”", clip(fmt, 48)));
        }
        (!parts.is_empty()).then(|| parts.join(", "))
    }
}

#[derive(Default)]
struct DxfBuilder {
    style: Style,
    in_font: bool,
    in_fill: bool,
    in_border: bool,
    pattern_none: bool,
    pattern_solid: bool,
    fg: Option<Color>,
    bg: Option<Color>,
}

impl DxfBuilder {
    fn start(&mut self, tag: &BytesStart<'_>, empty: bool) {
        let name = tag.local_name();
        match name.as_ref() {
            "font" if !empty => self.in_font = true,
            "fill" if !empty => self.in_fill = true,
            "border" if !empty => self.in_border = true,
            "patternFill" if self.in_fill => {
                for attr in tag.attributes().flatten() {
                    if attr.key.local_name().as_ref() == "patternType" {
                        let val = attr.value.as_ref();
                        self.pattern_none = val == "none";
                        self.pattern_solid = val == "solid";
                    }
                }
            }
            "fgColor" if self.in_fill => self.fg = Color::from_tag(tag),
            "bgColor" if self.in_fill => self.bg = Color::from_tag(tag),
            "b" if self.in_font => self.style.bold = flag_default_true(tag),
            "i" if self.in_font => self.style.italic = flag_default_true(tag),
            "strike" if self.in_font => self.style.strike = flag_default_true(tag),
            "u" if self.in_font => self.style.underline = underline_on(tag),
            "color" if self.in_font => self.style.font_color = Color::from_tag(tag),
            "left" | "right" | "top" | "bottom" if self.in_border => {
                for attr in tag.attributes().flatten() {
                    if attr.key.local_name().as_ref() == "style" {
                        let val = attr.value.as_ref();
                        if !val.is_empty() && val != "none" {
                            self.style.bordered = true;
                        }
                    }
                }
            }
            "numFmt" => {
                for attr in tag.attributes().flatten() {
                    if attr.key.local_name().as_ref() == "formatCode"
                        && let Ok(val) = unescape(&attr.value)
                    {
                        let val = crate::display::decoded(&val);
                        let trimmed = val.trim();
                        if !trimmed.is_empty() && !trimmed.eq_ignore_ascii_case("general") {
                            self.style.num_fmt = Some(trimmed.to_owned());
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn end(&mut self, name: &[u8]) {
        match name {
            b"font" => self.in_font = false,
            b"fill" => {
                if !self.pattern_none {
                    // In OOXML <dxf> differential fills, Excel writes the solid highlight color
                    // in <bgColor>; some writers put the color in <fgColor> with white <bgColor>.
                    self.style.fill = match (&self.bg, &self.fg) {
                        (Some(Color::Rgb(255, 255, 255)), Some(fg)) if self.pattern_solid => {
                            Some(fg.clone())
                        }
                        (Some(bg), _) => Some(bg.clone()),
                        (None, Some(fg)) => Some(fg.clone()),
                        (None, None) => None,
                    };
                }
                self.in_fill = false;
                self.pattern_none = false;
                self.pattern_solid = false;
                self.fg = None;
                self.bg = None;
            }
            b"border" => self.in_border = false,
            _ => {}
        }
    }

    fn finish(self) -> Style {
        self.style
    }
}

fn flag_default_true(tag: &BytesStart<'_>) -> bool {
    for attr in tag.attributes().flatten() {
        if attr.key.local_name().as_ref() == "val" {
            return truth(&attr.value) != Some(false);
        }
    }
    true
}

fn underline_on(tag: &BytesStart<'_>) -> bool {
    for attr in tag.attributes().flatten() {
        if attr.key.local_name().as_ref() == "val" {
            let val = attr.value.as_ref();
            return val != "none" && truth(val) != Some(false);
        }
    }
    true
}

/// Read differential formatting records (`<dxfs>`) from `xl/styles.xml`.
pub(super) fn read_dxfs(package: &mut Package<'_>) -> Vec<Style> {
    let Some(xml) = package.optional_xml("xl/styles.xml") else {
        return Vec::new();
    };
    parse_dxfs(&xml)
}

fn parse_dxfs(xml: &str) -> Vec<Style> {
    let Some(start) = xml.find("dxfs") else {
        return Vec::new();
    };
    let slice = &xml[xml[..start].rfind('<').unwrap_or(0)..];
    let mut reader = Reader::from_str(slice);
    reader.config_mut().allow_unmatched_ends = true;
    reader.config_mut().check_end_names = false;
    let mut styles = Vec::new();
    let mut in_dxfs = false;
    let mut current: Option<DxfBuilder> = None;
    while let Ok(event) = reader.read_event() {
        match event {
            Event::Start(tag) => match tag.local_name().as_ref() {
                "dxfs" => in_dxfs = true,
                "dxf" if in_dxfs => current = Some(DxfBuilder::default()),
                _ => {
                    if let Some(builder) = current.as_mut() {
                        builder.start(&tag, false);
                    }
                }
            },
            Event::Empty(tag) => match tag.local_name().as_ref() {
                "dxfs" => break,
                "dxf" if in_dxfs => {
                    if styles.len() < MAX_DXFS {
                        styles.push(Style::default());
                    }
                }
                _ => {
                    if let Some(builder) = current.as_mut() {
                        builder.start(&tag, true);
                    }
                }
            },
            Event::End(tag) => match tag.local_name().as_ref() {
                "dxfs" => break,
                "dxf" => {
                    if let Some(builder) = current.take()
                        && styles.len() < MAX_DXFS
                    {
                        styles.push(builder.finish());
                    }
                }
                other => {
                    if let Some(builder) = current.as_mut() {
                        builder.end(other.as_bytes());
                    }
                }
            },
            Event::Eof => break,
            _ => {}
        }
    }
    styles
}

#[derive(Default)]
struct CfRule {
    kind: String,
    operator: String,
    text: String,
    time_period: String,
    dxf_id: Option<usize>,
    inline_style: Option<Style>,
    rank: Option<u32>,
    percent: bool,
    bottom: bool,
    above_average: Option<bool>,
    equal_average: bool,
    std_dev: Option<u32>,
    formulas: Vec<String>,
    colors: Vec<Color>,
    icon_set: Option<String>,
}

impl CfRule {
    fn from_tag(tag: &BytesStart<'_>) -> Self {
        let mut rule = Self::default();
        for attr in tag.attributes().flatten() {
            let Ok(val) = unescape(&attr.value) else {
                continue;
            };
            match attr.key.local_name().as_ref() {
                "type" => rule.kind = val.into_owned(),
                "operator" => rule.operator = val.into_owned(),
                "text" => rule.text = folders::text(&val).into_owned(),
                "timePeriod" => rule.time_period = val.into_owned(),
                "dxfId" => rule.dxf_id = val.parse().ok(),
                "rank" => rule.rank = val.parse().ok(),
                "percent" => rule.percent = truth(&attr.value) == Some(true),
                "bottom" => rule.bottom = truth(&attr.value) == Some(true),
                "aboveAverage" => rule.above_average = truth(&attr.value),
                "equalAverage" => rule.equal_average = truth(&attr.value) == Some(true),
                "stdDev" => rule.std_dev = val.parse().ok(),
                _ => {}
            }
        }
        rule
    }
}

struct CfBlock {
    sqref: String,
    rules: Vec<CfRule>,
}

/// Parse `<conditionalFormatting>` (standard and `x14`) from the trailing XML of a worksheet.
fn read_blocks(xml: &str) -> Vec<CfBlock> {
    let Some(start) = xml.find("conditionalFormatting") else {
        return Vec::new();
    };
    let mut reader = Reader::from_str(&xml[xml[..start].rfind('<').unwrap_or(0)..]);
    reader.config_mut().allow_unmatched_ends = true;
    reader.config_mut().check_end_names = false;

    let mut blocks = Vec::new();
    let mut block: Option<CfBlock> = None;
    let mut rule: Option<CfRule> = None;
    let mut inline_dxf: Option<DxfBuilder> = None;
    let mut in_formula = false;
    let mut formula_buf = String::new();
    let mut in_sqref = false;
    let mut total_rules = 0usize;

    while let Ok(event) = reader.read_event() {
        match event {
            Event::Start(tag) => {
                if let Some(dxf) = inline_dxf.as_mut() {
                    dxf.start(&tag, false);
                    continue;
                }
                match tag.local_name().as_ref() {
                    "conditionalFormatting" => {
                        let mut sqref = String::new();
                        for attr in tag.attributes().flatten() {
                            if attr.key.local_name().as_ref() == "sqref"
                                && let Ok(val) = unescape(&attr.value)
                            {
                                sqref = val.into_owned();
                            }
                        }
                        block = Some(CfBlock {
                            sqref,
                            rules: Vec::new(),
                        });
                    }
                    "cfRule" if block.is_some() && total_rules < MAX_RULES => {
                        rule = Some(CfRule::from_tag(&tag));
                    }
                    "formula" | "f" if rule.is_some() => {
                        in_formula = true;
                        formula_buf.clear();
                    }
                    "sqref" if block.is_some() && rule.is_none() => {
                        in_sqref = true;
                    }
                    "dxf" if rule.is_some() => {
                        inline_dxf = Some(DxfBuilder::default());
                    }
                    "iconSet" => {
                        if let Some(r) = rule.as_mut() {
                            for attr in tag.attributes().flatten() {
                                if attr.key.local_name().as_ref() == "iconSet"
                                    && let Ok(val) = unescape(&attr.value)
                                {
                                    r.icon_set = Some(val.into_owned());
                                }
                            }
                        }
                    }
                    "color" => {
                        if let Some(r) = rule.as_mut()
                            && let Some(c) = Color::from_tag(&tag)
                        {
                            r.colors.push(c);
                        }
                    }
                    _ => {}
                }
            }
            Event::Empty(tag) => {
                if let Some(dxf) = inline_dxf.as_mut() {
                    dxf.start(&tag, true);
                    continue;
                }
                match tag.local_name().as_ref() {
                    "cfRule" if block.is_some() && total_rules < MAX_RULES => {
                        if let Some(b) = block.as_mut() {
                            b.rules.push(CfRule::from_tag(&tag));
                            total_rules += 1;
                        }
                    }
                    "color" => {
                        if let Some(r) = rule.as_mut()
                            && let Some(c) = Color::from_tag(&tag)
                        {
                            r.colors.push(c);
                        }
                    }
                    "iconSet" => {
                        if let Some(r) = rule.as_mut() {
                            for attr in tag.attributes().flatten() {
                                if attr.key.local_name().as_ref() == "iconSet"
                                    && let Ok(val) = unescape(&attr.value)
                                {
                                    r.icon_set = Some(val.into_owned());
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            Event::End(tag) => match tag.local_name().as_ref() {
                "dxf" if inline_dxf.is_some() => {
                    if let (Some(r), Some(dxf)) = (rule.as_mut(), inline_dxf.take()) {
                        r.inline_style = Some(dxf.finish());
                    }
                }
                other if inline_dxf.is_some() => {
                    if let Some(dxf) = inline_dxf.as_mut() {
                        dxf.end(other.as_bytes());
                    }
                }
                "formula" | "f" if in_formula => {
                    in_formula = false;
                    let trimmed = formula_buf.trim();
                    if !trimmed.is_empty()
                        && let Some(r) = rule.as_mut()
                    {
                        r.formulas.push(folders::formula(trimmed).into_owned());
                    }
                    formula_buf.clear();
                }
                "sqref" => in_sqref = false,
                "cfRule" => {
                    if let (Some(b), Some(r)) = (block.as_mut(), rule.take()) {
                        b.rules.push(r);
                        total_rules += 1;
                    }
                }
                "conditionalFormatting" => {
                    if let Some(b) = block.take()
                        && !b.rules.is_empty()
                    {
                        blocks.push(b);
                    }
                }
                _ => {}
            },
            Event::Text(text) => {
                let s = text.xml10_content();
                if in_formula {
                    formula_buf.push_str(&s);
                } else if in_sqref && let Some(b) = block.as_mut() {
                    b.sqref.push_str(&s);
                }
            }
            Event::CData(text) => {
                let s = text.xml10_content();
                if in_formula {
                    formula_buf.push_str(&s);
                } else if in_sqref && let Some(b) = block.as_mut() {
                    b.sqref.push_str(&s);
                }
            }
            Event::GeneralRef(name) => {
                let entity = format!("&{};", name.xml10_content());
                let decoded = unescape(&entity).map_or_else(|_| String::new(), |t| t.into_owned());
                if in_formula {
                    formula_buf.push_str(&decoded);
                } else if in_sqref && let Some(b) = block.as_mut() {
                    b.sqref.push_str(&decoded);
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    blocks
}

/// Emit conditional-formatting passages for one visible worksheet.
pub(super) fn passages(
    maker: &mut Maker<'_>,
    labels: &Labels<'_>,
    parts: &Parts,
    tables: &Tables,
    dxfs: &[Style],
    index: usize,
    id: &str,
) {
    let sheet = &labels.book.sheets[index];
    let Some(hidden) = labels.book.hidden.get(&sheet.name) else {
        return;
    };
    if hidden.unclear || !hidden.rest.contains("conditionalFormatting") {
        return;
    }
    let blocks = read_blocks(&hidden.rest);
    if blocks.is_empty() {
        return;
    }

    let shows = |a: &Dimensions| labels.visibility(index, *a) != Visibility::Hidden;
    let speaker = Speaker::new(labels, parts, tables, index, sheet);

    let mut found: Vec<(String, Vec<Dimensions>)> = Vec::new();
    let mut known: HashMap<(Option<Vec<String>>, String), usize> = HashMap::new();

    for block in &blocks {
        let mut areas: Vec<Dimensions> = block.sqref.split_whitespace().filter_map(area).collect();
        let stand = Stand::new(&areas);
        areas.retain(shows);
        if areas.is_empty() {
            continue;
        }
        for rule in &block.rules {
            speaker.redacted.set(false);
            let style = rule
                .inline_style
                .as_ref()
                .or_else(|| rule.dxf_id.and_then(|idx| dxfs.get(idx)));
            let Some(desc) = describe_rule(&speaker, rule, style, &stand) else {
                continue;
            };
            // Never merge two rules that only look alike after redacting different hidden inputs.
            let original = speaker.redacted.get().then(|| rule.formulas.clone());
            let key = (original, desc.clone());
            let at = *known.entry(key).or_insert(found.len());
            if at == found.len() {
                found.push((desc, Vec::new()));
            }
            let all = &mut found[at].1;
            for a in &areas {
                match all.last_mut() {
                    Some(last) if goes_on(last, a) => last.end = a.end,
                    _ => all.push(*a),
                }
            }
        }
    }

    if found.is_empty() {
        return;
    }

    let from = maker.packets.len();
    let head = format!("{} › Conditional formatting", clip(&sheet.name, 160));
    for (desc, areas) in found {
        let line = format!("{}: {desc}", speaker.places(&areas));
        for (text, _) in maker.pack(&head, &[line]) {
            let evidence: Vec<_> = areas
                .iter()
                .take(AREAS)
                .map(|a| {
                    let cells = range(a.start, a.end);
                    let key = if a.start == a.end { "cell" } else { "range" };
                    json!({"id": maker.id(), "sheet": sheet.name, key: cells})
                })
                .collect();
            let mut units = maker.units_of(&text);
            units
                .iter_mut()
                .for_each(|unit| unit.cites.end = evidence.len());
            let used = maker.count(&text) + 1;
            let proof: usize = evidence
                .iter()
                .map(|one| maker.count(&one.to_string()))
                .sum();
            maker.packets.push(Packet {
                category: "prose",
                kind: "rule",
                context: vec![sheet.name.clone(), "Conditional formatting".to_owned()],
                units,
                text,
                evidence,
                nodes: vec![node(
                    id,
                    "sheet",
                    &sheet.name,
                    "native",
                    json!({"sheet": sheet.name}),
                )],
                lead: head.clone(),
                cost: (used, 2 * used + CELL + proof),
                ..Default::default()
            });
        }
    }
    maker.join(from);
}

fn describe_rule(
    speaker: &Speaker<'_>,
    rule: &CfRule,
    style: Option<&Style>,
    stand: &Stand,
) -> Option<String> {
    match rule.kind.as_str() {
        "colorScale" => {
            let colors: Vec<_> = rule.colors.iter().map(Color::describe).collect();
            return Some(if colors.is_empty() {
                "color scale".to_owned()
            } else {
                format!("color scale ({})", colors.join(" to "))
            });
        }
        "dataBar" => {
            return Some(match rule.colors.first() {
                Some(c) => format!("{} data bar", c.describe()),
                None => "data bar".to_owned(),
            });
        }
        "iconSet" => {
            return Some(match &rule.icon_set {
                Some(name) => format!("icon set ({})", clip(name, 48)),
                None => "icon set".to_owned(),
            });
        }
        _ => {}
    }

    let condition = describe_condition(speaker, rule, stand)?;
    let effect = style
        .and_then(Style::describe)
        .unwrap_or_else(|| "highlighted".to_owned());
    Some(format!("{effect} when {condition}"))
}

fn describe_condition(speaker: &Speaker<'_>, rule: &CfRule, stand: &Stand) -> Option<String> {
    let formula = |idx: usize| -> Option<&str> {
        rule.formulas
            .get(idx)
            .map(|s| s.trim().trim_start_matches('='))
            .filter(|s| !s.is_empty())
    };

    match rule.kind.as_str() {
        "cellIs" => {
            let a = format_value(speaker, formula(0)?, stand);
            match rule.operator.as_str() {
                "lessThan" => Some(format!("below {a}")),
                "lessThanOrEqual" => Some(format!("at most {a}")),
                "greaterThan" => Some(format!("above {a}")),
                "greaterThanOrEqual" => Some(format!("at least {a}")),
                "equal" => Some(format!("equal to {a}")),
                "notEqual" => Some(format!("not equal to {a}")),
                "between" => {
                    let b = format_value(speaker, formula(1)?, stand);
                    Some(format!("from {a} to {b}"))
                }
                "notBetween" => {
                    let b = format_value(speaker, formula(1)?, stand);
                    Some(format!("outside {a} to {b}"))
                }
                "containsText" => Some(format!("containing {a}")),
                "notContains" => Some(format!("not containing {a}")),
                "beginsWith" => Some(format!("starting with {a}")),
                "endsWith" => Some(format!("ending with {a}")),
                _ => None,
            }
        }
        "expression" => {
            let f = formula(0)?;
            if speaker.private(f, stand) {
                Some(speaker.concealed("a rule on hidden cells holds"))
            } else {
                Some(format!("{} is true", stand.written(f)))
            }
        }
        "containsText" | "notContainsText" | "beginsWith" | "endsWith" => {
            let verb = match rule.kind.as_str() {
                "containsText" => "containing",
                "notContainsText" => "not containing",
                "beginsWith" => "starting with",
                _ => "ending with",
            };
            if !rule.text.is_empty() {
                Some(format!("{verb} “{}”", clip(&rule.text, 80)))
            } else if let Some(f) = formula(0) {
                if speaker.private(f, stand) {
                    Some(speaker.concealed("a rule on hidden cells holds"))
                } else {
                    Some(format!("{} is true", stand.written(f)))
                }
            } else {
                None
            }
        }
        "containsBlanks" => Some("blank".to_owned()),
        "notContainsBlanks" => Some("not blank".to_owned()),
        "containsErrors" => Some("an error".to_owned()),
        "notContainsErrors" => Some("not an error".to_owned()),
        "duplicateValues" => Some("a duplicate value".to_owned()),
        "uniqueValues" => Some("a unique value".to_owned()),
        "top10" => {
            let side = if rule.bottom { "bottom" } else { "top" };
            let rank = rule.rank.unwrap_or(10);
            let unit = if rule.percent { "%" } else { "" };
            Some(format!("in the {side} {rank}{unit}"))
        }
        "aboveAverage" => {
            let above = rule.above_average != Some(false);
            let dir = if above { "above" } else { "below" };
            if let Some(sd) = rule.std_dev.filter(|&n| n > 0) {
                let plural = if sd == 1 { "" } else { "s" };
                Some(format!("{sd} standard deviation{plural} {dir} average"))
            } else if rule.equal_average {
                Some(format!("at or {dir} average"))
            } else {
                Some(format!("{dir} average"))
            }
        }
        "timePeriod" => {
            let period = match rule.time_period.as_str() {
                "today" => "today",
                "yesterday" => "yesterday",
                "tomorrow" => "tomorrow",
                "last7Days" => "the last 7 days",
                "thisWeek" => "this week",
                "lastWeek" => "last week",
                "nextWeek" => "next week",
                "thisMonth" => "this month",
                "lastMonth" => "last month",
                "nextMonth" => "next month",
                other if !other.is_empty() => other,
                _ => return None,
            };
            Some(format!("in {period}"))
        }
        _ => None,
    }
}

fn format_value(speaker: &Speaker<'_>, formula: &str, stand: &Stand) -> String {
    if let Some(inner) = formula.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        let unescaped = inner.replace("\"\"", "\"");
        return format!("“{}”", clip(&unescaped, 80));
    }
    speaker.limit(formula, false, stand)
}

fn parse_rgb(s: &str) -> Option<(u8, u8, u8)> {
    let hex = s.trim().trim_start_matches('#');
    let rgb = match hex.len() {
        // Its letters are taken in pairs of bytes.
        _ if !hex.is_ascii() => return None,
        8 => &hex[2..],
        6 => hex,
        _ => return None,
    };
    let r = u8::from_str_radix(&rgb[0..2], 16).ok()?;
    let g = u8::from_str_radix(&rgb[2..4], 16).ok()?;
    let b = u8::from_str_radix(&rgb[4..6], 16).ok()?;
    Some((r, g, b))
}

/// Standard OOXML §18.8.27 indexed color palette (indices 0..=63).
fn indexed_rgb(index: usize) -> Option<(u8, u8, u8)> {
    const PALETTE: [(u8, u8, u8); 64] = [
        (0x00, 0x00, 0x00),
        (0xFF, 0xFF, 0xFF),
        (0xFF, 0x00, 0x00),
        (0x00, 0xFF, 0x00),
        (0x00, 0x00, 0xFF),
        (0xFF, 0xFF, 0x00),
        (0xFF, 0x00, 0xFF),
        (0x00, 0xFF, 0xFF),
        (0x00, 0x00, 0x00),
        (0xFF, 0xFF, 0xFF),
        (0xFF, 0x00, 0x00),
        (0x00, 0xFF, 0x00),
        (0x00, 0x00, 0xFF),
        (0xFF, 0xFF, 0x00),
        (0xFF, 0x00, 0xFF),
        (0x00, 0xFF, 0xFF),
        (0x80, 0x00, 0x00),
        (0x00, 0x80, 0x00),
        (0x00, 0x00, 0x80),
        (0x80, 0x80, 0x00),
        (0x80, 0x00, 0x80),
        (0x00, 0x80, 0x80),
        (0xC0, 0xC0, 0xC0),
        (0x80, 0x80, 0x80),
        (0x99, 0x99, 0xFF),
        (0x99, 0x33, 0x66),
        (0xFF, 0xFF, 0xCC),
        (0xCC, 0xFF, 0xFF),
        (0x66, 0x00, 0x66),
        (0xFF, 0x80, 0x80),
        (0x00, 0x66, 0xCC),
        (0xCC, 0xCC, 0xFF),
        (0x00, 0x00, 0x80),
        (0xFF, 0x00, 0xFF),
        (0xFF, 0xFF, 0x00),
        (0x00, 0xFF, 0xFF),
        (0x80, 0x00, 0x80),
        (0x80, 0x00, 0x00),
        (0x00, 0x80, 0x80),
        (0x00, 0x00, 0xFF),
        (0x00, 0xCC, 0xFF),
        (0xCC, 0xFF, 0xFF),
        (0xCC, 0xFF, 0xCC),
        (0xFF, 0xFF, 0x99),
        (0x99, 0xCC, 0xFF),
        (0xFF, 0x99, 0xCC),
        (0xCC, 0x99, 0xFF),
        (0xFF, 0xCC, 0x99),
        (0x33, 0x66, 0xFF),
        (0x33, 0xCC, 0xCC),
        (0x99, 0xCC, 0x00),
        (0xFF, 0xCC, 0x00),
        (0xFF, 0x99, 0x00),
        (0xFF, 0x66, 0x00),
        (0x66, 0x66, 0x99),
        (0x96, 0x96, 0x96),
        (0x00, 0x33, 0x66),
        (0x33, 0x99, 0x66),
        (0x00, 0x33, 0x00),
        (0x33, 0x33, 0x00),
        (0x99, 0x33, 0x00),
        (0x99, 0x33, 0x66),
        (0x33, 0x33, 0x99),
        (0x33, 0x33, 0x33),
    ];
    PALETTE.get(index).copied()
}

/// Map 24-bit sRGB to a standard plain-English color name via HSL.
fn color_name(r: u8, g: u8, b: u8) -> &'static str {
    let rf = r as f32 / 255.0;
    let gf = g as f32 / 255.0;
    let bf = b as f32 / 255.0;
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let delta = max - min;
    let l = (max + min) * 0.5;
    let s = if delta == 0.0 {
        0.0
    } else {
        delta / (1.0 - (2.0 * l - 1.0).abs())
    };

    if s < 0.12 {
        return if l >= 0.95 {
            "white"
        } else if l <= 0.12 {
            "black"
        } else if l >= 0.72 {
            "light gray"
        } else if l <= 0.35 {
            "dark gray"
        } else {
            "gray"
        };
    }

    let mut h = if (max - rf).abs() < f32::EPSILON {
        60.0 * (((gf - bf) / delta) % 6.0)
    } else if (max - gf).abs() < f32::EPSILON {
        60.0 * (((bf - rf) / delta) + 2.0)
    } else {
        60.0 * (((rf - gf) / delta) + 4.0)
    };
    if h < 0.0 {
        h += 360.0;
    }

    let light = l >= 0.74;
    let dark = l <= 0.31;
    match h {
        h if !(18.0..340.0).contains(&h) => {
            if light {
                "light red"
            } else if dark {
                "dark red"
            } else {
                "red"
            }
        }
        h if h < 46.0 => {
            if light {
                "light orange"
            } else if dark {
                "dark orange"
            } else {
                "orange"
            }
        }
        h if h < 70.0 => {
            if light {
                "light yellow"
            } else if dark {
                "dark yellow"
            } else {
                "yellow"
            }
        }
        h if h < 162.0 => {
            if light {
                "light green"
            } else if dark {
                "dark green"
            } else {
                "green"
            }
        }
        h if h < 196.0 => {
            if light {
                "light teal"
            } else if dark {
                "dark teal"
            } else {
                "teal"
            }
        }
        h if h < 258.0 => {
            if light {
                "light blue"
            } else if dark {
                "dark blue"
            } else {
                "blue"
            }
        }
        h if h < 302.0 => {
            if light {
                "light purple"
            } else if dark {
                "dark purple"
            } else {
                "purple"
            }
        }
        _ => {
            if light {
                "light pink"
            } else if dark {
                "dark pink"
            } else {
                "pink"
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_standard_excel_conditional_colors() {
        assert_eq!(color_name(0xFF, 0xC7, 0xCE), "light red");
        assert_eq!(color_name(0x9C, 0x00, 0x06), "dark red");
        assert_eq!(color_name(0xC0, 0x00, 0x00), "red");
        assert_eq!(color_name(0xC6, 0xEF, 0xCE), "light green");
        assert_eq!(color_name(0x00, 0x61, 0x00), "dark green");
        assert_eq!(color_name(0x00, 0xB0, 0x50), "green");
        assert_eq!(color_name(0xFF, 0xEB, 0x9C), "light yellow");
        assert_eq!(color_name(0xFF, 0xC0, 0x00), "orange");
        assert_eq!(color_name(0x34, 0x65, 0xA4), "blue");
    }

    #[test]
    fn parses_dxfs_with_bg_and_fg_solid_fills() {
        let xml = r#"<styleSheet><dxfs count="3">
            <dxf><font><b/><color rgb="FF9C0006"/></font><fill><patternFill patternType="solid"><bgColor rgb="FFFFC7CE"/></patternFill></fill></dxf>
            <dxf><fill><patternFill patternType="solid"><fgColor rgb="FF3465A4"/><bgColor rgb="FFFFFFFF"/></patternFill></fill></dxf>
            <dxf><numFmt numFmtId="164" formatCode="0.0%"/></dxf>
        </dxfs></styleSheet>"#;
        let styles = parse_dxfs(xml);
        assert_eq!(styles.len(), 3);
        assert_eq!(
            styles[0].describe().as_deref(),
            Some("light red (#FFC7CE) fill, bold, dark red (#9C0006) text")
        );
        assert_eq!(styles[1].describe().as_deref(), Some("blue (#3465A4) fill"));
        assert_eq!(styles[2].describe().as_deref(), Some("format “0.0%”"));
    }

    #[test]
    fn skips_empty_formula_tags_in_cf_rules() {
        let xml = r#"<conditionalFormatting sqref="B3">
            <cfRule type="cellIs" dxfId="0" priority="1" operator="notBetween">
                <formula/>
                <formula>$D$3</formula>
                <formula>$E$3</formula>
            </cfRule>
        </conditionalFormatting>"#;
        let blocks = read_blocks(xml);
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].rules[0].formulas, vec!["$D$3", "$E$3"]);
    }
}
