//! ISO 29500-2 identifies the main part through the package relationship.
//! A writer can put it at the root or choose any other internal name.
//! Only when the usual part is absent do we inspect these two indexes.
use super::{
    links::{ROOT, TYPES},
    package::{self, Package},
};
use doctwill_core::{Format, Result, invalid};
use std::{
    collections::{HashMap, HashSet},
    io::Cursor,
};
use zip::ZipArchive;

pub(super) fn fixed(format: Format) -> Option<&'static str> {
    match format {
        Format::Docx => Some("word/document.xml"),
        Format::Pptx => Some("ppt/presentation.xml"),
        Format::Xlsx | Format::Xlsm => Some("xl/workbook.xml"),
        _ => None,
    }
}

fn internal(path: &str) -> Option<String> {
    let path = path.replace('\\', "/");
    let path = path
        .strip_prefix('/')
        .unwrap_or(&path)
        .trim_start_matches("./");
    if path.contains([':', '?', '#']) || path.split('/').any(|p| matches!(p, "" | "." | "..")) {
        return None;
    }
    Some(path.to_owned())
}

fn declared(zip: &mut Package<'_>) -> Option<(Format, String)> {
    let rels = package::text(zip, ROOT).ok()??;
    let rels = crate::tree::parse(&rels).ok()?;
    let mut links = rels.root_element().children().filter(|n| {
        n.has_tag_name("Relationship")
            && n.attribute("Type")
                .is_some_and(|t| t.ends_with("/relationships/officeDocument"))
    });
    let link = links.next()?;
    if links.next().is_some() || !matches!(link.attribute("TargetMode"), None | Some("Internal")) {
        return None;
    }
    let path = internal(link.attribute("Target")?)?;
    zip.index_for_name(&path)?;
    let types = package::text(zip, TYPES).ok()??;
    let types = crate::tree::parse(&types).ok()?;
    let mut matches = types.root_element().children().filter(|n| {
        n.has_tag_name("Override")
            && n.attribute("PartName")
                .and_then(internal)
                .is_some_and(|p| p.eq_ignore_ascii_case(&path))
    });
    let kind = matches.next()?.attribute("ContentType")?;
    if matches.next().is_some() {
        return None;
    }
    let format = match kind {
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"
        | "application/vnd.ms-word.document.macroEnabled.main+xml"
        | "application/vnd.openxmlformats-officedocument.wordprocessingml.template.main+xml"
        | "application/vnd.ms-word.template.macroEnabledTemplate.main+xml"
        | "application/vnd.ms-word.template.macroEnabled.main+xml" => Format::Docx,
        "application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml"
        | "application/vnd.ms-powerpoint.presentation.macroEnabled.main+xml"
        | "application/vnd.openxmlformats-officedocument.presentationml.template.main+xml"
        | "application/vnd.ms-powerpoint.template.macroEnabled.main+xml"
        | "application/vnd.openxmlformats-officedocument.presentationml.slideshow.main+xml"
        | "application/vnd.ms-powerpoint.slideshow.macroEnabled.main+xml" => Format::Pptx,
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml" => {
            Format::Xlsx
        }
        "application/vnd.ms-excel.sheet.macroEnabled.main+xml" => Format::Xlsm,
        _ => return None,
    };
    Some((format, path))
}

/// Routing precedes user limits. Bound the two directory parts by the
/// unconditional XML tree allowance and never inflate a body here.
pub(crate) fn identify(data: &[u8]) -> Option<Format> {
    let mut zip = Package::new(ZipArchive::new(Cursor::new(data)).ok()?);
    for name in [ROOT, TYPES] {
        if zip.by_index_data(zip.index_for_name(name)?).ok()?.size() > 4 << 20 {
            return None;
        }
    }
    declared(&mut zip).map(|(format, _)| format)
}

struct Location<'a> {
    folder: &'a str,
    file: &'a str,
    standard: &'a str,
    standard_file: &'a str,
}

fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('/').map_or(("", path), |(folder, file)| {
        (&path[..folder.len() + 1], file)
    })
}

impl Location<'_> {
    fn moved(&self, path: &str) -> Option<String> {
        if matches!(path, TYPES | ROOT) || path.starts_with("docProps/") || path.ends_with('/') {
            return None;
        }
        let local = path.strip_prefix(self.folder)?;
        let new = if local == self.file {
            format!("{}{}", self.standard, self.standard_file)
        } else if local
            .strip_prefix("_rels/")
            .and_then(|p| p.strip_suffix(".rels"))
            == Some(self.file)
        {
            format!("{}_rels/{}.rels", self.standard, self.standard_file)
        } else {
            format!("{}{local}", self.standard)
        };
        (new != path).then_some(new)
    }

    fn edit(
        &self,
        xml: &str,
        part: &str,
        moved: &HashMap<String, String>,
    ) -> Result<Option<String>> {
        let types = part == TYPES;
        let tree = crate::tree::parse(xml)?;
        let mut edits = Vec::new();
        for n in tree.root_element().children().filter(|n| n.is_element()) {
            let Some(target) = n.attribute_node(if types { "PartName" } else { "Target" }) else {
                continue;
            };
            let value = target.value();
            if !matches!(n.attribute("TargetMode"), None | Some("Internal")) {
                continue;
            }
            // Parts in one directory move together, preserving relative
            // references. Absolute references and the root index move too.
            if part != ROOT && !types && !value.starts_with('/') {
                continue;
            }
            if let Some(path) = internal(value)
                && let Some(actual) = moved.get(&path)
            {
                let prefix = if value.starts_with('/') { "/" } else { "" };
                edits.push((
                    target.range_value(),
                    format!("{prefix}{}", quick_xml::escape::escape(actual)),
                ));
            }
        }
        Ok((!edits.is_empty()).then(|| package::splice(xml, edits)))
    }
}

pub(super) fn relocate(package: &mut Package<'_>, standard: &str) -> Result<Option<Vec<u8>>> {
    let Some((format, source)) = declared(package) else {
        return Ok(None);
    };
    if fixed(format) != Some(standard) || source == standard {
        return Ok(None);
    }
    let (folder, file) = split(&source);
    let (standard, standard_file) = split(standard);
    let location = Location {
        folder,
        file,
        standard,
        standard_file,
    };
    let mut moved = HashMap::new();
    let mut seen = HashSet::new();
    let mut links = Vec::new();
    for name in package.file_names() {
        let name = name.map_err(invalid)?.into_owned();
        let target = location.moved(&name);
        let new = target.as_deref().unwrap_or(&name);
        if !seen.insert(new.to_ascii_lowercase()) {
            return Err(invalid("ambiguous main part relocation"));
        }
        if name == TYPES || name.ends_with(".rels") {
            links.push(name.clone());
        }
        if let Some(target) = target {
            moved.insert(name, target);
        }
    }
    if !moved
        .values()
        .any(|v| v == &format!("{standard}{standard_file}"))
    {
        return Err(invalid("unresolved Office main part"));
    }
    let mut edits = HashMap::new();
    for part in links {
        if let Some(text) = package::text(package, &part)?
            && let Some(updated) = location.edit(&text, &part, &moved)?
        {
            edits.insert(part, updated);
        }
    }
    package::copy(package, &edits, &moved, &HashSet::new(), None).map(Some)
}
