//! Slide shapes in the order the file declares.
//!
//! The shared reader sorts shapes by their upper left corner. That order cuts
//! through columns, parts a label from its value and puts every shape which
//! inherits its place from the layout last. The shape tree is the order that
//! PowerPoint lists as reading order and hands to screen readers. Without
//! positions the reader's stable sort keeps it. A drawing that was taken apart
//! into text boxes may list them from the bottom up; its positions stay.
use super::package::{self, Edits, Package};
use super::xml::Tags;
use crate::visibility::truth;
use doctwill_core::{Error, Result, invalid};
use memchr::memmem;
use quick_xml::{
    Reader,
    escape::escape,
    events::{BytesStart, Event},
};
use roxmltree::Node;
use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Read},
    ops::Range,
};

/// A slide that does not show and holds nothing.
pub(super) const EMPTY: &str = concat!(
    r#"<p:sld xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" show="0">"#,
    "<p:cSld><p:spTree/></p:cSld></p:sld>"
);
/// Bytes on each side of an equals sign in which the name and the value of a flag stand.
const NEAR: usize = 64;

/// What the slides of a presentation hide.
#[derive(Default)]
pub(super) struct Concealed {
    /// Shapes hidden on slides that show, and those of them that hold a picture.
    pub shapes: usize,
    pub pictures: usize,
    /// A slide counts as hidden because the file does not say clearly what shows.
    pub guessed: bool,
}

/// Prepare every slide part, keeping only the ones needing a change.
/// `skipped` gets a warning for each slide too large to read, and for each one
/// that counts as hidden because nobody can tell what of it shows.
pub(super) fn arrange(
    package: &mut Package<'_>,
    skipped: &mut Vec<String>,
    hidden: &mut Concealed,
    media: &mut crate::media_files::Inventory,
    limits: &doctwill_core::Limits,
) -> Result<HashMap<String, String>> {
    let names: Vec<String> = package
        .file_names()
        .filter_map(|name| name.ok())
        .filter(|name| {
            name.ends_with(".xml")
                && (name.starts_with("ppt/slides/")
                    || name.starts_with("ppt/diagrams/")
                    || name.starts_with("ppt/notesSlides/"))
        })
        .map(|name| name.into_owned())
        .collect();
    let mut parts = HashMap::new();
    for name in names {
        let diagram = name.starts_with("ppt/diagrams/");
        let xml = match package::text(package, &name) {
            Err(error @ Error::Limit(..)) => {
                let step = if diagram {
                    "Line breaks"
                } else {
                    "Shape order"
                };
                skipped.push(format!("{step} of {name} skipped: {error}"));
                None
            }
            xml => xml?,
        };
        if !name.starts_with("ppt/slides/") && !diagram {
            if let Some(mut text) = xml {
                let mut changed = false;
                if let Some(updated) = super::names::canonical(&text) {
                    text = updated;
                    changed = true;
                }
                if let Some(updated) = enrich_slide_xml(&text, limits)? {
                    text = updated;
                    changed = true;
                }
                if changed {
                    parts.insert(name, text);
                }
            }
            continue;
        }
        if diagram {
            if let Some(text) = xml
                && let Some(updated) = prepare_diagram(&text, limits, false)?
            {
                parts.insert(name, updated);
            }
            continue;
        }
        if let Some(text) = &xml {
            media.slide(package, limits, &name, text);
        }
        if let Some(text) = xml {
            let needs_enrich = has_enrichment_candidate(&text);
            let backup = needs_enrich.then(|| text.clone());
            if let Ok(updated) = prepare(text, &name, skipped, hidden) {
                let mut changed = updated.is_some();
                let mut body = updated.or(backup);
                if let Some(ref current) = body
                    && let Some(enriched) = enrich_slide_xml(current, limits)?
                {
                    body = Some(enriched);
                    changed = true;
                }
                if changed && let Some(body) = body {
                    parts.insert(name, body);
                }
                continue;
            }
        }
        // A slide that cannot be followed stays as stored, for the shared reader to judge. That
        // one would tell what the slide hides.
        if conceals(package.by_name(&name).map_err(invalid)?)? {
            skipped.push(format!(
                "Left out {name}: it hides something, and cannot be read far enough to tell what."
            ));
            hidden.guessed = true;
            parts.insert(name, EMPTY.into());
        }
    }
    Ok(parts)
}

/// Prepare a SmartArt data part (`word/diagrams/data*.xml` or `ppt/diagrams/data*.xml`):
/// reorder `<dgm:pt>` points into `<dgm:cxnLst>` `parOf` reading order, separate runs
/// across `<a:br/>` line breaks, apply slide XML enrichment (math, tabs, fields), and
/// for Word SmartArt flatten each `<a:p>` into its own `<dgm:t>` because
/// `office_oxide::docx::diagram_text_lines` matches `<dgm:t>` with `trim_text(true)`
/// and would otherwise glue runs and paragraphs together.
pub(super) fn prepare_diagram(
    xml: &str,
    limits: &doctwill_core::Limits,
    word: bool,
) -> Result<Option<String>> {
    let mut text = None;
    if let Some(updated) = diagram_order(xml) {
        text = Some(updated);
    }
    let current = text.as_deref().unwrap_or(xml);
    if !word && let Some(updated) = diagram_breaks(current) {
        text = Some(updated);
    }
    let current = text.as_deref().unwrap_or(xml);
    if let Some(updated) = enrich_slide_xml(current, limits)? {
        text = Some(updated);
    }
    if word {
        let current = text.as_deref().unwrap_or(xml);
        if let Some(updated) = flatten_word_diagram_text(current) {
            text = Some(updated);
        }
    }
    Ok(text)
}

/// Flatten each `<dgm:t>` in a Word SmartArt data part into one `<dgm:t>` per
/// non-empty `<a:p>` paragraph with exact run spacing, `<a:br/>` -> space, and
/// `<a:tab/>` -> tab preserved before `office_oxide::docx::diagram_text_lines`
/// runs with `trim_text(true)`.
fn flatten_word_diagram_text(xml: &str) -> Option<String> {
    let doc = crate::tree::parse(xml).ok()?;
    let root = doc.root_element();
    if root.tag_name().name() != "dataModel" {
        return None;
    }
    let mut edits = Edits::new();
    for node in root.descendants().filter(Node::is_element) {
        if node.tag_name().name() != "t"
            || !node
                .parent_element()
                .is_some_and(|p| p.tag_name().name() == "pt")
        {
            continue;
        }
        let mut paras: Vec<String> = Vec::new();
        for p in node
            .children()
            .filter(|n| n.is_element() && n.tag_name().name() == "p")
        {
            let mut line = String::new();
            for ch in p.children().filter(Node::is_element) {
                match ch.tag_name().name() {
                    "r" | "fld" => {
                        for item in ch.children().filter(Node::is_element) {
                            match item.tag_name().name() {
                                "t" => line.push_str(item.text().unwrap_or_default()),
                                "tab" => line.push('\t'),
                                "br" => line.push(' '),
                                _ => {}
                            }
                        }
                    }
                    "br" if !line.is_empty() && !line.ends_with([' ', '\t']) => line.push(' '),
                    "tab" => line.push('\t'),
                    _ => {}
                }
            }
            let trimmed = line.trim();
            if !trimmed.is_empty() {
                paras.push(trimmed.to_owned());
            }
        }
        if paras.is_empty() {
            continue;
        }
        let pfx = package::prefix(node);
        let mut replacement = String::new();
        for para in &paras {
            replacement.push('<');
            replacement.push_str(&pfx);
            replacement.push_str("t>");
            replacement.push_str(&escape(para));
            replacement.push_str("</");
            replacement.push_str(&pfx);
            replacement.push_str("t>");
        }
        edits.push((node.range(), replacement));
    }
    (!edits.is_empty()).then(|| package::splice(xml, edits))
}

/// Reorder `<dgm:pt>` elements inside `<dgm:ptLst>` into depth-first pre-order
/// following `<dgm:cxnLst>` `parOf` parent-child connections sorted by `srcOrd`
/// (ECMA-376 Part 1 §21.4.3). Pure permutation of existing point slices: never
/// grows the XML and never drops any point.
fn diagram_order(xml: &str) -> Option<String> {
    if memmem::find(xml.as_bytes(), b"cxnLst").is_none()
        || memmem::find(xml.as_bytes(), b"ptLst").is_none()
    {
        return None;
    }
    let doc = crate::tree::parse(xml).ok()?;
    let root = doc.root_element();
    if root.tag_name().name() != "dataModel" {
        return None;
    }
    let pt_lst = root
        .children()
        .find(|n| n.is_element() && n.tag_name().name() == "ptLst")?;
    let cxn_lst = root
        .children()
        .find(|n| n.is_element() && n.tag_name().name() == "cxnLst")?;
    let mut pts = Vec::new();
    for ch in pt_lst.children().filter(Node::is_element) {
        if ch.tag_name().name() != "pt" {
            return None;
        }
        pts.push(ch);
    }
    if pts.len() < 2 {
        return None;
    }
    let mut by_id: HashMap<&str, usize> = HashMap::with_capacity(pts.len());
    for (i, pt) in pts.iter().enumerate() {
        if let Some(id) = pt.attribute("modelId") {
            by_id.entry(id).or_insert(i);
        }
    }
    let mut children: HashMap<usize, Vec<(u32, usize, usize)>> = HashMap::new();
    let mut has_parent = vec![false; pts.len()];
    for (cxn_idx, cxn) in cxn_lst
        .children()
        .filter(|n| n.is_element() && n.tag_name().name() == "cxn")
        .enumerate()
    {
        if !matches!(cxn.attribute("type"), None | Some("parOf")) {
            continue;
        }
        let (Some(src), Some(dest)) = (cxn.attribute("srcId"), cxn.attribute("destId")) else {
            continue;
        };
        let (Some(&s), Some(&d)) = (by_id.get(src), by_id.get(dest)) else {
            continue;
        };
        let ord = cxn
            .attribute("srcOrd")
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(0);
        children.entry(s).or_default().push((ord, cxn_idx, d));
        has_parent[d] = true;
    }
    if children.is_empty() {
        return None;
    }
    for kids in children.values_mut() {
        kids.sort_unstable_by_key(|&(ord, cxn_idx, _)| (ord, cxn_idx));
    }
    let mut visited = vec![false; pts.len()];
    let mut order = Vec::with_capacity(pts.len());
    let dfs = |start: usize, visited: &mut [bool], order: &mut Vec<usize>| {
        let mut stack = vec![start];
        while let Some(u) = stack.pop() {
            if visited[u] {
                continue;
            }
            visited[u] = true;
            order.push(u);
            if let Some(kids) = children.get(&u) {
                for &(_, _, v) in kids.iter().rev() {
                    if !visited[v] {
                        stack.push(v);
                    }
                }
            }
        }
    };
    for (i, pt) in pts.iter().enumerate() {
        if pt.attribute("type") == Some("doc") && !visited[i] {
            dfs(i, &mut visited, &mut order);
        }
    }
    for i in 0..pts.len() {
        if !visited[i] && !has_parent[i] {
            dfs(i, &mut visited, &mut order);
        }
    }
    for i in 0..pts.len() {
        if !visited[i] {
            dfs(i, &mut visited, &mut order);
        }
    }
    if order.iter().enumerate().all(|(pos, &idx)| pos == idx) {
        return None;
    }
    let span_start = pts[0].range().start;
    let span_end = pts[pts.len() - 1].range().end;
    let mut out = String::with_capacity(xml.len());
    out.push_str(&xml[..span_start]);
    for idx in order {
        out.push_str(&xml[pts[idx].range()]);
    }
    out.push_str(&xml[span_end..]);
    Some(out)
}

/// A SmartArt point is a DrawingML text body. The shared reader joins all
/// its runs within a paragraph, including runs separated by an explicit
/// line break. Put the separating space in the next run of that paragraph.
fn diagram_breaks(xml: &str) -> Option<String> {
    if !xml.contains("br") {
        return None;
    }
    let mut reader = Tags::new(xml, true);
    let mut out = String::new();
    let mut from = 0;
    let mut space = false;
    let mut root = true;
    loop {
        match reader.read_event().ok()? {
            Event::Start(tag) | Event::Empty(tag) if root => {
                if tag.local_name().as_ref() != "dataModel" {
                    return None;
                }
                root = false;
            }
            Event::Start(tag) if space && tag.local_name().as_ref() == "t" => {
                let at = reader.buffer_position() as usize;
                out.push_str(&xml[from..at]);
                out.push(' ');
                from = at;
                space = false;
            }
            Event::Start(tag) | Event::Empty(tag) if tag.local_name().as_ref() == "br" => {
                space = true;
            }
            Event::End(tag) if tag.local_name().as_ref() == "p" => space = false,
            Event::Eof => return (from != 0).then(|| out + &xml[from..]),
            _ => {}
        }
    }
}

/// The slide as the shared reader should see it, or `None` when nothing changes.
fn prepare(
    mut xml: String,
    name: &str,
    skipped: &mut Vec<String>,
    hidden: &mut Concealed,
) -> quick_xml::Result<Option<String>> {
    let loose = package::ampersands(&xml);
    let mut renamed = loose.is_some();
    xml = loose.unwrap_or(xml);
    let normal = super::names::canonical(&xml);
    renamed |= normal.is_some();
    xml = normal.unwrap_or(xml);
    if let Some(whole) = package::closed(&xml) {
        xml = whole;
        renamed = true;
    }
    let quiet = quiet(&xml);
    if let Some((root, tag, _)) = &quiet {
        xml.replace_range(root.clone(), tag);
    }
    let updated = slide(&xml, hidden)?;
    if quiet.as_ref().is_some_and(|(_, _, guessed)| *guessed) {
        skipped.push(format!(
            "Left out {name}: it does not say clearly whether it shows."
        ));
        hidden.guessed = true;
    }
    Ok(updated.or((renamed || quiet.is_some()).then_some(xml)))
}

const DRAWING_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const DRAWING_STRICT_NS: &str = "http://purl.oclc.org/ooxml/drawingml/main";
const SLIDE_NS: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
const SLIDE_STRICT_NS: &str = "http://purl.oclc.org/ooxml/presentationml/main";

fn drawing_node(node: Node<'_, '_>) -> bool {
    matches!(
        node.tag_name().namespace(),
        Some(DRAWING_NS | DRAWING_STRICT_NS)
    )
}

fn slide_node(node: Node<'_, '_>) -> bool {
    matches!(
        node.tag_name().namespace(),
        Some(SLIDE_NS | SLIDE_STRICT_NS)
    )
}

fn has_enrichment_candidate(xml: &str) -> bool {
    let bytes = xml.as_bytes();
    memmem::find(bytes, b"oMath").is_some()
        || memmem::find(bytes, b"hlinkClick").is_some()
        || super::containers::has_element_tag(xml, b"decorative")
        || memmem::find(bytes, b":tab/").is_some()
        || memmem::find(bytes, b":tab>").is_some()
        || memmem::find(bytes, b"<tab/").is_some()
        || memmem::find(bytes, b"<tab>").is_some()
}

fn hlink_self_closing(hlink: Node<'_, '_>, xml: &str) -> Option<String> {
    let rid = hlink
        .attributes()
        .find(|a| a.name() == "id")
        .map(|a| a.value())?;
    if rid.is_empty() {
        return None;
    }
    if hlink
        .attribute("action")
        .is_some_and(|a| a.to_ascii_lowercase().starts_with("ppaction://"))
    {
        return None;
    }
    let raw = xml.get(hlink.range())?;
    let open_end = raw.find('>')?;
    if raw[..open_end].ends_with('/') {
        Some(raw[..=open_end].to_owned())
    } else {
        Some(format!("{}/>", &raw[..open_end]))
    }
}

fn shape_hlink_tag(sp: Node<'_, '_>, xml: &str) -> Option<String> {
    let nv = sp
        .children()
        .find(|n| n.is_element() && slide_node(*n) && n.tag_name().name() == "nvSpPr")?;
    let cnv = nv
        .children()
        .find(|n| n.is_element() && slide_node(*n) && n.tag_name().name() == "cNvPr")?;
    let hlink = cnv
        .children()
        .find(|n| n.is_element() && drawing_node(*n) && n.tag_name().name() == "hlinkClick")?;
    hlink_self_closing(hlink, xml)
}

fn math_run_hidden(run: Node<'_, '_>) -> bool {
    run.children()
        .filter(|c| c.is_element() && c.tag_name().name() == "rPr")
        .flat_map(|rpr| rpr.children())
        .any(|p| {
            p.is_element()
                && p.tag_name().name() == "vanish"
                && p.attribute("val")
                    .or_else(|| {
                        p.attributes()
                            .find(|a| a.name() == "val")
                            .map(|a| a.value())
                    })
                    .is_none_or(|v| truth(v) != Some(false))
        })
}

/// Format OMML equations (`<a14:m><m:oMathPara>`/`<m:oMath>`), preserve inline `<a:tab/>`
/// elements inside DrawingML paragraphs, and propagate shape-level `<p:cNvPr><a:hlinkClick>`
/// hyperlinks to text runs inside `<p:sp>` that lack their own run-level hyperlink.
fn enrich_slide_xml(xml: &str, limits: &doctwill_core::Limits) -> Result<Option<String>> {
    if !has_enrichment_candidate(xml) {
        return Ok(None);
    }
    let doc = match crate::tree::parse(xml) {
        Ok(doc) => doc,
        Err(error @ Error::Limit(..)) => return Err(error),
        Err(_) => return Ok(None),
    };
    let mut edits = Edits::new();
    let mut through = 0usize;
    let mut extra = 0usize;
    let mut charge = |added: usize| -> Result<()> {
        extra = extra.saturating_add(added);
        if xml.len().saturating_add(extra) > limits.max_archive_bytes {
            return Err(Error::Limit("max_archive_bytes", limits.max_archive_bytes));
        }
        Ok(())
    };

    for node in doc.descendants().filter(Node::is_element) {
        if node.range().start < through {
            continue;
        }
        let name = node.tag_name().name();
        if name == "cNvPr" && super::containers::is_decorative_props(node) {
            super::containers::blank_description_attrs(node, &mut edits);
            continue;
        }
        if matches!(name, "oMathPara" | "oMath") && super::math::is_math(node) {
            let Some(para) = node
                .ancestors()
                .skip(1)
                .find(|n| drawing_node(*n) && n.tag_name().name() == "p")
            else {
                continue;
            };
            let prefix = package::prefix(para);
            let target = node
                .parent_element()
                .filter(|p| {
                    p.tag_name().name() == "m"
                        && p.children()
                            .filter(Node::is_element)
                            .all(|c| super::math::is_math(c))
                })
                .unwrap_or(node);
            let formatted = if target == node {
                super::math::format(node, &math_run_hidden)
            } else {
                let parts: Vec<String> = target
                    .children()
                    .filter(|c| c.is_element() && super::math::is_math(*c))
                    .map(|c| super::math::format(c, &math_run_hidden))
                    .filter(|s| !s.is_empty())
                    .collect();
                parts.join(" ")
            };
            let replacement = if formatted.is_empty() {
                String::new()
            } else {
                format!(
                    "<{prefix}r><{prefix}t>{}</{prefix}t></{prefix}r>",
                    escape(&formatted)
                )
            };
            charge(replacement.len().saturating_sub(target.range().len()))?;
            through = target.range().end;
            edits.push((target.range(), replacement));
        } else if name == "tab"
            && drawing_node(node)
            && node
                .parent_element()
                .is_some_and(|p| drawing_node(p) && p.tag_name().name() == "p")
        {
            let prefix = package::prefix(node);
            let replacement = format!(
                "<{prefix}r><{prefix}t xml:space=\"preserve\">&#x9;</{prefix}t></{prefix}r>"
            );
            charge(replacement.len().saturating_sub(node.range().len()))?;
            through = node.range().end;
            edits.push((node.range(), replacement));
        } else if name == "fld"
            && drawing_node(node)
            && !node
                .attribute("type")
                .is_some_and(|t| t.eq_ignore_ascii_case("slidenum"))
            && let Some(t_node) = node
                .children()
                .find(|c| c.is_element() && drawing_node(*c) && c.tag_name().name() == "t")
            && !t_node.text().unwrap_or_default().is_empty()
        {
            let rpr = node
                .children()
                .find(|c| c.is_element() && drawing_node(*c) && c.tag_name().name() == "rPr");
            let own_hlink = rpr.and_then(|r| {
                r.children().find(|c| {
                    c.is_element() && drawing_node(*c) && c.tag_name().name() == "hlinkClick"
                })
            });
            let own_external = own_hlink.is_some_and(|h| {
                !h.attribute("action")
                    .is_some_and(|a| a.starts_with("ppaction://"))
                    && h.attributes()
                        .find(|a| a.name() == "id")
                        .is_some_and(|a| !a.value().is_empty())
            });
            let inherited = if own_hlink.is_none() {
                node.ancestors()
                    .skip(1)
                    .find(|a| a.is_element() && slide_node(*a) && a.tag_name().name() == "sp")
                    .and_then(|sp| shape_hlink_tag(sp, xml))
            } else {
                None
            };
            if own_external || inherited.is_some() {
                let prefix = package::prefix(node);
                let rpr_xml = match (rpr, inherited) {
                    (Some(r), None) => xml[r.range()].to_owned(),
                    (Some(r), Some(hlink_tag)) => {
                        let slice = &xml[r.range()];
                        if let Some(open) = slice.strip_suffix("/>") {
                            let qname = slice[1..]
                                .split(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>')
                                .next()
                                .unwrap_or("a:rPr");
                            format!("{open}>{hlink_tag}</{qname}>")
                        } else if let Some(close_rel) = slice.rfind("</") {
                            format!("{}{hlink_tag}{}", &slice[..close_rel], &slice[close_rel..])
                        } else {
                            slice.to_owned()
                        }
                    }
                    (None, Some(hlink_tag)) => format!("<{prefix}rPr>{hlink_tag}</{prefix}rPr>"),
                    (None, None) => String::new(),
                };
                let replacement =
                    format!("<{prefix}r>{rpr_xml}{}</{prefix}r>", &xml[t_node.range()]);
                charge(replacement.len().saturating_sub(node.range().len()))?;
                through = node.range().end;
                edits.push((node.range(), replacement));
            }
        } else if name == "sp"
            && slide_node(node)
            && let Some(hlink_tag) = shape_hlink_tag(node, xml)
            && let Some(tx_body) = node
                .children()
                .find(|c| c.is_element() && slide_node(*c) && c.tag_name().name() == "txBody")
        {
            for run in tx_body
                .descendants()
                .filter(|n| n.is_element() && drawing_node(*n) && n.tag_name().name() == "r")
            {
                let has_text = run
                    .children()
                    .any(|c| c.is_element() && drawing_node(c) && c.tag_name().name() == "t");
                if !has_text {
                    continue;
                }
                if let Some(rpr) = run
                    .children()
                    .find(|c| c.is_element() && drawing_node(*c) && c.tag_name().name() == "rPr")
                {
                    let has_own_link = rpr.children().any(|c| {
                        c.is_element() && drawing_node(c) && c.tag_name().name() == "hlinkClick"
                    });
                    if has_own_link {
                        continue;
                    }
                    let slice = &xml[rpr.range()];
                    if let Some(open) = slice.strip_suffix("/>") {
                        let qname = slice[1..]
                            .split(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>')
                            .next()
                            .unwrap_or("a:rPr");
                        let replacement = format!("{open}>{hlink_tag}</{qname}>");
                        charge(replacement.len().saturating_sub(slice.len()))?;
                        edits.push((rpr.range(), replacement));
                    } else if let Some(close_rel) = slice.rfind("</") {
                        let at = rpr.range().start + close_rel;
                        charge(hlink_tag.len())?;
                        edits.push((at..at, hlink_tag.clone()));
                    }
                } else {
                    let slice = &xml[run.range()];
                    if !slice.ends_with("/>")
                        && let Some(open_end) = slice.find('>')
                    {
                        let prefix = package::prefix(run);
                        let at = run.range().start + open_end + 1;
                        let insertion = format!("<{prefix}rPr>{hlink_tag}</{prefix}rPr>");
                        charge(insertion.len())?;
                        edits.push((at..at, insertion));
                    }
                }
            }
        }
    }
    Ok((!edits.is_empty()).then(|| package::splice(xml, edits)))
}

/// Whether a slide says that it or a shape on it does not show. This looks at the bytes alone, so
/// that neither the size of the part nor its encoding or damage keeps it from an answer.
fn conceals(part: impl Read) -> Result<bool> {
    let mut part = BufReader::new(part);
    let mut near = Vec::new();
    loop {
        let next = part.fill_buf()?;
        let (read, last) = (next.len(), next.is_empty());
        // UTF-16 puts a zero beside each character of the markup.
        near.extend(next.iter().filter(|byte| **byte != 0));
        part.consume(read);
        let until = near.len().saturating_sub(if last { 0 } else { NEAR });
        let mut signs = near[..until].iter().enumerate();
        if signs.any(|(at, byte)| *byte == b'=' && hides(&near, at)) {
            return Ok(true);
        }
        if last {
            return Ok(false);
        }
        near.drain(..until.saturating_sub(NEAR));
    }
}

/// Whether the attribute around this equals sign hides what it stands on.
fn hides(markup: &[u8], at: usize) -> bool {
    let name = markup[at.saturating_sub(NEAR)..at].trim_ascii_end();
    let is = |word: &[u8]| {
        let before = name.strip_suffix(word).and_then(<[u8]>::last);
        before.is_some_and(u8::is_ascii_whitespace)
    };
    let slide = is(b"show");
    if !slide && !is(b"hidden") {
        return false;
    }
    let value = markup[at + 1..markup.len().min(at + NEAR)].trim_ascii_start();
    let value = match value {
        [quote, rest @ ..] => rest.split(|byte| byte == quote).next(),
        [] => None,
    };
    truth(&String::from_utf8_lossy(value.unwrap_or_default())) != Some(slide)
}

/// The root of a slide that does not show and says so in a way the shared reader does not know,
/// written in one that it knows. A value that is no truth value counts as hidden, and the last
/// part tells about it.
fn quiet(xml: &str) -> Option<(Range<usize>, String, bool)> {
    let mut reader = Reader::from_str(xml);
    loop {
        let start = reader.buffer_position() as usize;
        let (tag, end) = match reader.read_event().ok()? {
            Event::Start(tag) => (tag, ">"),
            Event::Empty(tag) => (tag, "/>"),
            Event::Eof => return None,
            _ => continue,
        };
        let mut attributes = tag.attributes().flatten();
        let show = attributes.find(|a| a.key.as_ref() == "show")?;
        let says = truth(&show.value);
        if says == Some(true) || matches!(&*show.value, "0" | "false") {
            return None;
        }
        let mut own = BytesStart::new(tag.name().as_ref().to_owned());
        let others = tag.attributes().flatten();
        own.extend_attributes(others.filter(|a| a.key.as_ref() != "show"));
        own.push_attribute(("show", "0"));
        let root = start..reader.buffer_position() as usize;
        return Some((root, format!("<{}{end}", &*own), says.is_none()));
    }
}

/// A shape that can hold text.
struct Shape {
    /// Where its parent begins: the shapes of one group share it.
    parent: usize,
    /// Where it says that it is a title.
    title: Option<Range<usize>>,
    filled: bool,
    /// The left, top, width and height that it sets itself.
    place: Option<[i64; 4]>,
    /// How far its own frame is read: `spPr`, then `xfrm` in it, and the corner and size.
    frame: Frame,
}

#[derive(Default)]
struct Frame {
    properties: Option<usize>,
    transform: Option<usize>,
    corner: Option<Option<[i64; 2]>>,
    size: Option<Option<[i64; 2]>>,
}

/// What an open element of the shape tree is to this pass.
enum Role {
    Other,
    /// A shape, with the lengths of the findings when it began, so that they can
    /// be taken back when it turns out to be hidden.
    Shape {
        hidden: Option<bool>,
        parent_shape: Option<usize>,
        undo: [usize; 6],
        /// How many pictures the slide had before it.
        blips: usize,
    },
    /// A child of a shape whose name begins with `nv`.
    Names,
    Transform,
    Title,
    Text(bool),
}

struct Open {
    start: usize,
    role: Role,
}

/// The findings of one slide.
#[derive(Default)]
struct Slide {
    /// The innermost shape if it is a text shape. A group or picture
    /// suspends the outer shape just as a nested text shape does.
    current: Option<usize>,
    edits: Edits,
    positions: Edits,
    shapes: Vec<Shape>,
    count: usize,
    /// Hidden shapes, a group with all in it counting once.
    hidden: usize,
    /// Hidden shapes that hold a picture, counted as above.
    pictures: usize,
    /// The pictures met so far.
    blips: usize,
}

impl Slide {
    fn lengths(&self) -> [usize; 6] {
        let Self {
            current: _,
            edits,
            positions,
            shapes,
            count,
            hidden,
            pictures,
            blips: _,
        } = self;
        [
            edits.len(),
            positions.len(),
            shapes.len(),
            *count,
            *hidden,
            *pictures,
        ]
    }

    fn undo(&mut self, [edits, positions, shapes, count, hidden, pictures]: [usize; 6]) {
        self.edits.truncate(edits);
        self.positions.truncate(positions);
        self.shapes.truncate(shapes);
        self.count = count;
        self.hidden = hidden;
        self.pictures = pictures;
    }
}

/// A layout or a master without the shapes that it hides and that hold words, or `None` when it hides
/// none. The shared reader takes the words of its other shapes, which stand on every slide, and
/// nothing else of it. `lost` is set when it hides something and cannot be read far enough to tell
/// what. Then nothing of it is left.
pub(super) fn visible(
    package: &mut Package<'_>,
    name: &str,
    xml: Option<&str>,
    lost: &mut bool,
) -> Option<String> {
    let hides = match xml {
        Some(xml) if !xml.contains("hidden") => false,
        Some(xml) => match scan(xml) {
            Ok((found, _)) => {
                let mut edits = found.edits;
                edits.retain(|(range, _)| worded(&xml[range.clone()]));
                return (!edits.is_empty()).then(|| package::splice(xml, edits));
            }
            Err(_) => conceals(xml.as_bytes()).unwrap_or(true),
        },
        None => conceals(package.by_name(name).ok()?).unwrap_or(true),
    };
    *lost |= hides;
    hides.then(|| EMPTY.to_owned())
}

/// Whether a piece of a tree of shapes holds a shape with words that is no placeholder. The shared
/// reader takes the words of such shapes from a layout or a master, and nothing else of them: a
/// placeholder there only prompts for the words of a slide.
fn worded(piece: &str) -> bool {
    let mut reader = Tags::new(piece, false);
    // For each open shape: whether it is a placeholder, and whether it has words.
    let mut shapes: Vec<(bool, bool)> = Vec::new();
    let mut text = false;
    loop {
        match reader.read_event() {
            Ok(Event::Start(tag)) | Ok(Event::Empty(tag)) => match tag.local_name().as_ref() {
                "sp" => shapes.push((false, false)),
                "ph" => shapes
                    .last_mut()
                    .into_iter()
                    .for_each(|shape| shape.0 = true),
                "t" => text = true,
                _ => {}
            },
            Ok(Event::Text(words)) if text && !words.trim().is_empty() => {
                shapes
                    .last_mut()
                    .into_iter()
                    .for_each(|shape| shape.1 = true);
            }
            Ok(Event::End(tag)) => match tag.local_name().as_ref() {
                "t" => text = false,
                "sp" if shapes.pop().is_some_and(|(ph, words)| words && !ph) => return true,
                _ => {}
            },
            Ok(Event::Eof) => return false,
            // What cannot be read could hold words.
            Err(_) => return true,
            Ok(_) => {}
        }
    }
}

/// The slide with its shapes in order, or `None` when nothing changes. The
/// shapes that it hides are added to `hidden` if the slide itself shows.
fn slide(xml: &str, hidden: &mut Concealed) -> quick_xml::Result<Option<String>> {
    let (found, shows) = scan(xml)?;
    let Slide {
        mut edits,
        mut positions,
        shapes,
        count,
        hidden: concealed,
        pictures,
        ..
    } = found;
    if shows {
        hidden.shapes += concealed;
        hidden.pictures += pictures;
    }
    // The reader takes one title per slide and drops the text of every other
    // title placeholder. Those become plain text in their place.
    let mut titled = false;
    for shape in &shapes {
        if let Some(title) = &shape.title {
            if titled || !shape.filled {
                edits.push((title.clone(), String::new()));
            }
            titled |= shape.filled;
        }
    }
    if count > 1 && !upward(&shapes) {
        edits.append(&mut positions);
    }
    Ok((!edits.is_empty()).then(|| package::splice(xml, edits)))
}

/// What a tree of shapes holds, with the edits that take out its hidden shapes, and whether the
/// slide itself shows.
fn scan(xml: &str) -> quick_xml::Result<(Slide, bool)> {
    // The slide is read as a stream: a tree of a large part would take many
    // times its size.
    let mut reader = Tags::new(xml, true);
    let mut found = Slide::default();
    let mut open: Vec<Open> = Vec::new();
    let mut tree = None;
    let mut shows = true;
    loop {
        let start = reader.buffer_position() as usize;
        let event = reader.read_event()?;
        let end = reader.buffer_position() as usize;
        match event {
            Event::Eof => break,
            // The shared reader takes the last one.
            Event::Start(ref tag) | Event::Empty(ref tag)
                if tree == Some(false) && tag.local_name().as_ref() == "spTree" =>
            {
                return Err(odd());
            }
            Event::Start(ref tag) | Event::Empty(ref tag) if tree.is_none() => {
                if tag.local_name().as_ref() == "sld" {
                    let show = tag.try_get_attribute("show").ok().flatten();
                    shows = !show.is_some_and(|a| matches!(a.value.as_ref(), "0" | "false"));
                }
                if tag.local_name().as_ref() == "spTree" {
                    tree = Some(matches!(event, Event::Start(_)));
                    if tree == Some(true) {
                        open.push(Open {
                            start,
                            role: Role::Other,
                        });
                    }
                }
            }
            _ if tree != Some(true) || open.is_empty() => {}
            Event::Start(ref tag) | Event::Empty(ref tag) => {
                let role = begin(&mut found, &mut open, tag, start);
                open.push(Open { start, role });
                if matches!(event, Event::Empty(_)) {
                    close(&mut found, &mut open, end);
                }
            }
            Event::End(_) => {
                close(&mut found, &mut open, end);
                if open.is_empty() {
                    tree = Some(false);
                }
            }
            Event::Text(text) => shown(&mut open, !text.trim().is_empty()),
            Event::CData(text) => shown(&mut open, !text.trim().is_empty()),
            Event::GeneralRef(name) => {
                let character = name.resolve_char_ref()?;
                shown(&mut open, character.is_none_or(|c| !c.is_whitespace()));
            }
            _ => {}
        }
    }
    // An unclosed tree is malformed.
    if tree.is_none() || !open.is_empty() {
        return Err(odd());
    }
    Ok((found, shows))
}

/// A slide without one whole tree of shapes.
fn odd() -> quick_xml::Error {
    quick_xml::errors::IllFormedError::MissingEndTag("spTree".into()).into()
}

/// Note what a new element of the shape tree is.
fn begin(found: &mut Slide, open: &mut [Open], tag: &BytesStart<'_>, start: usize) -> Role {
    let name = tag.local_name();
    let name = name.as_ref();
    let parent = open.len() - 1;
    let attribute = |key: &str| {
        let mut attributes = tag.attributes();
        attributes.with_checks(false);
        let found = attributes.flatten().find(|a| a.key.as_ref() == key)?;
        let value = quick_xml::escape::unescape(&found.value);
        Some(
            value
                .unwrap_or(std::borrow::Cow::Borrowed(&found.value))
                .into_owned(),
        )
    };
    let sp = found.current;
    let role = match name {
        "sp" | "pic" | "graphicFrame" | "grpSp" | "cxnSp" => {
            let undo = found.lengths();
            found.count += usize::from(matches!(name, "sp" | "pic" | "graphicFrame"));
            found.current = (name == "sp").then(|| {
                found.shapes.push(Shape {
                    parent: open[parent].start,
                    title: None,
                    filled: false,
                    place: None,
                    frame: Frame::default(),
                });
                found.shapes.len() - 1
            });
            Role::Shape {
                hidden: None,
                parent_shape: sp,
                undo,
                blips: found.blips,
            }
        }
        _ if name.starts_with("nv") && matches!(open[parent].role, Role::Shape { .. }) => {
            Role::Names
        }
        "cNvPr" if matches!(open[parent].role, Role::Names) => {
            // The eye icon of the Selection Pane. A hidden shape is not on the slide.
            if let Some(Open {
                role: Role::Shape { hidden, .. },
                ..
            }) = open.get_mut(parent.wrapping_sub(1))
                && hidden.is_none()
            {
                let value = attribute("hidden");
                *hidden = Some(value.as_deref().is_some_and(crate::visibility::flagged));
            }
            Role::Other
        }
        "blip" => {
            found.blips += 1;
            Role::Other
        }
        "xfrm" => Role::Transform,
        "ph" if matches!(attribute("type").as_deref(), Some("title" | "ctrTitle")) => Role::Title,
        "t" => Role::Text(false),
        _ => Role::Other,
    };
    // The frame that a shape sets itself: the first `xfrm` of its first `spPr`.
    if let Some(index) = sp {
        let shape = &mut found.shapes[index];
        let frame = &mut shape.frame;
        let at = open[parent].start;
        let direct = matches!(open[parent].role, Role::Shape { .. });
        let number = |key: &str| {
            let value = attribute(key)?;
            // The format limits a coordinate to far less than this.
            value.parse().ok().map(|n: i32| i64::from(n))
        };
        match name {
            "spPr" if direct && frame.properties.is_none() => frame.properties = Some(start),
            "xfrm" if frame.properties == Some(at) && frame.transform.is_none() => {
                frame.transform = Some(start);
            }
            "off" if frame.transform == Some(at) && frame.corner.is_none() => {
                frame.corner = Some(number("x").zip(number("y")).map(|(x, y)| [x, y]));
            }
            "ext" if frame.transform == Some(at) && frame.size.is_none() => {
                frame.size = Some(number("cx").zip(number("cy")).map(|(x, y)| [x, y]));
            }
            _ => {}
        }
        if let (Some(Some([x, y])), Some(Some([width, height]))) = (frame.corner, frame.size) {
            shape.place = Some([x, y, width, height]);
        }
    }
    role
}

/// The end of the innermost open element, which ends before `end`.
fn close(found: &mut Slide, open: &mut Vec<Open>, end: usize) {
    let Some(Open { start, role }) = open.pop() else {
        return;
    };
    // Restore the surrounding shape on pop. Searching all open XML
    // elements twice per tag is quadratic for deep non-shape markup.
    if let Role::Shape { parent_shape, .. } = role {
        found.current = parent_shape;
    }
    match role {
        Role::Shape {
            hidden: Some(true),
            undo,
            blips,
            ..
        } => {
            found.undo(undo);
            match found.blips > blips {
                true => found.pictures += 1,
                false => found.hidden += 1,
            }
            found.edits.push((start..end, String::new()));
        }
        Role::Transform => found.positions.push((start..end, String::new())),
        Role::Title => {
            if let Some(index) = found.current {
                found.shapes[index].title = Some(start..end);
            }
        }
        Role::Text(true) => {
            if let Some(index) = found.current {
                found.shapes[index].filled = true;
            }
        }
        _ => {}
    }
}

/// Text that shows in the innermost element, if it is a text run.
fn shown(open: &mut [Open], visible: bool) {
    if let Some(Open {
        role: Role::Text(filled),
        ..
    }) = open.last_mut()
    {
        *filled |= visible;
    }
}

/// Whether the tree mostly climbs from one text to the next within a column.
/// People fill a column from the top, so this is the order of a drawing.
fn upward(shapes: &[Shape]) -> bool {
    let (mut up, mut down) = (0, 0);
    let mut previous: Option<(usize, [i64; 4])> = None;
    for shape in shapes.iter().filter(|shape| shape.filled) {
        let Some(here) = shape.place else {
            continue;
        };
        if let Some((parent, [x, y, width, height])) = previous
            && parent == shape.parent
        {
            let shared = (x + width).min(here[0] + here[2]) - x.max(here[0]);
            let middle = here[1] + here[3] / 2;
            if shared > 0 && shared * 2 >= width.min(here[2]) {
                up += usize::from(middle <= y);
                down += usize::from(middle >= y + height);
            }
        }
        previous = Some((shape.parent, here));
    }
    up > 2 && up > down
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_hidden_shapes_with_words_of_their_own_matter_on_a_layout() {
        let shape = |ph: &str, text: &str| {
            format!(
                "<p:sp><p:nvSpPr><p:nvPr>{ph}</p:nvPr></p:nvSpPr><p:txBody><a:p><a:r><a:t>{text}</a:t></a:r></a:p></p:txBody></p:sp>"
            )
        };
        assert!(worded(&shape("", "Confidential")));
        assert!(!worded(&shape("<p:ph type=\"body\"/>", "Click to edit")));
        assert!(!worded(&shape("", " ")));
        assert!(!worded("<p:pic><p:nvPicPr/></p:pic>"));
        let group = format!(
            "<p:grpSp>{}{}</p:grpSp>",
            shape("<p:ph/>", "Prompt"),
            shape("", "Words")
        );
        assert!(worded(&group));
    }

    #[test]
    fn nested_pictures_do_not_supply_a_title_and_the_outer_shape_resumes() {
        let first = r#"<sp><ph type="title"/><pic><t>caption</t></pic></sp>"#;
        let next = r#"<sp><ph type="title"/><grpSp/><t>章</t></sp>"#;
        let last = r#"<sp><ph type="title"/><t>Details</t></sp>"#;
        let xml = format!("<spTree>{first}{next}{last}</spTree>");
        let changed = slide(&xml, &mut Concealed::default()).unwrap().unwrap();
        assert_eq!(
            changed,
            format!(
                "<spTree><sp><pic><t>caption</t></pic></sp>{next}<sp><t>Details</t></sp></spTree>"
            )
        );
    }

    #[test]
    fn deep_formatting_leaves_the_surrounding_shape_intact() {
        let before = "<format>".repeat(20_000);
        let after = "</format>".repeat(20_000);
        let title = r#"<ph type="title"/>"#;
        let xml = format!("<spTree><sp>{title}{before}<t>Résumé</t>{after}</sp></spTree>");
        assert!(slide(&xml, &mut Concealed::default()).unwrap().is_none());
    }

    #[test]
    fn a_flag_that_hides_is_found_wherever_it_stands() {
        let wide = |text: &str| -> Vec<u8> {
            let units = text.encode_utf16();
            units.flat_map(u16::to_be_bytes).collect()
        };
        for flag in [
            r#"<a hidden="1">"#,
            "<a b='2' hidden\n=\n'true'>",
            r#"<a hidden="maybe">"#,
            r#"<a hidden="">"#,
            r#"<a hidden="1"#,
            "<a hidden",
            r#"<p:sld show="0">"#,
            r#"<p:sld show="-1">"#,
        ] {
            let last = flag.ends_with("hidden");
            assert_eq!(conceals(flag.as_bytes()).unwrap(), !last, "{flag}");
            assert_eq!(conceals(&wide(flag)[..]).unwrap(), !last, "{flag}");
        }
        for flag in [
            r#"<a hidden="0" show="1">"#,
            r#"<a hidden = " FALSE " show='on'>"#,
            // Other attributes, and text.
            r#"<a showMasterSp="0" x:hidden="1" unhidden="1" hiddenBy="2" noshow="0">"#,
            "<a>hidden show 1 = 0</a>",
            "",
        ] {
            assert!(!conceals(flag.as_bytes()).unwrap(), "{flag}");
            assert!(!conceals(&wide(flag)[..]).unwrap(), "{flag}");
        }
        // Wherever the reader stops in between.
        let size = BufReader::new(&b""[..]).capacity();
        for at in size - 2 * NEAR..size + 2 {
            let hides = format!("{}<a hidden = '1'>{}", "=".repeat(at), "x".repeat(size));
            assert!(conceals(hides.as_bytes()).unwrap(), "{at}");
            let shows = hides.replace('1', "0");
            assert!(!conceals(shows.as_bytes()).unwrap(), "{at}");
        }
    }
}
