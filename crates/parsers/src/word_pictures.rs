//! Pictures that a Word document does not show: in a run hidden by its own
//! formatting, its character style or its paragraph style (`w:vanish`), a
//! drawing that hides itself (`wp:docPr` or `pic:cNvPr hidden`), and a VML
//! shape with `visibility:hidden`. They are taken out of the document part,
//! and of the parts of its notes and comments, before the shared reader opens
//! it, so that nothing reads, extracts or describes them. Deleted and
//! moved-away runs are left to the shared reader, which never reads them, and
//! are not hidden content.
use crate::{
    media_files::{MEDIA, names},
    office::xml::Tags,
    tree::Node,
};
use memchr::memmem;
use quick_xml::events::{BytesStart, Event};
use std::{
    cell::OnceCell,
    collections::HashMap,
    io::{Read, Seek},
    ops::Range,
};
use zip::ZipArchive;

/// What the styles of a document say about hidden runs.
#[derive(Default)]
pub(crate) struct Styles {
    /// The style sheet, if it hides anything. Few documents need more of it than a look.
    sheet: String,
    known: OnceCell<Known>,
}

#[derive(Default)]
struct Known {
    /// Each style with its parent and its own `w:vanish`, if it sets one.
    own: HashMap<String, (Option<String>, Option<bool>)>,
    /// `w:vanish` of the document defaults
    defaults: Option<bool>,
}

impl Styles {
    pub(crate) fn read<R: Read + Seek>(package: &mut ZipArchive<R>) -> Self {
        // Without readable styles no style hides a run, and every picture stays.
        let sheet = crate::tree::text(package, "word/styles.xml").unwrap_or_default();
        Self::from_xml(sheet)
    }

    pub(crate) fn from_xml(sheet: String) -> Self {
        Self {
            sheet: match names(&sheet, &["vanish"]) {
                true => sheet,
                false => String::new(),
            },
            known: OnceCell::new(),
        }
    }

    fn known(&self) -> &Known {
        self.known.get_or_init(|| {
            let sheet = self.sheet.trim_start_matches('\u{feff}');
            match crate::tree::parse(sheet) {
                Ok(tree) => Known::of(tree.root_element()),
                Err(_) => Known::default(),
            }
        })
    }

    /// Whether a style, or the nearest style it is based on that says so,
    /// hides its runs.
    pub(crate) fn hides(&self, id: Option<&str>) -> Option<bool> {
        let mut next = id;
        // A chain of styles can be a circle in a damaged file.
        for _ in 0..32 {
            let (parent, own) = self.known().own.get(next?)?;
            if own.is_some() {
                return *own;
            }
            next = parent.as_deref();
        }
        None
    }

    /// Whether a style can hide something in a part of the document. Most style sheets have one
    /// that hides, for the controls of forms from the web, and few documents use it.
    pub(crate) fn hide_in(&self, part: &str) -> bool {
        // XML writes some signs in more than one way, and only a reader knows them all.
        let plain = |id: &str| {
            let signs = |b| matches!(b, b' '..=b'~') && !b"&<>\"'".contains(&b);
            !id.is_empty() && id.bytes().all(signs)
        };
        // A name can be as short as one letter, so it counts only as a whole value.
        let named = |id: &str| places(part, id).next().is_some();
        let parent = |id: &str| {
            places(&self.sheet, id).any(|at| {
                let tag = self.sheet[..at].rsplit_once('<');
                tag.is_some_and(|(_, tag)| tag.contains("basedOn"))
            })
        };
        let look = memmem::find_iter(self.sheet.as_bytes(), "vanish").any(|at| {
            let id = self.sheet[..at].rsplit_once("styleId=");
            let id = id.and_then(|(_, id)| id.get(1..)?.split(['"', '\'']).next());
            // The defaults of the document stand before the first style.
            id.is_none_or(|id| !plain(id) || named(id) || parent(id))
        });
        let known = |styles: &Self| {
            let mut ids = styles.known().own.keys();
            styles.known().defaults == Some(true)
                || ids.any(|id| styles.hides(Some(id)) == Some(true) && (!plain(id) || named(id)))
        };
        look && known(self)
    }
}

/// Where a part has `value` between quotation marks.
fn places<'a>(part: &'a str, value: &'a str) -> impl Iterator<Item = usize> + 'a {
    let quote = |byte: Option<&u8>| matches!(byte, Some(b'"' | b'\''));
    let bytes = part.as_bytes();
    memmem::find_iter(bytes, value)
        .filter(move |&at| at > 0 && quote(bytes.get(at - 1)) && quote(bytes.get(at + value.len())))
}

impl Known {
    fn of(root: Node<'_, '_>) -> Self {
        let mut known = Self::default();
        let vanish = |properties: Option<Node<'_, '_>>| {
            properties?
                .children()
                .find(|n| n.tag_name().name() == "vanish")
                .map(|n| on(value(n)))
        };
        for node in root.children().filter(|n| n.is_element()) {
            match node.tag_name().name() {
                "docDefaults" => {
                    let run = child(node, "rPrDefault").and_then(|n| child(n, "rPr"));
                    known.defaults = vanish(run);
                }
                "style" => {
                    let Some(id) = node.attributes().find(|a| a.name() == "styleId") else {
                        continue;
                    };
                    let parent = child(node, "basedOn").and_then(value).map(str::to_owned);
                    let own = vanish(child(node, "rPr"));
                    known.own.insert(id.value().to_owned(), (parent, own));
                }
                _ => {}
            }
        }
        known
    }
}

fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.children().find(|n| n.tag_name().name() == name)
}

/// `w:val` of an element of the Word namespace.
fn value<'a>(node: Node<'a, '_>) -> Option<&'a str> {
    node.attributes()
        .find(|a| a.name() == "val")
        .map(|a| a.value())
}

/// An on-off property: present without a value, it is on.
fn on(value: Option<&str>) -> bool {
    !matches!(value, Some("0" | "false" | "off"))
}

/// What an open element is to this pass.
#[derive(PartialEq)]
enum Role {
    Paragraph(Option<bool>),
    ParagraphProperties,
    Run {
        vanish: Option<bool>,
        style: Option<bool>,
    },
    RunProperties,
    /// A drawing, VML picture, object or its compatibility wrapper in a run
    Holder,
    Other,
}

struct Open<'a> {
    name: &'a str,
    role: Role,
    start: usize,
    /// How many pictures the part had before the element began.
    pictures: usize,
    /// How many text-bearing shapes/diagrams the part had before the element began.
    shapes: usize,
    marks: usize,
    cut: bool,
}

fn attribute(tag: &BytesStart<'_>, key: &str) -> Option<String> {
    let mut attributes = tag.attributes();
    attributes.with_checks(false);
    let found = attributes
        .flatten()
        .find(|a| a.key.local_name().as_ref() == key)?;
    Some(quick_xml::escape::unescape(&found.value).ok()?.into_owned())
}

fn says_hidden(tag: &BytesStart<'_>) -> bool {
    let flag = attribute(tag, "hidden");
    flag.as_deref().is_some_and(crate::visibility::flagged)
}

/// Mark the element at `at` to be taken out, unless it or what holds it is.
fn cut(open: &mut [Open<'_>], at: usize) {
    if !open[..=at].iter().any(|element| element.cut) {
        open[at].cut = true;
    }
}

/// Replacements of ranges of a part's text.
type Cuts = Vec<(Range<usize>, String)>;

/// The parts of the notes and comments of a document, as its relationships
/// name them, with the edits that take out the pictures and text-bearing shapes
/// that they hide. A part that cannot be read stays as it is.
pub(crate) fn notes<R: Read + Seek>(
    package: &mut ZipArchive<R>,
    styles: &Styles,
    pictures: &mut usize,
    shapes: &mut usize,
    lost: &mut Vec<String>,
) -> Vec<(String, String, Cuts)> {
    const KINDS: [&str; 3] = ["/footnotes", "/endnotes", "/comments"];
    let Ok(links) = crate::tree::text(package, "word/_rels/document.xml.rels") else {
        return Vec::new();
    };
    let Ok(tree) = crate::tree::parse(links.trim_start_matches('\u{feff}')) else {
        return Vec::new();
    };
    let names: Vec<String> = tree
        .descendants()
        .filter(|n| n.tag_name().name() == "Relationship")
        .filter(|n| n.attribute("TargetMode") != Some("External"))
        .filter(|n| {
            n.attribute("Type")
                .is_some_and(|t| KINDS.iter().any(|k| t.ends_with(k)))
        })
        .filter_map(|n| n.attribute("Target"))
        .filter(|target| !target.contains(".."))
        .map(|target| match target.strip_prefix('/') {
            Some(whole) => whole.to_owned(),
            None => format!("word/{target}"),
        })
        .collect();
    let mut parts = Vec::new();
    for name in names {
        let xml = match crate::tree::text(package, &name) {
            Ok(xml) => xml,
            Err(error) => {
                if !crate::tree::exceeded(&error) && !lost.contains(&name) {
                    lost.push(name);
                }
                continue;
            }
        };
        let edits = hidden(styles, &xml, pictures, shapes);
        parts.push((name, xml, edits));
    }
    parts
}

/// The edits that take the pictures and text-bearing shapes that Word does not
/// show out of a part, and how many of each they take: a drawing or a group
/// counts once.
pub(crate) fn hidden(
    styles: &Styles,
    xml: &str,
    pictures: &mut usize,
    shapes: &mut usize,
) -> Vec<(Range<usize>, String)> {
    match holds(xml, false) {
        true => hidden_objects(styles, xml, pictures, shapes, false),
        false => Vec::new(),
    }
}

/// Apply the same run, style and shape visibility to media with no poster.
pub(crate) fn hidden_media<R: Read + Seek>(package: &mut ZipArchive<R>, xml: &str) -> Cuts {
    match holds(xml, true) {
        true => hidden_objects(&Styles::read(package), xml, &mut 0, &mut 0, true),
        false => Vec::new(),
    }
}

/// Whether a part has a picture, media, or a shape with words. Nothing else is taken out.
fn holds(xml: &str, media: bool) -> bool {
    let any = |words: &[&str]| names(xml, words);
    let more: &[&str] = match media {
        true => &MEDIA,
        false => &["relIds", "txbxContent", "textbox", "txBody"],
    };
    any(&["drawing", "pict", "object"]) && (any(&["blip", "imagedata"]) || any(more))
}

fn hidden_objects(
    styles: &Styles,
    xml: &str,
    pic_count: &mut usize,
    shape_count: &mut usize,
    media: bool,
) -> Cuts {
    let own = names(xml, &["vanish", "hidden", "visibility", "alphaModFix"]);
    if !own && !styles.hide_in(xml) {
        return Vec::new();
    }
    let mut reader = Tags::new(xml, true);
    let (mut open, mut edits): (Vec<Open<'_>>, Vec<_>) = (Vec::new(), Vec::new());
    let (mut pictures, mut shapes, mut holders) = (0usize, 0usize, 0usize);
    // References to notes and comments in shapes. Nobody sees a note whose mark nobody sees.
    let mut marks = 0usize;
    let (mut taken_pictures, mut taken_shapes) = (0usize, 0usize);
    let (mut textbox_depth, mut deleted_depth) = (0usize, 0usize);
    let mut in_t = false;
    loop {
        let start = reader.buffer_position() as usize;
        // Markup that this pass cannot read stays with the shared reader.
        let Ok(event) = reader.read_event() else {
            return Vec::new();
        };
        let end = reader.buffer_position() as usize;
        let (tag, empty) = match &event {
            Event::Start(tag) => (tag, false),
            Event::Empty(tag) => (tag, true),
            Event::Text(text) if in_t && textbox_depth > 0 && deleted_depth == 0 => {
                if !text.as_ref().trim().is_empty() {
                    shapes += 1;
                }
                continue;
            }
            Event::CData(text) if in_t && textbox_depth > 0 && deleted_depth == 0 => {
                if !text.as_ref().trim().is_empty() {
                    shapes += 1;
                }
                continue;
            }
            Event::GeneralRef(_) if in_t && textbox_depth > 0 && deleted_depth == 0 => {
                shapes += 1;
                continue;
            }
            Event::End(_) => {
                let Some(mut element) = open.pop() else {
                    return Vec::new();
                };
                if !media
                    && element.name == "pic"
                    && !element.cut
                    && crate::office::pictures::transparent(&xml[element.start..end])
                {
                    let whole = open.last().is_some_and(|o| o.name == "graphicData");
                    let holder = open.iter().rposition(|o| o.role == Role::Holder);
                    if let (true, Some(at)) = (whole, holder) {
                        cut(&mut open, at);
                    } else if !open.iter().any(|o| o.cut) {
                        element.cut = true;
                    }
                }
                holders -= usize::from(element.role == Role::Holder);
                match element.name {
                    "txbxContent" | "textbox" | "txBody" => {
                        textbox_depth = textbox_depth.saturating_sub(1);
                    }
                    "del" | "moveFrom" => {
                        deleted_depth = deleted_depth.saturating_sub(1);
                    }
                    "t" => in_t = false,
                    _ => {}
                }
                if element.cut {
                    let has_pic = pictures > element.pictures;
                    let has_shape = !media && shapes > element.shapes;
                    let has_mark = !media && marks > element.marks;
                    if has_pic || has_shape || has_mark {
                        edits.push((element.start..end, String::new()));
                        if deleted_depth == 0 {
                            taken_pictures += usize::from(has_pic);
                            taken_shapes += usize::from(has_shape && !has_pic);
                        }
                    }
                }
                continue;
            }
            Event::Eof => break,
            _ => continue,
        };
        let name = &xml[start + 1..][..tag.name().as_ref().len()];
        let name = name.split_once(':').map_or(name, |(_, local)| local);
        let parent = open.len().checked_sub(1);
        let parent_role = parent.map(|p| &open[p].role);
        let mut role = Role::Other;
        match name {
            "p" => role = Role::Paragraph(None),
            "pPr" if matches!(parent_role, Some(Role::Paragraph(_))) => {
                role = Role::ParagraphProperties;
            }
            "pStyle" if parent_role == Some(&Role::ParagraphProperties) => {
                let hides = styles.hides(attribute(tag, "val").as_deref());
                if let Some(p) = parent.and_then(|p| p.checked_sub(1)) {
                    open[p].role = Role::Paragraph(hides);
                }
            }
            "r" => {
                role = Role::Run {
                    vanish: None,
                    style: None,
                }
            }
            "rPr" if matches!(parent_role, Some(Role::Run { .. })) => role = Role::RunProperties,
            "vanish" | "rStyle" if parent_role == Some(&Role::RunProperties) => {
                let given = attribute(tag, "val");
                if let Some(Open {
                    role: Role::Run { vanish, style },
                    ..
                }) = parent.and_then(|p| p.checked_sub(1)).map(|r| &mut open[r])
                {
                    match name {
                        "vanish" => *vanish = Some(on(given.as_deref())),
                        _ => *style = styles.hides(given.as_deref()),
                    }
                }
            }
            "drawing" | "pict" | "object" | "AlternateContent"
                if matches!(parent_role, Some(Role::Run { .. })) =>
            {
                role = Role::Holder;
            }
            "blip" | "imagedata" => pictures += 1,
            "relIds" if !media && deleted_depth == 0 => shapes += 1,
            "txbxContent" | "textbox" | "txBody" if !empty => textbox_depth += 1,
            "del" | "moveFrom" if !empty => deleted_depth += 1,
            "footnoteReference" | "endnoteReference" | "commentReference" if textbox_depth > 0 => {
                marks += 1;
            }
            // A sign of a symbol font
            "sym" if textbox_depth > 0 && deleted_depth == 0 => shapes += 1,
            "t" if !empty && textbox_depth > 0 => in_t = true,
            _ if media && MEDIA.contains(&name) => pictures += 1,
            "docPr" if says_hidden(tag) => {
                if let Some(at) = open.iter().rposition(|o| o.role == Role::Holder) {
                    cut(&mut open, at);
                }
            }
            "cNvPr" if says_hidden(tag) => {
                // The object that it names: its parent, or the parent of
                // its group of names (`nvPicPr`).
                let object = parent.and_then(|p| match open[p].name.starts_with("nv") {
                    true => p.checked_sub(1),
                    false => Some(p),
                });
                if let Some(object) = object {
                    // The picture or shape of a drawing hides the drawing; one
                    // of a group hides itself.
                    let whole = object
                        .checked_sub(1)
                        .is_some_and(|p| open[p].name == "graphicData");
                    let holder = open.iter().rposition(|o| o.role == Role::Holder);
                    match (whole, holder) {
                        (true, Some(at)) => cut(&mut open, at),
                        _ => cut(&mut open, object),
                    }
                }
            }
            _ => {}
        }
        // A VML shape that does not show: the picture element that holds it
        // goes with it, or the shape alone when it is one of a group.
        let invisible = holders > 0
            && attribute(tag, "style").is_some_and(|style| {
                let style: String = style.split_whitespace().collect();
                style
                    .split(';')
                    .any(|decl| decl.eq_ignore_ascii_case("visibility:hidden"))
            });
        let mut own_cut = false;
        if invisible {
            match parent.filter(|p| matches!(open[*p].name, "pict" | "object")) {
                Some(p) => cut(&mut open, p),
                None => own_cut = !open.iter().any(|o| o.cut),
            }
        }
        if role == Role::Holder {
            let paragraph = open.iter().rev().find_map(|o| match o.role {
                Role::Paragraph(hides) => Some(hides),
                _ => None,
            });
            let run = parent.and_then(|p| match open[p].role {
                Role::Run { vanish, style } => Some(vanish.or(style)),
                _ => None,
            });
            let hidden = run
                .flatten()
                .or(paragraph.flatten())
                .or(styles.known().defaults)
                .unwrap_or(false);
            own_cut |= hidden && !open.iter().any(|o| o.cut);
        }
        if !empty {
            holders += usize::from(role == Role::Holder);
            open.push(Open {
                name,
                role,
                start,
                pictures,
                shapes,
                marks,
                cut: own_cut,
            });
        }
    }
    if !open.is_empty() {
        return Vec::new();
    }
    *pic_count += taken_pictures;
    *shape_count += taken_shapes;
    edits
}
