//! Elements the Markdown converter drops, flattens or splits.
use super::{
    Node, Words, fenced,
    html::{hashes, marks, plain},
    numeral, row_groups,
};
use doctwill_core::Result;
use htmd::{
    Element, HtmlToMarkdownBuilder,
    element_handler::{Context, HandlerResult, Handlers},
};

/// Register a function for each group of elements. Tables come separately,
/// because they need a place to leave their cells.
pub(super) fn register(builder: HtmlToMarkdownBuilder) -> HtmlToMarkdownBuilder {
    builder
        .skip_tags(vec![
            "head",
            "script",
            "style",
            "template",
            "iframe",
            "datalist",
            "rp",
            "ix:header",
            "ix:hidden",
        ])
        .add_handler(vec!["sup", "sub", "del", "s", "strike", "q", "rt"], inline)
        .add_handler(vec!["h1", "h2", "h3", "h4", "h5", "h6"], heading)
        .add_handler(vec!["div", "p"], titled)
        .add_handler(vec!["dt"], term)
        .add_handler(vec!["dd"], definition)
        .add_handler(vec!["ol"], ordered)
        .add_handler(vec!["li"], entry)
        .add_handler(vec!["a"], link)
        .add_handler(vec!["area"], area)
        .add_handler(vec!["input", "select", "math", "svg"], field)
        .add_handler(vec!["pre"], preformatted)
}

/// Text with its line ends and the space around them as single spaces.
fn line(text: &str) -> String {
    text.split('\n')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Lines below the first one moved under it. Empty ones stay empty.
fn indented(text: &str, margin: usize) -> String {
    let mut result = String::with_capacity(text.len());
    for (i, line) in text.split_inclusive('\n').enumerate() {
        if i > 0 && !line.trim().is_empty() {
            result.extend(std::iter::repeat_n(' ', margin));
        }
        result.push_str(line);
    }
    result
}

/// Plain text for the converter, which reads a backslash as an escape.
fn literal(text: &str) -> String {
    text.replace('\\', "\\\\")
}

pub(super) fn attribute(node: &htmd::node::Node, name: &str) -> Option<String> {
    node.attr(name)
        .map(|value| line(&value))
        .filter(|value| !value.is_empty())
}

/// Signs around words that change what they say.
pub(super) fn signs(tag: &str) -> (&'static str, &'static str) {
    match tag {
        "sup" => ("^{", "}"),
        "sub" => ("_{", "}"),
        "del" | "s" | "strike" => ("~~", "~~"),
        "q" => ("“", "”"),
        "rt" => ("(", ")"),
        _ => ("", ""),
    }
}

fn inline(handlers: &dyn Handlers, el: &Element) -> Option<HandlerResult> {
    let body = handlers.walk_children_content(el.node, el.context);
    let text = body.trim();
    if text.is_empty() || text.contains('\n') || el.context.literal {
        return Some(body.into());
    }
    let (start, end) = signs(el.tag);
    let (before, after) = body.split_once(text)?;
    Some(format!("{before}{start}{text}{end}{after}").into())
}

/// A line break does not end a heading.
fn heading(handlers: &dyn Handlers, el: &Element) -> Option<HandlerResult> {
    let text = handlers.fallback(el)?.content;
    if el.context.is_inline() || text.contains('\0') {
        return Some(text.into());
    }
    let text = line(&text);
    if text.trim_matches('#').trim().is_empty() {
        return None;
    }
    let (signs, words) = text.split_at(hashes(&text));
    Some(format!("\n\n{signs}{}\n\n", words.trim()).into())
}

/// Headings that only their role tells from other paragraphs.
fn titled(handlers: &dyn Handlers, el: &Element) -> Option<HandlerResult> {
    if el.context.is_inline() || attribute(el.node, "role").as_deref() != Some("heading") {
        return handlers.fallback(el);
    }
    let text = handlers.walk_children_content(el.node, Context::INLINE);
    let level = attribute(el.node, "aria-level").and_then(|n| n.parse().ok());
    let text = match line(&text) {
        text if text.is_empty() || text.contains('\0') => text,
        text => format!("{} {text}", "#".repeat(level.unwrap_or(2).clamp(1, 6))),
    };
    Some(format!("\n\n{text}\n\n").into())
}

/// A term, with its definitions on the lines below.
fn term(handlers: &dyn Handlers, el: &Element) -> Option<HandlerResult> {
    let body = handlers.walk_children_content(el.node, el.context);
    let text = line(&body);
    if text.is_empty() {
        return None;
    }
    if el.context.is_inline() || text.contains(['\0', '*']) || hashes(&text) > 0 {
        return Some(format!("\n\n{}", body.trim_matches('\n')).into());
    }
    Some(format!("\n\n**{text}**").into())
}

fn definition(handlers: &dyn Handlers, el: &Element) -> Option<HandlerResult> {
    let body = handlers.walk_children_content(el.node, el.context);
    let body = body.trim_matches(['\n', ' ']);
    if body.is_empty() {
        return None;
    }
    if el.context.is_inline() || body.starts_with('\0') {
        return Some(format!("\n\n{body}\n\n").into());
    }
    Some(format!("\n: {}", indented(body, 2)).into())
}

/// A list numbered with letters or Roman numerals, backwards or with gaps.
fn ordered(handlers: &dyn Handlers, el: &Element) -> Option<HandlerResult> {
    let style = attribute(el.node, "type")
        .filter(|style| matches!(style.as_str(), "a" | "A" | "i" | "I"))
        .unwrap_or_default();
    let reversed = el.node.attr("reversed").is_some();
    let children = el.node.children();
    let entries = || children.iter().filter(|n| n.tag_name() == Some("li"));
    if style.is_empty() && !reversed && !entries().any(|n| n.attr("value").is_some()) {
        return handlers.fallback(el);
    }
    let number = |node: &htmd::node::Node, name| attribute(node, name)?.parse::<i32>().ok();
    let first = if reversed {
        entries().count() as i32
    } else {
        1
    };
    let mut next = number(el.node, "start").unwrap_or(first);
    let mut parts = vec![];
    for child in children.iter() {
        let Some(result) = handlers.handle(&child, Context::BLOCK) else {
            continue;
        };
        let text = result.content.trim_matches('\n');
        if child.tag_name() != Some("li") {
            parts.extend((!text.trim().is_empty()).then(|| text.to_owned()));
            continue;
        }
        let value = number(&child, "value").unwrap_or(next);
        next = value.saturating_add(if reversed { -1 } else { 1 });
        parts.push(if style.is_empty() {
            let mark = format!("{value}.  ");
            format!("{mark}{}", indented(text, mark.len()))
        } else {
            format!("{}. {text}", numeral(&style, value))
        });
    }
    // Markdown has no labels but numbers: each such entry is a paragraph.
    let tight = style.is_empty() && !parts.iter().any(|part| part.contains("\n\n"));
    let gap = if tight { "\n" } else { "\n\n" };
    Some(format!("\n\n{}\n\n", parts.join(gap)).into())
}

/// An entry without content would leave a lone bullet.
fn entry(handlers: &dyn Handlers, el: &Element) -> Option<HandlerResult> {
    let result = handlers.fallback(el)?;
    let bullet = result.content.trim_matches(['\n', ' ']) == "*";
    (!bullet).then_some(result)
}

/// Where a link leads, unless only a script or this page knows.
fn target(href: &str) -> Option<String> {
    let href: String = href
        .trim()
        .chars()
        .filter(|c| !matches!(c, '\n' | '\r' | '\t'))
        .collect();
    let scheme = href.split(':').next().unwrap_or_default();
    if matches!(href.as_str(), "" | "#")
        || ["javascript", "data", "vbscript"]
            .iter()
            .any(|name| scheme.trim().eq_ignore_ascii_case(name))
    {
        return None;
    }
    let mut url = String::with_capacity(href.len());
    for c in href.chars() {
        match c {
            ' ' => url.push_str("%20"),
            '(' => url.push_str("%28"),
            ')' => url.push_str("%29"),
            '<' => url.push_str("%3C"),
            '>' => url.push_str("%3E"),
            _ => url.push(c),
        }
    }
    Some(url)
}

fn link(handlers: &dyn Handlers, el: &Element) -> Option<HandlerResult> {
    // Blocks inside of a link stay blocks.
    let body = handlers.walk_children_content(el.node, el.context);
    linked(el, body)
}

/// Image-map hotspot labels, linked when they point to a destination.
fn area(_: &dyn Handlers, el: &Element) -> Option<HandlerResult> {
    if !announced(el) {
        return None;
    }
    let label = attribute(el.node, "alt")
        .or_else(|| attribute(el.node, "aria-label"))
        .or_else(|| attribute(el.node, "title"))?;
    let url = el
        .node
        .attr("href")
        .and_then(|href| target(&href))
        .filter(|_| !el.context.literal);
    let words = literal(&label);
    let text = match url {
        Some(url) => {
            let escaped = words.replace('[', "\\[").replace(']', "\\]");
            let title = title(el, &label);
            let same = |address: &str| address.strip_suffix('/').unwrap_or(address) == label;
            if title.is_empty() && (same(&url) || url.strip_prefix("mailto:").is_some_and(same)) {
                words
            } else {
                format!("[{escaped}]({url}{title})")
            }
        }
        None => words,
    };
    Some(format!(" {text} ").into())
}

pub(super) fn linked(el: &Element, body: String) -> Option<HandlerResult> {
    let url = el.node.attr("href").and_then(|href| target(&href));
    let Some(url) = url.filter(|_| !el.context.literal) else {
        return Some(body.into());
    };
    let text = body.trim();
    if text.is_empty() {
        // Links that show only an icon say where they lead in an attribute.
        let label = attribute(el.node, "aria-label").or_else(|| attribute(el.node, "title"));
        return Some(match label {
            Some(label) => format!("[{}]({url})", literal(&label)).into(),
            None => body.into(),
        });
    }
    let line = text.split('\n').next().unwrap_or_default();
    let begin = marks(line);
    let begin = begin + hashes(&line[begin..]);
    let label = line[begin..].trim_end();
    if label.is_empty() || label.contains('\0') {
        return Some(body.into());
    }
    let seen = plain(label);
    let title = title(el, &seen);
    let same = |address: &str| address.strip_suffix('/').unwrap_or(address) == seen;
    if title.is_empty() && (same(&url) || url.strip_prefix("mailto:").is_some_and(same)) {
        return Some(body.into());
    }
    let begin = body.len() - body.trim_start().len() + begin;
    let (before, after) = (&body[..begin], &body[begin + label.len()..]);
    Some(format!("{before}[{label}]({url}{title}){after}").into())
}

/// The title of a link or picture, if it adds to what is written there.
fn title(el: &Element, label: &str) -> String {
    let label = label.to_lowercase();
    attribute(el.node, "title")
        .filter(|title| !label.contains(&title.to_lowercase()))
        .map(|title| format!(" \"{}\"", literal(&title).replace('"', "'")))
        .unwrap_or_default()
}

/// Whether a page gives the picture words of its own. A decoration and a
/// tracking dot have none.
pub(super) fn announced(el: &Element) -> bool {
    let get = |name| attribute(el.node, name);
    let size = |name| get(name).and_then(|v| v.trim_end_matches("px").parse::<f32>().ok());
    let dot = |name| size(name).is_some_and(|n| n <= 1.0);
    get("aria-hidden").as_deref() != Some("true")
        && !matches!(get("role").as_deref(), Some("presentation" | "none"))
        && !(dot("width") && dot("height"))
}

pub(super) fn image(_: &dyn Handlers, el: &Element) -> Option<HandlerResult> {
    if !announced(el) {
        return None;
    }
    let get = |name| attribute(el.node, name);
    // A page that loads its pictures late keeps their place in `data-src`.
    let url = ["src", "data-src"]
        .into_iter()
        .find_map(|name| target(&get(name)?));
    let alt = get("alt").or_else(|| get("title"));
    let words = literal(alt.as_deref().unwrap_or_default());
    let Some(url) = url.filter(|_| !el.context.literal) else {
        return Some(words.into());
    };
    let words = words.replace('[', "\\[").replace(']', "\\]");
    let title = title(el, alt.as_deref().unwrap_or_default());
    Some(format!("![{words}]({url}{title})").into())
}

/// What elements show that have no running text.
fn field(_: &dyn Handlers, el: &Element) -> Option<HandlerResult> {
    let node = Node::Html(el.node.clone());
    let text = match shown(&node).ok()? {
        // Every control has a box of its own.
        Some(text) if text.is_empty() => " ".to_owned(),
        Some(text) => format!(" {} ", line(&text)),
        None => line(&node.value(&mut vec![]).ok()?),
    };
    if el.context.literal {
        return Some(text.into());
    }
    Some(literal(&text).into())
}

/// The state of a form element or the words of a drawing. None for any other
/// element, which shows its content.
pub(super) fn shown(node: &Node) -> Result<Option<String>> {
    Ok(match node.tag() {
        "input" => {
            let kind = node.attr("type").unwrap_or_default().to_ascii_lowercase();
            Some(match kind.as_str() {
                "checkbox" | "radio" if node.attr("checked").is_some() => "[x]".to_owned(),
                "checkbox" | "radio" => "[ ]".to_owned(),
                "hidden" | "password" | "submit" | "reset" | "button" | "image" | "file"
                | "color" | "range" => String::new(),
                _ => line(&node.attr("value").unwrap_or_default()),
            })
        }
        "select" => {
            let mut options = vec![];
            choices(node, &mut options)?;
            Some(options.join(" / "))
        }
        "svg" => {
            if svg_display_none(node) {
                return Ok(Some(String::new()));
            }
            let visible = svg_visible(node, true);
            let mut words = Words::default();
            labels(node, "text", visible, &mut words, 1)?;
            if words.text.is_empty()
                && visible
                && node.attr("aria-hidden").as_deref() != Some("true")
            {
                labels(node, "title", true, &mut words, 1)?;
            }
            Some(words.finish())
        }
        _ => None,
    })
}

fn choices(node: &Node, options: &mut Vec<String>) -> Result<()> {
    for child in node.children().filter(|n| !n.hidden()) {
        match child.tag() {
            "optgroup" => {
                let mut group = vec![];
                choices(&child, &mut group)?;
                let label = child.attr("label").unwrap_or_default();
                options.push(format!("{}: {}", line(&label), group.join(" / ")));
            }
            "option" => {
                let text = line(&child.value(&mut vec![])?);
                if child.attr("selected").is_some() {
                    options.push(format!("[x] {text}"));
                } else if !text.is_empty() {
                    options.push(text);
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// Whether an SVG element is removed from rendering by a `display="none"`
/// presentation attribute (which descendants cannot undo, unlike `visibility`).
fn svg_display_none(node: &Node) -> bool {
    node.attr("display")
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("none"))
}

/// Effective SVG visibility from inline CSS `style` (higher precedence) or the
/// SVG `visibility` presentation attribute, inheriting from the parent when unset.
fn svg_visible(node: &Node, inherited: bool) -> bool {
    if let Some(v) = super::unseen::visibility(node.attr("style").as_deref()) {
        return v;
    }
    match node.attr("visibility").as_deref().map(str::trim) {
        Some(v) if v.eq_ignore_ascii_case("hidden") || v.eq_ignore_ascii_case("collapse") => false,
        Some(v) if v.eq_ignore_ascii_case("visible") => true,
        _ => inherited,
    }
}

fn svg_text<'a>(node: &Node<'a>, visible: bool, words: &mut Words<'a>, depth: usize) -> Result<()> {
    if depth > 160 {
        return Err(doctwill_core::Error::Limit("markup_depth", 160));
    }
    for child in node.children() {
        match &child {
            Node::Html(n) if n.text().is_some() => {
                if visible && let Some(text) = n.text() {
                    words.flow(&text, false);
                }
            }
            Node::Xml(n) if n.is_text() => {
                if visible {
                    words.flow(n.text().unwrap_or_default(), true);
                }
            }
            _ if child.tag().is_empty() => {}
            _ => {
                if child.hidden()
                    || svg_display_none(&child)
                    || super::xml::svg_definition(child.tag())
                {
                    continue;
                }
                let child_visible = svg_visible(&child, visible);
                svg_text(&child, child_visible, words, depth + 1)?;
            }
        }
    }
    Ok(())
}

fn labels<'a>(
    node: &Node<'a>,
    tag: &str,
    visible: bool,
    words: &mut Words<'a>,
    depth: usize,
) -> Result<()> {
    if depth > 160 {
        return Err(doctwill_core::Error::Limit("markup_depth", 160));
    }
    for child in node.children().filter(|n| !n.hidden()) {
        if child.tag().is_empty() || svg_display_none(&child) {
            continue;
        }
        let child_visible = svg_visible(&child, visible);
        if child.tag() == tag {
            let before = words.text.len();
            svg_text(&child, child_visible, words, depth + 1)?;
            if words.text.len() > before {
                words.text.push(' ');
            }
        } else if !super::xml::svg_definition(child.tag()) {
            labels(&child, tag, child_visible, words, depth + 1)?;
        }
    }
    Ok(())
}

/// Preformatted text becomes a listing, where a link can only show its words.
/// Headings, lists and tables inside of it stand on their own.
fn preformatted(handlers: &dyn Handlers, el: &Element) -> Option<HandlerResult> {
    if el.context.is_inline() || el.context.literal {
        let text = Node::Html(el.node.clone()).value(&mut vec![]).ok()?;
        return Some(
            if el.context.literal {
                text
            } else {
                literal(&text)
            }
            .into(),
        );
    }
    let language = std::iter::once(el.node.clone())
        .chain(el.node.first_child())
        .filter_map(|node| node.attr("class").map(|v| v.to_string()))
        .find_map(|class| {
            class.split_ascii_whitespace().find_map(|name| {
                let name = name
                    .strip_prefix("language-")
                    .or(name.strip_prefix("lang-"))?;
                Some(name.to_owned())
            })
        })
        .unwrap_or_default();
    let mut raw = String::new();
    let mut out = String::new();
    listing(handlers, el.node, &language, &mut raw, &mut out);
    close(&mut raw, &language, &mut out);
    Some(out.into())
}

fn close(raw: &mut String, language: &str, out: &mut String) {
    if let Some(text) = fenced(raw, language) {
        out.push_str(&format!("\n\n{text}\n\n"));
    }
    raw.clear();
}

fn listing(
    handlers: &dyn Handlers,
    node: &htmd::node::Node,
    language: &str,
    raw: &mut String,
    out: &mut String,
) {
    for child in node.children().iter() {
        if let Some(text) = child.text() {
            raw.push_str(&text);
            continue;
        }
        match child.tag_name() {
            None => {}
            _ if Node::Html(child.clone()).hidden() => {}
            Some("br") => raw.push('\n'),
            Some("img") => raw.push_str(&attribute(&child, "alt").unwrap_or_default()),
            Some("h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "ul" | "ol" | "dl" | "table") => {
                close(raw, language, out);
                if let Some(result) = handlers.handle(&child, Context::BLOCK) {
                    out.push_str(&result.content);
                }
            }
            Some("p" | "div") => {
                raw.push('\n');
                listing(handlers, &child, language, raw, out);
                raw.push('\n');
            }
            Some(_) => listing(handlers, &child, language, raw, out),
        }
    }
}

/// Whether a table only places the parts of a page: it has no cell with text
/// of its own, or at most one row has columns and a cell holds several blocks.
pub(super) fn arranges(table: &Node) -> Result<bool> {
    if matches!(table.attr("role").as_deref(), Some("presentation" | "none")) {
        return Ok(true);
    }
    let declared = |n: Node| matches!(n.tag(), "caption" | "thead" | "tfoot");
    if table.number("border").is_some_and(|n| n > 0) || table.children().any(declared) {
        return Ok(false);
    }
    let (mut columns, mut text, mut parts) = (0, false, false);
    for row in row_groups(table).into_iter().flatten() {
        let mut cells = 0;
        for cell in row.children().filter(|n| !n.hidden()) {
            match cell.tag() {
                "th" => return Ok(false),
                "td" => cells += 1,
                _ => continue,
            }
            text = text || !cell.value(&mut vec![])?.is_empty();
            parts = parts || blocks(&cell, 2) > 1;
        }
        columns += usize::from(cells > 1);
    }
    Ok(!text || columns < 2 && parts)
}

/// Elements that begin on a line of their own.
pub(super) fn block(tag: &str) -> bool {
    matches!(
        tag,
        "address"
            | "article"
            | "aside"
            | "blockquote"
            | "center"
            | "dd"
            | "details"
            | "dl"
            | "dt"
            | "fieldset"
            | "figcaption"
            | "figure"
            | "footer"
            | "form"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "header"
            | "hr"
            | "legend"
            | "main"
            | "nav"
            | "ol"
            | "pre"
            | "section"
            | "summary"
            | "ul"
    )
}

/// Blocks that a table cell cannot hold, counted up to `limit`.
fn blocks(node: &Node, limit: usize) -> usize {
    let mut count = 0;
    for child in node.children().filter(|n| !n.hidden()) {
        if count >= limit {
            break;
        }
        count += match child.tag() {
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "p" | "ul" | "ol" | "dl" | "pre"
            | "blockquote" | "hr" | "form" => 1,
            _ => blocks(&child, limit - count),
        };
    }
    count
}

/// The cells of such a table one after the other.
pub(super) fn arranged(handlers: &dyn Handlers, table: &htmd::node::Node) -> String {
    let mut parts = vec![];
    cells(handlers, table, &mut parts);
    format!("\n\n{}\n\n", parts.join("\n\n"))
}

fn cells(handlers: &dyn Handlers, node: &htmd::node::Node, parts: &mut Vec<String>) {
    for child in node.children().iter() {
        if Node::Html(child.clone()).hidden() {
            continue;
        }
        match child.tag_name() {
            Some("thead" | "tbody" | "tfoot" | "tr") => cells(handlers, &child, parts),
            Some("td" | "th" | "caption") => {
                let text = handlers.walk_children_content(&child, Context::BLOCK);
                if !text.trim().is_empty() {
                    parts.push(text.trim_matches('\n').to_owned());
                }
            }
            _ => {}
        }
    }
}
