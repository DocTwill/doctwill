//! Pictures of a Word or PowerPoint package that show where no reader looks for them: in a shape or a
//! cell that they fill, behind a slide, on its layout, in a note. With OCR each of them is named by its
//! place, so that nobody takes the text for all that the pages say.
use crate::{
    services::{Scope, Session},
    sheet_media::{attribute, relations},
    tree::{self, Node, NodeId},
};
use doctwill_core::{Builder, Format, Source, sha256};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    io::{Cursor, Read, Seek},
};
use zip::ZipArchive;

/// The pixels below which OCR is not asked either.
const LEAST: u64 = 4096;
const FILLS_SHAPE: &str = "it fills a shape";

/// A part with pictures, where it shows, and why its pictures are not read. None if only some places in
/// it are not read.
struct Part {
    name: String,
    source: Source,
    why: Option<&'static str>,
}

pub(crate) fn tell(out: &mut Builder, session: &mut Session, bytes: &[u8]) {
    if !session.media() || session.scope == Scope::Pages {
        return;
    }
    let Ok(mut zip) = ZipArchive::new(Cursor::new(bytes)) else {
        return;
    };
    let parts = match out.doc.metadata.format {
        Format::Docx => word(),
        Format::Pptx => deck(&mut zip).unwrap_or_default(),
        _ => return,
    };
    let mut told = HashSet::new();
    for part in parts {
        for (picture, why) in pictures(&mut zip, &part).unwrap_or_default() {
            if told.insert((picture.clone(), part.source.place()))
                && let Ok(data) = tree::bytes(&mut zip, &picture)
                && data.len() <= out.limits.max_media_bytes
                && crate::pictures::pixels(&data).is_none_or(|pixels| pixels >= LEAST)
                && !session.met.contains(&sha256(&data))
            {
                session.not_read(out, &part.source, why);
            }
        }
    }
}

fn word() -> Vec<Part> {
    let part = |name: &str, why| Part {
        name: format!("word/{name}.xml"),
        source: Source::Document,
        why,
    };
    vec![
        part("document", None),
        part("footnotes", Some("it stands in a footnote")),
        part("endnotes", Some("it stands in an endnote")),
        part("comments", Some("it stands in a comment")),
    ]
}

/// The slides that show, and the layouts and masters behind them, each with the first slide that shows it.
fn deck<R: Read + Seek>(zip: &mut ZipArchive<R>) -> doctwill_core::Result<Vec<Part>> {
    const MAIN: &str = "ppt/presentation.xml";
    let links = relations(zip, MAIN)?.into_iter();
    let links: HashMap<_, _> = links.map(|link| (link.id, link.part)).collect();
    let xml = tree::text(zip, MAIN)?;
    let main = tree::parse(&xml)?;
    let ids = main.descendants().filter(|n| n.has_tag_name("sldId"));
    let slides: Vec<_> = ids
        .filter_map(|n| links.get(attribute(n, "id")?).cloned())
        .collect();
    let mut parts = Vec::new();
    let mut behind = BTreeMap::new();
    for (index, name) in slides.into_iter().enumerate() {
        let source = Source::Slide { slide: index + 1 };
        let Ok([shown, all]) = shows(zip, &name) else {
            continue;
        };
        if !shown {
            continue;
        }
        let next = |zip: &mut ZipArchive<R>, part: &str, kind: &str| {
            let mut links = relations(zip, part).unwrap_or_default().into_iter();
            links.find(|link| link.kind == kind).map(|link| link.part)
        };
        if all && let Some(layout) = next(zip, &name, "slideLayout") {
            if shows(zip, &layout).is_ok_and(|[_, all]| all)
                && let Some(master) = next(zip, &layout, "slideMaster")
            {
                let why = "it stands on the master of the slides";
                behind.entry(master).or_insert((source.clone(), why));
            }
            let why = "it stands on the layout of the slide";
            behind.entry(layout).or_insert((source.clone(), why));
        }
        parts.push(Part {
            name,
            source,
            why: None,
        });
    }
    parts.extend(behind.into_iter().map(|(name, (source, why))| Part {
        name,
        source,
        why: Some(why),
    }));
    Ok(parts)
}

/// Whether a slide shows, and whether what stands on its layout and master shows with it.
fn shows<R: Read + Seek>(zip: &mut ZipArchive<R>, part: &str) -> doctwill_core::Result<[bool; 2]> {
    let xml = tree::text(zip, part)?;
    let doc = tree::parse(&xml)?;
    let root = doc.root_element();
    Ok(["show", "showMasterSp"].map(|key| !matches!(root.attribute(key), Some("0" | "false"))))
}

/// The pictures that a part shows where nobody reads them, each with the reason.
fn pictures<R: Read + Seek>(
    zip: &mut ZipArchive<R>,
    part: &Part,
) -> doctwill_core::Result<Vec<(String, &'static str)>> {
    let links = relations(zip, &part.name)?.into_iter();
    let links: HashMap<_, _> = links
        .filter(|link| link.kind == "image")
        .map(|link| (link.id, link.part))
        .collect();
    if links.is_empty() {
        return Ok(Vec::new());
    }
    let xml = tree::text(zip, &part.name)?;
    let doc = tree::parse(&xml)?;
    let mut hidden = HashMap::new();
    let shown = doc.descendants().filter_map(|node| {
        let key = match node.tag_name().name() {
            "blip" => "embed",
            "imagedata" | "fill" => "id",
            _ => return None,
        };
        let picture = links.get(attribute(node, key)?)?;
        let why = place(node, &mut hidden)?;
        Some((picture.clone(), why.or(part.why)?))
    });
    Ok(shown.collect())
}

/// Why the picture of an element is not read, if its place says so. None for one that nobody sees, and
/// for one that only draws a line, letters or a bullet. `hidden` keeps what is known of the elements
/// around it: a group can have thousands of pictures, and is looked at once.
fn place(node: Node<'_, '_>, hidden: &mut HashMap<NodeId, bool>) -> Option<Option<&'static str>> {
    let mut why = (node.tag_name().name() == "fill").then_some(FILLS_SHAPE);
    for around in node.ancestors().skip(1) {
        match around.tag_name().name() {
            "p" | "spTree" | "cSld" | "body" => break,
            "del" | "moveFrom" | "Fallback" | "ln" | "rPr" | "buBlip" => return None,
            "bg" | "background" => why = Some("it is the background"),
            "tcPr" => why = Some("it fills a cell of a table"),
            "spPr" => why = why.or(Some(FILLS_SHAPE)),
            _ => {}
        }
        // The name of a shape stands in its first element, that of a drawing in Word beside it.
        let is_hidden = || {
            let mut names = around
                .children()
                .flat_map(|n| std::iter::once(n).chain(n.children()))
                .filter(|n| matches!(n.tag_name().name(), "cNvPr" | "docPr"));
            names.any(|n| matches!(n.attribute("hidden"), Some("1" | "true")))
        };
        if *hidden.entry(around.id()).or_insert_with(is_hidden) {
            return None;
        }
    }
    Some(why)
}
