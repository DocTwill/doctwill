//! DrawingML (ECMA-376) and the Office 2010 media extension. r:link
//! names a relationship, which may itself point inside the package.
use super::{Inventory, Package, Place, Target};
use crate::{
    sheet_media::{attribute, corner, moves_with_cells, relative},
    tree,
    visibility::{self, Hidden},
};
use doctwill_core::{Limits, Source};
use std::collections::{HashMap, HashSet};

/// The elements that name a sound or a film.
pub(crate) const MEDIA: [&str; 7] = [
    "videoFile",
    "quickTimeFile",
    "audioFile",
    "wavAudioFile",
    "media",
    "snd",
    "sndTgt",
];

/// Whether one of these words stands in a text.
pub(crate) fn names(xml: &str, words: &[&str]) -> bool {
    let xml = xml.as_bytes();
    let found = |word: &&str| memchr::memmem::find(xml, word.as_bytes()).is_some();
    words.iter().any(found)
}

/// Whether a slide names a sound or a film that [`Inventory::slide`] takes down.
pub(crate) fn plays(zip: &mut Package<'_>, name: &str, xml: &str) -> bool {
    links(zip, name).is_some() && names(xml, &MEDIA)
}

fn slides(zip: &mut Package<'_>) -> Option<HashMap<String, usize>> {
    // Slide filenames need not be numeric and numbering changes on reorder.
    let part = "ppt/presentation.xml";
    let xml = tree::text(zip, part).ok()?;
    let doc = tree::parse(&xml).ok()?;
    let links = crate::sheet_media::links(zip, part, "slide").ok()?;
    let ordered = doc
        .descendants()
        .find(|n| n.tag_name().name() == "sldIdLst")?;
    let mut numbers = HashMap::new();
    for (index, s) in ordered
        .children()
        .filter(|n| n.tag_name().name() == "sldId")
        .enumerate()
    {
        let id = crate::office::names::relationship(s, "id")?;
        let target = links.get(id)?;
        if target.len() <= 4096 {
            numbers.insert(target.clone(), index + 1);
        }
    }
    Some(numbers)
}

struct Link {
    name: String,
    external: bool,
    kind: &'static str,
}

fn links(zip: &mut Package<'_>, owner: &str) -> Option<HashMap<String, Link>> {
    let (parent, name) = owner.rsplit_once('/')?;
    let xml = tree::text(zip, &format!("{parent}/_rels/{name}.rels")).ok()?;
    if !names(&xml, &["/video", "/audio", "/media"]) {
        return None;
    }
    // Pictures stand in a folder with the name of one of these types. The type itself ends with it.
    let ends = |word: &&str| {
        let mut found = memchr::memmem::find_iter(xml.as_bytes(), word.as_bytes());
        found.any(|at| matches!(xml.as_bytes().get(at + word.len()), Some(b'"' | b'\'')))
    };
    if !["video", "audio", "media"].iter().any(ends) && !xml.contains('&') {
        return None;
    }
    let tree = tree::parse(&xml).ok()?;
    let mut result = HashMap::new();
    for n in tree
        .descendants()
        .filter(|n| n.tag_name().name() == "Relationship")
    {
        let kind = match n.attribute("Type").and_then(|t| t.rsplit('/').next()) {
            Some("audio") => "audio",
            Some("video") => "video",
            Some("media") => "media",
            _ => continue,
        };
        let (Some(id), Some(target)) = (n.attribute("Id"), n.attribute("Target")) else {
            continue;
        };
        // Bound repeated copies of a long name. An external target, even
        // one spelled like a local part, must not be opened.
        if target.len() > 4096 || id.len() > 4096 {
            continue;
        }
        let external = !matches!(n.attribute("TargetMode"), None | Some("Internal"))
            || target.contains([':', '\\'])
            || target.starts_with("//");
        let name = if external {
            target.to_owned()
        } else {
            let Some(name) = relative(owner, target) else {
                continue;
            };
            name
        };
        result.insert(
            id.to_owned(),
            Link {
                name,
                external,
                kind,
            },
        );
    }
    Some(result)
}

enum Owner<'a> {
    Slide(usize),
    Word(&'a [(std::ops::Range<usize>, String)], Option<Source>),
    Sheet(&'a str, &'a Hidden),
}

impl Inventory {
    pub fn slide(&mut self, zip: &mut Package<'_>, limits: &Limits, name: &str, xml: &str) {
        let Some(links) = links(zip, name).filter(|_| names(xml, &MEDIA)) else {
            return;
        };
        let numbers = self
            .slides
            .get_or_insert_with(|| slides(zip).unwrap_or_default());
        if let Some(&number) = numbers.get(name) {
            self.drawing(zip, limits, &links, xml, Owner::Slide(number));
        }
    }

    pub fn word(
        &mut self,
        zip: &mut Package<'_>,
        limits: &Limits,
        name: &str,
        xml: &str,
        source: Option<Source>,
    ) {
        if let Some(links) = links(zip, name).filter(|_| names(xml, &MEDIA)) {
            let cuts = crate::word_pictures::hidden_media(zip, xml);
            self.drawing(zip, limits, &links, xml, Owner::Word(&cuts, source));
        }
    }

    pub fn sheet(
        &mut self,
        zip: &mut Package<'_>,
        limits: &Limits,
        part: &str,
        xml: &str,
        name: &str,
        sheet: &Hidden,
    ) {
        if let Some(links) = links(zip, part).filter(|_| names(xml, &MEDIA)) {
            self.drawing(zip, limits, &links, xml, Owner::Sheet(name, sheet));
        }
    }

    fn drawing(
        &mut self,
        zip: &mut Package<'_>,
        limits: &Limits,
        links: &HashMap<String, Link>,
        xml: &str,
        owner: Owner<'_>,
    ) {
        let Ok(doc) = tree::parse(xml) else { return };
        let root = doc.root_element();
        let hidden_slide = root
            .attribute("show")
            .is_some_and(|v| visibility::truth(v) != Some(true));
        let folds = if let Owner::Sheet(_, sheet) = owner {
            Some(sheet.folds_of_pictures())
        } else {
            None
        };
        let mut seen = HashSet::new();
        let mut element = 0;
        for node in doc.descendants() {
            let kind = match node.tag_name().name() {
                "p" => {
                    element += 1;
                    continue;
                }
                "videoFile" | "quickTimeFile" => "video",
                "audioFile" | "wavAudioFile" | "snd" | "sndTgt" => "audio",
                "media" => "media",
                _ => continue,
            };
            let Some(id) = attribute(node, "embed").or_else(|| attribute(node, "link")) else {
                continue;
            };
            let Some(link) = links.get(id) else { continue };
            let around = || node.ancestors().take(visibility::NESTING);
            if around().any(|a| matches!(a.tag_name().name(), "del" | "moveFrom" | "Fallback")) {
                continue;
            }
            let shape = around().find(|a| {
                matches!(
                    a.tag_name().name(),
                    "sp" | "pic" | "graphicFrame" | "drawing" | "cxnSp" | "object"
                )
            });
            // One shape often contains both the legacy videoFile relationship
            // and p14:media. Two shapes using the same part are two placements.
            if !seen.insert((
                shape.unwrap_or(node).id(),
                link.external,
                link.name.as_str(),
            )) {
                continue;
            }
            if self.items.len() >= limits.max_entries {
                self.over += 1;
                continue;
            }
            let label = shape
                .and_then(|s| {
                    s.children()
                        .take(16)
                        .find(|n| n.tag_name().name().starts_with("nv"))
                })
                .and_then(|nv| {
                    nv.children()
                        .take(16)
                        .find(|n| n.tag_name().name() == "cNvPr")
                })
                .or_else(|| {
                    around()
                        .find(|a| matches!(a.tag_name().name(), "inline" | "anchor"))
                        .and_then(|a| {
                            a.children()
                                .take(16)
                                .find(|n| n.tag_name().name() == "docPr")
                        })
                });
            let mut hidden = visibility::hides(node)
                || label
                    .and_then(|n| n.attribute("hidden"))
                    .is_some_and(visibility::flagged);
            let shape = label
                .and_then(|s| s.attribute("id"))
                .filter(|v| v.len() <= 256);
            let source = match owner {
                Owner::Slide(slide) => {
                    hidden |= hidden_slide;
                    Source::Slide { slide }
                }
                Owner::Word(cuts, ref margin) => {
                    let pos = node.range().start;
                    let index = cuts.partition_point(|(range, _)| range.end <= pos);
                    hidden |= cuts
                        .get(index)
                        .is_some_and(|(range, _)| range.contains(&pos));
                    margin.clone().unwrap_or(Source::Element {
                        element: element.max(1),
                    })
                }
                Owner::Sheet(name, _) => {
                    let Some(anchor) = around().find(|a| a.tag_name().name().ends_with("Anchor"))
                    else {
                        continue;
                    };
                    hidden |= folds
                        .as_ref()
                        .is_some_and(|f| f.hide(moves_with_cells(anchor)));
                    if name.len() > 1024 {
                        continue;
                    }
                    match corner(anchor, "from") {
                        Some((r, c)) => Source::Cell {
                            sheet: name.into(),
                            row: r as usize + 1,
                            column: c as usize + 1,
                        },
                        None => Source::Sheet {
                            sheet: name.into(),
                            row: None,
                        },
                    }
                }
            };
            let kind = if kind == "media" { link.kind } else { kind };
            let target = if link.external {
                Target::Link
            } else {
                Target::Part(&link.name)
            };
            self.add(
                zip,
                limits,
                Place {
                    source,
                    shape,
                    kind,
                    hidden,
                },
                target,
            );
        }
    }
}
