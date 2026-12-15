//! Text DXF annotation reader. Never open XREFs or infer dimensions from the geometry.
use doctwill_core::{Builder, Error, Kind, Result, Source, invalid};
use regex::Regex;
use std::{
    collections::{BTreeMap, HashSet},
    sync::LazyLock,
};

fn decode(bytes: &[u8], label: Option<&str>) -> Result<String> {
    if bytes.starts_with(b"AutoCAD Binary DXF") {
        return Err(Error::Unsupported("binary DXF".into()));
    }
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    if label.is_none()
        && let Ok(text) = std::str::from_utf8(bytes)
    {
        return Ok(text.to_owned());
    }
    let header = String::from_utf8_lossy(&bytes[..bytes.len().min(32768)]);
    let mut lines = header.lines().map(str::trim);
    let page = lines
        .find(|s| *s == "$DWGCODEPAGE")
        .and_then(|_| lines.nth(1))
        .unwrap_or("");
    let legacy = match page {
        "ANSI_950" => "big5".to_string(),
        "ANSI_936" => "gbk".to_string(),
        "ANSI_932" => "shift_jis".to_string(),
        "ANSI_949" => "euc-kr".to_string(),
        other => format!("windows-{}", other.trim_start_matches("ANSI_")),
    };
    let encoding = encoding_rs::Encoding::for_label(label.unwrap_or(&legacy).as_bytes())
        .ok_or_else(|| invalid("unknown DXF encoding, supply encoding explicitly"))?;
    let (text, _, bad) = encoding.decode(bytes);
    if bad {
        return Err(invalid("invalid DXF encoding"));
    }
    Ok(text.into_owned())
}

pub(super) fn plain(s: &str) -> String {
    static CODES: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)%%[dpc]|\\U\+[a-f0-9]{4}|\\[ACFHQTW][^;\\]{0,128};|\\S[^;]{1,96};|\\[LOKP~{}\\]|[{}]").unwrap()
    });
    CODES
        .replace_all(s, |cap: &regex::Captures| {
            let code = &cap[0];
            match code.to_ascii_lowercase().as_str() {
                "%%d" => "°".into(),
                "%%p" => "±".into(),
                "%%c" => "⌀".into(),
                "\\p" => "\n".into(),
                "\\~" => " ".into(),
                "\\{" | "\\}" | "\\\\" => code[1..].to_string(),
                _ if code.starts_with("\\U+") => u32::from_str_radix(&code[3..], 16)
                    .ok()
                    .and_then(char::from_u32)
                    .map(|c| c.to_string())
                    .unwrap_or_else(|| code.to_owned()),
                _ if code.starts_with("\\S") => code[2..code.len() - 1].replace(['^', '#'], "/"),
                _ => String::new(),
            }
        })
        .trim()
        .to_owned()
}

pub(super) fn units(code: &str) -> &str {
    match code {
        "0" => "unitless",
        "1" => "in",
        "2" => "ft",
        "4" => "mm",
        "5" => "cm",
        "6" => "m",
        "7" => "km",
        "13" => "micron",
        "14" => "dm",
        _ => "",
    }
}

#[derive(Default)]
struct Drawing {
    section: String,
    layer_off: HashSet<String>,
    layout: String,
    paper: Option<String>,
    record_names: BTreeMap<String, String>,
    layout_names: BTreeMap<String, String>,
    block: Option<String>,
    block_layer: String,
    insert: Option<usize>,
    index: usize,
    skip_insert: bool,
    counts: BTreeMap<String, usize>,
    ended: bool,
}

impl Drawing {
    fn record(&mut self, out: &mut Builder, entity: &str, fields: &[(i32, &str)]) -> Result<()> {
        let get = |key| {
            fields
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, s)| *s)
                .unwrap_or("")
        };
        let number = |key| get(key).parse::<i32>().unwrap_or(0);
        if entity == "SECTION" {
            self.section = get(2).to_owned();
            if self.section == "HEADER" {
                for pair in fields.windows(2) {
                    if pair[0].0 != 9 {
                        continue;
                    }
                    match pair[0].1 {
                        "$INSUNITS" => {
                            out.field("cad_unit_code", pair[1].1);
                            out.field("cad_units", units(pair[1].1));
                        }
                        "$ACADVER" => out.field("cad_version", pair[1].1),
                        _ => (),
                    }
                }
            }
            return Ok(());
        }
        if entity == "ENDSEC" {
            self.section.clear();
            self.block = None;
            self.insert = None;
            return Ok(());
        }
        if entity == "EOF" {
            self.ended = true;
            return Ok(());
        }
        if self.section == "TABLES" && entity == "LAYER" && (number(62) < 0 || number(70) & 1 != 0)
        {
            self.layer_off.insert(get(2).to_ascii_lowercase());
        }
        if self.section == "TABLES" && entity == "BLOCK_RECORD" {
            self.record_names
                .insert(get(5).to_owned(), get(2).to_owned());
        }
        if self.section == "OBJECTS"
            && entity == "LAYOUT"
            && let Some((_, owner)) = fields.iter().rev().find(|(k, _)| *k == 330)
            && let Some(block) = self.record_names.get(*owner)
            && let Some((_, name)) = fields
                .iter()
                .rev()
                .find(|(k, v)| *k == 1 && !v.trim().is_empty())
        {
            self.layout_names.insert(block.clone(), name.to_string());
        }
        if self.section == "BLOCKS" {
            if entity == "BLOCK" {
                self.paper = get(2)
                    .to_ascii_lowercase()
                    .starts_with("*paper_space")
                    .then(|| get(2).to_owned());
                return Ok(());
            }
            if entity == "ENDBLK" {
                self.paper = None;
                return Ok(());
            }
            if self.paper.is_none() {
                return Ok(());
            }
        } else if self.section != "ENTITIES" {
            return Ok(());
        }
        self.index += 1;
        *self.counts.entry(entity.to_string()).or_default() += 1;
        let mut layer = get(8);
        if layer.is_empty() {
            layer = "0"
        }
        if entity != "ATTRIB" {
            self.block = None;
            self.insert = None;
            self.skip_insert = false;
            self.layout = match get(410) {
                "" if self.section == "BLOCKS" => self.paper.as_deref().unwrap_or("Paper"),
                "" if get(67) == "1" => "*Paper_Space",
                "" => "Model",
                other => other,
            }
            .to_string();
        }
        if entity == "INSERT" {
            self.block_layer = layer.to_owned();
        }
        if entity == "ATTRIB"
            && layer == "0"
            && !self.block_layer.is_empty()
            && self.block.is_some()
        {
            layer = &self.block_layer;
        }
        let invisible = get(60) == "1" || self.layer_off.contains(&layer.to_ascii_lowercase());
        if entity == "INSERT" {
            self.block = Some(get(2).to_owned());
            self.insert = Some(self.index);
            self.skip_insert = invisible;
        }
        if invisible || self.skip_insert {
            return Ok(());
        }
        let value = match entity {
            "TEXT" | "TOLERANCE" => plain(get(1)),
            "MTEXT" => plain(
                &fields
                    .iter()
                    .filter(|(k, _)| matches!(k, 1 | 3))
                    .map(|(_, s)| *s)
                    .collect::<String>(),
            ),
            "INSERT" if !get(2).is_empty() => format!("Block {}", get(2)),
            "ATTRIB" if number(70) & 1 == 0 && !get(1).is_empty() => {
                format!("{} = {}", get(2), plain(get(1)))
            }
            "DIMENSION" => {
                let measured = get(42);
                let shown = plain(get(1));
                if shown.is_empty() && measured.is_empty() {
                    return Ok(());
                }
                let label = if measured.is_empty() {
                    shown
                } else if shown.is_empty() || shown == "<>" {
                    format!("raw {measured}")
                } else {
                    format!("{shown} (raw {measured})")
                };
                format!("Dimension {label}")
            }
            _ => return Ok(()),
        };
        if !value.is_empty() {
            out.block(
                &value,
                Kind::Text,
                Source::Cad {
                    entity: entity.into(),
                    handle: (!get(5).is_empty()).then(|| get(5).to_owned()),
                    layout: self.layout.clone(),
                    layer: layer.to_owned(),
                    element: self.index,
                    block: self.block.clone(),
                    insert: self.insert,
                },
                None,
            )?;
        }
        Ok(())
    }
}

pub(super) fn parse(out: &mut Builder, bytes: &[u8], encoding: Option<&str>) -> Result<()> {
    let text = decode(bytes, encoding)?;
    let mut lines = text.lines();
    let mut drawing = Drawing::default();
    let mut fields = vec![];
    let mut entity = "";
    let mut sections = 0;
    while let Some(code) = lines.next() {
        if code.trim().is_empty() {
            continue;
        }
        let code = code
            .trim()
            .parse::<i32>()
            .map_err(|_| invalid("invalid DXF group code"))?;
        let data = lines
            .next()
            .ok_or_else(|| invalid("missing DXF group value"))?;
        if code == 0 {
            drawing.record(out, entity, &fields)?;
            if drawing.ended {
                break;
            }
            fields.clear();
            entity = data.trim();
            if entity == "SECTION" {
                sections += 1;
            }
        } else if matches!(
            code,
            1 | 2 | 3 | 5 | 8 | 9 | 42 | 60 | 62 | 67 | 70 | 330 | 410
        ) || entity == "SECTION" && fields.first() == Some(&(2, "HEADER"))
        {
            if fields.len() >= out.limits.max_cells {
                return Err(Error::Limit("max_cells", out.limits.max_cells));
            }
            fields.push((
                code,
                if matches!(code, 1 | 3) {
                    data
                } else {
                    data.trim()
                },
            ));
        }
    }
    if !drawing.ended {
        drawing.record(out, entity, &fields)?
    }
    for item in &mut out.doc.blocks {
        if let Source::Cad { layout, .. } = &mut item.source
            && let Some(name) = drawing.layout_names.get(layout)
        {
            layout.clone_from(name);
        }
    }
    if sections == 0 {
        return Err(invalid("DXF without sections"));
    }
    if !drawing.ended {
        out.warn("Missing DXF EOF marker.".into());
        out.field("incomplete", true)
    }
    if out.doc.content.is_empty() {
        out.warn("No visible DXF annotations. Geometry was not rendered.".into())
    }
    out.field(
        "cad_entities",
        serde_json::to_value(drawing.counts).map_err(invalid)?,
    );
    out.field(
        "cad_scope",
        "model and paper space annotations, no geometry or external references",
    );
    Ok(())
}
