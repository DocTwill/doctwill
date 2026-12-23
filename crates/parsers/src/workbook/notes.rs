//! What people wrote about cells: notes, and comments that others can answer.
//!
//! Excel shows them when somebody points at the cell. Those of a cell that does not show stay out.
use super::{
    labels::Labels,
    package::Package,
    packet::{CELL, Maker, Packet, node},
    rows::clip,
};
use crate::spreadsheet::{address, area};
use crate::tree::Node;
use doctwill_core::scripts::{self, Script};
use serde_json::json;
use std::collections::BTreeMap;

type Place = (u32, u32);

/// The lines of one note, with tags around raised and lowered text and without the reading aids that
/// East Asian text can have.
fn lines(note: Node<'_, '_>) -> Vec<String> {
    let body = note.children().find(|n| n.tag_name().name() == "text");
    // Between runs stands only the layout of the XML.
    let runs = body.is_some_and(|body| body.children().any(|n| n.is_element()));
    let mut text = String::new();
    // The run of the last look, if that raises or lowers it. A look stands before the texts of
    // its run, which can be too many for each of them to search the run.
    let mut last = None;
    for node in body.into_iter().flat_map(|body| body.descendants()) {
        if node.tag_name().name() == "vertAlign" {
            let run = node.parent().and_then(|look| look.parent());
            last = run.zip(node.attribute("val").and_then(Script::named));
        }
        let parent = node.parent().filter(|_| node.is_text());
        let parent = parent.filter(|parent| match parent.tag_name().name() {
            "text" => !runs,
            name => name == "t",
        });
        let aid = |n: &Node<'_, '_>| n.tag_name().name() == "rPh";
        if parent.is_some_and(|parent| !parent.ancestors().take(3).any(|n| aid(&n))) {
            let words = node.text().unwrap_or_default();
            let run = parent.and_then(|text| text.parent());
            match last.filter(|(of, _)| run == Some(*of)) {
                Some((_, script)) => text.push_str(&script.mark(words)),
                None => text.push_str(words),
            }
        }
    }
    let text = text.replace('\r', "\n");
    let text = scripts::tagged(&text);
    let lines = text.split('\n').map(str::trim);
    let lines = lines.filter(|line| !line.is_empty());
    lines.map(str::to_owned).collect()
}

/// The notes of a sheet by their cells. Comments with their answers take the place of the note that
/// older programs find there.
pub(super) fn read(package: &mut Package<'_>, part: &str) -> BTreeMap<Place, Vec<String>> {
    let mut notes = BTreeMap::new();
    let links = package.links(part);
    for (kind, element) in [
        ("comments", "comment"),
        ("threadedComment", "threadedComment"),
    ] {
        let mut found: BTreeMap<Place, Vec<String>> = BTreeMap::new();
        for link in links
            .iter()
            .filter(|link| link.kind == kind && !link.external)
        {
            let Some(xml) = package.text(&link.target) else {
                continue;
            };
            let Ok(tree) = crate::tree::parse(&xml) else {
                package.lost.push(link.target.clone());
                continue;
            };
            let all = tree.descendants();
            for note in all.filter(|node| node.tag_name().name() == element) {
                let lines = lines(note);
                if let Some(place) = note.attribute("ref").and_then(area)
                    && !lines.is_empty()
                {
                    found.entry(place.start).or_default().extend(lines);
                }
            }
        }
        notes.extend(found);
    }
    notes
}

/// The notes of one sheet share a passage, and each is cited by its cell.
pub(super) fn passages(
    maker: &mut Maker<'_>,
    labels: &Labels<'_>,
    package: &mut Package<'_>,
    index: usize,
    id: &str,
) {
    let sheet = &labels.book.sheets[index];
    let Some(hidden) = labels.book.hidden.get(&sheet.name) else {
        return;
    };
    if !hidden.has_notes {
        return;
    }
    let from = maker.packets.len();
    let head = format!("{} › Notes", clip(&sheet.name, 160));
    for ((row, column), mut lines) in read(package, &sheet.part) {
        if labels.hides(index, (row, column)) {
            continue;
        }
        let cell = address(row, column);
        let place = match labels.about(index, row, column) {
            Some(name) => format!("{name} ({cell}): "),
            None => format!("{cell}: "),
        };
        lines[0].insert_str(0, &place);
        lines.iter().for_each(|line| maker.saw(line));
        for (n, (text, _)) in maker.pack(&head, &lines).into_iter().enumerate() {
            let mut evidence = json!({"id": maker.id(), "sheet": sheet.name, "cell": cell});
            if n > 0 {
                evidence["part"] = json!(n + 1);
            }
            let used = maker.count(&text) + 1;
            let proof = 2 * CELL + maker.count(&sheet.name);
            let source = json!({"sheet": sheet.name});
            maker.packets.push(Packet {
                category: "prose",
                kind: "note",
                context: vec![sheet.name.clone()],
                units: maker.units_of(&text),
                text,
                evidence: vec![evidence],
                nodes: vec![node(id, "sheet", &sheet.name, "native", source)],
                lead: head.clone(),
                cost: (used, 2 * used + proof),
                ..Default::default()
            });
        }
    }
    maker.join(from);
}
