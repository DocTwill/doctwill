//! Pictures of an Office or OpenDocument package that show where no reader looks for them: in a shape or
//! a cell that they fill, behind a slide, on its layout, in a note. With OCR each of them is named by its
//! place, so that nobody takes the text for all that the pages say. So is a link to a picture outside.
use crate::{
    services::{Scope, Session},
    sheet_media::{attribute, relations, relative},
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
const FILLS_CELL: &str = "it fills a cell of a table";
const BACKGROUND: &str = "it is the background";
const MASTER: &str = "it stands on the master of the slides";
const NOTES: &str = "it stands on the page of the notes";
const MARGIN: &str = "it stands in the header or footer of the printed page";

/// A part with pictures, where it shows, and why its pictures are not read. None if only some places in
/// it are not read.
struct Part {
    name: String,
    source: Source,
    why: Option<&'static str>,
}

/// A picture that nobody read: its part of the package or its address outside, its place and the reason.
struct Unread {
    picture: Option<String>,
    source: Source,
    why: String,
}

pub(crate) fn tell(out: &mut Builder, session: &mut Session, bytes: &[u8]) {
    if !session.media() || session.scope == Scope::Pages {
        return;
    }
    let Ok(mut zip) = ZipArchive::new(Cursor::new(bytes)) else {
        return;
    };
    let found = match out.doc.metadata.format {
        Format::Docx => in_parts(&mut zip, word()),
        Format::Pptx => {
            let parts = deck(&mut zip).unwrap_or_default();
            in_parts(&mut zip, parts)
        }
        Format::Xlsx | Format::Xlsm => workbook(&mut zip).unwrap_or_default(),
        Format::Odt | Format::Odp | Format::Ods => {
            let format = out.doc.metadata.format;
            open_document(&mut zip, format).unwrap_or_default()
        }
        _ => return,
    };
    let mut told = HashSet::new();
    for one in found {
        let new = told.insert((one.picture.clone(), one.source.place(), one.why.clone()));
        let shows = one.picture.as_ref().is_none_or(|picture| {
            tree::bytes(&mut zip, picture).is_ok_and(|data| {
                data.len() <= out.limits.max_media_bytes
                    && crate::pictures::pixels(&data).is_none_or(|pixels| pixels >= LEAST)
                    && !session.met.contains(&sha256(&data))
            })
        });
        if new && shows {
            session.not_read(out, &one.source, one.why);
        }
    }
}

fn in_parts<R: Read + Seek>(zip: &mut ZipArchive<R>, parts: Vec<Part>) -> Vec<Unread> {
    let parts = parts.into_iter();
    parts
        .flat_map(|part| pictures(zip, &part).unwrap_or_default())
        .collect()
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
                behind.entry(master).or_insert((source.clone(), MASTER));
            }
            let why = "it stands on the layout of the slide";
            behind.entry(layout).or_insert((source.clone(), why));
        }
        if let Some(notes) = next(zip, &name, "notesSlide") {
            behind.entry(notes).or_insert((source.clone(), NOTES));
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

/// The pictures of a part, and the addresses of those that stand outside of the package.
type Links = [HashMap<String, String>; 2];

fn links<R: Read + Seek>(zip: &mut ZipArchive<R>, part: &str) -> doctwill_core::Result<Links> {
    let own = relations(zip, part)?.into_iter();
    let own = own.filter(|link| link.kind == "image");
    let own = own.map(|link| (link.id, link.part)).collect();
    let (folder, name) = part.rsplit_once('/').unwrap_or_default();
    // The relationships were read above, if there are any.
    let xml = tree::text(zip, &format!("{folder}/_rels/{name}.rels")).unwrap_or_default();
    let away = tree::parse(&xml).ok().map(|doc| {
        let outside = doc.descendants().filter(|n| {
            n.attribute("TargetMode") == Some("External")
                && n.attribute("Type")
                    .is_some_and(|kind| kind.ends_with("/image"))
        });
        outside
            .filter_map(|n| {
                let part = |key| n.attribute(key).map(str::to_owned);
                part("Id").zip(part("Target"))
            })
            .collect()
    });
    Ok([own, away.unwrap_or_default()])
}

/// The pictures that a part shows where nobody reads them, and its links to pictures outside.
fn pictures<R: Read + Seek>(
    zip: &mut ZipArchive<R>,
    part: &Part,
) -> doctwill_core::Result<Vec<Unread>> {
    let [own, outside] = links(zip, &part.name)?;
    if own.is_empty() && outside.is_empty() {
        return Ok(Vec::new());
    }
    let xml = tree::text(zip, &part.name)?;
    let doc = tree::parse(&xml)?;
    let mut hidden = HashMap::new();
    let shown = doc.descendants().filter_map(|node| {
        let keys: &[_] = match node.tag_name().name() {
            "blip" => &["embed", "link"],
            "imagedata" | "fill" => &["id"],
            _ => return None,
        };
        let mut ids = keys.iter().filter_map(|key| attribute(node, key));
        let why = place(node, &mut hidden)?;
        // A picture of the package stands before its copy outside.
        let first = ids.next()?;
        let source = part.source.clone();
        if let Some(picture) = own.get(first) {
            let why = why.or(part.why)?.to_owned();
            let picture = Some(picture.clone());
            return Some(Unread {
                picture,
                source,
                why,
            });
        }
        let name = outside.get(first)?;
        let why = format!("it is the separate file {name}, which is not opened");
        Some(Unread {
            picture: None,
            source,
            why,
        })
    });
    Ok(shown.collect())
}

/// What the sheets that show print or lie on: a backdrop, a picture in a header, the ground of a comment.
fn workbook<R: Read + Seek>(zip: &mut ZipArchive<R>) -> doctwill_core::Result<Vec<Unread>> {
    const MAIN: &str = "xl/workbook.xml";
    let parts = relations(zip, MAIN)?.into_iter();
    let parts: HashMap<_, _> = parts.map(|link| (link.id, link.part)).collect();
    let xml = tree::text(zip, MAIN)?;
    let main = tree::parse(&xml)?;
    let sheets = main.descendants().filter(|n| {
        n.has_tag_name("sheet") && !matches!(n.attribute("state"), Some("hidden" | "veryHidden"))
    });
    let mut found = Vec::new();
    for sheet in sheets {
        let named = sheet.attribute("name").zip(attribute(sheet, "id"));
        let Some((name, part)) = named.and_then(|(name, id)| Some((name, parts.get(id)?))) else {
            continue;
        };
        let source = Source::Sheet {
            sheet: name.to_owned(),
            row: None,
        };
        let Ok(near) = relations(zip, part) else {
            continue;
        };
        if !near
            .iter()
            .any(|link| matches!(&*link.kind, "image" | "vmlDrawing"))
        {
            continue;
        }
        let Ok(xml) = tree::text(zip, part) else {
            continue;
        };
        let Ok(doc) = tree::parse(&xml) else {
            continue;
        };
        for node in doc.root_element().children() {
            let kind = node.tag_name().name();
            let Some(link) = attribute(node, "id").and_then(|id| near.iter().find(|l| l.id == id))
            else {
                continue;
            };
            let pictures = match kind {
                "picture" => vec![(link.part.clone(), "it is the backdrop of the sheet")],
                "legacyDrawingHF" => boxes(zip, &link.part, "imagedata", MARGIN),
                "legacyDrawing" => boxes(zip, &link.part, "fill", "it fills the box of a comment"),
                _ => continue,
            };
            found.extend(pictures.into_iter().map(|(picture, why)| Unread {
                picture: Some(picture),
                source: source.clone(),
                why: why.to_owned(),
            }));
        }
    }
    Ok(found)
}

/// The pictures in the elements of one name of an old drawing, which stands beside a sheet.
fn boxes<R: Read + Seek>(
    zip: &mut ZipArchive<R>,
    part: &str,
    element: &str,
    why: &'static str,
) -> Vec<(String, &'static str)> {
    let links = relations(zip, part).unwrap_or_default();
    let xml = tree::text(zip, part).unwrap_or_default();
    let Ok(doc) = tree::parse(&xml) else {
        return Vec::new();
    };
    let nodes = doc.descendants().filter(|n| n.tag_name().name() == element);
    let ids = nodes.filter_map(|n| n.attributes().find(|a| a.name() == "relid"));
    ids.filter_map(|id| links.iter().find(|link| link.id == id.value()))
        .map(|link| (link.part.clone(), why))
        .collect()
}

/// The fills and backgrounds of an OpenDocument file, the pictures of its masters and of its notes.
fn open_document<R: Read + Seek>(
    zip: &mut ZipArchive<R>,
    format: Format,
) -> doctwill_core::Result<Vec<Unread>> {
    let texts = ["content.xml", "styles.xml"].map(|part| tree::text(zip, part).unwrap_or_default());
    let trees: Vec<_> = texts
        .iter()
        .filter_map(|xml| tree::parse(xml).ok())
        .collect();
    let all = || trees.iter().flat_map(|tree| tree.descendants());
    let own = |node: Node<'_, '_>, key: &str| {
        let found = node.attributes().find(|a| a.name() == key);
        found.map(|a| a.value().to_owned())
    };
    let is = |node: &Node<'_, '_>, name: &str| node.tag_name().name() == name;
    // A style names a fill, and the fill names the picture.
    let fills: HashMap<_, _> = all()
        .filter(|n| is(n, "fill-image"))
        .filter_map(|n| own(n, "name").zip(own(n, "href")))
        .collect();
    let used: HashSet<_> = all()
        .filter(|n| is(n, "page"))
        .filter_map(|n| own(n, "master-page-name"))
        .collect();
    let mut found = Vec::new();
    for node in all() {
        let within = |names: &[&str]| {
            let mut around = node.ancestors().skip(1);
            around.any(|n| names.contains(&n.tag_name().name()))
        };
        let (picture, why) = match node.tag_name().name() {
            // A style that somebody gave a name may be one that nothing uses.
            "graphic-properties" | "drawing-page-properties"
                if own(node, "fill").as_deref() == Some("bitmap")
                    && within(&["automatic-styles"]) =>
            {
                let picture = own(node, "fill-image-name").and_then(|name| fills.get(&name));
                let page = is(&node, "drawing-page-properties");
                (
                    picture.cloned(),
                    if page { BACKGROUND } else { FILLS_SHAPE },
                )
            }
            "background-image" if within(&["automatic-styles"]) => {
                let cell = within(&["table-cell-properties"]);
                (
                    own(node, "href"),
                    if cell { FILLS_CELL } else { BACKGROUND },
                )
            }
            "image" if within(&["notes"]) => (own(node, "href"), NOTES),
            "image" if within(&["master-page"]) => {
                let master = node.ancestors().find(|n| is(n, "master-page"));
                let name = master.and_then(|n| own(n, "name")).unwrap_or_default();
                if format == Format::Odp && !used.contains(&name) {
                    continue;
                }
                let why = if format == Format::Odp {
                    MASTER
                } else {
                    MARGIN
                };
                (own(node, "href"), why)
            }
            _ => continue,
        };
        let part = picture.filter(|name| !name.contains(':') && !name.starts_with('/'));
        found.extend(
            part.and_then(|name| relative("content.xml", &name))
                .map(|part| Unread {
                    picture: Some(part),
                    source: Source::Document,
                    why: why.to_owned(),
                }),
        );
    }
    Ok(found)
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
            "bg" | "background" => why = Some(BACKGROUND),
            "tcPr" => why = Some(FILLS_CELL),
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
