//! Slides without text, and Word documents whose body has none.
//! Active headers and footers of Word documents are read with their sections.
use super::{joined::View, render, text::Writer};
use crate::tree::Node;
use crate::visibility::{flagged, truth};
use crate::{
    services::Session,
    without_text::{Shows, WithoutText, described, only_pictures, silent},
};
use doctwill_core::{Builder, Result, Source};
use office_oxide::ir::{Element, HeaderFooter, Section};
use std::collections::HashMap;
use std::io::{Read, Seek};
use zip::ZipArchive;

/// What the text of the document leaves out.
#[derive(Default)]
pub(super) struct Silent {
    slides: WithoutText,
    hidden: Vec<usize>,
    margins: Vec<HeaderFooter>,
    pictures: bool,
}

impl Silent {
    /// Look at a section before its elements are written.
    pub(super) fn note(&mut self, section: &mut Section, number: usize, slides: bool) -> Shows {
        if section.hidden {
            self.hidden.push(number);
        }
        if !slides {
            let parts = [
                section.header.take(),
                section.first_page_header.take(),
                section.even_page_header.take(),
                section.footer.take(),
                section.first_page_footer.take(),
                section.even_page_footer.take(),
            ];
            for part in parts.into_iter().flatten() {
                if !self.margins.contains(&part) {
                    self.margins.push(part);
                }
            }
        }
        let pictures = pictures(&section.elements);
        self.pictures |= pictures;
        if pictures {
            Shows::Pictures
        } else if section.speaker_notes.is_some() {
            Shows::Notes
        } else {
            Shows::NoPicture
        }
    }

    pub(super) fn slide(&mut self, number: usize, shows: Shows) {
        self.slides.add(number, shows);
    }

    /// A slide whose shapes hold no picture can still show one, behind them:
    /// see [`backdrops`]. Only decks with such slides open their layouts.
    pub(super) fn backdrops(&mut self, package: View<'_>) {
        let wanted = self.slides.of(Shows::NoPicture).to_vec();
        if wanted.is_empty() {
            return;
        }
        let Ok(mut zip) = ZipArchive::new(package) else {
            return;
        };
        let shown = backdrops(&mut zip, &wanted);
        self.slides
            .recount(&shown, Shows::NoPicture, Shows::Pictures);
    }

    pub(super) fn report(
        self,
        out: &mut Builder,
        session: &mut Session,
        writer: &mut Writer,
        slides: bool,
    ) -> Result<()> {
        let ocr = !session.ocr();
        if slides {
            self.slides.report(out, "in", "slide", ocr);
            if silent(&out.doc.content) && !self.hidden.is_empty() {
                let n = self.hidden.len();
                out.warn(format!(
                    "{n} hidden slide{} not read.",
                    if n > 1 { "s were" } else { " was" }
                ));
            }
            return Ok(());
        }
        // The headers and footers of a Word document are read with its sections.
        let doc = &out.doc;
        let text = |b| doc.block_text(b).unwrap_or_default();
        let body = (doc.blocks.iter())
            .filter(|b| !matches!(b.source, Source::Header { .. } | Source::Footer { .. }));
        if !body.clone().all(|b| silent(text(b))) {
            // What somebody wrote about a picture shows on no page.
            if self.pictures && described(body.map(text), &writer.said) {
                let whole = described(doc.blocks.iter().map(text), &writer.said);
                only_pictures(out, !whole, ocr);
            }
            return Ok(());
        }
        // A letterhead or a form can keep all of its text in the margins.
        for part in self.margins {
            for element in part.content {
                render(out, session, writer, element, Source::Document)?;
            }
        }
        let whole = silent(&out.doc.content);
        if self.pictures {
            only_pictures(out, !whole, ocr);
        } else if !whole {
            out.warn("The body of the document has no text, only its headers and footers.".into());
        }
        Ok(())
    }
}

// The tree can be deep, so it is walked with a list instead of recursion.
fn pictures(elements: &[Element]) -> bool {
    let mut open = vec![elements];
    while let Some(elements) = open.pop() {
        for element in elements {
            match element {
                Element::Image(_) => return true,
                Element::TextBox(frame) => open.push(&frame.content),
                Element::Table(table) => open.extend(
                    table
                        .rows
                        .iter()
                        .flat_map(|row| row.cells.iter().map(|cell| cell.content.as_slice())),
                ),
                Element::List(list) => open.extend(list.items.iter().map(|i| i.content.as_slice())),
                _ => (),
            }
        }
    }
    false
}

/// What a slide, layout or master shows by itself.
#[derive(Clone)]
struct Look {
    /// Its own background, if it has one (`cSld/bg`); else it inherits one.
    background: Option<Background>,
    /// A picture, or a shape filled with one, that shows (see [`shows_picture`]).
    pictures: bool,
    /// `showMasterSp`: whether the shapes of the parts above show on it.
    above: bool,
    /// The part it inherits from: a slide's layout, a layout's master, a master's theme.
    next: Option<String>,
}

#[derive(Clone, Copy)]
enum Background {
    Picture,
    /// A style of the theme (`bgRef idx`).
    Theme(usize),
    Other,
}

/// Of the slides `wanted` (numbers in the order of the presentation), those
/// that show a picture which is no shape of their own: a background picture,
/// of the slide or of the layout or master it inherits its background from,
/// and the pictures placed on its layout and master, which show unless the
/// slide or the layout says `showMasterSp="0"` (ISO/IEC 29500-1 §19.3.1.1,
/// §19.3.1.38). A placeholder of a layout or a master only prompts for
/// content: it shows nothing on a slide. What cannot be read shows nothing.
fn backdrops<R: Read + Seek>(zip: &mut ZipArchive<R>, wanted: &[usize]) -> Vec<usize> {
    let mut found = Vec::new();
    let Some((_, order)) = slide_parts(zip) else {
        return found;
    };
    let mut looked = HashMap::new();
    for &number in wanted {
        let Some(part) = number.checked_sub(1).and_then(|i| order.get(i)) else {
            continue;
        };
        let Some(slide) = look(zip, &mut looked, part, true) else {
            continue;
        };
        let layout = slide
            .next
            .as_deref()
            .and_then(|p| look(zip, &mut looked, p, false));
        let master = layout
            .as_ref()
            .and_then(|l| l.next.as_deref())
            .and_then(|p| look(zip, &mut looked, p, false));
        let parts = [Some(&slide), layout.as_ref(), master.as_ref()];
        let background = parts.iter().flatten().find_map(|look| look.background);
        let theme = master.as_ref().and_then(|m| m.next.as_deref());
        let backdrop = match background {
            Some(Background::Picture) => true,
            Some(Background::Theme(idx)) => theme.is_some_and(|t| theme_picture(zip, t, idx)),
            _ => false,
        };
        let layout_shows = slide.above && layout.as_ref().is_some_and(|l| l.pictures);
        let master_shows = slide.above
            && layout.as_ref().is_some_and(|l| l.above)
            && master.as_ref().is_some_and(|m| m.pictures);
        if backdrop || slide.pictures || layout_shows || master_shows {
            found.push(number);
        }
    }
    found
}

/// The number of the first slide, and the slide parts in the order of the presentation.
pub(super) fn slide_parts<R: Read + Seek>(zip: &mut ZipArchive<R>) -> Option<(u32, Vec<String>)> {
    const END: &str = "</p:sldIdLst>";
    let part = "ppt/presentation.xml";
    let links = crate::sheet_media::links(zip, part, "slide").ok()?;
    let xml = crate::tree::text(zip, part).ok()?;
    let read = |xml: &str| {
        let doc = crate::tree::parse(xml).ok()?;
        let first = doc.root_element().attribute("firstSlideNum");
        let first = first.and_then(|first| first.parse().ok());
        let list = doc
            .descendants()
            .find(|n| n.tag_name().name() == "sldIdLst")?;
        let ids = list.children().filter(|n| n.tag_name().name() == "sldId");
        let parts = ids.map(|n| {
            let id = crate::office::names::relationship(n, "id")?;
            links.get(id).cloned()
        });
        Some((first.unwrap_or(1), parts.collect::<Option<_>>()?))
    };
    // Most of the part are the styles of text that follow the list.
    let start = xml.find(END).map(|at| &xml[..at + END.len()]);
    let start = start.and_then(|start| read(&format!("{start}</p:presentation>")));
    start.or_else(|| read(&xml))
}

fn look<R: Read + Seek>(
    zip: &mut ZipArchive<R>,
    looked: &mut HashMap<String, Option<Look>>,
    part: &str,
    slide: bool,
) -> Option<Look> {
    if let Some(known) = looked.get(part) {
        return known.clone();
    }
    let found = read_look(zip, part, slide);
    looked.insert(part.to_owned(), found.clone());
    found
}

fn read_look<R: Read + Seek>(zip: &mut ZipArchive<R>, part: &str, slide: bool) -> Option<Look> {
    let xml = crate::tree::text(zip, part).ok()?;
    let doc = crate::tree::parse(&xml).ok()?;
    let root = doc.root_element();
    let common = child(root, "cSld")?;
    let background = child(common, "bg").map(|bg| {
        if bg.descendants().any(picture_link) {
            Background::Picture
        } else if let Some(idx) = child(bg, "bgRef").and_then(|r| r.attribute("idx")?.parse().ok())
        {
            Background::Theme(idx)
        } else {
            Background::Other
        }
    });
    let pictures = child(common, "spTree")
        .is_some_and(|tree| tree.descendants().any(|shape| shows_picture(shape, slide)));
    let above = root
        .attribute("showMasterSp")
        .is_none_or(|v| truth(v) != Some(false));
    let next = match root.tag_name().name() {
        "sld" => "slideLayout",
        "sldLayout" => "slideMaster",
        _ => "theme",
    };
    let next = crate::sheet_media::links(zip, part, next)
        .ok()?
        .into_values()
        .next();
    Some(Look {
        background,
        pictures,
        above,
        next,
    })
}

/// A picture, or a shape filled with one, that is not hidden, by itself or by
/// a group around it, and is not kept only for readers of older markup
/// (`mc:Fallback`). Outside a slide a placeholder shows nothing.
fn shows_picture(shape: Node<'_, '_>, slide: bool) -> bool {
    let fill = match shape.tag_name().name() {
        "pic" => child(shape, "blipFill"),
        "sp" => child(shape, "spPr").and_then(|p| child(p, "blipFill")),
        _ => None,
    };
    if !fill.is_some_and(|f| f.children().any(picture_link)) {
        return false;
    }
    let mut around = shape
        .ancestors()
        .take_while(|a| a.tag_name().name() != "spTree");
    let hidden = around.any(|a| {
        a.tag_name().name() == "Fallback"
            || non_visual(a)
                .and_then(|nv| child(nv, "cNvPr"))
                .and_then(|c| c.attribute("hidden"))
                .is_some_and(flagged)
    });
    let placeholder = !slide
        && non_visual(shape)
            .and_then(|nv| child(nv, "nvPr"))
            .is_some_and(|p| child(p, "ph").is_some());
    !hidden && !placeholder
}

/// A picture that refers to its bytes (`a:blip r:embed` or `r:link`).
fn picture_link(node: Node<'_, '_>) -> bool {
    node.tag_name().name() == "blip"
        && (crate::office::names::relationship(node, "embed").is_some()
            || crate::office::names::relationship(node, "link").is_some())
}

/// Whether the theme's fill style that a background refers to is a picture
/// (ISO/IEC 29500-1 §19.3.1.3: 1 to 999 count in the fill styles, from 1001
/// in the background fill styles).
fn theme_picture<R: Read + Seek>(zip: &mut ZipArchive<R>, theme: &str, idx: usize) -> bool {
    let (list, at) = match idx {
        1..=999 => ("fillStyleLst", idx - 1),
        1001.. => ("bgFillStyleLst", idx - 1001),
        _ => return false,
    };
    let Ok(xml) = crate::tree::text(zip, theme) else {
        return false;
    };
    let Ok(doc) = crate::tree::parse(&xml) else {
        return false;
    };
    doc.descendants()
        .find(|n| n.tag_name().name() == list)
        .and_then(|l| l.children().filter(Node::is_element).nth(at))
        .is_some_and(|fill| {
            fill.tag_name().name() == "blipFill" && fill.children().any(picture_link)
        })
}

fn child<'a, 'input>(node: Node<'a, 'input>, name: &str) -> Option<Node<'a, 'input>> {
    node.children().find(|n| n.tag_name().name() == name)
}

/// The non-visual properties of a shape (`nvPicPr`, `nvSpPr`, `nvGrpSpPr`, ...).
fn non_visual<'a, 'input>(shape: Node<'a, 'input>) -> Option<Node<'a, 'input>> {
    shape.children().find(|n| {
        let name = n.tag_name().name();
        name.starts_with("nv") && name.ends_with("Pr")
    })
}
