//! Text that a page raises or lowers by a style. Google Docs and other programs that write pages and
//! mails have no `<sup>` around an exponent: they say `vertical-align:super`, in a style on its element
//! or in a rule for its class.
//!
//! The same words move labels and icons to their place on a line. So such a text counts only if it
//! touches text that stands on the line, or is as short as an exponent or the mark of a note.
use super::{
    nodes::{joined, key, made, shared},
    shallow::block,
    sheets::Lifts,
    unseen::{Visit, walk},
};
use doctwill_core::scripts::Script;
use htmd::node::Node as Dom;
use memchr::memmem;
use std::{
    cell::RefCell,
    collections::HashMap,
    sync::atomic::{AtomicUsize, Ordering},
};

/// The most signs of a mark that stands apart from other text.
const SIGNS: usize = 8;

#[derive(Clone)]
enum Position {
    Script(Script),
    Block(Vec<usize>),
}

type Elements = HashMap<Vec<u8>, Position>;

thread_local! {
    /// Those of the pages being read on this thread, the innermost page last.
    static PAGES: RefCell<Vec<Elements>> = const { RefCell::new(Vec::new()) };
}

/// How many of the pages that all threads are reading have such an element. Asking for the page takes
/// longer than this, and most have none.
static READING: AtomicUsize = AtomicUsize::new(0);

/// The elements of a page whose text a style raises or lowers.
#[derive(Default)]
pub(super) struct Lifted {
    elements: Elements,
    /// Their tags, for the converter.
    pub(super) tags: Vec<&'static str>,
}

/// Text off its line: that of an element which a style moves, with neighbours that move the same way,
/// or that of a `<sup>`, in which all moves with it.
struct Moved<'a> {
    how: Option<(Script, bool)>,
    attached: bool,
    nodes: Vec<Dom<'a>>,
    text: String,
    /// Whether text that stands on the line is right beside it.
    touches: bool,
}

/// The elements that hold a part of a line of text.
const PHRASES: [&str; 18] = [
    "a", "abbr", "b", "bdi", "bdo", "big", "cite", "dfn", "em", "font", "i", "ins", "mark", "nobr",
    "small", "span", "strong", "u",
];

/// Whether a page says one of the two words anywhere.
fn named(text: &str) -> bool {
    if (text.contains("font-size") || text.contains("FONT-SIZE"))
        && ["vertical-align", "VERTICAL-ALIGN", "position", "POSITION"]
            .iter()
            .any(|s| text.contains(s))
    {
        return true;
    }
    ["vertical-align", "VERTICAL-ALIGN"].iter().any(|name| {
        memmem::find_iter(text.as_bytes(), name).any(|at| {
            let value = text[at + name.len()..].trim_start().strip_prefix(':');
            let start = value.and_then(|value| value.trim_start().get(..3));
            start.is_some_and(|start| {
                start.eq_ignore_ascii_case("sup") || start.eq_ignore_ascii_case("sub")
            })
        })
    })
}

/// Whether a page can raise or lower text, by a tag or by a style.
pub(super) fn may(text: &str) -> bool {
    let tag = |name: &str| memmem::find(text.as_bytes(), name.as_bytes()).is_some();
    ["<sup", "<sub", "<SUP", "<SUB"].into_iter().any(tag) || named(text) || may_break(text)
}

/// Whether a text says something raised: digits or letters, the mark of a note or a charge. An icon
/// does not.
fn says(text: &str) -> bool {
    let mark = |c| matches!(c, '*' | '†' | '‡' | '§' | '¶' | '+' | '-' | '−' | '–');
    text.contains(char::is_alphanumeric) || !text.is_empty() && text.chars().all(mark)
}

/// Whether it is as short as an exponent or a mark, and no word.
fn short(text: &str) -> bool {
    let mut letters = 0;
    text.chars().count() <= SIGNS
        && !text.chars().any(|c| {
            letters = if c.is_alphabetic() { letters + 1 } else { 0 };
            letters > 2 || c.is_whitespace()
        })
}

impl Lifted {
    /// `text` is the source of the page.
    pub(super) fn find(root: &Dom, text: &str) -> Self {
        let mut lifted = Self::default();
        if may_break(text) {
            lifted.blocks(root);
        }
        if !named(text) {
            return lifted;
        }
        let lifts = Lifts::read(root);
        let (mut open, mut ended) = (None::<Moved>, None::<Moved>);
        // The last sign before a moved text, if it stands on the line
        let mut last = None;
        walk(root, |node, visit| {
            if let Some(text) = node.text() {
                let Some(first) = text.chars().next() else {
                    return;
                };
                let joins =
                    |before: char, after: char| !before.is_whitespace() && !after.is_whitespace();
                if let Some(mut moved) = ended.take() {
                    let end = moved.text.chars().next_back().filter(|_| open.is_none());
                    moved.touches |= end.is_some_and(|end| joins(end, first));
                    lifted.settle(moved);
                }
                last = match &mut open {
                    Some(moved) => {
                        moved.touches |= last.is_some_and(|last| joins(last, first));
                        moved.text += &text;
                        None
                    }
                    None => text.chars().next_back(),
                };
                return;
            }
            let Some(tag) = node.tag_name() else {
                return;
            };
            if block(tag) || tag == "br" {
                // A text of several lines is no exponent.
                if let Some(moved) = &mut open {
                    moved.how = None;
                }
                ended
                    .take()
                    .into_iter()
                    .for_each(|moved| lifted.settle(moved));
                last = None;
            } else if visit == Visit::Leave {
                if let Some(moved) = open.take_if(|moved| moved.nodes.last() == Some(node))
                    && let Some(before) = ended.replace(moved)
                {
                    lifted.settle(before);
                }
            } else if visit == Visit::Enter && open.is_none() {
                let phrase = PHRASES.contains(&tag);
                let how = phrase.then(|| lifts.of(node, tag, &node.attrs())).flatten();
                if how.is_some() || matches!(tag, "sup" | "sub") {
                    let same = ended.take_if(|moved| how.is_some() && moved.how == how);
                    let mut moved = same.unwrap_or_else(|| Moved {
                        how,
                        attached: last.is_some_and(char::is_alphanumeric),
                        nodes: Vec::new(),
                        text: String::new(),
                        touches: false,
                    });
                    moved.nodes.push(node.clone());
                    open = Some(moved);
                }
            }
        });
        ended.into_iter().for_each(|moved| lifted.settle(moved));
        lifted
    }

    fn settle(&mut self, moved: Moved) {
        let text = moved.text.trim();
        let Some((script, offset)) = moved.how else {
            return;
        };
        if offset
            && !(moved.attached
                && text == moved.text
                && short(text)
                && text.contains(char::is_numeric))
        {
            return;
        }
        if !(says(text) && (moved.touches || short(text))) {
            return;
        }
        let mut one = Vec::new();
        for (at, node) in moved.nodes.iter().enumerate() {
            self.elements
                .entry(key(node))
                .or_insert(Position::Script(script));
            // The converter gives neighbours as one element, with the text of them all.
            let next = joined(node) && at + 1 < moved.nodes.len();
            if next || !one.is_empty() {
                if one.is_empty() {
                    one = shared(node);
                }
                one.extend(words(node).as_bytes());
                if !next {
                    self.elements
                        .entry(std::mem::take(&mut one))
                        .or_insert(Position::Script(script));
                }
            }
            let tag = PHRASES.iter().find(|&&tag| node.tag_name() == Some(tag));
            self.tags.extend(tag.filter(|tag| !self.tags.contains(tag)));
        }
    }

    /// Read the page with these elements, until the returned guard is dropped.
    pub(super) fn enter(&mut self) -> Reading {
        let elements = std::mem::take(&mut self.elements);
        READING.fetch_add(usize::from(!elements.is_empty()), Ordering::Relaxed);
        PAGES.with(|pages| pages.borrow_mut().push(elements));
        Reading
    }
}

/// The text of an element that holds nothing else.
fn words(node: &Dom) -> String {
    let text = node
        .first_child()
        .and_then(|child| Some(child.text()?.to_string()));
    text.unwrap_or_default()
}

/// How a style moves the text of an element of the page being read.
fn position(node: &Dom) -> Option<Position> {
    if READING.load(Ordering::Relaxed) == 0 {
        return None;
    }
    PAGES.with(|pages| {
        let pages = pages.borrow();
        let elements = pages.last().filter(|elements| !elements.is_empty())?;
        let name = match made(node) {
            true => [shared(node), words(node).into()].concat(),
            false => key(node),
        };
        elements.get(&name).cloned()
    })
}

/// Style rules are needed only for pages that name a block display.
fn may_break(text: &str) -> bool {
    let bytes = text.as_bytes();
    memchr::memchr2_iter(b'y', b'Y', bytes).any(|i| {
        if i < 6 || !bytes[i - 6..i].eq_ignore_ascii_case(b"displa") {
            return false;
        }
        let rest = text[i + 1..].trim_start();
        if rest.starts_with("/*") {
            return true;
        }
        let Some(value) = rest.strip_prefix(':') else {
            return false;
        };
        let value = value.trim_start();
        let prefix = value
            .split(|c: char| !(c.is_ascii_alphabetic() || c == '-'))
            .next()
            .unwrap_or("");
        super::sheets::separate(prefix) || value.starts_with("/*")
    })
}

impl Lifted {
    fn blocks(&mut self, root: &Dom) {
        let rules = super::sheets::Blocks::read(root);
        let mut parts = Vec::new();
        let mut shared_name = Vec::new();
        let mut start = 0;
        walk(root, |node, visit| {
            if visit != Visit::Enter {
                return;
            }
            let Some(name) = node.tag_name() else {
                return;
            };
            let Some(&tag) = PHRASES.iter().find(|&&tag| tag == name) else {
                return;
            };
            if !rules.of(node, tag, &node.attrs()) {
                return;
            }
            self.elements.insert(key(node), Position::Block(Vec::new()));
            if !self.tags.contains(&tag) {
                self.tags.push(tag);
            }
            let next = joined(node);
            if next || !parts.is_empty() {
                if parts.is_empty() {
                    shared_name = shared(node);
                    start = shared_name.len();
                }
                shared_name.extend(words(node).as_bytes());
                if next {
                    parts.push(shared_name.len() - start);
                } else {
                    self.elements.insert(
                        std::mem::take(&mut shared_name),
                        Position::Block(std::mem::take(&mut parts)),
                    );
                }
            }
        });
    }
}

/// Match byte positions in the source text to positions in the
/// Markdown already produced by the converter. It can collapse white
/// space and insert escapes. A mismatch must never reinsert a word.
fn boundaries(raw: &str, parts: &[usize], body: &str) -> Option<Vec<usize>> {
    if let Some(at) = body.find(raw) {
        return parts
            .iter()
            .map(|&end| raw.get(..end).map(|_| at + end))
            .collect();
    }
    let align = |prefix: &str| {
        let mut rest = body.strip_prefix(prefix)?;
        let mut marks = Vec::with_capacity(parts.len());
        let mut space = false;
        for (i, c) in raw.char_indices() {
            if c.is_ascii_whitespace() {
                if !space && rest.starts_with(char::is_whitespace) {
                    rest = rest.trim_start_matches(char::is_whitespace);
                }
                space = true;
            } else {
                if c.is_ascii_punctuation()
                    && let Some(after) = rest.strip_prefix('\\')
                    && after.starts_with(c)
                {
                    rest = after;
                }
                rest = rest.strip_prefix(c)?;
                space = false;
            }
            if parts.get(marks.len()) == Some(&(i + c.len_utf8())) {
                marks.push(body.len() - rest.len());
            }
        }
        (marks.len() == parts.len()).then_some(marks)
    };
    ["", "**", "*", "***", "["].iter().find_map(|s| align(s))
}

/// Identical neighbouring spans can become one synthetic text element.
/// Restore boundaries only in the rendered text, never by copying source
/// words that the visibility checks may have removed.
pub(super) fn breaks(node: &Dom, body: &mut String) -> bool {
    let Some(Position::Block(parts)) = position(node) else {
        return false;
    };
    if !parts.is_empty() {
        let raw = words(node);
        if let Some(ends) = boundaries(&raw, &parts, body) {
            let mut lines = String::with_capacity(body.len());
            let mut from = 0;
            for until in ends {
                let Some(part) = body.get(from..until) else {
                    return false;
                };
                lines.push_str(part);
                lines.push_str("  \n");
                from = until;
            }
            lines.push_str(&body[from..]);
            *body = lines;
        }
    }
    if !body.trim().is_empty() {
        *body = format!("\n\n{}\n\n", body.trim());
    }
    true
}

pub(super) fn separated(node: &Dom) -> bool {
    matches!(position(node), Some(Position::Block(_)))
}

pub(super) fn script(node: &Dom) -> Option<Script> {
    match position(node) {
        Some(Position::Script(script)) => Some(script),
        _ => None,
    }
}

/// While it lives, the page that was entered is the one being read on this thread.
pub(super) struct Reading;

impl Drop for Reading {
    fn drop(&mut self) {
        let page = PAGES.with(|pages| pages.borrow_mut().pop());
        let some = page.is_some_and(|elements| !elements.is_empty());
        READING.fetch_sub(usize::from(some), Ordering::Relaxed);
    }
}
