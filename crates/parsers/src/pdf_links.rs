//! The web addresses to which the pages of a document lead.
use super::super::pdf_upright::page_tree;
use super::compose::Links;
use doctwill_pdf::{PdfDocument, object::Object};
use regex::Regex;
use std::borrow::Cow;
use std::collections::HashSet;
use std::sync::LazyLock;

/// A link of Markdown: its words and its address.
static LINK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[([^\[\]\n]*)\]\(([^()\s]+)\)").unwrap());

/// The annotations of all pages, from one walk through the page tree. The
/// library walks through it again for every page.
pub(super) struct Annotations(Vec<Option<Object>>);

impl Annotations {
    pub fn of(pdf: &PdfDocument) -> Self {
        let (mut seen, mut pages) = (HashSet::new(), Vec::new());
        let mut stack: Vec<_> = page_tree(pdf).into_iter().collect();
        while let Some(id) = stack.pop() {
            if !seen.insert(id) {
                continue;
            }
            let Ok(node) = pdf.load_object(id) else {
                continue;
            };
            let entry = |key| node.as_dict()?.get(key);
            match entry("Type").and_then(Object::as_name) {
                Some("Page") => pages.push(entry("Annots").cloned()),
                Some("Pages") => {
                    let kids = entry("Kids").and_then(Object::as_array);
                    let kids = kids.into_iter().flatten().rev();
                    stack.extend(kids.filter_map(Object::as_reference));
                }
                _ => (),
            }
        }
        Self(pages)
    }

    /// Web addresses of the link annotations, with the area they cover.
    pub fn links(&self, pdf: &PdfDocument, page: usize) -> Links {
        let mut links = Links::default();
        let list = self.0.get(page).and_then(Option::as_ref);
        for (area, address) in list.map_or_else(Vec::new, |list| pdf.web_links(list)) {
            let address = address.replace(' ', "%20").replace('(', "%28");
            links.add(area, address.replace(')', "%29"));
        }
        links
    }
}

/// A reading as the page shows it: its links without their addresses.
pub fn shown(md: &str) -> Cow<'_, str> {
    if md.contains("](") {
        LINK.replace_all(md, "$1")
    } else {
        Cow::Borrowed(md)
    }
}

/// A reading without the addresses of its links, and these addresses.
pub(super) fn apart(md: &str) -> (Cow<'_, str>, HashSet<&str>) {
    if !md.contains("](") {
        return (Cow::Borrowed(md), HashSet::new());
    }
    let addresses = LINK.captures_iter(md).filter_map(|m| m.get(2));
    let addresses = addresses.map(|address| address.as_str()).collect();
    (shown(md), addresses)
}

/// One link for the words of a phrase that lead to one address. A file gives
/// each line of a phrase its own link area, and each line becomes a link of
/// its own: "[Knowlton, N., 1998. New dates](u) [and new rates](u)". Links
/// side by side, with at most a space or a line break between them, become
/// one; a link without words adds none.
pub(super) fn joined(md: &str) -> Option<String> {
    // One link alone has none beside it.
    md.match_indices("](").nth(1)?;
    let mut out = String::new();
    // The end of the last link, its address, and whether it has no words.
    let (mut at, mut last): (usize, Option<(usize, &str, bool)>) = (0, None);
    let mut merged = false;
    for m in LINK.captures_iter(md) {
        let (Some(all), Some(words), Some(target)) = (m.get(0), m.get(1), m.get(2)) else {
            continue;
        };
        // A picture shows its own text.
        if md[..all.start()].ends_with('!') {
            continue;
        }
        let between = &md[at..all.start()];
        let bare = words.as_str().is_empty();
        let beside = last.filter(|&(end, address, _)| {
            end == at
                && address == target.as_str()
                && between.trim().is_empty()
                && !between.contains("\n\n")
        });
        if let Some((.., empty)) = beside {
            // Reopen the last link: "](address)" is the end of the text so far.
            out.truncate(out.len() - target.len() - 3);
            if !between.is_empty() && !empty && !bare {
                out.push(' ');
            }
            out.push_str(words.as_str());
            out.push_str(&md[words.end()..all.end()]);
            merged = true;
            last = Some((all.end(), target.as_str(), empty && bare));
        } else {
            out.push_str(&md[at..all.end()]);
            last = Some((all.end(), target.as_str(), bare));
        }
        at = all.end();
    }
    out.push_str(&md[at..]);
    merged.then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pdf_update::{Update, sample::encrypted};
    use doctwill_pdf::{encryption::Algorithm, geometry::Rect, object::ObjectRef};

    fn entries<const N: usize>(entries: [(&str, Object); N]) -> Object {
        Object::Dictionary(entries.map(|(key, value)| (key.to_owned(), value)).into())
    }

    #[test]
    fn the_lines_of_one_link_are_one_link() {
        let md = "See [Knowlton, N., 1998. New dates](https://x.org/52) [and rates](https://x.org/52)\n[2257](https://x.org/52). [Kühnert](https://x.org/53) [et al.](https://x.org/53)";
        assert_eq!(
            joined(md).as_deref(),
            Some(
                "See [Knowlton, N., 1998. New dates and rates 2257](https://x.org/52). [Kühnert et al.](https://x.org/53)"
            )
        );
        // Other addresses, words between them, a paragraph between them, or a
        // picture stay as they are.
        for md in [
            "[a](https://x.org/1) [b](https://x.org/2)",
            "[a](https://x.org/1) and [b](https://x.org/1)",
            "[a](https://x.org/1)\n\n[b](https://x.org/1)",
            "![a](https://x.org/1) [b](https://x.org/1)",
            "[a] (https://x.org/1) [b](https://x.org/1)",
            "no links at all",
            "",
        ] {
            assert_eq!(joined(md), None, "{md}");
        }
        // A picture in between ends the run.
        assert_eq!(
            joined("[a](u) ![p](u) [b](u) [c](u)").as_deref(),
            Some("[a](u) ![p](u) [b c](u)")
        );
        // Pieces of one word stay one word: the writer keeps the space at the
        // end of a run outside its link, so nothing between links is no space.
        assert_eq!(
            joined("[et al](u)[., 2013. Ecology](u)").as_deref(),
            Some("[et al., 2013. Ecology](u)")
        );
        // A link without words goes into the one beside it.
        assert_eq!(
            joined("**Email**[](m)[info@x.org](m) [](u)[x.org](u)[](u)").as_deref(),
            Some("**Email**[info@x.org](m) [x.org](u)")
        );
        assert_eq!(
            joined("[New dates](u) [](u) [and rates](u)").as_deref(),
            Some("[New dates and rates](u)")
        );
    }

    /// Pages in a tree with several levels, a node that is there twice and one
    /// that is missing: the links are those of the page that the library finds.
    #[test]
    fn links_belong_to_the_page_that_the_library_finds() {
        let file = encrypted(Algorithm::Aes128, "", "", &[], &[]);
        let pdf = PdfDocument::from_bytes(file).unwrap();
        let mut update = Update::new(&pdf).unwrap();
        let name = |name: &str| Object::Name(name.into());
        let numbers = |sides: [i64; 4]| Object::Array(sides.map(Object::Integer).into());
        let mut pages = Vec::new();
        for page in 0..4 {
            let uri = Object::String(format!("https://example.org/{page} (a)").into_bytes());
            let action = entries([("S", name("URI")), ("URI", uri)]);
            let note = entries([
                ("Subtype", name("Link")),
                ("Rect", numbers([50 + page, 70, 10, 20])),
                ("A", Object::Reference(update.add(&action))),
            ]);
            let notes = Object::Array(vec![Object::Reference(update.add(&note))]);
            let notes = match page % 2 {
                0 => notes,
                _ => Object::Reference(update.add(&notes)),
            };
            let page = entries([("Type", name("Page")), ("Annots", notes)]);
            pages.push(Object::Reference(update.add(&page)));
        }
        let tree = page_tree(&pdf).unwrap();
        let inner = entries([
            ("Type", name("Pages")),
            ("Count", Object::Integer(2)),
            ("Kids", Object::Array(pages[1..3].to_vec())),
        ]);
        let gone = Object::Reference(ObjectRef::new(900, 0));
        let inner = Object::Reference(update.add(&inner));
        let kids = [&pages[0], &gone, &inner, &pages[0], &pages[3]].map(Object::clone);
        let root = entries([
            ("Type", name("Pages")),
            ("Count", Object::Integer(4)),
            ("Kids", Object::Array(kids.into())),
        ]);
        update.replace(tree, &root);
        let pdf = update.open(4).unwrap();
        let notes = Annotations::of(&pdf);
        for page in 0..5 {
            let mut known = Links::default();
            for note in pdf.get_annotations(page).unwrap_or_default() {
                let Some(doctwill_pdf::annotations::LinkAction::Uri(uri)) = note.action else {
                    panic!("page {page} has another kind of link");
                };
                let [x2, y2, x, y] = note.rect.unwrap().map(|side| side as f32);
                let (width, height) = (x2 - x, y2 - y);
                let uri = uri.replace(" (a)", "%20%28a%29");
                known.add(
                    Rect {
                        x,
                        y,
                        width,
                        height,
                    },
                    uri,
                );
            }
            assert_eq!(notes.links(&pdf, page), known, "page {page}");
            assert_eq!(known == Links::default(), page == 4, "page {page}");
        }
    }
}
