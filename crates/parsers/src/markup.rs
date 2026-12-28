//! Preserve document order and build sparse origin records. HTML and XML share grid placement.
mod charset;
mod citations;
mod elements;
mod html;
mod lifted;
mod lists;
mod mail;
mod nodes;
mod rtf;
mod shallow;
mod sheets;
mod spreadsheetml;
mod unseen;
pub mod workbooks;
mod xhtml;
pub(crate) mod xml;
use crate::small_lists::Inner;
pub(super) use charset::declared;
use doctwill_core::{
    Builder, Error, Kind, Limits, Merge, ParentCell, Result, Source, marks, scripts,
};
use doctwill_renderers::{Grid, Header, Look, shows};
pub(super) use html::{html, html_reading};
pub(super) use mail::mail;
pub(super) use rtf::rtf;
use std::collections::HashMap;
pub(super) use xml::xml;

/// Elements that hold one paragraph in common vocabularies.
fn paragraph(tag: &str) -> bool {
    matches!(
        tag,
        "p" | "P" | "para" | "simpara" | "t" | "Text" | "claim-text" | "abstract-text" | "content"
    )
}

/// Elements whose content no page shows: the converter passes over them.
fn skipped(tag: &str) -> bool {
    matches!(
        tag,
        "script"
            | "style"
            | "template"
            | "head"
            | "iframe"
            | "datalist"
            | "rp"
            | "ix:hidden"
            | "ix:header"
    )
}

/// Formulas, whose parts mean nothing on their own.
fn formula(tag: &str) -> bool {
    matches!(
        tag,
        "math"
            | "tex-math"
            | "inline-formula"
            | "disp-formula"
            | "equation"
            | "informalequation"
            | "inlineequation"
    )
}

/// Extract readable text from a standalone MathML `<math>` element.
pub(crate) fn mathml(xml: &str) -> Option<String> {
    let doc = crate::tree::parse(xml).ok()?;
    let root = doc.root_element();
    if root.tag_name().name() != "math" {
        return None;
    }
    mathml_node(root)
}

/// Extract readable text from an inline MathML `<math>` element node.
pub(crate) fn mathml_node(node: crate::tree::Node<'_, '_>) -> Option<String> {
    let mut words = Words::default();
    Node::Xml(node).text(&mut words, 0).ok()?;
    let text = words.finish();
    (!text.is_empty()).then_some(text)
}

/// Parts of MathML whose children are operands, not text.
fn operation(tag: &str) -> bool {
    matches!(
        tag,
        "math"
            | "mfenced"
            | "mfrac"
            | "mover"
            | "mpadded"
            | "mroot"
            | "mrow"
            | "msqrt"
            | "mstyle"
            | "msub"
            | "msubsup"
            | "msup"
            | "mtable"
            | "mtd"
            | "mtr"
            | "munder"
            | "munderover"
            | "semantics"
    )
}

/// Signs around one operand, so that `x²` does not read as `x2`.
fn operand(tag: &str, index: usize) -> (&'static str, &'static str) {
    match (tag, index) {
        ("msub" | "msubsup" | "munder" | "munderover", 1) => ("_{", "}"),
        ("msup" | "mover", 1) | ("msubsup" | "munderover", 2) => ("^{", "}"),
        ("mfrac" | "mroot", 0) => ("(", ")"),
        ("mfrac", 1) => ("/(", ")"),
        ("mroot", 1) => ("^{1/", "}"),
        ("mtr", _) => ("", " "),
        ("mtable", _) => ("", "; "),
        _ => ("", ""),
    }
}

/// Whether this line opens or closes a fenced program. A shorter
/// line of ticks in a listing does neither.
pub(crate) fn code_line(line: &str, width: &mut usize) -> bool {
    let line = line.trim_start();
    let ticks = line.len() - line.trim_start_matches('`').len();
    if ticks < 3 {
        return false;
    }
    if *width == 0 {
        *width = ticks;
        return true;
    }
    if ticks >= *width && line[ticks..].trim().is_empty() {
        *width = 0;
        return true;
    }
    false
}

/// The shortest Markdown fence longer than every run of backticks
/// in its body. Keep the ordinary three signs for typical records.
pub(crate) fn fence_width(body: &str) -> usize {
    let (mut run, mut fence) = (0, 3);
    for c in body.chars() {
        run = if c == '`' { run + 1 } else { 0 };
        fence = fence.max(run + 1);
    }
    fence
}

pub(crate) fn fence(body: &str) -> String {
    "`".repeat(fence_width(body))
}

/// A listing between signs that do not occur in it, without blank lines around
/// but with the indentation of its first line. None if nothing is there.
fn fenced(raw: &str, language: &str) -> Option<String> {
    let first = raw.find(|c: char| !c.is_whitespace())?;
    let start = raw[..first].rfind('\n').map_or(0, |at| at + 1);
    let body = raw[start..].trim_end();
    let fence = fence(body);
    let known = language.len() <= 24
        && language
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "+-#._".contains(c));
    let language = if known { language } else { "" };
    Some(format!("{fence}{language}\n{body}\n{fence}"))
}

/// The label of a list entry in the styles `a`, `A`, `i` and `I` of HTML.
fn numeral(style: &str, number: i32) -> String {
    const ROMAN: [(i32, &str); 13] = [
        (1000, "m"),
        (900, "cm"),
        (500, "d"),
        (400, "cd"),
        (100, "c"),
        (90, "xc"),
        (50, "l"),
        (40, "xl"),
        (10, "x"),
        (9, "ix"),
        (5, "v"),
        (4, "iv"),
        (1, "i"),
    ];
    let mut text = String::new();
    let mut rest = number;
    match style {
        "a" | "A" if number > 0 => {
            while rest > 0 {
                text.insert(0, char::from(b'a' + ((rest - 1) % 26) as u8));
                rest = (rest - 1) / 26;
            }
        }
        "i" | "I" if (1..4000).contains(&number) => {
            for (value, sign) in ROMAN {
                while rest >= value {
                    text.push_str(sign);
                    rest -= value;
                }
            }
        }
        _ => return number.to_string(),
    }
    if matches!(style, "A" | "I") {
        text.make_ascii_uppercase();
    }
    text
}

/// Text collected from one element.
#[derive(Default)]
struct Words<'a> {
    text: String,
    /// Tables inside, which are rendered on their own.
    tables: Vec<Node<'a>>,
    /// How long the text was at each of them
    places: Vec<usize>,
    /// Keep the targets of links, as the text of a paragraph does.
    links: bool,
    /// Keep the addresses of links in the cell of a table. Without them a cell holds its plain value.
    addresses: bool,
    /// Tell the signs around words that look different from the words of the file, for a writer that
    /// escapes these.
    marks: bool,
    /// Where the mark of the last entry of a list begins and ends
    mark: (usize, usize),
}

impl Words<'_> {
    fn with_links() -> Self {
        Self {
            links: true,
            marks: true,
            ..Self::default()
        }
    }

    /// Adds a sign that says how the words beside it look. A blank is none, and folds with others.
    fn sign(&mut self, sign: &str) {
        match self.marks && !sign.trim().is_empty() {
            true => marks::put(&mut self.text, sign),
            false => self.text.push_str(sign),
        }
    }

    /// Append text with white space collapsed. A line end in XML stays one
    /// unless the next line is indented: exporters store plain text that way.
    fn flow(&mut self, text: &str, lines: bool) {
        let (mut ends, mut spaces, mut indented) = (0, false, false);
        for c in text.chars().map(Some).chain([None]) {
            match c {
                Some('\n') => {
                    ends += 1;
                    indented = false;
                }
                // Hyphenation hints and the unseen operators of MathML.
                Some('\u{ad}' | '\u{2061}'..='\u{2064}') => {}
                Some(c) if c.is_whitespace() => {
                    spaces = true;
                    indented = true;
                }
                _ => {
                    if lines && (ends > 1 || ends == 1 && !indented) {
                        self.text.push('\n');
                    } else if spaces || ends > 0 {
                        self.text.push(' ');
                    }
                    (ends, spaces, indented) = (0, false, false);
                    self.text.extend(c);
                }
            }
        }
    }

    fn line(&mut self) {
        if !self.text.is_empty() && !self.text.ends_with('\n') && !self.marked() {
            self.text.push('\n');
        }
    }

    /// Whether nothing follows the mark of an entry yet.
    fn marked(&self) -> bool {
        let (start, end) = self.mark;
        let after = self.text.get(end..).unwrap_or_default();
        start < end && end <= self.text.len() && after.chars().all(char::is_whitespace)
    }

    /// Begin an entry of a list with its mark. An entry that holds only a list has none.
    fn begin(&mut self, mark: &str) -> bool {
        if self.marked() {
            return false;
        }
        self.line();
        let start = self.text.len();
        self.text.push_str(mark);
        self.mark = (start, self.text.len());
        true
    }

    fn finish(self) -> String {
        match self.marks {
            true => self.lines(),
            false => scripts::tagged(&self.lines()).into_owned(),
        }
    }

    /// Makes a link of what was written from `begin` on. Only the first line of it is one, as no link
    /// reaches over the end of a line. An address says nothing beside itself. Programs cut a link in
    /// pieces: words right behind a link to the same address belong to it, on a web page only where a
    /// word goes on there ([`elements::goes_on`]).
    fn link(&mut self, begin: usize, address: &str, web: bool) {
        let text = &self.text[begin..];
        let start = begin + text.len() - text.trim_start().len();
        let label = self.text[start..].lines().next().unwrap_or_default();
        let label = label.trim_end();
        let shown = marks::words(label);
        let same = |address: &str| address.strip_suffix('/').unwrap_or(address) == shown;
        if label.is_empty() || same(address) || address.strip_prefix("mailto:").is_some_and(same) {
            return;
        }
        let end = start + label.len();
        let next = label.chars().next();
        self.text
            .insert_str(end, &marks::own(&format!("]({address})")));
        let more = |words: &str| !web || elements::goes_on(words.chars().next_back(), next);
        if start > begin || !marks::rejoin(&mut self.text, begin, address, more) {
            self.text.insert_str(start, &marks::own("["));
        }
    }

    /// The text with the marks of [`scripts`] around what is raised and lowered in it.
    fn lines(self) -> String {
        tidy(&self.text)
    }
}

/// The filled lines of a text, with one blank between their words.
fn tidy(text: &str) -> String {
    text.lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

#[derive(Clone)]
enum Node<'a> {
    Html(htmd::node::Node<'a>),
    Xml(crate::tree::Node<'a, 'a>),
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
    /// Whether HTML keeps the element out of view: what no page shows, and an element that
    /// hides itself, on a page being read only when nothing on it can show the element
    /// (`unseen`). XML has no such rule: its `style`, `head` or `hidden` can be the name of
    /// any field.
    fn hidden(&self) -> bool {
        if let Self::Xml(n) = self
            && n.tag_name().namespace() != Some(xhtml::NAMESPACE)
        {
            return false;
        }
        if skipped(self.tag()) {
            return true;
        }
        match self {
            Self::Html(n) => unseen::left_out(n),
            Self::Xml(_) => {
                let style = self.attr("style");
                unseen::hiding(self.attr("hidden").as_deref(), style.as_deref()).is_some()
            }
        }
    }

    /// The parts of a hidden element that show themselves again.
    fn lit(&self) -> Vec<Self> {
        match self {
            Self::Html(n) => unseen::islands(n).into_iter().map(Self::Html).collect(),
            Self::Xml(_) => vec![],
        }
    }

    /// Whether nothing in the element shows.
    fn gone(&self) -> bool {
        self.hidden() && !matches!(self, Self::Html(n) if unseen::again(n))
    }

    /// Whether the page gives the element no place at all. One that is only invisible leaves its
    /// place empty (CSS 2.2 §9.2.4 and §11.2).
    fn absent(&self) -> bool {
        match self {
            Self::Html(n) => unseen::undisplayed(n),
            Self::Xml(n) => {
                n.tag_name().namespace() == Some(xhtml::NAMESPACE)
                    && unseen::hiding(
                        self.attr("hidden").as_deref(),
                        self.attr("style").as_deref(),
                    ) == Some(unseen::Hiding::Displayed)
            }
        }
    }

    /// The copy of a formula for the eye. `aria-hidden` keeps an element from
    /// screen readers only; a person sees it. But KaTeX, MathJax and MediaWiki
    /// write each formula twice, as MathML and as signs or a picture so marked,
    /// right before or after the MathML: the formula is read once, from it.
    fn copy(&self) -> bool {
        if let Self::Xml(n) = self
            && n.tag_name().namespace() != Some(xhtml::NAMESPACE)
        {
            return false;
        }
        self.attr("aria-hidden").as_deref() == Some("true")
            && [true, false]
                .into_iter()
                .filter_map(|before| self.beside(before))
                .any(|node| node.formula())
    }

    /// The element right before or after this one, past spaces and comments.
    fn beside(&self, before: bool) -> Option<Self> {
        let step = |node: &Self| match (node, before) {
            (Self::Html(n), true) => n.prev_sibling().map(Self::Html),
            (Self::Html(n), false) => n.next_sibling().map(Self::Html),
            (Self::Xml(n), true) => n.prev_sibling().map(Self::Xml),
            (Self::Xml(n), false) => n.next_sibling().map(Self::Xml),
        };
        std::iter::successors(step(self), step)
            .find(|node| !node.spacing())
            .filter(|node| !node.tag().is_empty())
    }

    /// Spaces or a comment.
    fn spacing(&self) -> bool {
        match self {
            Self::Html(n) => {
                n.comment().is_some() || n.text().is_some_and(|text| text.trim().is_empty())
            }
            Self::Xml(n) => {
                n.is_comment()
                    || n.is_pi()
                    || n.is_text() && n.text().is_none_or(|text| text.trim().is_empty())
            }
        }
    }

    /// A formula, or an element that holds one and nothing else, through
    /// elements that each hold one element.
    fn formula(&self) -> bool {
        let mut node = self.clone();
        loop {
            if node.tag() == "math" {
                return true;
            }
            let only = {
                let mut inside = node.children().filter(|n| !n.spacing());
                match (inside.next(), inside.next()) {
                    (Some(only), None) if !only.tag().is_empty() => Some(only),
                    _ => None,
                }
            };
            match only {
                Some(only) => node = only,
                None => return false,
            }
        }
    }

    fn table(&self) -> bool {
        match self {
            Self::Html(_) => self.tag() == "table",
            Self::Xml(n) => xml::grid(*n),
        }
    }

    fn text(&self, words: &mut Words<'a>, depth: usize) -> Result<()> {
        if depth > MAX_DEPTH {
            return Err(Error::Limit("markup_depth", MAX_DEPTH));
        }
        match self {
            Node::Html(n) if n.text().is_some() => {
                words.flow(&n.text().unwrap(), false);
                return Ok(());
            }
            Node::Xml(n) if n.is_text() => {
                words.flow(n.text().unwrap_or_default(), true);
                return Ok(());
            }
            _ => {}
        }
        if self.hidden() || self.copy() {
            for (at, part) in self.lit().iter().enumerate() {
                // Hidden words keep their place.
                words.text.push_str(if at > 0 { " " } else { "" });
                part.text(words, depth + 1)?;
            }
            return Ok(());
        }
        if self.table() {
            words.tables.push(self.clone());
            words.places.push(words.text.len());
            // What stands behind it begins a line.
            words.line();
            return Ok(());
        }
        let tag = self.tag();
        if tag == "img" {
            // A picture kept from screen readers is decoration, without
            // words, as in running text.
            if self.attr("aria-hidden").as_deref() != Some("true") {
                words.text.push_str(&self.attr("alt").unwrap_or_default());
            }
            return Ok(());
        }
        if tag == "area" && matches!(self, Self::Html(_)) {
            if self.attr("aria-hidden").as_deref() != Some("true")
                && !matches!(self.attr("role").as_deref(), Some("presentation" | "none"))
                && let Some(label) = self
                    .attr("alt")
                    .filter(|v| !v.trim().is_empty())
                    .or_else(|| self.attr("aria-label").filter(|v| !v.trim().is_empty()))
                    .or_else(|| self.attr("title").filter(|v| !v.trim().is_empty()))
            {
                words.text.push_str(&format!(" {label} "));
            }
            return Ok(());
        }
        if tag == "math"
            && let Some(alt) = self.attr("alttext")
        {
            words.text.push_str(&alt);
            return Ok(());
        }
        if tag == "annotation" || tag == "annotation-xml" {
            return Ok(());
        }
        if let Self::Html(node) = self
            && let Some(label) = lists::label(node)
        {
            words.text.push_str(&format!("{label} "));
            return Ok(());
        }
        if let Self::Html(_) = self
            && let Some(text) = elements::shown(self)?
        {
            words.text.push_str(&format!(" {text} "));
            return Ok(());
        }
        if let Self::Xml(n) = self {
            // One of several forms of the same formula or picture is enough.
            if let Some(best) = xml::alternative(*n) {
                return Self::Xml(best).text(words, depth + 1);
            }
            if depth > 0
                && let Some(label) = xml::reference(*n)
            {
                words.text.push_str(&label);
                return Ok(());
            }
        }
        let line = matches!(tag, "div" | "li" | "br" | "break")
            || paragraph(tag)
            || matches!(self, Self::Html(node) if elements::block(tag) || lifted::separated(node));
        if line {
            words.line();
        }
        let (begin, tables, mark) = (words.text.len(), words.tables.len(), words.mark);
        let (start, end) = match tag {
            "superscript" => elements::signs("sup"),
            "subscript" => elements::signs("sub"),
            "sup" | "sub" => elements::signs(tag),
            "msqrt" => ("√(", ")"),
            "mfenced" => ("(", ")"),
            "label" => ("", " "),
            _ => match self {
                Self::Html(node) => match lifted::script(node) {
                    Some(script) => script.marks().into(),
                    None => elements::signs(tag),
                },
                // In XML, `s` or `q` can be the name of any field.
                Self::Xml(_) => ("", ""),
            },
        };
        words.sign(start);
        let opened = words.text.len();
        let mut index = 0;
        // A list in the cell of a table has a mark for each line.
        let mut marks = lists::Marks::of(self).filter(|_| !words.links);
        for child in self.children() {
            if operation(tag) && child.blank() {
                continue;
            }
            if let Some(marks) = &mut marks
                && child.tag() == "li"
                && !child.hidden()
            {
                let begun = words.begin(&marks.mark(&child));
                child.text(words, depth + 1)?;
                if begun && words.marked() {
                    words.text.truncate(words.mark.0);
                    words.mark = (0, 0);
                }
                continue;
            }
            // An accent is an operator and stays next to its letter.
            let accent = matches!(tag, "mover" | "munder") && child.tag() == "mo";
            let (open, close) = if accent {
                ("", "")
            } else {
                operand(tag, index)
            };
            words.text.push_str(open);
            child.text(words, depth + 1)?;
            words.text.push_str(close);
            index += 1;
        }
        if !start.is_empty() && words.text.len() == opened {
            words.text.truncate(begin);
        } else {
            words.sign(end);
        }
        // What stands in a list or a table inside of a link has a place of its own.
        let whole = words.tables.len() == tables && words.mark == mark;
        match self {
            Self::Html(n) if tag == "a" && words.addresses && whole => {
                elements::addressed(n, words, begin);
            }
            Self::Xml(n) if depth > 0 => xml::annotate(*n, words, begin),
            _ => {}
        }
        if line && !matches!(tag, "br" | "break") && !words.marked() {
            words.text.push('\n');
        }
        Ok(())
    }

    fn blank(&self) -> bool {
        match self {
            Self::Html(n) => n.text().is_some_and(|s| blank(&s)),
            Self::Xml(n) => n.is_text() && n.text().is_some_and(blank),
        }
    }

    /// How a cell of a table and the first text in it look, where the vocabulary knows looks. A class
    /// says nothing about them, but cells of another class look different. `around` is what the row
    /// says, which is read once for all of its cells.
    fn look(&self, around: &mut Around) -> Option<Look> {
        let row = match self {
            Self::Html(n) => n.parent().map(Self::Html),
            Self::Xml(n) if n.tag_name().namespace() != Some(xhtml::NAMESPACE) => return None,
            Self::Xml(n) => n.parent().map(Self::Xml),
        }?;
        let (labelled, around) = around.get_or_insert_with(|| {
            let look = Look::new((row.fill(), row.attr("class")));
            (row.labelled(), look)
        });
        // The file says itself what these are.
        if *labelled {
            return Some(Look::new(self.tag() == "th"));
        }
        let text = self.first_signs(0)?;
        let text = text.map(|sign| sign.filter(|sign| !PLAIN.contains(&&**sign)));
        let own = (self.tag() == "th", self.fill(), self.attr("class"));
        Some(Look::new((text, own, around)))
    }

    /// Whether a row of a table is a label and its values: `<th>`, and then only `<td>`.
    fn labelled(&self) -> bool {
        let mut cells = self.children().filter_map(|cell| match cell.tag() {
            "th" => Some(true),
            "td" => Some(false),
            _ => None,
        });
        cells.next() == Some(true) && cells.next() == Some(false) && !cells.any(|name| name)
    }

    /// What an element and those in it say about the first text that one can see.
    fn first_signs(&self, depth: usize) -> Option<Signs> {
        let first = |child: Self| match &child {
            Self::Html(n) if n.text().is_some_and(|text| shows(&text)) => Some(Signs::default()),
            Self::Xml(n) if n.is_text() => n.text().is_some_and(shows).then(Signs::default),
            _ if child.tag().is_empty() || child.table() || depth == MAX_DEPTH => None,
            _ if child.hidden() || child.copy() => None,
            _ => child.first_signs(depth + 1),
        };
        let mut signs = self.children().find_map(first)?;
        for (sign, own) in signs.iter_mut().zip(self.signs()) {
            *sign = sign.take().or(own);
        }
        Some(signs)
    }

    /// What an element says about how its text looks. A link says where a text leads: in a list of
    /// labels some are links and others are not.
    fn signs(&self) -> Signs {
        let given = |key: &str| self.attr(key).map(|value| sign(&value));
        let mut signs = [None, None, None, None, given("align"), given("class")];
        let [weight, slant, size, colour, place, _] = &mut signs;
        match self.tag() {
            "b" | "strong" => *weight = Some(sign("bold")),
            "i" | "em" => *slant = Some(sign("italic")),
            tag @ ("h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "small" | "big") => {
                *size = Some(sign(tag));
            }
            "font" => (*size, *colour) = (given("size"), given("color")),
            _ => {}
        }
        if let Some(style) = self.attr("style") {
            unseen::rules_of(&style, |key, value| match key {
                "font-weight" => *weight = Some(sign(value)),
                "font-style" => *slant = Some(sign(value)),
                "font-size" => *size = Some(sign(value)),
                "color" => *colour = Some(sign(value)),
                "text-align" => *place = Some(sign(value)),
                _ => {}
            });
        }
        signs
    }

    /// The colour behind an element, if it gives one that shows on white.
    fn fill(&self) -> Option<String> {
        let mut fill = self.attr("bgcolor").map(|colour| sign(&colour));
        if let Some(style) = self.attr("style") {
            unseen::rules_of(&style, |key, value| {
                if matches!(key, "background" | "background-color") {
                    fill = Some(sign(value));
                }
            });
        }
        fill.filter(|fill| !BLANK.contains(&&**fill))
    }

    /// The text of a cell or a caption, with the marks of [`scripts`] and [`marks`]. Tables inside go to
    /// `children`. With `addresses`, links keep theirs.
    fn cell(&self, children: &mut Vec<Self>, addresses: bool) -> Result<String> {
        let mut words = self.words(addresses)?;
        children.append(&mut words.tables);
        Ok(words.lines())
    }

    /// The same as it was found, with the tables inside and their places in it.
    fn words(&self, addresses: bool) -> Result<Words<'a>> {
        let mut words = Words {
            marks: true,
            addresses,
            ..Words::default()
        };
        self.text(&mut words, 0)?;
        Ok(words)
    }

    /// The same as it is written, for a text that no writer escapes.
    fn value(&self, children: &mut Vec<Self>) -> Result<String> {
        let mut words = Words::default();
        self.text(&mut words, 0)?;
        children.append(&mut words.tables);
        Ok(words.finish())
    }

    /// The text of a paragraph, where links keep their targets.
    fn prose(&self) -> Result<String> {
        let mut words = Words::with_links();
        self.text(&mut words, 0)?;
        Ok(words.finish())
    }
}

/// Whether a text is only white space. Most of that is the margin of a line in the source.
fn blank(text: &str) -> bool {
    let sign = text.bytes().find(|b| !matches!(b, b' ' | b'\t'..=b'\r'));
    sign.is_none_or(|sign| !sign.is_ascii() && text.trim().is_empty())
}

/// How deep the elements in a text may lie in each other.
const MAX_DEPTH: usize = 160;

/// Whether a row of a table is a label and its values, and how it looks, once a cell asked for it.
type Around = Option<(bool, Look)>;

/// What is said about how a text looks: its weight, slant, size, colour, place and class.
type Signs = [Option<String>; 6];

/// What says no more about a text, or about what is behind it, than nothing
const PLAIN: [&str; 7] = ["normal", "400", "left", "start", "black", "#000", "#000000"];
const BLANK: [&str; 5] = ["white", "#fff", "#ffffff", "transparent", "none"];

/// A sign in one spelling.
fn sign(value: &str) -> String {
    match value.trim() {
        "700" => "bold".to_owned(),
        value => value.to_ascii_lowercase(),
    }
}

#[derive(Default)]
struct Plan<T = Option<Look>> {
    headers: usize,
    caption: String,
    /// The tables in the caption, which stand above this one
    above: Vec<Plan<T>>,
    rows: Vec<Vec<(usize, String)>>,
    /// What else its reader asked of each cell in the rows, in their order
    more: Vec<T>,
    columns: usize,
    /// Where each of them ends, in a file that says it
    ends: Vec<f64>,
    spans: Vec<Merge>,
    nested: Vec<(usize, usize, Plan<T>)>,
    repaired: bool,
    hidden_cols: usize,
}

/// Columns hidden by `<col>` or `<colgroup>` via `visibility:collapse`,
/// `display:none`, or `hidden` (CSS 2.1 §17.5.5).
fn hidden_columns(table: &Node) -> Vec<bool> {
    let Node::Html(_) = table else {
        return vec![];
    };
    let is_hidden = |node: &Node| match node {
        Node::Html(dom) => unseen::column_hidden(dom),
        Node::Xml(_) => false,
    };
    let mut hidden = vec![];
    for child in table.children() {
        match child.tag() {
            "col" => {
                let span = child.number("span").unwrap_or(1).clamp(1, 1000);
                let take = span.min(16384usize.saturating_sub(hidden.len()));
                hidden.extend(std::iter::repeat_n(is_hidden(&child), take));
            }
            "colgroup" => {
                let group_hidden = is_hidden(&child);
                let mut had_col = false;
                for col in child.children().filter(|n| n.tag() == "col") {
                    had_col = true;
                    let span = col.number("span").unwrap_or(1).clamp(1, 1000);
                    let take = span.min(16384usize.saturating_sub(hidden.len()));
                    hidden.extend(std::iter::repeat_n(group_hidden || is_hidden(&col), take));
                }
                if !had_col {
                    let span = child.number("span").unwrap_or(1).clamp(1, 1000);
                    let take = span.min(16384usize.saturating_sub(hidden.len()));
                    hidden.extend(std::iter::repeat_n(group_hidden, take));
                }
            }
            _ => {}
        }
    }
    if !hidden.iter().any(|&h| h) {
        hidden.clear();
    }
    hidden
}

fn row_groups<'a>(table: &Node<'a>) -> Vec<Vec<Node<'a>>> {
    let mut head = vec![];
    let mut body = vec![];
    let mut foot = vec![];
    let mut loose = vec![];
    for item in table.children().filter(|v| !v.gone()) {
        match item.tag() {
            "tr" | "row" => loose.push(item),
            "thead" | "tbody" | "tfoot" => {
                if !loose.is_empty() {
                    body.push(std::mem::take(&mut loose));
                }
                let rows = item
                    .children()
                    .filter(|r| matches!(r.tag(), "row" | "tr") && !r.gone())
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

/// What a reader asks of each cell beside its text.
trait More: Default {
    /// Whether a small list in a cell is a part of its text. A cell of a sheet has a single value.
    const LISTS: bool;
    /// Whether the text of a cell tells where its links lead. A sheet has them beside its cells.
    const ADDRESSES: bool;

    /// How the cell and the first text in it look, where that was asked.
    fn look(&self) -> Option<Look>;
}

impl More for Option<Look> {
    const LISTS: bool = true;
    const ADDRESSES: bool = true;

    fn look(&self) -> Option<Look> {
        *self
    }
}

impl<T: More> Plan<T> {
    /// Places the cells of a table. `more` gets each cell that holds something, its text, and the number
    /// of its row with the look of that, once it was read.
    fn lay(
        node: &Node,
        left: &mut usize,
        limits: Limits,
        depth: usize,
        pictures: &mut impl FnMut(&Node, &mut String),
        more: &mut impl FnMut(&Node, &str, &mut (usize, Around)) -> T,
    ) -> Result<Self> {
        if depth > 24 {
            return Err(Error::Limit("nested_tables", 24));
        }
        let mut plan = Self::default();
        if let Some(label) = node
            .children()
            .find(|n| matches!(n.tag(), "caption" | "title"))
        {
            (plan.caption, plan.above) = Self::fill(&label, left, limits, depth, pictures, more)?;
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
        let hidden_cols = hidden_columns(table);
        let mut hidden_prefix = Vec::with_capacity(hidden_cols.len() + 1);
        if !hidden_cols.is_empty() {
            hidden_prefix.push(0usize);
            let mut acc = 0usize;
            for &h in &hidden_cols {
                acc += usize::from(h);
                hidden_prefix.push(acc);
            }
        }
        let hidden_before = |col: usize| -> usize {
            if hidden_prefix.is_empty() {
                0
            } else {
                hidden_prefix[col.min(hidden_cols.len())]
            }
        };
        let col_is_hidden = |col: usize| hidden_cols.get(col).copied().unwrap_or(false);
        let mut hidden_had_data = vec![false; hidden_cols.len()];
        let mut active = vec![];
        for rows in groups {
            let end = plan.rows.len() + rows.len();
            for row in rows {
                let r = plan.rows.len();
                // Scripts that merge the cells of a table hide those that others cover.
                let cells: Vec<Node> = row
                    .children()
                    .filter(|n| matches!(n.tag(), "td" | "th" | "entry") && !n.absent())
                    .collect();
                if r == plan.headers
                    && (cells.iter().any(|cell| cell.tag() == "th")
                        && !cells.iter().any(|cell| cell.tag() == "td")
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
                let mut at = (r, None);
                for cell in cells {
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
                    if hidden_cols.is_empty() {
                        if h > 1 || w > 1 {
                            plan.spans.push(Merge {
                                row: r + 1,
                                column: c + 1,
                                rowspan: h,
                                colspan: w,
                            });
                        }
                        let (value, nested) =
                            Self::fill(&cell, left, limits, depth, pictures, more)?;
                        let place = |child| (r + 1, c + 1, child);
                        plan.nested.extend(nested.into_iter().map(place));
                        if !value.is_empty() {
                            plan.more.push(more(&cell, &value, &mut at));
                            values.push((c, value))
                        }
                    } else {
                        let first_vis = (c..c + w).find(|&col| !col_is_hidden(col));
                        let vis_w = (c..c + w).filter(|&col| !col_is_hidden(col)).count();
                        if let Some(first_vis) = first_vis {
                            let new_c = first_vis - hidden_before(first_vis);
                            if h > 1 || vis_w > 1 {
                                plan.spans.push(Merge {
                                    row: r + 1,
                                    column: new_c + 1,
                                    rowspan: h,
                                    colspan: vis_w,
                                });
                            }
                            let (value, nested) =
                                Self::fill(&cell, left, limits, depth, pictures, more)?;
                            let place = |child| (r + 1, new_c + 1, child);
                            plan.nested.extend(nested.into_iter().map(place));
                            if !value.is_empty() {
                                plan.more.push(more(&cell, &value, &mut at));
                                values.push((new_c, value));
                            }
                            plan.columns = plan.columns.max(new_c + vis_w);
                        } else {
                            let mut nested = vec![];
                            let value = cell.cell(&mut nested, false)?;
                            if !value.is_empty() || !nested.is_empty() {
                                for had in &mut hidden_had_data[c..(c + w).min(hidden_cols.len())] {
                                    *had = true;
                                }
                            }
                        }
                    }
                    c += w;
                }
                if hidden_cols.is_empty() {
                    plan.columns = plan.columns.max(c);
                }
                plan.rows.push(values);
            }
        }
        plan.hidden_cols = hidden_had_data.into_iter().filter(|&had| had).count();
        *left = left
            .checked_sub(plan.columns.saturating_mul(count))
            .ok_or(Error::Limit("max_cells", limits.max_cells))?;
        Ok(plan)
    }

    /// The text of a cell and the tables in it. A small list among these gives lines of the text, at its
    /// place: behind the end of the table around it nobody could tell which row it belongs to.
    fn fill(
        cell: &Node,
        left: &mut usize,
        limits: Limits,
        depth: usize,
        pictures: &mut impl FnMut(&Node, &mut String),
        more: &mut impl FnMut(&Node, &str, &mut (usize, Around)) -> T,
    ) -> Result<(String, Vec<Self>)> {
        let words = cell.words(T::ADDRESSES)?;
        if words.tables.is_empty() {
            let mut content = words.lines();
            pictures(cell, &mut content);
            return Ok((content, vec![]));
        }
        let (mut parts, mut nested, mut from) = (vec![], vec![], 0);
        for (table, &place) in words.tables.iter().zip(&words.places) {
            let child = Self::lay(table, left, limits, depth + 1, pictures, more)?;
            match T::LISTS.then(|| child.list()).flatten() {
                Some(list) => {
                    parts.extend([tidy(&words.text[from..place]), list]);
                    from = place;
                }
                None => nested.push(child),
            }
        }
        parts.push(tidy(&words.text[from..]));
        parts.retain(|part| !part.is_empty());
        let mut content = parts.join("\n");
        pictures(cell, &mut content);
        Ok((content, nested))
    }

    /// The lines of a small list in a cell. A table with a caption or with tables inside is none.
    fn list(&self) -> Option<String> {
        let inside = !self.nested.is_empty() || !self.above.is_empty();
        if !self.caption.is_empty() || inside || self.hidden_cols > 0 {
            return None;
        }
        self.inner().lines(&mut |row| self.looks(row))
    }

    /// Whether a row at the top names the columns by its look.
    fn is_named(&self) -> bool {
        self.inner().named(&mut |row| self.looks(row))
    }

    /// How the cells of a row look.
    fn looks(&self, row: usize) -> Vec<(usize, Look)> {
        let before: usize = self.rows[..row].iter().map(Vec::len).sum();
        let cells = self.rows[row].iter().zip(&self.more[before..]);
        let looks = cells.map(|(cell, more)| Some((cell.0, more.look()?)));
        looks.flatten().collect()
    }

    /// Whether the places of the values say what they are.
    fn places(&self) -> bool {
        self.inner().places()
    }

    fn inner(&self) -> Inner<'_> {
        Inner {
            rows: &self.rows,
            columns: self.columns,
            spans: &self.spans,
            headers: self.headers,
        }
    }
}

impl Plan {
    fn build(node: &Node, left: &mut usize, limits: Limits, depth: usize) -> Result<Self> {
        Self::lay(node, left, limits, depth, &mut |_, _| {}, &mut |cell,
                                                                   _,
                                                                   (
            row,
            around,
        )| {
            (*row < Header::LOOKS).then(|| cell.look(around))?
        })
    }

    /// Gives every text in the table and in those inside.
    fn texts(&self, give: &mut impl FnMut(&str)) {
        give(&self.caption);
        self.rows.iter().flatten().for_each(|(_, text)| give(text));
        let nested = self.nested.iter().map(|(.., child)| child);
        for child in self.above.iter().chain(nested) {
            child.texts(give);
        }
    }

    fn emit(self, out: &mut Builder, parent: Option<ParentCell>) -> Result<()> {
        html::note_hidden(out, &[("columns", self.hidden_cols)]);
        for child in self.above {
            child.emit(out, None)?;
        }
        let index = out.doc.tables.len();
        let source = Source::Element {
            element: out.doc.blocks.len() + 1,
        };
        if !self.caption.is_empty() {
            out.prose(&self.caption, Kind::Caption, source.clone(), None)?;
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
        let (mut looks, mut more) = (Vec::new(), self.more.into_iter());
        for row in self.rows {
            if looks.len() < Header::LOOKS {
                let cells = row.iter().map(|cell| cell.0).zip(more.by_ref());
                let cells = cells.filter_map(|(column, look)| Some((column, look?)));
                looks.push(cells.collect());
            }
            for (c, value) in row {
                fields[c] = value;
            }
            grid.row(out, &fields, source.clone())?;
            for field in &mut fields {
                field.clear()
            }
        }
        let mut looks = |row: usize| looks.get_mut(row).map(std::mem::take).unwrap_or_default();
        grid.finish_shown(out, &mut looks)?;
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
