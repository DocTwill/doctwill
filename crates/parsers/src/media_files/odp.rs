//! OpenDocument presentation plug-ins and transition/animation sounds.
use super::{Inventory, Package, Place, Target};
use crate::odf::{Styles, attr, tag};
use crate::tree;
use doctwill_core::{Limits, Source};

impl Inventory {
    pub fn odp(&mut self, zip: &mut Package<'_>, limits: &Limits, xml: &str, common: &str) {
        if !["plugin", "sound", "audio", "video"]
            .iter()
            .any(|word| xml.contains(word))
        {
            return;
        }
        let Ok(doc) = tree::parse(xml) else { return };
        let shared = tree::parse(common).ok();
        let styles = Styles::new(
            doc.root_element(),
            shared.as_ref().map(|d| d.root_element()),
        );
        let Some(body) = doc.descendants().find(|n| tag(*n) == "presentation") else {
            return;
        };
        let pages = body.children().filter(|n| tag(*n) == "page");
        for (index, page) in pages.enumerate() {
            let invisible =
                attr(page, "visibility") == Some("hidden") || styles.hides("drawing-page", page);
            for node in page.descendants() {
                let kind = match tag(node) {
                    "sound" | "audio" => "audio",
                    "video" => "video",
                    "plugin" => match attr(node, "mime-type")
                        .unwrap_or_default()
                        .split('/')
                        .next()
                    {
                        Some("audio") => "audio",
                        Some("video") => "video",
                        _ => "media",
                    },
                    _ => continue,
                };
                let mut hidden = invisible;
                let mut shape = None;
                for (depth, parent) in node.ancestors().enumerate() {
                    if depth > crate::visibility::NESTING {
                        hidden = true;
                        break;
                    }
                    if tag(parent) == "frame" && shape.is_none() {
                        shape = attr(parent, "id")
                            .or_else(|| attr(parent, "name"))
                            .filter(|v| v.len() <= 256);
                    }
                    hidden |=
                        styles.gone(parent) || matches!(tag(parent), "notes" | "tracked-changes");
                    if parent == page {
                        break;
                    }
                }
                let target = if let Some(name) = attr(node, "href").filter(|s| !s.is_empty()) {
                    let name = name.trim_start_matches("./");
                    if name.len() > 4096
                        || name.contains([':', '\\'])
                        || name.starts_with('/')
                        || name.split('/').any(|s| s == "..")
                        || zip.index_for_name(name).is_none()
                    {
                        Target::Link
                    } else {
                        Target::Part(name)
                    }
                } else if let Some(data) = node
                    .children()
                    .find(|n| tag(*n) == "binary-data")
                    .and_then(|n| n.text())
                {
                    Target::Inline(data)
                } else {
                    Target::Missing
                };
                let source = Source::Slide { slide: index + 1 };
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
}
