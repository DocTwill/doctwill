//! Letters of DOCX files in the colour of what lies under them, such as white ones on white paper. Nobody
//! who looks at the page sees them, and a file can hold orders to a language model in them. They take up
//! room on the page, so a blank is read in their place.
//!
//! The colour alone proves nothing, for white letters on a dark bar show. Under a text lies its own shading,
//! or that of its paragraph or its cell. Where the file states none it is the paper, unless something could lie
//! between them: a picture or a box behind the text, anything that floats in a head or foot of the pages, a
//! colour of the page. Then the text is read. So is a text in a box or in a cell whose fill is not known, and
//! every text where an effect of the font could draw the edges of the letters.
use super::{
    joined::Joined,
    numbering::{CLOSE, OPEN, is_on},
    package::{self, Package},
};
use bytes::Bytes;
use memchr::{memchr_iter, memchr2};
use office_oxide::ir::{DocumentIR, Element, InlineContent, List, TextSpan};
use std::{
    collections::HashSet,
    hash::{DefaultHasher, Hash, Hasher},
    mem::take,
};
use zip::ZipArchive;

/// Colours that differ no more than this in each part look alike, as on the pages of a PDF.
const SAME: u8 = 10;
const WHITE: [u8; 3] = [255; 3];

/// What lies under a text.
#[derive(Clone, Copy)]
enum Under {
    Fill([u8; 3]),
    Paper,
    Unknown,
}

impl Under {
    /// With a fill of its own, if it has one.
    fn with(self, fill: Option<[u8; 3]>) -> Self {
        fill.map_or(self, Self::Fill)
    }
}

/// Leave out what nobody sees on the paper, and tell how many pieces of text that were. A head or foot that
/// several sections show counts once, and one for even pages only where these have their own.
pub(super) fn withhold(ir: &mut DocumentIR, file: &Joined<Bytes>, even: bool) -> usize {
    let mut look = Look {
        file,
        signs: None,
        found: 0,
        said: DefaultHasher::new(),
    };
    let mut told = HashSet::new();
    for section in &mut ir.sections {
        look.elements(&mut section.elements, Under::Paper);
        let parts = [
            (&mut section.header, true),
            (&mut section.footer, true),
            (&mut section.first_page_header, true),
            (&mut section.first_page_footer, true),
            (&mut section.even_page_header, even),
            (&mut section.even_page_footer, even),
        ];
        for (place, (part, shown)) in parts.into_iter().enumerate() {
            let Some(part) = part else { continue };
            let before = look.found;
            look.said = DefaultHasher::new();
            look.elements(&mut part.content, Under::Paper);
            if !shown || !told.insert((place, look.said.finish())) {
                look.found = before;
            }
        }
    }
    look.found
}

struct Look<'a> {
    file: &'a Joined<Bytes>,
    /// What the parts of the file tell, once somebody asked.
    signs: Option<Signs>,
    found: usize,
    /// The words that were left out, to know a head or foot again.
    said: DefaultHasher,
}

impl Look<'_> {
    fn elements(&mut self, elements: &mut Vec<Element>, under: Under) {
        let before = self.found;
        for element in elements.iter_mut() {
            match element {
                Element::Paragraph(p) => {
                    self.line(&mut p.content, under.with(p.background_color));
                }
                Element::Heading(h) => {
                    self.line(&mut h.content, under.with(h.background_color));
                }
                Element::List(list) => self.list(list, under),
                Element::Table(table) => {
                    for cell in table.rows.iter_mut().flat_map(|row| &mut row.cells) {
                        let ground = Under::Unknown.with(cell.background_color);
                        self.elements(&mut cell.content, ground);
                    }
                }
                Element::TextBox(text) => self.elements(&mut text.content, Under::Unknown),
                Element::Footnote(note) | Element::Endnote(note) => {
                    self.elements(&mut note.content, Under::Paper);
                }
                _ => {}
            }
        }
        // A heading without a word is none.
        if self.found > before {
            elements.retain(|e| !matches!(e, Element::Heading(h) if h.content.is_empty()));
        }
    }

    fn list(&mut self, list: &mut List, under: Under) {
        for item in &mut list.items {
            self.elements(&mut item.content, under);
            if let Some(nested) = &mut item.nested {
                self.list(nested, under);
            }
        }
    }

    fn line(&mut self, content: &mut Vec<InlineContent>, under: Under) {
        let hides = |look: &mut Self, item: &InlineContent| matches!(item, InlineContent::Text(span) if look.hides(span, under));
        if !content.iter().any(|item| hides(self, item)) {
            return;
        }
        let mut left = Vec::with_capacity(content.len());
        let mut gap = false;
        for mut item in take(content) {
            if hides(self, &item) {
                if let InlineContent::Text(span) = &item {
                    span.text.hash(&mut self.said);
                }
                self.found += usize::from(!gap);
                gap = true;
                continue;
            }
            if let (true, InlineContent::Text(span), Some(InlineContent::Text(before))) =
                (gap, &mut item, left.last())
                && !before.text.ends_with(char::is_whitespace)
                && !span.text.starts_with(char::is_whitespace)
            {
                span.text.insert(0, ' ');
            }
            gap = false;
            left.push(item);
        }
        *content = left;
    }

    fn hides(&mut self, span: &TextSpan, under: Under) -> bool {
        let Some(colour) = span.color else {
            return false;
        };
        let like = |other: [u8; 3]| (0..3).all(|i| colour[i].abs_diff(other[i]) <= SAME);
        // The number of an item is in the colour of its mark, which the tree does not tell.
        if span.text.trim().is_empty() || span.text.contains([OPEN, CLOSE]) {
            return false;
        }
        match under.with(span.highlight) {
            Under::Fill(fill) => like(fill) && !self.signs().drawn,
            Under::Paper => like(WHITE) && self.signs().bare(),
            Under::Unknown => false,
        }
    }

    fn signs(&mut self) -> &Signs {
        let file = self.file;
        self.signs.get_or_insert_with(|| {
            // Nothing is proved by a file with a part that cannot be read.
            Signs::of(file).unwrap_or(Signs {
                drawn: true,
                ..Signs::default()
            })
        })
    }
}

/// What the parts of a file tell about its letters and about the paper.
#[derive(Default)]
struct Signs {
    /// Some letters or what lies under them are drawn in a way that the tree does not know.
    drawn: bool,
    /// Something can lie between the text and the paper.
    laid: bool,
    /// Some text stands in a frame with a place of its own, which can lie on the fill of another text.
    framed: bool,
    filled: bool,
}

impl Signs {
    fn of(file: &Joined<Bytes>) -> Option<Self> {
        let mut package = Package::new(ZipArchive::new(file.view()).ok()?);
        let names: Vec<_> = package
            .file_names()
            .map(|name| name.ok().map(Into::into))
            .collect::<Option<Vec<String>>>()?;
        let mut signs = Self::default();
        for name in names.iter().filter(|name| name.ends_with(".xml")) {
            signs.read(&package::text(&mut package, name).ok()??);
        }
        Some(signs)
    }

    fn bare(&self) -> bool {
        !self.drawn && !self.laid && !(self.framed && self.filled)
    }

    fn read(&mut self, xml: &str) {
        let mut tags = memchr_iter(b'<', xml.as_bytes()).filter_map(|at| xml.get(at + 1..));
        let root = tags.find(|tag| !tag.starts_with(['?', '!'])).map(local);
        // The marks of a list have a look of their own.
        if root == Some("numbering") {
            return;
        }
        let body = root == Some("document");
        let (mut groups, mut run) = (0_usize, None);
        for rest in tags {
            if let Some(end) = rest.strip_prefix('/') {
                if groups > 0 || run.is_some() {
                    match local(end) {
                        "group" => groups = groups.saturating_sub(1),
                        "rPr" => run = None,
                        _ => {}
                    }
                }
                continue;
            }
            let name = local(rest);
            if !TELLING.contains(&name) {
                continue;
            }
            // A part that nobody else reads may hold tags without an end.
            let end = memchr2(b'<', b'>', rest.as_bytes()).unwrap_or(rest.len());
            let tag = rest.get(..end).unwrap_or_default();
            let empty = tag.ends_with('/');
            let of = |name: &str| {
                let (_, value) = tag.split_once(name)?;
                value.split(['"', '\'']).nth(1)
            };
            match name {
                // What stands before the text, or beside it, lies under none. All of a head or foot lies
                // under the text of the page.
                "anchor" => self.laid |= !body || is_on(of("behindDoc=")),
                "background" => {
                    let white = of("color=") == Some("FFFFFF") && !tag.contains("themeColor=");
                    self.laid |= !white || !empty;
                }
                "framePr" => self.framed = true,
                "rPr" => run = (!empty).then_some((false, false)),
                "textOutline" => {
                    let next = rest.get(end + 1..).map(str::trim_start);
                    let line = next.and_then(|next| next.strip_prefix('<')).map(local);
                    self.drawn |= line != Some("noFill");
                }
                "textFill" | "glow" => self.drawn = true,
                "outline" | "shadow" | "emboss" | "imprint" => {
                    self.drawn |= run.is_some() && is_on(of("val="));
                }
                "highlight" => {
                    if let Some((lit, _)) = &mut run {
                        *lit = !matches!(of("val="), Some("white" | "none"));
                    }
                }
                "shd" => {
                    let fill = of("fill=").filter(|fill| fill.len() == 6);
                    let pattern = !matches!(of("val="), None | Some("clear" | "nil"));
                    self.filled |= pattern || fill.is_some_and(|fill| fill != "FFFFFF");
                    // A colour of the theme alone is not told, nor is the pattern under a run.
                    self.laid |= fill.is_none() && tag.contains("themeFill=");
                    if let Some((_, shaded)) = &mut run {
                        *shaded = fill.is_some();
                        self.drawn |= pattern;
                    }
                }
                _ => {
                    // The parts of a group lie where the group lies.
                    let inside = groups > 0;
                    groups += usize::from(name == "group" && !empty);
                    if tag.contains("position:absolute") {
                        let layer = tag.split_once("z-index:").map(|(_, z)| z.trim_start());
                        self.laid |= layer.map_or(!inside, |z| {
                            !body || !z.starts_with(|c: char| c.is_ascii_digit())
                        });
                    }
                }
            }
            // The highlight lies on the shading, and the tree tells one of them.
            self.drawn |= run == Some((true, true));
        }
    }
}

/// The names of the tags that tell something, those of the older drawings last.
const TELLING: [&str; 23] = [
    "rPr",
    "shd",
    "highlight",
    "anchor",
    "background",
    "framePr",
    "textOutline",
    "textFill",
    "glow",
    "outline",
    "shadow",
    "emboss",
    "imprint",
    "shape",
    "rect",
    "roundrect",
    "line",
    "polyline",
    "oval",
    "arc",
    "curve",
    "image",
    "group",
];

/// The name of the tag that a text begins with, without its prefix.
fn local(text: &str) -> &str {
    let ends = |b: u8| matches!(b, b'>' | b' ' | b'/' | b'\t' | b'\r' | b'\n' | b'<');
    let end = text.bytes().position(ends).unwrap_or(text.len());
    let name = text.get(..end).unwrap_or_default();
    let colon = name.bytes().position(|b| b == b':');
    colon.and_then(|at| name.get(at + 1..)).unwrap_or(name)
}

#[cfg(test)]
mod tests {
    use super::Signs;

    fn signs(root: &str, xml: &str) -> Signs {
        let mut signs = Signs::default();
        signs.read(&format!(
            "<?xml version=\"1.0\"?><w:{root}>{xml}</w:{root}>"
        ));
        signs
    }

    #[test]
    fn only_what_can_lie_under_a_text_covers_the_paper() {
        let fill = r#"<w:shd w:val="clear" w:color="auto" w:fill="E5E5E5"/>"#;
        let frame = r#"<w:framePr w:wrap="around" w:y="1"/>"#;
        for bare in [
            r#"<w:p w:rsidR="00A"><w:r><w:t>position:absolute background</w:t></w:r></w:p>"#,
            r#"<w:hyperlink w:anchor="top"/><w:outlineLvl w:val="0"/><wp:inline distT="0"/>"#,
            r#"<w:shd w:val="clear" w:color="auto" w:fill="FFFFFF" w:themeFill="background1"/>"#,
            r#"<w:shd w:val="pct20" w:color="auto" w:fill="E5E5E5"/><w:shd w:val="nil"/>"#,
            r#"<w:rPr><w:outline w:val="false"/><w:shadow w:val="0"/></w:rPr>"#,
            r#"<w:rPr><w:highlight w:val="yellow"/></w:rPr><w:rPr><w:shd w:fill="E5E5E5"/></w:rPr>"#,
            r#"<w14:textOutline w14:w="0"> <w14:noFill/><w14:round/></w14:textOutline>"#,
            r#"<w:background w:color="FFFFFF"/>"#,
            r#"<wp:anchor distT="0" behindDoc="0" locked="0"/>"#,
            r#"<v:rect style="position:absolute;z-index:251658240"><v:shadow on="t"/></v:rect>"#,
            r#"<v:rect style="width:9pt;mso-position-horizontal:absolute"/>"#,
            r#"<v:group style="position:absolute;z-index:2"><v:group style="position:absolute;left:4"/><v:rect style="position:absolute;left:4"/></v:group>"#,
            fill,
            frame,
        ] {
            assert!(signs("document", bare).bare(), "{bare}");
        }
        for covering in [
            r#"<w:drawing><wp:anchor behindDoc="1">"#,
            r#"<wp:anchor distT="0">"#,
            r#"<w:background w:color="000000"/>"#,
            r#"<w:background w:color="FFFFFF"><v:background id="1"/></w:background>"#,
            r#"<v:rect style="position:absolute;width:9pt"/>"#,
            r#"<v:rect style="position:absolute;z-index:-251658240"/>"#,
            r#"<v:group style="width:9pt"/><v:rect style="position:absolute;left:4"/>"#,
            r#"<v:group style="position:absolute;left:4"><v:rect style="left:4"/></v:group>"#,
            r#"<v:group style="left:4"></v:group><v:line style="position:absolute" from="0,0"/>"#,
            r#"<w:pPr><w:shd w:val='clear' w:fill='auto' w:themeFill='accent1'/></w:pPr>"#,
            "<w:rPr><w:outline/></w:rPr>",
            r#"<w14:textOutline w14:w="9525"><w14:solidFill/><w14:noFill/></w14:textOutline>"#,
            r#"<w14:textFill><w14:noFill/></w14:textFill>"#,
            r#"<w:rPr><w:shd w:val="solid" w:color="000000" w:fill="auto"/></w:rPr>"#,
            r#"<w:rPr><w:highlight w:val="black"/><w:shd w:val="clear" w:fill="FFFFFF"/></w:rPr>"#,
            &format!("{frame}{fill}"),
        ] {
            assert!(!signs("document", covering).bare(), "{covering}");
        }
        // The text of the page lies on all that floats in its head, and the marks of lists are no text.
        let front = r#"<wp:anchor behindDoc="0"/>"#;
        assert!(!signs("hdr", front).bare() && signs("numbering", front).bare());
    }
}
