//! Recover the two workbook relationship tables only when the package
//! independently identifies the workbook and at least one visible sheet.
//! A part named sheet1.xml says nothing about which sheet it belongs to.
use doctwill_core::{Result, invalid};
use quick_xml::{Reader, events::Event};
use std::collections::{HashMap, HashSet};

pub(super) const ROOT: &str = "_rels/.rels";
pub(super) const LINKS: &str = "xl/_rels/workbook.xml.rels";
pub(super) const MAIN: &str = "xl/workbook.xml";
pub(super) const TYPES: &str = "[Content_Types].xml";
pub(super) const RESTORED: &str = concat!(
    r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
    r#"<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>"#,
    "</Relationships>"
);

/// OPC specifies one main workbook part. A filename alone is insufficient
/// evidence when the root relationship is gone.
pub(super) fn declared(xml: &str) -> Result<()> {
    let types = crate::tree::parse(xml)?;
    let mut workbooks = types.root_element().children().filter(|n| {
        n.has_tag_name("Override")
            && matches!(
                n.attribute("ContentType"),
                Some(
                    "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"
                        | "application/vnd.ms-excel.sheet.macroEnabled.main+xml"
                )
            )
    });
    if workbooks.next().and_then(|n| n.attribute("PartName")) != Some("/xl/workbook.xml")
        || workbooks.next().is_some()
    {
        return Err(invalid(
            "no unique declared workbook for the damaged package",
        ));
    }
    Ok(())
}

/// Take only complete, direct children. A closing tag inside a comment
/// or an attribute is never a boundary. Validate the resulting XML again
/// before accepting any of its targets.
pub(super) fn prefix(xml: &str) -> Result<String> {
    let mut reader = Reader::from_str(xml);
    let mut root = None;
    let mut opened = false;
    let mut end = 0;
    while let Ok(event) = reader.read_event() {
        match event {
            Event::Decl(_) | Event::Comment(_) | Event::PI(_) => continue,
            Event::Text(text) if text.trim_ascii().is_empty() => continue,
            Event::Start(tag) if root.is_none() && tag.local_name().as_ref() == "Relationships" => {
                root = Some(tag.name().as_ref().to_owned());
                continue;
            }
            Event::Start(tag)
                if root.is_some() && !opened && tag.local_name().as_ref() == "Relationship" =>
            {
                opened = true;
                continue;
            }
            Event::End(tag) if opened && tag.local_name().as_ref() == "Relationship" => {
                opened = false
            }
            Event::Empty(tag)
                if root.is_some() && !opened && tag.local_name().as_ref() == "Relationship" => {}
            _ => break,
        }
        end = reader.buffer_position() as usize;
    }
    let Some(root) = root.filter(|_| end > 0) else {
        return Err(invalid("no complete workbook relationship"));
    };
    Ok(format!("{}</{root}>", &xml[..end]))
}

/// A workbook identifies a sheet by relationship id, including sheets
/// hidden from view. Reject ambiguous aliases across sheets and never
/// treat an external target as a local worksheet.
pub(super) fn check(main: &str, links: &str) -> Result<()> {
    let workbook = crate::tree::parse(main)?;
    let rels = crate::tree::parse(links)?;
    let mut known = HashMap::new();
    let mut targets = HashSet::new();
    for node in rels.root_element().children().filter(|n| n.is_element()) {
        let Some(id) = node.attribute("Id").filter(|id| !id.is_empty()) else {
            return Err(invalid("missing workbook relationship id"));
        };
        let sheet = node
            .attribute("Type")
            .is_some_and(|t| t.ends_with("/worksheet"));
        if !node.has_tag_name("Relationship") || known.insert(id, sheet).is_some() {
            return Err(invalid("ambiguous workbook relationship"));
        }
        if sheet {
            let Some(path) = node.attribute("Target") else {
                return Err(invalid("missing worksheet path"));
            };
            let path = path
                .strip_prefix("/xl/")
                .unwrap_or(path)
                .trim_start_matches("./");
            if !matches!(node.attribute("TargetMode"), None | Some("Internal"))
                || path.starts_with('/')
                || path.contains(':')
                || !targets.insert(path.to_ascii_lowercase())
            {
                return Err(invalid("external or ambiguous worksheet path"));
            }
        }
    }
    let mut ids = HashSet::new();
    let mut found = false;
    for sheet in workbook
        .root_element()
        .children()
        .filter(|n| n.has_tag_name("sheets"))
        .flat_map(|s| s.children().filter(|n| n.has_tag_name("sheet")))
    {
        let id = super::names::relationship(sheet, "id")
            .ok_or_else(|| invalid("missing sheet relationship"))?;
        if !ids.insert(id) {
            return Err(invalid("ambiguous worksheet relationship"));
        }
        if !crate::visibility::away(sheet.attribute("state")) && known.get(id) == Some(&true) {
            found = true;
        }
    }
    if !workbook.root_element().has_tag_name("workbook")
        || !rels.root_element().has_tag_name("Relationships")
        || !found
    {
        return Err(invalid("no visible sheet with an intact relationship"));
    }
    Ok(())
}
