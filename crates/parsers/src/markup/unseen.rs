//! What of a page nobody can bring to the screen. An element that hides itself, by the `hidden`
//! attribute, by a style `display:none`, `visibility:hidden`, or `visibility:collapse` written
//! on it, by the style that mails give a preview line (`mso-hide:all` and no height), or by a
//! rule `display:none` of a style sheet in the page (`sheets`), is left out with
//! all it holds, unless the page says how a person shows it: a control that shows names it from
//! outside of it (`aria-controls`, `href="#…"`, `data-target`, `data-bs-target`, `popovertarget`
//! or `commandfor`), or the page's own program names its id as a quoted word (`'more'`,
//! `"#more"`, or an item of a selector list) from outside of it, in an event handler (`onclick`
//! and the like) or a `javascript:` link of an element that shows, or in a script that the page
//! runs (not one it loads from elsewhere), which can also name the class of an element that a
//! style sheet hides, or its role is one that a click opens (a tab panel,
//! dialog, menu, list box or tooltip), or it is a `dialog` or a popover. In an element that only
//! `visibility:hidden` hides, an element that says `visibility:visible` shows.
//! `hidden="until-found"` hides nothing: the browser shows it when its words are searched. A page
//! that shows none of its words while some are hidden is hidden until a script shows it, as while
//! it loads: then nothing is left out, and a warning says so.
//!
//! Reason: what no visitor can bring to the screen is not what the page says, and in a search
//! index it can carry instructions to a model that nobody sees. An element that the page's own
//! program handles can come to the screen; a planted text has no such name. An id that is an
//! ordinary word can be named by chance, and then the element is read.
use super::sheets::Sheets;
use htmd::node::{Node as Dom, NodeType};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    hash::{Hash, Hasher},
    sync::atomic::{AtomicUsize, Ordering},
};

/// Roles of an element that a click opens.
const OPENED: [&str; 6] = [
    "tabpanel",
    "dialog",
    "alertdialog",
    "menu",
    "listbox",
    "tooltip",
];

thread_local! {
    /// What is left out of the pages being read on this thread, the innermost page last.
    static PAGES: RefCell<Vec<Page>> = const { RefCell::new(Vec::new()) };
}

/// How many of the pages that all threads are reading have an element that something else hides.
/// Without one, only an element that hides itself can be left out.
static RULED: AtomicUsize = AtomicUsize::new(0);

#[derive(Default)]
struct Page {
    /// The elements left out, each with how it is hidden and whether elements in it show
    /// themselves again
    elements: HashMap<Vec<u8>, (Hiding, bool)>,
    /// A bit for the mark of each of them. Most other elements of the page have none.
    marks: [u64; 8],
    /// Whether a style sheet hides one of them, or the hidden row around a cell
    ruled: bool,
}

impl Page {
    /// The bit of a node, which others can have as well.
    fn mark(node: &Dom) -> (usize, u64) {
        struct Mark(u64);
        impl Hasher for Mark {
            fn write(&mut self, bytes: &[u8]) {
                for byte in bytes {
                    self.write_u64(u64::from(*byte));
                }
            }
            fn write_usize(&mut self, n: usize) {
                self.write_u64(n as u64);
            }
            fn write_u64(&mut self, n: u64) {
                self.0 = (self.0.rotate_left(5) ^ n).wrapping_mul(0x9E37_79B9_7F4A_7C15);
            }
            fn finish(&self) -> u64 {
                self.0
            }
        }
        let mut mark = Mark(0);
        node.hash(&mut mark);
        let mark = mark.finish() >> 55;
        ((mark >> 6) as usize, 1 << (mark & 63))
    }

    fn leave_out(&mut self, node: &Dom, found: (Hiding, bool)) {
        let (at, mark) = Self::mark(node);
        self.marks[at] |= mark;
        self.elements.insert(key(node), found);
    }

    /// The rows and the cells in hidden rows of a table in which something shows itself again. They
    /// are read one by one, and each has to know that it is hidden.
    fn leave_out_cells(&mut self, rows: &Dom) {
        for node in rows.children().iter() {
            let tag = node.tag_name().unwrap_or("");
            let style = node.attr("style");
            if !(is_rows(tag) || matches!(tag, "td" | "th"))
                || visibility(style.as_deref()).is_some()
            {
                continue;
            }
            self.leave_out(&node, (Hiding::Visible, true));
            self.ruled = true;
            if is_rows(tag) {
                self.leave_out_cells(&node);
            }
        }
    }

    fn found(&self, node: &Dom) -> Option<(Hiding, bool)> {
        let (at, mark) = Self::mark(node);
        match self.marks[at] & mark {
            0 => None,
            _ => self.elements.get(&key(node)).copied(),
        }
    }
}

/// A node of one tree, as its `Hash` names it: htmd writes the tree and the place of the node in
/// it, so equal bytes mean the same node.
fn key(node: &Dom) -> Vec<u8> {
    #[derive(Default)]
    struct Bytes(Vec<u8>);
    impl Hasher for Bytes {
        fn write(&mut self, bytes: &[u8]) {
            self.0.extend_from_slice(bytes);
        }
        fn finish(&self) -> u64 {
            0
        }
    }
    let mut bytes = Bytes::default();
    node.hash(&mut bytes);
    bytes.0
}

/// How an element that the page being read leaves out is hidden, and whether elements in it show
/// themselves again. Outside of a page, as before this rule, one that hides itself is left out
/// whole.
fn found(node: &Dom) -> Option<(Hiding, bool)> {
    let own = || {
        hiding(
            node.attr("hidden").as_deref(),
            node.attr("style").as_deref(),
        )
    };
    // Most elements hide nothing, and asking for the page costs more than that.
    if RULED.load(Ordering::Relaxed) == 0 && own().is_none() {
        return None;
    }
    PAGES.with(|pages| match pages.borrow().last() {
        None => own().map(|hiding| (hiding, false)),
        Some(page) => page.found(node),
    })
}

/// Whether the page being read leaves out an element.
pub(super) fn left_out(node: &Dom) -> bool {
    found(node).is_some()
}

/// Whether the page being read leaves out an element that is not displayed, not only invisible.
pub(super) fn undisplayed(node: &Dom) -> bool {
    matches!(found(node), Some((Hiding::Displayed, _)))
}

/// How an element hides itself. A child can show itself again inside an element that only
/// `visibility:hidden` hides, never inside one that is not displayed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Hiding {
    Displayed,
    Visible,
}

/// Strip CSS `/* ... */` comments outside quoted strings from an inline `style`
/// value, replacing each comment with a space so adjacent tokens stay separated
/// per CSS Syntax §4.3.2.
pub(super) fn uncomment(style: &str) -> std::borrow::Cow<'_, str> {
    if memchr::memchr(b'/', style.as_bytes()).is_none() || !style.contains("/*") {
        return std::borrow::Cow::Borrowed(style);
    }
    let bytes = style.as_bytes();
    let mut out = String::with_capacity(style.len());
    let mut i = 0;
    let mut copy_from = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'"' | b'\'' => {
                let quote = bytes[i];
                i += 1;
                while i < bytes.len() {
                    if bytes[i] == b'\\' && i + 1 < bytes.len() {
                        i += 2;
                    } else if bytes[i] == quote {
                        i += 1;
                        break;
                    } else {
                        i += 1;
                    }
                }
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                out.push_str(&style[copy_from..i]);
                out.push(' ');
                i += 2;
                let mut closed = false;
                while i + 1 < bytes.len() {
                    if bytes[i] == b'*' && bytes[i + 1] == b'/' {
                        i += 2;
                        closed = true;
                        break;
                    }
                    i += 1;
                }
                if !closed {
                    return std::borrow::Cow::Owned(out);
                }
                copy_from = i;
            }
            _ => i += 1,
        }
    }
    out.push_str(&style[copy_from..]);
    std::borrow::Cow::Owned(out)
}

/// Whether a style names `display` or `visibility`. Most name neither, and mails have a style on
/// each element.
pub(super) fn displays(style: &str) -> bool {
    let style = style.as_bytes();
    memchr::memchr2_iter(b'y', b'Y', style).any(|end| {
        let ends = |word: &[u8]| {
            let start = end.checked_sub(word.len());
            start.is_some_and(|start| style[start..end].eq_ignore_ascii_case(word))
        };
        ends(b"displa") || ends(b"visibilit")
    })
}

/// Gives each rule of a style written on an element: its name in small letters, and its value.
pub(super) fn rules_of(style: &str, mut give: impl FnMut(&str, &str)) {
    for rule in uncomment(style).split(';') {
        if let Some((name, value)) = rule.split_once(':') {
            let value = value.split('!').next().unwrap_or_default();
            give(&name.trim().to_ascii_lowercase(), value.trim());
        }
    }
}

/// What a style written on an element says: whether it is not displayed, and its visibility if
/// it gives one. The last rule of each counts, as in a browser. The preview line of a mail can be
/// hidden without `display`: from Outlook by `mso-hide:all`, which no other program knows, and
/// from the others by a box without height that shows nothing beyond it. A page that folds a menu
/// by its height alone can open it again.
fn rules(style: Option<&str>) -> (bool, Option<bool>) {
    let (mut none, mut visible) = (false, None);
    let outlook = |style: &str| memchr::memmem::find(style.as_bytes(), b"mso-hide").is_some();
    let Some(style) = style.filter(|style| displays(style) || outlook(style)) else {
        return (none, visible);
    };
    let (mut hide, mut flat, mut cut) = (false, false, false);
    let clean = uncomment(style);
    for rule in clean.split(';') {
        let Some((key, value)) = rule.split_once(':') else {
            continue;
        };
        let (key, value) = (key.trim(), value.split('!').next().unwrap_or("").trim());
        if key.eq_ignore_ascii_case("display") {
            none = value.eq_ignore_ascii_case("none");
        } else if key.eq_ignore_ascii_case("visibility") {
            visible = match value {
                _ if value.eq_ignore_ascii_case("hidden")
                    || value.eq_ignore_ascii_case("collapse") =>
                {
                    Some(false)
                }
                _ if value.eq_ignore_ascii_case("visible") => Some(true),
                _ => None,
            };
        } else if key.eq_ignore_ascii_case("mso-hide") {
            hide = value.eq_ignore_ascii_case("all");
        } else if key.eq_ignore_ascii_case("max-height") {
            let number = value.trim_end_matches(|c: char| c.is_ascii_alphabetic() || c == '%');
            flat = number.parse::<f64>() == Ok(0.0);
        } else if key.eq_ignore_ascii_case("overflow") {
            cut = value.eq_ignore_ascii_case("hidden");
        }
    }
    (none || hide && flat && cut, visible)
}

/// How the element hides itself, if it does: the `hidden` attribute, unless the browser shows it
/// when its words are searched, or its own style.
pub(super) fn hiding(hidden: Option<&str>, style: Option<&str>) -> Option<Hiding> {
    if hidden.is_some_and(|value| !value.trim().eq_ignore_ascii_case("until-found")) {
        return Some(Hiding::Displayed);
    }
    match rules(style) {
        (true, _) => Some(Hiding::Displayed),
        (false, Some(false)) => Some(Hiding::Visible),
        _ => None,
    }
}

/// The visibility that a style gives an element, if it gives one.
pub(super) fn visibility(style: Option<&str>) -> Option<bool> {
    rules(style).1
}

/// Whether a tag names a row of a table or a group of rows.
fn is_rows(tag: &str) -> bool {
    matches!(tag, "tr" | "thead" | "tbody" | "tfoot")
}

/// Whether a style makes a row collapse, which takes it out of the table with all that it holds.
fn collapses(style: Option<&str>) -> bool {
    let mut collapses = false;
    rules_of(style.unwrap_or_default(), |name, value| {
        if name == "visibility" {
            collapses = value.eq_ignore_ascii_case("collapse");
        }
    });
    collapses
}

/// Whether a `<col>` or `<colgroup>` hides its column(s): via `hidden`
/// (except `until-found`), `display:none`, or `visibility:collapse` (CSS 2.1 §17.5.5;
/// plain `visibility:hidden` does not hide table columns per CSS 2.1 §17.3).
pub(super) fn column_hidden(node: &Dom) -> bool {
    match found(node) {
        None => return false,
        // Also by a rule of a style sheet
        Some((Hiding::Displayed, _)) => return true,
        Some((Hiding::Visible, _)) => {}
    }
    if node
        .attr("hidden")
        .is_some_and(|v| !v.trim().eq_ignore_ascii_case("until-found"))
    {
        return true;
    }
    let style = node.attr("style");
    let clean = uncomment(style.as_deref().unwrap_or_default());
    let (mut none, mut collapsed) = (false, false);
    for rule in clean.split(';') {
        let Some((key, value)) = rule.split_once(':') else {
            continue;
        };
        let (key, value) = (key.trim(), value.split('!').next().unwrap_or("").trim());
        if key.eq_ignore_ascii_case("display") {
            none = value.eq_ignore_ascii_case("none");
        } else if key.eq_ignore_ascii_case("visibility") {
            collapsed = value.eq_ignore_ascii_case("collapse");
        }
    }
    none || collapsed
}

/// Whether the page being read leaves out a node, by itself or by an element around it.
pub(super) fn within(node: &Dom) -> bool {
    // An element that says `visibility:visible` shows through an element that only
    // `visibility:hidden` hides.
    let mut lit = false;
    let mut at = Some(node.clone());
    while let Some(node) = at {
        if node.node_type() == NodeType::Element {
            if super::skipped(node.tag_name().unwrap_or("")) {
                return true;
            }
            match found(&node) {
                Some((Hiding::Displayed, _)) => return true,
                Some((Hiding::Visible, _)) if !lit => return true,
                _ => {}
            }
            lit |= visibility(node.attr("style").as_deref()) == Some(true);
        }
        at = node.parent();
    }
    false
}

/// Whether elements in a left-out element show themselves again.
pub(super) fn again(node: &Dom) -> bool {
    found(node).is_some_and(|(_, again)| again)
}

/// The elements in a left-out element that show themselves again, in order, none inside another.
pub(super) fn islands<'a>(node: &Dom<'a>) -> Vec<Dom<'a>> {
    let mut islands = vec![];
    if !again(node) {
        return islands;
    }
    let mut stack = vec![];
    let push = |stack: &mut Vec<Dom<'a>>, node: &Dom<'a>| {
        let mut child = node.last_child();
        while let Some(node) = child {
            child = node.prev_sibling();
            stack.push(node);
        }
    };
    push(&mut stack, node);
    while let Some(node) = stack.pop() {
        if node.node_type() != NodeType::Element || super::skipped(node.tag_name().unwrap_or("")) {
            continue;
        }
        if found(&node).is_some_and(|(hiding, _)| hiding == Hiding::Displayed) {
            continue;
        }
        if visibility(node.attr("style").as_deref()) == Some(true) {
            islands.push(node);
        } else {
            push(&mut stack, &node);
        }
    }
    islands
}

/// How the walk meets a node.
#[derive(Clone, Copy, PartialEq)]
enum Visit {
    Enter,
    Leave,
    /// An element that no page shows, such as its `head` or a script: what it holds is not walked.
    Pass,
}

/// The elements of a page that no page shows, such as its `head` and scripts, are not walked.
fn walk<'a>(root: &Dom<'a>, mut step: impl FnMut(&Dom<'a>, Visit)) {
    let mut open: Vec<Dom<'a>> = Vec::new();
    let mut next = root.first_child();
    loop {
        while let Some(node) = next {
            let element = node.node_type() == NodeType::Element;
            if element && super::skipped(node.tag_name().unwrap_or("")) {
                step(&node, Visit::Pass);
                next = node.next_sibling();
                continue;
            }
            step(&node, Visit::Enter);
            if element {
                next = node.first_child();
                open.push(node);
            } else {
                next = node.next_sibling();
            }
        }
        let Some(done) = open.pop() else {
            return;
        };
        step(&done, Visit::Leave);
        next = done.next_sibling();
    }
}

/// The script types that a browser runs (the JavaScript MIME types of the HTML standard).
const JAVASCRIPT: [&str; 16] = [
    "application/ecmascript",
    "application/javascript",
    "application/x-ecmascript",
    "application/x-javascript",
    "text/ecmascript",
    "text/javascript",
    "text/javascript1.0",
    "text/javascript1.1",
    "text/javascript1.2",
    "text/javascript1.3",
    "text/javascript1.4",
    "text/javascript1.5",
    "text/jscript",
    "text/livescript",
    "text/x-ecmascript",
    "text/x-javascript",
];

/// Whether a script is one that the page runs from its own text: not one that it loads from
/// elsewhere, which is not read, nor data or a template under a type of its own.
fn runs(script: &Dom) -> bool {
    if script.attr("src").is_some() {
        return false;
    }
    let kind = match (script.attr("type"), script.attr("language")) {
        (Some(kind), _) => kind.to_ascii_lowercase(),
        (None, Some(language)) if !language.trim().is_empty() => {
            format!("text/{}", language.trim().to_ascii_lowercase())
        }
        _ => String::new(),
    };
    let kind = kind.split(';').next().unwrap_or("").trim();
    kind.is_empty() || kind == "module" || JAVASCRIPT.contains(&kind)
}

/// The scripts that the page runs in an element that is not walked: the element itself, or
/// those in the `head`.
fn scripts<'a>(node: &Dom<'a>) -> Vec<Dom<'a>> {
    let mut scripts = vec![];
    let mut stack = vec![node.clone()];
    while let Some(node) = stack.pop() {
        match node.tag_name().unwrap_or("") {
            "script" if runs(&node) => scripts.push(node),
            "head" => {
                let mut child = node.last_child();
                while let Some(node) = child {
                    child = node.prev_sibling();
                    if node.node_type() == NodeType::Element {
                        stack.push(node);
                    }
                }
            }
            _ => {}
        }
    }
    scripts
}

/// The code of an attribute that the page runs, if it holds some: an event handler (`onclick`
/// and the like), or a `javascript:` link.
fn code<'v>(key: &str, value: &'v str) -> Option<&'v str> {
    if key.len() > 2 && key.get(..2).is_some_and(|on| on.eq_ignore_ascii_case("on")) {
        return Some(value);
    }
    let value = value.trim_start();
    let scheme = value
        .get(..11)
        .is_some_and(|s| s.eq_ignore_ascii_case("javascript:"));
    (key == "href" && scheme).then(|| &value[11..])
}

/// Calls `text` with each string of a program. Comments are passed over, and a quote that its line
/// ends before it closes opens no string, so that a stray quote costs one line at most. One pass
/// over the code.
fn quoted(code: &str, text: &mut impl FnMut(&str)) {
    let bytes = code.as_bytes();
    let mut at = 0;
    while let Some(&quote) = bytes.get(at) {
        match quote {
            b'/' if bytes.get(at + 1) == Some(&b'/') => {
                at = code[at..].find('\n').map_or(bytes.len(), |end| at + end);
            }
            b'/' if bytes.get(at + 1) == Some(&b'*') => {
                at = code[at + 2..]
                    .find("*/")
                    .map_or(bytes.len(), |end| at + 2 + end + 2);
            }
            b'\'' | b'"' | b'`' => {
                let (start, mut end) = (at + 1, at + 1);
                let closed = loop {
                    match bytes.get(end) {
                        None => break false,
                        Some(b'\\') => end += 2,
                        Some(&byte) if byte == quote => break true,
                        Some(b'\n') if quote != b'`' => break false,
                        Some(_) => end += 1,
                    }
                };
                if !closed {
                    at = end;
                    continue;
                }
                text(&code[start..end]);
                at = end + 1;
            }
            _ => at += 1,
        }
    }
}

/// What a page leaves out, how much of each kind, and whether it is hidden until a script shows it.
#[derive(Default)]
pub(super) struct Unseen {
    page: Page,
    /// The tags of the elements left out, so that the converter can pass over them.
    pub(super) tags: Vec<String>,
    /// The parts left out, each counted once whatever it holds, by kind.
    pub(super) counts: Vec<(&'static str, usize)>,
    /// All words of the page are hidden: it is read whole.
    pub(super) loading: bool,
}

/// An element that hides itself.
struct Part<'a> {
    node: Dom<'a>,
    tag: String,
    hiding: Hiding,
    /// Its place in the order of the elements of the page, and the place after its last element.
    start: usize,
    end: usize,
    /// The nearest element around it that hides itself.
    outer: Option<usize>,
    /// Its role or its kind says that a click opens it.
    opened: bool,
    /// A rule of a style sheet hides it.
    ruled: bool,
    /// Its letters and digits, and its pictures.
    letters: usize,
    pictures: usize,
    /// Those of them that `visibility:visible` shows again.
    lit: (usize, usize),
    /// Its letters and digits that stand in no element in it that hides itself, nor in text for
    /// browsers without scripts, nor in an element that shows itself again.
    own: usize,
}

/// An element being walked.
struct Frame {
    part: Option<usize>,
    hiding: Option<Hiding>,
    /// Whether `visibility` lets it show.
    visible: bool,
    letters: usize,
    pictures: usize,
    lit: (usize, usize),
}

/// A control of the page: its place, the innermost element around it that hides itself, and the
/// ids and classes that it names.
struct Control {
    place: usize,
    guard: Option<usize>,
    ids: Vec<String>,
    classes: Vec<String>,
}

/// Code that the page runs, which can name the elements that it handles: a script, or an element
/// with an event handler or a `javascript:` link, with its place and the innermost element around
/// it that hides itself. A script runs wherever it stands.
struct Program<'a> {
    node: Dom<'a>,
    place: usize,
    guard: Option<usize>,
}

/// A step of the walk over what can be shown.
enum Step {
    Control(usize),
    Show(usize),
}

impl Unseen {
    /// Find what nothing on the page can show. `text` is its source, if it has a style sheet.
    pub(super) fn find(root: &Dom, text: Option<&str>) -> Self {
        let sheets = text.and_then(|text| Sheets::read(root, text));
        // The elements that a style sheet hides, by their classes
        let mut classes: HashMap<String, Vec<usize>> = HashMap::new();
        let (mut parts, mut controls) = (Vec::<Part>::new(), Vec::<Control>::new());
        // The first element with each id, if it hides itself: the one that a control names.
        let mut ids: HashMap<String, Option<usize>> = HashMap::new();
        let (mut frames, mut inner) = (Vec::<Frame>::new(), Vec::<usize>::new());
        // `seen`: the letters and digits that show, outside of what hides itself.
        let (mut place, mut fallback, mut seen) = (0, 0, 0);
        let mut programs = Vec::<Program>::new();
        walk(root, |node, visit| {
            if visit == Visit::Pass {
                // Scripts in text for browsers without scripts never run.
                if fallback == 0 {
                    for node in scripts(node) {
                        let guard = None;
                        programs.push(Program { node, place, guard });
                        place += 1;
                    }
                }
                return;
            }
            let entering = visit == Visit::Enter;
            if node.node_type() != NodeType::Element {
                let Some(text) = node.text() else {
                    return;
                };
                let letters = text.chars().filter(|c| c.is_alphanumeric()).count();
                let Some(frame) = frames.last_mut() else {
                    seen += letters;
                    return;
                };
                frame.letters += letters;
                if frame.visible {
                    frame.lit.0 += letters;
                }
                // Text for browsers without scripts says nothing of what the page shows.
                if fallback > 0 {
                    return;
                }
                match inner.last() {
                    None => seen += letters,
                    Some(&part) if frame.visible && parts[part].hiding == Hiding::Visible => {
                        seen += letters;
                    }
                    Some(&part) => parts[part].own += letters,
                }
                return;
            }
            let tag = node.tag_name().unwrap_or("");
            if !entering {
                let Some(frame) = frames.pop() else {
                    return;
                };
                fallback -= usize::from(tag == "noscript");
                if let Some(at) = frame.part {
                    inner.pop();
                    let part = &mut parts[at];
                    (part.end, part.letters, part.pictures) =
                        (place, frame.letters, frame.pictures);
                    part.lit = frame.lit;
                }
                if let Some(outer) = frames.last_mut() {
                    outer.letters += frame.letters;
                    outer.pictures += frame.pictures;
                    // Nothing in an element that is not displayed shows.
                    if frame.hiding != Some(Hiding::Displayed) {
                        outer.lit.0 += frame.lit.0;
                        outer.lit.1 += frame.lit.1;
                    }
                }
                return;
            }
            let attrs = node.attrs();
            let own = match hiding(attrs.get("hidden"), attrs.get("style")) {
                Some(Hiding::Visible) if is_rows(tag) && collapses(attrs.get("style")) => {
                    Some(Hiding::Displayed)
                }
                own => own,
            };
            let ruled = own != Some(Hiding::Displayed)
                && (sheets.as_ref()).is_some_and(|sheets| sheets.hides(node, tag, &attrs));
            let hiding = if ruled { Some(Hiding::Displayed) } else { own };
            let part = hiding.map(|hiding| {
                let opened = tag == "dialog"
                    || attrs.get("popover").is_some()
                    || (attrs.get("role")).is_some_and(|role| {
                        let mut roles = role.split_whitespace();
                        roles.any(|role| OPENED.iter().any(|o| role.eq_ignore_ascii_case(o)))
                    });
                parts.push(Part {
                    node: node.clone(),
                    tag: tag.to_owned(),
                    hiding,
                    start: place,
                    end: place,
                    outer: inner.last().copied(),
                    opened,
                    ruled,
                    letters: 0,
                    pictures: 0,
                    lit: (0, 0),
                    own: 0,
                });
                inner.push(parts.len() - 1);
                parts.len() - 1
            });
            if let Some(id) = attrs.get("id").map(str::trim).filter(|id| !id.is_empty()) {
                ids.entry(id.to_owned()).or_insert(part);
            }
            if let Some(part) = part.filter(|_| ruled) {
                let own = attrs.get("class").unwrap_or_default();
                for class in own.split_ascii_whitespace() {
                    classes.entry(class.to_owned()).or_default().push(part);
                }
            }
            let (mut named, mut named_classes) = (vec![], vec![]);
            for (key, value) in &attrs {
                let value = value.trim();
                match key {
                    "aria-controls" => named.extend(value.split_whitespace().map(str::to_owned)),
                    "href" | "data-target" | "data-bs-target" => {
                        if let Some(id) = value.strip_prefix('#')
                            && !id.contains(|c: char| c.is_whitespace() || c == ',')
                        {
                            named.push(id.to_owned());
                        }
                        named_classes.extend(value.strip_prefix('.').map(str::to_owned));
                    }
                    "popovertarget" | "commandfor" => named.push(value.to_owned()),
                    _ => {}
                }
            }
            named.retain(|id| !id.is_empty());
            let guard = inner.last().copied();
            if !named.is_empty() || !named_classes.is_empty() {
                controls.push(Control {
                    place,
                    guard,
                    ids: named,
                    classes: named_classes,
                });
            }
            if attrs.iter().any(|(key, value)| code(key, value).is_some()) {
                let node = node.clone();
                programs.push(Program { node, place, guard });
            }
            fallback += usize::from(tag == "noscript");
            let visible = visibility(attrs.get("style"))
                .unwrap_or_else(|| frames.last().is_none_or(|frame| frame.visible));
            let pictures = usize::from(tag == "img");
            let lit = (0, if visible { pictures } else { 0 });
            frames.push(Frame {
                part,
                hiding,
                visible,
                letters: 0,
                pictures,
                lit,
            });
            place += 1;
        });
        // What the page's program names: the text of a string (`'more'`, `"#more"`), or an item of
        // a selector list in it (`"#one, #two"`), looked up among the ids of the page, and each word
        // of a string among the classes of what a style sheet hides.
        for program in programs {
            let (mut named, mut named_classes) = (HashSet::new(), HashSet::new());
            let mut name = |text: &str| {
                for item in text.split(',') {
                    let item = item.trim();
                    let id = item.strip_prefix('#').unwrap_or(item);
                    if ids.contains_key(id) && !named.contains(id) {
                        named.insert(id.to_owned());
                    }
                }
                if classes.is_empty() {
                    return;
                }
                for word in text.split(|c: char| !(c.is_alphanumeric() || matches!(c, '-' | '_'))) {
                    if classes.contains_key(word) && !named_classes.contains(word) {
                        named_classes.insert(word.to_owned());
                    }
                }
            };
            if program.node.tag_name() == Some("script") {
                let mut child = program.node.first_child();
                while let Some(node) = child {
                    child = node.next_sibling();
                    if let Some(text) = node.text() {
                        quoted(&text, &mut name);
                    }
                }
            } else {
                for (key, value) in &program.node.attrs() {
                    if let Some(code) = code(key, value) {
                        quoted(code, &mut name);
                    }
                }
            }
            if !named.is_empty() || !named_classes.is_empty() {
                controls.push(Control {
                    place: program.place,
                    guard: program.guard,
                    ids: named.into_iter().collect(),
                    classes: named_classes.into_iter().collect(),
                });
            }
        }
        Self::settle(&parts, &controls, &ids, &classes, seen)
    }

    /// Which elements that hide themselves a person can bring to the screen: those that a role
    /// opens, and those that a control that shows names from outside of them.
    fn settle(
        parts: &[Part<'_>],
        controls: &[Control],
        ids: &HashMap<String, Option<usize>>,
        classes: &HashMap<String, Vec<usize>>,
        seen: usize,
    ) -> Self {
        let mut revealed: Vec<bool> = parts.iter().map(|part| part.opened).collect();
        let mut shown = vec![false; parts.len()];
        let (mut guarded, mut inside) = (vec![vec![]; parts.len()], vec![vec![]; parts.len()]);
        let mut work = vec![];
        for (at, control) in controls.iter().enumerate() {
            match control.guard {
                Some(guard) => guarded[guard].push(at),
                None => work.push(Step::Control(at)),
            }
        }
        for (at, part) in parts.iter().enumerate() {
            match part.outer {
                Some(outer) => inside[outer].push(at),
                None if revealed[at] => work.push(Step::Show(at)),
                None => {}
            }
        }
        while let Some(step) = work.pop() {
            match step {
                Step::Control(at) => {
                    let control = &controls[at];
                    let by_id = control.ids.iter().filter_map(|id| *ids.get(id)?);
                    let by_class = control
                        .classes
                        .iter()
                        .filter_map(|class| classes.get(class));
                    for target in by_id.chain(by_class.flatten().copied()) {
                        let part = &parts[target];
                        // A control inside of the element cannot be reached while it is hidden.
                        if revealed[target] || (part.start..part.end).contains(&control.place) {
                            continue;
                        }
                        revealed[target] = true;
                        if part.outer.is_none_or(|outer| shown[outer]) {
                            work.push(Step::Show(target));
                        }
                    }
                }
                Step::Show(at) => {
                    if std::mem::replace(&mut shown[at], true) {
                        continue;
                    }
                    work.extend(guarded[at].iter().map(|&control| Step::Control(control)));
                    let open = inside[at].iter().filter(|&&part| revealed[part]);
                    work.extend(open.map(|&part| Step::Show(part)));
                }
            }
        }
        // The parts left out that stand in no other part left out, with what of them is hidden.
        let outermost = (0..parts.len())
            .filter(|&at| !revealed[at] && parts[at].outer.is_none_or(|outer| shown[outer]))
            .map(|at| {
                let part = &parts[at];
                let (letters, pictures) = match part.hiding {
                    Hiding::Visible => (
                        part.letters.saturating_sub(part.lit.0),
                        part.pictures.saturating_sub(part.lit.1),
                    ),
                    Hiding::Displayed => (part.letters, part.pictures),
                };
                (part, letters, pictures)
            })
            .collect::<Vec<_>>();
        let own: usize = (0..parts.len())
            .filter(|&at| shown[at])
            .map(|at| parts[at].own)
            .sum();
        if seen + own == 0 && outermost.iter().any(|&(_, letters, _)| letters > 0) {
            return Self {
                loading: true,
                ..Self::default()
            };
        }
        let mut counts: HashMap<&'static str, usize> = HashMap::new();
        for &(part, letters, pictures) in &outermost {
            let kind = match part.tag.as_str() {
                _ if letters == 0 && pictures == 0 => continue,
                "table" => "tables",
                "thead" | "tbody" | "tfoot" | "tr" => "rows",
                "td" | "th" => "cells",
                "img" => "pictures",
                _ if letters == 0 => "pictures",
                _ => "text",
            };
            *counts.entry(kind).or_default() += 1;
        }
        let mut unseen = Self::default();
        let mut tags = HashSet::new();
        for (_, part) in parts.iter().enumerate().filter(|&(at, _)| !revealed[at]) {
            let islands = part.hiding == Hiding::Visible && part.lit != (0, 0);
            unseen.page.leave_out(&part.node, (part.hiding, islands));
            if islands && is_rows(&part.tag) {
                unseen.page.leave_out_cells(&part.node);
            }
            unseen.page.ruled |= part.ruled;
            tags.insert(part.tag.clone());
        }
        unseen.tags = tags.into_iter().collect();
        unseen.tags.sort_unstable();
        unseen.counts = counts.into_iter().collect();
        unseen.counts.sort_unstable();
        unseen
    }

    /// Read the page with what it leaves out, until the returned guard is dropped.
    pub(super) fn enter(&mut self) -> Reading {
        let page = std::mem::take(&mut self.page);
        RULED.fetch_add(usize::from(page.ruled), Ordering::Relaxed);
        PAGES.with(|pages| pages.borrow_mut().push(page));
        Reading
    }
}

/// While it lives, the page that was entered is the one being read on this thread.
pub(super) struct Reading;

impl Drop for Reading {
    fn drop(&mut self) {
        let page = PAGES.with(|pages| pages.borrow_mut().pop());
        let ruled = page.is_some_and(|page| page.ruled);
        RULED.fetch_sub(usize::from(ruled), Ordering::Relaxed);
    }
}
