//! What stands on a worksheet above its cells: the text of shapes and the captions of controls.
//!
//! Shapes stand in the drawing of the sheet. Excel keeps controls in a drawing of an older kind
//! (VML), among the boxes of the notes, and the caption of an ActiveX control in a part of its own.
//! The text of a diagram (SmartArt) stands in a part of its own too.
//! Each text is told once. What the author hid stays out by the same rules as pictures.
use super::{
    office::pictures::written,
    sheet_media::{Link, attribute, corner, links, moves_with_cells, relations, taken},
    visibility::{Folds, Hidden, hider, left_out},
    workbook::Book,
};
use crate::tree::{Node, NodeId};
use doctwill_core::{Builder, Kind, Limits, Result, Source, invalid, marks, scripts};
use quick_xml::{Reader, events::Event};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    io::{Read, Seek},
};
use zip::ZipArchive;

/// An object that shows and that has text or starts a macro.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Shape {
    /// The row and the column of the cell under its upper left corner, counted from zero.
    pub at: Option<(u32, u32)>,
    /// Its paragraphs. A line break inside of one is `\n`, and raised and lowered text has marks
    /// around it.
    pub lines: Vec<String>,
    /// The macro that a click starts.
    pub action: Option<String>,
    /// A visible ActiveX control links to its event procedure by name, not by caption.
    pub control: Option<String>,
    pub kind: Option<String>,
    /// The cell linked to a form or ActiveX control (`FmlaLink` / `LinkedCell`).
    pub link: Option<String>,
    /// The input range of a drop-down or list box (`FmlaRange` / `ListFillRange`).
    pub range: Option<String>,
    /// Its line is the sign of a picture that the caller gets.
    pub sign: bool,
}

/// The kind of a shape whose lines only describe a picture. They do not show on the sheet.
const PICTURE: &str = "Picture";

impl Shape {
    pub fn picture() -> Self {
        Self {
            kind: Some(PICTURE.into()),
            ..Self::default()
        }
    }

    pub fn is_picture(&self) -> bool {
        self.kind.as_deref() == Some(PICTURE)
    }

    /// All its text on one line.
    pub fn label(&self) -> String {
        let words = self.lines.iter().flat_map(|line| line.split_whitespace());
        scripts::plain(&words.collect::<Vec<_>>().join(" ")).into_owned()
    }
}

/// The objects of one sheet.
#[derive(Default)]
struct Found {
    shapes: Vec<Shape>,
    pictures: Vec<(Option<(u32, u32)>, String)>,
    /// The cells of the diagrams that show, and the relationships of the parts with their text.
    diagrams: Vec<(Option<(u32, u32)>, String)>,
    /// How many objects with text or a macro are hidden. A hidden group counts once.
    hidden: usize,
    last: Option<NodeId>,
}

impl Found {
    fn add(&mut self, shape: Shape, hider: Option<Node<'_, '_>>) {
        match hider {
            None => self.shapes.push(shape),
            // What one group holds stands together in the file.
            Some(hider) if self.last == Some(hider.id()) => (),
            Some(hider) => {
                self.last = Some(hider.id());
                self.hidden += 1;
            }
        }
    }
}

/// The elements below a node in their order. Where a file says the same thing in several ways
/// (`mc:AlternateContent`), the first one counts. The others are for programs that do not know it,
/// often only with a text that says so. What an object holds is not looked through, for no other
/// object stands in it.
struct Once<'a, 'i>(Vec<Node<'a, 'i>>);

impl<'a, 'i> Once<'a, 'i> {
    fn below(node: Node<'a, 'i>) -> Self {
        let mut all = Self(Vec::new());
        all.open(node);
        all
    }

    fn open(&mut self, node: Node<'a, 'i>) {
        let mut inner = node.children().filter(|n| n.is_element());
        match node.tag_name().name() {
            "AlternateContent" => self.0.extend(inner.next()),
            "sp" | "cxnSp" | "pic" | "graphicFrame" | "textbox" => (),
            _ => self.0.extend(inner.rev()),
        }
    }
}

impl<'a, 'i> Iterator for Once<'a, 'i> {
    type Item = Node<'a, 'i>;

    fn next(&mut self) -> Option<Self::Item> {
        let node = self.0.pop()?;
        self.open(node);
        Some(node)
    }
}

fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.children().find(|n| n.tag_name().name() == name)
}

fn filled(text: Option<&str>) -> Option<&str> {
    text.map(str::trim).filter(|text| !text.is_empty())
}

/// The lines of one paragraph without the empty ones.
pub(super) fn paragraph(text: &str) -> Option<String> {
    let text = text.replace(['\r', '\u{b}'], "\n");
    let text = scripts::settled(&text);
    let lines = text.split('\n').map(str::trim);
    let lines: Vec<_> = lines.filter(|line| !line.is_empty()).collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// An author's alternative description can add to a shape's text. Office also puts file names,
/// paths and copies of the caption here.
pub(super) fn alternative(description: &str, lines: &[String]) -> Option<String> {
    if !crate::office::pictures::written(description) {
        return None;
    }
    let description = paragraph(description)?;
    let lines = lines.join("\n");
    let shown = scripts::bare(&lines);
    let words = shown.split_whitespace();
    (!words.eq(description.split_whitespace())).then(|| format!("Alt text: {description}"))
}

/// The paragraphs of a shape. A text that comes from a cell is the one that the file stores.
fn paragraphs(body: Node<'_, '_>) -> Vec<String> {
    let paragraphs = body.children().filter(|n| n.tag_name().name() == "p");
    let text = |node| {
        let mut text = String::new();
        // The run of the last look, if that raises or lowers it. A look stands before the texts of
        // its run, which can be too many for each of them to search the run.
        let mut last = None;
        for part in Once::below(node) {
            match part.tag_name().name() {
                "rPr" => last = part.parent().zip(crate::charts::raised(part)),
                "t" => {
                    let words = part.children().filter(|n| n.is_text());
                    let words: String = words.filter_map(|n| n.text()).collect();
                    match last.filter(|(of, _)| part.parent() == Some(*of)) {
                        Some((_, script)) => text.push_str(&script.mark(&words)),
                        None => text.push_str(&words),
                    }
                }
                "br" => text.push('\n'),
                _ => (),
            }
        }
        paragraph(&text)
    };
    paragraphs.filter_map(text).collect()
}

/// The text of an object in VML, which Excel writes like a web page: white space is one space, and
/// `br` and `div` make lines.
fn page(body: Node<'_, '_>) -> Vec<String> {
    let mut paragraphs = vec![vec![String::new()]];
    for node in body.descendants() {
        match node.tag_name().name() {
            "div" | "p" => paragraphs.push(vec![String::new()]),
            "br" => paragraphs.last_mut().unwrap().push(String::new()),
            _ if node.is_text() => {
                let line = paragraphs.last_mut().unwrap().last_mut().unwrap();
                line.push_str(node.text().unwrap_or_default());
            }
            _ => (),
        }
    }
    let text = |lines: Vec<String>| {
        let lines = lines.iter().map(|line| line.split_whitespace());
        let lines: Vec<_> = lines
            .map(|words| words.collect::<Vec<_>>().join(" "))
            .collect();
        paragraph(&lines.join("\n"))
    };
    paragraphs.into_iter().filter_map(text).collect()
}

/// Whether an attribute with this name has a value anywhere.
fn says(xml: &str, name: &str) -> bool {
    xml.match_indices(name).any(|(at, _)| {
        let value = xml[at + name.len()..].trim_start().strip_prefix('=');
        let value = value.map(|value| value.trim_start().as_bytes());
        value.is_some_and(|value| value.len() > 1 && value[0] != value[1])
    })
}

/// Whether a shape only stands in for a control, which Excel draws from the older drawing. It is
/// hidden and has the same text.
fn stands_in(shape: Node<'_, '_>) -> bool {
    let own = shape.first_element_child();
    let own = own.and_then(|n| n.first_element_child());
    let mut more = own.and_then(|own| child(own, "extLst"));
    let mut more = more.iter_mut().flat_map(|more| more.children());
    more.any(|more| child(more, "compatExt").is_some())
}

/// What the author says about a picture for those who do not see it. Programs also put a name there,
/// such as `image001` or that of the file, which says nothing, or a guess of their own.
fn description(picture: Node<'_, '_>) -> Option<String> {
    let own = picture.first_element_child()?.first_element_child()?;
    let words = paragraph(own.attribute("descr")?)?;
    // A scanner may append a sequence number after a space. Keep captions
    // that mention an ordinary filename as their last word.
    let file = words.rsplit_once('.').is_some_and(|(stem, end)| {
        const IMAGES: [&str; 11] = [
            "bmp", "emf", "gif", "jfif", "jpeg", "jpg", "png", "svg", "tif", "tiff", "wmf",
        ];
        IMAGES.contains(&end.to_ascii_lowercase().as_str())
            && stem.rsplit_once(' ').is_some_and(|(name, n)| {
                !name.contains(char::is_whitespace)
                    && !n.is_empty()
                    && n.bytes().all(|b| b.is_ascii_digit())
            })
    });
    // Excel and image exporters use numbered placeholders. A single word
    // without that numbering can be a complete description in any language.
    let lower = words.to_ascii_lowercase();
    let counter = ["image", "picture"].iter().any(|prefix| {
        lower.strip_prefix(prefix).is_some_and(|tail| {
            let digits = tail.trim_start_matches([' ', '_', '-']);
            !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
        })
    });
    let name = file || counter;
    (!name && words.contains(char::is_alphabetic) && written(&words)).then_some(words)
}

/// The relationship of the part with the text of a diagram, for the frame of one.
fn diagram<'a>(frame: Node<'a, '_>) -> Option<&'a str> {
    let graphic = child(child(frame, "graphic")?, "graphicData")?;
    crate::office::names::relationship(child(graphic, "relIds")?, "dm")
}

/// Reads the text of the diagrams of a drawing. A part that cannot be read is named in `lost`.
fn diagrams<R: Read + Seek>(
    zip: &mut ZipArchive<R>,
    part: &str,
    limits: &Limits,
    found: &mut Found,
    seen: &mut HashSet<String>,
    lost: &mut Vec<String>,
) -> Result<()> {
    let frames = std::mem::take(&mut found.diagrams);
    if frames.is_empty() {
        return Ok(());
    }
    let parts = links(zip, part, "diagramData")?;
    for (at, id) in frames {
        // Each text is told once.
        let Some(data) = parts.get(&id).filter(|data| seen.insert((*data).clone())) else {
            continue;
        };
        let xml = crate::tree::text(zip, data);
        match xml.and_then(|xml| crate::office::diagram_lines(&xml, limits)) {
            Ok(lines) if lines.is_empty() => (),
            Ok(lines) => found.shapes.push(Shape {
                at,
                lines,
                ..Shape::default()
            }),
            Err(error) => lost.push(format!("{data}: {error}")),
        }
    }
    Ok(())
}

/// The shapes of a drawing, and what it says about its pictures.
fn drawing(xml: &str, folds: &Folds, pictures: &Folds, found: &mut Found) -> Result<()> {
    // Most drawings only have charts and pictures.
    if !xml.contains("txBody")
        && !xml.contains("blip")
        && !xml.contains("relIds")
        && !says(xml, "macro")
        && !says(xml, "descr")
    {
        return Ok(());
    }
    let doc = crate::tree::parse(xml)?;
    let (mut anchor, mut at, mut folded) = (doc.root_element(), None, folds.hide(None));
    let mut hidden_picture = pictures.hide(None);
    for node in Once::below(anchor) {
        match node.tag_name().name() {
            "twoCellAnchor" | "oneCellAnchor" | "absoluteAnchor" => {
                anchor = node;
                at = corner(node, "from");
                let moves = moves_with_cells(node);
                folded = folds.hide(moves);
                hidden_picture = pictures.hide(moves);
            }
            "sp" | "cxnSp" | "pic" | "graphicFrame" => {
                let mut lines = child(node, "txBody").map_or_else(Vec::new, paragraphs);
                let action = filled(node.attribute("macro"));
                let picture = node.tag_name().name() == "pic";
                let described = picture && lines.is_empty() && action.is_none();
                if described {
                    lines.extend(description(node));
                }
                if stands_in(node) {
                    continue;
                }
                if picture
                    && hider(node, anchor, hidden_picture).is_none()
                    && let Some(blip) = child(node, "blipFill").and_then(|fill| child(fill, "blip"))
                    && let Some(id) = attribute(blip, "embed")
                {
                    found.pictures.push((at, id.to_owned()));
                }
                let hider = hider(node, anchor, folded);
                if let Some(data) = diagram(node) {
                    match hider {
                        None => found.diagrams.push((at, data.to_owned())),
                        hider => found.add(Shape::default(), hider),
                    }
                }
                // An alternative description can add to the visible text of a
                // shape. It never becomes the caption of a button or a macro.
                if matches!(node.tag_name().name(), "sp" | "cxnSp")
                    && let Some(description) = node
                        .first_element_child()
                        .and_then(|nv| child(nv, "cNvPr"))
                        .and_then(|p| p.attribute("descr"))
                        .and_then(|text| alternative(text, &lines))
                {
                    found.add(
                        Shape {
                            at,
                            lines: vec![description],
                            ..Shape::default()
                        },
                        hider,
                    );
                }
                if lines.is_empty() && action.is_none() {
                    continue;
                }
                // A hidden picture counts as one, and where pictures are read.
                if hider.is_some() && picture {
                    continue;
                }
                let action = action.map(str::to_owned);
                let kind = described.then(|| PICTURE.to_owned());
                found.add(
                    Shape {
                        at,
                        lines,
                        action,
                        kind,
                        ..Shape::default()
                    },
                    hider,
                );
            }
            _ => (),
        }
    }
    Ok(())
}

/// The controls of an older drawing, with the captions that stand elsewhere by the numbers of
/// their shapes.
fn controls(
    xml: &str,
    folds: &Folds,
    captions: &HashMap<u32, Caption>,
    found: &mut Found,
) -> Result<()> {
    // Most of these drawings only have the boxes of notes, which are no text of the sheet.
    let mut kinds = xml.split("ObjectType").skip(1);
    if kinds.all(|rest| {
        rest.trim_start_matches([' ', '=', '"', '\''])
            .starts_with("Note")
    }) {
        return Ok(());
    }
    // Excel can write a line break as in old web pages, which is no XML.
    let closed;
    let doc = match crate::tree::parse(xml) {
        Err(error) if !crate::tree::exceeded(&error) && xml.contains("<br>") => {
            closed = xml.replace("<br>", "<br/>");
            crate::tree::parse(&closed)?
        }
        doc => doc?,
    };
    for shape in Once::below(doc.root_element()) {
        let Some(data) = child(shape, "ClientData") else {
            continue;
        };
        if data.attribute("ObjectType") == Some("Note") {
            continue;
        }
        let value = |name| filled(child(data, name).and_then(|n| n.text()));
        let mut lines = child(shape, "textbox").map_or_else(Vec::new, page);
        let id = attribute(shape, "spid").or_else(|| attribute(shape, "id"));
        let number = id.and_then(|id| id.rsplit_once("_s")?.1.parse().ok());
        let caption = number.and_then(|n| captions.get(&n));
        if lines.is_empty() {
            lines.extend(
                caption
                    .filter(|c| !c.text.is_empty())
                    .map(|c| c.text.clone()),
            );
        }
        let control = caption.and_then(|c| c.name.clone());
        let kind = data.attribute("ObjectType").map(str::to_owned);
        let action = value("FmlaMacro").map(str::to_owned);
        let link = value("FmlaLink")
            .map(str::to_owned)
            .or_else(|| caption.and_then(|c| c.link.clone()));
        let range = value("FmlaRange")
            .map(str::to_owned)
            .or_else(|| caption.and_then(|c| c.range.clone()));
        if lines.is_empty() && action.is_none() && link.is_none() && range.is_none() {
            continue;
        }
        // Columns and rows of the corners, each with the distance from its start.
        let corners: Vec<u32> = value("Anchor")
            .into_iter()
            .flat_map(|anchor| anchor.split(',').map_while(|n| n.trim().parse().ok()))
            .collect();
        // Excel writes these marks for an object that does not move or size with its cells, the
        // reverse of what the standard says: [MS-OI29500] 2.1.1881.
        let stays = ["MoveWithCells", "SizeWithCells"].iter().any(|name| {
            child(data, name).is_some_and(|mark| {
                let mark = mark.text().unwrap_or_default().trim().to_ascii_lowercase();
                matches!(mark.as_str(), "" | "t" | "true" | "1")
            })
        });
        let (mut at, mut folded) = (None, folds.hide(None));
        if let [left, _, top, _, right, x, bottom, y] = corners[..] {
            at = (top < 1_048_576 && left < 16_384).then_some((top, left));
            let cells = taken([top, left], [bottom, right], [y == 0, x == 0]);
            folded = folds.hide((!stays).then_some(cells));
        }
        let hider = hider(shape, doc.root_element(), false);
        let hider = hider.or(folded.then_some(shape));
        found.add(
            Shape {
                at,
                lines,
                action,
                control,
                kind,
                link,
                range,
                sign: false,
            },
            hider,
        );
    }
    Ok(())
}

/// Numbers of a control of Microsoft Forms in the order of \[MS-OFORMS\]: the bit of the mask that
/// says whether one is stored, and its bytes.
type Numbers = [(u32, usize)];
#[rustfmt::skip]
const BUTTON: &Numbers = &[
    (0, 4), (1, 4), (2, 4), (3, 4), (4, 4), (6, 1), (7, 2), (8, 2), (10, 2),
];
#[rustfmt::skip]
const LABEL: &Numbers = &[
    (0, 4), (1, 4), (2, 4), (3, 4), (4, 4), (6, 1), (7, 4), (8, 2), (9, 2), (10, 2), (11, 2),
    (12, 2),
];
#[rustfmt::skip]
const CHOICE: &Numbers = &[
    (0, 4), (1, 4), (2, 4), (3, 4), (4, 1), (5, 1), (6, 1), (7, 1), (9, 2), (10, 4), (11, 2),
    (12, 2), (13, 2), (14, 2), (15, 2), (16, 1), (17, 1), (18, 1), (20, 1), (21, 1), (22, 4),
    (23, 4), (24, 4), (25, 4), (26, 4), (27, 2), (28, 2), (29, 2), (32, 4),
];

/// The caption in the stored form of an ActiveX control: its class, a version, a length, a mask of
/// what follows, the numbers and then the texts. Controls that hold what a person typed or chose
/// have no caption, and what they hold is not told. `None` where the form does not add up.
fn caption(bytes: &[u8]) -> Option<Option<String>> {
    let (class, body) = bytes.split_at_checked(16)?;
    let tail = &class[1..];
    let (numbers, wide): (&Numbers, usize) = match class {
        b"\x40\x32\x05\xd7\x69\xce\xcd\x11\xa7\x77\x00\xdd\x01\x14\x3c\x57" => (BUTTON, 4),
        b"\x23\x9e\x8c\x97\xb0\xd4\xce\x11\xbf\x2d\x00\xaa\x00\x3f\x40\xd0" => (LABEL, 4),
        // A check box, an option button and a toggle button.
        [0x40 | 0x50 | 0x60, ..]
            if tail == b"\x1d\xd2\x8b\x42\xec\xce\x11\x9e\x0d\x00\xaa\x00\x60\x02\xf3" =>
        {
            (CHOICE, 8)
        }
        _ => return Some(None),
    };
    caption_body(numbers, wide, body)
}

/// Extract the caption of a persisted MS-OFORMS control record from a UserForm's `o` stream,
/// selected by its `OleSiteConcrete.ClsidCacheIndex` (MS-OFORMS §2.2.10.10.1).
pub(crate) fn oforms_caption(clsid_index: u16, body: &[u8]) -> Option<Option<String>> {
    let (numbers, wide): (&Numbers, usize) = match clsid_index {
        0x0011 => (BUTTON, 4),          // CommandButton
        0x0015 => (LABEL, 4),           // Label
        0x001a..=0x001c => (CHOICE, 8), // CheckBox, OptionButton, ToggleButton
        _ => return Some(None),
    };
    caption_body(numbers, wide, body)
}

fn caption_body(numbers: &Numbers, wide: usize, body: &[u8]) -> Option<Option<String>> {
    let number = |at: usize| {
        let four = body.get(at..at + 4)?;
        Some(u32::from_le_bytes(four.try_into().ok()?))
    };
    let head = number(0)?;
    let mask = u64::from(number(4)?)
        | match wide {
            8 => u64::from(number(8)?) << 32,
            _ => 0,
        };
    let has = |bit: u32| mask >> bit & 1 == 1;
    // The numbers with the lengths of texts, and the size of the control, which takes 8 bytes
    // before the texts or behind them.
    let (texts, own, size): (&[u32], u32, u32) = match wide {
        8 => (&[22, 23, 32], 23, 8),
        _ => (&[3], 3, 5),
    };
    let size = if has(size) { 8 } else { 0 };
    let (mut at, mut lengths) = (4 + wide, Vec::new());
    for &(bit, bytes) in numbers.iter().filter(|(bit, _)| has(*bit)) {
        at = at.next_multiple_of(bytes);
        if texts.contains(&bit) {
            lengths.push((bit, number(at)?));
        }
        at += bytes;
    }
    at = at.next_multiple_of(4) + if wide == 8 { size } else { 0 };
    let mut caption = None;
    for (bit, length) in lengths {
        // Texts whose characters all need one byte only are stored so.
        let (packed, count) = (length >> 31 == 1, (length & 0x7fff_ffff) as usize);
        let text = body.get(at..at.checked_add(count)?)?;
        if bit == own {
            let units = text.chunks(2).map(|unit| match unit {
                [low, high] => Some(u16::from_le_bytes([*low, *high])),
                _ => None,
            });
            caption = Some(match packed {
                true => text.iter().map(|&byte| char::from(byte)).collect(),
                false => String::from_utf16(&units.collect::<Option<Vec<_>>>()?).ok()?,
            });
        }
        at += count.next_multiple_of(4);
    }
    at += if wide == 4 { size } else { 0 };
    // The length says how much belongs to the mask, the numbers and the texts.
    let sound = head & 0xffff == 0x200 && (head >> 16) as usize == at - 4;
    (sound && at <= body.len()).then_some(caption)
}

/// The caption and optional linked cell/range of one ActiveX control, from the part that describes it.
fn described<R: Read + Seek>(
    zip: &mut ZipArchive<R>,
    part: &str,
) -> Result<(Option<String>, Option<String>, Option<String>)> {
    let xml = crate::tree::text(zip, part)?;
    let doc = crate::tree::parse(&xml)?;
    let prop = |wanted: &str| {
        doc.root_element()
            .children()
            .find(|n| attribute(*n, "name") == Some(wanted))
            .and_then(|n| attribute(n, "value"))
            .and_then(|v| filled(Some(v)))
            .map(str::to_owned)
    };
    let link = prop("LinkedCell");
    let range = prop("ListFillRange");
    if let Some(value) = prop("Caption") {
        return Ok((Some(value), link, range));
    }
    let links = relations(zip, part)?;
    let Some(stored) = links.iter().find(|l| l.kind == "activeXControlBinary") else {
        return Ok((None, link, range));
    };
    let bytes = crate::tree::bytes(zip, &stored.part)?;
    let cap = caption(&bytes).ok_or_else(|| invalid("a control that does not add up"))?;
    Ok((cap, link, range))
}

struct Caption {
    text: String,
    name: Option<String>,
    link: Option<String>,
    range: Option<String>,
}

/// The captions of the ActiveX controls of a sheet by the numbers of their shapes.
fn captions<R: Read + Seek>(
    zip: &mut ZipArchive<R>,
    sheet: &Hidden,
    links: &[Link],
    seen: &mut HashSet<String>,
    lost: &mut Vec<String>,
) -> Result<HashMap<u32, Caption>> {
    let parts = links.iter().filter(|link| link.kind == "control");
    let mut parts: BTreeMap<_, _> = parts.map(|link| (&*link.id, &*link.part)).collect();
    let mut captions = HashMap::new();
    if parts.is_empty() {
        return Ok(captions);
    }
    let mut xml = Reader::from_str(&sheet.rest);
    // The text begins behind the end of the cells and goes on to the end of the part.
    xml.config_mut().allow_unmatched_ends = true;
    loop {
        let tag = match xml.read_event().map_err(invalid)? {
            Event::Start(tag) | Event::Empty(tag) => tag,
            Event::Eof => break,
            _ => continue,
        };
        if tag.local_name().as_ref() != "control" {
            continue;
        }
        let (mut number, mut part, mut name) = (None, None, None);
        for attribute in tag.attributes().with_checks(false).flatten() {
            match attribute.key.local_name().as_ref() {
                "shapeId" => number = attribute.value.parse().ok(),
                "name" => name = Some(attribute.value.to_string()),
                // A part belongs to one control, and the sheet can name that twice.
                "id" => part = parts.remove(&*attribute.value),
                _ => (),
            }
        }
        let (Some(number), Some(part)) = (number, part) else {
            continue;
        };
        if !seen.insert(part.to_owned()) {
            continue;
        }
        match described(zip, part) {
            Ok((text, link, range)) => {
                let text = text.and_then(|t| paragraph(&t));
                if text.is_some() || link.is_some() || range.is_some() {
                    captions.insert(
                        number,
                        Caption {
                            text: text.unwrap_or_default(),
                            name,
                            link,
                            range,
                        },
                    );
                }
            }
            Err(error) => lost.push(format!("{part}: {error}")),
        }
    }
    Ok(captions)
}

/// What stands on the visible sheets, in the order of `names` and for each sheet from top to
/// bottom. A part that cannot be read costs a warning. The second answer says whether one was.
pub(super) fn read(
    out: &mut Builder,
    bytes: &bytes::Bytes,
    session: &mut crate::services::Session,
    names: &[String],
    sheets: &HashMap<String, Hidden>,
) -> Result<(Vec<Vec<Shape>>, bool)> {
    let mut all: Vec<Vec<Shape>> = names.iter().map(|_| Vec::new()).collect();
    let mut media = crate::media_files::Inventory::new(session);
    let mut references = crate::office::references::References::new(&out.limits);
    let mut inline = None;
    let (mut zip, mut seen, mut whole) = (None, HashSet::new(), true);
    for (name, shapes) in names.iter().zip(&mut all) {
        let sheet = sheets.get(name);
        let Some(sheet) = sheet
            .filter(|sheet| sheet.cut || sheet.rest.contains("rawing") || !sheet.rich.is_empty())
        else {
            continue;
        };
        let zip = match &mut zip {
            Some(zip) => zip,
            none => none.insert(ZipArchive::new(bytes[..].into()).map_err(invalid)?),
        };
        if !sheet.rich.is_empty() && !sheet.unclear {
            let inline =
                inline.get_or_insert_with(|| crate::sheet_media::in_cell(zip).unwrap_or_default());
            for &(id, r, c) in &sheet.rich {
                if !sheet.contains(r, c)
                    && let Some(path) = inline.get(&id)
                    && crate::sheet_media::find(zip, path).is_some()
                {
                    references.on_sheet(name, Some((r, c)), path);
                }
            }
        }
        let (mut found, mut lost) = (Found::default(), Vec::new());
        match relations(zip, &sheet.part) {
            Ok(links) => {
                let captions = captions(zip, sheet, &links, &mut seen, &mut lost);
                let captions = captions.unwrap_or_else(|error| {
                    lost.push(error.to_string());
                    HashMap::new()
                });
                let folds = sheet.folds();
                let pictures = sheet.folds_of_pictures();
                for link in &links {
                    let old = link.kind == "vmlDrawing";
                    // A drawing belongs to one sheet.
                    if !old && link.kind != "drawing" || !seen.insert(link.part.clone()) {
                        continue;
                    }
                    found.last = None;
                    let xml = crate::tree::text(zip, &link.part);
                    let read = xml.and_then(|xml| match old {
                        true => controls(&xml, &folds, &captions, &mut found),
                        false => {
                            media.sheet(zip, &out.limits, &link.part, &xml, name, sheet);
                            drawing(&xml, &folds, &pictures, &mut found)?;
                            let visible = std::mem::take(&mut found.pictures);
                            if !visible.is_empty()
                                && !sheet.unclear
                                && let Ok(files) =
                                    crate::sheet_media::links(zip, &link.part, "image")
                            {
                                for (cell, id) in visible {
                                    if let Some(path) = files.get(&id)
                                        && crate::sheet_media::find(zip, path).is_some()
                                    {
                                        references.on_sheet(name, cell, path);
                                    }
                                }
                            }
                            Ok(())
                        }
                    });
                    let read = read.and_then(|()| {
                        diagrams(
                            zip,
                            &link.part,
                            &out.limits,
                            &mut found,
                            &mut seen,
                            &mut lost,
                        )
                    });
                    if let Err(error) = read {
                        lost.push(format!("{}: {error}", link.part));
                    }
                }
            }
            Err(error) => lost.push(error.to_string()),
        }
        for lost in lost {
            whole = false;
            out.warn(format!(
                "Text boxes or controls of sheet {name} skipped: {lost}"
            ));
        }
        left_out(out, "shapes", found.hidden);
        // Objects without a cell come first. Those on one cell keep the order of the file.
        found.shapes.sort_by_key(|shape| shape.at);
        *shapes = found.shapes;
    }
    media.report(out, session, &bytes.clone().into());
    references.finish(out);
    Ok((all, whole))
}

/// Writes the texts of a sheet as paragraphs below its cells, or keeps them for the passages of the
/// workbook.
pub(super) fn emit(
    out: &mut Builder,
    book: Option<&mut Book>,
    sheet: &str,
    shapes: Vec<Shape>,
) -> Result<()> {
    if let Some(book) = book {
        book.shapes(shapes);
        return Ok(());
    }
    let mut lost = None;
    for shape in shapes {
        if shape.is_picture() && !shape.sign {
            continue;
        }
        let kind = match shape.sign {
            true => Kind::Image,
            false => Kind::Text,
        };
        let source = match shape.at {
            Some((row, column)) => Source::Cell {
                sheet: sheet.into(),
                row: row as usize + 1,
                column: column as usize + 1,
            },
            None => Source::Sheet {
                sheet: sheet.into(),
                row: None,
            },
        };
        let limit = crate::room::whole(out, |out| {
            for line in &shape.lines {
                let text = line.replace('\n', &marks::own("  \n"));
                out.prose(&text, kind, source.clone(), None)?;
            }
            Ok(())
        })?;
        if let Some(limit) = limit {
            lost.get_or_insert((0, limit)).0 += 1;
        }
    }
    if let Some((count, limit)) = lost {
        crate::room::missing(out, "text box", &format!("sheet {sheet}"), count, limit);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUTTON_CLASS: &[u8] = b"\x40\x32\x05\xd7\x69\xce\xcd\x11\xa7\x77\x00\xdd\x01\x14\x3c\x57";
    /// The command button that \[MS-OFORMS\] 3.2 explains byte by byte.
    const EXAMPLE: &[u8] = b"\x00\x02\x24\x00\x68\x04\x00\x00\x0e\x00\x00\x80\x63\x00\xff\xff\
        CommandButton1\x00\x00\x5d\x11\x00\x00\xf6\x04\x00\x00";

    #[test]
    fn the_caption_of_the_published_example() {
        let whole = [BUTTON_CLASS, EXAMPLE].concat();
        assert_eq!(caption(&whole), Some(Some("CommandButton1".into())));
        // What follows the part that is counted, such as the font, does not matter.
        let longer = [&whole[..], &[0, 2, 24, 0, 53]].concat();
        assert_eq!(caption(&longer), Some(Some("CommandButton1".into())));
        // A control of another class has no caption that is known.
        let other = [&[7; 16], EXAMPLE].concat();
        assert_eq!(caption(&other), Some(None));
    }

    #[test]
    fn bytes_that_do_not_add_up_are_no_caption() {
        let whole = [BUTTON_CLASS, EXAMPLE].concat();
        for end in 0..whole.len() {
            assert_eq!(caption(&whole[..end]), None, "{end}");
        }
        // Another version, another length, a text longer than the file, and a mask with more
        // numbers than there are.
        for (at, byte) in [(17, 3), (18, 0x25), (24, 0xff), (27, 0xff), (20, 0xff)] {
            let mut bytes = whole.clone();
            bytes[at] = byte;
            assert_eq!(caption(&bytes), None, "{at}");
        }
        // Each byte can be anything without a panic.
        for at in 0..whole.len() {
            for byte in [0, 1, 0x7f, 0x80, 0xff] {
                let mut bytes = whole.clone();
                bytes[at] = byte;
                let _ = caption(&bytes);
            }
        }
    }

    #[test]
    fn an_attribute_with_a_value() {
        assert!(says("<sp macro=\"\" x='1'/><pic macro = 'Go'/>", "macro"));
        for none in [
            "<sp macro=\"\"/>",
            "<sp macro=''/>",
            "macro",
            "<macro>=",
            "macro=",
        ] {
            assert!(!says(none, "macro"), "{none}");
        }
    }

    #[test]
    fn of_alternatives_the_first_counts() {
        let xml = "<a><b/><AlternateContent><Choice><c/><AlternateContent><Choice><d/></Choice>\
            <Choice><e/></Choice></AlternateContent></Choice><Fallback><f/></Fallback>\
            </AlternateContent><AlternateContent/><g/></a>";
        let doc = crate::tree::parse(xml).unwrap();
        let names = Once::below(doc.root_element()).map(|n| n.tag_name().name().to_owned());
        let names: Vec<_> = names.filter(|name| name.len() == 1).collect();
        assert_eq!(names, ["b", "c", "d", "g"]);
    }
}
