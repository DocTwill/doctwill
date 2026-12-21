//! Text containers the Office reader does not enter at their original
//! position. Do this before list numbering and the regular run/table passes.
use super::{
    numbering,
    package::{self, Edits, Package},
    xml::Tags,
};
use doctwill_core::{Error, Result};
use memchr::memmem;
use office_oxide::docx::{RunProperties, StyleSheet};
use quick_xml::{escape::escape, events::Event};
use roxmltree::Node;

const WORD: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const STRICT: &str = "http://purl.oclc.org/ooxml/wordprocessingml/main";
const MC: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";
// The shared drawing reader understands wps:wsp, including its text box.
const SHAPE: &str = "http://schemas.microsoft.com/office/word/2010/wordprocessingShape";

fn word(node: Node<'_, '_>) -> bool {
    matches!(node.tag_name().namespace(), Some(WORD | STRICT))
}

pub(super) struct Content {
    pub left: u64,
    limit: usize,
    styles: Option<StyleSheet>,
}

impl Content {
    pub fn new(left: u64, limit: usize) -> Self {
        Self {
            left,
            limit,
            styles: None,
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
        let ruby = memmem::find(xml.as_bytes(), b"ruby").is_some();
        let math = memmem::find(xml.as_bytes(), b"oMath").is_some();
        let ptab = memmem::find(xml.as_bytes(), b"ptab").is_some();
        if !ruby && !math && !ptab && !misplaced && !textual_branch(xml) && !loose_break(xml) {
            return Ok(None);
        }
        if (ruby || math) && self.styles.is_none() {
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
                    alternative(node, &mut edits);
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
                    let replacement = math_xml(&prefix, &formatted, in_para);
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
                "tbl" if word(node) => self.table(node, xml, &mut edits)?,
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
}

fn math_xml(prefix: &str, text: &str, in_para: bool) -> String {
    if text.is_empty() {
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

/// Drawing choices are common. A text branch must begin with a text
/// container. Check just the first child before asking for a tree.
fn textual_branch(xml: &str) -> bool {
    if memmem::find(xml.as_bytes(), b"AlternateContent").is_none() {
        return false;
    }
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

/// ECMA-376 Part 3: read the first Choice whose required namespaces we
/// understand, otherwise the Fallback, never both. Leave graphics and
/// their VML substitutes to the drawing reader.
fn alternative(node: Node<'_, '_>, edits: &mut Edits) {
    let branches = || node.children().filter(Node::is_element);
    let supported = |branch: &Node<'_, '_>| {
        branch.has_tag_name((MC, "Choice"))
            && branch.attribute("Requires").is_some_and(|names| {
                !names.trim().is_empty()
                    && names.split_whitespace().all(|name| {
                        matches!(
                            branch.lookup_namespace_uri(Some(name)),
                            Some(WORD | STRICT | SHAPE)
                        )
                    })
            })
    };
    let Some(selected) = branches()
        .find(supported)
        .or_else(|| branches().find(|b| b.has_tag_name((MC, "Fallback"))))
    else {
        return;
    };
    let mut children = selected.children().filter(Node::is_element);
    let Some(first) = children.next() else { return };
    let last = children.next_back().unwrap_or(first);
    if !selected.children().filter(Node::is_element).all(|child| {
        word(child)
            && matches!(
                child.tag_name().name(),
                "p" | "tbl" | "tr" | "tc" | "r" | "t" | "sdt" | "customXml" | "hyperlink"
            )
    }) {
        return;
    }
    edits.push((node.range().start..first.range().start, String::new()));
    edits.push((last.range().end..node.range().end, String::new()));
}
