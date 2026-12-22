//! The shapes of a slide, layout or master, with all that `_deck.py` asks of them, and the links of
//! a part.
//!
//! ElementTree made an object for every element of these parts, of which the slide graph needs a
//! few numbers and texts. Here they are taken from the plain form that `outline.rs` knows. A part
//! in any other form, or with a number that only Python reads, still goes to ElementTree, which
//! gives its own answer or error.
use super::outline::outline;
use pyo3::{prelude::*, types::PyTuple};
use roxmltree::{Document, Node};

/// A namespace as the two editions of the standard call it, the transitional and the strict one.
type Space = [&'static str; 2];
const A: Space = [
    "http://schemas.openxmlformats.org/drawingml/2006/main",
    "http://purl.oclc.org/ooxml/drawingml/main",
];
const P: Space = [
    "http://schemas.openxmlformats.org/presentationml/2006/main",
    "http://purl.oclc.org/ooxml/presentationml/main",
];
const R: Space = [
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
    "http://purl.oclc.org/ooxml/officeDocument/relationships",
];
const RELS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const KINDS: [&str; 6] = ["sp", "grpSp", "graphicFrame", "cxnSp", "pic", "contentPart"];

/// One shape. `_deck.py` takes these apart in this order.
pub(super) struct Shape {
    /// The name of its element, or `film` for a picture that stands for a film.
    kind: &'static str,
    id: i64,
    hidden: Option<String>,
    description: String,
    /// Left, top, width and height, as far as the shape says them itself.
    place: (Option<i64>, Option<i64>, Option<i64>, Option<i64>),
    turn: i64,
    /// The offset and the size of the space that the shapes of a group are placed in.
    inner: Option<(i64, i64, i64, i64)>,
    /// The type and the number of a placeholder.
    holder: Option<(String, i64)>,
    /// The shapes that a connector joins.
    ends: Option<(i64, i64)>,
    text: String,
    /// The link to the image of a picture.
    image: Option<String>,
    shapes: Vec<Shape>,
}

impl Shape {
    /// Whether it takes a part of its place from the same placeholder of a layout or master, or, if it
    /// stands on one of these, whether the placeholder has no whole place to give.
    pub fn placeless(&self) -> bool {
        let (left, top, width, height) = self.place;
        let whole = left.is_some() && top.is_some() && width.is_some() && height.is_some();
        !whole && self.holder.is_some() && matches!(self.kind, "sp" | "pic" | "film")
    }

    /// How many bytes these shapes take, without their texts.
    pub fn room(shapes: &[Self]) -> usize {
        let within = shapes.iter().map(|shape| Self::room(&shape.shapes));
        size_of_val(shapes) + within.sum::<usize>()
    }
}

impl<'py> IntoPyObject<'py> for Shape {
    type Target = PyTuple;
    type Output = Bound<'py, PyTuple>;
    type Error = PyErr;

    fn into_pyobject(self, py: Python<'py>) -> PyResult<Self::Output> {
        (
            self.kind,
            self.id,
            self.hidden,
            self.description,
            self.place,
            self.turn,
            self.inner,
            self.holder,
            self.ends,
            self.text,
            self.image,
            self.shapes,
        )
            .into_pyobject(py)
    }
}

type Element<'a, 'x> = Node<'a, 'x>;

fn within(found: Option<&str>, space: Space) -> bool {
    found.is_some_and(|found| space.contains(&found))
}

fn is(node: Element<'_, '_>, space: Space, name: &str) -> bool {
    let tag = node.tag_name();
    tag.name() == name && within(tag.namespace(), space)
}

fn all<'a, 'x>(
    node: Element<'a, 'x>,
    space: Space,
    name: &'static str,
) -> impl Iterator<Item = Element<'a, 'x>> {
    node.children().filter(move |child| is(*child, space, name))
}

fn first<'a, 'x>(
    node: Element<'a, 'x>,
    space: Space,
    name: &'static str,
) -> Option<Element<'a, 'x>> {
    all(node, space, name).next()
}

/// The value of an attribute that names a link. `_deck.py` gives both editions of it one name, so the
/// last one counts.
fn link(node: Element<'_, '_>, name: &str) -> Option<String> {
    let named = node.attributes().filter(|own| own.name() == name);
    let mut links = named.filter(|own| within(own.namespace(), R));
    links.next_back().map(|own| own.value().into())
}

/// A whole number in an attribute, and what stands for a missing one. Nothing for a value that is
/// none: a length can have a unit, and Python reads numbers in other forms too.
fn number(node: Element<'_, '_>, name: &str, missing: i64) -> Option<i64> {
    match node.attribute(name) {
        Some(value) => value.parse().ok(),
        None => Some(missing),
    }
}

/// The same for a number that may be missing.
fn length(node: Option<Element<'_, '_>>, name: &str) -> Option<Option<i64>> {
    match node.and_then(|node| node.attribute(name)) {
        Some(value) => value.parse().ok().map(Some),
        None => Some(None),
    }
}

/// The shapes that stand directly in a tree of shapes or in a group.
fn shapes(tree: Element<'_, '_>) -> Option<Vec<Shape>> {
    let kind = |node: &Element<'_, '_>| {
        let name = node.tag_name();
        let kind = KINDS.iter().find(|kind| **kind == name.name())?;
        within(name.namespace(), P).then_some(*kind)
    };
    let shapes = tree
        .children()
        .filter_map(|node| Some((node, kind(&node)?)))
        .map(|(node, kind)| shape(node, kind));
    let mut shapes = shapes.collect::<Option<Vec<_>>>()?;
    // A slide may have a hundred thousand of them, and they wait for the slides before it.
    shapes.shrink_to_fit();
    Some(shapes)
}

fn shape(node: Element<'_, '_>, kind: &'static str) -> Option<Shape> {
    // What a shape is called and what it stands for is in its first child, whatever that is.
    let own = node.first_element_child();
    let names = own.and_then(|own| first(own, P, "cNvPr"));
    let holder = own
        .and_then(|own| first(own, P, "nvPr"))
        .and_then(|own| first(own, P, "ph"));
    let frame = match kind {
        "graphicFrame" | "contentPart" => first(node, P, "xfrm"),
        "grpSp" => first(node, P, "grpSpPr").and_then(|own| first(own, A, "xfrm")),
        _ => first(node, P, "spPr").and_then(|own| first(own, A, "xfrm")),
    };
    let (offset, size) = (
        frame.and_then(|frame| first(frame, A, "off")),
        frame.and_then(|frame| first(frame, A, "ext")),
    );
    let group = kind == "grpSp";
    let inner = frame
        .filter(|_| group)
        .and_then(|frame| Some((first(frame, A, "chOff")?, first(frame, A, "chExt")?)));
    let joined = |name: &'static str| {
        let mut within = node.descendants().filter(|_| kind == "cxnSp");
        within.find(|node| is(*node, A, name))
    };
    let film = kind == "pic"
        && all(node, P, "nvPicPr")
            .flat_map(|own| all(own, P, "nvPr"))
            .any(|own| first(own, A, "videoFile").is_some());
    let image = all(node, P, "blipFill")
        .filter(|_| kind == "pic")
        .find_map(|fill| first(fill, A, "blip"));
    Some(Shape {
        kind: if film { "film" } else { kind },
        id: names.map_or(Some(0), |names| number(names, "id", 0))?,
        hidden: names
            .and_then(|names| names.attribute("hidden"))
            .map(Into::into),
        description: names
            .and_then(|names| names.attribute("descr"))
            .unwrap_or_default()
            .into(),
        place: (
            length(offset, "x")?,
            length(offset, "y")?,
            length(size, "cx")?,
            length(size, "cy")?,
        ),
        turn: frame.map_or(Some(0), |frame| number(frame, "rot", 0))?,
        inner: match inner {
            Some((offset, size)) => Some((
                number(offset, "x", 0)?,
                number(offset, "y", 0)?,
                number(size, "cx", 0)?,
                number(size, "cy", 0)?,
            )),
            None => None,
        },
        holder: match holder {
            Some(mark) => Some((
                mark.attribute("type").unwrap_or("obj").into(),
                number(mark, "idx", 0)?,
            )),
            None => None,
        },
        ends: match (joined("stCxn"), joined("endCxn")) {
            (Some(start), Some(end)) => Some((
                start.attribute("id")?.parse().ok()?,
                end.attribute("id")?.parse().ok()?,
            )),
            _ => None,
        },
        text: first(node, P, "txBody").map(paragraphs).unwrap_or_default(),
        image: image.and_then(|image| link(image, "embed")),
        shapes: if group { shapes(node)? } else { Vec::new() },
    })
}

/// The text of a text body: runs, fields and line breaks, one line per paragraph.
fn paragraphs(body: Element<'_, '_>) -> String {
    let mut text = String::new();
    for (at, paragraph) in all(body, A, "p").enumerate() {
        text.push_str(if at == 0 { "" } else { "\n" });
        for item in paragraph
            .children()
            .filter(|item| within(item.tag_name().namespace(), A))
        {
            match item.tag_name().name() {
                "r" | "fld" => {
                    let words = first(item, A, "t").and_then(|words| words.text());
                    text.push_str(words.unwrap_or_default());
                }
                "br" => text.push('\u{b}'),
                _ => {}
            }
        }
    }
    text
}

/// Whether a slide shows, as it says itself, and the shapes that stand directly on it.
pub(super) fn of_slide(xml: &[u8]) -> Option<(Option<String>, Vec<Shape>)> {
    let text = String::from_utf8(outline(xml)?).ok()?;
    let part = Document::parse(&text).ok()?;
    let root = part.root_element();
    let mut trees = all(root, P, "cSld").flat_map(|data| all(data, P, "spTree"));
    let found = trees.next().map_or(Some(Vec::new()), shapes)?;
    Some((root.attribute("show").map(Into::into), found))
}

/// The links to the slides that a presentation lists, in its order. Nothing for any other part.
pub(super) fn slides(xml: &[u8]) -> Option<Vec<Option<String>>> {
    let text = String::from_utf8(outline(xml)?).ok()?;
    let part = Document::parse(&text).ok()?;
    let root = part.root_element();
    let slides = all(root, P, "sldIdLst").flat_map(|list| all(list, P, "sldId"));
    is(root, P, "presentation").then(|| slides.map(|slide| link(slide, "id")).collect())
}

/// The name, kind and target of each link of a part, and whether it leads out of the package.
pub(super) type Link = (String, String, String, bool);

pub(super) fn links(xml: &[u8]) -> Option<Vec<Link>> {
    let text = String::from_utf8(outline(xml)?).ok()?;
    let part = Document::parse(&text).ok()?;
    let links = part
        .descendants()
        .filter(|node| node.has_tag_name((RELS, "Relationship")));
    let text = |link: Element<'_, '_>, name| link.attribute(name).unwrap_or_default().to_owned();
    let read = |link| {
        let outside = text(link, "TargetMode") == "External";
        (
            text(link, "Id"),
            text(link, "Type"),
            text(link, "Target"),
            outside,
        )
    };
    Some(links.map(read).collect())
}
