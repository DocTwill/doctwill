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
            "text-position" => self.raised = Some(script(value) == Some(Script::Raised)),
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

#[derive(Clone, Copy)]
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

/// What is known of a style with all its parents.
#[derive(Clone, Copy, Default)]
struct Known {
    look: Look,
    /// One of them is shared by the document. The first of these is the one that the paragraph was
    /// given.
    shared: bool,
    /// That one is for the title of the document.
    title: bool,
    /// One of them is for the title of a table or a picture.
    caption: bool,
}

/// The looks of the styles of paragraphs and of text, of each family by its own.
struct Looks<'a, 's> {
    styles: &'s Styles<'a>,
    /// The shared styles as they are written in a file that was not read as a whole.
    written: [Map<&'a str, &'a str>; 2],
    known: [Map<&'a str, Known>; 2],
    /// What holds where no style says anything.
    base: Look,
}

impl<'a, 's> Looks<'a, 's> {
    fn new(styles: &'s Styles<'a>, shared: Shared<'a>) -> Self {
        let mut looks = Self {
            styles,
            written: Default::default(),
            known: Default::default(),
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
            Shared::Written(common) => looks.scan(common),
        }
        looks
    }

    /// Find the shared styles in the text of their file.
    fn scan(&mut self, common: &'a str) {
        let [group, style, ends] = [":styles>", "style ", "style>"].map(memmem::Finder::new);
        // The automatic styles beside them belong to the heads and feet of pages.
        let Some(start) = group.find(common.as_bytes()) else {
            return;
        };
        let rest = &common[start + 1..];
        let mut rest = &rest[..group.find(rest.as_bytes()).unwrap_or(rest.len())];
        // Where no style ends any more, none further on does. A damaged file can have very many.
        let mut closed = true;
        while let Some(at) = style.find(rest.as_bytes()) {
            let Some(length) = memchr::memchr(b'>', &rest.as_bytes()[at..]) else {
                break;
            };
            let (before, end) = (&rest[..at], at + length);
            let open = before.rfind('<').unwrap_or(at);
            let name = before[open..].rsplit(':').next();
            let tag = &rest[at..end];
            let whole = if closed && !tag.ends_with('/') {
                let found = ends.find(&rest.as_bytes()[end..]);
                closed = found.is_some();
                &rest[at..end + found.unwrap_or(0)]
            } else {
                tag
            };
            rest = &rest[(at + whole.len()).max(end)..];
            let (mut family, mut own) = (None, None);
            for (key, value) in attributes(tag) {
                match key {
                    "family" => family = Family::of(value),
                    "name" => own = Some(value),
                    _ => {}
                }
            }
            match (name, family, own) {
                (Some(""), Some(family), Some(own)) => {
                    self.written[family as usize].insert(own, whole);
                }
                (Some("default-"), Some(Family::Paragraph), _) => self.base = written(whole).1,
                _ => {}
            }
        }
    }

    /// The parent of a style, what it says itself, and whether the document shares it.
    fn style(&self, family: Family, name: &'a str) -> Option<(Option<&'a str>, Look, bool)> {
        if let Some(style) = self.styles.all.get(&(Family::NAMES[family as usize], name)) {
            let group = style.node.parent();
            let shared = group.is_some_and(|group| tag(group) == "styles");
            return Some((style.parent, look_of(style.node), shared));
        }
        let (parent, look) = written(self.written[family as usize].get(name)?);
        Some((parent, look, true))
    }

    fn known(&mut self, family: Family, name: &'a str) -> Known {
        if let Some(known) = self.known[family as usize].get(name) {
            return *known;
        }
        // Each style is read once. A chain of parents can be a circle in a damaged file.
        let (mut chain, mut next, mut known) = (Vec::new(), Some(name), Known::default());
        while let Some(own) = next.filter(|_| chain.len() < 32) {
            if let Some(found) = self.known[family as usize].get(own) {
                known = *found;
                break;
            }
            let Some(style) = self.style(family, own) else {
                break;
            };
            next = style.0;
            chain.push((own, style));
        }
        for (own, (_, look, shared)) in chain.into_iter().rev() {
            known = Known {
                look: look.or(known.look),
                shared: shared || known.shared,
                title: match shared {
                    true => own.eq_ignore_ascii_case("title"),
                    false => known.title,
                },
                caption: known.caption || own.eq_ignore_ascii_case("caption"),
            };
            self.known[family as usize].insert(own, known);
        }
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

/// The attributes in the text of a tag, without their prefixes.
fn attributes(mut tag: &str) -> impl Iterator<Item = (&str, &str)> {
    std::iter::from_fn(move || {
        let (name, rest) = tag.split_once('=')?;
        let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        let (value, rest) = rest[1..].split_once(quote)?;
        tag = rest;
        let name = name.rsplit([':', ' ', '\t', '\r', '\n']).next()?;
        Some((name, value))
    })
}

/// The parent of a style that was not read, and what the style says.
fn written(style: &str) -> (Option<&str>, Look) {
    let (mut parent, mut look) = (None, Look::default());
    for (at, part) in style.split('<').enumerate() {
        let name = part.split([' ', '\t', '\r', '\n', '>']).next();
        let name = name.and_then(|name| name.rsplit(':').next());
        for (key, value) in attributes(part) {
            match at {
                0 if key == "parent-style-name" => parent = Some(value),
                0 => {}
                _ if name.is_some_and(says_looks) => look.read(key, value),
                _ => {}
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
        lines: Vec::new(),
        nodes: Vec::new(),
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
        let known = style.map(|name| self.looks.known(Family::Paragraph, name));
        let known = known.unwrap_or_default();
        let look = known.look.or(self.looks.base);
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
        for child in node.children() {
            if child.is_text() {
                let text = child.text().unwrap_or_default();
                write(line, text, look.run(link), read);
                continue;
            }
            if !child.is_element() {
                continue;
            }
            let space = |line: &mut Line<'a>, read: &mut Paragraph, sign| {
                line.push(sign, look.run(link));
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
                        line.add(&formula, look.run(link));
                        read.open = true;
                    }
                }
                // The label of a numbered heading
                "number" => {
                    self.inline(child, look, link, line, read, depth + 1);
                    if std::mem::take(&mut read.open) {
                        line.push(" ", look.run(link));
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
    let signs = own.as_bytes();
    let twice = || memmem::find(signs, b"  ").is_some();
    if memchr::memchr3(b'\t', b'\r', b'\n', signs).is_none() && !twice() {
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
        ] {
            let growth = crate::effort::growth(5_000, |styles| {
                let styles = style.repeat(styles);
                let text = format!("<office:styles>{styles}{end}</office:styles>");
                Looks::new(&Styles::default(), Shared::Written(&text));
            });
            assert!(growth < 10.0, "{style}: {growth}");
        }
    }
}
