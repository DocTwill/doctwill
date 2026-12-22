//! XML of any vocabulary. No value appears without the element that holds it:
//! a run of short records becomes a grid, any other element one block of
//! `name: value` lines under its path. Path, slash and label join to the XPath
//! of a value by local names, so a quoted line can be found in the file again.
use super::{Node, Plan, Words, citations, fenced, formula, html, numeral, paragraph, xhtml};
use doctwill_core::{Builder, Error, Format, Kind, Result, Source, invalid};
use doctwill_renderers::Grid;
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    fmt,
};

type Element<'a> = roxmltree::Node<'a, 'a>;

const MAX_DEPTH: usize = 160;
/// Records in a row from which columns read better than labelled lines.
const MIN_ROWS: usize = 10;
/// A grid needs records that fit one line of text on average.
const ROW_WIDTH: usize = 120;
/// Values in a grid record. Wider records stay labelled.
const MAX_VALUES: usize = 64;
/// Characters after which a long element starts another block under its path.
const BLOCK: usize = 2000;
/// Values of a group that still fit the block of the element around it.
const FOLD: u32 = 8;
/// Levels below a section within which its running text has to begin.
const NEAR: u8 = 4;
const SCHEMA: &str = "http://www.w3.org/2001/XMLSchema-instance";
const XML: &str = "http://www.w3.org/XML/1998/namespace";
const ATOM: &str = "http://www.w3.org/2005/Atom";
const RSS: &str = "http://purl.org/rss/1.0/";
const RSS_CONTENT: &str = "http://purl.org/rss/1.0/modules/content/";

fn name<'a>(node: Element<'a>) -> &'a str {
    node.tag_name().name()
}

fn elements<'a>(node: Element<'a>) -> impl Iterator<Item = Element<'a>> {
    node.children().filter(|n| n.is_element())
}

fn filled(node: Element) -> bool {
    node.is_text() && node.text().is_some_and(|s| !s.trim().is_empty())
}

/// Attributes that carry data. Validation and white space hints do not.
fn attributes<'a>(node: Element<'a>) -> impl Iterator<Item = (&'a str, &'a str)> {
    node.attributes()
        .filter(|a| {
            a.namespace() != Some(SCHEMA)
                && !(a.namespace() == Some(XML) && matches!(a.name(), "space" | "base"))
        })
        .map(|a| (a.name(), a.value().trim()))
        .filter(|(_, value)| !value.is_empty())
}

fn heading(tag: &str) -> bool {
    matches!(tag, "heading" | "title" | "Title" | "head" | "name")
}

/// Divisions of a document in common vocabularies.
fn division(tag: &str) -> bool {
    matches!(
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
            | "P1group"
            | "provision"
            | "subsection"
            | "paragraph"
            | "references"
            | "ref-list"
            | "bibliography"
    )
}

/// Paragraphs that say what kind of advice they are only by their name.
fn warning(tag: &str) -> bool {
    matches!(
        tag,
        "caution" | "danger" | "important" | "note" | "notice" | "tip" | "warning"
    )
}

/// Numbered lines of business documents.
fn entry_line(tag: &str) -> bool {
    matches!(
        tag,
        "InvoiceLine"
            | "OrderLine"
            | "DespatchLine"
            | "CreditNoteLine"
            | "ReceiptLine"
            | "LineItem"
    )
}

/// Formatting that can make up a whole title or paragraph by itself.
fn format(tag: &str) -> bool {
    matches!(
        tag,
        "a" | "b"
            | "bold"
            | "break"
            | "br"
            | "em"
            | "emphasis"
            | "eref"
            | "ext-link"
            | "hi"
            | "i"
            | "italic"
            | "link"
            | "literal"
            | "monospace"
            | "named-content"
            | "sc"
            | "span"
            | "strong"
            | "styled-content"
            | "sub"
            | "sup"
            | "tt"
            | "u"
            | "ulink"
            | "xref"
    )
}

/// Database exports also say `table` and `row`. Only grids have cells.
pub(super) fn grid(node: Element) -> bool {
    let rows = |part: Element| {
        elements(part).any(|row| {
            matches!(name(row), "tr" | "row")
                && elements(row).any(|cell| matches!(name(cell), "td" | "th" | "entry"))
        })
    };
    let body = |part: Element| {
        rows(part)
            || elements(part)
                .any(|group| matches!(name(group), "thead" | "tbody" | "tfoot") && rows(group))
    };
    matches!(name(node), "table" | "informaltable" | "tgroup")
        && (body(node) || elements(node).any(|group| name(group) == "tgroup" && body(group)))
}

/// Elements that show code or what a person types, whose tags are content.
fn code(tag: &str) -> bool {
    matches!(
        tag,
        "artwork"
            | "code"
            | "codeblock"
            | "codeph"
            | "computeroutput"
            | "kbd"
            | "listing"
            | "literal"
            | "literallayout"
            | "pre"
            | "preformat"
            | "programlisting"
            | "samp"
            | "screen"
            | "sourcecode"
            | "synopsis"
            | "tt"
            | "userinput"
            | "verbatim"
            | "xmp"
    )
}

/// Whether a value is HTML source, to be read as a page. Its place decides
/// first: `type="html"`, an RSS description and `content:encoded` hold HTML,
/// while `type="text"`, Atom text, whose type may be left out, and code keep
/// their value as written. Elsewhere a value counts when it is plainly HTML.
fn source(node: Element, text: &str) -> bool {
    let tag = node.tag_name();
    match node.attribute("type") {
        Some("html" | "text/html") => return true,
        Some("text" | "plain" | "text/plain") => return false,
        None if tag.namespace() == Some(ATOM) => return false,
        _ => {}
    }
    if code(tag.name()) {
        return false;
    }
    let feed = match (tag.namespace(), tag.name()) {
        (Some(RSS_CONTENT), "encoded") | (Some(RSS), "description") => true,
        (None, "description") => {
            node.document().root_element().tag_name().name() == "rss"
                && node
                    .parent_element()
                    .is_some_and(|parent| matches!(name(parent), "channel" | "item"))
        }
        _ => false,
    };
    xhtml::markup(text, feed)
}

/// Listings, whose line ends and spaces are content.
fn listing(node: Element) -> bool {
    let lines = || {
        node.children()
            .any(|n| n.is_text() && n.text().is_some_and(|s| s.trim().contains('\n')))
    };
    match name(node) {
        "artwork" | "literallayout" | "preformat" | "programlisting" | "screen" | "sourcecode"
        | "verbatim" => node.children().any(filled),
        "code" | "pre" => lines(),
        _ => node.attribute((XML, "space")) == Some("preserve") && lines(),
    }
}

/// `<field name="price">` and the like name their columns in an attribute.
fn key<'a>(node: Element<'a>) -> Option<(&'a str, &'a str)> {
    if elements(node).next().is_some() || !node.children().any(filled) {
        return None;
    }
    ["name", "key"].into_iter().find_map(|attr| {
        let value = node.attribute(attr)?.trim();
        (!value.is_empty() && value.len() <= 128 && !value.contains(['\'', '\n']))
            .then_some((attr, value))
    })
}

/// The form of a formula or picture to read when a file holds several.
pub(super) fn alternative<'a>(node: Element<'a>) -> Option<Element<'a>> {
    if name(node) != "alternatives" {
        return None;
    }
    let find = |tag| elements(node).find(|n| name(*n) == tag);
    find("math")
        .or_else(|| find("tex-math"))
        .or_else(|| find("table"))
        .or_else(|| elements(node).next())
}

/// An attribute by its local name, as in `xlink:href`.
fn attribute<'a>(node: Element<'a>, names: &[&str]) -> Option<&'a str> {
    names.iter().find_map(|name| {
        node.attributes()
            .find(|a| a.name() == *name && !a.value().trim().is_empty())
            .map(|a| a.value().trim())
    })
}

fn link(tag: &str) -> bool {
    matches!(
        tag,
        "a" | "cite"
            | "cross-ref"
            | "eref"
            | "ext-link"
            | "link"
            | "ptr"
            | "ref"
            | "relref"
            | "ulink"
            | "uri"
            | "xref"
    )
}

/// What an element without text of its own shows to a reader: the target of
/// an empty reference, or the formula inside of a complete TeX document.
pub(super) fn reference(node: Element) -> Option<String> {
    let tag = name(node);
    if tag == "tex-math" {
        let (_, body) = node.text()?.split_once("\\begin{document}")?;
        let body = body.split("\\end{document}").next().unwrap_or_default();
        return Some(body.trim().to_owned());
    }
    if !link(tag) || node.children().any(|n| n.is_element() || filled(n)) {
        return None;
    }
    let target = attribute(
        node,
        &["derivedContent", "target", "href", "url", "rid", "linkend"],
    )?;
    Some(if target.contains("://") {
        target.to_owned()
    } else {
        format!("[{}]", target.trim_start_matches('#'))
    })
}

/// Add to an element within text, written from `begin`, what its attributes
/// say about the words: their unit, or where a link leads.
pub(super) fn annotate(node: Element, words: &mut Words, begin: usize) {
    let tag = name(node);
    if matches!(tag, "fn" | "footnote") {
        let note = words.text.split_off(begin);
        let note = note.split_whitespace().collect::<Vec<_>>().join(" ");
        if !note.is_empty() {
            words.text.push_str(&format!(" [{note}]"));
        }
        return;
    }
    if words.links
        && link(tag)
        && let Some(url) = attribute(node, &["href", "url", "target"])
        && ["http://", "https://", "ftp://", "mailto:"]
            .iter()
            .any(|scheme| url.starts_with(scheme))
        && !url.contains(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '(' | ')'))
    {
        let label = words.text[begin..].trim();
        if !label.is_empty() && !url.ends_with(label) {
            words.text.insert(begin, '[');
            words.text.push_str(&format!("]({url})"));
        }
    }
    for unit in ["unit", "units", "uom", "unitCode", "currency", "currencyID"] {
        if let Some(value) = node.attribute(unit)
            && words.text.len() > begin
        {
            words.text.push_str(&format!(" [{unit}={value}]"));
        }
    }
}

/// Entries of a bibliography: one record each, however deep their fields are.
fn citation(tag: &str) -> bool {
    matches!(
        tag,
        "bibl" | "biblStruct" | "biblioentry" | "citation" | "ref" | "reference" | "us-citation"
    )
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Role {
    /// No elements inside.
    #[default]
    Value,
    /// Text with formatting, links or formulas inside.
    Words,
    /// Text interrupted by tables, lists or code.
    Broken,
    Group,
    Section,
    List {
        ordered: bool,
    },
    Grid,
    Code,
    Html,
}

/// The strongest reason why the content of an element takes several blocks.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
enum Split {
    #[default]
    None,
    Sections,
    Blocks,
}

#[derive(Clone, Copy, Default)]
struct Shape {
    role: Role,
    split: Split,
    /// Levels down to the nearest running text.
    words: u8,
    /// Values inside, with those of attributes.
    values: u32,
    titled: bool,
}

/// Classify every element once, children first.
fn shapes(document: &roxmltree::Document) -> Vec<Shape> {
    let nodes = document.descendants();
    let mut shapes = vec![Shape::default(); nodes.len()];
    for node in nodes.rev().filter(|n| n.is_element()) {
        // Entries of one feed are all sections, also those without paragraphs.
        let sections: HashSet<_> = elements(node)
            .filter(|n| shapes[n.id().get_usize()].role == Role::Section)
            .map(name)
            .collect();
        for child in elements(node).filter(|n| sections.contains(name(*n))) {
            let shape = &mut shapes[child.id().get_usize()];
            if shape.role == Role::Group && shape.titled {
                shape.role = Role::Section;
                shape.split = shape.split.max(Split::Sections);
            }
        }
        shapes[node.id().get_usize()] = shape(node, &shapes);
    }
    shapes
}

fn shape(node: Element, known: &[Shape]) -> Shape {
    let tag = name(node);
    let of = |n: Element| known[n.id().get_usize()];
    let text = node.children().any(filled);
    let mut shape = Shape {
        values: (attributes(node).count() + usize::from(text)) as u32,
        words: u8::MAX,
        ..Shape::default()
    };
    for child in elements(node) {
        let inner = of(child);
        shape.values = shape.values.saturating_add(inner.values);
        shape.split = shape.split.max(inner.split);
        if name(child) == "caption" {
            // It names a whole figure or table, not a place within text.
            shape.split = Split::Blocks;
        }
        let words = if inner.role == Role::Section {
            0
        } else {
            inner.words
        };
        shape.words = shape.words.min(words.saturating_add(1));
    }
    let simple = |n: Element| matches!(of(n).role, Role::Value | Role::Words);
    let formatted = || elements(node).all(|n| format(name(n)) || of(n).role == Role::Words);
    let titles = || elements(node).filter(|n| heading(name(*n)) && simple(*n));
    // The name of a person or product is no title, except in a division.
    shape.titled = titles().any(|n| name(n) != "name");
    let empty = elements(node).next().is_none();
    let role = if node.tag_name().namespace() == Some(xhtml::NAMESPACE) {
        Role::Html
    } else if grid(node) {
        Role::Grid
    } else if empty && listing(node) {
        Role::Code
    } else if empty {
        if text && (paragraph(tag) || formula(tag)) {
            shape.words = 0;
        }
        return shape;
    } else if text && shape.split != Split::None {
        Role::Broken
    } else if shape.split == Split::None
        && (text || formula(tag) || (paragraph(tag) || heading(tag)) && formatted())
    {
        Role::Words
    } else if let Some(ordered) = list(node, of) {
        Role::List { ordered }
    } else if entry_line(tag)
        || division(tag) && (titles().next().is_some() || shape.words <= NEAR)
        || tag != "caption" && shape.titled && shape.words <= NEAR
    {
        shape.split = shape.split.max(Split::Sections);
        shape.role = Role::Section;
        return shape;
    } else {
        shape.role = Role::Group;
        return shape;
    };
    shape.role = role;
    shape.words = 0;
    if role != Role::Words {
        shape.split = Split::Blocks;
    }
    shape
}

fn item(tag: &str) -> bool {
    matches!(tag, "li" | "item" | "listitem" | "list-item")
}

/// The way a list in JATS, DocBook or RFC XML numbers its entries.
fn numbering(node: Element) -> Option<&'static str> {
    let names = ["list-type", "numeration", "type"];
    let style = names.into_iter().find_map(|name| node.attribute(name))?;
    Some(match style {
        "order" | "ordered" | "number" | "numbers" | "arabic" | "1" => "1",
        "a" | "alpha-lower" | "loweralpha" => "a",
        "A" | "alpha-upper" | "upperalpha" => "A",
        "i" | "roman-lower" | "lowerroman" => "i",
        "I" | "roman-upper" | "upperroman" => "I",
        _ => return None,
    })
}

/// The numbering of a list of text. A list of records is data.
fn list(node: Element, of: impl Fn(Element) -> Shape) -> Option<bool> {
    let ordered = match name(node) {
        "ul" | "itemizedlist" | "simplelist" | "dl" | "def-list" | "variablelist" => false,
        "ol" | "orderedlist" => true,
        "list" => numbering(node).is_some(),
        "def-item" | "varlistentry" => false,
        _ => return None,
    };
    let text = |entry: Element| {
        let tag = name(entry);
        let shape = of(entry);
        match shape.role {
            _ if matches!(tag, "dt" | "dd" | "term" | "def" | "t") => true,
            Role::List { .. } => true,
            // Codes and the like are lost in a list of plain names.
            Role::Value => item(tag) && (tag != "item" || attributes(entry).all(|a| a.0 == "id")),
            Role::Words | Role::Broken => item(tag),
            Role::Group | Role::Section => item(tag) && shape.words <= 1,
            _ => false,
        }
    };
    let mut entries = elements(node).filter(|n| !heading(name(*n)));
    (text(entries.next()?) && entries.all(text)).then_some(ordered)
}

/// Columns in a fixed-width view. East Asian characters take two.
fn width(text: &str) -> usize {
    text.chars()
        .map(|c| if c < '\u{1100}' { 1 } else { 2 })
        .sum()
}

/// Position of each child among siblings of the same name, as XPath counts it.
struct Steps<'a> {
    totals: HashMap<&'a str, usize>,
    seen: HashMap<&'a str, usize>,
}

impl<'a> Steps<'a> {
    fn new(node: Element<'a>) -> Self {
        let mut totals = HashMap::new();
        for child in elements(node) {
            *totals.entry(name(child)).or_insert(0) += 1;
        }
        Self {
            totals,
            seen: HashMap::new(),
        }
    }

    /// Count siblings that are written together. Returns those before them.
    fn skip(&mut self, tag: &'a str, count: usize) -> usize {
        let seen = self.seen.entry(tag).or_insert(0);
        *seen += count;
        *seen - count
    }

    fn next(&mut self, node: Element<'a>) -> String {
        let tag = name(node);
        let before = self.skip(tag, 1);
        match key(node) {
            Some((attr, value)) => format!("{tag}[@{attr}='{value}']"),
            None if self.totals.get(tag).is_some_and(|n| *n > 1) => {
                format!("{tag}[{}]", before + 1)
            }
            None => tag.to_owned(),
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Scope {
    level: u8,
    depth: usize,
    /// Inside a document division, where attributes describe layout.
    document: bool,
    /// Inside a bibliography entry, where nothing is running text.
    record: bool,
    /// A paragraph needs no label here.
    bare: bool,
}

impl Scope {
    fn deeper(self) -> Result<Self> {
        if self.depth == MAX_DEPTH {
            return Err(Error::Limit("markup_depth", MAX_DEPTH));
        }
        Ok(Self {
            depth: self.depth + 1,
            ..self
        })
    }
}

/// Steps down to an element: from the top of the file, if the first one is
/// empty, or from the element its block is about. They are joined only when
/// written, because names can be long and many elements print nothing.
#[derive(Clone, Copy)]
struct Path<'p> {
    above: Option<&'p Path<'p>>,
    step: &'p str,
}

impl<'p> Path<'p> {
    fn new(step: &'p str) -> Self {
        Self { above: None, step }
    }

    fn join(&'p self, step: &'p str) -> Self {
        Self {
            above: Some(self),
            step,
        }
    }
}

impl fmt::Display for Path<'_> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        if let Some(above) = self.above {
            write!(f, "{above}/")?;
        }
        f.write_str(self.step)
    }
}

/// Lines of one element that are not written yet.
#[derive(Default)]
struct Fields {
    lines: Vec<String>,
    size: usize,
}

/// Stands for a backslash that only Markdown needs while the text of a block is put together. The
/// text of XML itself has no escapes, that of HTML inside it has, and no XML holds this character.
const ESCAPE: &str = "\u{2}";

/// A line of HTML with its escapes told apart from the backslashes of its own.
fn marked(line: Cow<'_, str>) -> String {
    let line = line.into_owned();
    if line.contains(ESCAPE) {
        return line.replace(ESCAPE, "");
    }
    let escapes = doctwill_core::plain::escapes(&line);
    let mut bytes = line.into_bytes();
    for at in escapes {
        bytes[at] = ESCAPE.as_bytes()[0];
    }
    String::from_utf8(bytes).expect("one ASCII sign in the place of another")
}

struct Walk<'a, 'o> {
    out: &'o mut Builder,
    source: &'a str,
    shapes: Vec<Shape>,
    links: citations::Xml,
    html: Option<html::Reader>,
    /// Table cells still allowed in this document.
    left: usize,
}

impl<'a> Walk<'a, '_> {
    fn shape(&self, node: Element) -> Shape {
        self.shapes[node.id().get_usize()]
    }

    fn block(&mut self, text: &str, kind: Kind, level: Option<u8>) -> Result<()> {
        let index = self.out.doc.blocks.len();
        let source = Source::Element { element: index + 1 };
        if !text.contains(ESCAPE) {
            return self.out.block(text, kind, source, level);
        }
        let markdown = text.replace(ESCAPE, "\\");
        self.out.block(&markdown, kind, source, level)?;
        let plain = text.replace(ESCAPE, "");
        self.out.doc.unescaped.insert(index, plain);
        Ok(())
    }

    /// Note identifiers inside of `node` at the block written next. Pending
    /// fields count as that block, because they are flushed before any other.
    fn visit(&mut self, node: Element<'a>) -> Result<()> {
        self.links.visit(node, self.out.doc.blocks.len(), true)
    }

    /// Add a line to the block of `path`. A long element takes several blocks.
    fn line(&mut self, line: String, path: &Path, fields: &mut Fields) -> Result<()> {
        fields.size += line.chars().count();
        fields.lines.push(line);
        if fields.size < BLOCK {
            return Ok(());
        }
        self.flush(path, fields)
    }

    fn flush(&mut self, path: &Path, fields: &mut Fields) -> Result<()> {
        if fields.lines.is_empty() {
            return Ok(());
        }
        let mut text = if path.above.is_none() {
            String::new()
        } else {
            format!("**{path}**")
        };
        for line in fields.lines.drain(..) {
            if !text.is_empty() {
                text.push_str("  \n");
            }
            text.push_str(&line.replace('\n', "  \n"));
        }
        fields.size = 0;
        self.block(&text, Kind::Text, None)
    }

    /// Every value of a record by relative path. None when a path repeats or
    /// a value needs more than a cell, such as several lines.
    fn record(&self, node: Element<'a>) -> Result<Option<Vec<(String, String)>>> {
        let mut values: Vec<(String, String)> = vec![];
        let mut stack = vec![(node, String::new(), 0)];
        while let Some((node, label, depth)) = stack.pop() {
            let join = |step: &str| {
                if label.is_empty() {
                    step.to_owned()
                } else {
                    format!("{label}/{step}")
                }
            };
            let known = key(node).map(|k| k.0);
            let mut cells: Vec<_> = attributes(node)
                .filter(|(attr, _)| label.is_empty() || Some(*attr) != known)
                .map(|(attr, value)| (join(&format!("@{attr}")), value.to_owned()))
                .collect();
            match self.shape(node).role {
                Role::Value | Role::Words => {
                    let text = Node::Xml(node).prose()?;
                    if text.contains('\n') || source(node, &text) {
                        return Ok(None);
                    }
                    if !text.is_empty() {
                        if label.is_empty() {
                            return Ok(None);
                        }
                        cells.insert(0, (label.clone(), text));
                    }
                }
                Role::Group | Role::Section
                    if depth < 6 && elements(node).nth(MAX_VALUES).is_none() =>
                {
                    let children = node.children().rev().filter(|n| n.is_element());
                    for child in children.filter(|n| self.shape(*n).values > 0) {
                        let step = match key(child) {
                            Some((attr, value)) => format!("{}[@{attr}='{value}']", name(child)),
                            None => name(child).to_owned(),
                        };
                        stack.push((child, join(&step), depth + 1));
                    }
                }
                _ => return Ok(None),
            }
            for (label, value) in cells {
                if values.len() == MAX_VALUES || values.iter().any(|(old, _)| *old == label) {
                    return Ok(None);
                }
                values.push((label, value));
            }
        }
        Ok(Some(values))
    }

    /// Show records in columns if they are short and have similar fields.
    fn records(
        &mut self,
        rows: &[Element<'a>],
        before: usize,
        path: &Path,
        fields: &mut Fields,
    ) -> Result<bool> {
        let mut labels = vec![String::new()];
        let mut columns = HashMap::new();
        let mut cells = vec![];
        let mut size = 0;
        for row in rows {
            let Some(values) = self.record(*row)? else {
                return Ok(false);
            };
            let mut line = vec![];
            for (label, value) in values {
                size += width(&value);
                let column = *columns.entry(label).or_insert_with_key(|label| {
                    labels.push(label.clone());
                    labels.len() - 1
                });
                line.push((column, value));
            }
            if size > ROW_WIDTH * rows.len() {
                return Ok(false);
            }
            cells.push(line);
        }
        let total = labels.len().saturating_mul(rows.len() + 1);
        let count: usize = cells.iter().map(Vec::len).sum();
        if count == 0 || count * 2 < (labels.len() - 1) * rows.len() || total > self.left {
            return Ok(false);
        }
        self.flush(path, fields)?;
        let place = path.join(name(rows[0]));
        labels[0] = place.to_string();
        self.left -= total;
        // References point to the table, not to one of its rows.
        let start = self.out.doc.blocks.len();
        let source = Source::Element { element: start + 1 };
        let height = rows.len() + 1;
        let mut grid = Grid::new(self.out, source.clone(), height, labels.len(), vec![], None)?;
        grid.row(self.out, &labels, source.clone())?;
        let mut line = vec![String::new(); labels.len()];
        for (i, (row, values)) in rows.iter().zip(cells).enumerate() {
            line.iter_mut().for_each(String::clear);
            line[0] = format!("{place}[{}]", before + i + 1);
            for (column, value) in values {
                line[column] = value;
            }
            self.links.visit(*row, start, true)?;
            grid.row(self.out, &line, source.clone())?;
        }
        grid.finish(self.out)?;
        Ok(true)
    }

    /// Write what an element holds, with its own values grouped in blocks.
    fn children(
        &mut self,
        node: Element<'a>,
        used: &[Element<'a>],
        path: &Path,
        scope: Scope,
    ) -> Result<()> {
        let mut scope = scope.deeper()?;
        let mut fields = Fields::default();
        for (attr, value) in self.facts(node, scope) {
            self.line(format!("@{attr}: {value}"), path, &mut fields)?;
        }
        let items: Vec<_> = elements(node).collect();
        // `content` beside `author` is a field. Among its like it is text.
        scope.bare = !scope.record
            && (scope.document
                || !items.iter().any(|n| {
                    self.shape(*n).role == Role::Value && !paragraph(name(*n)) && !used.contains(n)
                }));
        let mut steps = Steps::new(node);
        let (mut at, mut tried) = (0, 0);
        while let Some(&child) = items.get(at) {
            let tag = name(child);
            if at >= tried {
                let run = items[at..]
                    .iter()
                    .take_while(|n| name(**n) == tag && self.tabular(**n));
                tried = at + run.count();
                let rows = &items[at..tried];
                if rows.len() >= MIN_ROWS {
                    let before = steps.skip(tag, 0);
                    if self.records(rows, before, path, &mut fields)? {
                        steps.skip(tag, rows.len());
                        at = tried;
                        continue;
                    }
                }
            }
            at += 1;
            let step = steps.next(child);
            if !used.contains(&child) {
                self.element(child, &step, path, scope, &mut fields)?;
            }
        }
        self.flush(path, &mut fields)
    }

    fn element(
        &mut self,
        node: Element<'a>,
        step: &str,
        path: &Path,
        scope: Scope,
        fields: &mut Fields,
    ) -> Result<()> {
        let tag = name(node);
        let role = self.shape(node).role;
        match role {
            Role::Value | Role::Words => {
                let text = paragraph(tag) || formula(tag);
                if scope.record || !(scope.bare && text || scope.document && heading(tag)) {
                    return self.field(node, &Path::new(step), path, scope, fields);
                }
            }
            Role::Group if !(scope.document && warning(tag)) => {
                return self.group(node, step, path, scope, fields);
            }
            Role::Section if scope.record => return self.group(node, step, path, scope, fields),
            _ => {}
        }
        self.flush(path, fields)?;
        let before = self.out.doc.blocks.len();
        let place = path.join(step);
        let labelled = match role {
            Role::List { .. } | Role::Code => true,
            Role::Broken => !paragraph(tag) || !scope.bare,
            _ => false,
        };
        if labelled && !scope.document {
            self.block(&format!("**{place}**"), Kind::Text, None)?;
        }
        match role {
            Role::Value | Role::Words if heading(tag) => {
                let text = self.label(node)?;
                if !text.is_empty() {
                    self.visit(node)?;
                    let level = (scope.level + 1).min(6);
                    let mark = "#".repeat(level as usize);
                    self.block(&format!("{mark} {text}"), Kind::Heading, Some(level))?;
                }
                return Ok(());
            }
            Role::Value | Role::Words => return self.paragraph(node, ""),
            Role::Group => self.broken(node, &format!("**{tag}**: "), &place, scope, 0)?,
            Role::Section => return self.section(node, &place, scope),
            Role::Code => return self.listing(node),
            Role::Grid => return self.grid(node),
            Role::Broken => self.broken(node, "", &place, scope, 0)?,
            Role::List { ordered } => self.list(node, ordered, &place, scope, 0)?,
            Role::Html => {
                let source = &self.source[node.range()];
                let html = xhtml::rewrite(source, &xhtml::prefixes(node));
                let page = self.html(html.as_deref().unwrap_or(source))?;
                page.write(self.out)?;
            }
        }
        if self.out.doc.blocks.len() > before {
            self.links.visit(node, before, false)?;
        }
        Ok(())
    }

    /// Whether elements of this kind may become rows. Sections stay apart.
    fn tabular(&self, node: Element<'a>) -> bool {
        let shape = self.shape(node);
        match shape.role {
            Role::Value | Role::Group => true,
            Role::Section => {
                let tag = name(node);
                !entry_line(tag) && !(division(tag) && shape.words <= NEAR)
            }
            _ => false,
        }
    }

    /// Attributes of a container, unless they describe the layout of text.
    fn facts(&self, node: Element<'a>, scope: Scope) -> Vec<(&'a str, &'a str)> {
        let text = !scope.record && self.shape(node).words <= NEAR;
        attributes(node)
            .filter(|(attr, _)| !scope.document || !text && *attr != "id")
            .collect()
    }

    fn group(
        &mut self,
        node: Element<'a>,
        step: &str,
        path: &Path,
        scope: Scope,
        fields: &mut Fields,
    ) -> Result<()> {
        let shape = self.shape(node);
        let alone = shape.values == 1 || shape.values <= FOLD && !step.ends_with(']');
        let fold = if scope.record {
            shape.split != Split::Blocks
        } else {
            alone && shape.split == Split::None && !(scope.document && shape.words <= NEAR)
        };
        if fold && path.above.is_some() {
            return self.fold(node, &Path::new(step), path, scope, fields);
        }
        self.flush(path, fields)?;
        let before = self.out.doc.blocks.len();
        let find =
            |tag| elements(node).find(|n| name(*n) == tag && self.shape(*n).split == Split::None);
        let mut caption = vec![];
        if let Some(text) = find("caption") {
            caption.extend(find("label"));
            caption.push(text);
            let mut text = vec![];
            for part in &caption {
                self.visit(*part)?;
                text.push(self.label(*part)?);
            }
            self.block(text.join(" ").trim(), Kind::Caption, None)?;
        }
        let scope = Scope {
            record: scope.record || citation(name(node)),
            ..scope
        };
        self.children(node, &caption, &path.join(step), scope)?;
        if self.out.doc.blocks.len() > before {
            self.links.visit(node, before, false)?;
        }
        Ok(())
    }

    /// Write a small group as further lines of the element around it.
    fn fold(
        &mut self,
        node: Element<'a>,
        label: &Path,
        path: &Path,
        scope: Scope,
        fields: &mut Fields,
    ) -> Result<()> {
        let scope = scope.deeper()?;
        self.links.visit(node, self.out.doc.blocks.len(), false)?;
        for (attr, value) in self.facts(node, scope) {
            self.line(format!("{label}/@{attr}: {value}"), path, fields)?;
        }
        let mut steps = Steps::new(node);
        for child in elements(node) {
            let step = steps.next(child);
            let label = label.join(&step);
            if matches!(self.shape(child).role, Role::Group | Role::Section) {
                self.fold(child, &label, path, scope, fields)?;
            } else {
                self.field(child, &label, path, scope, fields)?;
            }
        }
        Ok(())
    }

    /// One line of a block.
    fn field(
        &mut self,
        node: Element<'a>,
        label: &Path,
        path: &Path,
        scope: Scope,
        fields: &mut Fields,
    ) -> Result<()> {
        let known = key(node).map(|k| k.0);
        let mut notes = String::new();
        for (attr, value) in attributes(node) {
            if Some(attr) != known && (!scope.document || attr != "id") {
                notes.push_str(&format!(" [{attr}={value}]"));
            }
        }
        let mut text = Node::Xml(node).prose()?;
        // Between paragraphs, an empty element is a mark for the typesetter.
        // Only the file it may name can be read.
        if text.is_empty()
            && scope.bare
            && scope.document
            && node
                .parent_element()
                .is_some_and(|n| self.shape(n).words <= 1)
        {
            notes.clear();
            text.push_str(attribute(node, &["href", "src", "fileref", "url"]).unwrap_or_default());
        }
        if let Some(page) = self.page(node, &text)? {
            if let Some(line) = page.line() {
                text = marked(line);
            } else {
                self.flush(path, fields)?;
                self.visit(node)?;
                self.block(&format!("**{path}/{label}**{notes}"), Kind::Text, None)?;
                return page.write(self.out);
            }
        }
        if !text.is_empty() || !notes.is_empty() {
            self.visit(node)?;
            text.push_str(&notes);
            self.line(format!("{label}: {}", text.trim_start()), path, fields)?;
        }
        Ok(())
    }

    fn section(&mut self, node: Element<'a>, path: &Path, scope: Scope) -> Result<()> {
        let tag = name(node);
        let simple = |n: &Element| matches!(self.shape(*n).role, Role::Value | Role::Words);
        let number = elements(node).filter(simple).find(|n| {
            let tag = name(*n);
            matches!(tag, "label" | "num" | "Number" | "Pnumber")
                || entry_line(name(node)) && tag == "ID"
        });
        // Several headings divide the text of a section. None is its title.
        let mut titles = elements(node).filter(|n| heading(name(*n))).filter(simple);
        let title = titles.next().filter(|_| titles.next().is_none());
        let used: Vec<_> = number.into_iter().chain(title).collect();
        let attribute = |names: &[&str]| {
            names
                .iter()
                .find_map(|attr| node.attribute(*attr))
                .map_or("", str::trim)
                .to_owned()
        };
        let mut label = [String::new(), String::new()];
        for (part, (node, names)) in label.iter_mut().zip([
            (number, &["num", "n"][..]),
            (title, &["title", "name", "label"][..]),
        ]) {
            *part = match node {
                Some(node) => self.label(node)?,
                None => attribute(names),
            };
        }
        // A journal article keeps its title in the matter before the text.
        if label[1].is_empty() && tag == "article" {
            let path = ["front", "article-meta", "title-group", "article-title"];
            let place = path.iter().try_fold(node, |node, step| {
                elements(node).find(|n| name(*n) == *step)
            });
            if let Some(title) = place {
                label[1] = self.label(title)?;
            }
        }
        // The part number of a published RFC, as in `pn="section-4.2"`.
        if label[0].is_empty()
            && let Some(number) = attribute(&["pn"]).strip_prefix("section-")
            && number.starts_with(|c: char| c.is_ascii_digit())
        {
            label[0] = number.to_owned();
        }
        let mut label = label.join(" ").trim().to_owned();
        if label.is_empty() {
            label = attribute(&["id", "eId"]);
        }
        if label.eq_ignore_ascii_case(tag) {
            label.clear();
        }
        self.links.visit(node, self.out.doc.blocks.len(), false)?;
        for part in &used {
            self.visit(*part)?;
        }
        let level = (scope.level + 1).min(6);
        let text = format!("{} {tag} {label}", "#".repeat(level as usize));
        self.block(text.trim_end(), Kind::Heading, Some(level))?;
        // Titled paragraphs without any field are a document in any vocabulary.
        let field = |n: Element| {
            let tag = name(n);
            self.shape(n).role == Role::Value
                && n.children().any(filled)
                && !(paragraph(tag) || formula(tag) || heading(tag))
        };
        let text = || elements(node).any(|n| paragraph(name(n))) && !elements(node).any(field);
        let scope = Scope {
            level,
            document: scope.document || division(tag) || !entry_line(tag) && text(),
            ..scope
        };
        self.children(node, &used, path, scope)
    }

    fn list(
        &mut self,
        node: Element<'a>,
        ordered: bool,
        path: &Path,
        scope: Scope,
        indent: usize,
    ) -> Result<()> {
        let scope = scope.deeper()?;
        let mut number = node
            .attribute("start")
            .and_then(|s| s.trim().parse::<i32>().ok())
            .unwrap_or(1);
        let style = numbering(node).unwrap_or("1");
        let mut steps = Steps::new(node);
        for entry in elements(node) {
            let step = steps.next(entry);
            let place = path.join(&step);
            let tag = name(entry);
            if let Role::List { ordered } = self.shape(entry).role {
                self.list(entry, ordered, &place, scope, indent)?;
                continue;
            }
            let term = matches!(name(node), "def-item" | "varlistentry");
            let mark = if matches!(tag, "dt" | "term") || heading(tag) {
                let text = self.label(entry)?;
                if !text.is_empty() {
                    self.visit(entry)?;
                    let margin = " ".repeat(indent.min(12));
                    self.block(&format!("{margin}**{text}**"), Kind::Text, None)?;
                }
                continue;
            } else if matches!(tag, "dd" | "def") || term {
                ": ".to_owned()
            } else if ordered {
                let label = numeral(style, number);
                number = number.saturating_add(1);
                format!("{label}. ")
            } else {
                "- ".to_owned()
            };
            self.entry(entry, &mark, &place, scope, indent)?;
        }
        Ok(())
    }

    fn entry(
        &mut self,
        node: Element<'a>,
        mark: &str,
        path: &Path,
        scope: Scope,
        indent: usize,
    ) -> Result<()> {
        let margin = " ".repeat(indent.min(12));
        if matches!(self.shape(node).role, Role::Value | Role::Words) {
            return self.paragraph(node, &format!("{margin}{mark}"));
        }
        let before = self.out.doc.blocks.len();
        let indent = indent + mark.len();
        // A printed number takes the place of the bullet.
        let label = elements(node)
            .find(|n| name(*n) == "label")
            .map(|n| Node::Xml(n).prose())
            .transpose()?
            .filter(|s| !s.is_empty() && !s.contains('\n'));
        let mark = label.map_or(mark.to_owned(), |label| format!("{label} "));
        self.broken(node, &format!("{margin}{mark}"), path, scope, indent)?;
        if self.out.doc.blocks.len() > before {
            self.links.visit(node, before, false)?;
        }
        Ok(())
    }

    /// Text interrupted by blocks, and entries of a list. `lead` starts the
    /// first paragraph, the others are indented.
    fn broken(
        &mut self,
        node: Element<'a>,
        lead: &str,
        path: &Path,
        scope: Scope,
        indent: usize,
    ) -> Result<()> {
        let scope = Scope {
            document: true,
            bare: true,
            ..scope.deeper()?
        };
        let rest = " ".repeat(indent.min(12));
        let mut lead = lead.to_owned();
        let mixed = node.children().any(filled);
        let mut steps = Steps::new(node);
        let mut fields = Fields::default();
        let mut words = Words::with_links();
        let mut parts = vec![];
        for child in node.children() {
            let within = child.is_element()
                && self.shape(child).split == Split::None
                && !paragraph(name(child))
                && (mixed || format(name(child)));
            if child.is_text() || within {
                if within {
                    steps.next(child);
                    parts.push(child);
                }
                Node::Xml(child).text(&mut words, 1)?;
                continue;
            }
            if !child.is_element() {
                continue;
            }
            self.words(&mut words, &mut parts, &mut lead, &rest)?;
            let step = steps.next(child);
            let count = self.out.doc.blocks.len();
            match self.shape(child).role {
                _ if name(child) == "label" && item(name(node)) => {}
                Role::Value | Role::Words => self.paragraph(child, &lead)?,
                Role::List { ordered } => {
                    self.list(child, ordered, &path.join(&step), scope, indent)?;
                }
                _ => {
                    self.element(child, &step, path, scope, &mut fields)?;
                    self.flush(path, &mut fields)?;
                }
            }
            if self.out.doc.blocks.len() > count {
                lead.clone_from(&rest);
            }
        }
        self.words(&mut words, &mut parts, &mut lead, &rest)
    }

    /// Write the running text collected so far.
    fn words(
        &mut self,
        words: &mut Words<'a>,
        parts: &mut Vec<Element<'a>>,
        lead: &mut String,
        rest: &str,
    ) -> Result<()> {
        let text = std::mem::replace(words, Words::with_links()).finish();
        for part in parts.drain(..) {
            self.visit(part)?;
        }
        if text.is_empty() {
            return Ok(());
        }
        self.text(lead, &text)?;
        rest.clone_into(lead);
        Ok(())
    }

    fn paragraph(&mut self, node: Element<'a>, lead: &str) -> Result<()> {
        let mut text = Node::Xml(node).prose()?;
        if text.is_empty() {
            return Ok(());
        }
        self.visit(node)?;
        if let Some(page) = self.page(node, &text)? {
            let Some(line) = page.line() else {
                return page.write(self.out);
            };
            text = marked(line);
        }
        self.text(lead, &text)
    }

    fn text(&mut self, lead: &str, text: &str) -> Result<()> {
        // A paragraph is no heading, whatever sign it starts with.
        let marks = text.bytes().take_while(|c| *c == b'#').count();
        let escape = lead.is_empty() && (1..=6).contains(&marks) && text[marks..].starts_with(' ');
        let escape = if escape { ESCAPE } else { "" };
        self.block(&format!("{lead}{escape}{text}"), Kind::Text, None)
    }

    fn grid(&mut self, node: Element<'a>) -> Result<()> {
        let mut groups: Vec<_> = elements(node).filter(|n| name(*n) == "tgroup").collect();
        if groups.len() < 2 {
            groups = vec![node];
        } else if let Some(title) = elements(node).find(|n| matches!(name(*n), "caption" | "title"))
        {
            let text = self.label(title)?;
            self.block(&text, Kind::Caption, None)?;
        }
        for group in groups {
            Plan::build(&Node::Xml(group), &mut self.left, self.out.limits, 0)?
                .emit(self.out, None)?;
        }
        Ok(())
    }

    fn listing(&mut self, node: Element<'a>) -> Result<()> {
        let mut raw = String::new();
        for part in node.children().filter(|n| n.is_text()) {
            raw.push_str(part.text().unwrap_or_default());
        }
        let language = node
            .attribute("language")
            .or(node
                .attribute("type")
                .filter(|_| name(node) == "sourcecode"))
            .unwrap_or_default();
        let Some(text) = fenced(&raw, language) else {
            return Ok(());
        };
        self.visit(node)?;
        self.block(&text, Kind::Code, None)
    }

    /// The content of a value that is HTML source.
    fn page(&mut self, node: Element<'a>, text: &str) -> Result<Option<html::Page>> {
        if self.shape(node).role != Role::Value || !source(node, text) {
            return Ok(None);
        }
        let mut raw = String::new();
        for part in node.children().filter(|n| n.is_text()) {
            raw.push_str(part.text().unwrap_or_default());
        }
        self.html(&raw).map(Some)
    }

    /// Text for one line, such as a heading.
    fn label(&mut self, node: Element<'a>) -> Result<String> {
        let mut text = Node::Xml(node).prose()?;
        if let Some(line) = self.page(node, &text)?.as_ref().and_then(html::Page::line) {
            text = marked(line);
        }
        Ok(text.replace('\n', " "))
    }

    /// A value that is HTML source. What it hides is counted where it is read.
    fn html(&mut self, text: &str) -> Result<html::Page> {
        let limits = self.out.limits;
        let page = self
            .html
            .get_or_insert_with(|| html::Reader::new(limits))
            .read(text, limits, &mut self.left, None)?;
        page.note_unseen(self.out);
        Ok(page)
    }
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

/// Namespaces in XML §6. A prefix may stand for any URI, so never
/// guess a vocabulary. Bind only names with no declaration anywhere,
/// to distinct inert namespaces, then require the original strict parse.
/// Read the raw names once. Retrying the parser for each missing prefix
/// would make a long document with many of them quadratic.
fn missing_prefixes(text: &str) -> Option<(String, String)> {
    use quick_xml::{Reader, events::Event, name::PrefixDeclaration};
    use std::collections::BTreeSet;
    // Namespace resolution checks the bindings for each node. Bound
    // the extra work and warning size on this recovery path.
    const MAX_PREFIXES: usize = 64;
    const MAX_NAME: usize = 256;
    let mut reader = Reader::from_str(text);
    let mut declared = HashSet::new();
    let mut used = BTreeSet::new();
    let mut root = None;
    loop {
        let start = reader.buffer_position() as usize;
        match reader.read_event().ok()? {
            Event::Start(tag) | Event::Empty(tag) => {
                if root.is_none() {
                    let open = text[start..].find('<')? + start;
                    root = Some(open + 1 + tag.name().0.len());
                }
                let mut record = |prefix: &str| {
                    if prefix.len() > MAX_NAME
                        || prefix.is_empty()
                        || prefix.contains(['"', '\'', '<', '>', '&', '='])
                    {
                        return None;
                    }
                    if !matches!(prefix, "xml" | "xmlns") && !used.contains(prefix) {
                        used.insert(prefix.to_owned());
                    }
                    (used.len() <= MAX_PREFIXES).then_some(())
                };
                if let Some(prefix) = tag.name().prefix() {
                    record(prefix.as_ref())?;
                }
                for attr in tag.attributes() {
                    let attr = attr.ok()?;
                    if let Some(PrefixDeclaration::Named(name)) = attr.key.as_namespace_binding() {
                        declared.insert(name.to_owned());
                    } else if let Some(prefix) = attr.key.prefix() {
                        record(prefix.as_ref())?;
                    }
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    used.retain(|prefix| !declared.contains(prefix));
    if used.is_empty() {
        return None;
    }
    let mut xml = String::with_capacity(text.len());
    let (first, rest) = text.split_at_checked(root?)?;
    xml.push_str(first);
    for (i, name) in used.iter().enumerate() {
        xml.push_str(&format!(" xmlns:{name}=\"urn:doctwill:unbound:{i}\""));
    }
    xml.push_str(rest);
    Some((xml, used.into_iter().collect::<Vec<_>>().join(", ")))
}

pub(crate) fn xml(out: &mut Builder, text: &str, raw: Option<&[u8]>) -> Result<()> {
    let limit = out
        .limits
        .max_blocks
        .saturating_mul(16)
        .clamp(4096, 8_000_000);
    let error = match parse(text, limit) {
        Ok(document) => return write(out, text, &document),
        Err(error) => error,
    };
    let file = std::path::Path::new(&out.doc.metadata.filename);
    let svg = Format::detect(file).ok() == Some(Format::Svg)
        || crate::route::markup(text.trim_start(), true) == Some(Format::Svg);
    // Try a verified whole-document repair before accepting any loss.
    // A failed repair always retries the original bytes.
    if matches!(error, roxmltree::Error::UnknownNamespace(..)) {
        if let Some((xml, names)) = missing_prefixes(text)
            && let Ok(document) = parse(&xml, limit)
        {
            out.warn(format!(
                "Undeclared XML namespace prefix ({names}). Read by local name."
            ));
            return write(out, &xml, &document);
        }
        return crate::xml_salvage::document(out, text, raw, error, limit, svg);
    }
    // An ampersand that begins no reference stands for itself. This loses nothing, so names of
    // characters may be read after it.
    let mut undefined = matches!(error, roxmltree::Error::UnknownEntityReference(..));
    let mut escaped = None;
    if matches!(error, roxmltree::Error::MalformedEntityReference(..)) {
        escaped = crate::office::ampersands(text);
        match escaped.as_deref().map(|xml| (xml, parse(xml, limit))) {
            Some((xml, Ok(document))) => return write(out, xml, &document),
            Some((_, Err(roxmltree::Error::UnknownEntityReference(..)))) => undefined = true,
            _ => {}
        }
    }
    // Never stack other repairs. The whole document must be well-formed afterwards.
    let repaired = if undefined {
        xhtml::entities(escaped.as_deref().unwrap_or(text))
    } else {
        repair_quoted_names(text, limit)
    };
    let Some((xml, count)) = repaired else {
        return crate::xml_salvage::document(out, text, raw, error, limit, svg);
    };
    let Ok(document) = parse(&xml, limit) else {
        if svg {
            return crate::xml_salvage::document(out, text, raw, error, limit, svg);
        }
        return Err(invalid(error));
    };
    if undefined {
        out.warn(format!(
            "Read {count} undeclared character names by their HTML meaning."
        ));
    } else {
        out.field("xml_repaired_elements", count);
        out.warn(format!(
            "Removed stray edge quotes from {count} XML element names. Verify the source headers."
        ));
    }
    write(out, &xml, &document)
}

pub(crate) fn parse(
    text: &str,
    limit: usize,
) -> std::result::Result<roxmltree::Document<'_>, roxmltree::Error> {
    roxmltree::Document::parse_with_options(
        text,
        roxmltree::ParsingOptions {
            allow_dtd: !text.contains("<!ENTITY"),
            nodes_limit: limit as u32,
            ..Default::default()
        },
    )
}

pub(crate) fn svg_definition(tag: &str) -> bool {
    matches!(tag, "defs" | "style" | "symbol" | "metadata")
        || matches!(tag, "clipPath" | "clippath" | "mask" | "pattern" | "marker")
}

/// In a fragment even the *only* text may be hidden. Do not let an
/// intact page's fallback for content revealed by a script override
/// explicit hiding in the fragment. Remove whole subtrees in one pass.
pub(crate) fn recovered(
    out: &mut Builder,
    text: &str,
    tree: &roxmltree::Document,
    limit: usize,
) -> Result<()> {
    let mut kept = String::new();
    let mut through = 0;
    let mut count = 0;
    let svg = name(tree.root_element()).eq_ignore_ascii_case("svg");
    let html = tree
        .root_element()
        .tag_name()
        .name()
        .eq_ignore_ascii_case("html");
    for node in tree.descendants().filter(|n| n.is_element()) {
        let range = node.range();
        if range.start < through {
            continue;
        }
        let tag = name(node);
        let hidden = matches!(
            tag,
            "script" | "hidden" | "hidden-text" | "hidden-paragraph" | "vanish"
        ) || svg && svg_definition(tag)
            || (html || node.tag_name().namespace() == Some(xhtml::NAMESPACE))
                && super::skipped(tag)
            || node.attributes().any(|attr| {
                let val = if svg {
                    attr.value().trim()
                } else {
                    attr.value()
                };
                match attr.name() {
                    "hidden" => html || crate::visibility::flagged(val),
                    "is-hidden" => crate::visibility::flagged(val),
                    "display" => matches!(val, "none" | "false" | "0"),
                    "visibility" => matches!(val, "hidden" | "collapse" | "filter"),
                    "style" => super::unseen::hiding(None, Some(val)).is_some(),
                    _ => false,
                }
            });
        if hidden {
            kept.push_str(&text[through..range.start]);
            kept.push(' ');
            through = range.end;
            count += 1;
        }
    }
    if count == 0 {
        return write(out, text, tree);
    }
    crate::visibility::left_out(out, "text", count);
    kept.push_str(&text[through..]);
    if kept.trim().is_empty() {
        return Ok(());
    }
    let visible = parse(&kept, limit).map_err(invalid)?;
    write(out, &kept, &visible)
}

fn write<'a>(
    out: &mut Builder,
    text: &'a str,
    document: &'a roxmltree::Document<'a>,
) -> Result<()> {
    let root = document.root_element();
    let tag = name(root);
    out.field("root_tag", tag);
    if tag.eq_ignore_ascii_case("html") {
        return html::html(out, text).map(drop);
    }
    if tag == "Workbook" && root.tag_name().namespace() == Some(super::spreadsheetml::NAMESPACE) {
        return super::spreadsheetml::parse(out, root);
    }
    if tag == "document"
        && root.tag_name().namespace() == Some("urn:oasis:names:tc:opendocument:xmlns:office:1.0")
        && let Some(format) = root
            .children()
            .find(|n| name(*n) == "body")
            .and_then(|body| body.children().find(|n| n.is_element()))
            .and_then(|kind| match name(kind) {
                "text" => Some(doctwill_core::Format::Odt),
                "spreadsheet" => Some(doctwill_core::Format::Ods),
                "presentation" => Some(doctwill_core::Format::Odp),
                _ => None,
            })
    {
        return crate::odf::parse_flat(out, format, text);
    }
    if crate::wordml::is_wordml(root) {
        return crate::wordml::parse(out, root);
    }
    let mut walk = Walk {
        links: citations::Xml::new(text, out.limits.max_blocks),
        left: out.limits.max_cells,
        shapes: shapes(document),
        source: text,
        html: None,
        out,
    };
    let (top, mut fields) = (Path::new(""), Fields::default());
    if let Err(error) = walk.element(root, tag, &top, Scope::default(), &mut fields) {
        if !matches!(error, Error::Limit("markup_depth" | "nested_tables", _)) {
            return Err(error);
        }
        // The complete XML tree was validated. Discard any partial grid
        // and walk its data in source order without recursive paths.
        out.doc.content.clear();
        out.doc.tables.clear();
        out.truncate_blocks(0);
        out.warn("Deeply nested XML was flattened to keep its text and attributes.".into());
        let mut through = 0;
        for node in root.descendants() {
            if node.range().start < through {
                continue;
            }
            if node.is_element() && Node::Xml(node).hidden() {
                through = node.range().end;
            } else if node.is_element() {
                for (key, value) in attributes(node) {
                    out.block(
                        &format!("@{key}: {value}"),
                        Kind::Text,
                        Source::Element {
                            element: node.id().get_usize(),
                        },
                        None,
                    )?;
                }
            } else if filled(node) {
                out.block(
                    node.text().unwrap_or_default().trim(),
                    Kind::Text,
                    Source::Element {
                        element: node.id().get_usize(),
                    },
                    None,
                )?;
            }
        }
        return Ok(());
    }
    walk.flush(&top, &mut fields)?;
    let links = walk.links;
    links.finish(out, root);
    Ok(())
}
