//! Pictures that a Word or PowerPoint file crops, or draws at no size. Their own
//! text may stand in the part that is cut away, and where each letter stands is not
//! known exactly, so a metafile among them gives no text.

use std::collections::{BTreeSet, HashSet};
use std::io::Cursor;

use roxmltree::Node;
use zip::ZipArchive;

/// The digests of the metafiles that some place of the package crops or draws at no
/// size. `None` when a part that shows pictures, or such a picture, cannot be read:
/// then the file cannot say, and no metafile of it gives its text.
pub(crate) fn cut(package: &[u8]) -> Option<HashSet<String>> {
    let mut zip = ZipArchive::new(Cursor::new(package)).ok()?;
    let mut parts = Vec::new();
    for name in zip.file_names() {
        let name = name.ok()?;
        if name.ends_with(".xml") && !name.contains("_rels/") {
            parts.push(name.into_owned());
        }
    }
    let mut pictures = BTreeSet::new();
    for part in parts {
        let xml = crate::tree::text(&mut zip, &part).ok()?;
        // Only a part that shows a picture can crop one or give it no size.
        if !(xml.contains("blip") || xml.contains("imagedata")) {
            continue;
        }
        let doc = crate::tree::parse(&xml).ok()?;
        let ids: BTreeSet<&str> = doc
            .descendants()
            .filter(|node| cut_away(*node))
            .filter_map(link)
            .collect();
        if ids.is_empty() {
            continue;
        }
        for target in crate::sheet_media::relations(&mut zip, &part).ok()? {
            if ids.contains(target.id.as_str()) {
                pictures.insert(target.part);
            }
        }
    }
    let mut found = HashSet::new();
    for part in pictures {
        let bytes = crate::tree::bytes(&mut zip, &part).ok()?;
        if crate::pictures::may_say(&bytes) {
            found.insert(doctwill_core::sha256(&bytes));
        }
    }
    Some(found)
}

/// The relationship of a picture's bytes.
fn link<'a>(node: Node<'a, '_>) -> Option<&'a str> {
    match node.tag_name().name() {
        "blip" => crate::sheet_media::attribute(node, "embed")
            .or_else(|| crate::sheet_media::attribute(node, "link")),
        _ => crate::sheet_media::attribute(node, "id").or_else(|| node.attribute("relid")),
    }
}

/// A picture that is cropped, or drawn with no width or no height.
fn cut_away(node: Node<'_, '_>) -> bool {
    match node.tag_name().name() {
        "blip" => {
            let cropped = node
                .parent_element()
                .and_then(|fill| child(fill, "srcRect"))
                .is_some_and(|rect| {
                    ["l", "t", "r", "b"]
                        .iter()
                        .any(|k| positive(rect.attribute(*k)))
                });
            cropped || no_size(node)
        }
        "imagedata" => {
            let cropped = ["croptop", "cropbottom", "cropleft", "cropright"]
                .iter()
                .any(|k| positive(node.attribute(*k)));
            let style = node
                .parent_element()
                .and_then(|shape| shape.attribute("style"));
            cropped || style.is_some_and(no_style_size)
        }
        _ => false,
    }
}

/// A number above zero at the start of a value such as `6554f`, `0.1` or `5pt`.
fn positive(value: Option<&str>) -> bool {
    value.is_some_and(|v| number(v).is_some_and(|n| n > 0.))
}

fn number(value: &str) -> Option<f64> {
    let value = value.trim();
    let end = value
        .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+')))
        .unwrap_or(value.len());
    value[..end].parse().ok()
}

/// A DrawingML picture whose extent, or the extent of a shape or group around it,
/// has no width or no height.
fn no_size(blip: Node<'_, '_>) -> bool {
    for node in blip.ancestors().skip(1) {
        // The group of a whole slide says no size of its own: PowerPoint writes 0 by 0.
        if node.tag_name().name() == "spTree" {
            break;
        }
        let empty = |ext: Node<'_, '_>| {
            ["cx", "cy"]
                .iter()
                .any(|k| ext.attribute(*k).and_then(number) == Some(0.))
        };
        if child(node, "extent").is_some_and(empty) {
            return true;
        }
        let shape = child(node, "spPr").or_else(|| child(node, "grpSpPr"));
        if shape
            .and_then(|s| child(s, "xfrm"))
            .or_else(|| child(node, "xfrm"))
            .and_then(|x| child(x, "ext"))
            .is_some_and(empty)
        {
            return true;
        }
        if node.tag_name().name() == "drawing" {
            break;
        }
    }
    false
}

/// A VML shape whose style gives it no width or no height.
fn no_style_size(style: &str) -> bool {
    style.split(';').any(|item| {
        let Some((key, value)) = item.split_once(':') else {
            return false;
        };
        // The names in a style do not depend on case.
        let key = key.trim().to_ascii_lowercase();
        matches!(key.as_str(), "width" | "height") && number(value) == Some(0.)
    })
}

fn child<'a, 'input>(node: Node<'a, 'input>, name: &str) -> Option<Node<'a, 'input>> {
    node.children()
        .find(|c| c.is_element() && c.tag_name().name() == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_with_units_or_fractions_count_as_numbers() {
        assert!(positive(Some("6554f")) && positive(Some("0.1")) && positive(Some("5pt")));
        assert!(!positive(Some("0")) && !positive(Some("-3000")) && !positive(None));
        assert!(no_style_size("position:absolute;width:0;height:20pt"));
        assert!(no_style_size("WIDTH:0PT;HEIGHT:20pt"));
        assert!(!no_style_size("width:10pt;height:20pt"));
    }
}
