//! Preserve local identifiers that have no equivalent in the rendered Markdown.
//! Positions index the original Document.blocks, before table coalescing.
use super::Node;
use doctwill_core::{Builder, Kind, Result};
use regex::Regex;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
};

const MAX_ID: usize = 512;

#[derive(Default)]
pub(super) struct Xml {
    anchors: BTreeMap<String, Option<usize>>,
    mentions: Vec<(usize, String, String)>,
    enabled: bool,
    remaining: usize,
}

impl Xml {
    pub(super) fn new(text: &str, limit: usize) -> Self {
        Self {
            enabled: text.contains("rid")
                || text.contains("href")
                || text.contains("linkend")
                || text.contains("target"),
            remaining: limit.saturating_mul(8).min(100_000),
            ..Self::default()
        }
    }

    // Call once for each rendered XML subtree. Inline descendants share the
    // position of their containing paragraph rather than a guessed text match.
    pub(super) fn visit(
        &mut self,
        node: crate::tree::Node,
        index: usize,
        inline: bool,
    ) -> Result<()> {
        if !self.enabled {
            return Ok(());
        }
        for el in node
            .descendants()
            .take_while(|n| inline || *n == node)
            .filter(|n| n.is_element())
        {
            for a in el.attributes() {
                let raw = a.value().trim();
                if raw.is_empty() || raw.len() > MAX_ID {
                    continue;
                }
                let name = a.name();
                if !matches!(name, "id" | "eId" | "href" | "rid" | "linkend" | "target") {
                    continue;
                }
                if self.remaining == 0 {
                    self.enabled = false;
                    return Ok(());
                }
                self.remaining -= 1;
                let hidden = el.ancestors().any(|n| {
                    n.is_element()
                        && (Node::Xml(n).hidden()
                            || matches!(n.tag_name().name(), "pre" | "code")
                            || n.attribute(("http://www.w3.org/XML/1998/namespace", "base"))
                                .is_some())
                });
                if matches!(name, "id" | "eId") {
                    self.anchors
                        .entry(raw.to_owned())
                        .and_modify(|v| *v = None)
                        .or_insert((!hidden).then_some(index));
                    continue;
                }
                if hidden
                    || !matches!(
                        el.tag_name().name(),
                        "xref" | "ref" | "a" | "link" | "ptr" | "cross-ref"
                    )
                {
                    continue;
                }
                if el
                    .attributes()
                    .any(|v| matches!(v.name(), "target" | "href") && !v.value().starts_with('#'))
                {
                    continue;
                }
                let id = match name {
                    "href" | "target" => raw.strip_prefix('#').unwrap_or(""),
                    _ => raw,
                };
                if id.is_empty() {
                    continue;
                }
                let label = Node::Xml(el).value(&mut vec![])?;
                if label.is_empty() || label.len() > MAX_ID {
                    continue;
                }
                for key in id.split_whitespace() {
                    if self.remaining == 0 {
                        self.enabled = false;
                        return Ok(());
                    }
                    self.remaining -= 1;
                    self.mentions.push((index, key.to_owned(), label.clone()));
                }
            }
        }
        Ok(())
    }

    pub(super) fn finish(mut self, out: &mut Builder, root: crate::tree::Node) {
        if !self.enabled || self.mentions.is_empty() {
            return;
        }
        // Empty or omitted elements can still duplicate a rendered ID.
        let mut seen = BTreeSet::new();
        for n in root.descendants().filter(|n| n.is_element()) {
            for a in n.attributes().filter(|a| matches!(a.name(), "id" | "eId")) {
                let id = a.value().trim();
                if let Some(target) = self.anchors.get_mut(id)
                    && !seen.insert(id)
                {
                    *target = None;
                }
            }
        }
        let links: Vec<_> = self
            .mentions
            .into_iter()
            .filter_map(|(src, id, mention)| {
                let dst = (*self.anchors.get(&id)?)?;
                (src != dst && dst < out.doc.blocks.len()).then_some((src, dst, id, mention))
            })
            .collect();
        if !links.is_empty() {
            out.field("internal_references", serde_json::json!(links))
        }
    }
}

// The HTML renderer retains hrefs but strips ids. A destination must match
// exactly one emitted block of the same kind. Never resolve by proximity.
#[derive(Default)]
pub(super) struct Html {
    ids: BTreeMap<String, Option<(bool, String)>>,
    hrefs: BTreeSet<String>,
    blocked: BTreeSet<String>,
    base: bool,
}

fn is_heading(tag: &str) -> bool {
    matches!(tag, "h1" | "h2" | "h3" | "h4" | "h5" | "h6")
}

impl Html {
    pub(super) fn visit(&mut self, el: &htmd::node::Node, limit: usize) -> Result<()> {
        if self.base {
            return Ok(());
        }
        let Some(tag) = el.tag_name() else {
            return Ok(());
        };
        if tag == "base" && el.attr("href").is_some()
            || self.ids.len() + self.hrefs.len() + self.blocked.len()
                >= limit.saturating_mul(8).min(100_000)
        {
            self.base = true;
            return Ok(());
        }
        let id = el
            .attr("id")
            .or_else(|| (tag == "a").then(|| el.attr("name")).flatten());
        let href = el.attr("href");
        if id.is_none() && href.is_none() {
            return Ok(());
        }
        let hidden = std::iter::successors(Some(el.clone()), |n| n.parent())
            .any(|n| matches!(n.tag_name(), Some("pre" | "code")) || Node::Html(n).hidden());
        if tag == "a"
            && let Some(key) = href.as_deref().and_then(|v| v.strip_prefix('#'))
            && !key.is_empty()
            && key.len() <= MAX_ID
        {
            if hidden {
                self.blocked.insert(key.to_owned());
            } else {
                self.hrefs.insert(key.to_owned());
            }
        }
        let Some(key) = id.filter(|s| !s.is_empty() && s.len() <= MAX_ID) else {
            return Ok(());
        };
        // Section IDs often live on the wrapper around a linked heading.
        // Only the first child can supply the wrapper's display label.
        let element = Node::Html(el.clone());
        let direct = if matches!(tag, "section" | "article" | "div") {
            element
                .children()
                .find(|child| !child.tag().is_empty())
                .filter(|child| is_heading(child.tag()))
        } else if is_heading(tag)
            || matches!(tag, "p" | "li" | "figcaption" | "a" | "span" | "caption")
        {
            Some(element)
        } else {
            None
        };
        let entry = if !hidden
            && let Some(label) = direct
            && !label.hidden()
        {
            let value = label.value(&mut vec![])?;
            (!value.is_empty() && value.len() <= 4096).then_some((is_heading(label.tag()), value))
        } else {
            None
        };
        self.ids
            .entry(key.to_string())
            .and_modify(|v| *v = None)
            .or_insert(entry);
        Ok(())
    }

    pub(super) fn finish(self, out: &mut Builder) {
        if self.base || self.hrefs.is_empty() || self.ids.is_empty() {
            return;
        }
        let mut blocks = BTreeMap::new();
        for (i, b) in out.doc.blocks.iter().enumerate() {
            if !matches!(b.kind, Kind::Heading | Kind::Text) || b.end - b.start > 4096 {
                continue;
            }
            let text = out.doc.block_text(b).unwrap_or_default();
            let heading = b.kind == Kind::Heading;
            let value = if heading {
                text.trim_start_matches('#')
            } else {
                text
            };
            // Compare author-visible text after links were rendered. This
            // normalization is used only for equality, never for output.
            static LINK: LazyLock<Regex> =
                LazyLock::new(|| Regex::new(r"\[([^\]\n]*)\]\([^\)\n]*\)").unwrap());
            let visible = LINK.replace_all(value, "$1").replace("\\.", ".");
            let key = (
                heading,
                visible.split_whitespace().collect::<Vec<_>>().join(" "),
            );
            blocks
                .entry(key)
                .and_modify(|v| *v = None)
                .or_insert(Some(i));
        }
        let targets: BTreeMap<_, _> = self
            .ids
            .into_iter()
            .filter_map(|(id, item)| Some((id, (*blocks.get(&item?)?)?)))
            .collect();
        let hrefs: Vec<_> = self.hrefs.difference(&self.blocked).collect();
        if !targets.is_empty() && !hrefs.is_empty() {
            out.field(
                "internal_anchors",
                serde_json::json!({"ids":targets,"fragments":hrefs}),
            );
        }
    }
}
