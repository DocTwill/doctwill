//! ISO 29500-2 part equivalence is ASCII case-insensitive. Libraries
//! disagree on whether a ZIP name is an exact key. Use the same spelling
//! for the visibility pass and the reader of the values. Accept Windows
//! separators inside a package, without resolving a path on disk.
use super::{
    links,
    package::{self, Package},
};
use doctwill_core::{Builder, Error, Format, Result, invalid};
use memchr::memmem::Finder;
use std::collections::{HashMap, HashSet};

/// ZIP writers generally use lowercase or the conventional mixed case.
/// A different case in a component that is normally lowercase, or a
/// Windows separator, is a reason to check the actual target spelling.
pub(super) fn unusual(name: &[u8]) -> bool {
    if name.contains(&b'\\') {
        return true;
    }
    if name == b"[Content_Types].xml" || name.starts_with(b"docProps/") {
        return false;
    }
    if name.starts_with(b"ppt/")
        && (name.starts_with(b"ppt/slideLayouts/") || name.starts_with(b"ppt/slideMasters/"))
    {
        return !name.ends_with(b".xml") && !name.ends_with(b".xml.rels");
    }
    if matches!(
        name,
        b"xl/sharedStrings.xml"
            | b"xl/vbaProject.bin"
            | b"word/fontTable.xml"
            | b"word/webSettings.xml"
            | b"word/stylesWithEffects.xml"
            | b"ppt/presProps.xml"
            | b"ppt/viewProps.xml"
            | b"ppt/tableStyles.xml"
    ) || name.starts_with(b"ppt/printerSettings/")
    {
        return false;
    }
    name.iter().any(u8::is_ascii_uppercase)
}

/// Check the package after a directory or XML anomaly. Workbook ingestion
/// also uses this pass for XML parts opened only after reading the cells.
pub(super) fn repair(
    out: &mut Builder,
    package: &mut Package<'_>,
    remaining: u64,
    office: bool,
) -> Result<Option<Vec<u8>>> {
    let mut names = Names::default();
    if office {
        for i in 0..package.len() {
            let name = package
                .name_for_index(i)
                .ok_or_else(|| invalid("missing part name"))?
                .map_err(invalid)?
                .into_owned();
            names.add(&name);
        }
    }
    // The repair pass already has to read each relationship in full.
    // Resolve the ordinary ones during the encoding pass so neither a
    // second inflation nor an XML tree is needed for exact names.
    let mut exact = HashSet::new();
    let edits = super::encoding::unicode(out, package, remaining, |name, xml| {
        if office && names.exact(name, xml) {
            exact.insert(name.to_owned());
        }
    })?;
    if office {
        names.links.retain(|name| !exact.contains(name));
        names.prepare(out, package, edits)
    } else if edits.is_empty() {
        Ok(None)
    } else {
        package::replace(package, &edits).map(Some)
    }
}

/// Preserve the author's spelling except for names looked up directly
/// or enumerated by prefix in our readers. A relationship part belongs
/// to a source with the same leaf name, followed by ".rels".
fn spelling(name: &str) -> String {
    let mut result = String::with_capacity(name.len());
    for (i, component) in name.split(['/', '\\']).enumerate() {
        if i != 0 {
            result.push('/');
        }
        let lower = component.to_ascii_lowercase();
        let (base, suffix) = match lower.strip_suffix(".rels") {
            Some(source) => (source, ".rels"),
            None => (lower.as_str(), ""),
        };
        let leaf = &component[..base.len()];
        let part = match base {
            "[content_types].xml" => "[Content_Types].xml",
            "docprops" => "docProps",
            "sharedstrings.xml" => "sharedStrings.xml",
            "vbaproject.bin" => "vbaProject.bin",
            "word" | "ppt" | "xl" | "_rels" | "embeddings" | "slides" | "diagrams"
            | "worksheets" | "workbook.xml" | "document.xml" | "presentation.xml"
            | "styles.xml" | "settings.xml" | "numbering.xml" | "metadata.xml" | "core.xml"
            | "app.xml" | "comments.xml" | "footnotes.xml" | "endnotes.xml" => base,
            _ if base.ends_with(".xml") && !leaf.ends_with(".xml") => base,
            _ => leaf,
        };
        result.push_str(part);
        result.push_str(suffix);
    }
    result
}

#[derive(Default)]
pub(super) struct Names {
    /// The original spelling of every part, indexed by its OPC name.
    original: HashMap<String, String>,
    rename: HashMap<String, String>,
    links: Vec<String>,
    omit: HashSet<String>,
}

impl Names {
    /// Every edit here starts with a Target or PartName attribute.
    /// Prove every occurrence already names its exact member, or keep
    /// the XML reader for escaping, ambiguous spelling and damaged links.
    fn exact(&self, name: &str, xml: &str) -> bool {
        if !self.omit.is_empty() || self.rename.contains_key(name) {
            return false;
        }
        let (folder, key) = if name == links::TYPES {
            ("", "PartName")
        } else if let Some((folder, _)) = name.rsplit_once("_rels/") {
            // The workbook recovery code also checks that these parse.
            if matches!(name, links::ROOT | links::LINKS) {
                return false;
            }
            (folder, "Target")
        } else {
            return false;
        };
        let (mut used, keys) = (HashSet::new(), Finder::new(key));
        let mut rest = xml;
        while let Some(at) = keys.find(rest.as_bytes()) {
            let after = &rest[at + key.len()..];
            rest = after;
            let Some(value) = after.trim_start().strip_prefix('=') else {
                continue;
            };
            let value = value.trim_start();
            let Some(quote @ ('"' | '\'')) = value.chars().next() else {
                return false;
            };
            let Some((target, tail)) = value[1..].split_once(quote) else {
                return false;
            };
            if target.contains(['&', '\\', '\t', '\r', '\n', '<'])
                || target.contains(key)
                || self.target(folder, target, &mut used).is_some()
            {
                return false;
            }
            rest = tail;
        }
        true
    }

    fn add(&mut self, name: &str) {
        let part = spelling(name);
        let key = part.to_ascii_lowercase();
        if self.original.contains_key(&key) {
            self.omit.insert(name.to_owned());
            return;
        }
        self.original.insert(key, name.to_owned());
        if part.ends_with(".rels") || part == "[Content_Types].xml" {
            self.links.push(name.to_owned());
        }
        if part != name {
            self.rename.insert(name.to_owned(), part);
        }
    }

    fn renamed<'a>(&'a self, name: &'a str) -> &'a str {
        self.rename.get(name).map_or(name, String::as_str)
    }

    /// Resolve just enough of an internal path to compare the names. Keep
    /// the reference relative or absolute as written and do not expand it.
    fn target(&self, folder: &str, target: &str, used: &mut HashSet<String>) -> Option<String> {
        if target.contains([':', '#', '?']) {
            return None;
        }
        let path = target.replace('\\', "/");
        if path.starts_with("//") {
            return None;
        }
        let mut remaining = path.as_str();
        let mut parent = folder;
        if let Some(full) = remaining.strip_prefix('/') {
            remaining = full;
            parent = "";
        }
        loop {
            if let Some(next) = remaining.strip_prefix("../") {
                remaining = next;
                parent = parent
                    .strip_suffix('/')?
                    .rsplit_once('/')
                    .map_or("", |(head, _)| &parent[..head.len() + 1]);
            } else if let Some(next) = remaining.strip_prefix("./") {
                remaining = next;
            } else {
                break;
            }
        }
        let key = format!("{parent}{remaining}").to_ascii_lowercase();
        let actual = self.renamed(self.original.get(&key)?);
        if !self.omit.is_empty() {
            used.insert(key);
        }
        let end = actual.get(parent.len()..)?;
        let prefix = &path[..path.len() - remaining.len()];
        if target == path && remaining == end {
            return None;
        }
        Some(format!("{prefix}{end}"))
    }

    fn references(
        &self,
        name: &str,
        xml: &str,
        tree: &crate::tree::Document<'_>,
        used: &mut HashSet<String>,
    ) -> Option<String> {
        let (folder, tag, key) = if name == "[Content_Types].xml" {
            ("", "Override", "PartName")
        } else {
            let (prefix, _) = name.rsplit_once("_rels/")?;
            (prefix, "Relationship", "Target")
        };
        let mut edits = Vec::new();
        for link in tree
            .root_element()
            .children()
            .filter(|n| n.has_tag_name(tag))
        {
            if !matches!(link.attribute("TargetMode"), None | Some("Internal")) {
                continue;
            }
            if let Some(attr) = link.attribute_node(key)
                && let Some(path) = self.target(folder, attr.value(), used)
            {
                edits.push((
                    attr.range_value(),
                    quick_xml::escape::escape(path).into_owned(),
                ));
            }
        }
        (!edits.is_empty()).then(|| package::splice(xml, edits))
    }

    pub(super) fn prepare(
        &self,
        out: &mut Builder,
        package: &mut Package<'_>,
        mut edits: HashMap<String, String>,
    ) -> Result<Option<Vec<u8>>> {
        if package.has_duplicate_names() {
            return Err(invalid("ambiguous duplicate Office part name"));
        }
        let book = matches!(out.doc.metadata.format, Format::Xlsx | Format::Xlsm);
        let missing = !self.original.contains_key(links::ROOT);
        let mut root = book && missing;
        let mut cut = false;
        let mut used = HashSet::new();
        for name in &self.links {
            let part = self.renamed(name);
            let text;
            let xml = if let Some(updated) = edits.get(name) {
                updated
            } else if let Ok(Some(original)) = package::text(package, name) {
                text = original;
                &text
            } else {
                continue;
            };
            let prefix;
            let (xml, tree) = match crate::tree::parse(xml) {
                Ok(tree) => (xml, tree),
                Err(Error::Invalid(_)) if book && part == links::ROOT => {
                    root = true;
                    continue;
                }
                Err(Error::Invalid(_)) if book && part == links::LINKS => {
                    prefix = links::prefix(xml)?;
                    cut = true;
                    (&prefix, crate::tree::parse(&prefix)?)
                }
                _ => continue,
            };
            if let Some(changed) = self.references(part, xml, &tree, &mut used) {
                edits.insert(name.clone(), changed);
            } else if cut && part == links::LINKS {
                edits.insert(name.clone(), xml.clone());
            }
        }
        // Resolve duplicates only after collecting the targets. The
        // library also reads these fixed parts directly, without a link.
        for name in &self.omit {
            let key = spelling(name).to_ascii_lowercase();
            let read = used.contains(&key)
                || key.ends_with(".rels")
                || matches!(
                    key.as_str(),
                    "[content_types].xml"
                        | "xl/workbook.xml"
                        | "xl/sharedstrings.xml"
                        | "xl/styles.xml"
                        | "word/document.xml"
                        | "word/styles.xml"
                        | "word/settings.xml"
                        | "word/numbering.xml"
                        | "ppt/presentation.xml"
                        | "docprops/core.xml"
                );
            if read
                && crate::tree::bytes(&mut package.zip, &self.original[&key])?
                    != crate::tree::bytes(&mut package.zip, name)?
            {
                return Err(invalid("ambiguous duplicate Office part name"));
            }
        }
        if !self.omit.is_empty() {
            out.warn("Duplicate Office part. Kept its first spelling.".into());
        }
        let mut extra = None;
        if root || cut {
            let mut read = |part: &str| {
                let name = self
                    .original
                    .get(&part.to_ascii_lowercase())
                    .ok_or_else(|| invalid(format!("missing {part}")))?;
                match edits.get(name) {
                    Some(text) => Ok(text.clone()),
                    None => crate::tree::text(package, name),
                }
            };
            // Preserve a more specific diagnosis (CRC, length, XML budget)
            // from the actual workbook before attempting root recovery.
            let workbook = read(links::MAIN)?;
            if root {
                links::declared(&read(links::TYPES)?)?;
            }
            links::check(&workbook, &read(links::LINKS)?)?;
            if root {
                if let Some(name) = self.original.get(links::ROOT) {
                    edits.insert(name.clone(), links::RESTORED.to_owned());
                } else {
                    extra = Some((links::ROOT, links::RESTORED));
                }
                out.warn("Missing or unreadable _rels/.rels. Read the workbook declared in [Content_Types].xml. Other package links could not be recovered.".into());
            }
            if cut {
                out.warn("Damaged xl/_rels/workbook.xml.rels. Read only the complete relationships before the break.".into());
            }
            out.field("incomplete", true);
        }
        if self.rename.is_empty() && self.omit.is_empty() && edits.is_empty() && extra.is_none() {
            return Ok(None);
        }
        package::copy(package, &edits, &self.rename, &self.omit, extra).map(Some)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_are_checked_against_each_package_in_its_own_spelling() {
        let mut names = Names::default();
        names.add("ppt/notesSlides/Map.xml");
        let part = "ppt/slides/_rels/slide1.xml.rels";
        let xml =
            r#"<Relationships><Relationship Target = '../notesSlides/Map.xml'/></Relationships>"#;
        assert!(names.exact(part, xml));
        assert!(!names.exact(part, &xml.replace("Map", "map")));
        assert!(!names.exact(part, &xml.replace("Map", "M&#97;p")));
        assert!(!names.exact(part, &xml.replace("../", "..\\")));
        assert!(!names.exact(links::LINKS, xml));
        assert!(!names.exact(links::ROOT, xml));
        names.add("ppt/notesSlides/MAP.xml");
        assert!(!names.exact(part, xml));
    }

    #[test]
    fn content_types_keep_their_unusual_targets_for_repair() {
        let mut names = Names::default();
        names.add("word/media/Photo.jpg");
        let xml = r#"<Types><Override PartName="/word/media/Photo.jpg"/></Types>"#;
        assert!(names.exact(links::TYPES, xml));
        assert!(!names.exact(links::TYPES, &xml.replace("Photo", "PHOTO")));
        assert!(!names.exact(links::TYPES, &xml.replace("jpg\"", "jpg")));
    }
}
