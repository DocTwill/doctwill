//! Adapt the names the shared Office reader compares as strings. A prefix is
//! local to its declaration, even when another part uses the same spelling.
//! Resolve each QName in its own scope. Keep the author's bindings too, e.g.
//! for the list of prefixes in a compatibility Choice.
use super::{
    decks::{self, Read, Run},
    joined::{Joined, View},
    package::{self, Package},
};
use crate::tree::Node;
use bytes::Bytes;
use doctwill_core::{Error, Result, invalid};
use office_oxide::{Document, DocumentFormat as Office, core::xml::ns, options::ParseOptions};
use quick_xml::{
    NsReader,
    events::Event,
    name::{Namespace, QName, ResolveResult},
};
use regex::Regex;
use std::{
    collections::{HashMap, HashSet},
    convert::Infallible,
    sync::LazyLock,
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
/// have a visible effect only in the static text that reaches the reader,
/// and pictures as bullets only where the body text of a slide says nothing.
pub(super) fn open(
    mut bytes: Joined<Bytes>,
    runs: Vec<Run>,
    kind: Office,
    settings: &ParseOptions,
    name: &str,
    old: impl FnOnce(Bytes) -> crate::ppt_pictures::Bare,
    fixed_text: &mut Fixed,
) -> Result<Read> {
    // A file of the older formats goes to the shared reader as `old` hands it over.
    if !matches!(kind, Office::Docx | Office::Pptx) {
        return Document::from_reader_with(old(bytes.file), kind, settings)
            .map(Read::from)
            .map_err(|error| refused(error, name));
    }
    // The shared reader needs a static cursor and the original package can
    // also supply media slices. A Bytes clone keeps that allocation shared.
    let read = |bytes: Joined<Bytes>, runs: &[Run]| {
        Read::new(bytes, runs, kind, settings).map_err(invalid)
    };
    let mut document = read(bytes.clone(), &runs);
    drop(runs);
    if matches!(&document, Err(Error::Invalid(msg)) if msg.contains("not a char boundary"))
        && let Ok(Some(patched)) = mended(bytes.view(), |_| true, plain_colours)
    {
        bytes = patched.into();
        document = read(bytes.clone(), &[]);
    }
    if kind == Office::Docx
        && matches!(&document, Err(Error::Invalid(msg)) if msg.contains("integer parse error"))
        && let Ok(Some(patched)) = mended(bytes.view(), measured, normalize_wml_measurements)
    {
        bytes = patched.into();
        document = read(bytes.clone(), &[]);
    }
    let mut dots = false;
    let (order, styles, fixed) = if let Ok(doc) = &document {
        if kind == Office::Pptx {
            dots = doc.decks().any(super::bullets::undeclared);
            let mut listed = doc.decks().flat_map(|deck| &deck.presentation.slides);
            (
                listed.any(|slide| slide.rel_id.is_empty()),
                false,
                doc.decks().any(|deck| {
                    let mut layouts = deck.layouts.iter().map(|layout| &layout.shapes);
                    let mut masters = deck.masters.iter().map(|master| &master.shapes);
                    layouts.any(|shapes| static_text(shapes))
                        || masters.any(|shapes| static_text(shapes))
                }),
            )
        } else if let Some(word) = doc.one().as_docx() {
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
    // Only their fixed text calls for a look at what layouts and masters hide.
    let hides = order || fixed;
    if !hides && !styles && !dots {
        return document;
    }
    let mut package = Package::new(ZipArchive::new(bytes.view()).map_err(invalid)?);
    // A picture bullet matters only on the layouts and masters that the slides have, not on all of them.
    let deck = document.as_ref().ok().filter(|_| kind == Office::Pptx);
    let used = deck.filter(|_| dots && !hides).and_then(used);
    let used = used.filter(|used| used.iter().all(|n| package.index_for_name(n).is_some()));
    let names: Vec<_> = package
        .file_names()
        .flatten()
        .filter(|n| {
            (order && n == "ppt/presentation.xml")
                || (styles && n == "word/styles.xml")
                || ((hides || dots)
                    && (n.starts_with("ppt/slideLayouts/") || n.starts_with("ppt/slideMasters/"))
                    && n.ends_with(".xml")
                    && used.as_ref().is_none_or(|used| used.contains(&n[..])))
        })
        .map(|n| n.into_owned())
        .collect();
    let unshown = deck.filter(|_| hides).map(unshown).unwrap_or_default();
    let size = if hides {
        super::scene::size(&mut package)
    } else {
        None
    };
    // What takes the place of a part, and whether something of it is lost.
    let look = |package: &mut Package<'_>, at: usize| {
        let name = &names[at];
        if unshown.contains(name) {
            return Ok::<_, Infallible>((Some(super::slides::EMPTY.to_owned()), false));
        }
        let drawn = hides && name.starts_with("ppt/slide");
        package.broken = false;
        let xml = match package::text(package, name) {
            Ok(xml) => xml,
            Err(error) => {
                package.broken = !crate::tree::exceeded(&error);
                None
            }
        };
        let normal = xml.as_deref().and_then(canonical);
        let xml = normal.as_deref().or(xml.as_deref());
        let mut lost = package.broken;
        let visible = drawn.then(|| super::slides::visible(package, name, xml, size, &mut lost));
        let shown = visible.flatten();
        let dotted = (shown.as_deref().or(xml).filter(|_| dots)).and_then(super::bullets::dots);
        let changed = dotted.or(shown);
        let signs =
            (changed.as_deref().or(xml).filter(|_| drawn)).and_then(super::slides::draw_signs);
        Ok((signs.or(changed).or(normal), lost && drawn))
    };
    /// For as many bytes of layouts one more thread pays.
    const EACH: u64 = 128 << 10;
    let size = |name: &String| {
        let part = package.by_index_data(package.index_for_name(name)?);
        Some(part.ok()?.size())
    };
    let sizes = names.iter().filter_map(size).fold(0, u64::saturating_add);
    let threads = usize::try_from(sizes / EACH).unwrap_or(usize::MAX);
    let hand = || Package::new(package.zip.clone());
    let Ok(seen) = crate::threads::each(names.len(), threads, hand, look);
    let mut parts = HashMap::new();
    for (name, (changed, lost)) in names.into_iter().zip(seen) {
        if lost {
            fixed_text.lost.push(name.clone());
        }
        parts.extend(changed.map(|changed| (name, changed)));
    }
    if parts.is_empty() {
        return document;
    }
    // The same text can stand on many layouts, and shows once.
    let texts = |document: &Result<Read>| document.as_ref().map_or(0, Read::fixed);
    let before = texts(&document);
    drop(document);
    let mut copy = match super::held::places(&mut package, &parts) {
        Some(places) => {
            drop(package);
            places.put(bytes, &parts)
        }
        None => {
            let copy = package::replace(&mut package, &parts)?;
            drop(package);
            drop(bytes);
            copy.into()
        }
    };
    drop(parts);
    let runs = match kind {
        Office::Pptx => decks::runs(&mut copy),
        _ => Vec::new(),
    };
    let document = read(copy, &runs);
    fixed_text.hidden = before.saturating_sub(texts(&document));
    document
}

/// A copy of the package with the markup that `mend` gives for a part, for each part whose name counts.
/// Nothing if no part changes.
#[cold]
fn mended(
    bytes: View<'_>,
    name: impl Fn(&str) -> bool,
    mend: impl Fn(&str) -> Option<String>,
) -> Result<Option<Vec<u8>>> {
    let mut package = Package::new(ZipArchive::new(bytes).map_err(invalid)?);
    let names: Vec<String> = package
        .file_names()
        .flatten()
        .filter(|n| n.ends_with(".xml") && name(n))
        .map(|n| n.into_owned())
        .collect();
    let mut parts = HashMap::new();
    for name in names {
        let Ok(bytes) = crate::tree::bytes(&mut package.zip, &name) else {
            continue;
        };
        // Bytes that are no UTF-8 count as the signs that the shared reader takes them for.
        let bytes = office_oxide::core::xml::ensure_utf8(&bytes).unwrap_or(bytes);
        let Ok(xml) = String::from_utf8(bytes) else {
            continue;
        };
        if let Some(fixed) = mend(&xml) {
            parts.insert(name, fixed);
        }
    }
    if parts.is_empty() {
        return Ok(None);
    }
    package::replace(&mut package, &parts).map(Some)
}

/// The shared reader cuts a colour into three pieces of two bytes. Six bytes that are no plain
/// letters end it in the middle of a sign, and with it the whole file. No such text is a colour, so
/// the colour counts as not stated.
fn plain_colours(xml: &str) -> Option<String> {
    static TAG: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"<(?:[\w.-]+:)?(?:srgbClr|sysClr|color)\s[^<>]*").expect("a tag of a colour")
    });
    static VALUE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#""[^"]*"|'[^']*'"#).expect("a value"));
    let mut edits = package::Edits::new();
    for tag in TAG.find_iter(xml) {
        for value in VALUE.find_iter(tag.as_str()) {
            let text = &value.as_str()[1..value.len() - 1];
            // A reference can stand for any sign.
            if !text.is_ascii() || text.contains('&') {
                let start = tag.start() + value.start() + 1;
                edits.push((start..start + text.len(), "auto".to_owned()));
            }
        }
    }
    (!edits.is_empty()).then(|| package::splice(xml, edits))
}

/// The parts of a DOCX file whose measurements matter, see [`normalize_wml_measurements`].
fn measured(name: &str) -> bool {
    const OTHERS: [&str; 5] = [
        "word/media/",
        "word/embeddings/",
        "word/theme/",
        "word/charts/",
        "word/diagrams/",
    ];
    name.starts_with("word/") && !OTHERS.iter().any(|folder| name.starts_with(folder))
}

fn wml_measurement_unsigned(elem: &str, attr: &str) -> Option<bool> {
    match (elem, attr) {
        ("spacing", "before" | "after" | "line" | "beforeLines" | "afterLines")
        | (
            "ind",
            "firstLine" | "hanging" | "leftChars" | "rightChars" | "firstLineChars"
            | "hangingChars",
        )
        | ("sz" | "szCs" | "trHeight" | "defaultTabStop" | "kern" | "w", "val")
        | ("tblW" | "tcW" | "gridCol", "w")
        | ("pgSz", "w" | "h")
        | ("pgMar", "left" | "right" | "header" | "footer" | "gutter")
        | (
            "top" | "bottom" | "left" | "right" | "insideH" | "insideV" | "between",
            "sz" | "space",
        )
        | ("cols", "space" | "num")
        | ("docGrid", "linePitch" | "charSpace") => Some(true),
        ("spacing" | "position", "val")
        | ("ind", "left" | "right" | "start" | "end")
        | ("tblInd", "w")
        | ("pgMar", "top" | "bottom")
        | ("tab", "pos") => Some(false),
        _ => None,
    }
}

/// Cold-path recovery when `office_oxide::docx` rejects decimal, whitespace-padded,
/// or scientific-notation measurement attributes (e.g. `w:before=" 240.5 "`,
/// `w:after="1e3"`, `w:left="-120.5"`). Rounds them to canonical integers in place
/// without altering any text or visibility elements.
fn normalize_wml_measurements(xml: &str) -> Option<String> {
    let doc = crate::tree::parse(xml).ok()?;
    let mut edits = package::Edits::new();
    for node in doc.descendants().filter(Node::is_element) {
        if !matches!(node.tag_name().namespace(), Some(ns::WML | ns::STRICT_WML)) {
            continue;
        }
        let elem = node.tag_name().name();
        for attr in node.attributes() {
            let Some(unsigned) = wml_measurement_unsigned(elem, attr.name()) else {
                continue;
            };
            let raw = attr.value();
            if (unsigned && raw.parse::<u32>().is_ok()) || (!unsigned && raw.parse::<i32>().is_ok())
            {
                continue;
            }
            let trimmed = raw
                .trim()
                .trim_end_matches(|c: char| c.is_ascii_alphabetic() || c == '%');
            let parsed = if let Ok(f) = trimmed.parse::<f64>()
                && f.is_finite()
            {
                f.round().clamp(i32::MIN as f64, i32::MAX as f64) as i64
            } else if trimmed.contains(',')
                && let Ok(f) = trimmed.replace(',', ".").parse::<f64>()
                && f.is_finite()
            {
                f.round().clamp(i32::MIN as f64, i32::MAX as f64) as i64
            } else if let Some(hex) = raw
                .trim()
                .strip_prefix("0x")
                .or_else(|| raw.trim().strip_prefix("0X"))
                && let Ok(v) = i64::from_str_radix(hex, 16)
            {
                v.clamp(i64::from(i32::MIN), i64::from(i32::MAX))
            } else {
                0
            };
            let rounded = if unsigned && parsed < 0 { 0 } else { parsed };
            edits.push((attr.range_value(), rounded.to_string()));
        }
    }
    (!edits.is_empty()).then(|| package::splice(xml, edits))
}

/// What is missing from the fixed text of the layouts and masters.
#[derive(Default)]
pub(super) struct Fixed {
    /// How many texts the deck hides.
    pub hidden: usize,
    /// Parts that cannot be read, or not far enough to tell what they hide.
    pub lost: Vec<String>,
}

/// The layouts of all slides and the masters of those. Nothing if the shared reader has missed one.
fn used(document: &Read) -> Option<HashSet<&str>> {
    let whole = document.slides().all(|slide| slide.layout_index.is_some())
        && document
            .decks()
            .flat_map(|deck| &deck.layouts)
            .all(|layout| layout.master_index.is_some());
    let names = document.decks().flat_map(|deck| {
        let layouts = deck.layouts.iter().map(|layout| &layout.part_name);
        layouts.chain(deck.masters.iter().map(|master| &master.part_name))
    });
    whole.then(|| names.map(|name| name.trim_start_matches('/')).collect())
}

/// The layouts and masters that only hidden slides use.
fn unshown(document: &Read) -> HashSet<String> {
    let used = |hidden: bool| {
        let mut names = HashSet::new();
        for deck in document.decks() {
            let slides = deck.slides.iter().filter(|slide| slide.hidden == hidden);
            let layouts: HashSet<usize> = slides.filter_map(|slide| slide.layout_index).collect();
            let layouts = layouts.iter().filter_map(|&i| deck.layouts.get(i));
            for layout in layouts {
                names.insert(&layout.part_name);
                let master = layout.master_index.and_then(|i| deck.masters.get(i));
                names.extend(master.map(|master| &master.part_name));
            }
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
