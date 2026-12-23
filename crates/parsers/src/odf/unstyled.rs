//! Which paragraphs of a text document are headings, where the file does not say it or says it of
//! text. The paragraphs of the body are read before they are written: what each of them says, and
//! how its styles let it look.
use super::{
    Element, Map, NESTING, Script, Styles, attr, is_drawing, level_of, lists, object_formula,
    points, script, tag, vanishes,
};
use crate::looks::{self, Kind, Line, Run};
use crate::tree::NodeId;
use lists::Place;
use memchr::memmem;

/// What a paragraph is, in place of what the file says.
pub(super) enum Is<'a> {
    /// A heading with its level, and the paragraphs below that are its next lines
    Heading(u8, Vec<Element<'a>>),
    /// One of those lines
    GoesOn,
    Text,
}

/// The size of letters: in points, or beside those of the parent.
#[derive(Clone, Copy)]
enum Size {
    Points(f32),
    Share(f32),
}

/// What a style says of how text looks. What it leaves out, its parent says.
#[derive(Clone, Copy, Default)]
struct Look {
    bold: Option<bool>,
    italic: Option<bool>,
    underlined: Option<bool>,
    capitals: Option<bool>,
    raised: Option<bool>,
    centred: Option<bool>,
    size: Option<Size>,
    color: Option<Option<[u8; 3]>>,
}

impl Look {
    /// Take what an attribute says.
    fn read(&mut self, name: &str, value: &str) {
        match name {
            "font-weight" => {
                let heavy = value.parse().is_ok_and(|weight: u16| weight >= 600);
                self.bold = Some(value == "bold" || heavy);
            }
            "font-style" => self.italic = Some(value != "normal"),
            "text-underline-style" => self.underlined = Some(value != "none"),
            "text-transform" => self.capitals = Some(value == "uppercase"),
            "text-position" => {
                let moved = !value.starts_with("0%");
                self.raised = Some(moved && script(value) == Some(Script::Raised));
            }
            "text-align" => self.centred = Some(value == "center"),
            "font-size" => {
                let share = value.strip_suffix('%').and_then(|share| share.parse().ok());
                let share = share.map(|share: f32| Size::Share(share / 100.));
                self.size = share.or_else(|| points(value).map(Size::Points));
            }
            "color" => {
                let digits = value.strip_prefix('#').filter(|digits| digits.len() == 6);
                let number = digits.and_then(|digits| u32::from_str_radix(digits, 16).ok());
                self.color = Some(number.map(|number| {
                    let [_, red, green, blue] = number.to_be_bytes();
                    [red, green, blue]
                }));
            }
            _ => {}
        }
    }

    fn or(self, parent: Self) -> Self {
        let size = match (self.size, parent.size) {
            (Some(Size::Share(own)), Some(Size::Share(size))) => Some(Size::Share(own * size)),
            (Some(Size::Share(own)), Some(Size::Points(size))) => Some(Size::Points(own * size)),
            (own, size) => own.or(size),
        };
        Self {
            bold: self.bold.or(parent.bold),
            italic: self.italic.or(parent.italic),
            underlined: self.underlined.or(parent.underlined),
            capitals: self.capitals.or(parent.capitals),
            raised: self.raised.or(parent.raised),
            centred: self.centred.or(parent.centred),
            size,
            color: self.color.or(parent.color),
        }
    }

    fn run(&self, link: bool) -> Run {
        let is = |said: Option<bool>| said == Some(true);
        Run {
            bold: is(self.bold),
            italic: is(self.italic),
            underlined: is(self.underlined),
            link,
            capitals: is(self.capitals),
            raised: is(self.raised),
            size: match self.size {
                Some(Size::Points(size)) => (size * 2.).round() as u32,
                _ => 0,
            },
            color: self.color.flatten(),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Family {
    Paragraph,
    Text,
}

impl Family {
    const NAMES: [&str; 2] = ["paragraph", "text"];

    fn of(name: &str) -> Option<Self> {
        match name {
            "paragraph" => Some(Self::Paragraph),
            "text" => Some(Self::Text),
            _ => None,
        }
    }
}

/// So many parents of a style are read.
const PARENTS: usize = 32;

/// What is known of a style with all its parents, and for a paragraph with what holds for all of them.
#[derive(Clone, Copy, Default)]
struct Known {
    look: Look,
    /// The first of them that the document shares is the one that the paragraph was given. It is for the
    /// title of the document.
    title: bool,
    /// One of them is for the title of a table or a picture.
    caption: bool,
}

/// So many shared styles are looked for one by one. Most documents use a few of them.
const ASKED: usize = 8;

/// The shared styles in a file that was not read as a whole, each with its text from its tag on.
#[derive(Default)]
struct Written<'a> {
    /// The text of all of them
    group: &'a str,
    /// How many were looked for one by one
    asked: usize,
    /// All of them, once that was too often
    all: [Map<&'a str, &'a str>; 2],
}

impl<'a> Written<'a> {
    fn of(common: &'a str) -> Self {
        // The automatic styles beside them belong to the heads and feet of pages.
        let tag = memmem::Finder::new(":styles>");
        let start = tag.find(common.as_bytes());
        let rest = start.map_or("", |start| &common[start + 1..]);
        let end = tag.find(rest.as_bytes()).unwrap_or(rest.len());
        Self {
            group: &rest[..end],
            ..Self::default()
        }
    }

    /// What holds for all paragraphs.
    fn base(&self) -> Option<&'a str> {
        let mut places = memmem::find_iter(self.group.as_bytes(), ":default-style ");
        places.find_map(|at| {
            let style = &self.group[at + 1..];
            let family = Keys(style).find(|(key, _)| *key == "family");
            family.filter(|(_, of)| *of == "paragraph").map(|_| style)
        })
    }

    fn get(&mut self, family: Family, name: &str) -> Option<&'a str> {
        if self.asked < ASKED {
            self.asked += 1;
            let key = format!(":name=\"{name}\"");
            let places = memmem::find_iter(self.group.as_bytes(), &key);
            // Styles of other families and lists can have the same name.
            let found = places.take(ASKED).find_map(|at| {
                let style = &self.group[self.group[..at].rfind('<')? + 1..];
                (named(style) == Some((family, name))).then_some(style)
            });
            if found.is_some() {
                return found;
            }
            self.asked = ASKED;
        }
        if self.asked == ASKED {
            self.asked += 1;
            for at in memchr::memchr_iter(b'<', self.group.as_bytes()) {
                let style = &self.group[at + 1..];
                if let Some((family, own)) = named(style) {
                    self.all[family as usize].entry(own).or_insert(style);
                }
            }
        }
        self.all[family as usize].get(name).copied()
    }
}

/// The family and the name of a style. The text begins behind the sign that opens its tag.
fn named(style: &str) -> Option<(Family, &str)> {
    if name_of(style) != "style" || style.starts_with('/') {
        return None;
    }
    let (mut family, mut own) = (None, None);
    for (key, value) in Keys(style) {
        match key {
            "family" => family = Some(Family::of(value)?),
            "name" => own = Some(value),
            _ => continue,
        }
        if family.is_some() && own.is_some() {
            break;
        }
    }
    family.zip(own)
}

/// The looks of the styles of paragraphs and of text, of each family by its own.
struct Looks<'a, 's> {
    styles: &'s Styles<'a>,
    written: Written<'a>,
    known: [Map<&'a str, Known>; 2],
    /// The style that was asked for last. Most paragraphs have the style of the one above.
    last: [Option<(&'a str, Known)>; 2],
    /// What holds where no style says anything.
    base: Look,
}

impl<'a, 's> Looks<'a, 's> {
    fn new(styles: &'s Styles<'a>, shared: Shared<'a>) -> Self {
        // Room for the styles of most documents
        let room = styles.all.len().min(256);
        let known = || Map::with_capacity_and_hasher(room, Default::default());
        let mut looks = Self {
            styles,
            written: Written::default(),
            known: [known(), known()],
            last: Default::default(),
            base: Look::default(),
        };
        match shared {
            Shared::Read(root) => {
                let groups = root.children().filter(|group| tag(*group) == "styles");
                let default = groups.flat_map(|group| group.children()).find(|style| {
                    tag(*style) == "default-style" && attr(*style, "family") == Some("paragraph")
                });
                looks.base = default.map(look_of).unwrap_or_default();
            }
            Shared::Written(common) => {
                looks.written = Written::of(common);
                let base = looks.written.base().map(|style| said(style).1);
                looks.base = base.unwrap_or_default();
            }
        }
        looks
    }

    /// The parent of a style, what it says itself, and whether the document shares it.
    fn style(&mut self, family: Family, name: &'a str) -> Option<(Option<&'a str>, Look, bool)> {
        if let Some(style) = self.styles.all.get(&(Family::NAMES[family as usize], name)) {
            let group = style.node.parent();
            let shared = group.is_some_and(|group| tag(group) == "styles");
            return Some((style.parent, look_of(style.node), shared));
        }
        let (parent, look) = said(self.written.get(family, name)?);
        Some((parent, look, true))
    }

    fn known(&mut self, family: Family, name: &'a str) -> Known {
        if let Some((_, known)) = self.last[family as usize].filter(|(last, _)| *last == name) {
            return known;
        }
        let known = self.look_up(family, name, 0);
        self.last[family as usize] = Some((name, known));
        known
    }

    /// What is known where no style is named, or one that the file does not have.
    fn nothing(&self, family: Family) -> Known {
        let look = match family {
            Family::Paragraph => self.base,
            Family::Text => Look::default(),
        };
        Known {
            look,
            ..Known::default()
        }
    }

    /// Each style is read once. A chain of parents can be a circle in a damaged file.
    fn look_up(&mut self, family: Family, name: &'a str, depth: usize) -> Known {
        if let Some(known) = self.known[family as usize].get(name) {
            return *known;
        }
        let Some((parent, look, shared)) = self.style(family, name) else {
            return self.nothing(family);
        };
        let parent = parent.filter(|_| depth < PARENTS);
        let above = parent.map(|parent| self.look_up(family, parent, depth + 1));
        let above = above.unwrap_or_else(|| self.nothing(family));
        let known = Known {
            look: look.or(above.look),
            title: match shared {
                true => name.eq_ignore_ascii_case("title"),
                false => above.title,
            },
            caption: above.caption || name.eq_ignore_ascii_case("caption"),
        };
        self.known[family as usize].insert(name, known);
        known
    }
}

/// What a style says itself.
fn look_of(style: Element<'_>) -> Look {
    let mut look = Look::default();
    let sets = style.children().filter(|set| says_looks(tag(*set)));
    for key in sets.flat_map(|set| set.attributes()) {
        look.read(key.name(), key.value());
    }
    look
}

fn says_looks(tag: &str) -> bool {
    matches!(tag, "text-properties" | "paragraph-properties")
}

/// The attributes of the tag in which a text begins, without their prefixes. What is left at last begins
/// with the end of the tag.
struct Keys<'a>(&'a str);

impl<'a> Iterator for Keys<'a> {
    type Item = (&'a str, &'a str);

    fn next(&mut self) -> Option<Self::Item> {
        let signs = self.0.as_bytes();
        let ends = |sign: &u8| matches!(sign, b'=' | b'>' | b'<');
        let equals = signs.iter().position(ends)?;
        if signs[equals] != b'=' {
            self.0 = &self.0[equals..];
            return None;
        }
        let quote = signs.get(equals + 1);
        let quote = *quote.filter(|sign| matches!(sign, b'"' | b'\''))?;
        // No value holds the beginning of a tag. A damaged file is not read to its end for each one.
        let from = equals + 2;
        let ends = |sign: &u8| *sign == quote || *sign == b'<';
        let end = from + signs[from..].iter().position(ends)?;
        let before = |sign: &u8| matches!(sign, b':' | b' ' | b'\t' | b'\r' | b'\n');
        let start = signs[..equals].iter().rposition(before);
        let key = &self.0[start.map_or(0, |start| start + 1)..equals];
        let (value, rest) = (&self.0[from..end], &self.0[end..]);
        self.0 = rest.strip_prefix(quote as char).unwrap_or(rest);
        (self.0.len() < rest.len()).then_some((key, value))
    }
}

/// The name of a tag without its prefix. The text begins behind the sign that opens the tag.
fn name_of(text: &str) -> &str {
    let ends = |sign: &u8| matches!(sign, b' ' | b'>' | b'\t' | b'\r' | b'\n' | b'<');
    let signs = text.as_bytes();
    let from = signs.iter().position(|sign| *sign == b':' || ends(sign));
    let from = from.filter(|from| signs[*from] == b':');
    let name = &text[from.map_or(0, |from| from + 1)..];
    let end = name.as_bytes().iter().position(ends);
    name[..end.unwrap_or(name.len())].trim_end_matches('/')
}

/// The parent of a style that was not read, and what the style says. The text begins in its tag, and
/// other styles stand behind it.
fn said(style: &str) -> (Option<&str>, Look) {
    let (mut parent, mut look) = (None, Look::default());
    let mut keys = Keys(style);
    for (key, value) in &mut keys {
        if key == "parent-style-name" {
            parent = Some(value);
        }
    }
    // `<style:style style:name="Standard"/>` holds nothing.
    let mut rest = keys.0;
    let mut open = !style[..style.len() - rest.len()].ends_with('/');
    while open && let Some(start) = memchr::memchr(b'<', rest.as_bytes()) {
        rest = &rest[start + 1..];
        let name = name_of(rest);
        open = !matches!(name, "style" | "default-style");
        if says_looks(name) {
            for (key, value) in Keys(rest) {
                look.read(key, value);
            }
        }
    }
    (parent, look)
}

/// How far the text of a paragraph is read.
#[derive(Default)]
struct Paragraph {
    /// A blank in the XML stands for a space here.
    open: bool,
    hidden: bool,
    picture: bool,
    /// It holds a number that counts tables or pictures.
    counted: bool,
}

struct Reader<'a, 's> {
    styles: &'s Styles<'a>,
    looks: Looks<'a, 's>,
    lines: Vec<Line<'a>>,
    /// The paragraph of each line, and whether it has the style for the title of the document.
    nodes: Vec<Option<(Element<'a>, bool)>>,
    /// Whether the entries of a table of contents or an index are read
    index: bool,
}

/// The shared styles of a document, in a file that was read or only as they are written there.
pub(super) enum Shared<'a> {
    Read(Element<'a>),
    Written(&'a str),
}

/// What the paragraphs of a document are that are not what the file says.
pub(super) fn find<'a>(
    body: Element<'a>,
    styles: &Styles<'a>,
    shared: Shared<'a>,
) -> Map<NodeId, Is<'a>> {
    let mut reader = Reader {
        styles,
        looks: Looks::new(styles, shared),
        lines: Vec::with_capacity(32),
        nodes: Vec::with_capacity(32),
        index: false,
    };
    for node in body.children().filter(|node| node.is_element()) {
        reader.block(node, 0);
    }
    // The lists are counted once more when the paragraphs are written.
    styles.lists.restart();
    let Reader {
        mut lines, nodes, ..
    } = reader;
    let titled = |at: usize| nodes[at].is_some_and(|(_, title)| title);
    let mut texts = looks::texts(&lines);
    texts.extend(looks::forms(lines.len(), titled));
    let titles = nodes.iter().flatten().filter(|(_, title)| *title);
    let mut known: Map<_, _> = titles
        .map(|(node, _)| (node.id(), Is::Heading(1, Vec::new())))
        .collect();
    for line in texts {
        lines[line].kind = match lines[line].number {
            Some(_) => Kind::Entry(0, 0),
            None => Kind::Paragraph,
        };
        known.extend(nodes[line].map(|(node, _)| (node.id(), Is::Text)));
    }
    let mut above = None;
    for found in looks::headings(lines) {
        let Some((node, _)) = nodes[found.line] else {
            continue;
        };
        let first = above.filter(|_| found.goes_on);
        if let Some(Is::Heading(_, next)) = first.and_then(|first| known.get_mut(&first)) {
            next.push(node);
            known.insert(node.id(), Is::GoesOn);
        } else {
            known.insert(node.id(), Is::Heading(found.level, Vec::new()));
            above = Some(node.id());
        }
    }
    known
}

impl<'a> Reader<'a, '_> {
    fn push(&mut self, line: Line<'a>, node: Option<(Element<'a>, bool)>) {
        self.lines.push(line);
        self.nodes.push(node);
    }

    /// The parts of the body in the order in which they are written.
    fn block(&mut self, node: Element<'a>, depth: usize) {
        if depth > NESTING {
            return;
        }
        match tag(node) {
            "p" | "h" => self.paragraph(node, None),
            "section" | "list" | "list-item" | "list-header" => self.list(node, depth),
            "note" | "notes" | "note-citation" | "annotation" | "tracked-changes" => {}
            _ if self.styles.gone(node) => {}
            "table" if self.styles.hides("table", node) => {}
            "table" => self.push(Line::new(Kind::Table), None),
            "image" => self.push(Line::new(Kind::Picture), None),
            // Text beside the body is none of its lines.
            "text-box" => {}
            name => {
                let around = self.index;
                self.index = match name {
                    "index-body" => true,
                    "index-title" => false,
                    _ => around,
                };
                for child in node.children().filter(|child| child.is_element()) {
                    self.block(child, depth + 1);
                }
                self.index = around;
            }
        }
    }

    fn list(&mut self, node: Element<'a>, depth: usize) {
        let mut stack = vec![(node, None)];
        while let Some((part, place)) = stack.pop() {
            let place = match tag(part) {
                "p" | "h" => {
                    self.paragraph(part, place);
                    continue;
                }
                "section" | "list" | "list-item" | "list-header" if self.styles.gone(part) => {
                    continue;
                }
                "list" => Some(self.styles.lists.enter(part, place)),
                "section" | "list-item" | "list-header" => place,
                _ => {
                    self.block(part, depth + 1);
                    continue;
                }
            };
            let next = stack.len();
            stack.extend(lists::within(part, place));
            stack[next..].reverse();
        }
    }

    fn paragraph(&mut self, node: Element<'a>, place: Option<Place<'a>>) {
        if self.styles.hides("paragraph", node) {
            return;
        }
        let label = self.styles.label(node, place);
        let style = attr(node, "style-name");
        let known = match style {
            Some(name) => self.looks.known(Family::Paragraph, name),
            None => self.looks.nothing(Family::Paragraph),
        };
        let look = known.look;
        let mut line = Line::new(match (tag(node), place) {
            ("h", _) => Kind::Heading(level_of(node)),
            _ if known.title => Kind::Heading(1),
            (_, Some(place)) if label.is_some() => Kind::Entry(place.list, place.level),
            _ => Kind::Paragraph,
        });
        let title = known.title && tag(node) != "h";
        line.centred = look.centred == Some(true);
        line.number = label;
        let mut read = Paragraph::default();
        self.inline(node, look, false, &mut line, &mut read, 0);
        if read.hidden {
            return;
        }
        line.other = self.index || known.caption || read.counted;
        line.title = title;
        if line.shows() {
            self.push(line, Some((node, title)));
        }
        if read.picture {
            self.push(Line::new(Kind::Picture), None);
        }
    }

    fn inline(
        &mut self,
        node: Element<'a>,
        look: Look,
        link: bool,
        line: &mut Line<'a>,
        read: &mut Paragraph,
        depth: usize,
    ) {
        if depth > NESTING {
            return;
        }
        let run = look.run(link);
        for child in node.children() {
            if child.is_text() {
                write(line, child.text().unwrap_or_default(), run, read);
                continue;
            }
            if !child.is_element() {
                continue;
            }
            let space = |line: &mut Line<'a>, read: &mut Paragraph, sign| {
                line.push(sign, run);
                read.open = true;
            };
            match tag(child) {
                "hidden-paragraph" => read.hidden |= vanishes(child),
                _ if self.styles.gone(child) => {}
                "s" => space(line, read, " "),
                "tab" | "tab-stop" => space(line, read, "\t"),
                "line-break" => space(line, read, "\n"),
                "image" => read.picture = true,
                "object" => {
                    if let Some(formula) = object_formula(child, self.styles.formulas) {
                        line.add(&formula, run);
                        read.open = true;
                    }
                }
                // The label of a numbered heading
                "number" => {
                    self.inline(child, look, link, line, read, depth + 1);
                    if std::mem::take(&mut read.open) {
                        line.push(" ", run);
                    }
                }
                "p" | "h" | "list" | "table" | "note" | "annotation" | "script" | "object-ole"
                | "binary-data" | "desc" => {}
                "title" if is_drawing(child) || is_label(child) => {}
                "span" if self.styles.hides("text", child) => {}
                "span" => {
                    let style = attr(child, "style-name");
                    let own = style.map(|name| self.looks.known(Family::Text, name).look);
                    let look = own.unwrap_or_default().or(look);
                    self.inline(child, look, link, line, read, depth + 1);
                }
                name => {
                    read.counted |= name == "sequence";
                    self.inline(child, look, link || name == "a", line, read, depth + 1);
                }
            }
        }
    }
}

/// The name of a picture. The field with the title of the document shows.
fn is_label(node: Element<'_>) -> bool {
    let space = node.tag_name().namespace();
    space.is_some_and(|space| space.contains("svg"))
}

/// Whether no blank stands beside another one, and all of them are spaces. The compiler makes one step
/// of sixteen signs.
fn spaced(signs: &[u8]) -> bool {
    let other = |sign: u8| (sign == b'\t') | (sign == b'\r') | (sign == b'\n');
    let pairs = signs.iter().zip(signs.get(1..).unwrap_or_default());
    let faults = pairs.fold(0, |faults, (own, next)| {
        faults | u8::from((*own == b' ') & (*next == b' ')) | u8::from(other(*own))
    });
    faults == 0 && !signs.last().is_some_and(|sign| other(*sign))
}

/// Text of the XML. Its blanks and line breaks stand for one space.
fn write<'a>(line: &mut Line<'a>, text: &'a str, run: Run, read: &mut Paragraph) {
    let blank = |c: char| matches!(c, ' ' | '\t' | '\r' | '\n');
    let own = match read.open {
        true => text,
        false => text.trim_start_matches(blank),
    };
    if own.is_empty() {
        return;
    }
    read.open = !own.ends_with(blank);
    if spaced(own.as_bytes()) {
        line.push(own, run);
        return;
    }
    let mut words = String::with_capacity(own.len());
    for word in own.split(blank).filter(|word| !word.is_empty()) {
        if !words.is_empty() || own.starts_with(blank) {
            words.push(' ');
        }
        words.push_str(word);
    }
    if own.ends_with(blank) {
        words.push(' ');
    }
    line.add(&words, run);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn styles_that_never_end_take_no_quadratic_time() {
        let open = "<style:style style:name=\"a\" style:family=\"paragraph\">";
        for (style, end) in [
            (open, ""),
            (open, "</style:style>"),
            ("<style:default-style style:family=\"paragraph\">", ""),
            (
                "<style:style style:name=\"a\" style:family=\"paragraph\"/>",
                "",
            ),
            ("<a>style ", ">"),
            ("style ", ""),
            ("style >", ""),
            // A value ends where the next tag has a quote, and another one begins.
            ("<a:style \" ' x=\"", ""),
            ("<a:default-style \" ' x=\"", ""),
            ("<a:style family=\"text\" name=\"a\"", ""),
        ] {
            let growth = crate::effort::growth(5_000, |styles| {
                let styles = style.repeat(styles);
                let text = format!("<office:styles>{styles}{end}</office:styles>");
                let none = Styles::default();
                let mut looks = Looks::new(&none, Shared::Written(&text));
                for name in ["a", "b", "c"] {
                    looks.known(Family::Paragraph, name);
                }
            });
            assert!(growth < 10.0, "{style}: {growth}");
        }
    }

    #[test]
    fn a_shared_style_is_found_by_its_family_and_its_name() {
        let style = |family: &str, name: &str, look: &str| {
            format!(
                "<s:style s:name=\"{name}\" s:family=\"{family}\"><s:text-properties {look}/></s:style>"
            )
        };
        let (bold, italic) = ("fo:font-weight=\"bold\"", "fo:font-style=\"italic\"");
        // More of them than are looked for one by one, and as many that are not there in between
        let names: Vec<_> = (0..3 * ASKED).map(|at| format!("P{at}")).collect();
        for quote in ['"', '\''] {
            let mut text = "<o:styles><s:default-style s:family=\"text\"/>".to_owned();
            text += "<s:default-style s:family=\"paragraph\"><s:text-properties fo:font-style=\"italic\"/>";
            text += "</s:default-style><s:style s:name=\"P0\"/>";
            for name in &names {
                text += &format!("<t:list-style s:name=\"{name}\"/>");
                text += &style("text", name, italic);
                text += &style("paragraph", name, bold);
            }
            text += "</o:styles><o:automatic-styles>";
            text += &style("paragraph", "Foot", bold);
            text += "</o:automatic-styles>";
            let text = text.replace('"', &quote.to_string());
            let none = Styles::default();
            let mut looks = Looks::new(&none, Shared::Written(&text));
            let mut look = |family: Family, name| {
                let look = looks.known(family, name).look;
                (look.bold, look.italic)
            };
            for name in &names {
                assert_eq!(look(Family::Paragraph, name), (Some(true), Some(true)));
                assert_eq!(look(Family::Text, name), (None, Some(true)), "{name}");
                assert_eq!(look(Family::Paragraph, "Foot"), (None, Some(true)));
                assert_eq!(look(Family::Text, "Foot"), (None, None));
            }
        }
    }
}
