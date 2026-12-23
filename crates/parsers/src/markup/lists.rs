//! Lists of web pages and mails. Some editors write them in forms of their own, which a browser
//! shows as lists all the same.
use super::{
    Node, Words,
    elements::{block, indented, line},
    numeral,
};
use htmd::{
    Element,
    element_handler::{Context, HandlerResult, Handlers},
};

type Dom<'a> = htmd::node::Node<'a>;

fn is_list(node: &Dom) -> bool {
    matches!(node.tag_name(), Some("ul" | "ol"))
}

/// The marks of the entries of a list, one after the other.
pub(super) struct Marks {
    ordered: bool,
    /// `a`, `A`, `i` or `I`, or nothing for digits
    style: String,
    next: i32,
    step: i32,
}

impl Marks {
    pub(super) fn of(list: &Node) -> Option<Self> {
        let ordered = match list.tag() {
            "ol" => true,
            "ul" => false,
            _ => return None,
        };
        let style = list.attr("type").filter(|_| ordered).unwrap_or_default();
        let style = style.trim().to_owned();
        let known = matches!(style.as_str(), "a" | "A" | "i" | "I");
        let reversed = ordered && list.attr("reversed").is_some();
        let first = if reversed {
            list.children().filter(|n| n.tag() == "li").count() as i32
        } else {
            1
        };
        let start = list.attr("start").filter(|_| ordered);
        Some(Self {
            ordered,
            style: if known { style } else { String::new() },
            next: start.and_then(|n| n.trim().parse().ok()).unwrap_or(first),
            step: if reversed { -1 } else { 1 },
        })
    }

    /// The number of an entry. An entry without a number has a bullet.
    fn count(&mut self, entry: &Node) -> Option<i32> {
        if !self.ordered {
            return None;
        }
        let own = entry.attr("value").and_then(|n| n.trim().parse().ok());
        let value = own.unwrap_or(self.next);
        self.next = value.saturating_add(self.step);
        Some(value)
    }

    /// The mark of an entry in a line of its own, such as in the cell of a table.
    pub(super) fn mark(&mut self, entry: &Node) -> String {
        match self.count(entry) {
            Some(value) => format!("{}. ", numeral(&self.style, value)),
            None => "- ".into(),
        }
    }
}

/// How deep a list of a Google document stands. Its lists follow each other, and only the name of
/// their class tells: `lst-kix_x0y1z2-1` is a second level.
fn docs_level(node: &Dom) -> Option<usize> {
    let inside = |p: Dom| is_list(&p) || p.tag_name() == Some("li");
    if !is_list(node) || node.parent().is_some_and(inside) {
        return None;
    }
    let class = node.attr("class")?;
    let mut names = class.split_ascii_whitespace();
    let name = names.find_map(|name| name.strip_prefix("lst-kix_"))?;
    let level = name.rsplit_once('-')?.1.parse().ok()?;
    (level < 9).then_some(level)
}

/// A number in front of an entry, as wide as a bullet, so that lists inside line up.
fn numbered(value: i32) -> String {
    format!("{:<3} ", format!("{value}."))
}

/// A list. The converter reads the plain ones. Others are numbered with letters or Roman
/// numerals, backwards, from zero or with gaps, or hold a list right beside their entries.
pub(super) fn list(handlers: &dyn Handlers, el: &Element) -> Option<HandlerResult> {
    let node = Node::Html(el.node.clone());
    let mut marks = Marks::of(&node)?;
    let children = el.node.children();
    let level = docs_level(el.node);
    let valued = |n: Dom| marks.ordered && n.tag_name() == Some("li") && n.attr("value").is_some();
    // Right below its last entry, the text of the entry around it would go on with that one.
    let inside = el.node.parent().is_some_and(|p| p.tag_name() == Some("li"));
    let followed = inside && words_follow(el.node);
    if level.is_none()
        && marks.style.is_empty()
        && marks.step > 0
        && marks.next > 0
        && !children.iter().any(|n| is_list(&n) || valued(n))
    {
        let mut result = handlers.fallback(el)?;
        if followed {
            result.content.push('\n');
        }
        return Some(result);
    }
    // Markdown has no labels but numbers: each such entry is a paragraph.
    let lettered = !marks.style.is_empty();
    let mut text = String::new();
    // Where the text of the last entry begins
    let mut margin = 0;
    // Whether the last part was an entry or a list, and the line ends that it asks for
    let mut last = None;
    let mut space = false;
    for child in children.iter() {
        let Some(result) = handlers.handle(&child, Context::BLOCK) else {
            continue;
        };
        let part = result.content.trim_start_matches('\n');
        let lead = result.content.len() - part.len();
        let own = part.trim_end_matches('\n');
        let mut tail = part.len() - own.len();
        let item = child.tag_name() == Some("li");
        let blank = own.trim().is_empty();
        // The converter drops the spaces before a text that it reads alone.
        space |= child
            .text()
            .is_some_and(|text| text.starts_with(char::is_whitespace));
        if blank && Node::Html(child.clone()).hidden() {
            continue;
        }
        // An entry without content counts, too, and shows its number.
        let value = item.then(|| marks.count(&Node::Html(child.clone())));
        if blank && !matches!(value, Some(Some(_))) {
            continue;
        }
        let part = if let Some(value) = value {
            // The converter ends each entry of a numbered list with a line end of its own.
            tail = tail.saturating_sub(usize::from(marks.ordered)).min(1);
            match value {
                Some(value) if lettered => format!("{}. {own}", numeral(&marks.style, value)),
                Some(value) => {
                    let mark = if level.is_some() {
                        numbered(value)
                    } else {
                        format!("{value}.  ")
                    };
                    margin = mark.len();
                    format!("{mark}{}", indented(own, margin))
                }
                None => {
                    margin = 4;
                    own.to_owned()
                }
            }
        } else if is_list(&child) {
            // A list right inside a list belongs to the entry before it.
            tail = 0;
            format!("{}{}", " ".repeat(margin), indented(own, margin))
        } else {
            margin = 0;
            own.to_owned()
        };
        let listed = item || is_list(&child);
        text += match last {
            None => "",
            Some((true, 0)) if listed && !lettered => "\n",
            Some((false, 0)) if !listed && lead == 0 => {
                if space && !text.ends_with(' ') {
                    " "
                } else {
                    ""
                }
            }
            Some((false, tail)) if !listed => &"\n\n"[..(tail + lead).min(2)],
            _ => "\n\n",
        };
        space = false;
        text += if blank { part.trim_end() } else { &part };
        last = Some((listed, tail));
    }
    let near = |before| match node.beside(before) {
        Some(Node::Html(other)) => level.is_some() && docs_level(&other).is_some(),
        _ => false,
    };
    let gap = if inside && !lettered { "\n" } else { "\n\n" };
    let start = if near(true) { "\n" } else { gap };
    let end = match near(false) {
        true => "",
        false if followed => "\n\n",
        false => gap,
    };
    let margin = 4 * level.unwrap_or(0);
    let text = indented(&text, margin);
    Some(format!("{start}{}{text}{end}", " ".repeat(margin)).into())
}

/// Whether words that are no paragraph of their own stand behind an element.
fn words_follow(node: &Dom) -> bool {
    let mut behind = std::iter::successors(node.next_sibling(), Dom::next_sibling);
    let first = behind.find_map(|node| match node.tag_name() {
        None => {
            let text = node.text()?;
            (!text.trim().is_empty()).then_some(true)
        }
        Some("br") => None,
        Some(tag) => Some(!matches!(tag, "p" | "div") && !block(tag) && !is_list(&node)),
    });
    first.unwrap_or(false)
}

/// An entry without content would leave a lone bullet.
pub(super) fn entry(handlers: &dyn Handlers, el: &Element) -> Option<HandlerResult> {
    let result = handlers.fallback(el)?;
    let bullet = result.content.trim_matches(['\n', ' ']) == "*";
    (!bullet).then_some(result)
}

/// What Word and Outlook write about the list of a paragraph, such as `l0 level2 lfo1`.
fn word_list(node: &Dom) -> Option<String> {
    let style = node.attr("style")?;
    let (_, value) = style.split_once("mso-list:")?;
    let value = value.split(';').next().unwrap_or_default();
    Some(value.trim().to_ascii_lowercase())
}

/// How deep a paragraph of Word stands in its list, from 1.
fn word_level(node: &Dom) -> Option<usize> {
    let list = word_list(node)?;
    let level = list
        .split_whitespace()
        .find_map(|part| part.strip_prefix("level"));
    Some(level?.parse::<usize>().ok()?.clamp(1, 9))
}

/// The element that holds the label of such a paragraph, with the spaces behind it.
fn is_label(node: &Dom) -> bool {
    node.tag_name() == Some("span") && word_list(node).as_deref() == Some("ignore")
}

/// Whether the page shows the label of a paragraph.
fn seen(label: &Dom) -> bool {
    std::iter::successors(Some(label.clone()), |n| n.parent())
        .take_while(|n| word_level(n).is_none())
        .all(|n| !Node::Html(n).hidden())
}

/// The label of a paragraph of Word, `-` for a bullet. Its sign can be a letter of a font of
/// signs, or a picture.
pub(super) fn label(node: &Dom) -> Option<String> {
    if !is_label(node) {
        return None;
    }
    let mut words = Words::default();
    for child in Node::Html(node.clone()).children() {
        child.text(&mut words, 1).ok()?;
    }
    let text = line(&words.finish());
    let mut signs = text.chars();
    let bullet = match (signs.next(), signs.next()) {
        (None, _) => true,
        (Some(sign), None) => !sign.is_ascii_digit() && !sign.is_ascii_uppercase(),
        _ => !text.contains(char::is_alphanumeric),
    };
    Some(if bullet { "-".into() } else { text })
}

/// The label where it stands. A paragraph writes its own.
pub(super) fn inline_label(node: &Dom) -> Option<String> {
    let label = label(node)?;
    let mut around = std::iter::successors(node.parent(), |n| n.parent());
    let listed = around.find(|n| word_level(n).is_some());
    let own = listed.is_some_and(|n| matches!(n.tag_name(), Some("p" | "div")));
    let shown = !own && label != "-";
    Some(if shown {
        format!("{label} ")
    } else {
        String::new()
    })
}

/// A paragraph that Word or Outlook shows as an entry of a list.
struct Entry {
    level: usize,
    mark: String,
    /// Markdown has no labels but numbers: any other entry is a paragraph.
    plain: bool,
}

impl Entry {
    fn of(node: &Dom) -> Option<Self> {
        let level = word_level(node)?;
        let label = label(&node.find(|n| is_label(n) && seen(n))?)?;
        let number = label.strip_suffix('.').and_then(|n| n.parse().ok());
        let mark = match number {
            Some(value) => numbered(value),
            None if label == "-" => "*   ".into(),
            None => format!("{label} "),
        };
        let plain = number.is_some() || label == "-";
        Some(Self { level, mark, plain })
    }

    fn beside(node: &Dom, before: bool) -> Option<Self> {
        match Node::Html(node.clone()).beside(before)? {
            Node::Html(other) => Self::of(&other),
            Node::Xml(_) => None,
        }
    }
}

/// The Markdown of a paragraph that is such an entry. Entries next to each other are one list.
pub(super) fn paragraph(handlers: &dyn Handlers, node: &Dom) -> Option<String> {
    let Entry { level, mark, plain } = Entry::of(node)?;
    let text = handlers.walk_children_content(node, Context::BLOCK);
    let text = text.trim_matches(['\n', ' ']);
    if text.is_empty() {
        return Some("\n\n".into());
    }
    let near = plain && Entry::beside(node, true).is_some_and(|above| above.plain);
    let start = if near { "\n" } else { "\n\n" };
    let last = Entry::beside(node, false).is_none();
    let end = if last { "\n\n" } else { "" };
    let margin = " ".repeat(4 * (level - 1));
    let text = indented(text, margin.len() + if plain { mark.len() } else { 0 });
    Some(format!("{start}{margin}{mark}{text}{end}"))
}
