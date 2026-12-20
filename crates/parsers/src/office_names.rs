//! Adapt the names the shared Office reader compares as strings. A prefix is
//! local to its declaration, even when another part uses the same spelling.
//! Resolve each QName in its own scope. Keep the author's bindings too, e.g.
//! for the list of prefixes in a compatibility Choice.
use super::package::{self, Package};
use doctwill_core::{Error, Result, invalid};
use office_oxide::{Document, DocumentFormat as Office, core::xml::ns, options::ParseOptions};
use quick_xml::{
    NsReader,
    events::Event,
    name::{Namespace, QName, ResolveResult},
};
use roxmltree::Node;
use std::{
    collections::{HashMap, HashSet},
    io::Cursor,
};
use zip::ZipArchive;

const OFFICE: &str = "urn:schemas-microsoft-com:office:office";
const SHORT: [&str; 3] = ["w", "r", "o"];
const URIS: [&str; 3] = [ns::WML, ns::R, OFFICE];

fn vocabulary(uri: &str) -> Option<usize> {
    match uri {
        ns::WML | ns::STRICT_WML => Some(0),
        ns::R | ns::STRICT_R => Some(1),
        OFFICE => Some(2),
        _ => None,
    }
}

/// Drawings, sheet lists and slide order may carry both an ordinary id
/// and a relationship id. A lone unqualified one occurs in older exports.
pub(crate) fn relationship<'a>(node: Node<'a, '_>, key: &str) -> Option<&'a str> {
    node.attribute((ns::R, key))
        .or_else(|| node.attribute((ns::STRICT_R, key)))
        .or_else(|| {
            // Minimal producers sometimes give a symbolic, relative
            // namespace. Accept a lone id only where there is no real URI.
            let mut found = node.attributes().filter(|a| a.name() == key);
            let one = found.next()?;
            (found.next().is_none() && one.namespace().is_none_or(|s| !s.contains(':')))
                .then(|| one.value())
        })
}

/// Worksheet metadata is returned through the typed binding. The key
/// is internal and stable even when the part binds a different prefix.
pub(crate) fn link_id(uri: ResolveResult<'_>) -> bool {
    match uri {
        ResolveResult::Bound(Namespace(uri)) => {
            matches!(uri, ns::R | ns::STRICT_R) || !uri.contains(':')
        }
        ResolveResult::Unknown(_) | ResolveResult::Unbound => true,
    }
}

/// Ordinary parts use the shared reader's spellings. Check just the declarations
/// before paying for a second XML pass. A false alarm here costs one pass only.
fn needs_pass(xml: &str) -> bool {
    static DECL: std::sync::LazyLock<memchr::memmem::Finder<'static>> =
        std::sync::LazyLock::new(|| memchr::memmem::Finder::new("xmlns:"));
    let mut names = DECL.find_iter(xml.as_bytes()).peekable();
    while let Some(at) = names.next() {
        // Even on a long run of false matches, inspect each byte at most once.
        let end = names.peek().copied().unwrap_or(xml.len());
        let Some((name, tail)) = xml[at + 6..end].split_once('=') else {
            continue;
        };
        let prefix = name.trim_end();
        let tail = tail.trim_start();
        let Some(quote @ ('\'' | '"')) = tail.chars().next() else {
            continue;
        };
        let Some((uri, _)) = tail[1..].split_once(quote) else {
            continue;
        };
        if let Some(i) = vocabulary(uri) {
            if prefix != SHORT[i] {
                return true;
            }
        } else if SHORT.contains(&prefix) || uri.contains('&') {
            return true;
        }
    }
    memchr::memmem::find(xml.as_bytes(), b"purl.oclc.org/ooxml/drawingml/").is_some()
}

/// Copy unchanged spans directly, so even a long table with an attribute
/// in each cell needs just the original part and its one replacement.
struct Copy<'a> {
    xml: &'a str,
    out: String,
    from: usize,
    need: [bool; 3],
    bound: [bool; 3],
}

impl Copy<'_> {
    fn replace(&mut self, original: &str, new: &str) {
        // The slice reader borrows the spelling from the input. Do not
        // assume this for a decoded or otherwise owned value.
        let Some(at) = (original.as_ptr() as usize).checked_sub(self.xml.as_ptr() as usize) else {
            return;
        };
        let Some(before) = self.xml.get(self.from..at) else {
            return;
        };
        if self.xml.get(at..at.saturating_add(original.len())) != Some(original) {
            return;
        }
        self.out += before;
        self.out += new;
        self.from = at + original.len();
    }

    fn name(&mut self, name: QName<'_>, resolved: ResolveResult<'_>) {
        let Some(prefix) = name.prefix() else { return };
        let ResolveResult::Bound(Namespace(uri)) = resolved else {
            // Keep undeclared names for the reader's permissive path.
            return;
        };
        let old = prefix.as_ref();
        if let Some(i) = vocabulary(uri) {
            if old != SHORT[i] {
                self.need[i] = true;
                self.replace(old, SHORT[i]);
            }
        } else if SHORT.contains(&old) && uri.contains(':') {
            self.replace(old, &format!("_dt_{old}"));
        }
    }
}

/// The strict and transitional drawing payloads have the same structure.
/// Only the dispatch value of graphicData is a schema URI.
fn graphic(uri: &str) -> Option<&'static str> {
    match uri {
        ns::STRICT_CHART => Some(ns::CHART),
        ns::STRICT_DIAGRAM => Some(ns::DIAGRAM),
        "http://purl.oclc.org/ooxml/drawingml/table" => {
            Some("http://schemas.openxmlformats.org/drawingml/2006/table")
        }
        _ => None,
    }
}

fn rewrite(xml: &str) -> Result<Option<String>> {
    let mut copy = Copy {
        xml,
        out: String::new(),
        from: 0,
        need: [false; 3],
        bound: [false; 3],
    };
    let mut reader = NsReader::from_str(xml);
    let mut root = None;
    let mut word_root = false;
    loop {
        let at = reader.buffer_position() as usize;
        let event = reader.read_event().map_err(invalid)?;
        let scope = reader.resolver();
        let tag = match event {
            Event::Start(tag) | Event::Empty(tag) => tag,
            Event::End(tag) => {
                copy.name(tag.name(), scope.resolve_element(tag.name()).0);
                continue;
            }
            Event::Eof => break,
            _ => continue,
        };
        copy.name(tag.name(), scope.resolve_element(tag.name()).0);
        let first = root.is_none();
        if first {
            word_root = matches!(
                scope.resolve_element(tag.name()).0,
                ResolveResult::Bound(Namespace(ns::WML | ns::STRICT_WML))
            );
            let Some(end) = (at + 1 + tag.name().0.len()).checked_sub(copy.from) else {
                return Ok(None);
            };
            root = Some(copy.out.len() + end);
        }
        for attr in tag.attributes().with_checks(false) {
            let attr = attr.map_err(invalid)?;
            if let Some(prefix) = attr.key.0.strip_prefix("xmlns:") {
                if let Some(i) = SHORT.iter().position(|&p| p == prefix) {
                    if vocabulary(&attr.value) == Some(i) || !attr.value.contains(':') {
                        copy.bound[i] |= first;
                    } else {
                        copy.replace(prefix, &format!("_dt_{prefix}"));
                    }
                }
            } else if attr.key.0 == "uri" && tag.local_name().as_ref() == "graphicData" {
                if let Some(new) = graphic(&attr.value) {
                    copy.replace(&attr.value, new);
                }
            } else if attr.key.0 != "xmlns" {
                copy.name(attr.key, scope.resolve_attribute(attr.key).0);
            }
        }
    }
    let Some(root) = root.filter(|_| copy.from != 0) else {
        return Ok(None);
    };
    copy.out += &xml[copy.from..];
    let mut added = String::new();
    for (i, prefix) in SHORT.iter().enumerate() {
        // Hoisting Word's namespace onto a foreign wrapper would change
        // the shared reader's decision about the root of the document.
        if copy.need[i] && !copy.bound[i] && (i != 0 || word_root) {
            added += &format!(" xmlns:{prefix}=\"{}\"", URIS[i]);
        }
    }
    if !copy.out.is_char_boundary(root) {
        return Ok(None);
    }
    copy.out.insert_str(root, &added);
    Ok(Some(copy.out))
}

/// Malformed XML stays with the regular reader. A missing prefix declaration
/// alone does not prevent the resolution of the declarations that are there.
pub(super) fn canonical(xml: &str) -> Option<String> {
    if !needs_pass(xml) {
        return None;
    }
    rewrite(xml.trim_start_matches('\u{feff}')).ok().flatten()
}

/// An encrypted DOC, XLS or PPT that cannot be decrypted here is refused as
/// an encrypted PDF is: named, with what to do. Whether a password to open,
/// the method or a password built into the format stands in the way is not
/// known here, so the message names encryption and password both.
fn refused(error: office_oxide::OfficeError, name: &str) -> Error {
    use office_oxide::{OfficeError as E, doc::DocError, ppt::PptError, xls::XlsError};
    match error {
        E::Doc(DocError::Encrypted) | E::Xls(XlsError::Encrypted) | E::Ppt(PptError::Encrypted) => {
            let name = if name.is_empty() { "The file" } else { name };
            Error::Invalid(format!(
                "{name} is encrypted or protected by a password. Save a copy without encryption \
                 and read that"
            ))
        }
        other => invalid(other),
    }
}

/// Most packages do not need a second visit. The shared reader gives an
/// empty relationship when it guessed a slide by file name and no styles
/// when it did not recognise a single style id. Master and layout links
/// have a visible effect only in the static text that reaches the reader.
pub(super) fn open(
    bytes: bytes::Bytes,
    kind: Office,
    settings: &ParseOptions,
    name: &str,
    fixed_text: &mut Fixed,
) -> Result<Document> {
    if !matches!(kind, Office::Docx | Office::Pptx) {
        return Document::from_reader_with(Cursor::new(bytes), kind, settings)
            .map_err(|error| refused(error, name));
    }
    // The shared reader needs a static cursor and the original package can
    // also supply media slices. A Bytes clone keeps that allocation shared.
    let read =
        |bytes| Document::from_reader_with(Cursor::new(bytes), kind, settings).map_err(invalid);
    let document = read(bytes.clone());
    let (order, styles, fixed) = if let Ok(doc) = &document {
        if let Some(deck) = doc.as_pptx() {
            (
                deck.presentation
                    .slides
                    .iter()
                    .any(|slide| slide.rel_id.is_empty()),
                false,
                deck.layouts
                    .iter()
                    .any(|layout| static_text(&layout.shapes))
                    || deck
                        .masters
                        .iter()
                        .any(|master| static_text(&master.shapes)),
            )
        } else if let Some(word) = doc.as_docx() {
            (
                false,
                word.styles.as_ref().is_some_and(|s| s.styles.is_empty()),
                false,
            )
        } else {
            return document;
        }
    } else {
        (kind == Office::Pptx, false, false)
    };
    if !order && !styles && !fixed {
        return document;
    }
    let mut package = Package::new(ZipArchive::new(Cursor::new(bytes.as_ref())).map_err(invalid)?);
    let names: Vec<_> = package
        .file_names()
        .flatten()
        .filter(|n| {
            (order && n == "ppt/presentation.xml")
                || (styles && n == "word/styles.xml")
                || ((order || fixed)
                    && (n.starts_with("ppt/slideLayouts/") || n.starts_with("ppt/slideMasters/"))
                    && n.ends_with(".xml"))
        })
        .map(|n| n.into_owned())
        .collect();
    let deck = document.as_ref().ok().and_then(Document::as_pptx);
    let unshown = deck.map(unshown).unwrap_or_default();
    let mut parts = HashMap::new();
    for name in names {
        if unshown.contains(&name) {
            parts.insert(name, super::slides::EMPTY.to_owned());
            continue;
        }
        let drawn = name.starts_with("ppt/slide");
        package.broken = false;
        let xml = match package::text(&mut package, &name) {
            Ok(xml) => xml,
            Err(error) => {
                package.broken = !crate::tree::exceeded(&error);
                None
            }
        };
        let normal = xml.as_deref().and_then(canonical);
        let xml = normal.as_deref().or(xml.as_deref());
        let mut lost = package.broken;
        let visible = drawn.then(|| super::slides::visible(&mut package, &name, xml, &mut lost));
        if lost && drawn {
            fixed_text.lost.push(name.clone());
        }
        if let Some(changed) = visible.flatten().or(normal) {
            parts.insert(name, changed);
        }
    }
    if parts.is_empty() {
        return document;
    }
    // The same text can stand on many layouts, and shows once.
    let texts = |document: &Result<Document>| {
        let deck = document.as_ref().ok().and_then(Document::as_pptx);
        deck.map_or(0, |deck| deck.master_static_text().len())
    };
    let before = texts(&document);
    drop(document);
    let copy = package::replace(&mut package, &parts)?;
    drop(parts);
    drop(package);
    drop(bytes);
    let document = read(copy.into());
    fixed_text.hidden = before.saturating_sub(texts(&document));
    document
}

/// What is missing from the fixed text of the layouts and masters.
#[derive(Default)]
pub(super) struct Fixed {
    /// How many texts the deck hides.
    pub hidden: usize,
    /// Parts that cannot be read, or not far enough to tell what they hide.
    pub lost: Vec<String>,
}

/// The layouts and masters that only hidden slides use.
fn unshown(deck: &office_oxide::pptx::PptxDocument) -> HashSet<String> {
    let used = |hidden: bool| {
        let slides = deck.slides.iter().filter(|slide| slide.hidden == hidden);
        let layouts: HashSet<usize> = slides.filter_map(|slide| slide.layout_index).collect();
        let layouts = layouts.iter().filter_map(|&i| deck.layouts.get(i));
        let mut names = HashSet::new();
        for layout in layouts {
            names.insert(&layout.part_name);
            let master = layout.master_index.and_then(|i| deck.masters.get(i));
            names.extend(master.map(|master| &master.part_name));
        }
        names
    };
    let shown = used(false);
    let hidden = used(true).into_iter().filter(|name| !shown.contains(name));
    let plain = |name: &String| name.trim_start_matches('/').to_owned();
    hidden.map(plain).collect()
}

fn static_text(shapes: &[office_oxide::pptx::Shape]) -> bool {
    use office_oxide::pptx::Shape;
    shapes.iter().any(|shape| match shape {
        Shape::AutoShape(s) => s.placeholder.is_none() && s.text_body.is_some(),
        Shape::Group(g) => static_text(&g.children),
        _ => false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn declarations_apply_to_their_element_and_end_at_its_close() {
        let text = format!(
            r#"<x:document xmlns:x="{}" xmlns:z="{}">
        <x:p><x:hyperlink z:id="first"/><x:hyperlink z:id="foreign" xmlns:z="urn:other"/>
        <x:hyperlink z:id="last"/><x:t><![CDATA[z:id="value"]]></x:t></x:p></x:document>"#,
            ns::WML,
            ns::R
        );
        let changed = canonical(&text).unwrap();
        let doc = crate::tree::parse(&changed).unwrap();
        let ids: Vec<_> = doc
            .descendants()
            .filter_map(|n| relationship(n, "id"))
            .collect();
        assert_eq!(ids, ["first", "last"]);
        assert!(changed.contains(r#"<![CDATA[z:id="value"]]>"#));
        assert_eq!(canonical(&changed), None);
    }

    #[test]
    fn missing_bindings_and_non_markup_are_left_alone() {
        let text = r#"<w:document><w:body><w:p><w:r><w:t>xmlns:q='not markup'</w:t></w:r></w:p></w:body></w:document>"#;
        assert!(canonical(text).is_none());
        let both = format!(
            r#"<w:r xmlns:q="{}" w:val="1" q:embed="asset"/>"#,
            ns::STRICT_R
        );
        let normal = canonical(&both).unwrap();
        assert!(normal.contains(r#"w:val="1" r:embed="asset""#));
        assert!(canonical(&"xmlns:".repeat(50_000)).is_none());
    }
}
