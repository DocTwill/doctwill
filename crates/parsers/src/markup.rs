//! Preserve document order and build sparse origin records. HTML and XML share grid placement.
mod citations;
use doctwill_core::{Builder, Error, Kind, Limits, Merge, ParentCell, Result, Source, invalid};
use doctwill_renderers::Grid;
use htmd::{Element, HtmlToMarkdown, element_handler::Handlers};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

#[derive(Clone)]
enum Node<'a> {
    Html(htmd::node::Node<'a>),
    Xml(roxmltree::Node<'a, 'a>),
}
impl<'a> Node<'a> {
    fn tag(&self) -> &str {
        match self {
            Self::Html(n) => n.tag_name().unwrap_or(""),
            Self::Xml(n) => n.tag_name().name(),
        }
    }
    fn attr(&self, key: &str) -> Option<String> {
        match self {
            Self::Html(n) => n.attr(key).map(|s| s.to_string()),
            Self::Xml(n) => n.attribute(key).map(str::to_owned),
        }
    }
    fn number(&self, key: &str) -> Option<usize> {
        self.attr(key)?.trim().parse().ok()
    }
    fn children(&self) -> impl Iterator<Item = Self> + 'a {
        let first = match self {
            Self::Html(n) => n.first_child().map(Node::Html),
            Self::Xml(n) => n.first_child().map(Node::Xml),
        };
        std::iter::successors(first, |node| match node {
            Node::Html(n) => n.next_sibling().map(Node::Html),
            Node::Xml(n) => n.next_sibling().map(Node::Xml),
        })
    }
    fn hidden(&self) -> bool {
        matches!(
            self.tag(),
            "script" | "style" | "template" | "head" | "ix:hidden" | "ix:header"
        ) || self.attr("hidden").is_some()
            || self.attr("aria-hidden").as_deref() == Some("true")
            || self.attr("style").is_some_and(|style| {
                style.split(';').any(|rule| {
                    let Some((key, value)) = rule.split_once(':') else {
                        return false;
                    };
                    let v = value.split('!').next().unwrap_or("").trim();
                    (key.trim().eq_ignore_ascii_case("display") && v.eq_ignore_ascii_case("none"))
                        || (key.trim().eq_ignore_ascii_case("visibility")
                            && v.eq_ignore_ascii_case("hidden"))
                })
            })
    }

    fn text(&self, s: &mut String, tables: &mut Vec<Node<'a>>, depth: usize) -> Result<()> {
        if depth > 160 {
            return Err(Error::Limit("markup_depth", 160));
        }
        match self {
            Node::Html(n) if n.text().is_some() => {
                s.push_str(&n.text().unwrap());
                return Ok(());
            }
            Node::Xml(n) if n.is_text() => {
                s.push_str(n.text().unwrap_or_default());
                return Ok(());
            }
            _ => {}
        }
        if self.hidden() {
            return Ok(());
        }
        let tag = self.tag();
        if matches!(tag, "table" | "tgroup" | "informaltable") {
            tables.push(self.clone());
            return Ok(());
        }
        if tag == "img" {
            s.push_str(&self.attr("alt").unwrap_or_default());
            return Ok(());
        }
        if tag == "math"
            && let Some(alt) = self.attr("alttext")
        {
            s.push_str(&alt);
            return Ok(());
        }
        if tag == "annotation" || tag == "annotation-xml" {
            return Ok(());
        }
        let line = matches!(tag, "p" | "div" | "li" | "br" | "para" | "break");
        if line && !s.is_empty() && !s.ends_with('\n') {
            s.push('\n')
        }
        if tag == "sup" {
            s.push_str("^{")
        } else if tag == "sub" {
            s.push_str("_{")
        }
        for (i,child) in self.children().filter(|n|!matches!(n,Self::Xml(t) if t.is_text()&&t.text().unwrap_or("").trim().is_empty()&&matches!(tag,"msub"|"msup"|"mfrac"))).enumerate(){
            let decoration=match (tag,i){("msub",1)=>"_{",("msup",1)=>"^{",("mfrac",0)=>"(",("mfrac",1)=>"/(",_=>""};
            s.push_str(decoration);
            child.text(s,tables,depth+1)?;
            if !decoration.is_empty(){s.push(if tag=="mfrac"{')'}else{'}'})}
        }
        if matches!(tag, "sup" | "sub") {
            s.push('}')
        }
        if line && tag != "br" {
            s.push('\n')
        }
        Ok(())
    }
    fn value(&self, children: &mut Vec<Self>) -> Result<String> {
        let mut raw = String::new();
        self.text(&mut raw, children, 0)?;
        Ok(raw
            .lines()
            .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|line| !line.is_empty())
            .collect::<Vec<_>>()
            .join("\n"))
    }
}

#[derive(Default)]
struct Plan {
    headers: usize,
    caption: String,
    rows: Vec<Vec<(usize, String)>>,
    columns: usize,
    spans: Vec<Merge>,
    nested: Vec<(usize, usize, Plan)>,
    repaired: bool,
}

fn row_groups<'a>(table: &Node<'a>) -> Vec<Vec<Node<'a>>> {
    let mut head = vec![];
    let mut body = vec![];
    let mut foot = vec![];
    let mut loose = vec![];
    for item in table.children().filter(|v| !v.hidden()) {
        match item.tag() {
            "tr" | "row" => loose.push(item),
            "thead" | "tbody" | "tfoot" => {
                if !loose.is_empty() {
                    body.push(std::mem::take(&mut loose));
                }
                let rows = item
                    .children()
                    .filter(|r| matches!(r.tag(), "row" | "tr") && !r.hidden())
                    .collect();
                match item.tag() {
                    "thead" => head.push(rows),
                    "tfoot" => foot.push(rows),
                    _ => body.push(rows),
                }
            }
            _ => (),
        }
    }
    if !loose.is_empty() {
        body.push(loose)
    }
    head.extend(body);
    head.extend(foot);
    head
}

impl Plan {
    fn build(node: &Node, left: &mut usize, limits: Limits, depth: usize) -> Result<Self> {
        if depth > 24 {
            return Err(Error::Limit("nested_tables", 24));
        }
        let mut plan = Self::default();
        if let Some(label) = node
            .children()
            .find(|n| matches!(n.tag(), "caption" | "title"))
        {
            plan.caption = label.value(&mut vec![])?;
        }
        let group = node.children().find(|n| n.tag() == "tgroup");
        let table = group.as_ref().unwrap_or(node);
        let cals = table.tag() == "tgroup";
        let mut columns = HashMap::new();
        let mut spans = HashMap::new();
        let mut column = 0usize;
        if cals {
            plan.columns = table.number("cols").unwrap_or(0);
            for spec in table.children().filter(|n| n.tag() == "colspec") {
                column = spec.number("colnum").unwrap_or(column.saturating_add(1));
                if let Some(name) = spec.attr("colname") {
                    columns.insert(name, column.saturating_sub(1));
                }
            }
            for spec in table.children().filter(|n| n.tag() == "spanspec") {
                if let (Some(id), Some(a), Some(b)) = (
                    spec.attr("spanname"),
                    spec.attr("namest"),
                    spec.attr("nameend"),
                ) {
                    spans.insert(id, (a, b));
                }
            }
        }
        let groups = row_groups(table);
        let count: usize = groups.iter().map(Vec::len).sum();
        if count > limits.max_blocks {
            return Err(Error::Limit("max_blocks", limits.max_blocks));
        }
        let mut active = vec![];
        for rows in groups {
            let end = plan.rows.len() + rows.len();
            for row in rows {
                let r = plan.rows.len();
                if r == plan.headers
                    && (row.children().any(|cell| cell.tag() == "th")
                        && !row.children().any(|cell| cell.tag() == "td")
                        || match &row {
                            Node::Html(node) => {
                                node.parent().is_some_and(|p| p.tag_name() == Some("thead"))
                            }
                            Node::Xml(node) => node
                                .parent_element()
                                .is_some_and(|p| p.tag_name().name() == "thead"),
                        })
                {
                    plan.headers += 1;
                }
                let mut c = 0;
                let mut values = vec![];
                for cell in row
                    .children()
                    .filter(|n| matches!(n.tag(), "td" | "th" | "entry"))
                {
                    let mut w = cell.number("colspan").unwrap_or(1).max(1);
                    let mut h = cell.number("rowspan").unwrap_or(1);
                    if cals {
                        let spec = cell.attr("spanname").and_then(|s| spans.get(&s));
                        let first = cell
                            .attr("namest")
                            .or_else(|| cell.attr("colname"))
                            .or_else(|| spec.map(|v| v.0.clone()));
                        let last = cell.attr("nameend").or_else(|| spec.map(|v| v.1.clone()));
                        if let Some(start) = first.and_then(|name| columns.get(&name).copied()) {
                            c = c.max(start);
                            if let Some(stop) = last.and_then(|name| columns.get(&name).copied()) {
                                w = stop.saturating_sub(start).saturating_add(1);
                            }
                        }
                        h = cell.number("morerows").unwrap_or(0).saturating_add(1);
                    }
                    if h == 0 {
                        h = end - r
                    }
                    if h > end - r {
                        plan.repaired = true;
                        h = end - r
                    }
                    // Do not overwrite occupied origins on malformed overlapping spans.
                    loop {
                        while active.get(c).is_some_and(|&until| until > r) {
                            c += 1
                        }
                        let right = c
                            .checked_add(w)
                            .ok_or(Error::Limit("max_cells", limits.max_cells))?;
                        if right > 16384 || right > *left / count.max(1) {
                            return Err(Error::Limit("max_cells", limits.max_cells));
                        }
                        if right > active.len() {
                            active.resize(right, 0)
                        }
                        if let Some(i) = active[c..right].iter().position(|&until| until > r) {
                            c += i + 1;
                            plan.repaired = true;
                            continue;
                        }
                        active[c..right].fill(r + h);
                        break;
                    }
                    if h > 1 || w > 1 {
                        plan.spans.push(Merge {
                            row: r + 1,
                            column: c + 1,
                            rowspan: h,
                            colspan: w,
                        });
                    }
                    let mut nested = vec![];
                    let value = cell.value(&mut nested)?;
                    for child in nested {
                        plan.nested.push((
                            r + 1,
                            c + 1,
                            Self::build(&child, left, limits, depth + 1)?,
                        ));
                    }
                    if !value.is_empty() {
                        values.push((c, value))
                    }
                    c += w;
                }
                plan.columns = plan.columns.max(c);
                plan.rows.push(values);
            }
        }
        *left = left
            .checked_sub(plan.columns.saturating_mul(count))
            .ok_or(Error::Limit("max_cells", limits.max_cells))?;
        Ok(plan)
    }

    fn emit(self, out: &mut Builder, parent: Option<ParentCell>) -> Result<()> {
        let index = out.doc.tables.len();
        let source = Source::Element {
            element: out.doc.blocks.len() + 1,
        };
        if !self.caption.is_empty() {
            out.block(&self.caption, Kind::Caption, source.clone(), None)?;
        }
        if self.rows.is_empty() || self.columns == 0 {
            return Ok(());
        }
        if self.repaired {
            out.warn(format!(
                "Adjusted a crossing or out-of-group span in table {}",
                index + 1
            ))
        }
        let mut grid = Grid::new(
            out,
            source.clone(),
            self.rows.len(),
            self.columns,
            self.spans,
            None,
        )?;
        grid.set_header_rows(self.headers);
        let mut fields = vec![String::new(); self.columns];
        for row in self.rows {
            for (c, value) in row {
                fields[c] = value;
            }
            grid.row(out, &fields, source.clone())?;
            for field in &mut fields {
                field.clear()
            }
        }
        grid.finish(out)?;
        out.doc.tables[index].parent_cell = parent;
        for (row, column, child) in self.nested {
            child.emit(
                out,
                Some(ParentCell {
                    table_index: index,
                    row,
                    column,
                }),
            )?;
        }
        Ok(())
    }
}

fn prose(out: &mut Builder, text: &str) -> Result<()> {
    let mut fenced = false;
    for line in text.split_inclusive('\n') {
        let value = line.trim_end_matches('\n');
        if value.trim().is_empty() {
            if !out.doc.content.is_empty() {
                out.append(line)?
            }
            continue;
        }
        let depth = value.bytes().take_while(|c| *c == b'#').count();
        let fence = value.trim_start().starts_with("```") || value.trim_start().starts_with("~~~");
        let (kind, level) = if fenced || fence {
            (Kind::Code, None)
        } else if (1..=6).contains(&depth) && value[depth..].starts_with(' ') {
            (Kind::Heading, Some(depth as u8))
        } else {
            (Kind::Text, None)
        };
        if fence {
            fenced = !fenced;
        }
        let start = out.start_block()?;
        out.append(value)?;
        out.finish_block(
            start,
            kind,
            Source::Element {
                element: out.doc.blocks.len() + 1,
            },
            level,
        )?;
        if line.ends_with('\n') {
            out.append("\n")?
        }
    }
    Ok(())
}

pub(super) fn html(out: &mut Builder, text: &str) -> Result<()> {
    let limits = out.limits;
    let queue = Arc::new(Mutex::new((limits.max_cells, Vec::new())));
    let store = queue.clone();
    let converter = HtmlToMarkdown::builder()
        .skip_tags(vec![
            "head",
            "script",
            "style",
            "template",
            "ix:header",
            "ix:hidden",
        ])
        .add_handler(
            vec!["sup", "sub"],
            |handlers: &dyn Handlers, el: &Element| {
                let body = handlers.walk_children_content(el.node, el.context);
                Some(format!("{}{{{body}}}", if el.tag == "sup" { "^" } else { "_" }).into())
            },
        )
        .add_handler(
            vec!["table"],
            move |handlers: &dyn Handlers, el: &Element| {
                let node = Node::Html(el.node.clone());
                if node.hidden() {
                    return None;
                }
                if matches!(node.attr("role").as_deref(), Some("presentation" | "none")) {
                    return Some(handlers.walk_children(el.node, el.context));
                }
                let mut state = store.lock().expect("per-document table collector");
                let plan = Plan::build(&node, &mut state.0, limits, 0);
                let index = state.1.len();
                state.1.push(Some(plan));
                // HTML5 replaces or drops raw NUL and its character reference.
                Some(format!("\n\n\0{index}\0\n\n").into())
            },
        )
        .build();
    let tree = converter.html_to_tree(text)?;
    // Keep recursive inline renderers away from excessively deep documents.
    let mut node = tree.root();
    let mut depth = 0usize;
    let mut links = citations::Html::default();
    let local_links = text.contains('#');
    loop {
        if local_links {
            links.visit(&node, limits.max_blocks)?;
        }
        if let Some(child) = node.first_child() {
            depth += 1;
            if depth > 160 {
                return Err(Error::Limit("markup_depth", 160));
            }
            node = child;
        } else {
            while node.next_sibling().is_none() && depth > 0 {
                node = node
                    .parent()
                    .ok_or_else(|| invalid("invalid HTML parent"))?;
                depth -= 1;
            }
            let Some(next) = node.next_sibling() else {
                break;
            };
            node = next;
        }
    }
    let md = converter.convert(tree)?;
    let mut tables = queue
        .lock()
        .map_err(|_| invalid("invalid table collector"))?;
    let mut pieces = md.split('\0');
    while let Some(part) = pieces.next() {
        let part = part.trim_matches('\n');
        if !part.is_empty() {
            if !out.doc.content.is_empty() {
                out.append("\n\n")?
            }
            prose(out, part)?;
        }
        if let Some(slot) = pieces.next() {
            let i = slot.parse::<usize>().map_err(invalid)?;
            let table = tables
                .1
                .get_mut(i)
                .and_then(Option::take)
                .ok_or_else(|| invalid("invalid HTML table slot"))??;
            table.emit(out, None)?;
        }
    }
    links.finish(out);
    Ok(())
}

fn xml_walk(
    out: &mut Builder,
    node: roxmltree::Node,
    links: &mut citations::Xml,
    level: u8,
    left: &mut usize,
    depth: usize,
) -> Result<()> {
    if depth > 160 {
        return Err(Error::Limit("markup_depth", 160));
    }
    let tag = node.tag_name().name();
    let source = Source::Element {
        element: out.doc.blocks.len() + 1,
    };
    let item = Node::Xml(node);
    if matches!(tag, "table" | "informaltable" | "tgroup")
        && node.children().any(|c| {
            matches!(
                c.tag_name().name(),
                "tr" | "row" | "thead" | "tbody" | "tfoot" | "tgroup"
            )
        })
    {
        return Plan::build(&item, left, out.limits, 0)?.emit(out, None);
    }
    let child = |keys: &[&str]| {
        node.children()
            .find(|c| c.is_element() && keys.contains(&c.tag_name().name()))
    };
    let structural = matches!(
        tag,
        "article"
            | "sec"
            | "section"
            | "chapter"
            | "part"
            | "claim"
            | "claims"
            | "description"
            | "abstract"
            | "InvoiceLine"
            | "OrderLine"
            | "DespatchLine"
            | "CreditNoteLine"
            | "ReceiptLine"
            | "LineItem"
            | "P1group"
            | "provision"
            | "subsection"
            | "paragraph"
    );
    let title = if structural {
        child(&[
            "heading", "title", "Title", "label", "num", "ID", "Number", "Pnumber",
        ])
    } else {
        None
    };
    let mut level = level;
    if structural {
        links.visit(node, out.doc.blocks.len(), false)?;
        if let Some(title) = title {
            links.visit(title, out.doc.blocks.len(), true)?;
        }
        level = (level + 1).min(6);
        let label = title
            .map(|v| Node::Xml(v).value(&mut vec![]))
            .transpose()?
            .filter(|s| !s.is_empty())
            .or_else(|| {
                node.attribute("num")
                    .or(node.attribute("id"))
                    .or(node.attribute("eId"))
                    .map(str::to_string)
            })
            .unwrap_or_default();
        out.block(
            format!("{} {tag} {label}", "#".repeat(level as usize)).trim_end(),
            Kind::Heading,
            source.clone(),
            Some(level),
        )?;
    }
    let leaf = node.children().all(|n| !n.is_element());
    let inline = matches!(
        tag,
        "p" | "para"
            | "claim-text"
            | "Text"
            | "math"
            | "caption"
            | "title"
            | "heading"
            | "abstract-text"
            | "t"
            | "P"
            | "content"
    ) && !node.descendants().any(|n| {
        matches!(
            n.tag_name().name(),
            "table" | "informaltable" | "tgroup" | "section" | "sec" | "article"
        )
    });
    if leaf || inline {
        let value = item.value(&mut vec![])?;
        if !value.is_empty() {
            let units = node
                .attributes()
                .filter(|a| {
                    matches!(
                        a.name(),
                        "unitCode"
                            | "currencyID"
                            | "unitRef"
                            | "unit"
                            | "uom"
                            | "contextRef"
                            | "schemeID"
                    )
                })
                .map(|a| format!(" [{}={}]", a.name(), a.value()))
                .collect::<String>();
            let kind = if tag == "caption" {
                Kind::Caption
            } else {
                Kind::Text
            };
            if !structural {
                links.visit(node, out.doc.blocks.len(), true)?;
            }
            out.block(&format!("**{tag}**: {value}{units}"), kind, source, None)?;
        }
        return Ok(());
    }
    let before = out.doc.blocks.len();
    for sub in node.children() {
        if Some(sub) == title {
            continue;
        }
        if sub.is_element() {
            xml_walk(out, sub, links, level, left, depth + 1)?;
        } else if sub.is_text()
            && let Some(value) = sub.text().map(str::trim).filter(|s| !s.is_empty())
        {
            out.block(
                value,
                Kind::Text,
                Source::Element {
                    element: out.doc.blocks.len() + 1,
                },
                None,
            )?;
        }
    }
    if !structural
        && out.doc.blocks.len() > before
        && matches!(
            tag,
            "fig" | "fn" | "ref" | "list-item" | "table-wrap" | "footnote" | "figure"
        )
    {
        links.visit(node, before, false)?;
    }
    Ok(())
}

// Some tabular exporters put the edge quotes of a delimited header into
// the opening AND closing tag names. Repair only unambiguous, attribute-free
// names. Never change text, entities, attributes, comments or declarations.
fn repair_quoted_names(text: &str, limit: usize) -> Option<(String, usize)> {
    let mut rest = text;
    let mut result = String::with_capacity(text.len());
    let mut names = HashMap::new();
    let mut repaired = 0;
    if rest.starts_with("<?xml ") {
        let (decl, body) = rest.split_once("?>")?;
        result.push_str(decl);
        result.push_str("?>");
        rest = body;
    }
    while let Some((value, after)) = rest.split_once('<') {
        let (raw, tail) = after.split_once('>')?;
        rest = tail;
        result.push_str(value);
        result.push('<');
        let close = raw.starts_with('/');
        let empty = raw.ends_with('/');
        if close && empty {
            return None;
        }
        let tag = raw.strip_prefix('/').unwrap_or(raw);
        let tag = tag.strip_suffix('/').unwrap_or(tag);
        let name = tag.trim_matches(['"', '\'']);
        if name.is_empty()
            || name.contains(['<', '/', '!', '?', '=', ':', '"', '\''])
            || name.chars().any(char::is_whitespace)
        {
            return None;
        }
        // Also reject aliases such as <"amount> and <amount> in the same document.
        if let Some(old) = names.insert(name, tag)
            && old != tag
        {
            return None;
        }
        if names.len() > limit {
            return None;
        }
        if close {
            result.push('/');
        }
        if name != tag && !close {
            repaired += 1;
        }
        result.push_str(name);
        if empty {
            result.push('/');
        }
        result.push('>');
    }
    result.push_str(rest);
    (repaired > 0).then_some((result, repaired))
}

pub(super) fn xml(out: &mut Builder, text: &str) -> Result<()> {
    let options = || roxmltree::ParsingOptions {
        allow_dtd: !text.contains("<!ENTITY"),
        nodes_limit: out
            .limits
            .max_blocks
            .saturating_mul(16)
            .clamp(4096, 8_000_000) as u32,
        ..Default::default()
    };
    let fixed;
    let document = match roxmltree::Document::parse_with_options(text, options()) {
        Ok(doc) => doc,
        Err(err) => {
            let Some((repaired, count)) = repair_quoted_names(text, options().nodes_limit as usize)
            else {
                return Err(invalid(err));
            };
            fixed = repaired;
            let doc = roxmltree::Document::parse_with_options(&fixed, options())
                .map_err(|_| invalid(err))?;
            out.field("xml_repaired_elements", count);
            out.warn(format!("Removed stray edge quotes from {count} XML element names. Verify the source headers."));
            doc
        }
    };
    let root = document.root_element();
    out.field("root_tag", root.tag_name().name());
    let mut left = out.limits.max_cells;
    let mut links = citations::Xml::new(text, out.limits.max_blocks);
    xml_walk(out, root, &mut links, 0, &mut left, 0)?;
    links.finish(out, root);
    Ok(())
}
