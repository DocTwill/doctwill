//! Elements the Markdown converter drops, flattens or splits.
use super::{
    Node, Words, fenced, hidden_columns,
    html::{hashes, marks, plain},
    lifted, lists, row_groups,
};
use doctwill_core::{
    Result,
    marks::{address, guarded},
    scripts::{self, Script},
};
use htmd::{
    Element, HtmlToMarkdownBuilder,
    element_handler::{Context, HandlerResult, Handlers},
};
use std::borrow::Cow;

type Dom<'a> = htmd::node::Node<'a>;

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
        .add_handler(vec!["b", "strong", "i", "em"], emphasis)
        .add_handler(vec!["h1", "h2", "h3", "h4", "h5", "h6"], heading)
        .add_handler(vec!["div", "p"], titled)
        .add_handler(vec!["dt"], term)
        .add_handler(vec!["dd"], definition)
        .add_handler(vec!["ol", "ul"], lists::list)
        .add_handler(vec!["li"], lists::entry)
        .add_handler(vec!["a"], link)
        .add_handler(vec!["area"], area)
        .add_handler(vec!["input", "select", "math", "svg"], field)
        .add_handler(vec!["pre"], preformatted)
}

/// Text with its line ends and the space around them as single spaces.
pub(super) fn line(text: &str) -> String {
    text.split('\n')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Lines below the first one moved under it. Empty ones stay empty.
pub(super) fn indented(text: &str, margin: usize) -> String {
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

/// The same for what stands between the brackets of a link or a picture.
pub(super) fn label(text: &str) -> String {
    literal(text).replace('[', "\\[").replace(']', "\\]")
}

pub(super) fn attribute(node: &htmd::node::Node, name: &str) -> Option<String> {
    node.attr(name)
        .map(|value| line(&value))
        .filter(|value| !value.is_empty())
}

/// Signs around words that change what they say. Those of raised and lowered text are the marks of
/// [`scripts`](doctwill_core::scripts), as only the end of the text tells what it says and the cell
/// of a table has its tags from its writer.
pub(super) fn signs(tag: &str) -> (&'static str, &'static str) {
    match tag {
        "sup" => Script::Raised.marks().into(),
        "sub" => Script::Lowered.marks().into(),
        "del" | "s" | "strike" => ("~~", "~~"),
        "q" => ("“", "”"),
        "rt" => ("(", ")"),
        _ => ("", ""),
    }
}

fn inline(handlers: &dyn Handlers, el: &Element) -> Option<HandlerResult> {
    let body = handlers.walk_children_content(el.node, el.context);
    Some(signed(body, signs(el.tag), el).into())
}

/// The text of an element between two signs.
fn signed(body: String, (start, end): (&str, &str), el: &Element) -> String {
    let text = body.trim();
    if text.is_empty() || text.contains('\n') || el.context.literal {
        return body;
    }
    let before = body.len() - body.trim_start().len();
    let after = &body[before + text.len()..];
    format!("{}{start}{text}{end}{after}", &body[..before])
}

/// The text of an element that a style raises or lowers ([`lifted`]).
pub(super) fn lift(handlers: &dyn Handlers, el: &Element) -> Option<HandlerResult> {
    let mut part = handlers.fallback(el)?;
    if !el.context.literal && lifted::breaks(el.node, &mut part.content) {
        return Some(part);
    }
    match lifted::script(el.node) {
        Some(script) => Some(signed(part.content, script.marks().into(), el).into()),
        None => Some(part),
    }
}

/// The sign around the text of an element that is bold or italic
fn emphasized(node: &Dom) -> Option<&'static str> {
    match node.tag_name()? {
        "b" | "strong" => Some("**"),
        "i" | "em" => Some("*"),
        _ => None,
    }
}

/// Whether the converter reads two elements as one, which it does if both hold nothing but text.
fn combined(one: &Dom, two: &Dom) -> bool {
    let text = |node: &Dom| {
        let children = node.children();
        children.len() == 1 && children.first().is_some_and(|child| child.text().is_some())
    };
    let attributes = |node: &Dom| {
        let tag = node.opening_tag().unwrap_or_default();
        tag.split_once(' ').map(|(_, rest)| rest.to_owned())
    };
    text(one) && text(two) && attributes(one) == attributes(two)
}

/// Whether no other sign stands where the text of an element begins or ends.
fn unmarked(node: &Dom, end: bool) -> bool {
    let sign = emphasized(node);
    let mut inner = Some(node.clone());
    while let Some(node) = inner {
        if emphasized(&node).is_some_and(|other| Some(other) != sign) {
            return false;
        }
        inner = if end {
            node.last_child()
        } else {
            node.first_child()
        };
    }
    true
}

/// Whether an element shows words, and no blocks, pictures or line breaks between them.
fn worded(node: &Dom) -> bool {
    const TAGS: [&str; 12] = [
        "b", "strong", "i", "em", "u", "a", "span", "font", "small", "big", "sup", "sub",
    ];
    let mut words = false;
    let mut nodes = vec![node.clone()];
    while let Some(node) = nodes.pop() {
        match node.tag_name() {
            Some(tag) if TAGS.contains(&tag) => {
                if Node::Html(node.clone()).hidden() {
                    return false;
                }
                nodes.extend(std::iter::successors(node.first_child(), Dom::next_sibling));
            }
            Some(_) => return false,
            None => words |= node.text().is_some_and(|text| !text.trim().is_empty()),
        }
    }
    words
}

/// Bold and italic text. Programs write one text as several elements, side by side or one in the
/// other, and signs between these would split its words.
fn emphasis(handlers: &dyn Handlers, el: &Element) -> Option<HandlerResult> {
    let sign = emphasized(el.node);
    let same = |node: &Dom| emphasized(node) == sign;
    let around = std::iter::successors(el.node.parent(), Dom::parent)
        .take_while(|node| !matches!(node.tag_name(), None | Some("p" | "div" | "li" | "td")));
    // In code, a sign would be a part of the text.
    if el.context.literal || around.into_iter().any(|node| same(&node)) {
        return Some(handlers.walk_children_content(el.node, el.context).into());
    }
    let mut text = handlers.fallback(el)?.content;
    let sign = sign?;
    let joined = |next: &Dom, beyond: Option<Dom>, end: bool| {
        let apart = beyond.is_none_or(|beyond| !same(&beyond) || !combined(next, &beyond));
        // The signs of both sides would run into one another.
        let seam = || unmarked(el.node, end) || unmarked(next, !end);
        same(next) && apart && worded(next) && worded(el.node) && seam()
    };
    let next = el.node.next_sibling();
    if next.is_some_and(|next| joined(&next, next.next_sibling(), true))
        && let Some(end) = text.rfind(sign)
    {
        text.replace_range(end..end + sign.len(), "");
    }
    let last = el.node.prev_sibling();
    if last.is_some_and(|last| joined(&last, last.prev_sibling(), false))
        && let Some(start) = text.find(sign)
    {
        text.replace_range(start..start + sign.len(), "");
    }
    Some(text.into())
}

/// Whether a text begins with a block that is no paragraph. The converter escapes such signs in
/// the words of a page.
fn begins_block(text: &str) -> bool {
    let entry = text.trim_start_matches(|c: char| c.is_ascii_digit());
    let signs = ["*   ", "* * *", "> ", "```", "\0", "\u{1}"];
    entry.len() < text.len() && entry.starts_with(".  ")
        || signs.iter().any(|sign| text.starts_with(sign))
}

/// A line break does not end a heading, but a list or a table in it does.
fn heading(handlers: &dyn Handlers, el: &Element) -> Option<HandlerResult> {
    let block = |node: &Dom| {
        let blocks = ["ul", "ol", "dl", "pre", "blockquote", "hr", "table"];
        node.tag_name().is_some_and(|tag| blocks.contains(&tag))
    };
    if !el.context.is_inline() && el.node.find(block).is_some() {
        let body = handlers.walk_children_content(el.node, Context::BLOCK);
        let body = body.trim_matches('\n');
        let (words, below) = match begins_block(body) {
            true => ("", body),
            false => body.split_once("\n\n").unwrap_or((body, "")),
        };
        let level = usize::from(el.tag.as_bytes()[1] - b'0');
        let words = headline(&format!("{} {}", "#".repeat(level), line(words)));
        return Some(format!("{}\n\n{below}\n\n", words.unwrap_or_default()).into());
    }
    let text = handlers.fallback(el)?.content;
    if el.context.is_inline() || text.contains('\0') {
        return Some(text.into());
    }
    headline(&line(&text)).map(HandlerResult::from)
}

/// A heading of its own, unless it has no words
fn headline(text: &str) -> Option<String> {
    if text.trim_matches('#').trim().is_empty() {
        return None;
    }
    let (signs, words) = text.split_at(hashes(text));
    // A heading is bold as it is.
    let words = words.trim();
    let bold = words
        .strip_prefix("**")
        .and_then(|words| words.strip_suffix("**"))
        .filter(|words| !words.is_empty() && !words.contains("**"));
    Some(format!("\n\n{signs}{}\n\n", bold.unwrap_or(words)))
}

/// Headings that only their role tells from other paragraphs, and entries of lists that only
/// their style tells.
fn titled(handlers: &dyn Handlers, el: &Element) -> Option<HandlerResult> {
    if !el.context.is_inline()
        && let Some(entry) = lists::paragraph(handlers, el.node)
    {
        return Some(entry.into());
    }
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

/// Where a link leads, unless only a script or this page knows.
pub(super) fn target(href: &str) -> Option<String> {
    // The data of a picture can be written over many lines.
    let mut href = Cow::Borrowed(href.trim());
    if memchr::memchr3(b'\n', b'\r', b'\t', href.as_bytes()).is_some() {
        href = href.replace(['\n', '\r', '\t'], "").into();
    }
    let scheme = href.split(':').next().unwrap_or_default();
    if matches!(&*href, "" | "#")
        || ["javascript", "data", "vbscript"]
            .iter()
            .any(|name| scheme.trim().eq_ignore_ascii_case(name))
    {
        return None;
    }
    Some(address(&href).into_owned())
}

fn link(handlers: &dyn Handlers, el: &Element) -> Option<HandlerResult> {
    // Blocks inside of a link stay blocks.
    let body = handlers.walk_children_content(el.node, el.context);
    linked(el, body)
}

/// A page with a blank beside each button that touches a word or another element. It is a box, so its words
/// stand apart from those. The converter would even read two buttons that look alike as one.
pub(super) fn parted(page: Cow<'_, str>) -> Cow<'_, str> {
    let touches = |sign: Option<char>| {
        sign.is_some_and(|sign| sign.is_alphanumeric() || matches!(sign, '<' | '>'))
    };
    let (mut out, mut from) = (String::new(), 0);
    for at in memchr::memchr_iter(b'<', page.as_bytes()) {
        let begins = |name: &[u8]| {
            let tag = page.as_bytes()[at..].get(..name.len());
            tag.is_some_and(|tag| tag.eq_ignore_ascii_case(name))
        };
        let place = if begins(b"<button") {
            touches(page[..at].chars().next_back()).then_some(at)
        } else if begins(b"</button>") {
            let end = at + "</button>".len();
            touches(page[end..].chars().next()).then_some(end)
        } else {
            None
        };
        if let Some(place) = place.filter(|&place| place > from) {
            out.push_str(&page[from..place]);
            out.push(' ');
            from = place;
        }
    }
    if from == 0 {
        return page;
    }
    out.push_str(&page[from..]);
    out.into()
}

/// Image-map hotspot labels, linked when they point to a destination.
fn area(_: &dyn Handlers, el: &Element) -> Option<HandlerResult> {
    if !announced(el) {
        return None;
    }
    let words = attribute(el.node, "alt")
        .or_else(|| attribute(el.node, "aria-label"))
        .or_else(|| attribute(el.node, "title"))?;
    let url = el
        .node
        .attr("href")
        .and_then(|href| target(&href))
        .filter(|_| !el.context.literal);
    let text = match url {
        Some(url) => {
            let title = title(el, &words);
            let same = |address: &str| address.strip_suffix('/').unwrap_or(address) == words;
            if title.is_empty() && (same(&url) || url.strip_prefix("mailto:").is_some_and(same)) {
                literal(&words)
            } else {
                format!("[{}]({}{title})", label(&words), guarded(&url))
            }
        }
        None => literal(&words),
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
        let words = attribute(el.node, "aria-label").or_else(|| attribute(el.node, "title"));
        return Some(match words {
            Some(words) => format!("[{}]({})", label(&words), guarded(&url)).into(),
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
    let url = guarded(&url);
    Some(format!("{before}[{label}]({url}{title}){after}").into())
}

/// The same for a link in the cell of a table, whose words were written from `begin` on. A place in the
/// same page is no address there: a note has a link at its number in many cells.
pub(super) fn addressed(node: &Dom, words: &mut Words, begin: usize) {
    let url = node.attr("href").and_then(|href| target(&href));
    let Some(url) = url.filter(|url| !url.starts_with('#')) else {
        return;
    };
    if words.text[begin..].trim().is_empty()
        && let Some(label) = attribute(node, "aria-label").or_else(|| attribute(node, "title"))
    {
        words.text.push_str(&label);
    }
    words.link(begin, &url, true);
}

/// Whether a word goes on from one letter to the next. A capital behind a small letter begins a word: two
/// links to one address can also be a title and the line below it, which only a style parts.
pub(super) fn goes_on(before: Option<char>, after: Option<char>) -> bool {
    let (Some(before), Some(after)) = (before, after) else {
        return false;
    };
    before.is_alphabetic() && after.is_lowercase() || before.is_uppercase() && after.is_uppercase()
}

/// The text of a page with one link for the pieces of one: a link that stops in the middle of a word, and the
/// one right behind it that goes on with the word and leads to the same address. Editors and programs that
/// mark some letters leave a link so.
pub(super) fn joined(text: String) -> String {
    /// No longer address or label is looked for.
    const REACH: usize = 4_000;
    let (mut out, mut from) = (String::new(), 0);
    for at in memchr::memmem::find_iter(text.as_bytes(), b")[") {
        let near = text[..=at]
            .bytes()
            .rev()
            .take(REACH)
            .position(|b| b == b'\n');
        let line = text.floor_char_boundary(at + 1 - near.unwrap_or(REACH.min(at + 1)));
        let Some(begin) = text[line..at].rfind("](").map(|begin| line + begin) else {
            continue;
        };
        let (target, next) = (&text[begin..=at], &text[at + 2..]);
        let next = &next[..next.floor_char_boundary(REACH)];
        let label = next.find("](").map_or("", |end| &next[..end]);
        let same = !label.contains('\n') && next[label.len()..].starts_with(target);
        if same && goes_on(text[..begin].chars().next_back(), label.chars().next()) {
            out.push_str(&text[from..begin]);
            from = at + 2;
        }
    }
    if from == 0 {
        return text;
    }
    out.push_str(&text[from..]);
    out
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

/// Elements that display a still picture. A video has one only when it
/// names a poster, independently of its media sources.
pub(super) fn picture(node: &Dom) -> bool {
    match node.tag_name() {
        Some("img") => true,
        Some("input") => node
            .attr("type")
            .is_some_and(|kind| kind.eq_ignore_ascii_case("image")),
        Some("video") => node.attr("poster").is_some_and(|p| !p.trim().is_empty()),
        _ => false,
    }
}

pub(super) fn image(_: &dyn Handlers, el: &Element) -> Option<HandlerResult> {
    if !announced(el) {
        return None;
    }
    let get = |name| attribute(el.node, name);
    // A page that loads its pictures late keeps their place in `data-src`.
    let source = if el.tag == "video" { "poster" } else { "src" };
    let url = get(source).and_then(|src| target(&src)).or_else(|| {
        if el.tag != "img" {
            return None;
        }
        target(&get("data-src")?)
    });
    let alt = get("alt").or_else(|| get("title"));
    let words = alt.as_deref().unwrap_or_default();
    let Some(url) = url.filter(|_| !el.context.literal) else {
        return Some(literal(words).into());
    };
    let title = title(el, words);
    let words = label(words);
    let url = guarded(&url);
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
                "image"
                    if node.attr("aria-hidden").as_deref() != Some("true")
                        && !matches!(
                            node.attr("role").as_deref(),
                            Some("presentation" | "none")
                        ) =>
                {
                    node.attr("alt")
                        .or_else(|| node.attr("title"))
                        .unwrap_or_default()
                }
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
        let text = Node::Html(el.node.clone()).cell(&mut vec![], false).ok()?;
        let text = doctwill_core::marks::unmarked(&text);
        return Some(
            if el.context.literal {
                // A tag is no markup in code.
                scripts::plain(&text).into_owned()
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

/// Whether a table only places the parts of a page. A browser tells it by the same signs: nothing
/// in it is declared as data, and
/// - no cell has text of its own, only tables or pictures without words, or
/// - no row has two cells with something in them, so nothing stands beside anything, or
/// - only one row has, and a cell holds several blocks.
pub(super) fn arranges(table: &Node) -> bool {
    // Only the reader of a data table leaves out the columns that the page hides.
    if !hidden_columns(table).is_empty() {
        return false;
    }
    if matches!(table.attr("role").as_deref(), Some("presentation" | "none")) {
        return true;
    }
    let declared = |n: Node| matches!(n.tag(), "caption" | "thead" | "tfoot");
    let mut declared =
        table.number("border").is_some_and(|n| n > 0) || table.children().any(declared);
    let (mut cells, mut heads, mut columns) = (0, 0, 0);
    let (mut text, mut parts) = (false, false);
    for row in row_groups(table).into_iter().flatten() {
        let mut filled = 0;
        for cell in row.children().filter(|n| !n.gone()) {
            match cell.tag() {
                "th" => heads += 1,
                "td" => (),
                _ => continue,
            }
            cells += 1;
            let own = shows(&cell, false);
            text |= own;
            filled += usize::from(own || shows(&cell, true));
            parts = parts || blocks(&cell, 2) > 1;
        }
        columns += usize::from(filled > 1);
        // A header cell names what other cells hold.
        declared |= heads > 0 && cells > heads;
        if cells > 1 && declared || text && columns > 1 {
            return false;
        }
    }
    cells == 1 || !declared && (!text || columns == 0 || columns == 1 && parts)
}

/// Whether anything in an element shows: words, the words of a picture, or a field. With `tables`,
/// also in the tables inside.
fn shows(node: &Node, tables: bool) -> bool {
    if node.hidden() {
        return node.lit().iter().any(|part| shows(part, tables));
    }
    node.children().any(|child| {
        if let Node::Html(n) = &child
            && let Some(text) = n.text()
        {
            return !super::blank(&text);
        }
        match child.tag() {
            "" => false,
            "table" if !tables => false,
            _ if child.gone() || child.copy() => false,
            "img" | "area" | "input" | "select" | "svg" | "math" => {
                child.value(&mut vec![]).is_ok_and(|text| !text.is_empty())
            }
            _ => shows(&child, tables),
        }
    })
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
        let mut add = |text: &str| {
            if !text.trim().is_empty() {
                parts.push(text.trim_matches('\n').to_owned());
            }
        };
        if Node::Html(child.clone()).hidden() {
            for part in super::unseen::islands(&child) {
                let result = handlers.handle(&part, Context::BLOCK);
                result.iter().for_each(|result| add(&result.content));
            }
            continue;
        }
        match child.tag_name() {
            Some("thead" | "tbody" | "tfoot" | "tr") => cells(handlers, &child, parts),
            Some("td" | "th" | "caption") => {
                add(&handlers.walk_children_content(&child, Context::BLOCK));
            }
            _ => {}
        }
    }
}
