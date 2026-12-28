//! The inline marks DocTwill writes into Markdown, read back into runs.
//!
//! Only what the readers emit is understood: backslash escapes, `**strong**`,
//! `*emphasis*` and `_emphasis_`, code spans, links, images, `<br>`, `<sup>`
//! and `<sub>`, autolinks and character references. Anything else stays text, character for
//! character, so no word is lost. The closing marks are indexed once per text,
//! so finding a closer is a binary search whatever the input. Stars, brackets and backticks pair by
//! the rules of CommonMark.
use crate::definitions::Definitions;
use doctwill_core::{
    marks::flanks,
    scripts::{self, Script},
};
use std::{borrow::Cow, collections::HashMap};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Span<'a> {
    Text(Cow<'a, str>),
    Strong(Vec<Span<'a>>),
    Emphasis(Vec<Span<'a>>),
    /// Text that is crossed out, `~~old~~`.
    Struck(Vec<Span<'a>>),
    Underlined(Vec<Span<'a>>),
    Code(Cow<'a, str>),
    /// The title is empty for a link or a picture that has none.
    Link {
        href: Cow<'a, str>,
        title: Cow<'a, str>,
        text: Vec<Span<'a>>,
    },
    Image {
        alt: Cow<'a, str>,
        src: Cow<'a, str>,
        title: Cow<'a, str>,
    },
    /// A raised (`<sup>`) or lowered (`<sub>`) run, as the Office readers write it.
    Script {
        raised: bool,
        text: Vec<Span<'a>>,
    },
    /// A balanced, attribute-free phrase in a Markdown source.
    Tag {
        name: &'static str,
        text: Vec<Span<'a>>,
    },
    Break,
}

/// How much of the Markdown syntax a block's text uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Marks {
    /// Text that was never Markdown: plain text, delimited data, code, drawings.
    None,
    /// The same, with a backslash before each sign that Markdown would take for its own.
    Escapes,
    /// Text with tags around raised and lowered text, as in a workbook.
    Scripts,
    /// The same with such backslashes. A tag behind one is a text of the file.
    EscapedScripts,
    /// Markdown written by the reader of another format.
    Markdown,
    /// The same with formulas between dollar signs. A dollar sign of the file has a backslash.
    Formulas,
    Pdf,
    /// Markdown written by a person, with comments that no viewer shows.
    Person,
}

impl Marks {
    pub fn markdown(self) -> bool {
        matches!(
            self,
            Marks::Markdown | Marks::Pdf | Marks::Formulas | Marks::Person
        )
    }

    /// How to read a text of such a document that has backslashes.
    pub fn escaped(self) -> Self {
        match self {
            Marks::None => Marks::Escapes,
            Marks::Scripts => Marks::EscapedScripts,
            other => other,
        }
    }
}

/// Nested marks deeper than this are kept as text.
const DEPTH: usize = 8;

pub fn spans(text: &str, marks: Marks) -> Vec<Span<'_>> {
    match marks {
        Marks::None if text.is_empty() => Vec::new(),
        Marks::None => vec![Span::Text(Cow::Borrowed(text))],
        Marks::Escapes => match doctwill_core::plain::unescape(text) {
            Some(text) => vec![Span::Text(Cow::Owned(text))],
            None => spans(text, Marks::None),
        },
        Marks::Scripts | Marks::EscapedScripts => {
            let marked = match marks {
                Marks::Scripts => scripts::untagged(text),
                _ => scripts::unescaped(text),
            };
            match marked {
                Cow::Borrowed(text) => spans(text, Marks::None),
                Cow::Owned(marked) => owned(scripted(&marked)),
            }
        }
        Marks::Markdown => Parser::new(text).run(0, text.len(), 0),
        Marks::Pdf => {
            let mut parser = Parser::new(text);
            parser.underline = true;
            parser.run(0, text.len(), 0)
        }
        Marks::Formulas => {
            let mut parser = Parser::new(text);
            parser.formulas = true;
            parser.run(0, text.len(), 0)
        }
        Marks::Person => person(text, None),
    }
}

/// The spans of a Markdown file. A link can take its address from somewhere else in the file.
pub(crate) fn person<'a>(text: &'a str, definitions: Option<&Definitions<'a>>) -> Vec<Span<'a>> {
    let mut parser = Parser::new(text);
    parser.comments = true;
    parser.definitions = definitions;
    parser.run(0, text.len(), 0)
}

/// The spans of a cell in a row of HTML, as the readers write it. No reader of Markdown looks for marks
/// there, so only links are written like that. Every other sign is a word of the file.
pub fn cell(body: &str) -> Vec<Span<'_>> {
    let mut parser = Parser::new(body);
    parser.cell = true;
    parser.run(0, body.len(), 0)
}

/// The spans of a text with [marks](scripts) around raised and lowered text and no other signs.
pub fn scripted(text: &str) -> Vec<Span<'_>> {
    let parts = scripts::parts(text).filter(|(_, text)| !text.is_empty());
    parts
        .map(|(script, text)| {
            let text = Span::Text(Cow::Borrowed(text));
            match script {
                Some(script) => Span::Script {
                    raised: script == Script::Raised,
                    text: vec![text],
                },
                None => text,
            }
        })
        .collect()
}

/// The same spans, no longer tied to the text they were read from.
pub fn owned(spans: Vec<Span<'_>>) -> Vec<Span<'static>> {
    spans
        .into_iter()
        .map(|span| match span {
            Span::Text(t) => Span::Text(Cow::Owned(t.into_owned())),
            Span::Code(t) => Span::Code(Cow::Owned(t.into_owned())),
            Span::Strong(inner) => Span::Strong(owned(inner)),
            Span::Emphasis(inner) => Span::Emphasis(owned(inner)),
            Span::Struck(inner) => Span::Struck(owned(inner)),
            Span::Underlined(inner) => Span::Underlined(owned(inner)),
            Span::Link { href, title, text } => Span::Link {
                href: Cow::Owned(href.into_owned()),
                title: Cow::Owned(title.into_owned()),
                text: owned(text),
            },
            Span::Image { alt, src, title } => Span::Image {
                alt: Cow::Owned(alt.into_owned()),
                src: Cow::Owned(src.into_owned()),
                title: Cow::Owned(title.into_owned()),
            },
            Span::Script { raised, text } => Span::Script {
                raised,
                text: owned(text),
            },
            Span::Tag { name, text } => Span::Tag {
                name,
                text: owned(text),
            },
            Span::Break => Span::Break,
        })
        .collect()
}

/// The characters a reader sees, without the signs of Markdown. Raised and lowered text has its plain
/// form, as `10³` would read `103` without its tags. Struck text keeps its signs, because `~~40~~ 35`
/// would read as two prices without them.
pub fn plain(spans: &[Span<'_>]) -> String {
    let mut out = String::new();
    flat(spans, &mut out);
    match scripts::plain(&out) {
        Cow::Owned(plain) => plain,
        Cow::Borrowed(_) => out,
    }
}

fn flat(spans: &[Span<'_>], out: &mut String) {
    for span in spans {
        match span {
            Span::Text(t) | Span::Code(t) => out.push_str(t),
            Span::Strong(inner) | Span::Emphasis(inner) | Span::Underlined(inner) => {
                flat(inner, out)
            }
            Span::Struck(inner) => {
                out.push_str("~~");
                flat(inner, out);
                out.push_str("~~");
            }
            Span::Script { raised, text } => {
                let [open, close] = match raised {
                    true => Script::Raised.marks(),
                    false => Script::Lowered.marks(),
                };
                out.push_str(open);
                flat(text, out);
                out.push_str(close);
            }
            Span::Link { href, text, .. } => {
                let start = out.len();
                flat(text, out);
                let shown = &out[start..];
                if !href.is_empty() && shown.trim() != href.trim() && !href.starts_with('#') {
                    out.push_str(" (");
                    out.push_str(href);
                    out.push(')');
                }
            }
            Span::Tag { name, text } => {
                out.push_str(&format!("<{name}>"));
                flat(text, out);
                out.push_str(&format!("</{name}>"));
            }
            Span::Image { alt, .. } => out.push_str(alt),
            Span::Break => out.push('\n'),
        }
    }
}

struct Parser<'a, 'd> {
    text: &'a str,
    /// Whether it is a [cell].
    cell: bool,
    /// Whether comments are hidden.
    underline: bool,
    comments: bool,
    /// Whether formulas stand between dollar signs.
    formulas: bool,
    definitions: Option<&'d Definitions<'a>>,
    index: Option<Index<'a>>,
}

/// A piece of a text whose emphasis is not known yet.
enum Piece<'a> {
    /// A span, and how many marks of emphasis lie in each other in it.
    Span(Span<'a>, usize),
    Row(Row),
}

/// A row of stars, an underscore, or two tildes.
struct Row {
    /// The signs that have found no partner.
    at: usize,
    left: usize,
    length: usize,
    sign: u8,
    open: bool,
    close: bool,
}

impl Row {
    fn new(text: &str, at: usize, length: usize) -> Self {
        let sign = text.as_bytes()[at];
        let before = text[..at].chars().next_back();
        let after = text[at + length..].chars().next();
        let (open, close) = flanks(sign, before, after, true);
        Self {
            at,
            left: length,
            length,
            sign,
            open,
            close,
        }
    }

    fn pairs(&self, close: &Self) -> bool {
        // A row that could do both takes no partner with which it has a multiple of three signs.
        let three = |n: usize| n.is_multiple_of(3);
        !((self.close || close.open)
            && three(self.length + close.length)
            && !(three(self.length) && three(close.length)))
    }
}

/// A link or a picture: `[words](address "title")`.
#[derive(Clone, Copy)]
struct Link<'a> {
    /// The brackets around the words.
    open: usize,
    close: usize,
    address: &'a str,
    title: &'a str,
    /// Where the text goes on.
    end: usize,
}

/// Where each closing mark of the text is, found in one pass, so that every
/// search for a closer is a binary search and no input makes the parser slow.
#[derive(Default)]
struct Index<'a> {
    links: Vec<Link<'a>>,
    tags: HashMap<usize, (&'static str, usize)>,
    /// Starts of `</sup>` and `</sub>`.
    raised: Vec<usize>,
    lowered: Vec<usize>,
    /// Where the rows of backticks start, by their length.
    ticks: HashMap<usize, Vec<usize>>,
}

impl<'a> Index<'a> {
    fn new(text: &'a str, cell: bool, definitions: Option<&Definitions<'a>>) -> Self {
        let bytes = text.as_bytes();
        let mut index = Self::default();
        let mut open = Vec::new();
        let mut i = 0;
        while i < bytes.len() {
            i += match bytes[i] {
                // A backslash is a word of code, so a row of backticks behind one can end it.
                b'\\' if !cell && escapes(bytes, i) && bytes[i + 1] != b'`' => 2,
                b'`' => {
                    let length = row(&bytes[i..]);
                    index.ticks.entry(length).or_default().push(i);
                    length
                }
                b'<' => {
                    if !cell && let Some((name, closing)) = phrase_tag(&text[i..]) {
                        if !closing {
                            open.push((i, name));
                        } else if let Some((start, same)) = open.pop()
                            && same == name
                        {
                            index.tags.insert(start, (name, i));
                        }
                    }
                    match script(&bytes[i..], true) {
                        Some(true) => index.raised.push(i),
                        Some(false) => index.lowered.push(i),
                        None => {}
                    }
                    1
                }
                _ => 1,
            };
        }
        index.links = index.links(text, cell, definitions);
        index
    }

    /// Where the code ends that a row of so many backticks at `at` begins.
    fn code(&self, at: usize, length: usize) -> Option<usize> {
        first(self.ticks.get(&length)?, at + length)
    }

    /// The links and pictures by their first bracket. A bracket that closes belongs to the last one that
    /// is open, and no link has another one in its words.
    fn links(
        &self,
        text: &'a str,
        cell: bool,
        definitions: Option<&Definitions<'a>>,
    ) -> Vec<Link<'a>> {
        let bytes = text.as_bytes();
        let mut links = Vec::new();
        let mut open = Vec::new();
        let mut last = None;
        let mut at = 0;
        while at < bytes.len() {
            at += match bytes[at] {
                // Brackets in the words of the link have no backslash in a cell.
                b'\\' if !cell && escapes(bytes, at) => 2,
                b'`' if !cell => {
                    let length = row(&bytes[at..]);
                    let close = self.code(at, length);
                    close.map_or(length, |close| close + length - at)
                }
                b'<' if !cell => autolink(&text[at..]).map_or(1, |close| close + 1),
                b'!' if !cell && bytes.get(at + 1) == Some(&b'[') => {
                    open.push((at + 1, true));
                    2
                }
                b'[' => {
                    open.push((at, false));
                    1
                }
                b']' => {
                    let start = open.pop();
                    let start = start
                        .filter(|(open, picture)| *picture || last.is_none_or(|at| at < *open));
                    let target = |open: usize| {
                        let known = || definitions?.target(text, open, at);
                        target(text, at, cell).or_else(known)
                    };
                    match start.and_then(|start| Some((start, target(start.0)?))) {
                        Some(((open, picture), (address, title, end))) => {
                            if !picture {
                                last = Some(open);
                            }
                            links.push(Link {
                                open,
                                close: at,
                                address,
                                title,
                                end,
                            });
                            end - at
                        }
                        None => 1,
                    }
                }
                _ => 1,
            };
        }
        links.sort_unstable_by_key(|link: &Link<'_>| link.open);
        links
    }
}

/// Whether the backslash at `at` takes the meaning from the sign behind it.
fn escapes(bytes: &[u8], at: usize) -> bool {
    bytes.get(at + 1).is_some_and(u8::is_ascii_punctuation)
}

/// The length of the row of backticks at the start.
fn row(bytes: &[u8]) -> usize {
    bytes.iter().take_while(|b| **b == b'`').count()
}

/// What stands in the parentheses right behind the bracket at `close`: an address with a title or an
/// empty one, and where the text goes on behind them. All else is text in parentheses.
fn target(text: &str, close: usize, cell: bool) -> Option<(&str, &str, usize)> {
    let bytes = text.as_bytes();
    let blanks = |from: usize| {
        let blank = |b: &&u8| matches!(b, b' ' | b'\t' | b'\n' | b'\r');
        from + bytes[from..].iter().take_while(blank).count()
    };
    bytes.get(close + 1).filter(|b| **b == b'(')?;
    let (address, after) = address(text, blanks(close + 2))?;
    let behind = blanks(after);
    let (title, at) = match bytes.get(behind) {
        Some(b'"' | b'\'' | b'(') if behind > after => {
            let (title, after) = title(text, behind)?;
            (title, blanks(after))
        }
        _ => ("", behind),
    };
    // `f[i](x)` in a cell is no link.
    let leads = || address.contains([':', '/', '#', '.']) && address.contains(char::is_alphabetic);
    (bytes.get(at) == Some(&b')') && (!cell || leads())).then_some((address, title, at + 1))
}

/// The address at `at`, and where the text goes on behind it. It can be empty.
pub(crate) fn address(text: &str, mut at: usize) -> Option<(&str, usize)> {
    let bytes = text.as_bytes();
    if bytes.get(at) == Some(&b'<') {
        let from = at + 1;
        at = from;
        loop {
            at += match bytes.get(at)? {
                b'>' => return Some((&text[from..at], at + 1)),
                b'<' | b'\n' => return None,
                b'\\' if escapes(bytes, at) => 2,
                _ => 1,
            };
        }
    }
    let (from, mut depth) = (at, 0);
    while let Some(b) = bytes.get(at) {
        match b {
            b'\\' if escapes(bytes, at) => at += 1,
            // Readers take no more than 32 of them.
            b'(' if depth == 32 => return None,
            b'(' => depth += 1,
            b')' if depth == 0 => break,
            b')' => depth -= 1,
            0..=b' ' | 127 => break,
            _ => {}
        }
        at += 1;
    }
    (depth == 0).then_some((&text[from..at], at))
}

/// The words of the title at `at`, and where the text goes on behind it.
pub(crate) fn title(text: &str, at: usize) -> Option<(&str, usize)> {
    let bytes = text.as_bytes();
    let sign = bytes.get(at).filter(|b| b"\"'(".contains(b))?;
    let from = at + 1;
    let mut at = from;
    loop {
        at += match (sign, bytes.get(at)?) {
            (b'(', b')') => break,
            (b'(', b'(') => return None,
            (b'"' | b'\'', b) if b == sign => break,
            (_, b'\\') if escapes(bytes, at) => 2,
            _ => 1,
        };
    }
    Some((&text[from..at], at + 1))
}

/// The first position in a sorted list at or after `from`.
fn first(list: &[usize], from: usize) -> Option<usize> {
    list.get(list.partition_point(|&p| p < from)).copied()
}

impl<'a> Parser<'a, '_> {
    fn new(text: &'a str) -> Self {
        Self {
            text,
            cell: false,
            underline: false,
            comments: false,
            formulas: false,
            definitions: None,
            index: None,
        }
    }

    fn index(&mut self) -> &Index<'a> {
        let (text, cell, definitions) = (self.text, self.cell, self.definitions);
        self.index
            .get_or_insert_with(|| Index::new(text, cell, definitions))
    }

    fn run(&mut self, start: usize, end: usize, depth: usize) -> Vec<Span<'a>> {
        let text = self.text;
        let bytes = text.as_bytes();
        let mut out: Vec<Piece<'a>> = Vec::new();
        let mut plain_from = start;
        let mut at = start;
        let add = |out: &mut Vec<Piece<'a>>, span: Span<'a>| out.push(Piece::Span(span, 0));
        let flush = |out: &mut Vec<Piece<'a>>, from: usize, to: usize| {
            if from < to {
                add(out, Span::Text(Cow::Borrowed(&text[from..to])));
            }
        };
        let mut comments = self.comments;
        while at < end {
            let b = bytes[at];
            match b {
                // No mark in a formula is one of the text.
                b'$' if self.formulas => {
                    let size = 1 + usize::from(text[at + 1..end].starts_with('$'));
                    match text[at + size..end].find('$') {
                        Some(length) => at = (at + 2 * size + length).min(end),
                        // None ends in what comes behind either.
                        None => self.formulas = false,
                    }
                }
                b'\\' | b'`' | b'*' | b'_' | b'~' | b'!' if self.cell => at += 1,
                b'<' if comments && text[at..end].starts_with("<!--") => {
                    // `<!-->` is a whole one.
                    match text[at + 2..end].find("-->") {
                        Some(close) => {
                            let next = at + close + 5;
                            let blank = next == end || bytes[next] == b' ';
                            let one = blank && at > plain_from && bytes[at - 1] == b' ';
                            flush(&mut out, plain_from, at - usize::from(one));
                            (at, plain_from) = (next, next);
                        }
                        // None ends in what comes behind either.
                        None => comments = false,
                    }
                }
                b'\\' if at + 1 < end && bytes[at + 1].is_ascii_punctuation() => {
                    flush(&mut out, plain_from, at);
                    add(&mut out, Span::Text(Cow::Borrowed(&text[at + 1..at + 2])));
                    at += 2;
                    plain_from = at;
                }
                b'\n' if !self.cell => {
                    // Two blanks or a backslash before the end of a line break it.
                    let line = &text[plain_from..at];
                    let words = match line.strip_suffix('\\') {
                        Some(words) => Some(words),
                        None if line.ends_with("  ") => Some(line.trim_end_matches(' ')),
                        None => None,
                    };
                    at += 1;
                    if let Some(words) = words {
                        flush(&mut out, plain_from, plain_from + words.len());
                        add(&mut out, Span::Break);
                        plain_from = at;
                    }
                }
                b'`' => {
                    let size = row(&bytes[at..]);
                    let closer = self.index().code(at, size);
                    let open_end = at + size;
                    match closer.filter(|&close| close + size <= end && open_end <= end) {
                        Some(close) => {
                            flush(&mut out, plain_from, at);
                            let inner = &text[open_end..close];
                            let inner =
                                match inner.strip_prefix(' ').and_then(|s| s.strip_suffix(' ')) {
                                    Some(trimmed) if !trimmed.trim().is_empty() => trimmed,
                                    _ => inner,
                                };
                            add(&mut out, Span::Code(Cow::Borrowed(inner)));
                            at = close + size;
                            plain_from = at;
                        }
                        // Without a closing run the rest stays as written.
                        None => at = open_end.min(end),
                    }
                }
                b'*' | b'_' | b'~' if depth < DEPTH => {
                    let size = bytes[at..end].iter().take_while(|&&c| c == b).count();
                    if b != b'~' || size == 2 {
                        flush(&mut out, plain_from, at);
                        out.push(Piece::Row(Row::new(&text[start..end], at - start, size)));
                        plain_from = at + size;
                    }
                    at += size;
                }
                b'!' if at + 1 < end && bytes[at + 1] == b'[' => match self.link(at + 1, end) {
                    Some(link) => {
                        flush(&mut out, plain_from, at);
                        let alt = unescape(&text[link.open + 1..link.close]);
                        let src = unescape(link.address);
                        let title = unescape(link.title);
                        add(&mut out, Span::Image { alt, src, title });
                        at = link.end;
                        plain_from = at;
                    }
                    None => at += 1,
                },
                b'[' if depth < DEPTH => match self.link(at, end) {
                    Some(link) => {
                        flush(&mut out, plain_from, at);
                        let text = self.run(link.open + 1, link.close, depth + 1);
                        let href = unescape(link.address);
                        let title = unescape(link.title);
                        add(&mut out, Span::Link { href, title, text });
                        at = link.end;
                        plain_from = at;
                    }
                    None => at += 1,
                },
                b'<' => {
                    let rest = &text[at..end];
                    let tag = ["<br>", "<br/>", "<br />"].into_iter().find(|t| {
                        rest.len() >= t.len()
                            && rest.as_bytes()[..t.len()].eq_ignore_ascii_case(t.as_bytes())
                    });
                    let closer = match script(rest.as_bytes(), false) {
                        Some(raised) if depth < DEPTH => {
                            let index = self.index();
                            let list = if raised {
                                &index.raised
                            } else {
                                &index.lowered
                            };
                            first(list, at + 5)
                                .filter(|&c| c + 6 <= end)
                                .map(|c| (raised, c))
                        }
                        _ => None,
                    };
                    if let Some(tag) = tag {
                        flush(&mut out, plain_from, at);
                        add(
                            &mut out,
                            match self.cell {
                                true => Span::Text("\n".into()),
                                false => Span::Break,
                            },
                        );
                        at += tag.len();
                        // The space after a cell's `<br>` only kept words apart.
                        if at < end && bytes[at] == b' ' {
                            at += 1;
                        }
                        plain_from = at;
                    } else if let Some((raised, close)) = closer {
                        flush(&mut out, plain_from, at);
                        let text = self.run(at + 5, close, depth + 1);
                        add(&mut out, Span::Script { raised, text });
                        at = close + 6;
                        plain_from = at;
                    } else if self.underline
                        && depth < DEPTH
                        && rest.starts_with("<u>")
                        && let Some(&("u", close)) = self.index().tags.get(&at)
                        && close + 4 <= end
                    {
                        flush(&mut out, plain_from, at);
                        let text = self.run(at + 3, close, depth + 1);
                        add(&mut out, Span::Underlined(text));
                        at = close + 4;
                        plain_from = at;
                    } else if comments
                        && depth < DEPTH
                        && phrase_tag(rest).is_some_and(|(_, close)| !close)
                        && let Some(&(name, close)) = self.index().tags.get(&at)
                        && close + name.len() + 3 <= end
                    {
                        flush(&mut out, plain_from, at);
                        let text = self.run(at + name.len() + 2, close, depth + 1);
                        add(&mut out, Span::Tag { name, text });
                        at = close + name.len() + 3;
                        plain_from = at;
                    } else if let Some(close) = autolink(rest) {
                        flush(&mut out, plain_from, at);
                        let href = Cow::Borrowed(&rest[1..close]);
                        let text = vec![Span::Text(href.clone())];
                        let title = "".into();
                        add(&mut out, Span::Link { href, title, text });
                        at += close + 1;
                        plain_from = at;
                    } else {
                        at += 1;
                    }
                }
                b'&' => match reference(&text[at..end]) {
                    Some((ch, len)) => {
                        flush(&mut out, plain_from, at);
                        add(&mut out, Span::Text(Cow::Owned(ch.to_string())));
                        at += len;
                        plain_from = at;
                    }
                    None => at += 1,
                },
                _ => at += utf8_len(b),
            }
        }
        flush(&mut out, plain_from, end);
        emphasis(&text[start..end], out)
    }

    /// The link or picture whose words begin behind the bracket at `at`, if it ends before `end`.
    fn link(&mut self, at: usize, end: usize) -> Option<Link<'a>> {
        let links = &self.index().links;
        let found = links.binary_search_by_key(&at, |link| link.open).ok()?;
        Some(links[found]).filter(|link| link.end <= end)
    }
}

/// Pairs the rows of stars, underscores and tildes. One that finds no partner is text.
fn emphasis<'a>(text: &'a str, pieces: Vec<Piece<'a>>) -> Vec<Span<'a>> {
    let mut out: Vec<Piece<'a>> = Vec::with_capacity(pieces.len());
    // Where the rows stand that can open.
    let mut open: [Vec<usize>; 3] = Default::default();
    for piece in pieces {
        let Piece::Row(mut row) = piece else {
            out.push(piece);
            continue;
        };
        let kind = match row.sign {
            b'*' => 0,
            b'_' => 1,
            _ => 2,
        };
        while row.close && row.left > 0 {
            let partner = |at: &usize| matches!(&out[*at], Piece::Row(other) if other.pairs(&row));
            let Some(back) = open[kind].iter().rev().take(64).position(partner) else {
                break;
            };
            let at = open[kind][open[kind].len() - 1 - back];
            let inside = out[at + 1..].iter().map(|piece| match piece {
                Piece::Span(_, depth) => *depth,
                Piece::Row(_) => 0,
            });
            let depth = inside.max().unwrap_or(0) + 1;
            if depth > DEPTH {
                open = Default::default();
                break;
            }
            for open in &mut open {
                open.truncate(open.partition_point(|other| *other < at));
            }
            let inner = settled(text, out.drain(at + 1..));
            let Some(Piece::Row(other)) = out.last_mut() else {
                break;
            };
            let width = match row.left.min(other.left) {
                1 => 1,
                n if n.is_multiple_of(2) => 2,
                _ => 3,
            };
            other.left -= width;
            row.left -= width;
            row.at += width;
            match other.left {
                0 => drop(out.pop()),
                _ => open[kind].push(at),
            }
            let span = match width {
                _ if row.sign == b'~' => Span::Struck(inner),
                1 => Span::Emphasis(inner),
                2 => Span::Strong(inner),
                _ => Span::Strong(vec![Span::Emphasis(inner)]),
            };
            out.push(Piece::Span(span, depth));
        }
        if row.left > 0 {
            if row.open {
                open[kind].push(out.len());
            }
            out.push(Piece::Row(row));
        }
    }
    settled(text, out.into_iter())
}

fn settled<'a>(text: &'a str, pieces: impl Iterator<Item = Piece<'a>>) -> Vec<Span<'a>> {
    let mut out = Vec::new();
    for piece in pieces {
        match piece {
            Piece::Span(Span::Text(words), _) => push_text(&mut out, words),
            Piece::Span(span, _) => out.push(span),
            Piece::Row(row) => push_text(&mut out, text[row.at..row.at + row.left].into()),
        }
    }
    out
}

fn push_text<'a>(out: &mut Vec<Span<'a>>, text: Cow<'a, str>) {
    if text.is_empty() {
        return;
    }
    if let Some(Span::Text(last)) = out.last_mut() {
        last.to_mut().push_str(&text);
    } else {
        out.push(Span::Text(text));
    }
}

fn utf8_len(first: u8) -> usize {
    match first {
        0..0x80 => 1,
        0xc0..0xe0 => 2,
        0xe0..0xf0 => 3,
        0xf0.. => 4,
        _ => 1,
    }
}

/// Attribute-free phrases in Markdown. The writer receives only a
/// fixed name and ordinary parsed spans, never an input tag or URL.
fn phrase_tag(text: &str) -> Option<(&'static str, bool)> {
    let text = text.strip_prefix('<')?;
    let close = text.starts_with('/');
    let text = text.strip_prefix('/').unwrap_or(text);
    let len = text
        .bytes()
        .take(7)
        .take_while(u8::is_ascii_alphabetic)
        .count();
    if text.as_bytes().get(len) != Some(&b'>') {
        return None;
    }
    const NAMES: &[&str] = &[
        "kbd", "samp", "var", "mark", "small", "abbr", "u", "b", "i", "s", "del", "strong", "em",
    ];
    let name = NAMES
        .iter()
        .find(|name| name.eq_ignore_ascii_case(&text[..len]))?;
    Some((name, close))
}

/// `<sup>`, `<sub>` (or with `closing`, `</sup>`, `</sub>`) at the start of
/// `rest`: whether it raises.
fn script(rest: &[u8], closing: bool) -> Option<bool> {
    let tag = rest.get(..if closing { 6 } else { 5 })?;
    let name = &tag[if closing { 2 } else { 1 }..tag.len() - 1];
    if tag[0] != b'<' || (closing && tag[1] != b'/') || tag[tag.len() - 1] != b'>' {
        return None;
    }
    match name.to_ascii_lowercase().as_slice() {
        b"sup" => Some(true),
        b"sub" => Some(false),
        _ => None,
    }
}

/// `<https://…>` and `<mailto:…>`: the position of the closing `>`.
fn autolink(rest: &str) -> Option<usize> {
    let lower = rest.get(1..9)?.to_ascii_lowercase();
    if !(lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("mailto:"))
    {
        return None;
    }
    // A target holds no space, `<` or line break: the search stops at the
    // first, so that many openers without a `>` cost one pass.
    let close = rest[1..].find(['>', ' ', '<', '\n'])? + 1;
    (rest.as_bytes()[close] == b'>').then_some(close)
}

/// A character reference at the start of `rest`: the character and its length.
pub fn reference(rest: &str) -> Option<(char, usize)> {
    let end = rest.bytes().take(12).position(|b| b == b';')?;
    let name = rest.get(1..end)?;
    let ch = match name.strip_prefix('#') {
        Some(number) => {
            let value = match number.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => number.parse().ok()?,
            };
            char::from_u32(value).filter(|&c| c != '\0')?
        }
        None => match NAMES.iter().find(|(known, _)| *known == name) {
            Some((_, sign)) => *sign,
            None => {
                let at = LATIN
                    .split_ascii_whitespace()
                    .position(|known| known == name)?;
                char::from_u32(0xa0 + at as u32)?
            }
        },
    };
    Some((ch, end + 1))
}

/// The names of characters that people write, from the table of HTML (section 13.5).
const NAMES: [(&str, char); 29] = [
    ("lt", '<'),
    ("gt", '>'),
    ("amp", '&'),
    ("quot", '"'),
    ("apos", '\''),
    ("mdash", '—'),
    ("ndash", '–'),
    ("hellip", '…'),
    ("lsquo", '‘'),
    ("rsquo", '’'),
    ("ldquo", '“'),
    ("rdquo", '”'),
    ("bull", '•'),
    ("trade", '™'),
    ("euro", '€'),
    ("larr", '←'),
    ("uarr", '↑'),
    ("rarr", '→'),
    ("darr", '↓'),
    ("harr", '↔'),
    ("minus", '−'),
    ("ne", '≠'),
    ("le", '≤'),
    ("ge", '≥'),
    ("infin", '∞'),
    ("ensp", '\u{2002}'),
    ("emsp", '\u{2003}'),
    ("thinsp", '\u{2009}'),
    ("check", '✓'),
];
/// Those of the characters from U+00A0 to U+00FF.
const LATIN: &str = "nbsp iexcl cent pound curren yen brvbar sect uml copy ordf laquo not shy reg macr \
    deg plusmn sup2 sup3 acute micro para middot cedil sup1 ordm raquo frac14 frac12 frac34 iquest \
    Agrave Aacute Acirc Atilde Auml Aring AElig Ccedil Egrave Eacute Ecirc Euml Igrave Iacute Icirc Iuml \
    ETH Ntilde Ograve Oacute Ocirc Otilde Ouml times Oslash Ugrave Uacute Ucirc Uuml Yacute THORN szlig \
    agrave aacute acirc atilde auml aring aelig ccedil egrave eacute ecirc euml igrave iacute icirc iuml \
    eth ntilde ograve oacute ocirc otilde ouml divide oslash ugrave uacute ucirc uuml yacute thorn yuml";

/// Backslash escapes and character references only, for alternative text.
pub fn unescape(text: &str) -> Cow<'_, str> {
    if !text.contains(['\\', '&']) {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        match c {
            '\\' if chars.peek().is_some_and(|(_, n)| n.is_ascii_punctuation()) => {
                let (_, next) = chars.next().unwrap_or((i, c));
                out.push(next);
            }
            '&' => match reference(&text[i..]) {
                Some((ch, len)) => {
                    out.push(ch);
                    for _ in 1..text[i..i + len].chars().count() {
                        chars.next();
                    }
                }
                None => out.push('&'),
            },
            _ => out.push(c),
        }
    }
    Cow::Owned(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(text: &str) -> String {
        plain(&spans(text, Marks::Markdown))
    }

    #[test]
    fn marks_go_and_words_stay() {
        assert_eq!(
            flat("a **bold** and *it* and _it_ word"),
            "a bold and it and it word"
        );
        // As CommonMark has it: `*` may mark inside a word, `_` may not.
        assert_eq!(flat("snake_case_name and 2*3*4"), "snake_case_name and 234");
        assert_eq!(
            flat(r"escaped \*star\* and \\ slash"),
            r"escaped *star* and \ slash"
        );
        assert_eq!(
            flat("see [the docs](https://x.org/a) now"),
            "see the docs (https://x.org/a) now"
        );
        assert_eq!(flat("<https://x.org>"), "https://x.org");
        assert_eq!(flat("a&lt;b &amp; c&#33;"), "a<b & c!");
        assert_eq!(
            flat("a&mdash;b &nbsp;&eacute;&yuml; &nope; &"),
            "a—b \u{a0}éÿ &nope; &"
        );
        assert_eq!(flat("line<br>next<br> cell"), "line\nnext\ncell");
        assert_eq!(flat("`a **b**` c"), "a **b** c");
        assert_eq!(flat("![chart](img.png)"), "chart");
        assert_eq!(
            flat("unclosed **bold and [link"),
            "unclosed **bold and [link"
        );
        assert_eq!(flat("price (in USD) [note]"), "price (in USD) [note]");
        assert_eq!(flat("m<sup>2</sup> and H<sub>2</sub>O"), "m² and H₂O");
        // Without its signs the old price would be one more price.
        assert_eq!(
            flat("~~**40**~~ 35, 10~12 ~~~x~~~"),
            "~~40~~ 35, 10~12 ~~~x~~~"
        );
        assert_eq!(
            flat("10<sup>**3**</sup>, the 7<sup>th</sup>"),
            "10³, the 7th"
        );
        assert_eq!(flat("<sup>a</sup> Note, <sup>open"), "^(a) Note, <sup>open");
    }

    #[test]
    fn in_a_cell_of_html_only_links_are_marks() {
        for text in [
            r"C:\_new\#1 \\server\.git",
            "(12)*(13)*(14) **a** _b_ ~~c~~",
            "`code` f[i](x) [note] a](b.c)",
        ] {
            assert_eq!(plain(&cell(text)), text);
        }
        assert_eq!(
            plain(&cell("&amp;amp; &lt;sup>3&lt;/sup> 5 < 6 R&D<br> x")),
            "&amp; <sup>3</sup> 5 < 6 R&D\nx"
        );
        let link = |href: &'static str, text: Vec<Span<'static>>| Span::Link {
            href: href.into(),
            title: "".into(),
            text,
        };
        let raised = |text| Span::Script { raised: true, text };
        assert_eq!(
            cell("see [a *b* [1] m<sup>2</sup>](https://x.org/?a&amp;lt;b)<sup>[2](#n)</sup>"),
            vec![
                Span::Text("see ".into()),
                link(
                    "https://x.org/?a&lt;b",
                    vec![
                        Span::Text("a *b* [1] m".into()),
                        raised(vec![Span::Text("2".into())]),
                    ]
                ),
                raised(vec![link("#n", vec![Span::Text("2".into())])]),
            ]
        );
    }

    #[test]
    fn stars_pair_as_other_readers_pair_them() {
        for (text, shown) in [
            // The first star stands between two brackets, and the second closes nothing.
            (r"(12)*(*13)\*(14)*", "(12)*(13)*(14)"),
            ("**a *b***, *a **b***", "a b, a b"),
            ("***a** b*, ***a* b**", "a b, a b"),
            ("5 * 3 and 4* or 5*", "5 * 3 and 4* or 5*"),
            ("**net ** weight", "**net ** weight"),
            ("a**(b)**c", "a**(b)**c"),
            ("**[a](https://x.org) b**", "a (https://x.org) b"),
            ("__a _b___ snake__case__name", "a b snake__case__name"),
            ("____ 2024, __", "____ 2024, __"),
        ] {
            assert_eq!(flat(text), shown);
        }
        let both = |inner| vec![Span::Text("a ".into()), Span::Emphasis(inner)];
        assert_eq!(
            spans("**a *b***", Marks::Markdown),
            vec![Span::Strong(both(vec![Span::Text("b".into())]))]
        );
    }

    #[test]
    fn brackets_pair_as_other_readers_pair_them() {
        let link = |href: &'static str, title: &'static str, text| Span::Link {
            href: href.into(),
            title: title.into(),
            text,
        };
        let words = |text: &'static str| vec![Span::Text(text.into())];
        for (text, span) in [
            (
                "[x](https://x.org/A_(b))",
                link("https://x.org/A_(b)", "", words("x")),
            ),
            (r"[x](a\)b\(c)", link("a)b(c", "", words("x"))),
            (
                r#"[x]( /u "A \"b\" (c)" )"#,
                link("/u", r#"A "b" (c)"#, words("x")),
            ),
            ("[x](/u 'A \"b\"')", link("/u", "A \"b\"", words("x"))),
            ("[x](<a b)c>\n(A))", link("a b)c", "A", words("x"))),
            ("[a [b] c](d)", link("d", "", words("a [b] c"))),
            ("[x]()", link("", "", words("x"))),
            (
                "[![a [b]](c)](d)",
                link(
                    "d",
                    "",
                    vec![Span::Image {
                        alt: "a [b]".into(),
                        src: "c".into(),
                        title: "".into(),
                    }],
                ),
            ),
        ] {
            assert_eq!(spans(text, Marks::Markdown), [span], "{text}");
        }
        for (text, shown) in [
            ("[a [b](https://x.org) c](d)", "[a b (https://x.org) c](d)"),
            ("[a](b(c) d", "[a](b(c) d"),
            ("[a](b c) [d](<e\nf>)", "[a](b c) [d](<e\nf>)"),
            ("[a](b\"c\") [d](e \"f\" g)", "a (b\"c\") [d](e \"f\" g)"),
            ("[a `](b)` c](d)", "a ](b) c (d)"),
            (r"`C:\` and `D:\`", r"C:\ and D:\"),
            (r"\`a `b`", "`a b"),
        ] {
            assert_eq!(flat(text), shown);
        }
        // More of them than readers count.
        let deep = format!("[a]({}{})", "(".repeat(33), ")".repeat(33));
        assert_eq!(flat(&deep), deep);
    }

    #[test]
    fn structure() {
        assert_eq!(
            spans("***both*** and **a *b* c**", Marks::Markdown),
            vec![
                Span::Strong(vec![Span::Emphasis(vec![Span::Text("both".into())])]),
                Span::Text(" and ".into()),
                Span::Strong(vec![
                    Span::Text("a ".into()),
                    Span::Emphasis(vec![Span::Text("b".into())]),
                    Span::Text(" c".into()),
                ]),
            ]
        );
        assert_eq!(spans("x*y", Marks::None), vec![Span::Text("x*y".into())]);
        let raised = |text: &'static str| Span::Script {
            raised: true,
            text: vec![Span::Text(text.into())],
        };
        assert_eq!(
            spans("*x* m<sup>2</sup><br> <sup>", Marks::Scripts),
            vec![
                Span::Text("*x* m".into()),
                raised("2"),
                Span::Text("<br> <sup>".into())
            ]
        );
        // Behind a backslash stands a sign or a tag of the file.
        assert_eq!(
            spans(
                r"\*x\* m<sup>2</sup> \<sup>3\</sup> \\<sup>4</sup>",
                Marks::EscapedScripts
            ),
            vec![
                Span::Text("*x* m".into()),
                raised("2"),
                Span::Text(r" <sup>3</sup> \".into()),
                raised("4"),
            ]
        );
        assert_eq!(
            spans(r"\*x\* <sup>2</sup>", Marks::Escapes),
            vec![Span::Text("*x* <sup>2</sup>".into())]
        );
        assert_eq!(
            spans("a&lt;", Marks::Markdown),
            vec![Span::Text("a<".into())]
        );
        assert_eq!(
            spans("x<SUP>**2**</SUP><sub>i</sub>", Marks::Markdown),
            vec![
                Span::Text("x".into()),
                Span::Script {
                    raised: true,
                    text: vec![Span::Strong(vec![Span::Text("2".into())])],
                },
                Span::Script {
                    raised: false,
                    text: vec![Span::Text("i".into())],
                },
            ]
        );
    }

    #[test]
    fn hostile_runs_stay_linear() {
        let started = std::time::Instant::now();
        for hostile in [
            "**a ".repeat(50_000) + &"[b ".repeat(50_000) + &"`".repeat(10),
            "* a".repeat(50_000) + &"_b ".repeat(50_000),
            (1..2000)
                .map(|n| "`".repeat(n % 40 + 1) + " x ")
                .collect::<String>(),
            "[a](".repeat(50_000) + &"](".repeat(50_000),
            "*".repeat(100_000) + "x" + &"*".repeat(100_000),
            "*a ".repeat(50_000) + &"a* ".repeat(50_000),
            "**a *b ".repeat(30_000) + &"b* a** ".repeat(30_000),
            "a**b*c ".repeat(50_000),
            "<https://a ".repeat(50_000) + &"<sup>b ".repeat(50_000) + "</sub>",
            // Every opener finds the same closing bracket; its target is read once.
            "x ".to_owned() + &"[".repeat(100_000) + "](" + &"a".repeat(100_000) + " b)",
            "![".repeat(50_000) + "](" + &" ".repeat(100_000) + "a b)",
            "[".repeat(50_000) + "](" + &" ".repeat(100_000) + "a)",
            "[".repeat(50_000) + &"](a)".repeat(50_000),
            "[a](<b".repeat(30_000) + &"[a](b 'c ".repeat(30_000) + &"[a](b (c".repeat(30_000),
            "[a](b \"c".repeat(50_001),
            "`a [`` ".repeat(30_000) + &"](b) ``` ".repeat(30_000),
            // References read at most 12 bytes; an autolink stops at the next opener.
            "&#x".repeat(50_000) + &"&amp".repeat(50_000),
            "<https://".repeat(50_000) + "<mailto:" + &"a".repeat(100_000),
        ] {
            let out = flat(&hostile);
            assert!(out.len() <= hostile.len());
            assert_eq!(
                out.chars().filter(char::is_ascii_alphanumeric).count(),
                hostile.chars().filter(char::is_ascii_alphanumeric).count()
            );
        }
        // A label is unescaped once, however long.
        let label = "![".to_owned() + &"&amp;\\]".repeat(30_000) + "](a)";
        assert_eq!(flat(&label), "&]".repeat(30_000));
        assert!(started.elapsed().as_secs() < 5, "{:?}", started.elapsed());
    }
}
