//! Repeated labels on the notes pages of a presentation.
//! Read the speaker's body even when it is the same on every page.
use super::package::{self, Package};
use crate::tree::Node;
use std::collections::{HashMap, HashSet};

#[derive(Hash, PartialEq, Eq)]
pub(super) struct Label {
    place: [i64; 4],
    line: usize,
    text: String,
}

/// Numbered among the paragraphs of the merged body, before the
/// shared reader builds either the notes count or the passages.
pub(super) type Labels = Vec<(usize, Label)>;

fn position(tree: Node<'_, '_>, body: Node<'_, '_>) -> Option<[i64; 4]> {
    let shape = body.parent_element()?;
    if shape.tag_name().name() != "sp"
        || shape.parent_element() != Some(tree)
        || shape.descendants().any(|n| n.tag_name().name() == "ph")
    {
        return None;
    }
    let props = shape.children().find(|n| n.tag_name().name() == "spPr")?;
    let transform = props.children().find(|n| n.tag_name().name() == "xfrm")?;
    if transform.attribute("rot").is_some_and(|turn| turn != "0") {
        return None;
    }
    let origin = transform
        .children()
        .find(|n| n.tag_name().name() == "off")?;
    let size = transform
        .children()
        .find(|n| n.tag_name().name() == "ext")?;
    let width = size.attribute("cx")?.parse().ok()?;
    let height = size.attribute("cy")?.parse().ok()?;
    (width > 0 && height > 0).then_some([
        origin.attribute("x")?.parse().ok()?,
        origin.attribute("y")?.parse().ok()?,
        width,
        height,
    ])
}

fn words(line: Node<'_, '_>) -> Option<String> {
    let mut text = String::new();
    for node in line.descendants() {
        match node.tag_name().name() {
            "fld" | "br" | "buChar" | "buAutoNum" | "hlinkClick" | "oMath" => return None,
            "t" => {
                let value = node.text()?;
                if value.len() > 1024 - text.len() {
                    return None;
                }
                text.push_str(value);
            }
            _ => (),
        }
    }
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

fn lines<'a, 'b>(body: Node<'a, 'b>) -> impl Iterator<Item = Node<'a, 'b>> {
    body.children().filter(|node| node.tag_name().name() == "p")
}

pub(super) fn record<'a, 'b>(
    tree: Node<'a, 'b>,
    boxes: &[(Node<'a, 'b>, bool)],
    labels: &mut Labels,
) {
    let mut number = 0;
    for &(body, named) in boxes {
        let place = if named { None } else { position(tree, body) };
        for (line, node) in lines(body).enumerate() {
            if labels.len() >= 256 {
                return;
            }
            if let Some(place) = place
                && let Some(text) = words(node)
            {
                labels.push((number, Label { place, line, text }));
            }
            number += 1;
        }
    }
}

pub(super) fn remove(
    package: &mut Package<'_>,
    parts: &mut HashMap<String, String>,
    found: &HashMap<String, Labels>,
) {
    if found.len() < 3 {
        return;
    }
    // Count each referenced notes part once. Unused parts in the ZIP
    // must neither establish nor defeat a majority.
    let Some((_, slides)) = super::silent::slide_parts(package) else {
        return;
    };
    let mut pages = HashSet::new();
    for slide in slides {
        let Ok(by_id) = crate::sheet_media::links(package, &slide, "notesSlide") else {
            return;
        };
        if by_id.len() > 1 {
            return;
        }
        pages.extend(by_id.into_values());
    }
    let mut counts = HashMap::new();
    for name in &pages {
        if let Some(labels) = found.get(name) {
            let distinct: HashSet<_> = labels.iter().map(|(_, label)| label).collect();
            for label in distinct {
                *counts.entry(label).or_insert(0usize) += 1;
            }
        }
    }
    let enough = 3.max(pages.len() / 2 + 1);
    for name in &pages {
        let (Some(labels), Some(xml)) = (found.get(name), parts.get_mut(name)) else {
            continue;
        };
        let remove: HashMap<_, _> = labels
            .iter()
            .filter(|(_, label)| counts.get(label).copied().unwrap_or(0) >= enough)
            .map(|(at, label)| (*at, label.text.as_str()))
            .collect();
        if remove.is_empty() {
            continue;
        }
        let Ok(doc) = crate::tree::parse(xml) else {
            continue;
        };
        let Some(tree) = doc.descendants().find(|n| n.tag_name().name() == "spTree") else {
            continue;
        };
        let Some(merged) = tree.first_element_child() else {
            continue;
        };
        let Some(body) = merged.children().find(|n| n.tag_name().name() == "txBody") else {
            continue;
        };
        let edits: Vec<_> = lines(body)
            .enumerate()
            .filter_map(|(at, line)| {
                let expected = *remove.get(&at)?;
                (words(line)?.as_str() == expected).then(|| (line.range(), String::new()))
            })
            .collect();
        if edits.len() == remove.len() {
            *xml = package::splice(xml, edits);
        }
    }
}
