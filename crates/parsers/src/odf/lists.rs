//! The labels of OpenDocument lists and of numbered headings.
//!
//! A file says how deep an entry stands and what the label of each level looks like. The program
//! that opens it counts the labels. They are counted here as LibreOffice does it (ODF 1.3 part 3,
//! 5.3 and 19.880).
use super::{Element, Map, attr, tag};
use crate::office::numbering;
use memchr::memmem;
use std::{
    borrow::Cow,
    cell::{OnceCell, RefCell},
    rc::Rc,
};

/// A list style describes ten levels. What stands deeper looks like the last one.
const LEVELS: usize = 10;
type Counts = [Option<u32>; LEVELS];

/// Where a paragraph stands in a list.
#[derive(Clone, Copy)]
pub(super) struct Place<'a> {
    /// Which list counts it. Lists inside an entry share the counts of the outermost one.
    pub list: usize,
    /// Its depth, from 0
    pub level: usize,
    style: Option<&'a str>,
    /// The first paragraph of an entry shows its label, and the first list in it goes on
    /// counting. Those after them do not.
    first: bool,
    /// The number that the file gives the entry
    start: Option<u32>,
}

#[derive(Default)]
struct Counted<'a> {
    /// How far each list has come. The headings come first.
    lists: Vec<Counts>,
    /// The lists in their order, with their styles and the names that the file gives them. Few
    /// lists go on with an earlier one, so they are sorted into the two below only for those.
    begun: Vec<(Option<&'a str>, Option<&'a str>, usize)>,
    names: Map<&'a str, usize>,
    /// The last list of each style
    last: Map<Option<&'a str>, usize>,
}

impl<'a> Counted<'a> {
    fn sort(&mut self) {
        for (style, name, list) in self.begun.drain(..) {
            self.names.extend(name.map(|name| (name, list)));
            self.last.insert(style, list);
        }
    }
}

/// The list styles, and how far each list has come.
#[derive(Default)]
pub(super) struct Lists<'a> {
    kept: Map<&'a str, Element<'a>>,
    outline: Option<Rc<Style>>,
    /// The file with the shared styles, when nothing else in it is needed. The styles that a list
    /// names are read from it.
    common: &'a str,
    named: OnceCell<Map<&'a str, &'a str>>,
    styles: RefCell<Map<&'a str, Option<Rc<Style>>>>,
    /// The style that was asked for last, with its name
    recent: RefCell<(&'a str, Option<Rc<Style>>)>,
    counted: RefCell<Counted<'a>>,
}

/// How the labels of one level look.
#[derive(Default)]
struct Look {
    /// A number, and not a sign or a picture
    number: bool,
    /// A sign that does not show
    blank: bool,
    format: String,
    /// Whether z is followed by aa, bb and not by aa, ab
    doubled: bool,
    start: u32,
    /// How many levels show their numbers
    shown: usize,
    prefix: String,
    suffix: String,
    /// The whole label of newer files, with a place for the number of each level: `%1%.%2%.`
    whole: String,
}

type Style = [Option<Look>; LEVELS];

fn style(node: Element<'_>) -> Style {
    let mut style = Style::default();
    for level in node.children().filter(|n| n.is_element()) {
        let mut look = Look {
            number: matches!(
                tag(level),
                "list-level-style-number" | "outline-level-style"
            ),
            start: 1,
            shown: 1,
            ..Look::default()
        };
        let mut at = None;
        for key in level.attributes() {
            let value = key.value();
            // Each entry repeats these words, so a long text, which is no label, stays out.
            let text = || match value.len() {
                ..256 => value.to_owned(),
                _ => String::new(),
            };
            match key.name() {
                "level" => at = value.parse::<usize>().ok().and_then(|at| at.checked_sub(1)),
                "bullet-char" => look.blank = value.trim().is_empty(),
                "num-format" => look.format = text(),
                "num-letter-sync" => look.doubled = value == "true",
                "start-value" => look.start = value.parse().unwrap_or(1),
                "display-levels" => look.shown = value.parse().unwrap_or(1),
                "num-prefix" => look.prefix = text(),
                "num-suffix" => look.suffix = text(),
                "num-list-format" => look.whole = text(),
                _ => {}
            }
        }
        if let Some(place) = at.and_then(|at| style.get_mut(at)) {
            *place = Some(look);
        }
    }
    style
}

/// The list styles of a file that was not read, by their names, as they are written there.
fn named(common: &str) -> Map<&str, &str> {
    const TAG: &str = ":list-style";
    let (mut found, mut open, mut end) = (Map::default(), None, 0);
    for at in memmem::find_iter(common.as_bytes(), TAG) {
        let rest = &common[at + TAG.len()..];
        let before = &common.as_bytes()[end.max(at.saturating_sub(64))..at.max(end)];
        let Some(start) = before.iter().rposition(|&b| b == b'<') else {
            continue;
        };
        let start = at - (before.len() - start);
        if common[start..].starts_with("</") {
            end = at + TAG.len();
            if let Some((name, start)) = open.take()
                && rest.starts_with('>')
            {
                found.entry(name).or_insert(&common[start..=end]);
            }
        } else if rest.starts_with(|c: char| c.is_ascii_whitespace()) {
            let Some(length) = rest.find('>') else {
                break;
            };
            end = at + TAG.len() + length;
            open = rest[..length].split_once(":name=").and_then(|(_, name)| {
                let quote = name.chars().next().filter(|c| matches!(c, '"' | '\''))?;
                Some((name[1..].split_once(quote)?.0, start))
            });
        }
    }
    found
}

/// One list style out of a file that was not read. The tags that begin its levels say all that
/// counts here, and what is around them is much longer.
fn excerpt(common: &str, part: &str) -> Option<Style> {
    // The usual prefixes are enough for most. What they stand for does not count, and what the
    // root of a file declares takes about 3 KB.
    const ROOT: &str = "<r xmlns:text='t' xmlns:style='s' xmlns:fo='f' xmlns:svg='v' \
        xmlns:loext='l' xmlns:xlink='x' xmlns:office='o' xmlns:draw='d'>";
    let mut levels = String::new();
    for at in memmem::find_iter(part.as_bytes(), "-level-style") {
        let start = part[..at].rfind('<')?;
        let end = at + part[at..].find('<').unwrap_or(part.len() - at);
        // Not the tag that ends one
        if let Some(end) = part[start..end].rfind('>')
            && !part[start..].starts_with("</")
        {
            levels += part[start..start + end].trim_end_matches('/');
            levels += "/>";
        }
    }
    let read = |whole: &str| {
        let tree = crate::tree::parse(whole).ok()?;
        Some(style(tree.root_element()))
    };
    if let Some(style) = read(&format!("{ROOT}{levels}</r>")) {
        return Some(style);
    }
    let name = common.find("document-styles")?;
    let start = common[..name].rfind('<')?;
    let end = name
        + common[name..]
            .find('>')
            .filter(|&length| length < 1 << 14)?;
    let root = common[start + 1..end].split_ascii_whitespace().next()?;
    read(&format!("{}{levels}</{root}>", &common[start..=end]))
}

/// A number the way a file asks for it. LibreOffice names the kinds that the standard has no
/// letter for by their first numbers, `一, 二, 三, ...`. An unknown kind keeps plain digits.
fn number(look: &Look, n: u32) -> String {
    let kind = &look.format;
    let kind = match kind.split(',').next().unwrap_or_default().trim() {
        "" => return String::new(),
        "a" if !look.doubled => return letters(n),
        "A" if !look.doubled => return letters(n).to_uppercase(),
        "a" => "lowerLetter",
        "A" => "upperLetter",
        "i" => "lowerRoman",
        "I" => "upperRoman",
        "01" => "decimalZero",
        "001" => return format!("{n:03}"),
        "1st" => "ordinal",
        "１" => "decimalFullWidth",
        "①" => "decimalEnclosedCircle",
        "一" => "chineseCountingThousand",
        "壹" if kind.contains('贰') => "chineseLegalSimplified",
        "壹" => "ideographLegalTraditional",
        "甲" => "ideographTraditional",
        "子" => "ideographZodiac",
        _ => "decimal",
    };
    numbering::number(n, kind)
}

/// a to z, then aa, ab.
fn letters(mut n: u32) -> String {
    let mut out = Vec::new();
    while n > 0 {
        n -= 1;
        out.push(char::from(b'a' + (n % 26) as u8));
        n /= 26;
    }
    out.iter().rev().collect()
}

/// The first number of a level
fn start(style: Option<&Style>, at: usize) -> u32 {
    style
        .and_then(|s| s[at].as_ref())
        .map_or(1, |look| look.start)
}

impl<'a> Lists<'a> {
    /// Keep a style that describes labels. False for any other.
    pub fn keep(&mut self, node: Element<'a>) -> bool {
        match tag(node) {
            "outline-style" => {
                let numbered =
                    |look: &Option<Look>| look.as_ref().is_some_and(|l| !l.format.is_empty());
                self.outline = Some(style(node))
                    .filter(|s| s.iter().any(numbered))
                    .map(Rc::new);
            }
            "list-style" => {
                let name = attr(node, "name").map(|name| (name, node));
                self.kept.extend(name);
            }
            _ => return false,
        }
        true
    }

    /// The styles of a file that is not read as a whole. `outline` is what it says of the numbers
    /// of headings, if they have some.
    pub fn unread(&mut self, common: &'a str, outline: Option<&str>) {
        self.common = common;
        if let Some(part) = outline {
            self.outline = excerpt(common, part).map(Rc::new);
        }
    }

    /// Count the lists of the document from the first one again.
    pub fn restart(&self) {
        self.counted.take();
    }

    fn style(&self, name: &'a str) -> Option<Rc<Style>> {
        let mut recent = self.recent.borrow_mut();
        if recent.0 == name {
            return recent.1.clone();
        }
        let read = || match self.kept.get(name) {
            Some(node) => Some(style(*node)),
            None => {
                let named = self.named.get_or_init(|| named(self.common));
                excerpt(self.common, named.get(name)?)
            }
        };
        let mut styles = self.styles.borrow_mut();
        let style = styles.entry(name).or_insert_with(|| read().map(Rc::new));
        *recent = (name, style.clone());
        style.clone()
    }

    /// Where the entries of a list stand that begins here.
    pub fn enter(&self, node: Element<'a>, outer: Option<Place<'a>>) -> Place<'a> {
        let (mut own, mut name, mut goes_on, mut before) = (None, None, false, None);
        for key in node.attributes() {
            let value = Some(key.value());
            match key.name() {
                "style-name" => own = own.or(value),
                "id" => name = name.or(value),
                "continue-numbering" => goes_on = value == Some("true"),
                "continue-list" => before = before.or(value),
                _ => {}
            }
        }
        let mut counted = self.counted.borrow_mut();
        let counted = &mut *counted;
        if let Some(outer) = outer {
            let level = outer.level + 1;
            if !outer.first && level < LEVELS {
                counted.lists[outer.list][level..].fill(None);
            }
            let style = own.or(outer.style);
            return Place {
                level,
                style,
                ..outer
            };
        }
        if counted.lists.is_empty() {
            counted.lists.push(Counts::default());
        }
        if before.is_some() || goes_on {
            counted.sort();
        }
        let before = match before {
            Some(name) => counted.names.get(name),
            // Word tells its lists apart by their styles, and others can stand in between.
            None if goes_on => counted.last.get(&own),
            None => None,
        };
        let list = before.copied().unwrap_or_else(|| {
            counted.lists.push(Counts::default());
            counted.lists.len() - 1
        });
        counted.begun.push((own, name, list));
        Place {
            list,
            level: 0,
            style: own,
            first: false,
            start: None,
        }
    }

    /// The label of an entry, `-` for a bullet. `None` where the list shows nothing.
    pub fn label(&self, place: Place<'a>) -> Option<Cow<'static, str>> {
        if !place.first {
            return None;
        }
        let style = place.style.and_then(|name| self.style(name));
        let style = style.as_deref();
        let at = place.level.min(LEVELS - 1);
        let counts = self.count(place.list, style, at, place.start);
        match style {
            Some(style) if style[at].is_some() => written(style, at, &counts),
            // A list without a style has bullets.
            _ => Some("-".into()),
        }
    }

    /// Whether the entries of a level of a list with this style show a mark or a number.
    pub fn marked(&self, style: Option<&'a str>, level: usize) -> bool {
        let style = style.and_then(|name| self.style(name));
        let at = level.min(LEVELS - 1);
        match style.as_deref() {
            Some(style) if style[at].is_some() => written(style, at, &Counts::default()).is_some(),
            _ => true,
        }
    }

    /// The number of a heading.
    pub fn heading(&self, node: Element<'a>, at: usize) -> Option<Cow<'static, str>> {
        let style = self.outline.as_deref()?;
        if attr(node, "is-list-header") == Some("true") {
            return None;
        }
        let at = at.min(LEVELS - 1);
        let again = (attr(node, "restart-numbering") == Some("true")).then(|| {
            let given = attr(node, "start-value").and_then(|n| n.parse().ok());
            given.unwrap_or_else(|| start(Some(style), at))
        });
        let counts = self.count(0, Some(style), at, again);
        written(style, at, &counts).filter(|label| label != "-")
    }

    /// Count an entry of a level. A level above it that has none yet counts as begun.
    fn count(&self, list: usize, style: Option<&Style>, at: usize, given: Option<u32>) -> Counts {
        let mut counted = self.counted.borrow_mut();
        if counted.lists.is_empty() {
            counted.lists.push(Counts::default());
        }
        let counts = &mut counted.lists[list];
        for (i, count) in counts.iter_mut().enumerate().take(at) {
            count.get_or_insert_with(|| start(style, i));
        }
        let next = counts[at].map(|n| n.saturating_add(1));
        counts[at] = Some(given.or(next).unwrap_or_else(|| start(style, at)));
        counts[at + 1..].fill(None);
        *counts
    }
}

/// The label of a level as its style wants it.
fn written(style: &Style, at: usize, counts: &Counts) -> Option<Cow<'static, str>> {
    let look = style[at].as_ref()?;
    if !look.number {
        return (!look.blank).then(|| "-".into());
    }
    let one = |i: usize| match &style[i] {
        Some(look) => number(look, counts[i].unwrap_or(1)),
        None => String::new(),
    };
    let mut label = String::new();
    if look.whole.is_empty() {
        let shown = look.shown.clamp(1, at + 1);
        let numbers = (at + 1 - shown..=at).map(one).filter(|n| !n.is_empty());
        label += &look.prefix;
        label += &numbers.collect::<Vec<_>>().join(".");
        label += &look.suffix;
    }
    for (i, part) in look.whole.split('%').enumerate() {
        match part.parse::<usize>() {
            Ok(n) if i % 2 == 1 => {
                if (1..=at + 1).contains(&n) {
                    label += &one(n - 1);
                }
            }
            _ => label += part,
        }
    }
    let label = label.trim();
    if label.is_empty() {
        return None;
    }
    // A sign without a letter or digit is a bullet under another name.
    if !label.contains(char::is_alphanumeric) {
        return Some("-".into());
    }
    Some(label.to_owned().into())
}

/// What the shared styles say of the numbers of headings, if there are headings with numbers.
pub(super) fn outline<'a>(content: &str, common: &'a str) -> Option<&'a str> {
    const END: &str = ":outline-style>";
    let part = |text: &str, sign: &str| memmem::find(text.as_bytes(), sign.as_bytes());
    let at = part(common, ":outline-style")?;
    let start = common[..at].rfind('<')?;
    let end = at + 1 + part(&common[at + 1..], END)? + END.len();
    let levels = &common[start..end];
    let mut formats = levels.split("num-format=").skip(1);
    let numbers = formats.any(|format| !format.starts_with("\"\"") && !format.starts_with("''"));
    (numbers && part(content, ":h ").is_some()).then_some(levels)
}

/// Whether some shared style takes its paragraphs out of the lists that they would belong to.
pub(super) fn unlisted(common: &str) -> bool {
    let mut names = common.split(":list-style-name=").skip(1);
    names.any(|name| name.starts_with("\"\"") || name.starts_with("''"))
}

/// The outermost list around a paragraph
pub(super) fn outermost(node: Element<'_>) -> Option<Element<'_>> {
    let around = std::iter::successors(node.parent(), |node| node.parent());
    let around =
        around.take_while(|node| matches!(tag(*node), "list" | "list-item" | "list-header"));
    around.filter(|node| tag(*node) == "list").last()
}

/// Whether a list has one entry with text, and no other list stands right beside it. Slides write each
/// change of style as a list of its own.
pub(super) fn is_alone<'a>(list: Element<'a>) -> bool {
    let says = |node: &Element<'a>| {
        let text = node.descendants().filter_map(|node| node.text());
        tag(*node) == "list-item" && text.into_iter().any(|text| !text.trim().is_empty())
    };
    let is_list = |node: Option<Element<'a>>| node.is_some_and(|node| tag(node) == "list");
    let elements = |next: fn(&Element<'a>) -> Option<Element<'a>>| {
        std::iter::successors(next(&list), next).find(|node| node.is_element())
    };
    list.descendants().filter(says).nth(1).is_none()
        && !is_list(elements(|node| node.prev_sibling()))
        && !is_list(elements(|node| node.next_sibling()))
}

/// What a list or an entry holds, and where each part of it stands.
pub(super) fn within<'a>(
    node: Element<'a>,
    place: Option<Place<'a>>,
) -> impl Iterator<Item = (Element<'a>, Option<Place<'a>>)> {
    let entry = tag(node) == "list-item";
    let given = attr(node, "start-value").and_then(|n| n.parse().ok());
    // The look of this entry alone, not of a list in it
    let own = attr(node, "style-override");
    let (mut text, mut list) = (entry, true);
    node.children()
        .filter(|n| n.is_element())
        .map(move |child| {
            let place = place.map(|place| {
                let (first, style) = match tag(child) {
                    "p" | "h" => (std::mem::take(&mut text), own.or(place.style)),
                    "list" => (std::mem::take(&mut list), place.style),
                    _ => (false, place.style),
                };
                Place {
                    first,
                    style,
                    start: given.filter(|_| entry),
                    ..place
                }
            });
            (child, place)
        })
}

#[cfg(test)]
mod tests {
    #[test]
    fn letters_count_past_z() {
        for (n, text) in [
            (1, "a"),
            (26, "z"),
            (27, "aa"),
            (28, "ab"),
            (702, "zz"),
            (703, "aaa"),
        ] {
            assert_eq!(super::letters(n), text);
        }
    }
}
