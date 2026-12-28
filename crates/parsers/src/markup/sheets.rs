//! The style sheets that a page or a mail holds, as far as they take elements off the screen.
//!
//! Many mails begin with a line for the list of an inbox, and pages hold messages, menus and copies
//! for other screens. A rule such as `.preheader { display: none }` keeps them out of view.
//!
//! An element counts as hidden only if no rule of the page can bring it back. A rule for another
//! screen, for a state such as `:hover`, or for a class that the element can still get shows it as
//! well, if it is strong enough to win. A selector that is not understood here hides nothing.
//!
//! The rules that raise or lower text ([`Lifts`]) are read the same way.
use super::unseen::{displays, uncomment};
use doctwill_core::scripts::Script;
use htmd::node::{Node as Dom, NodeAttrs};
use memchr::{memchr2, memchr3, memmem};
use std::{borrow::Cow, cell::Cell, cmp::Reverse, collections::HashMap};

/// Most checks of a rule for one page. Past them, what a rule may hide is hidden.
const CHECKS: usize = 1 << 22;

/// How strong a rule is: whether it is important, whether it stands in no layer, how exactly it
/// names the element, and its place.
type Strength = (bool, bool, u32, usize);

/// What a selector asks of one element.
#[derive(Default)]
struct Asked {
    /// Empty for any
    tag: String,
    ids: Vec<String>,
    classes: Vec<String>,
    attributes: Vec<Attribute>,
    /// Whether the element right around it has to fit what stands before it in the selector
    child: bool,
}

/// What a selector asks of an attribute, such as `[class~="wide"]`.
struct Attribute {
    name: String,
    /// The sign before `=`, which can be missing. With `]` any value fits.
    sign: char,
    value: String,
}

impl Attribute {
    /// The text between the brackets
    fn read(text: &str) -> Option<Self> {
        let (name, rest) = name(text.trim_start())?;
        let rest = rest.trim();
        let (sign, value) = match rest.split_once('=') {
            Some(("", value)) => ('=', value),
            Some((sign @ ("~" | "|" | "^" | "$" | "*"), value)) => (sign.chars().next()?, value),
            None if rest.is_empty() => (']', ""),
            _ => return None,
        };
        let value = value.trim();
        let bare = value.trim_matches(['"', '\'']);
        let quoted = value.len() - bare.len();
        // Such as `"a" i`, for which capitals count for nothing
        let known = matches!(quoted, 0 | 2) && !bare.contains(['"', '\'', '\\']);
        let known = known && (quoted == 2 || !bare.contains(char::is_whitespace));
        known.then(|| Self {
            name: name.to_ascii_lowercase(),
            sign,
            value: bare.to_owned(),
        })
    }

    /// Whether it can only change with the element itself. A program sets others to show a state,
    /// such as `aria-expanded`.
    fn lasts(&self) -> bool {
        matches!(&*self.name, "class" | "id")
    }

    fn fits(&self, attrs: &NodeAttrs) -> bool {
        let value = &*self.value;
        attrs.get(&self.name).is_some_and(|own| match self.sign {
            ']' => true,
            '=' => own == value,
            '~' => own.split_ascii_whitespace().any(|own| own == value),
            '|' => own.split('-').next() == Some(value) || own == value,
            _ if value.is_empty() => false,
            '^' => own.starts_with(value),
            '$' => own.ends_with(value),
            _ => own.contains(value),
        })
    }
}

struct Selector {
    /// From the element itself outwards
    parts: Vec<Asked>,
    /// Whether it has nothing but tags, names and the elements around, so that no state of the page
    /// changes what it asks for
    exact: bool,
    weight: u32,
}

struct Rule {
    parts: Vec<Asked>,
    strength: Strength,
}

/// Rules by a name that they ask for
#[derive(Default)]
struct Named {
    rules: HashMap<String, Vec<usize>>,
    /// Marks of the names that there are. Few names of a page have a rule here, and the mark of
    /// most others is missing.
    marks: [u64; 4],
}

impl Named {
    fn mark(name: &str) -> (usize, u64) {
        let name = name.as_bytes();
        let (first, last) = (name.first().unwrap_or(&0), name.last().unwrap_or(&0));
        let mark = first.wrapping_mul(7) ^ last.wrapping_mul(29) ^ (name.len() as u8);
        (usize::from(mark >> 6), 1 << (mark & 63))
    }

    fn add(&mut self, name: &str, rule: usize) {
        let (at, mark) = Self::mark(name);
        self.marks[at] |= mark;
        self.rules.entry(name.to_owned()).or_default().push(rule);
    }

    fn get(&self, name: &str) -> &[usize] {
        let (at, mark) = Self::mark(name);
        match self.marks[at] & mark {
            0 => &[],
            _ => self.rules.get(name).map_or(&[], |rules| &**rules),
        }
    }
}

/// Rules by what they ask of the element itself.
#[derive(Default)]
struct Rules {
    all: Vec<Rule>,
    ids: Named,
    classes: Named,
    /// Those that ask for no name
    tags: Named,
    /// Those that ask for no tag either
    any: Vec<usize>,
}

impl Rules {
    /// With `any`, an element is near the rule if it has one of the names. Another can come later.
    fn add(&mut self, rule: Rule, any: bool) {
        let at = self.all.len();
        let Asked {
            tag, ids, classes, ..
        } = &rule.parts[0];
        let count = if any { usize::MAX } else { 1 };
        for id in ids.iter().take(count) {
            self.ids.add(id, at);
        }
        for class in classes.iter().take(count) {
            self.classes.add(class, at);
        }
        match (ids.is_empty() && classes.is_empty(), tag.is_empty()) {
            (true, true) => self.any.push(at),
            (true, false) => self.tags.add(tag, at),
            _ => {}
        }
        self.all.push(rule);
    }

    /// The rules that may fit an element. A rule can come twice.
    fn near<'a>(&'a self, tag: &str, attrs: &'a NodeAttrs) -> impl Iterator<Item = &'a Rule> {
        self.lists(tag, attrs).flatten().map(|&at| &self.all[at])
    }

    /// Their places, name by name.
    fn lists<'a>(&'a self, tag: &str, attrs: &'a NodeAttrs) -> impl Iterator<Item = &'a [usize]> {
        let id = attrs
            .get("id")
            .map_or(&[][..], |id| self.ids.get(id.trim()));
        let classes = attrs.get("class").unwrap_or_default();
        let classes = classes.split_ascii_whitespace();
        let classes = classes.map(|class| self.classes.get(class));
        let found = [id, self.tags.get(tag), &self.any].into_iter();
        found.chain(classes)
    }

    /// Put the strongest rules for each name first.
    fn sort(&mut self) {
        let named = [&mut self.ids, &mut self.classes, &mut self.tags].into_iter();
        let named = named.flat_map(|named| named.rules.values_mut());
        for list in named.chain([&mut self.any]) {
            list.sort_unstable_by_key(|&at| Reverse(self.all[at].strength));
        }
    }
}

/// The rules that hide elements, and those that show them.
#[derive(Default)]
pub(super) struct Sheets {
    hiding: Rules,
    showing: Rules,
    checks: Cell<usize>,
}

/// A name in a selector, with its escapes read, and what follows it.
fn name(text: &str) -> Option<(String, &str)> {
    let plain = |b: &u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_') || !b.is_ascii();
    let length = text.bytes().take_while(plain).count();
    let (plain, mut rest) = text.split_at(length);
    let mut out = plain.to_owned();
    while let Some(c) = rest.chars().next() {
        if c == '\\' {
            rest = &rest[1..];
            let digits = rest.bytes().take(6).take_while(u8::is_ascii_hexdigit);
            let length = digits.count();
            if length > 0 {
                out.extend(
                    u32::from_str_radix(&rest[..length], 16)
                        .ok()
                        .and_then(char::from_u32),
                );
                rest = &rest[length..];
                rest = rest.strip_prefix(' ').unwrap_or(rest);
            } else {
                let c = rest.chars().next()?;
                out.push(c);
                rest = &rest[c.len_utf8()..];
            }
        } else if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') || !c.is_ascii() {
            out.push(c);
            rest = &rest[c.len_utf8()..];
        } else {
            break;
        }
    }
    (!out.is_empty()).then_some((out, rest))
}

/// What follows a bracket that opens the text, past the one that closes it.
fn closed(text: &str) -> &str {
    let mut depth = 0;
    let mut quote = None;
    for (at, c) in text.char_indices() {
        match (quote, c) {
            (Some(open), _) if c == open => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '(' | '[') => depth += 1,
            (None, ')' | ']') if depth == 1 => return &text[at + 1..],
            (None, ')' | ']') => depth -= 1,
            _ => {}
        }
    }
    ""
}

impl Selector {
    /// None for a selector that names no element, such as one of what stands before its text.
    fn read(text: &str) -> Option<Self> {
        let mut parts = vec![Asked::default()];
        let (mut exact, mut weight) = (true, 0u32);
        let mut rest = text.trim();
        if rest.is_empty() {
            return None;
        }
        while let Some(c) = rest.chars().next() {
            let part = parts.last_mut()?;
            let after = &rest[c.len_utf8()..];
            match c {
                '.' | '#' => {
                    let (name, after) = name(after)?;
                    let (names, more) = match c {
                        '#' => (&mut part.ids, 1 << 20),
                        _ => (&mut part.classes, 1 << 10),
                    };
                    names.push(name);
                    weight = weight.saturating_add(more);
                    rest = after;
                }
                '[' => {
                    rest = closed(rest);
                    let text = &after[..after.len() - rest.len()];
                    let asked = Attribute::read(text.strip_suffix(']').unwrap_or(text));
                    exact &= asked.as_ref().is_some_and(Attribute::lasts);
                    part.attributes.extend(asked);
                    weight = weight.saturating_add(1 << 10);
                }
                ':' => {
                    let (name, after) = name(after)?;
                    if matches!(&*name, "before" | "after" | "first-line" | "first-letter") {
                        return None;
                    }
                    exact = false;
                    weight = weight.saturating_add(1 << 10);
                    rest = if after.starts_with('(') {
                        closed(after)
                    } else {
                        after
                    };
                }
                '*' => rest = after,
                ' ' | '\t' | '\n' | '\r' | '\x0c' | '>' | '+' | '~' => {
                    let end =
                        rest.find(|c: char| !c.is_whitespace() && !matches!(c, '>' | '+' | '~'));
                    let (between, after) = rest.split_at(end?);
                    exact &= !between.contains(['+', '~']);
                    parts.push(Asked {
                        child: between.contains('>'),
                        ..Asked::default()
                    });
                    rest = after;
                }
                _ => {
                    let (name, after) = name(rest)?;
                    part.tag = name.to_ascii_lowercase();
                    weight = weight.saturating_add(1);
                    rest = after;
                }
            }
        }
        parts.reverse();
        Some(Self {
            parts,
            exact,
            weight,
        })
    }
}

/// The selectors of a rule, without the commas between them.
fn selectors(list: &str) -> impl Iterator<Item = &str> {
    let mut rest = Some(list);
    std::iter::from_fn(move || {
        let text = rest?;
        let mut from = 0;
        while let Some(at) = text[from..].find([',', '(', '[', '\\']) {
            let at = from + at;
            match text.as_bytes()[at] {
                b',' => {
                    rest = Some(&text[at + 1..]);
                    return Some(&text[..at]);
                }
                b'\\' => {
                    let next = text[at + 1..].chars().next().map_or(0, char::len_utf8);
                    from = at + 1 + next;
                }
                _ => from = text.len() - closed(&text[at..]).len(),
            }
        }
        rest = None;
        Some(text)
    })
}

/// What the declarations of a rule say of a property, and whether that is important.
fn stated<T>(declarations: &str, name: &str, read: impl Fn(&str) -> T) -> Option<(T, bool)> {
    let mut found: Option<(T, bool)> = None;
    for declaration in uncomment(declarations).split(';') {
        let Some((key, value)) = declaration.split_once(':') else {
            continue;
        };
        if !key.trim().eq_ignore_ascii_case(name) {
            continue;
        }
        let (value, mark) = value.split_once('!').unwrap_or((value, ""));
        let important = mark.trim().eq_ignore_ascii_case("important");
        if important || found.as_ref().is_none_or(|(_, before)| !before) {
            found = Some((read(value.trim()), important));
        }
    }
    found
}

/// Whether they show an element or hide it.
fn display(declarations: &str) -> Option<(bool, bool)> {
    stated(declarations, "display", |value| {
        !value.eq_ignore_ascii_case("none")
    })
}

/// A numeric offset is weaker evidence than an explicit script. Only
/// consider it together with reduced type and an attached short number.
fn lift(declarations: &str) -> Option<(Option<(Script, bool)>, bool)> {
    let length = |value: &str| {
        for (unit, min, max) in [
            ("px", 1., 12.),
            ("pt", 1., 9.),
            ("em", 0.1, 0.8),
            ("%", 10., 80.),
        ] {
            if let Some(n) = value.strip_suffix(unit).and_then(|n| n.parse::<f32>().ok())
                && (min..=max).contains(&n.abs())
            {
                return Some(n);
            }
        }
        None
    };
    let small = || {
        stated(declarations, "font-size", |v| {
            v.strip_suffix('%')
                .and_then(|s| s.parse::<f32>().ok())
                .is_some_and(|n| (40.0..=85.0).contains(&n))
                || v.strip_suffix("em")
                    .and_then(|s| s.parse::<f32>().ok())
                    .is_some_and(|n| (0.4..=0.85).contains(&n))
                || v.eq_ignore_ascii_case("smaller")
        })
        .is_some_and(|(yes, _)| yes)
    };
    let shifted = |n: f32| {
        (
            if n > 0. {
                Script::Raised
            } else {
                Script::Lowered
            },
            true,
        )
    };
    stated(declarations, "vertical-align", |value| match value {
        _ if value.eq_ignore_ascii_case("super") => Some((Script::Raised, false)),
        _ if value.eq_ignore_ascii_case("sub") => Some((Script::Lowered, false)),
        _ => length(value).filter(|_| small()).map(shifted),
    })
    .or_else(|| {
        let relative = stated(declarations, "position", |v| {
            v.eq_ignore_ascii_case("relative")
        })?;
        if !relative.0 || !small() {
            return None;
        }
        stated(declarations, "top", |v| length(v).map(|n| shifted(-n)))
    })
}

/// Whether the rules of a group count, and whether they stand in no layer.
#[derive(Clone, Copy)]
struct Group {
    stands: bool,
    unlayered: bool,
}

/// What stands before a brace, without comments and the marks of a page around a style sheet.
pub(super) fn selector(head: &str) -> Cow<'_, str> {
    fn bare(text: &str) -> &str {
        let text = text.trim().trim_start_matches("<!--");
        text.trim_start_matches("-->").trim()
    }
    match uncomment(head) {
        Cow::Borrowed(head) => bare(head).into(),
        Cow::Owned(head) => bare(&head).to_owned().into(),
    }
}

/// Whether what stands before a brace begins a group of rules.
fn groups(head: &str) -> bool {
    let known = [
        "@media",
        "@supports",
        "@layer",
        "@container",
        "@document",
        "@scope",
    ];
    known.iter().any(|name| {
        let start = head.get(..name.len());
        start.is_some_and(|start| start.eq_ignore_ascii_case(name))
    })
}

/// Whether the rules in a group count for the page as it stands on a screen. Others depend on the
/// size of the screen, on the browser or on paper. Its text has no capitals.
fn stands(group: &str) -> bool {
    let mut words = group.split_ascii_whitespace();
    match words.next() {
        Some("@layer") => true,
        Some("@media") => words.all(|word| matches!(word, "all" | "screen" | "only")),
        _ => false,
    }
}

/// The braces of a style sheet, and the signs in whose texts they mean nothing
struct Signs<'a> {
    css: &'a [u8],
    /// Where the next brace or escape stands, and the next text or comment
    next: (usize, usize),
}

impl<'a> Signs<'a> {
    fn new(css: &'a [u8]) -> Self {
        let next = (Self::brace(css, 0), Self::text(css, 0));
        Self { css, next }
    }

    fn brace(css: &[u8], at: usize) -> usize {
        let found = memchr3(b'{', b'}', b'\\', css.get(at..).unwrap_or_default());
        found.map_or(css.len(), |length| at + length)
    }

    fn text(css: &[u8], at: usize) -> usize {
        let found = memchr3(b'/', b'"', b'\'', css.get(at..).unwrap_or_default());
        found.map_or(css.len(), |length| at + length)
    }

    /// The first of them from a place on, or the end
    fn from(&mut self, at: usize) -> usize {
        if self.next.0 < at {
            self.next.0 = Self::brace(self.css, at);
        }
        if self.next.1 < at {
            self.next.1 = Self::text(self.css, at);
        }
        self.next.0.min(self.next.1)
    }
}

/// What stands before a brace and behind the last `;`, which ends a line such as
/// `@import "a.css";`.
fn head(text: &str) -> &str {
    let (mut from, mut at) = (0, 0);
    while let Some(&sign) = text.as_bytes().get(at) {
        at = passed(text, at).unwrap_or(at + 1);
        if sign == b';' {
            from = at;
        }
    }
    text.get(from..).unwrap_or_default()
}

/// Where a text, a comment or an escape that begins here ends. None for any other sign.
fn passed(css: &str, at: usize) -> Option<usize> {
    let bytes = css.as_bytes();
    match bytes[at] {
        b'\\' => Some(at + 2),
        b'/' if bytes.get(at + 1) == Some(&b'*') => {
            let end = memmem::find(&bytes[at + 2..], b"*/");
            Some(end.map_or(bytes.len(), |end| at + 2 + end + 2))
        }
        quote @ (b'"' | b'\'') => {
            let mut end = at + 1;
            while end < bytes.len() && bytes[end] != quote && bytes[end] != b'\n' {
                end += if bytes[end] == b'\\' { 2 } else { 1 };
            }
            Some(end + 1)
        }
        _ => None,
    }
}

/// Gives each style sheet in a page: its element, its text, the same without capitals, and whether its
/// rules count on every screen.
fn each(root: &Dom, mut give: impl FnMut(&Dom, &str, &str, bool)) {
    let mut next = Some(root.clone());
    // Browsers read these rules only while no scripts run.
    let mut fallback = 0;
    while let Some(node) = next {
        let tag = node.tag_name();
        if tag == Some("style") {
            let known = |key, plain: &[&str]| {
                node.attr(key).is_none_or(|value| {
                    let value = value.trim();
                    plain.iter().any(|plain| value.eq_ignore_ascii_case(plain))
                })
            };
            let mut css = String::new();
            let mut child = node
                .first_child()
                .filter(|_| known("type", &["", "text/css"]));
            while let Some(text) = child {
                child = text.next_sibling();
                if let Some(text) = text.text() {
                    css += &text;
                }
            }
            let stands = fallback == 0 && known("media", &["", "all", "screen"]);
            give(&node, &css, &css.to_ascii_lowercase(), stands);
        }
        let inside = node.first_child().filter(|_| tag != Some("template"));
        fallback += usize::from(tag == Some("noscript") && inside.is_some());
        next = inside.or_else(|| {
            let mut at = node;
            loop {
                if let Some(next) = at.next_sibling() {
                    return Some(next);
                }
                at = at.parent()?;
                fallback -= usize::from(at.tag_name() == Some("noscript"));
            }
        });
    }
}

/// Gives the rules of a style sheet that say something of a property: what stands before their
/// braces, what stands in them, and their group. `small` is the same text without capitals.
fn rules(
    css: &str,
    small: &str,
    property: &str,
    stands: bool,
    mut give: impl FnMut(&str, &str, Group),
) {
    let bytes = css.as_bytes();
    // Most rules say nothing of it, and are passed over.
    let mut places = memmem::find_iter(small.as_bytes(), property).peekable();
    // The groups around, and where the text before the next brace begins
    let page = Group {
        stands,
        unlayered: true,
    };
    let (mut group, mut groups, mut from, mut at) = (page, vec![], 0, 0);
    let mut signs = Signs::new(bytes);
    loop {
        at = signs.from(at);
        let Some(&sign) = bytes.get(at) else {
            return;
        };
        if let Some(end) = passed(css, at) {
            at = end;
            continue;
        }
        match sign {
            b'}' => {
                from = at + 1;
                group = groups.pop().unwrap_or(page);
            }
            b'{' => {
                let mut head = css.get(from..at).unwrap_or_default();
                if memchr2(b'@', b';', head.as_bytes()).is_some() {
                    head = self::head(head);
                    let name = selector(head);
                    if self::groups(&name) {
                        let name = name.to_ascii_lowercase();
                        groups.push(group);
                        group.stands &= self::stands(&name);
                        group.unlayered &= !name.starts_with("@layer");
                        from = at + 1;
                        at += 1;
                        continue;
                    }
                }
                // Rules can stand in a rule. What they show, they may show anywhere.
                let (start, mut depth, mut nested) = (at + 1, 0, false);
                loop {
                    at = signs.from(at);
                    let Some(&sign) = bytes.get(at) else {
                        break;
                    };
                    if let Some(end) = passed(css, at) {
                        at = end;
                        continue;
                    }
                    match sign {
                        b'{' => {
                            depth += 1;
                            nested |= depth > 1;
                        }
                        b'}' if depth == 1 => break,
                        b'}' => depth -= 1,
                        _ => {}
                    }
                    at += 1;
                }
                let end = at.min(css.len());
                from = end + 1;
                while places.next_if(|&place| place < start).is_some() {}
                if places.peek().is_some_and(|&place| place < end)
                    && let head = selector(head)
                    && !head.starts_with('@')
                    && let Some(body) = css.get(start..end)
                {
                    let list = if nested { "*:hover" } else { &*head };
                    let stands = group.stands && !nested;
                    give(list, body, Group { stands, ..group });
                }
            }
            _ => {}
        }
        at += 1;
    }
}

/// Whether an element and those around it are what a selector asks for. `checks` counts the elements.
fn fits(parts: &[Asked], node: &Dom, checks: &Cell<usize>) -> bool {
    checks.set(checks.get() + 1);
    let Some((asked, outer)) = parts.split_first() else {
        return true;
    };
    // Around the outermost element is the page itself.
    let Some(tag) = node.tag_name() else {
        return false;
    };
    if !asked.tag.is_empty() && tag != asked.tag {
        return false;
    }
    let attrs = node.attrs();
    let id = attrs.get("id").unwrap_or_default().trim();
    let classes = attrs.get("class").unwrap_or_default();
    let has = |class: &String| classes.split_ascii_whitespace().any(|own| own == class);
    if !asked.ids.iter().all(|asked| asked == id)
        || !asked.classes.iter().all(has)
        || !asked.attributes.iter().all(|asked| asked.fits(&attrs))
    {
        return false;
    }
    if outer.is_empty() {
        return true;
    }
    let around = std::iter::successors(node.parent(), |node| node.parent());
    let mut around = around.take(if asked.child { 1 } else { usize::MAX });
    around.any(|node| checks.get() <= CHECKS && fits(outer, &node, checks))
}

impl Sheets {
    /// The rules of all style sheets in a page, whose source is `text`. None if no rule hides
    /// anything.
    pub(super) fn read(root: &Dom, text: &str) -> Option<Self> {
        let mut sheets = Self::default();
        each(root, |node, css, small, stands| {
            let holds = |word: &str| memmem::find(small.as_bytes(), word.as_bytes()).is_some();
            if !holds("display") {
                return;
            }
            // A program can take away a style sheet that it names.
            let named = |id: &str| {
                let text = text.as_bytes();
                memmem::find_iter(text, id).any(|at| {
                    let (outer, before) = text[..at].split_at(at.saturating_sub(1));
                    let after = text.get(at + id.len());
                    matches!(before, b"'" | b"\"" | b"#")
                        && matches!(after, Some(b'\'' | b'"'))
                        && !outer.ends_with(b"id=")
                })
            };
            let stands = holds("none")
                && stands
                && node
                    .attr("id")
                    .is_none_or(|id| id.is_empty() || !named(&id));
            let add = |list: &str, body: &str, group| sheets.add(list, body, group);
            rules(css, small, "display", stands, add);
        });
        sheets.hiding.sort();
        (!sheets.hiding.all.is_empty()).then_some(sheets)
    }

    /// Add a rule that says whether elements are displayed.
    fn add(&mut self, list: &str, body: &str, group: Group) {
        let Some((shows, important)) = display(body) else {
            return;
        };
        for selector in selectors(list).filter_map(Selector::read) {
            if !shows && !(group.stands && selector.exact) {
                continue;
            }
            let place = self.hiding.all.len() + self.showing.all.len();
            let rule = Rule {
                parts: selector.parts,
                strength: (important, group.unlayered, selector.weight, place),
            };
            match shows {
                true => self.showing.add(rule, true),
                false => self.hiding.add(rule, false),
            }
        }
    }

    /// Whether the page keeps an element off the screen by a rule. A style on the element itself is
    /// stronger than most rules.
    pub(super) fn hides(&self, node: &Dom, tag: &str, attrs: &NodeAttrs) -> bool {
        let mut best: Option<Strength> = None;
        for list in self.hiding.lists(tag, attrs) {
            // None is stronger than those before it: a page can have thousands of them for each element.
            for rule in list.iter().map(|&at| &self.hiding.all[at]) {
                if best.is_some_and(|best| rule.strength <= best) {
                    break;
                }
                if fits(&rule.parts, node, &self.checks) {
                    best = Some(rule.strength);
                }
                if self.checks.get() > CHECKS {
                    return true;
                }
            }
        }
        let Some(best) = best else {
            return false;
        };
        let own = attrs.get("style").filter(|style| displays(style));
        let own = own.and_then(display);
        if own.is_some_and(|(shows, important)| shows && (important || !best.0)) {
            return false;
        }
        for rule in self.showing.near(tag, attrs) {
            self.checks.set(self.checks.get() + 1);
            if self.checks.get() > CHECKS {
                return true;
            }
            let asked = &rule.parts[0];
            // An attribute can get another value.
            let can = |asked: &Attribute| match asked.lasts() {
                true => asked.fits(attrs),
                false => attrs.get(&asked.name).is_some(),
            };
            if rule.strength > best
                && (asked.tag.is_empty() || asked.tag == tag)
                && asked.attributes.iter().all(can)
            {
                return false;
            }
        }
        true
    }
}

/// Text positioning rules use the same cascade and bounded selector
/// checks for vertical alignment and display.
#[derive(Default)]
pub(super) struct Positions<T> {
    rules: Rules,
    /// What each of them says
    values: Vec<T>,
    checks: Cell<usize>,
}

impl<T: Default + Copy> Positions<T> {
    /// Those of all style sheets in a page. A rule for another screen or for a state of the page
    /// tells nothing of the page as it stands.
    fn read_rules(root: &Dom, property: &str, read: fn(&str) -> Option<(T, bool)>) -> Self {
        let mut lifts = Self::default();
        each(root, |_, css, small, stands| {
            rules(css, small, property, stands, |list, body, group| {
                let Some((value, important)) = read(body).filter(|_| group.stands) else {
                    return;
                };
                for selector in selectors(list).filter_map(Selector::read) {
                    if !selector.exact {
                        continue;
                    }
                    let place = lifts.values.len();
                    let rule = Rule {
                        parts: selector.parts,
                        strength: (important, group.unlayered, selector.weight, place),
                    };
                    lifts.rules.add(rule, false);
                    lifts.values.push(value);
                }
            });
        });
        lifts
    }

    /// How the page moves the text of an element: by a style on the element itself, or else by the
    /// strongest rule for it.
    fn chosen(&self, node: &Dom, tag: &str, attrs: &NodeAttrs, own: Option<(T, bool)>) -> T {
        if let Some((script, true)) = own {
            return script;
        }
        let mut best: Option<Strength> = None;
        let near = self.rules.near(tag, attrs);
        for rule in near.take_while(|_| self.checks.get() <= CHECKS) {
            if best.is_some_and(|best| rule.strength <= best) {
                // A page can have as many weaker rules for a class as it has elements of it.
                self.checks.set(self.checks.get() + 1);
            } else if fits(&rule.parts, node, &self.checks) {
                best = Some(rule.strength);
            }
        }
        match (own, best) {
            (Some((script, _)), None | Some((false, ..))) => script,
            (_, Some((.., place))) => self.values[place],
            (None, None) => T::default(),
        }
    }
}

pub(super) type Lifts = Positions<Option<(Script, bool)>>;
pub(super) type Blocks = Positions<bool>;

impl Lifts {
    pub(super) fn read(root: &Dom) -> Self {
        Self::read_rules(root, ":", lift)
    }

    pub(super) fn of(&self, node: &Dom, tag: &str, attrs: &NodeAttrs) -> Option<(Script, bool)> {
        self.chosen(node, tag, attrs, attrs.get("style").and_then(lift))
    }
}

pub(super) fn separate(value: &str) -> bool {
    ["block", "flex", "grid", "flow-root", "list-item", "table"]
        .iter()
        .any(|kind| kind.eq_ignore_ascii_case(value))
}

impl Blocks {
    fn stated(style: &str) -> Option<(bool, bool)> {
        stated(style, "display", separate)
    }

    pub(super) fn read(root: &Dom) -> Self {
        Self::read_rules(root, "display", Self::stated)
    }

    pub(super) fn of(&self, node: &Dom, tag: &str, attrs: &NodeAttrs) -> bool {
        self.chosen(node, tag, attrs, attrs.get("style").and_then(Self::stated))
    }
}
