//! Letters of DOCX files in the colour of what lies under them, such as white ones on white paper. Nobody
//! who looks at the page sees them, and a file can hold orders to a language model in them. They take up
//! room on the page, so a blank is read in their place.
//!
//! The colour alone proves nothing, for white letters on a dark bar show. Under a text lies its own shading,
//! or that of its paragraph or its cell. Where the file states none it is the paper, unless something could lie
//! between them: a picture or a box behind the text, anything that floats in a head or foot of the pages, a
//! colour of the page. Then the text is read. So is a text in a box or in a cell whose fill is not known, and
//! an item of a list where a paragraph fill may apply to it. The tree tells a wrong colour for an accent of the theme
//! with a tint, so its right one has to be like the ground as well.
//!
//! All text is read where an effect of the font could draw the edges of the letters, where a fill is stated in
//! a way that the tree does not tell, and where letters could stand out of their place on the fill of another
//! text.
use super::{
    joined::Joined,
    numbering::{CLOSE, OPEN, is_on},
    package::{self, Package},
};
use bytes::Bytes;
use memchr::{memchr_iter, memchr2};
use office_oxide::ir::{DocumentIR, Element, InlineContent, List, TextSpan};
use std::{
    collections::{HashMap, HashSet},
    hash::{DefaultHasher, Hash, Hasher},
    mem::take,
};
use zip::ZipArchive;

/// Colours that differ no more than this in each part look alike, as on the pages of a PDF.
const SAME: u8 = 10;
const WHITE: [u8; 3] = [255; 3];

fn alike(colour: [u8; 3], other: [u8; 3]) -> bool {
    colour
        .into_iter()
        .zip(other)
        .all(|(part, other)| part.abs_diff(other) <= SAME)
}

/// What lies under a text.
#[derive(Clone, Copy)]
enum Under {
    /// A fill, or the paper.
    Ground(Option<[u8; 3]>),
    /// The same around an item of a list. The tree does not tell a fill of the item itself.
    Item(Option<[u8; 3]>),
    Unknown,
}

impl Under {
    /// With a fill of its own, if it has one.
    fn with(self, fill: Option<[u8; 3]>) -> Self {
        fill.map_or(self, |_| Self::Ground(fill))
    }
}

/// Leave out what nobody sees on the paper, and tell how many pieces of text that were. A head or foot that
/// several sections show counts once, and one for even pages only where these have their own.
pub(super) fn withhold(ir: &mut DocumentIR, file: &Joined<Bytes>, even: bool) -> usize {
    let mut look = Look {
        file,
        signs: None,
        in_table: false,
        edges: [false; 2],
        found: 0,
        said: DefaultHasher::new(),
    };
    let mut told = HashSet::new();
    for section in &mut ir.sections {
        look.elements(&mut section.elements, Under::Ground(None));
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
            look.elements(&mut part.content, Under::Ground(None));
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
    in_table: bool,
    edges: [bool; 2],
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
                    let (outer, edges) = (self.in_table, self.edges);
                    self.in_table = true;
                    let height = table.rows.len();
                    for (at, row) in table.rows.iter_mut().enumerate() {
                        let header = row.is_header || row.repeat_as_header;
                        for cell in &mut row.cells {
                            // Nested cells could inherit a band on the outer row.
                            let uncertain = outer || cell.row_span > 1;
                            self.edges = [
                                uncertain || at == 0 || header,
                                uncertain || at + 1 == height,
                            ];
                            let ground = Under::Unknown.with(cell.background_color);
                            self.elements(&mut cell.content, ground);
                        }
                    }
                    (self.in_table, self.edges) = (outer, edges);
                }
                Element::TextBox(text) => self.elements(&mut text.content, Under::Unknown),
                Element::Footnote(note) | Element::Endnote(note) => {
                    self.elements(&mut note.content, Under::Ground(None));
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
        let under = match under {
            Under::Ground(fill) => Under::Item(fill),
            under => under,
        };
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
        // The number of an item is in the colour of its mark, which the tree does not tell.
        if span.text.trim().is_empty() || span.text.contains([OPEN, CLOSE]) {
            return false;
        }
        let (fill, item) = match under.with(span.highlight) {
            Under::Ground(fill) => (fill, false),
            Under::Item(fill) => (fill, true),
            Under::Unknown => return false,
        };
        let ground = fill.unwrap_or(WHITE);
        alike(colour, ground) && {
            let (table, edges) = (self.in_table, self.edges);
            let signs = self.signs();
            let band = table
                && signs
                    .edges
                    .iter()
                    .zip(edges)
                    .any(|(&drawn, here)| drawn && (here || signs.conditional));
            !band && signs.prove(fill.is_none(), item, table) && signs.sunk(colour, ground)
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
    /// Some letters or what lies under them are drawn in a way that the tree does not tell.
    drawn: bool,
    /// Something can lie between the text and the paper.
    laid: bool,
    /// Some letters can stand out of their place, and so on the fill of another text.
    moved: bool,
    filled: bool,
    /// A table style can paint the letters of a cell or the whole line behind them.
    table_drawn: bool,
    /// Color or effects restricted to the first or last row.
    edges: [bool; 2],
    /// A cell explicitly selects conditional formats, independent of row position.
    conditional: bool,
    table_named: Paint,
    /// A fill in a table style cannot lie under even a displaced line if there are no tables.
    table_filled: bool,
    tables: bool,
    /// Some paragraph, or a style of paragraphs, has a fill.
    banded: bool,
    /// At least one list paragraph could have a fill, directly or by a style.
    item_band: bool,
    /// The colours of the theme that stand beside a number in the text.
    named: Paint,
    theme: Option<Theme>,
    /// The accents of the theme that letters have.
    mixed: HashSet<Mixed>,
    /// The colours that the tree tells for those, each with the least and the most of the parts of what
    /// Word can show there.
    turned: HashMap<[u8; 3], [[u8; 3]; 2]>,
}

/// The colours of a theme that can be known. One that is made from another one tells no number, and one of
/// the system goes by its name.
#[derive(Default)]
struct Theme {
    paint: Paint,
    accents: [Option<[u8; 3]>; 6],
}

impl Theme {
    /// That of the part of a theme.
    fn of<'a>(tags: impl Iterator<Item = &'a str>) -> Self {
        let (mut theme, mut name) = (Self::default(), "");
        // A name that no theme knows is not that of white.
        theme.paint.other = bit("none");
        for rest in tags {
            if let Some(end) = rest.strip_prefix('/') {
                if local(end) == "clrScheme" {
                    break;
                }
                continue;
            }
            let tag = local(rest);
            if !matches!(tag, "srgbClr" | "sysClr") {
                name = tag;
                continue;
            }
            let own = inner(rest);
            let next = rest.get(own.len() + 1..).map(str::trim_start);
            let whole = own.ends_with('/') || next.is_some_and(|next| next.starts_with("</"));
            let number = match (tag, value(own, "val")) {
                ("srgbClr", number) => number,
                (_, Some("window")) => value(own, "lastClr").filter(|number| pale(number)),
                (_, Some("windowText")) => value(own, "lastClr").filter(|number| !pale(number)),
                _ => None,
            };
            let number = number.filter(|number| whole && rgb(number).is_some());
            if let (Some(number), Some(colour)) = (number, slot(name)) {
                theme.paint.add(bit(colour), number);
                if let Some(place) = accent(colour) {
                    theme.accents[place] = rgb(number);
                }
            }
        }
        theme
    }

    /// Only what both tell is known.
    fn meet(&mut self, other: &Self) {
        self.paint.white &= other.paint.white;
        self.paint.other &= other.paint.other;
        for (accent, other) in self.accents.iter_mut().zip(other.accents) {
            *accent = accent.filter(|_| *accent == other);
        }
    }
}

/// An accent of the theme, with its tint or shade and the number beside it.
#[derive(PartialEq, Eq, Hash)]
struct Mixed {
    accent: usize,
    tint: Option<u8>,
    shade: Option<u8>,
    number: Option<[u8; 3]>,
}

impl Mixed {
    /// The colour that the shared reader makes of an accent. Its tint goes the wrong way: that of FF, which
    /// changes nothing, gives white.
    fn told(&self, accent: [u8; 3]) -> [u8; 3] {
        let [tint, shade] = [self.tint.unwrap_or(0), self.shade.unwrap_or(255)];
        let [tint, shade] = [tint, shade].map(|part| f64::from(part) / 255.);
        accent.map(|part| {
            let part = f64::from(part) * shade;
            (part + (255. - part) * tint).round() as u8
        })
    }

    /// The colour that Word makes of it ([ECMA-376] 17.3.2.6): another lightness of the same hue and
    /// saturation.
    fn shown(&self, accent: [u8; 3]) -> [u8; 3] {
        let parts = accent.map(|part| f64::from(part) / 255.);
        let [least, most] = [f64::min, f64::max].map(|of| of(of(parts[0], parts[1]), parts[2]));
        let light = (least + most) / 2.;
        let part = |of: Option<u8>| f64::from(of.unwrap_or(255)) / 255.;
        let (tint, shade) = (part(self.tint), part(self.shade));
        let new = (light * tint + 1. - tint) * shade;
        // How far from grey the parts can lie at a lightness.
        let room = |light: f64| 1. - (2. * light - 1.).abs();
        let scale = match room(light) > 0. {
            true => room(new) / room(light),
            false => 0.,
        };
        parts.map(|part| ((new + (part - light) * scale) * 255.).round() as u8)
    }
}

/// Colours of a theme, a bit for each, that are white and that are not.
#[derive(Clone, Copy, Default)]
struct Paint {
    white: u16,
    other: u16,
}

impl Paint {
    fn add(&mut self, colour: u16, number: &str) {
        let kind = if pale(number) {
            &mut self.white
        } else {
            &mut self.other
        };
        *kind |= colour;
    }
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
        signs.mix();
        Some(signs)
    }

    /// Works out the colours of the accents, once all parts are read.
    fn mix(&mut self) {
        for mixed in take(&mut self.mixed) {
            let accent = self.theme.as_ref().map(|theme| theme.accents[mixed.accent]);
            self.drawn |= accent == Some(None);
            // Without a theme nobody knows the colour, and the shared reader takes the number for it.
            let shown = match accent.flatten() {
                Some(accent) => [Some(mixed.shown(accent)), mixed.number],
                None => [Some([0; 3]), Some(WHITE)],
            };
            for from in [accent.flatten(), mixed.number].into_iter().flatten() {
                let ends = self.turned.entry(mixed.told(from));
                let [least, most] = ends.or_insert([WHITE, [0; 3]]);
                for shown in shown.into_iter().flatten() {
                    for (i, part) in shown.into_iter().enumerate() {
                        least[i] = least[i].min(part);
                        most[i] = most[i].max(part);
                    }
                }
            }
        }
    }

    /// Whether letters of a colour that the tree tells are surely no other colour than their ground, which is
    /// like that.
    fn sunk(&self, told: [u8; 3], ground: [u8; 3]) -> bool {
        let ends = self.turned.get(&told);
        ends.is_none_or(|ends| ends.iter().all(|&end| alike(end, ground)))
    }

    /// Whether nothing but what the tree tells can lie under a text on the paper or on a fill, and under an
    /// item of a list.
    fn prove(&self, paper: bool, item: bool, table: bool) -> bool {
        let covered = self.laid && paper || self.banded && self.item_band && item;
        let in_cells = self.table_drawn || self.outdated(self.table_named);
        let filled = self.filled
            || self.tables && (self.table_filled || in_cells || self.edges.contains(&true));
        !(self.drawn
            || self.outdated(self.named)
            || self.moved && filled
            || covered
            || table && in_cells)
    }

    /// Whether a number stands beside a colour of the theme that is not its own. Word shows the colour of the
    /// theme, and the tree tells the number.
    fn outdated(&self, named: Paint) -> bool {
        let light = bit("light1");
        let usual = Paint {
            white: light,
            other: !light,
        };
        let theme = self.theme.as_ref().map_or(usual, |theme| theme.paint);
        named.white & !theme.white != 0 || named.other & !theme.other != 0
    }

    /// Notes the number of a colour beside its name in the theme. A shade of white is no white.
    fn note(&mut self, number: &str, name: &str, shade: bool, table: bool) {
        let (drawn, named) = if table {
            (&mut self.table_drawn, &mut self.table_named)
        } else {
            (&mut self.drawn, &mut self.named)
        };
        if shade {
            *drawn |= pale(number);
        } else {
            named.add(bit(name), number);
        }
    }

    fn read(&mut self, xml: &str) {
        let mut tags = memchr_iter(b'<', xml.as_bytes()).filter_map(|at| xml.get(at + 1..));
        let root = tags.find(|tag| !tag.starts_with(['?', '!'])).map(local);
        // The marks of a list have a look of their own, but a level can give its items a fill.
        if root == Some("numbering") {
            // A level can name a style without its paragraphs naming it again.
            self.item_band |=
                xml.contains("styleLink") || xml.contains("numStyleLink") || xml.contains("pStyle");
            if xml.contains("shd") {
                self.banded = true;
                self.item_band = true;
            }
            return;
        }
        if root == Some("theme") {
            let own = Theme::of(tags);
            match &mut self.theme {
                Some(theme) => theme.meet(&own),
                None => self.theme = Some(own),
            }
            return;
        }
        let (body, sheet) = (root == Some("document"), root == Some("styles"));
        let (mut groups, mut run, mut paragraph) = (0_usize, None, false);
        // Whether the tree does not tell the fill of the style that these tags belong to, or that of its
        // letters: the usual look of all text, what a table gives to its text, and the letters of headings.
        let (mut usual, mut letters) = (false, false);
        let (mut table, mut cell) = (false, false);
        let mut edge = None;
        let (mut numbered, mut styled) = (false, false);
        for rest in tags {
            if let Some(end) = rest.strip_prefix('/') {
                if groups > 0 || paragraph || run.is_some() || table || cell {
                    match local(end) {
                        "group" => groups = groups.saturating_sub(1),
                        "rPr" => run = None,
                        "pPr" => paragraph = false,
                        "style" => {
                            table = false;
                            edge = None;
                        }
                        "tblStylePr" => edge = None,
                        "tcPr" | "tblPr" | "tblPrEx" => cell = false,
                        _ => {}
                    }
                }
                continue;
            }
            let name = local(rest);
            if !telling(name) {
                continue;
            }
            let tag = inner(rest);
            let empty = tag.ends_with('/');
            let of = |name: &str| value(tag, name);
            match name {
                // What stands before the text, or beside it, lies under none. All of a head or foot lies
                // under the text of the page.
                "anchor" => self.laid |= !body || is_on(of("behindDoc")),
                "background" => {
                    let white = of("color") == Some("FFFFFF") && of("themeColor").is_none();
                    self.laid |= !white || !empty;
                }
                "framePr" => self.moved = true,
                "tbl" => self.tables = true,
                "cnfStyle" => self.conditional = true,
                "tblStylePr" if table && !empty => {
                    edge = match of("type") {
                        Some("firstRow") => Some(0),
                        Some("lastRow") => Some(1),
                        _ => None,
                    };
                }
                "tcPr" | "tblPr" | "tblPrEx" => cell = !empty,
                "tblpPr" => self.moved |= !body,
                // Below zero, the text can begin on the head of the page.
                "pgMar" => {
                    let below = |side| of(side).is_some_and(|size| size.starts_with('-'));
                    self.moved |= below("top") || below("bottom");
                }
                // Letters stand out of a line of less than twelve points or less than one line.
                "spacing" => {
                    let full = |line: &str| line.parse().is_ok_and(|line: i32| line >= 240);
                    self.moved |= of("line").is_some_and(|line| !full(line))
                        && of("lineRule") != Some("atLeast");
                }
                "position" => self.moved |= of("val") != Some("0"),
                "rPr" => run = (!empty).then_some((false, false)),
                "pPr" => {
                    // A nested set of properties can describe an earlier revision.
                    self.item_band |= paragraph;
                    paragraph = !empty;
                    (numbered, styled) = (false, false);
                }
                "pStyle" if paragraph => styled = true,
                "numPr" => {
                    // A style can make an otherwise plain paragraph an item.
                    self.item_band |= sheet || !paragraph;
                    numbered = true;
                }
                "pPrDefault" | "rPrDefault" => (usual, letters) = (true, true),
                "style" if sheet => {
                    let default = of("default").is_some_and(|on| is_on(Some(on)));
                    self.item_band |= of("type") == Some("numbering");
                    table = !empty && of("type") == Some("table");
                    usual = default;
                    letters = default || of("type") != Some("character");
                }
                "textOutline" => {
                    let next = rest.get(tag.len() + 1..).map(str::trim_start);
                    let line = next.and_then(|next| next.strip_prefix('<')).map(local);
                    self.drawn |= line != Some("noFill");
                }
                "textFill" | "glow" | "props3d" => self.drawn = true,
                "outline" | "shadow" | "emboss" | "imprint" | "effect" => {
                    let kind = of("val");
                    let effect = run.is_some() && is_on(kind) && kind != Some("none");
                    if let Some(at) = edge {
                        self.edges[at] |= effect;
                    } else {
                        self.drawn |= effect;
                    }
                }
                "color" if run.is_some() => {
                    if let Some(at) = edge
                        && of("themeColor").is_some()
                    {
                        self.edges[at] = true;
                        continue;
                    }
                    let number = of("val").filter(|number| number.len() == 6);
                    let name = of("themeColor");
                    let [tint, shade] = [of("themeTint"), of("themeShade")];
                    if let Some(accent) = name.and_then(accent) {
                        let part = |text: &str| u8::from_str_radix(text, 16).ok();
                        let mixed = Mixed {
                            accent,
                            tint: tint.and_then(part),
                            shade: shade.and_then(part),
                            number: number.and_then(rgb),
                        };
                        self.drawn |= mixed.tint.is_some() != tint.is_some()
                            || mixed.shade.is_some() != shade.is_some();
                        self.mixed.insert(mixed);
                    } else if let (Some(number), Some(name)) = (number, name) {
                        self.note(number, name, shade.is_some(), false);
                    }
                    // The shared reader can know a name that Word does not.
                    self.drawn |=
                        name.is_some_and(|name| bit(name) == bit("none") && name != "none");
                }
                // The names of the theme's colours can stand for others.
                "clrSchemeMapping" => {
                    let usual = [
                        (":bg1", "light1"),
                        (":t1", "dark1"),
                        (":bg2", "light2"),
                        (":t2", "dark2"),
                    ];
                    self.drawn |= usual.iter().any(|(name, colour)| of(name) != Some(colour));
                }
                "highlight" => {
                    if let Some((lit, _)) = &mut run {
                        *lit = !matches!(of("val"), Some("white" | "none"));
                        if table {
                            if let Some(at) = edge {
                                self.edges[at] |= *lit;
                            } else {
                                self.table_drawn |= *lit;
                            }
                        } else {
                            self.drawn |= *lit && letters;
                        }
                    }
                }
                "shd" => {
                    let name = of("fill").filter(|fill| *fill != "auto");
                    let fill = name.filter(|fill| fill.len() == 6);
                    let pattern = !matches!(of("val"), None | Some("clear" | "nil"));
                    let theme = of("themeFill");
                    // The tree tells a fill by its number alone, and no pattern under a run.
                    let unknown = fill.is_none() && (name.is_some() || theme.is_some());
                    let in_table = table || cell;
                    if let (Some(fill), Some(theme)) = (fill, theme) {
                        if let Some(at) = edge {
                            self.edges[at] = true;
                        } else {
                            self.note(fill, theme, of("themeFillShade").is_some(), in_table);
                        }
                    }
                    let filled = pattern || unknown || !fill.is_none_or(pale);
                    if in_table {
                        self.table_filled |= filled;
                        let uncertain = unknown || filled && (paragraph || run.is_some());
                        if let Some(at) = edge {
                            self.edges[at] |= uncertain;
                        } else {
                            self.table_drawn |= uncertain;
                        }
                        continue;
                    }
                    self.filled |= filled;
                    self.drawn |= unknown;
                    if let Some((_, shaded)) = &mut run {
                        *shaded = fill.is_some();
                        self.drawn |= pattern || filled && letters;
                    } else if paragraph {
                        self.banded |= filled;
                        styled |= filled;
                        self.drawn |= filled && usual;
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
            self.item_band |= paragraph && numbered && styled;
            // The highlight lies on the shading, and the tree tells one of them.
            if run == Some((true, true)) {
                if let Some(at) = edge {
                    self.edges[at] = true;
                } else {
                    self.drawn = true;
                }
            }
        }
    }
}

/// The bit of a colour of the theme, by its name in a text.
fn bit(name: &str) -> u16 {
    1 << match name {
        "text1" | "dark1" => 0,
        "background1" | "light1" => 1,
        "text2" | "dark2" => 2,
        "background2" | "light2" => 3,
        "hyperlink" => 10,
        "followedHyperlink" => 11,
        name => accent(name).map_or(12, |place| 4 + place),
    }
}

/// The name that a text has for a colour of the theme, by its name in the theme itself.
fn slot(name: &str) -> Option<&str> {
    Some(match name {
        "dk1" => "dark1",
        "lt1" => "light1",
        "dk2" => "dark2",
        "lt2" => "light2",
        "hlink" => "hyperlink",
        "folHlink" => "followedHyperlink",
        name => accent(name).map(|_| name)?,
    })
}

/// Which of the six accents this is.
fn accent(name: &str) -> Option<usize> {
    let place = name.strip_prefix("accent")?;
    ["1", "2", "3", "4", "5", "6"]
        .iter()
        .position(|one| *one == place)
}

/// The parts of a number of a colour.
fn rgb(number: &str) -> Option<[u8; 3]> {
    let digits = number.len() == 6 && number.bytes().all(|b| b.is_ascii_hexdigit());
    let number = u32::from_str_radix(number, 16).ok().filter(|_| digits)?;
    let [_, red, green, blue] = number.to_be_bytes();
    Some([red, green, blue])
}

/// Whether a number is that of white, or of a colour that looks like it.
fn pale(number: &str) -> bool {
    let near = |part: &[u8]| matches!(part, [b'F' | b'f', next] if *next >= b'5');
    number.as_bytes().chunks(2).all(near)
}

/// Whether a tag of this name tells something. The names of the older drawings stand last.
fn telling(name: &str) -> bool {
    matches!(
        name,
        "rPr"
            | "pPr"
            | "pStyle"
            | "numPr"
            | "color"
            | "spacing"
            | "shd"
            | "highlight"
            | "position"
            | "anchor"
            | "background"
            | "framePr"
            | "tbl"
            | "cnfStyle"
            | "tblStylePr"
            | "tcPr"
            | "tblPr"
            | "tblPrEx"
            | "tblpPr"
            | "pgMar"
            | "clrSchemeMapping"
            | "textOutline"
            | "textFill"
            | "glow"
            | "props3d"
            | "outline"
            | "shadow"
            | "emboss"
            | "imprint"
            | "effect"
            | "style"
            | "pPrDefault"
            | "rPrDefault"
            | "shape"
            | "rect"
            | "roundrect"
            | "line"
            | "polyline"
            | "oval"
            | "arc"
            | "curve"
            | "image"
            | "group"
    )
}

/// The tag that a text begins with. A part that nobody else reads may hold tags without an end.
fn inner(text: &str) -> &str {
    let end = memchr2(b'<', b'>', text.as_bytes()).unwrap_or(text.len());
    text.get(..end).unwrap_or_default()
}

/// The value of the first attribute of a tag whose name ends like this.
fn value<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let (_, value) = memchr_iter(b'=', tag.as_bytes())
        .filter_map(|at| tag.split_at_checked(at))
        .find(|(before, _)| before.trim_end().ends_with(name))?;
    value.split(['"', '\'']).nth(1)
}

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
    use super::{Mixed, Signs, WHITE, accent, alike, rgb};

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
        let low = r#"<w:spacing w:before="0" w:line="20" w:lineRule="exact"/>"#;
        for bare in [
            r#"<w:p w:rsidR="00A"><w:r><w:t>position:absolute background</w:t></w:r></w:p>"#,
            r#"<w:hyperlink w:anchor="top"/><w:outlineLvl w:val="0"/><wp:inline distT="0"/>"#,
            r#"<w:shd w:val="clear" w:color="auto" w:fill="FFFFFF" w:themeFill="background1"/>"#,
            r#"<w:shd w:val="pct20" w:color="auto" w:fill="E5E5E5"/><w:shd w:val="nil"/>"#,
            r#"<w:shd w:fill="D9D9D9" w:themeFill="background1" w:themeFillShade="D9"/>"#,
            r#"<w:rPr><w:color w:val="ffffff" w:themeColor="background1"/></w:rPr>"#,
            r#"<w:rPr><w:color w:val="BFBFBF" w:themeColor="background1" w:themeShade="BF"/></w:rPr>"#,
            r#"<w:rPr><w:color w:val="1F3864" w:themeColor="text2"/><w:color w:val="auto"/></w:rPr>"#,
            r#"<w:rPr><w:color w:val="7F7F7F" w:themeColor="text1" w:themeTint="80"/></w:rPr>"#,
            r#"<w:rPr><w:color w:val="E36C0A" w:themeColor="accent6" w:themeShade="BF"/></w:rPr>"#,
            r#"<w:shd w:fill="FBD4B4" w:themeFill="accent6" w:themeFillTint="66"/>"#,
            r#"<w:top w:val="single" w:color="FFFFFF" w:themeColor="text1"/><w:clrSchemeMapping w:accent1="accent1" w:bg1="light1" w:t1="dark1" w:bg2="light2" w:t2="dark2"/>"#,
            r#"<w:rPr><w:outline w:val="false"/><w:shadow w:val="0"/></w:rPr>"#,
            r#"<w:rPr><w:highlight w:val="yellow"/></w:rPr><w:rPr><w:shd w:fill="E5E5E5"/></w:rPr>"#,
            r#"<w14:textOutline w14:w="0"> <w14:noFill/><w14:round/></w14:textOutline>"#,
            r#"<w:rPr><w:effect w:val="none"/></w:rPr><w:pgMar w:top="0" w:left="-9"/>"#,
            r#"<wps:style><a:lnRef idx="0"/></wps:style><w:rPr><w:shd w:fill="E5E5E5"/></w:rPr>"#,
            r#"<w:background w:color="FFFFFF"/>"#,
            r#"<wp:anchor distT="0" behindDoc="0" locked="0"/>"#,
            r#"<v:rect style="position:absolute;z-index:251658240"><v:shadow on="t"/></v:rect>"#,
            r#"<v:rect style="width:9pt;mso-position-horizontal:absolute"/>"#,
            r#"<v:group style="position:absolute;z-index:2"><v:group style="position:absolute;left:4"/><v:rect style="position:absolute;left:4"/></v:group>"#,
            fill,
            frame,
            low,
            &format!(r#"{fill}<w:tblpPr w:tblpY="1"/><w:position w:val="0"/>"#),
            &format!(
                r#"{fill}<w:spacing w:line="240" w:lineRule="exact"/><w:spacing w:after="9"/>"#
            ),
            &format!(r#"{fill}<w:spacing w:line="20" w:lineRule="atLeast"/>"#),
        ] {
            assert!(signs("document", bare).prove(true, false, false), "{bare}");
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
            r#"<w:rPr><w:effect w:val="lights"/></w:rPr>"#,
            r#"<w:rPr><w:shd w:fill="black"/></w:rPr>"#,
            r#"<w:pPr><w:shd w:val="clear" w:fill="FFFFFF" w:themeFill="text1"/></w:pPr>"#,
            r#"<w:rPr><w:color w:val="FFFFFF" w:themeColor="text1"/></w:rPr>"#,
            r#"<w:rPr><w:color w:val="FDFDFD" w:themeColor="light1" w:themeShade="80"/></w:rPr>"#,
            r#"<w:rPr><w:color w:themeColor="background1" w:val="000000"/></w:rPr>"#,
            r#"<w:rPr><w:color w:val="F79646" w:themeColor="accent6" w:themeTint="1.0"/></w:rPr>"#,
            r#"<w:rPr><w:color w:val="000000" w:themeColor="lt1"/></w:rPr>"#,
            r#"<w:clrSchemeMapping w:bg1="dark1" w:t1="light1" w:bg2="light2" w:t2="dark2"/>"#,
            r#"<w:clrSchemeMapping w:bg1="light1" w:t1="light1" w:bg2="light2" w:t2="dark2"/>"#,
            &format!("{frame}{fill}"),
            &format!("{low}{fill}"),
            &format!(r#"{fill}<w:spacing w:line="120" w:lineRule="auto"/>"#),
            &format!(r#"{fill}<w:rPr><w:position w:val="-6"/></w:rPr>"#),
            &format!(r#"{fill}<w:pgMar w:top="-1440"/>"#),
        ] {
            assert!(
                !signs("document", covering).prove(true, false, false),
                "{covering}"
            );
        }
        // The text of the page lies on all that floats in its head, and the marks of lists are no text.
        let front = r#"<wp:anchor behindDoc="0"/>"#;
        assert!(!signs("hdr", front).prove(true, false, false));
        assert!(!signs("hdr", &format!("{fill}<w:tblpPr/>")).prove(true, false, false));
        assert!(signs("numbering", front).prove(true, true, false));
    }

    #[test]
    fn a_number_counts_beside_its_own_colour_of_the_theme() {
        let letters = |number: &str, name: &str| {
            format!(r#"<w:rPr><w:color w:val="{number}" w:themeColor="{name}"/></w:rPr>"#)
        };
        let fill = r#"<w:shd w:val="clear" w:fill="FFFFFF" w:themeFill="background1"/>"#.to_owned();
        for (light, own, xml) in [
            ("FFFFFF", true, letters("FFFFFF", "background1")),
            ("FFFFFF", true, letters("FFFFFF", "background2")),
            ("FFFFFF", false, letters("FFFFFF", "text1")),
            ("FFFFFF", false, letters("000000", "background1")),
            ("CCE8CF", true, letters("CCE8CF", "background1")),
            ("CCE8CF", false, letters("FFFFFF", "background1")),
            ("CCE8CF", true, letters("000000", "none")),
            ("window", false, letters("FFFFFF", "background1")),
            ("", false, letters("FFFFFF", "background1")),
            ("000000", false, fill.clone()),
            ("FFFFFF", true, fill),
        ] {
            let theme = format!(
                r#"<a:theme><a:clrScheme><a:dk1><a:sysClr val="windowText" lastClr="000000"/></a:dk1><a:lt1><a:srgbClr val="{light}"/></a:lt1><a:lt2><a:sysClr val="window" lastClr="FFFFFF"></a:sysClr></a:lt2></a:clrScheme><a:lt1><a:srgbClr val="123456"/></a:lt1></a:theme>"#
            );
            let mut signs = signs("document", &xml);
            signs.read(&theme);
            assert_eq!(signs.prove(true, false, false), own, "{light} {xml}");
        }
        // Two themes that differ tell nothing about the colour.
        let mut signs = signs("document", &letters("FFFFFF", "background1"));
        for (light, own) in [("FFFFFF", true), ("7F7F7F", false)] {
            signs.read(&format!(
                r#"<a:theme><a:clrScheme><a:lt1><a:srgbClr val="{light}"/></a:lt1></a:clrScheme></a:theme>"#
            ));
            assert_eq!(signs.prove(true, false, false), own);
        }
    }

    #[test]
    fn a_theme_tells_no_number_of_a_colour_that_is_made_or_belongs_to_the_system() {
        for (light, own) in [
            (r#"<a:srgbClr val="FFFFFF"/>"#, true),
            (r#"<a:srgbClr val="FFFFFF"> </a:srgbClr>"#, true),
            (
                r#"<a:srgbClr val="FFFFFF"><a:lumMod val="50000"/></a:srgbClr>"#,
                false,
            ),
            (r#"<a:sysClr val="window" lastClr="FFFFFF"/>"#, true),
            (r#"<a:sysClr val="window" lastClr="000000"/>"#, false),
            (r#"<a:sysClr val="windowText" lastClr="FFFFFF"/>"#, false),
            (r#"<a:sysClr val="menu" lastClr="FFFFFF"/>"#, false),
        ] {
            let letters = r#"<w:rPr><w:color w:val="FFFFFF" w:themeColor="background1"/></w:rPr>"#;
            let mut signs = signs("document", letters);
            signs.read(&format!(
                "<a:theme><a:clrScheme><a:lt1>{light}</a:lt1></a:clrScheme></a:theme>"
            ));
            assert_eq!(signs.prove(true, false, false), own, "{light}");
        }
    }

    #[test]
    fn a_tint_or_a_shade_of_an_accent_is_the_colour_that_word_writes() {
        // Beside each accent stand its colours in the list of Word, lighter by 80, 60 and 40 % and darker by
        // 25 and 50 %.
        for (accent, numbers) in [
            ("4F81BD", ["DBE5F1", "B8CCE4", "95B3D7", "365F91", "243F60"]),
            ("F79646", ["FDE9D9", "FBD4B4", "FABF8F", "E36C0A", "974706"]),
            ("FFC000", ["FFF2CC", "FFE599", "FFD966", "BF8F00", "7F5F00"]),
            ("A5A5A5", ["EDEDED", "DBDBDB", "C9C9C9", "7B7B7B", "525252"]),
        ] {
            let parts = [
                (Some(0x33), None),
                (Some(0x66), None),
                (Some(0x99), None),
                (None, Some(0xbf)),
                (None, Some(0x7f)),
            ];
            for ((tint, shade), number) in parts.into_iter().zip(numbers) {
                let mixed = Mixed {
                    accent: 0,
                    tint,
                    shade,
                    number: None,
                };
                let shown = mixed.shown(rgb(accent).unwrap());
                let far = |(part, other): (u8, u8)| part.abs_diff(other);
                let far = shown.into_iter().zip(rgb(number).unwrap()).map(far).max();
                assert!(far <= Some(1), "{accent} {number} {shown:?}");
            }
        }
        // Black and white have no hue.
        for (light, tint, own) in [(0, 0x80, 127), (255, 0x80, 255), (0, 0xff, 0)] {
            let mixed = Mixed {
                accent: 0,
                tint: Some(tint),
                shade: None,
                number: None,
            };
            assert_eq!(mixed.shown([light; 3]), [own; 3]);
        }
    }

    #[test]
    fn letters_in_a_tint_are_left_out_only_where_all_that_is_known_of_them_is_like_the_ground() {
        const PLACE: usize = 5;
        assert_eq!(accent("accent6"), Some(PLACE));
        let theme = |number: &str| {
            format!(
                r#"<a:theme><a:clrScheme><a:accent6><a:srgbClr val="{number}"/></a:accent6></a:clrScheme></a:theme>"#
            )
        };
        let letters = |number: &str, tint: &str| {
            format!(
                r#"<w:rPr><w:color w:val="{number}" w:themeColor="accent6" w:themeTint="{tint}"/></w:rPr>"#
            )
        };
        for (accent, number, tint, white) in [
            // The tree tells white for a tint that changes nothing.
            ("F79646", "F79646", 0xff, false),
            ("F79646", "F79646", 0xfa, false),
            ("F79646", "FFFFFF", 0xff, false),
            ("FFFFFF", "F79646", 0xff, false),
            ("FFFFFF", "FFFFFF", 0xff, true),
            ("FFFFFF", "FFFFFF", 0x80, true),
        ] {
            let mut signs = signs("document", &letters(number, &format!("{tint:02X}")));
            signs.read(&theme(accent));
            signs.mix();
            assert!(signs.prove(true, false, false));
            let mixed = Mixed {
                accent: PLACE,
                tint: Some(tint),
                shade: None,
                number: rgb(number),
            };
            let told = mixed.told(rgb(accent).unwrap());
            assert!(alike(told, WHITE));
            assert_eq!(signs.sunk(told, WHITE), white, "{accent} {number} {tint}");
            // Nothing is known of the letters of another colour.
            assert!(signs.sunk([250; 3], WHITE));
        }
        // Without a theme the tree takes the number, and with two that differ nothing is known.
        for (number, tint) in [("F79646", "FF"), ("FFFFFF", "FF"), ("FFFFFF", "99")] {
            let mut signs = signs("document", &letters(number, tint));
            signs.mix();
            assert!(signs.prove(true, false, false) && !signs.sunk(WHITE, WHITE));
        }
        let mut signs = Signs::default();
        signs.read(&format!(
            "<w:document>{}</w:document>",
            letters("F79646", "FF")
        ));
        for number in ["F79646", "4F81BD"] {
            signs.read(&theme(number));
        }
        signs.mix();
        assert!(!signs.prove(true, false, false));
    }

    #[test]
    fn a_fill_that_the_tree_does_not_tell_proves_nothing() {
        let fill = r#"<w:shd w:val="clear" w:color="auto" w:fill="E5E5E5"/>"#;
        let (line, letters) = (
            format!("<w:pPr>{fill}</w:pPr>"),
            format!("<w:rPr>{fill}</w:rPr>"),
        );
        let style = |look: &str, xml: &str| format!("<w:style {look}>{xml}</w:style>");
        // For a text that is no item of a list, and for an item
        for (root, xml, text, item) in [
            (
                "document",
                format!("<w:pPr>{letters}</w:pPr>{fill}"),
                true,
                true,
            ),
            ("document", line.clone(), true, true),
            (
                "document",
                format!("<w:pPr>{fill}<w:numPr/></w:pPr>"),
                true,
                false,
            ),
            ("numbering", line.clone(), true, false),
            ("styles", style(r#"w:type="paragraph""#, &line), true, true),
            (
                "styles",
                style(r#"w:type="character""#, &letters),
                true,
                true,
            ),
            (
                "styles",
                style(r#"w:type="paragraph""#, &letters),
                false,
                false,
            ),
            ("styles", style(r#"w:type="table""#, &line), true, true),
            (
                "styles",
                style(r#"w:type="table""#, &format!("<w:tcPr>{fill}</w:tcPr>")),
                true,
                true,
            ),
            (
                "styles",
                style(r#"w:type="paragraph" w:default="1""#, &line),
                false,
                false,
            ),
            (
                "styles",
                format!("<w:pPrDefault>{line}</w:pPrDefault>"),
                false,
                false,
            ),
        ] {
            let signs = signs(root, &xml);
            assert_eq!(
                (
                    signs.prove(true, false, false),
                    signs.prove(true, true, false)
                ),
                (text, item),
                "{xml}"
            );
        }
    }
}
