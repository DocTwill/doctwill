//! Text containers the Office reader does not enter at their original
//! position. Do this before list numbering and the regular run/table passes.
use super::{
    numbering,
    package::{self, Edits, Package},
    xml::Tags,
};
use crate::tree::Node;
use doctwill_core::{Error, Result};
use memchr::memmem;
use office_oxide::docx::{RunProperties, StyleSheet};
use quick_xml::{escape::escape, events::Event};
use regex::Regex;
use std::sync::LazyLock;

const WORD: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const STRICT: &str = "http://purl.oclc.org/ooxml/wordprocessingml/main";
const MC: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";
// The shared drawing reader understands wps:wsp, including its text box.
const SHAPE: &str = "http://schemas.microsoft.com/office/word/2010/wordprocessingShape";
const GROUP: &str = "http://schemas.microsoft.com/office/word/2010/wordprocessingGroup";
const CANVAS: &str = "http://schemas.microsoft.com/office/word/2010/wordprocessingCanvas";
const LOCKED_CANVAS: &str = "http://schemas.openxmlformats.org/drawingml/2006/lockedCanvas";
const LOCKED_CANVAS_STRICT: &str = "http://purl.oclc.org/ooxml/drawingml/lockedCanvas";
const DRAWING: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const DRAWING_STRICT: &str = "http://purl.oclc.org/ooxml/drawingml/main";
const WP_DRAWING: &str = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing";
const WP_DRAWING_STRICT: &str = "http://purl.oclc.org/ooxml/drawingml/wordprocessingDrawing";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const REL_STRICT: &str = "http://purl.oclc.org/ooxml/officeDocument/relationships";
const DECORATIVE: &str = "http://schemas.microsoft.com/office/drawing/2017/decorative";

/// Whether a `<wp:docPr>` or `<p:cNvPr>` / `<pic:cNvPr>` carries Office 2019+
/// `<adec:decorative val="1"/>` marking the drawing purely decorative.
pub(super) fn is_decorative_props(node: Node<'_, '_>) -> bool {
    node.descendants().skip(1).any(|d| {
        d.is_element()
            && d.tag_name().namespace() == Some(DECORATIVE)
            && d.tag_name().name() == "decorative"
            && d.attribute("val")
                .is_some_and(|v| crate::visibility::truth(v) == Some(true))
    })
}

/// Blank `descr` and `title` attribute values on a decorative drawing's property element.
pub(super) fn blank_description_attrs(node: Node<'_, '_>, edits: &mut Edits) {
    for attr in node.attributes() {
        if matches!(attr.name(), "descr" | "title") && !attr.value().is_empty() {
            edits.push((attr.range_value(), String::new()));
        }
    }
}

/// Which of the names that ask for a tree stand in a part, all looked for in one pass if it is long. None
/// of them holds the sign that stands before the name of an element, so none can hide behind another one.
struct Named(u16);

impl Named {
    const ALL: [&str; 12] = [
        "ruby",
        "oMath",
        "ptab",
        "lockedCanvas",
        "wpc",
        "hMerge",
        "trPr",
        "decorative",
        "dataBinding",
        "fldSimple",
        "instrText",
        "AlternateContent",
    ];

    /// To make the one search takes a process longer than twelve in a part that is shorter than this.
    const LONG: usize = 1 << 16;

    fn read(xml: &str) -> Self {
        static ANY: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(&Named::ALL.join("|")).expect("a list of names"));
        if xml.len() < Self::LONG {
            let stands = |name: &&str| memmem::find(xml.as_bytes(), name.as_bytes()).is_some();
            let found = Self::ALL.into_iter().filter(stands).map(Self::bit);
            return Self(found.fold(0, |all, one| all | one));
        }
        let found = ANY.find_iter(xml).map(|name| Self::bit(name.as_str()));
        Self(found.fold(0, |all, one| all | one))
    }

    fn bit(name: &str) -> u16 {
        let place = Self::ALL.iter().position(|one| *one == name);
        place.map_or(0, |place| 1 << place)
    }

    fn has(&self, name: &str) -> bool {
        self.0 & Self::bit(name) != 0
    }
}

/// Inspect fields only where a number ends in a separator. A bare PAGE
/// in a footer is handled by the margin pass.
fn page_candidate(xml: &str) -> bool {
    static LABEL: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[0-9][-–]</").expect("page label"));
    static PAGE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\bPAGE\b").expect("field name"));
    LABEL.is_match(xml) && PAGE.is_match(xml)
}

fn word(node: Node<'_, '_>) -> bool {
    matches!(node.tag_name().namespace(), Some(WORD | STRICT))
}

fn drawing(node: Node<'_, '_>) -> bool {
    matches!(node.tag_name().namespace(), Some(DRAWING | DRAWING_STRICT))
}

fn locked_canvas(node: Node<'_, '_>) -> bool {
    matches!(
        node.tag_name().namespace(),
        Some(LOCKED_CANVAS | LOCKED_CANVAS_STRICT)
    )
}

pub(super) struct Content {
    pub left: u64,
    pub missing_page: bool,
    limit: usize,
    styles: Option<StyleSheet>,
    toggles: super::toggles::Styles,
    /// Custom XML parts keyed by uppercase `ds:itemID`, loaded lazily on `<w:dataBinding>`.
    custom_xml: Option<std::collections::HashMap<String, String>>,
    /// Ids of notes and comments that tracked-deleted table rows refer to.
    pub deleted_notes: super::notes::Ids,
}

impl Content {
    pub fn new(left: u64, limit: usize, toggles: super::toggles::Styles) -> Self {
        Self {
            left,
            missing_page: false,
            limit,
            styles: None,
            toggles,
            custom_xml: None,
            deleted_notes: Default::default(),
        }
    }

    /// Work on parts of the body, notes and margins in the same way. Only
    /// build a tree for a part with a candidate, never for an ordinary table.
    pub fn rewrite(
        &mut self,
        package: &mut Package<'_>,
        xml: &str,
        misplaced: bool,
    ) -> Result<Option<String>> {
        let parts = self.containers(package, xml, misplaced)?;
        let text = parts.as_deref().unwrap_or(xml);
        if let Some(changed) = self.toggles.apply(text, &mut self.left, self.limit)? {
            return Ok(Some(changed));
        }
        Ok(parts)
    }

    fn containers(
        &mut self,
        package: &mut Package<'_>,
        xml: &str,
        misplaced: bool,
    ) -> Result<Option<String>> {
        let named = Named::read(xml);
        let ruby = named.has("ruby");
        let math = named.has("oMath");
        let ptab = named.has("ptab");
        let canvas = (named.has("lockedCanvas") || named.has("wpc")) && has_canvas(xml);
        let hmerge = named.has("hMerge");
        let del_row = named.has("trPr") && has_deleted_row(xml);
        let decorative = named.has("decorative") && has_element_tag(xml, b"decorative");
        let binding = named.has("dataBinding");
        let fields = (named.has("fldSimple") || named.has("instrText"))
            && (super::fields::has_utf8_keyword(xml) || page_candidate(xml));
        if !ruby
            && !math
            && !ptab
            && !canvas
            && !hmerge
            && !del_row
            && !decorative
            && !binding
            && !fields
            && !misplaced
            && !(named.has("AlternateContent") && needs_alternate_resolution(xml))
            && !loose_break(xml)
        {
            return Ok(None);
        }
        if binding && self.custom_xml.is_none() {
            self.load_custom_xml(package);
        }
        if (ruby || math || canvas || fields) && self.styles.is_none() {
            self.styles = package::text(package, "word/styles.xml")
                .ok()
                .flatten()
                .filter(|xml| xml.contains("vanish"))
                .map(|xml| super::names::canonical(&xml).unwrap_or(xml))
                .and_then(|xml| StyleSheet::parse(xml.as_bytes()).ok());
        }
        let doc = match crate::tree::parse(xml) {
            Ok(doc) => doc,
            Err(error @ Error::Limit(..)) => return Err(error),
            Err(_) => return Ok(None),
        };
        let mut edits = Edits::new();
        let mut through = 0;
        for node in doc.descendants().filter(Node::is_element) {
            if node.range().start < through {
                continue;
            }
            match node.tag_name().name() {
                "AlternateContent" if node.tag_name().namespace() == Some(MC) => {
                    self.alternative(node, xml, &mut edits)?;
                }
                "wpc" if node.tag_name().namespace() == Some(CANVAS) => {
                    self.word_canvas(node, xml, &mut edits)?;
                }
                "lockedCanvas" if locked_canvas(node) => {
                    through = node.range().end;
                    self.locked_canvas(node, xml, &mut edits)?;
                }
                "fldSimple" if fields && word(node) => {
                    if self.simple_field(node, &mut edits)? {
                        through = node.range().end;
                    }
                }
                "p" if fields && word(node) => {
                    self.complex_fields(node, &mut edits)?;
                }
                "tr" if hmerge && word(node) => {
                    self.hmerge_row(node, &mut edits)?;
                }
                "docPr" if decorative && is_decorative_props(node) => {
                    blank_description_attrs(node, &mut edits);
                    if let Some(holder) = node
                        .parent_element()
                        .filter(|p| matches!(p.tag_name().name(), "inline" | "anchor"))
                    {
                        for d in holder.descendants().filter(Node::is_element) {
                            if d.tag_name().name() == "cNvPr" {
                                blank_description_attrs(d, &mut edits);
                            }
                        }
                    }
                }
                "cNvPr" if decorative && is_decorative_props(node) => {
                    blank_description_attrs(node, &mut edits);
                }
                "sdt" if binding && word(node) => {
                    if self.resolve_sdt_binding(node, xml, &mut edits)? {
                        through = node.range().end;
                    }
                }
                "ruby" if word(node) => {
                    let Some(run) = node
                        .parent_element()
                        .filter(|p| word(*p) && p.has_tag_name("r"))
                    else {
                        continue;
                    };
                    let text = self.ruby(node);
                    let prefix = package::prefix(run);
                    let replacement = format!(
                        "<{prefix}t xml:space=\"preserve\">{}</{prefix}t>",
                        escape(&text)
                    );
                    self.charge(replacement.len().saturating_sub(node.range().len()))?;
                    through = node.range().end;
                    edits.push((node.range(), replacement));
                }
                "oMathPara" | "oMath" if super::math::is_math(node) => {
                    let word_ancestor = node.ancestors().skip(1).find(|n| word(*n));
                    let prefix = word_ancestor.map_or_else(String::new, package::prefix);
                    let in_para = node
                        .ancestors()
                        .skip(1)
                        .any(|n| word(n) && n.has_tag_name("p"));
                    let formatted = super::math::format(node, &|run| self.hidden(run));
                    let marks = self.marks(node, xml, &prefix);
                    let replacement = math_xml(&prefix, &formatted, &marks, in_para);
                    self.charge(replacement.len().saturating_sub(node.range().len()))?;
                    through = node.range().end;
                    edits.push((node.range(), replacement));
                }
                "ptab" if word(node) => {
                    let prefix = package::prefix(node);
                    let replacement = format!("<{prefix}tab/>");
                    self.charge(replacement.len().saturating_sub(node.range().len()))?;
                    through = node.range().end;
                    edits.push((node.range(), replacement));
                }
                "tbl" if word(node) => {
                    if !del_row || !self.strip_deleted_rows(node, &mut edits)? {
                        self.table(node, xml, &mut edits)?;
                    }
                }
                // A break belongs in a run. Some generators write it in the
                // paragraph itself, where the reader would skip it and join
                // the words on either side; LibreOffice shows the break
                // there. Put it in a run of its own.
                "br" if word(node)
                    && node
                        .parent_element()
                        .is_some_and(|p| word(p) && p.has_tag_name("p")) =>
                {
                    let prefix = package::prefix(node);
                    let replacement = format!("<{prefix}r>{}</{prefix}r>", &xml[node.range()]);
                    self.charge(replacement.len().saturating_sub(node.range().len()))?;
                    through = node.range().end;
                    edits.push((node.range(), replacement));
                }
                _ => {}
            }
        }
        Ok((!edits.is_empty()).then(|| package::splice(xml, edits)))
    }

    fn charge(&mut self, bytes: usize) -> Result<()> {
        self.left = self
            .left
            .checked_sub(bytes as u64)
            .ok_or(Error::Limit("max_archive_bytes", self.limit))?;
        Ok(())
    }

    /// CT_Ruby stores the pronunciation first. Write the word where its
    /// parent run stands and put the reading in parentheses, like HTML rt.
    fn ruby(&self, node: Node<'_, '_>) -> String {
        let mut base = String::new();
        let mut reading = String::new();
        for part in node.children().filter(|n| word(*n)) {
            let out = match part.tag_name().name() {
                "rubyBase" => &mut base,
                "rt" => &mut reading,
                _ => continue,
            };
            // CT_RubyContent can carry tracked insertions/deletions. Only
            // descend through wrappers that show their contents.
            let mut skip = 0;
            for inner in part.descendants().skip(1).filter(Node::is_element) {
                if inner.range().start < skip {
                    continue;
                }
                if word(inner) {
                    match inner.tag_name().name() {
                        "ins" | "moveTo" | "customXml" | "sdt" | "sdtContent" | "smartTag"
                        | "dir" | "bdo" => continue,
                        "r" if !self.hidden(inner) => {
                            for item in inner.children().filter(|n| word(*n)) {
                                match item.tag_name().name() {
                                    "t" => out.push_str(item.text().unwrap_or_default()),
                                    "tab" | "ptab" => out.push('\t'),
                                    "cr" | "br" => out.push('\n'),
                                    "noBreakHyphen" => out.push('\u{2011}'),
                                    _ => {}
                                }
                            }
                        }
                        _ => {}
                    }
                }
                skip = inner.range().end;
            }
        }
        if !reading.trim().is_empty() {
            base.push('(');
            base.push_str(reading.trim());
            base.push(')');
        }
        base
    }

    /// Runs with the marks of the notes and comments on an equation, which its text cannot hold.
    fn marks(&self, equation: Node<'_, '_>, xml: &str, prefix: &str) -> String {
        let mut runs = String::new();
        for mark in equation.descendants().filter(|n| word(*n)) {
            let name = mark.tag_name().name();
            let above = || mark.ancestors().take_while(|n| *n != equation);
            if matches!(
                name,
                "footnoteReference" | "endnoteReference" | "commentReference"
            ) && !above().any(|n| word(n) && matches!(n.tag_name().name(), "del" | "moveFrom"))
                && !above().any(|n| n.tag_name().name() == "r" && self.hidden(n))
            {
                runs += &format!("<{prefix}r>{}</{prefix}r>", &xml[mark.range()]);
            }
        }
        runs
    }

    fn hidden(&self, run: Node<'_, '_>) -> bool {
        let Some(properties) = run.children().find(|n| word(*n) && n.has_tag_name("rPr")) else {
            return false;
        };
        let mut direct = RunProperties::default();
        for item in properties.children().filter(|n| word(*n)) {
            let val = package::attribute(item, "val");
            match item.tag_name().name() {
                "vanish" => direct.hidden = Some(numbering::is_on(val)),
                "rStyle" => direct.style_id = val.map(str::to_owned),
                _ => {}
            }
        }
        direct.hidden.unwrap_or_else(|| {
            direct.style_id.is_some()
                && self
                    .styles
                    .as_ref()
                    .is_some_and(|sheet| sheet.effective_hidden(None, Some(&direct)))
        })
    }

    /// A table is a block. Some producers put it under a paragraph, where
    /// only runs are read. End the paragraph and reopen it after the table.
    /// A cell or text box ends the search, even inside an outer paragraph.
    fn table(&mut self, node: Node<'_, '_>, xml: &str, edits: &mut Edits) -> Result<()> {
        let mut path = vec![];
        for parent in node.ancestors().skip(1) {
            if !word(parent) {
                break;
            }
            match parent.tag_name().name() {
                "sdt" | "sdtContent" | "customXml" | "ins" | "moveTo" => path.push(parent),
                "p" => {
                    path.push(parent);
                    let mut names = vec![];
                    let mut open = String::new();
                    for &element in path.iter().rev() {
                        let at = element.range().start;
                        let mut reader = Tags::new(&xml[at..], true);
                        let Ok(Event::Start(tag)) = reader.read_event() else {
                            return Ok(());
                        };
                        let start = &xml[at..at + reader.buffer_position() as usize];
                        self.charge(start.len() + tag.name().0.len() + 3)?;
                        names.push(tag.name().0.to_owned());
                        open.push_str(start);
                    }
                    let mut close = String::new();
                    for name in names.into_iter().rev() {
                        close.push_str(&format!("</{name}>"));
                    }
                    let range = node.range();
                    edits.push((range.start..range.start, close));
                    edits.push((range.end..range.end, open));
                    break;
                }
                _ => break,
            }
        }
        Ok(())
    }

    /// Whether a drawing canvas is hidden by its own `cNvPr`, an enclosing
    /// group, an enclosing `wp:docPr hidden="1"`, or a vanished Word run.
    fn drawing_hidden(&self, node: Node<'_, '_>) -> bool {
        if crate::visibility::hides(node) {
            return true;
        }
        for ancestor in node.ancestors().skip(1) {
            if matches!(
                ancestor.tag_name().namespace(),
                Some(WP_DRAWING | WP_DRAWING_STRICT)
            ) && matches!(ancestor.tag_name().name(), "inline" | "anchor")
                && ancestor.children().any(|child| {
                    child.is_element()
                        && child.tag_name().name() == "docPr"
                        && child
                            .attribute("hidden")
                            .is_some_and(crate::visibility::flagged)
                })
            {
                return true;
            }
            if word(ancestor) && ancestor.has_tag_name("r") && self.hidden(ancestor) {
                return true;
            }
        }
        false
    }

    /// WordprocessingCanvas (`<wpc:wpc>`) groups Word shapes and pictures inside
    /// a drawing canvas. Rename its wrapper to `wgp` so `office_oxide`'s
    /// `parse_graphic` descends into it while preserving namespace declarations.
    fn word_canvas(&mut self, node: Node<'_, '_>, xml: &str, edits: &mut Edits) -> Result<()> {
        if self.drawing_hidden(node) {
            return Ok(());
        }
        let range = node.range();
        let slice = &xml[range.clone()];
        let Some(open_gt) = slice.find('>') else {
            return Ok(());
        };
        if slice[..open_gt].ends_with('/') {
            return Ok(());
        }
        let Some(close_start) = slice.rfind("</") else {
            return Ok(());
        };
        let name_end = slice[1..open_gt]
            .find(|c: char| c.is_ascii_whitespace())
            .map_or(open_gt, |i| 1 + i);
        let open_rep = format!("<_wgp:wgp xmlns:_wgp=\"{GROUP}\"");
        let close_rep = "</_wgp:wgp>".to_owned();
        let growth = open_rep
            .len()
            .saturating_sub(name_end)
            .saturating_add(close_rep.len().saturating_sub(slice.len() - close_start));
        self.charge(growth)?;
        edits.push((range.start..range.start + name_end, open_rep));
        edits.push((range.start + close_start..range.end, close_rep));
        Ok(())
    }

    /// DrawingML Locked Canvas (`<lc:lockedCanvas>`, ECMA-376 §20.3) holds
    /// DrawingML `<a:sp>/<a:txSp>/<a:txBody>` shapes, tables and `<a:pic>`
    /// images that `office_oxide`'s DOCX reader skips. Translate visible text
    /// into a `<wps:wsp><wps:txbx><w:txbxContent>` sibling alongside any
    /// preserved `<a:pic>` elements inside a `wgp` wrapper.
    fn locked_canvas(&mut self, node: Node<'_, '_>, xml: &str, edits: &mut Edits) -> Result<()> {
        if self.drawing_hidden(node) {
            return Ok(());
        }
        let word_ancestor = node.ancestors().skip(1).find(|n| word(*n));
        let prefix = word_ancestor.map_or_else(String::new, package::prefix);
        let mut pics = String::new();
        let mut blocks = String::new();
        collect_canvas_children(node, xml, &prefix, &mut pics, &mut blocks, 0);
        if blocks.is_empty() {
            return Ok(());
        }
        let range = node.range();
        let slice = &xml[range.clone()];
        let open_attrs = slice
            .find('>')
            .map(|gt| {
                let head = slice[..gt].trim_end_matches('/');
                head[1..]
                    .find(|c: char| c.is_ascii_whitespace())
                    .map_or("", |i| &head[1 + i..])
            })
            .unwrap_or("");
        let replacement = format!(
            "<_wgp:wgp xmlns:_wgp=\"{GROUP}\"{open_attrs}>{pics}\
             <wsp xmlns=\"{SHAPE}\"><txbx><{prefix}txbxContent>{blocks}</{prefix}txbxContent></txbx></wsp>\
             </_wgp:wgp>"
        );
        self.charge(replacement.len().saturating_sub(range.len()))?;
        edits.push((range, replacement));
        Ok(())
    }

    /// Expand a resultless `<w:fldSimple w:instr="EQ ...|MACROBUTTON ..."/>`
    /// into a visible Word run. Returns true if replaced.
    fn simple_field(&mut self, node: Node<'_, '_>, edits: &mut Edits) -> Result<bool> {
        let Some(instr) = package::attribute(node, "instr") else {
            return Ok(false);
        };
        // Only fill in when the field carries no cached text of its own.
        let mut has_run = false;
        let mut all_hidden = true;
        for desc in node.descendants().skip(1).filter(|n| word(*n)) {
            if desc.has_tag_name("r") {
                has_run = true;
                if !self.hidden(desc) {
                    all_hidden = false;
                }
            } else if desc.has_tag_name("t") && !desc.text().unwrap_or_default().trim().is_empty() {
                return Ok(false);
            }
        }
        if has_run && all_hidden {
            return Ok(false);
        }
        let Some(rendered) = super::fields::format_visible_field(instr, true)
            .or_else(|| self.page_label(instr, node))
        else {
            return Ok(false);
        };
        let prefix = package::prefix(node);
        let replacement = format!(
            "<{prefix}r><{prefix}t xml:space=\"preserve\">{}</{prefix}t></{prefix}r>",
            escape(&rendered)
        );
        self.charge(replacement.len().saturating_sub(node.range().len()))?;
        edits.push((node.range(), replacement));
        Ok(true)
    }

    /// Word computes PAGE while laying out a document. If it saved no
    /// result for the last part of a numbered label, name the missing
    /// field instead of silently leaving the separator at the end.
    fn page_label(&mut self, instr: &str, field: Node<'_, '_>) -> Option<String> {
        let name = instr.split_whitespace().next()?;
        if !name.eq_ignore_ascii_case("PAGE") {
            return None;
        }
        let mut before = field.prev_sibling()?;
        while !before.is_element() {
            before = before.prev_sibling()?;
        }
        if !word(before) || !before.has_tag_name("r") || self.hidden(before) {
            return None;
        }
        let previous = before
            .children()
            .rfind(|n| word(*n) && n.has_tag_name("t"))?;
        if !super::fields::numbered_prefix(previous.text()?) {
            return None;
        }
        self.missing_page = true;
        Some("(page)".into())
    }

    /// Expand resultless complex fields (`<w:fldChar begin>..<w:instrText>..<w:fldChar end>`)
    /// inside one paragraph when they are visible `EQ` fields or buttons.
    fn complex_fields(&mut self, para: Node<'_, '_>, edits: &mut Edits) -> Result<()> {
        let mut runs = Vec::new();
        collect_para_runs(para, &mut runs, 0);
        if !runs.iter().any(|r| {
            r.children()
                .any(|c| word(c) && matches!(c.tag_name().name(), "fldChar" | "instrText"))
        }) {
            return Ok(());
        }
        #[derive(Default)]
        struct ComplexField<'a, 'i> {
            in_result: bool,
            start: Option<Node<'a, 'i>>,
            result_text: bool,
            has_result: bool,
            any_visible_instr: bool,
            instr: String,
            /// The parts of the code, each with its place in it, and the place of the first field there.
            parts: Vec<(usize, Node<'a, 'i>)>,
            nested: Option<usize>,
        }
        let prefix = package::prefix(para);
        let mut stack: Vec<ComplexField<'_, '_>> = Vec::new();
        for run in runs {
            let hidden = self.hidden(run);
            for child in run.children().filter(|n| word(*n)) {
                match child.tag_name().name() {
                    "fldChar" => match package::attribute(child, "fldCharType") {
                        Some("begin") => {
                            if let Some(top) = stack.last_mut() {
                                top.nested.get_or_insert(top.instr.len());
                            }
                            stack.push(ComplexField {
                                start: Some(run),
                                ..ComplexField::default()
                            });
                        }
                        Some("separate") => {
                            if let Some(top) = stack.last_mut() {
                                top.in_result = true;
                            }
                        }
                        Some("end") => {
                            let Some(field) = stack.pop() else {
                                continue;
                            };
                            if field.has_result
                                || !field.any_visible_instr
                                || !stack.iter().all(|f| f.in_result)
                            {
                                continue;
                            }
                            let nested = field.nested.filter(|_| !field.in_result);
                            let text = nested.and_then(|nested| {
                                super::fields::button_text(field.instr.as_bytes(), nested)
                            });
                            // The text of a button shows where it stands, with the fields in it.
                            if let Some(text) = text {
                                for (start, part) in field.parts {
                                    let words = part.text().unwrap_or_default();
                                    let code = text.saturating_sub(start).min(words.len());
                                    if code < words.len() {
                                        let shown = format!(
                                            "<{prefix}instrText>{}</{prefix}instrText><{prefix}t xml:space=\"preserve\">{}</{prefix}t>",
                                            escape(&words[..code]),
                                            escape(&words[code..])
                                        );
                                        self.charge(
                                            shown.len().saturating_sub(part.range().len()),
                                        )?;
                                        edits.push((part.range(), shown));
                                    }
                                }
                                continue;
                            }
                            let Some(rendered) =
                                super::fields::format_visible_field(&field.instr, true).or_else(
                                    || {
                                        if field.result_text || hidden || !stack.is_empty() {
                                            return None;
                                        }
                                        self.page_label(&field.instr, field.start?)
                                    },
                                )
                            else {
                                continue;
                            };
                            let sep = if field.in_result {
                                String::new()
                            } else {
                                format!(
                                    "<{prefix}r><{prefix}fldChar {prefix}fldCharType=\"separate\"/></{prefix}r>"
                                )
                            };
                            let insertion = format!(
                                "{sep}<{prefix}r><{prefix}t xml:space=\"preserve\">{}</{prefix}t></{prefix}r>",
                                escape(&rendered)
                            );
                            self.charge(insertion.len())?;
                            let at = run.range().start;
                            edits.push((at..at, insertion));
                        }
                        _ => {}
                    },
                    "instrText" => {
                        let outer_visible = stack.len() <= 1
                            || stack[..stack.len() - 1].iter().all(|f| f.in_result);
                        if !hidden
                            && outer_visible
                            && let Some(top) = stack.last_mut()
                            && !top.in_result
                        {
                            top.any_visible_instr = true;
                            top.parts.push((top.instr.len(), child));
                            top.instr.push_str(child.text().unwrap_or_default());
                        }
                    }
                    "t" => {
                        if let Some(top) = stack.last_mut()
                            && top.in_result
                            && !child.text().unwrap_or_default().is_empty()
                        {
                            top.result_text = true;
                            top.has_result |= !hidden;
                        }
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }

    /// Fold ECMA-376 §17.4.22 legacy `<w:hMerge w:val="restart"/>` + `<w:hMerge/>`
    /// horizontal cell merges in one `<w:tr>` into standard `<w:gridSpan>`.
    fn hmerge_row(&mut self, row: Node<'_, '_>, edits: &mut Edits) -> Result<()> {
        let cells: Vec<Node<'_, '_>> = row
            .children()
            .filter(|n| word(*n) && n.has_tag_name("tc"))
            .collect();
        if cells.len() < 2 {
            return Ok(());
        }
        let mut i = 0;
        while i < cells.len() {
            let (base_span, grid_node, hm_node, hm_kind) = cell_hmerge_info(cells[i]);
            let Some(hm_node) = hm_node.filter(|_| hm_kind == Some("restart")) else {
                i += 1;
                continue;
            };
            let mut total = base_span;
            let mut j = i + 1;
            while j < cells.len() {
                let (cspan, _, _, chm) = cell_hmerge_info(cells[j]);
                if !matches!(chm, Some(v) if v != "restart") {
                    break;
                }
                let has_content = cells[j].descendants().any(|n| {
                    word(n)
                        && ((n.has_tag_name("t")
                            && !n.text().unwrap_or_default().trim().is_empty())
                            || matches!(n.tag_name().name(), "tbl" | "drawing" | "pict"))
                });
                if has_content {
                    break;
                }
                total = total.saturating_add(cspan).min(63);
                edits.push((cells[j].range(), String::new()));
                j += 1;
            }
            if j > i + 1 {
                let prefix = package::prefix(hm_node);
                let replacement = format!("<{prefix}gridSpan {prefix}val=\"{total}\"/>");
                self.charge(replacement.len().saturating_sub(hm_node.range().len()))?;
                if let Some(gn) = grid_node {
                    edits.push((gn.range(), String::new()));
                }
                edits.push((hm_node.range(), replacement));
            }
            i = j;
        }
        Ok(())
    }
}

fn cell_hmerge_info<'a, 'i>(
    tc: Node<'a, 'i>,
) -> (
    u32,
    Option<Node<'a, 'i>>,
    Option<Node<'a, 'i>>,
    Option<&'a str>,
) {
    let tcpr = tc.children().find(|n| word(*n) && n.has_tag_name("tcPr"));
    let grid_node = tcpr.and_then(|p| {
        p.children()
            .find(|n| word(*n) && n.has_tag_name("gridSpan"))
    });
    let span = grid_node
        .and_then(|n| package::attribute(n, "val"))
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(1)
        .clamp(1, 63);
    let hm_node = tcpr.and_then(|p| p.children().find(|n| word(*n) && n.has_tag_name("hMerge")));
    let hm_kind = hm_node.map(|n| package::attribute(n, "val").unwrap_or("continue"));
    (span, grid_node, hm_node, hm_kind)
}

fn collect_para_runs<'a, 'i>(container: Node<'a, 'i>, out: &mut Vec<Node<'a, 'i>>, depth: usize) {
    if depth >= 32 {
        return;
    }
    for child in container.children().filter(|n| word(*n)) {
        match child.tag_name().name() {
            "r" => out.push(child),
            "ins" | "moveTo" | "sdt" | "sdtContent" | "customXml" | "smartTag" | "hyperlink"
            | "dir" | "bdo" => collect_para_runs(child, out, depth + 1),
            _ => {}
        }
    }
}

fn has_canvas(xml: &str) -> bool {
    has_element_tag(xml, b"lockedCanvas") || has_element_tag(xml, b"wpc")
}

/// True only when `name` appears as an XML opening element local name (not an
/// `xmlns:prefix="..."` declaration or `uri="...name"` attribute value).
pub(super) fn has_element_tag(xml: &str, name: &[u8]) -> bool {
    let bytes = xml.as_bytes();
    memmem::find_iter(bytes, name).any(|at| {
        if at == 0 {
            return false;
        }
        if !matches!(
            bytes.get(at + name.len()),
            Some(b'>' | b'/' | b' ' | b'\t' | b'\r' | b'\n')
        ) {
            return false;
        }
        match bytes[at - 1] {
            b'<' => true,
            b':' => {
                let mut i = at - 1;
                while i > 0
                    && (bytes[i - 1].is_ascii_alphanumeric()
                        || matches!(bytes[i - 1], b'_' | b'-' | b'.'))
                {
                    i -= 1;
                }
                i > 0 && bytes[i - 1] == b'<'
            }
            _ => false,
        }
    })
}

fn collect_canvas_children(
    container: Node<'_, '_>,
    xml: &str,
    prefix: &str,
    pics: &mut String,
    blocks: &mut String,
    depth: usize,
) {
    if depth >= 64 {
        return;
    }
    for child in container.children().filter(Node::is_element) {
        if !drawing(child) || crate::visibility::hides(child) {
            continue;
        }
        match child.tag_name().name() {
            "grpSp" => collect_canvas_children(child, xml, prefix, pics, blocks, depth + 1),
            "pic" => pics.push_str(&xml[child.range()]),
            "sp" => {
                let shape_link = shape_hlink_id(child);
                for sub in child.children().filter(Node::is_element) {
                    if !drawing(sub) {
                        continue;
                    }
                    match sub.tag_name().name() {
                        "txBody" => append_txbody(sub, prefix, shape_link, blocks),
                        "txSp" => {
                            if let Some(body) = sub
                                .children()
                                .find(|n| n.is_element() && drawing(*n) && n.has_tag_name("txBody"))
                            {
                                append_txbody(body, prefix, shape_link, blocks);
                            }
                        }
                        _ => {}
                    }
                }
            }
            "txSp" => {
                if let Some(body) = child
                    .children()
                    .find(|n| n.is_element() && drawing(*n) && n.has_tag_name("txBody"))
                {
                    append_txbody(body, prefix, None, blocks);
                }
            }
            "graphicFrame" => {
                if let Some(tbl) = child
                    .descendants()
                    .find(|n| n.is_element() && drawing(*n) && n.has_tag_name("tbl"))
                {
                    append_drawing_table(tbl, prefix, blocks);
                }
            }
            _ => {}
        }
    }
}

fn shape_hlink_id<'a>(sp: Node<'a, '_>) -> Option<&'a str> {
    let nv = sp
        .children()
        .find(|n| n.is_element() && drawing(*n) && n.has_tag_name("nvSpPr"))?;
    let cnv = nv
        .children()
        .find(|n| n.is_element() && drawing(*n) && n.has_tag_name("cNvPr"))?;
    let hlink = cnv
        .children()
        .find(|n| n.is_element() && drawing(*n) && n.has_tag_name("hlinkClick"))?;
    hlink_id(hlink)
}

fn hlink_id<'a>(hlink: Node<'a, '_>) -> Option<&'a str> {
    if hlink
        .attribute("action")
        .is_some_and(|a| a.starts_with("ppaction://"))
    {
        return None;
    }
    let rid = hlink
        .attribute((REL, "id"))
        .or_else(|| hlink.attribute((REL_STRICT, "id")))
        .or_else(|| hlink.attribute("id"))?;
    (!rid.is_empty()).then_some(rid)
}

fn append_txbody(body: Node<'_, '_>, prefix: &str, shape_link: Option<&str>, out: &mut String) {
    for p in body
        .children()
        .filter(|n| n.is_element() && drawing(*n) && n.has_tag_name("p"))
    {
        append_drawing_para(p, prefix, shape_link, out);
    }
}

fn append_drawing_para(p: Node<'_, '_>, prefix: &str, shape_link: Option<&str>, out: &mut String) {
    let mut inner = String::new();
    for item in p.children().filter(Node::is_element) {
        if drawing(item) {
            match item.tag_name().name() {
                "r" | "fld" => append_drawing_run(item, prefix, shape_link, &mut inner),
                "br" => inner.push_str(&format!("<{prefix}r><{prefix}br/></{prefix}r>")),
                "tab" => inner.push_str(&format!("<{prefix}r><{prefix}tab/></{prefix}r>")),
                _ => {}
            }
        } else if super::math::is_math(item)
            && matches!(item.tag_name().name(), "oMathPara" | "oMath")
        {
            let formatted = super::math::format(item, &|_| false);
            inner.push_str(&math_xml(prefix, &formatted, "", true));
        } else if item.tag_name().name() == "m"
            && let Some(omath) = item.children().find(|n| {
                n.is_element()
                    && super::math::is_math(*n)
                    && matches!(n.tag_name().name(), "oMathPara" | "oMath")
            })
        {
            let formatted = super::math::format(omath, &|_| false);
            inner.push_str(&math_xml(prefix, &formatted, "", true));
        }
    }
    if !inner.is_empty() {
        out.push_str(&format!("<{prefix}p>{inner}</{prefix}p>"));
    }
}

fn append_drawing_run(
    item: Node<'_, '_>,
    prefix: &str,
    shape_link: Option<&str>,
    out: &mut String,
) {
    let Some(t) = item
        .children()
        .find(|n| n.is_element() && drawing(*n) && n.has_tag_name("t"))
    else {
        return;
    };
    let text = t.text().unwrap_or_default();
    if text.is_empty() {
        return;
    }
    let mut rpr_xml = String::new();
    let mut link = shape_link;
    if let Some(rpr) = item
        .children()
        .find(|n| n.is_element() && drawing(*n) && n.has_tag_name("rPr"))
    {
        if rpr.attribute("b").is_some_and(crate::visibility::flagged) {
            rpr_xml.push_str(&format!("<{prefix}b/>"));
        }
        if rpr.attribute("i").is_some_and(crate::visibility::flagged) {
            rpr_xml.push_str(&format!("<{prefix}i/>"));
        }
        if matches!(rpr.attribute("strike"), Some("sngStrike" | "dblStrike")) {
            rpr_xml.push_str(&format!("<{prefix}strike/>"));
        }
        if let Some(base) = rpr
            .attribute("baseline")
            .and_then(|v| v.parse::<i32>().ok())
        {
            if base > 0 {
                rpr_xml.push_str(&format!("<{prefix}vertAlign {prefix}val=\"superscript\"/>"));
            } else if base < 0 {
                rpr_xml.push_str(&format!("<{prefix}vertAlign {prefix}val=\"subscript\"/>"));
            }
        }
        if let Some(hlink) = rpr
            .children()
            .find(|n| n.is_element() && drawing(*n) && n.has_tag_name("hlinkClick"))
        {
            link = hlink_id(hlink);
        }
    }
    let run_xml = if rpr_xml.is_empty() {
        format!(
            "<{prefix}r><{prefix}t xml:space=\"preserve\">{}</{prefix}t></{prefix}r>",
            escape(text)
        )
    } else {
        format!(
            "<{prefix}r><{prefix}rPr>{rpr_xml}</{prefix}rPr><{prefix}t xml:space=\"preserve\">{}</{prefix}t></{prefix}r>",
            escape(text)
        )
    };
    if let Some(rid) = link {
        out.push_str(&format!(
            "<{prefix}hyperlink r:id=\"{}\" xmlns:r=\"{REL}\">{run_xml}</{prefix}hyperlink>",
            escape(rid)
        ));
    } else {
        out.push_str(&run_xml);
    }
}

fn append_drawing_table(tbl: Node<'_, '_>, prefix: &str, out: &mut String) {
    let mut rows = String::new();
    for tr in tbl
        .children()
        .filter(|n| n.is_element() && drawing(*n) && n.has_tag_name("tr"))
    {
        let mut cells = String::new();
        for tc in tr
            .children()
            .filter(|n| n.is_element() && drawing(*n) && n.has_tag_name("tc"))
        {
            if tc
                .attribute("hMerge")
                .is_some_and(crate::visibility::flagged)
            {
                continue;
            }
            let mut tc_pr = String::new();
            if let Some(span) = tc
                .attribute("gridSpan")
                .and_then(|v| v.parse::<u32>().ok())
                .filter(|&n| n > 1)
            {
                tc_pr.push_str(&format!("<{prefix}gridSpan {prefix}val=\"{span}\"/>"));
            }
            if tc
                .attribute("vMerge")
                .is_some_and(crate::visibility::flagged)
            {
                tc_pr.push_str(&format!("<{prefix}vMerge/>"));
            } else if tc
                .attribute("rowSpan")
                .and_then(|v| v.parse::<u32>().ok())
                .is_some_and(|n| n > 1)
            {
                tc_pr.push_str(&format!("<{prefix}vMerge {prefix}val=\"restart\"/>"));
            }
            let mut cell_body = String::new();
            if let Some(body) = tc
                .children()
                .find(|n| n.is_element() && drawing(*n) && n.has_tag_name("txBody"))
            {
                append_txbody(body, prefix, None, &mut cell_body);
            }
            if cell_body.is_empty() {
                cell_body.push_str(&format!("<{prefix}p/>"));
            }
            if tc_pr.is_empty() {
                cells.push_str(&format!("<{prefix}tc>{cell_body}</{prefix}tc>"));
            } else {
                cells.push_str(&format!(
                    "<{prefix}tc><{prefix}tcPr>{tc_pr}</{prefix}tcPr>{cell_body}</{prefix}tc>"
                ));
            }
        }
        if !cells.is_empty() {
            rows.push_str(&format!("<{prefix}tr>{cells}</{prefix}tr>"));
        }
    }
    if !rows.is_empty() {
        out.push_str(&format!("<{prefix}tbl>{rows}</{prefix}tbl>"));
    }
}

fn math_xml(prefix: &str, text: &str, marks: &str, in_para: bool) -> String {
    if text.is_empty() && marks.is_empty() {
        return String::new();
    }
    let mut runs = String::new();
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            runs.push_str(&format!("<{prefix}r><{prefix}br/></{prefix}r>"));
        }
        if !line.is_empty() {
            runs.push_str(&format!(
                "<{prefix}r><{prefix}t xml:space=\"preserve\">{}</{prefix}t></{prefix}r>",
                escape(line)
            ));
        }
    }
    runs.push_str(marks);
    if in_para {
        runs
    } else {
        format!("<{prefix}p>{runs}</{prefix}p>")
    }
}

/// Whether a break may stand outside a run: right after the start of a
/// paragraph, the end of its properties or of a run, or a mark between runs.
/// Only the bytes from each break back to the tag before it are looked at, so
/// the whole check is linear; the tree then decides.
fn loose_break(xml: &str) -> bool {
    let bytes = xml.as_bytes();
    memmem::find_iter(bytes, b"br").any(|at| {
        // The local name is br itself, not a name that ends in it.
        if at == 0 || !matches!(bytes[at - 1], b':' | b'<') {
            return false;
        }
        if !matches!(
            bytes.get(at + 2),
            Some(b'/' | b'>' | b' ' | b'\t' | b'\r' | b'\n')
        ) {
            return false;
        }
        let Some(open) = bytes[..at]
            .iter()
            .rposition(|b| !(b.is_ascii_alphanumeric() || matches!(b, b':' | b'_' | b'-' | b'.')))
        else {
            return false;
        };
        if bytes[open] != b'<' {
            return false;
        }
        let Some((_, previous)) = xml[..open].trim_end().rsplit_once('<') else {
            return false;
        };
        let name = previous
            .split(['>', '/', ' ', '\t', '\r', '\n'])
            .find(|part| !part.is_empty())
            .unwrap_or_default();
        let local = name.rsplit(':').next().unwrap_or_default();
        let ended = previous.starts_with('/') || previous.trim_end().ends_with("/>");
        match local {
            "p" => !ended,
            "pPr" | "r" | "hyperlink" => ended,
            "bookmarkStart" | "bookmarkEnd" | "proofErr" | "permStart" | "permEnd"
            | "commentRangeStart" | "commentRangeEnd" => true,
            _ => false,
        }
    })
}

/// Fast pre-check before building an XML tree for `<mc:AlternateContent>`:
/// skip ordinary DOCXs whose only MCE blocks are single-`wps` drawing wrappers
/// (`<mc:Choice Requires="wps"><w:drawing>...`), which the shared reader already
/// handles identically. Any textual branch, non-`wps` / multi-prefix `Requires`,
/// or `AlternateContent` without a standard `wps` drawing Choice triggers full
/// ECMA-376 Part 3 resolution.
fn needs_alternate_resolution(xml: &str) -> bool {
    if memmem::find(xml.as_bytes(), b"AlternateContent").is_none() {
        return false;
    }
    if textual_branch(xml) {
        return true;
    }
    let bytes = xml.as_bytes();
    let mut saw_choice = false;
    let mut through = 0;
    for at in memmem::find_iter(bytes, b"Choice") {
        if at < through {
            continue;
        }
        // Only inspect opening `<Choice` or `<prefix:Choice` tags.
        let before = &bytes[..at];
        let is_open = before
            .iter()
            .rposition(|&b| b == b'<' || b == b'>')
            .is_some_and(|lt| {
                bytes[lt] == b'<'
                    && bytes
                        .get(lt + 1)
                        .is_some_and(|&c| c != b'/' && c != b'!' && c != b'?')
                    && (lt + 1 == at || bytes[at - 1] == b':')
            });
        if !is_open {
            continue;
        }
        let rest = &xml[at + "Choice".len()..];
        let Some(end) = rest.find('>') else {
            return false;
        };
        through = at + "Choice".len() + end + 1;
        let attrs = &rest[..end];
        if !attrs.starts_with([' ', '\t', '\r', '\n', '/', '>']) && !attrs.is_empty() {
            continue;
        }
        saw_choice = true;
        if !(attrs.contains("Requires=\"wps\"") || attrs.contains("Requires='wps'")) {
            return true;
        }
    }
    !saw_choice
}

/// Drawing choices are common. A text branch must begin with a text
/// container. Check just the first child before asking for a tree.
fn textual_branch(xml: &str) -> bool {
    for name in ["Choice", "Fallback"] {
        let mut through = 0;
        for at in memmem::find_iter(xml.as_bytes(), name.as_bytes()) {
            if at < through {
                continue;
            }
            let rest = &xml[at + name.len()..];
            let Some(start) = rest.find(['<', '>']) else {
                return false;
            };
            through = at + name.len() + start;
            let Some(child) = rest[start..]
                .strip_prefix('>')
                .and_then(|s| s.trim_start().strip_prefix('<'))
            else {
                continue;
            };
            let tag = child
                .split(['>', '/', ' ', '\t', '\r', '\n', '<'])
                .next()
                .unwrap_or_default();
            if !matches!(
                tag.rsplit(':').next(),
                Some(
                    "" | "drawing"
                        | "pict"
                        | "object"
                        | "shape"
                        | "graphic"
                        | "Choice"
                        | "Fallback"
                )
            ) {
                return true;
            }
        }
    }
    false
}

/// Namespaces understood by WordprocessingML + DocTwill for ECMA-376 Part 3
/// `<mc:Choice Requires="...">` evaluation.
fn understood_mce_namespace(uri: &str) -> bool {
    matches!(
        uri,
        WORD | STRICT
            | SHAPE
            | GROUP
            | CANVAS
            | LOCKED_CANVAS
            | LOCKED_CANVAS_STRICT
            | DRAWING
            | DRAWING_STRICT
            | WP_DRAWING
            | WP_DRAWING_STRICT
            | REL
            | REL_STRICT
            | "http://schemas.microsoft.com/office/word/2010/wordml"
            | "http://schemas.microsoft.com/office/word/2012/wordml"
            | "http://schemas.microsoft.com/office/word/2015/wordml/symex"
            | "http://schemas.microsoft.com/office/word/2016/wordml/cid"
            | "http://schemas.microsoft.com/office/word/2018/wordml"
            | "http://schemas.microsoft.com/office/word/2018/wordml/cex"
            | "http://schemas.microsoft.com/office/word/2020/wordml/sdtdatahash"
            | "http://schemas.microsoft.com/office/word/2023/wordml/word16du"
            | "http://schemas.microsoft.com/office/word/2024/wordml/sdtformatlock"
            | "http://schemas.microsoft.com/office/word/2010/wordprocessingDrawing"
            | "http://schemas.microsoft.com/office/drawing/2010/main"
            | "http://schemas.openxmlformats.org/drawingml/2006/picture"
            | "http://purl.oclc.org/ooxml/drawingml/picture"
            | "http://schemas.openxmlformats.org/officeDocument/2006/math"
            | "http://purl.oclc.org/ooxml/officeDocument/math"
            | "http://schemas.openxmlformats.org/drawingml/2006/chart"
            | "http://purl.oclc.org/ooxml/drawingml/chart"
            | "http://schemas.microsoft.com/office/drawing/2007/8/2/chart"
            | "http://schemas.microsoft.com/office/drawing/2014/chartex"
            | "http://schemas.microsoft.com/office/drawing/2015/9/8/chartex"
            | "http://schemas.openxmlformats.org/drawingml/2006/diagram"
            | "http://purl.oclc.org/ooxml/drawingml/diagram"
            | "urn:schemas-microsoft-com:vml"
            | "urn:schemas-microsoft-com:office:office"
            | "urn:schemas-microsoft-com:office:word"
    )
}

fn is_word_content_container(node: Node<'_, '_>) -> bool {
    word(node)
        && matches!(
            node.tag_name().name(),
            "body"
                | "p"
                | "r"
                | "tc"
                | "tr"
                | "tbl"
                | "sdtContent"
                | "txbxContent"
                | "hdr"
                | "ftr"
                | "footnote"
                | "endnote"
                | "comment"
                | "hyperlink"
                | "ins"
                | "del"
                | "moveTo"
                | "moveFrom"
                | "customXml"
                | "smartTag"
        )
}

fn is_word_content_child(child: Node<'_, '_>) -> bool {
    (word(child)
        && matches!(
            child.tag_name().name(),
            "p" | "tbl"
                | "tr"
                | "tc"
                | "r"
                | "t"
                | "sdt"
                | "customXml"
                | "hyperlink"
                | "drawing"
                | "pict"
                | "object"
                | "ins"
                | "del"
                | "moveTo"
                | "moveFrom"
                | "fldSimple"
                | "bookmarkStart"
                | "bookmarkEnd"
                | "commentRangeStart"
                | "commentRangeEnd"
        ))
        || super::math::is_math(child)
}

impl Content {
    /// ECMA-376 Part 3: read the first Choice whose required namespaces we
    /// understand (ALL prefixes in `Requires`), otherwise the Fallback, never
    /// both. Carries over any `xmlns:*` declared locally on `<mc:AlternateContent>`
    /// or the selected branch onto the unwrapped children.
    fn alternative(&mut self, node: Node<'_, '_>, xml: &str, edits: &mut Edits) -> Result<()> {
        let branches = || node.children().filter(Node::is_element);
        let supported = |branch: &Node<'_, '_>| {
            branch.has_tag_name((MC, "Choice"))
                && branch.attribute("Requires").is_some_and(|names| {
                    !names.trim().is_empty()
                        && names.split_whitespace().all(|name| {
                            branch
                                .lookup_namespace_uri(Some(name))
                                .is_some_and(understood_mce_namespace)
                        })
                })
        };
        let Some(selected) = branches()
            .find(supported)
            .or_else(|| branches().find(|b| b.has_tag_name((MC, "Fallback"))))
        else {
            if node.parent_element().is_some_and(is_word_content_container) {
                edits.push((node.range(), String::new()));
            }
            return Ok(());
        };
        let mut children = selected.children().filter(Node::is_element);
        let Some(first) = children.next() else {
            if node.parent_element().is_some_and(is_word_content_container) {
                edits.push((node.range(), String::new()));
            }
            return Ok(());
        };
        let last = children.next_back().unwrap_or(first);
        if !selected
            .children()
            .filter(Node::is_element)
            .all(is_word_content_child)
        {
            return Ok(());
        }
        // Carry over any `xmlns:*` declared locally on `<mc:AlternateContent>` or `<mc:Choice>`/`<mc:Fallback>`.
        if xml[node.range().start..first.range().start].contains("xmlns") {
            let parent = node.parent();
            let mut local_ns: Vec<(&str, &str)> = Vec::new();
            for ns in selected.namespaces() {
                let Some(pfx) = ns.name() else {
                    continue;
                };
                if pfx == "xml" {
                    continue;
                }
                if parent.and_then(|p| p.lookup_namespace_uri(Some(pfx))) == Some(ns.uri()) {
                    continue;
                }
                if !local_ns.iter().any(|(seen, _)| *seen == pfx) {
                    local_ns.push((pfx, ns.uri()));
                }
            }
            if !local_ns.is_empty() {
                for ch in selected.children().filter(Node::is_element) {
                    let ch_xml = &xml[ch.range()];
                    let Some(open_end) = ch_xml.find('>') else {
                        continue;
                    };
                    let open_tag = &ch_xml[..open_end];
                    let Some(name_end) = open_tag
                        .find([' ', '\t', '\r', '\n', '/'])
                        .or(Some(open_end))
                    else {
                        continue;
                    };
                    let mut decls = String::new();
                    for &(pfx, uri) in &local_ns {
                        let key = format!("xmlns:{pfx}=");
                        if !open_tag.contains(&key) {
                            decls.push(' ');
                            decls.push_str(&key);
                            decls.push('"');
                            decls.push_str(&escape(uri));
                            decls.push('"');
                        }
                    }
                    if !decls.is_empty() {
                        self.charge(decls.len())?;
                        let at = ch.range().start + name_end;
                        edits.push((at..at, decls));
                    }
                }
            }
        }
        edits.push((node.range().start..first.range().start, String::new()));
        edits.push((last.range().end..node.range().end, String::new()));
        Ok(())
    }

    /// Omit tracked-deleted table rows (`<w:tr><w:trPr><w:del .../></w:trPr>`,
    /// ECMA-376 §17.13.5.6) so deleted rows do not emit blank `|  |` rows, and
    /// promote any `<w:vMerge/>` continuation on the following kept row whose
    /// vertical span began on a deleted row. Returns `Ok(true)` when the entire
    /// `<w:tbl>` was deleted.
    fn strip_deleted_rows(&mut self, tbl: Node<'_, '_>, edits: &mut Edits) -> Result<bool> {
        let mut rows = Vec::new();
        collect_table_rows(tbl, &mut rows);
        if rows.is_empty() {
            return Ok(false);
        }
        let mut deleted = Vec::new();
        let mut kept = 0usize;
        let mut broken_vmerge = std::collections::HashSet::new();
        for &tr in &rows {
            let start_col = row_grid_before(tr);
            if tr_is_deleted(tr) {
                let mut col = start_col;
                for tc in row_cells(tr) {
                    let span = cell_grid_span(tc);
                    if matches!(cell_vmerge(tc), Some((_, true))) {
                        for c in col..col + span {
                            broken_vmerge.insert(c);
                        }
                    }
                    col += span;
                }
                deleted.push(tr);
            } else {
                kept += 1;
                if !broken_vmerge.is_empty() {
                    let mut col = start_col;
                    for tc in row_cells(tr) {
                        let span = cell_grid_span(tc);
                        if (col..col + span).any(|c| broken_vmerge.contains(&c)) {
                            if let Some((vm, false)) = cell_vmerge(tc) {
                                let pfx = package::prefix(vm);
                                let replacement = format!("<{pfx}vMerge {pfx}val=\"restart\"/>");
                                self.charge(replacement.len().saturating_sub(vm.range().len()))?;
                                edits.push((vm.range(), replacement));
                            }
                            for c in col..col + span {
                                broken_vmerge.remove(&c);
                            }
                        }
                        col += span;
                    }
                }
            }
        }
        if deleted.is_empty() {
            return Ok(false);
        }
        for tr in &deleted {
            for desc in tr.descendants().filter(|n| word(*n)) {
                let kind = match desc.tag_name().name() {
                    "footnoteReference" => 0,
                    "endnoteReference" => 1,
                    "commentReference" => 2,
                    _ => continue,
                };
                if let Some(id) = package::attribute(desc, "id")
                    .and_then(|v| v.trim().parse::<i64>().ok())
                    .map(|id| id.clamp(0, i64::from(u32::MAX)) as u32)
                {
                    self.deleted_notes[kind].insert(id);
                }
            }
        }
        if kept == 0 && !table_has_misplaced_content(tbl) {
            edits.push((tbl.range(), String::new()));
            return Ok(true);
        }
        for tr in deleted {
            edits.push((tr.range(), String::new()));
        }
        Ok(false)
    }

    fn load_custom_xml(&mut self, package: &mut Package<'_>) {
        let mut stores = std::collections::HashMap::new();
        let mut loaded = 0usize;
        let item_parts: Vec<String> = package
            .file_names()
            .flatten()
            .filter(|n| {
                n.starts_with("customXml/")
                    && n.ends_with(".xml")
                    && !n.contains("/_rels/")
                    && !n
                        .rsplit('/')
                        .next()
                        .unwrap_or("")
                        .to_ascii_lowercase()
                        .starts_with("itemprops")
            })
            .map(|n| n.into_owned())
            .collect();
        for item in item_parts {
            let Ok(prop_links) =
                crate::sheet_media::links(&mut package.zip, &item, "customXmlProps")
            else {
                continue;
            };
            let mut item_id = None;
            for prop_part in prop_links.values() {
                let Ok(Some(pxml)) = package::text(package, prop_part) else {
                    continue;
                };
                if let Ok(pdoc) = crate::tree::parse(&pxml)
                    && let Some(id) = package::attribute(pdoc.root_element(), "itemID")
                    && !id.trim().is_empty()
                {
                    item_id = Some(id.trim().to_ascii_uppercase());
                    break;
                }
            }
            let Some(sid) = item_id else {
                continue;
            };
            let Ok(Some(ixml)) = package::text(package, &item) else {
                continue;
            };
            loaded = loaded.saturating_add(ixml.len());
            if loaded > self.limit {
                break;
            }
            stores.entry(sid).or_insert(ixml);
        }
        for (sid, part) in [
            (
                "{6C3C8BC8-F283-45AE-878A-BAB7291924A1}",
                "docProps/core.xml",
            ),
            ("{6668398D-A668-4E3E-A5EB-62B293D839F1}", "docProps/app.xml"),
        ] {
            if !stores.contains_key(sid)
                && let Ok(Some(pxml)) = package::text(package, part)
                && loaded.saturating_add(pxml.len()) <= self.limit
            {
                loaded += pxml.len();
                stores.insert(sid.to_owned(), pxml);
            }
        }
        self.custom_xml = Some(stores);
    }

    /// Resolve a Word `<w:sdt>` carrying `<w:sdtPr><w:dataBinding>` against the
    /// bound `customXml/item*.xml` store when the XPath is a simple absolute path
    /// resolving to non-empty text, replacing stale `<w:sdtContent>` surface text
    /// while preserving paragraph/run formatting and `<w:vanish/>` visibility.
    fn resolve_sdt_binding(
        &mut self,
        sdt: Node<'_, '_>,
        xml: &str,
        edits: &mut Edits,
    ) -> Result<bool> {
        let Some(stores) = self.custom_xml.as_ref().filter(|m| !m.is_empty()) else {
            return Ok(false);
        };
        let Some(pr) = sdt.children().find(|n| word(*n) && n.has_tag_name("sdtPr")) else {
            return Ok(false);
        };
        let Some(content) = sdt
            .children()
            .find(|n| word(*n) && n.has_tag_name("sdtContent"))
        else {
            return Ok(false);
        };
        let Some(db) = pr
            .children()
            .find(|n| word(*n) && n.has_tag_name("dataBinding"))
        else {
            return Ok(false);
        };
        // Skip typed controls whose rendered representation is not plain XML text.
        if pr.children().filter(Node::is_element).any(|c| {
            matches!(
                c.tag_name().name(),
                "date"
                    | "picture"
                    | "docPartObj"
                    | "docPartList"
                    | "citation"
                    | "bibliography"
                    | "equation"
                    | "group"
                    | "repeatingSection"
                    | "repeatingSectionItem"
                    | "checkbox"
            )
        }) {
            return Ok(false);
        }
        // Keep structural / nested content intact.
        if content.descendants().skip(1).any(|d| {
            word(d)
                && matches!(
                    d.tag_name().name(),
                    "sdt" | "tbl" | "tr" | "tc" | "drawing" | "pict" | "object"
                )
        }) {
            return Ok(false);
        }
        let Some(store_id) = package::attribute(db, "storeItemID") else {
            return Ok(false);
        };
        let Some(xpath) = package::attribute(db, "xpath") else {
            return Ok(false);
        };
        let Some(store_xml) = stores.get(&store_id.trim().to_ascii_uppercase()) else {
            return Ok(false);
        };
        let prefix_mappings = package::attribute(db, "prefixMappings").unwrap_or_default();
        let Some(raw_val) = resolve_simple_xpath(store_xml, xpath, prefix_mappings) else {
            return Ok(false);
        };
        if raw_val.trim().is_empty() {
            return Ok(false);
        }
        let value = if let Some(dd) = pr
            .children()
            .find(|n| word(*n) && n.has_tag_name("dropDownList"))
        {
            match find_list_display_text(dd, raw_val.trim()) {
                Some(display) => display,
                None => return Ok(false),
            }
        } else if let Some(cb) = pr
            .children()
            .find(|n| word(*n) && n.has_tag_name("comboBox"))
        {
            find_list_display_text(cb, raw_val.trim()).unwrap_or(raw_val)
        } else {
            raw_val
        };
        if value.trim().is_empty() {
            return Ok(false);
        }
        let pfx = package::prefix(content);
        let first_p = content.children().find(|n| word(*n) && n.has_tag_name("p"));
        let rpr_xml = content
            .descendants()
            .find(|n| word(*n) && n.has_tag_name("r"))
            .and_then(|r| r.children().find(|c| word(*c) && c.has_tag_name("rPr")))
            .or_else(|| pr.children().find(|c| word(*c) && c.has_tag_name("rPr")))
            .map(|rpr| &xml[rpr.range()])
            .unwrap_or_default();
        let normalized = value.replace("\r\n", "\n").replace('\r', "\n");
        let mut runs_xml = String::new();
        runs_xml.push('<');
        runs_xml.push_str(&pfx);
        runs_xml.push_str("r>");
        runs_xml.push_str(rpr_xml);
        for (i, line) in normalized.split('\n').enumerate() {
            if i > 0 {
                runs_xml.push('<');
                runs_xml.push_str(&pfx);
                runs_xml.push_str("br/>");
            }
            runs_xml.push('<');
            runs_xml.push_str(&pfx);
            runs_xml.push_str("t xml:space=\"preserve\">");
            runs_xml.push_str(&escape(line));
            runs_xml.push_str("</");
            runs_xml.push_str(&pfx);
            runs_xml.push_str("t>");
        }
        runs_xml.push_str("</");
        runs_xml.push_str(&pfx);
        runs_xml.push_str("r>");

        let block_level = first_p.is_some()
            || sdt.parent_element().is_some_and(|p| {
                word(p)
                    && matches!(
                        p.tag_name().name(),
                        "body"
                            | "tc"
                            | "txbxContent"
                            | "hdr"
                            | "ftr"
                            | "footnote"
                            | "endnote"
                            | "comment"
                    )
            });
        let replacement = if block_level {
            let ppr_xml = first_p
                .and_then(|p_node| {
                    p_node
                        .children()
                        .find(|c| word(*c) && c.has_tag_name("pPr"))
                })
                .map(|ppr| &xml[ppr.range()])
                .unwrap_or_default();
            format!("<{pfx}sdtContent><{pfx}p>{ppr_xml}{runs_xml}</{pfx}p></{pfx}sdtContent>")
        } else {
            format!("<{pfx}sdtContent>{runs_xml}</{pfx}sdtContent>")
        };
        self.charge(replacement.len().saturating_sub(content.range().len()))?;
        edits.push((content.range(), replacement));
        Ok(true)
    }
}

fn find_list_display_text(list_pr: Node<'_, '_>, target_val: &str) -> Option<String> {
    for item in list_pr
        .children()
        .filter(|n| word(*n) && n.has_tag_name("listItem"))
    {
        if package::attribute(item, "value") == Some(target_val) {
            if let Some(disp) = package::attribute(item, "displayText").filter(|s| !s.is_empty()) {
                return Some(disp.to_owned());
            }
            return Some(target_val.to_owned());
        }
    }
    None
}

fn parse_prefix_mappings(mappings: &str) -> std::collections::HashMap<String, String> {
    let mut out = std::collections::HashMap::new();
    let mut rest = mappings;
    while let Some(pos) = rest.find("xmlns:") {
        rest = &rest[pos + 6..];
        let Some(eq) = rest.find('=') else {
            break;
        };
        let pfx = rest[..eq].trim();
        rest = rest[eq + 1..].trim_start();
        let Some(quote) = rest.chars().next().filter(|&c| c == '\'' || c == '"') else {
            continue;
        };
        rest = &rest[1..];
        let Some(end) = rest.find(quote) else {
            break;
        };
        if !pfx.is_empty() {
            out.insert(pfx.to_owned(), rest[..end].to_owned());
        }
        rest = &rest[end + 1..];
    }
    out
}

/// Evaluate a simple absolute OOXML data-binding XPath (`/a/b[1]/c` or `/a/b/@attr`)
/// against a Custom XML part. Returns `None` for non-path expressions, unknown prefixes,
/// or unmatched nodes so callers safely preserve existing surface text.
fn resolve_simple_xpath(xml: &str, xpath: &str, prefix_mappings: &str) -> Option<String> {
    let path = xpath.trim();
    let rest = path.strip_prefix('/')?;
    if rest.is_empty() || rest.starts_with('/') {
        return None;
    }
    let ns = parse_prefix_mappings(prefix_mappings);
    let doc = crate::tree::parse(xml).ok()?;
    let steps: Vec<&str> = rest.split('/').collect();
    if steps.iter().any(|s| s.is_empty()) {
        return None;
    }
    let mut cur = doc.root_element();
    for (si, &step) in steps.iter().enumerate() {
        if let Some(attr_spec) = step.strip_prefix('@') {
            if si + 1 != steps.len() || si == 0 {
                return None;
            }
            let (apfx, alocal) = match attr_spec.split_once(':') {
                Some((p, l)) => (Some(p), l),
                None => (None, attr_spec),
            };
            let want_ns = match apfx {
                Some(p) => Some(ns.get(p)?.as_str()),
                None => None,
            };
            let val = cur
                .attributes()
                .find(|a| a.name() == alocal && want_ns.is_none_or(|u| a.namespace() == Some(u)))?;
            return Some(val.value().to_owned());
        }
        let (name_part, idx) = if let Some((base, pred)) = step.split_once('[') {
            let num = pred.strip_suffix(']')?;
            let n: usize = num.parse().ok()?;
            if n == 0 {
                return None;
            }
            (base, n)
        } else {
            (step, 1)
        };
        let (pfx, local) = match name_part.split_once(':') {
            Some((p, l)) => (Some(p), l),
            None => (None, name_part),
        };
        if local.is_empty()
            || !local
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'))
        {
            return None;
        }
        let want_ns = match pfx {
            Some(p) => Some(ns.get(p)?.as_str()),
            None => None,
        };
        let matches_el = |el: Node<'_, '_>| {
            el.is_element()
                && el.tag_name().name() == local
                && want_ns.is_none_or(|u| el.tag_name().namespace() == Some(u))
        };
        if si == 0 {
            if idx != 1 || !matches_el(cur) {
                return None;
            }
        } else {
            cur = cur.children().filter(|&c| matches_el(c)).nth(idx - 1)?;
        }
    }
    let mut out = String::new();
    for d in cur.descendants().filter(Node::is_text) {
        if let Some(t) = d.text() {
            out.push_str(t);
        }
    }
    Some(out)
}

fn has_deleted_row(xml: &str) -> bool {
    let bytes = xml.as_bytes();
    if memmem::find(bytes, b"trPr").is_none() {
        return false;
    }
    for at in memmem::find_iter(bytes, b"trPr") {
        if at == 0 || !matches!(bytes[at - 1], b'<' | b':') {
            continue;
        }
        let rest = &bytes[at + 4..];
        let Some(gt) = memchr::memchr(b'>', rest) else {
            return false;
        };
        if gt > 0 && rest[gt - 1] == b'/' {
            continue;
        }
        let inner = &rest[gt + 1..];
        let Some(close) = memmem::find(inner, b"trPr") else {
            return false;
        };
        if memmem::find(&inner[..close], b"del").is_some() {
            return true;
        }
    }
    false
}

fn collect_table_rows<'a, 'input>(parent: Node<'a, 'input>, out: &mut Vec<Node<'a, 'input>>) {
    for child in parent.children().filter(|n| word(*n)) {
        match child.tag_name().name() {
            "tr" => out.push(child),
            "sdt" | "sdtContent" | "customXml" | "ins" | "moveTo" => {
                collect_table_rows(child, out);
            }
            _ => {}
        }
    }
}

fn tr_is_deleted(tr: Node<'_, '_>) -> bool {
    tr.children()
        .find(|n| word(*n) && n.has_tag_name("trPr"))
        .is_some_and(|pr| pr.children().any(|c| word(c) && c.has_tag_name("del")))
}

fn row_grid_before(tr: Node<'_, '_>) -> usize {
    tr.children()
        .find(|n| word(*n) && n.has_tag_name("trPr"))
        .and_then(|pr| {
            pr.children()
                .find(|c| word(*c) && c.has_tag_name("gridBefore"))
        })
        .and_then(|gb| package::attribute(gb, "val"))
        .and_then(|v| v.parse::<usize>().ok())
        .map_or(0, |n| n.min(63))
}

fn row_cells<'a, 'input>(tr: Node<'a, 'input>) -> Vec<Node<'a, 'input>> {
    let mut out = Vec::new();
    fn walk<'a, 'input>(node: Node<'a, 'input>, out: &mut Vec<Node<'a, 'input>>) {
        for ch in node.children().filter(|n| word(*n)) {
            match ch.tag_name().name() {
                "tc" => out.push(ch),
                "sdt" | "sdtContent" | "customXml" | "ins" | "moveTo" => walk(ch, out),
                _ => {}
            }
        }
    }
    walk(tr, &mut out);
    out
}

fn cell_grid_span(tc: Node<'_, '_>) -> usize {
    tc.children()
        .find(|n| word(*n) && n.has_tag_name("tcPr"))
        .and_then(|pr| {
            pr.children()
                .find(|c| word(*c) && c.has_tag_name("gridSpan"))
        })
        .and_then(|gs| package::attribute(gs, "val"))
        .and_then(|v| v.parse::<usize>().ok())
        .map_or(1, |n| n.clamp(1, 63))
}

fn cell_vmerge<'a, 'input>(tc: Node<'a, 'input>) -> Option<(Node<'a, 'input>, bool)> {
    let vm = tc
        .children()
        .find(|n| word(*n) && n.has_tag_name("tcPr"))?
        .children()
        .find(|c| word(*c) && c.has_tag_name("vMerge"))?;
    let restart = package::attribute(vm, "val") == Some("restart");
    Some((vm, restart))
}

fn table_has_misplaced_content(tbl: Node<'_, '_>) -> bool {
    tbl.children().filter(|n| word(*n)).any(|ch| {
        !matches!(
            ch.tag_name().name(),
            "tblPr"
                | "tblGrid"
                | "tr"
                | "sdt"
                | "customXml"
                | "ins"
                | "del"
                | "moveTo"
                | "moveFrom"
                | "bookmarkStart"
                | "bookmarkEnd"
                | "commentRangeStart"
                | "commentRangeEnd"
        )
    })
}

#[cfg(test)]
mod tests {
    use super::Named;

    #[test]
    fn each_name_that_asks_for_a_tree_is_found_wherever_it_stands() {
        let all = Named::ALL;
        for more in ["", &"words ".repeat(Named::LONG / 6)] {
            for (name, next) in all.iter().zip(all.iter().cycle().skip(1)) {
                let found = Named::read(&format!("<w:p><w:fld{name}/>{more}<w:{next}></w:p>"));
                for one in all {
                    assert_eq!(found.has(one), one == *name || one == *next, "{one}");
                }
            }
            let none = Named::read(&format!("<w:p><w:r><w:t>{more}</w:t></w:r></w:p>"));
            assert!(!all.iter().any(|name| none.has(name)));
        }
    }
}
