//! Reads an XML text into its tree.
//!
//! What is well-formed, what the tree of it is and which error says what is wrong where: all of this is as in
//! roxmltree, whose license stands in `nodes.rs`. Three things differ. A document type definition that
//! declares entities is refused, because no caller allows one. Prefixes have a limit that keeps time and
//! memory in proportion to the text. And what most of a text consists of is read by a short way first:
//! - names in ASCII, and an attribute `name="value"` whose value has no reference, space other than
//!   blanks or character beyond ASCII;
//! - a text without references;
//! - an end tag that repeats its start tag.
//!
//! A short way either gives what the long one would, or nothing, and then the long one reads the same
//! place from its beginning. Only the long ways make errors.
use super::nodes::{
    AttributeData, Document, Instruction, Name, Namespace, Namespaces, NodeData, NodeId, NodeKind,
    Span, TextPos, Value, XML, XML_URI,
};
use memchr::{memchr, memchr_iter, memchr2};
use std::borrow::Cow;
use std::collections::HashSet;

type Result<T> = std::result::Result<T, Error>;

const XMLNS: &str = "xmlns";
const XMLNS_URI: &str = "http://www.w3.org/2000/xmlns/";
/// More attributes of one element than this are compared by a table of their names.
const FEW: usize = 32;
/// So many prefixes can stand for something in one place. Files have some dozens.
const MOST_PREFIXES: usize = 4096;
/// So many can they be in all elements that bind one, each of which lists all that are in force in it.
const MOST_LISTED: usize = 1 << 25;

/// What can be wrong with a text, and where.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Error {
    /// `xmlns:xml` stands for something else than its own namespace.
    InvalidXmlPrefixUri(TextPos),
    /// Another prefix than `xml` stands for its namespace.
    UnexpectedXmlUri(TextPos),
    /// A prefix stands for the namespace of `xmlns`.
    UnexpectedXmlnsUri(TextPos),
    /// An element has the prefix `xmlns`.
    InvalidElementNamePrefix(TextPos),
    /// An element binds a prefix twice. The default namespace has no name.
    DuplicatedNamespace(String, TextPos),
    /// A prefix stands for nothing.
    UnknownNamespace(String, TextPos),
    /// Expected, found
    UnexpectedCloseTag(String, String, TextPos),
    UnknownEntityReference(String, TextPos),
    MalformedEntityReference(TextPos),
    DuplicatedAttribute(String, TextPos),
    NoRootNode,
    UnclosedRootNode,
    /// `<?xml` stands further down than the beginning.
    UnexpectedDeclaration(TextPos),
    DtdDetected,
    NodesLimitReached,
    AttributesLimitReached,
    NamespacesLimitReached,
    InvalidName(TextPos),
    NonXmlChar(char, TextPos),
    /// Expected, found
    InvalidChar(u8, u8, TextPos),
    /// Expected, found
    InvalidChar2(&'static str, u8, TextPos),
    InvalidString(&'static str, TextPos),
    InvalidComment(TextPos),
    InvalidCharacterData(TextPos),
    UnknownToken(TextPos),
    UnexpectedEndOfStream,
}

impl Error {
    /// Where the fault is. An error that has no place gives the beginning.
    pub fn pos(&self) -> TextPos {
        match self {
            Self::InvalidXmlPrefixUri(pos)
            | Self::UnexpectedXmlUri(pos)
            | Self::UnexpectedXmlnsUri(pos)
            | Self::InvalidElementNamePrefix(pos)
            | Self::DuplicatedNamespace(_, pos)
            | Self::UnknownNamespace(_, pos)
            | Self::UnexpectedCloseTag(_, _, pos)
            | Self::UnknownEntityReference(_, pos)
            | Self::MalformedEntityReference(pos)
            | Self::DuplicatedAttribute(_, pos)
            | Self::UnexpectedDeclaration(pos)
            | Self::InvalidName(pos)
            | Self::NonXmlChar(_, pos)
            | Self::InvalidChar(_, _, pos)
            | Self::InvalidChar2(_, _, pos)
            | Self::InvalidString(_, pos)
            | Self::InvalidComment(pos)
            | Self::InvalidCharacterData(pos)
            | Self::UnknownToken(pos) => *pos,
            Self::NoRootNode
            | Self::UnclosedRootNode
            | Self::DtdDetected
            | Self::NodesLimitReached
            | Self::AttributesLimitReached
            | Self::NamespacesLimitReached
            | Self::UnexpectedEndOfStream => TextPos::new(1, 1),
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidXmlPrefixUri(pos) => {
                write!(f, "'xml' namespace prefix mapped to wrong URI at {pos}")
            }
            Self::UnexpectedXmlUri(pos) => write!(
                f,
                "the 'xml' namespace URI is used for not 'xml' prefix at {pos}"
            ),
            Self::UnexpectedXmlnsUri(pos) => write!(
                f,
                "the 'xmlns' URI is used at {pos}, but it must not be declared"
            ),
            Self::InvalidElementNamePrefix(pos) => {
                write!(f, "the 'xmlns' prefix is used at {pos}, but it must not be")
            }
            Self::DuplicatedNamespace(name, pos) if name.is_empty() => {
                write!(f, "the default namespace at {pos} is already defined")
            }
            Self::DuplicatedNamespace(name, pos) => {
                write!(f, "namespace '{name}' at {pos} is already defined")
            }
            Self::UnknownNamespace(name, pos) => {
                write!(f, "an unknown namespace prefix '{name}' at {pos}")
            }
            Self::UnexpectedCloseTag(expected, found, pos) => {
                write!(f, "expected '{expected}' tag, not '{found}' at {pos}")
            }
            Self::MalformedEntityReference(pos) => {
                write!(f, "malformed entity reference at {pos}")
            }
            Self::UnknownEntityReference(name, pos) => {
                write!(f, "unknown entity reference '{name}' at {pos}")
            }
            Self::DuplicatedAttribute(name, pos) => {
                write!(f, "attribute '{name}' at {pos} is already defined")
            }
            Self::NoRootNode => write!(f, "the document does not have a root node"),
            Self::UnclosedRootNode => write!(f, "the root node was opened but never closed"),
            Self::UnexpectedDeclaration(pos) => {
                write!(f, "unexpected XML declaration at {pos}")
            }
            Self::DtdDetected => write!(f, "XML with DTD detected"),
            Self::NodesLimitReached => write!(f, "nodes limit reached"),
            Self::AttributesLimitReached => write!(f, "too many attributes were parsed"),
            Self::NamespacesLimitReached => {
                write!(f, "more than 2^16 unique namespaces were parsed")
            }
            Self::InvalidName(pos) => write!(f, "invalid name token at {pos}"),
            Self::NonXmlChar(c, pos) => write!(f, "a non-XML character {c:?} found at {pos}"),
            Self::InvalidChar(expected, found, pos) => {
                let (expected, found) = (*expected as char, *found as char);
                write!(f, "expected '{expected}' not '{found}' at {pos}")
            }
            Self::InvalidChar2(expected, found, pos) => {
                write!(f, "expected {expected} not '{}' at {pos}", *found as char)
            }
            Self::InvalidString(expected, pos) => write!(f, "expected '{expected}' at {pos}"),
            Self::InvalidComment(pos) => write!(f, "comment at {pos} contains '--'"),
            Self::InvalidCharacterData(pos) => {
                write!(f, "']]>' at {pos} is not allowed inside a character data")
            }
            Self::UnknownToken(pos) => write!(f, "unknown token at {pos}"),
            Self::UnexpectedEndOfStream => write!(f, "unexpected end of stream"),
        }
    }
}

impl std::error::Error for Error {}

/// What a text may have.
#[derive(Clone, Copy, Debug)]
pub struct ParsingOptions {
    /// Read past a document type definition. One that declares entities is an error anyway.
    pub allow_dtd: bool,
    pub nodes_limit: u32,
}

impl Default for ParsingOptions {
    fn default() -> Self {
        Self {
            allow_dtd: false,
            nodes_limit: u32::MAX,
        }
    }
}

impl<'input> Document<'input> {
    /// The tree of a text without a document type definition.
    #[cfg(test)]
    pub fn parse(text: &'input str) -> Result<Self> {
        Self::parse_with_options(text, ParsingOptions::default())
    }

    pub fn parse_with_options(text: &'input str, options: ParsingOptions) -> Result<Self> {
        // A guess at the nodes and attributes. Comments can be full of `<` and texts of `=`, so it stops
        // at what `<a/>` and ` a=''` take.
        let bytes = text.as_bytes();
        let nodes = memchr_iter(b'<', bytes).count();
        let nodes = nodes.min(text.len() / 4).min(options.nodes_limit as usize);
        let attributes = memchr_iter(b'=', bytes).count().min(text.len() / 5);
        let mut doc = Document {
            text,
            nodes: Vec::with_capacity(nodes),
            attributes: Vec::with_capacity(attributes),
            namespaces: Namespaces::default(),
        };
        doc.nodes.push(NodeData {
            parent: None,
            prev_sibling: None,
            next_subtree: None,
            last_child: None,
            kind: NodeKind::Root,
            range: 0..text.len(),
        });
        doc.namespaces.push(Some(XML), Value::Borrowed(XML_URI))?;
        let mut reader = Reader {
            text,
            pos: 0,
            options,
            doc,
            parent: NodeId::new(0),
            open: Vec::new(),
            ended: Vec::new(),
            own: 1,
            known: [Known::default(); 16],
            in_text: false,
            texts: Vec::new(),
        };
        reader.document()?;
        let mut doc = reader.doc;
        if !doc.root().children().any(|n| n.is_element()) {
            return Err(Error::NoRootNode);
        }
        if !reader.open.is_empty() {
            return Err(Error::UnclosedRootNode);
        }
        doc.nodes.shrink_to_fit();
        doc.attributes.shrink_to_fit();
        doc.namespaces.values.shrink_to_fit();
        doc.namespaces.order.shrink_to_fit();
        doc.namespaces.sorted = Vec::new();
        Ok(doc)
    }
}

impl<'input> Namespaces<'input> {
    fn push(&mut self, name: Option<&'input str>, uri: Value<'input>) -> Result<()> {
        let found = self.sorted.binary_search_by(|&at| {
            let value = &self.values[at as usize];
            (value.name, value.uri.as_str()).cmp(&(name, uri.as_str()))
        });
        let at = match found {
            Ok(place) => self.sorted[place],
            Err(place) => {
                let Ok(at) = u16::try_from(self.values.len()) else {
                    return Err(Error::NamespacesLimitReached);
                };
                self.values.push(Namespace { name, uri });
                self.sorted.insert(place, at);
                at
            }
        };
        self.order.push(at);
        Ok(())
    }

    /// Whether a stretch of the bindings has one for a prefix.
    fn binds(&self, mut stretch: std::ops::Range<usize>, prefix: Option<&str>) -> bool {
        stretch.any(|at| self.values[self.order[at] as usize].name == prefix)
    }

    /// The place of what a prefix stands for among the bindings in force.
    fn find(&self, scope: Span, prefix: Option<&str>) -> Option<u16> {
        let mut order = self.order[scope.range()].iter().copied();
        order.find(|&at| self.values[at as usize].name == prefix)
    }
}

/// Goes on with a name, but for the colon
const NAME: u8 = 1;
/// Begins a name
const START: u8 = 2;
/// Stands for itself in the value of an attribute
const PLAIN: u8 = 4;
/// Stands for itself in a text
const PROSE: u8 = 8;

/// What the characters of ASCII can be. Bytes of all others are nothing here.
const CLASSES: [u8; 256] = {
    let mut classes = [0; 256];
    let mut b = 0u8;
    while b < 128 {
        let mut class = 0;
        if b.is_ascii_alphabetic() || b == b'_' {
            class |= NAME | START;
        }
        if b.is_ascii_digit() || b == b'-' || b == b'.' {
            class |= NAME;
        }
        if b >= b' ' && !matches!(b, b'"' | b'\'' | b'<' | b'&') {
            class |= PLAIN;
        }
        if (b >= b' ' || b == b'\n' || b == b'\t') && !matches!(b, b'<' | b'>' | b'&') {
            class |= PROSE;
        }
        classes[b as usize] = class;
        b += 1;
    }
    classes
};

#[inline(always)]
fn is(b: u8, class: u8) -> bool {
    CLASSES[b as usize] & class != 0
}

/// The colon and the end of a name in ASCII that begins at `start`. A name without a prefix has its
/// colon at `start`. `None` for every other name, also for a wrong one.
#[inline(always)]
fn usual_name(bytes: &[u8], start: usize) -> Option<(usize, usize)> {
    if !is(*bytes.get(start)?, START) {
        return None;
    }
    let (mut colon, mut at) = (start, start + 1);
    loop {
        let b = *bytes.get(at)?;
        if is(b, NAME) {
            at += 1;
            continue;
        }
        if b != b':' {
            // A character beyond ASCII can go on with the name.
            return b.is_ascii().then_some((colon, at));
        }
        if colon != start || !is(*bytes.get(at + 1)?, START) {
            return None;
        }
        colon = at;
        at += 1;
    }
}

const EACH: u64 = 0x0101_0101_0101_0101;
const HIGH: u64 = 0x8080_8080_8080_8080;

/// Marks the first of eight bytes that does not stand for itself in the value of an attribute. Only the
/// lowest mark counts, those above it can be wrong.
#[inline(always)]
fn odd(word: u64) -> u64 {
    let is = |word: u64, sign: u8| {
        let other = word ^ (EACH * sign as u64);
        other.wrapping_sub(EACH) & !other
    };
    let controls = word.wrapping_sub(EACH * 0x20) & !word;
    // `"` and `&` differ in one bit.
    let first = is(word | (EACH * 4), b'&');
    (word | controls | first | is(word, b'\'') | is(word, b'<')) & HIGH
}

/// The end of a value from `start` on, where its quote stands. `None` if there is anything in it that does
/// not stand for itself.
#[inline(always)]
fn usual_value(bytes: &[u8], start: usize, quote: u8) -> Option<usize> {
    let mut at = start;
    while let Some(word) = bytes.get(at..).and_then(|rest| rest.first_chunk()) {
        let odd = odd(u64::from_le_bytes(*word));
        if odd != 0 {
            at += odd.trailing_zeros() as usize / 8;
            return (bytes[at] == quote).then_some(at);
        }
        at += 8;
    }
    loop {
        let b = *bytes.get(at)?;
        if !is(b, PLAIN) {
            return (b == quote).then_some(at);
        }
        at += 1;
    }
}

/// Whether a text may have a character that none can have, and whether it has a sign that can stand for
/// something else: the begin of a reference, a `>` or the end of a line as other systems write it.
#[inline(always)]
fn signs(text: &[u8]) -> (bool, bool) {
    if text.len() < 16 && text.iter().all(|&b| is(b, PROSE)) {
        return (false, false);
    }
    let (mut control, mut last, mut sign) = (false, false, false);
    for &b in text {
        control |= (b < b' ') & (b != b'\n') & (b != b'\t') & (b != b'\r');
        // The two others stand at the end of the characters of two bytes.
        last |= b == 0xef;
        sign |= (b == b'&') | (b == b'>') | (b == b'\r');
    }
    let last =
        last && memchr_iter(0xef, text).any(|at| matches!(text[at..], [_, 0xbf, 0xbe | 0xbf, ..]));
    (control || last, sign)
}

fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r')
}

fn is_char(c: char) -> bool {
    if c < ' ' {
        matches!(c, '\t' | '\n' | '\r')
    } else {
        !matches!(c, '\u{fffe}' | '\u{ffff}')
    }
}

fn begins_name(c: char) -> bool {
    match c {
        '\0'..='\u{80}' => c.is_ascii_alphabetic() || matches!(c, ':' | '_'),
        _ => matches!(c,
            '\u{c0}'..='\u{d6}' | '\u{d8}'..='\u{f6}' | '\u{f8}'..='\u{2ff}'
            | '\u{370}'..='\u{37d}' | '\u{37f}'..='\u{1fff}' | '\u{200c}'..='\u{200d}'
            | '\u{2070}'..='\u{218f}' | '\u{2c00}'..='\u{2fef}' | '\u{3001}'..='\u{d7ff}'
            | '\u{f900}'..='\u{fdcf}' | '\u{fdf0}'..='\u{fffd}' | '\u{10000}'..='\u{effff}'),
    }
}

fn in_name(c: char) -> bool {
    match c {
        '\0'..='\u{80}' => c.is_ascii_alphanumeric() || matches!(c, ':' | '_' | '-' | '.'),
        '\u{b7}' | '\u{300}'..='\u{36f}' | '\u{203f}'..='\u{2040}' => true,
        _ => begins_name(c),
    }
}

/// A prefix and the local name after it.
fn parts(name: &str) -> (&str, &str) {
    name.split_once(':').unwrap_or(("", name))
}

/// A name as an error shows it.
fn shown((prefix, local): (&str, &str)) -> String {
    if prefix.is_empty() {
        local.to_owned()
    } else {
        format!("{prefix}:{local}")
    }
}

/// A prefix that was looked for lately, and what it stood for.
#[derive(Clone, Copy, Default)]
struct Known {
    /// Its first eight letters, and how many it has.
    prefix: u64,
    length: usize,
    scope: Span,
    at: Option<u16>,
}

/// What a reference stands for.
enum Reference<'input> {
    Char(char),
    Entity(&'input str),
}

/// The start tag in hand.
struct Tag {
    /// The first of its attributes
    first: usize,
    /// The bindings in force around it
    scope: Span,
    /// Whether its attributes have to be looked at again when all of them are read: it binds a prefix, one of
    /// theirs stands for nothing, or two may have one name.
    unsure: bool,
    /// The lengths and ends of their names, a bit for each
    seen: u64,
}

struct Reader<'input> {
    text: &'input str,
    pos: usize,
    options: ParsingOptions,
    doc: Document<'input>,
    /// The element that is open, or the root
    parent: NodeId,
    /// The names of all elements that are open, as they stand in their start tags
    open: Vec<&'input str>,
    /// Nodes that ended since the last one began
    ended: Vec<NodeId>,
    /// Where the bindings of the tag in hand begin
    own: usize,
    known: [Known; 16],
    /// Whether the last node is a text that can go on
    in_text: bool,
    /// The pieces of that text, if it has more than one
    texts: Vec<Cow<'input, str>>,
}

impl<'input> Reader<'input> {
    #[inline(always)]
    fn bytes(&self) -> &'input [u8] {
        self.text.as_bytes()
    }

    #[inline(always)]
    fn peek(&self) -> Option<u8> {
        self.bytes().get(self.pos).copied()
    }

    fn byte(&self) -> Result<u8> {
        self.peek().ok_or(Error::UnexpectedEndOfStream)
    }

    fn rest(&self) -> &'input str {
        &self.text[self.pos..]
    }

    fn at(&self, sign: &str) -> bool {
        self.bytes()[self.pos..].starts_with(sign.as_bytes())
    }

    /// Where a byte of the text stands. This goes through the text, so only errors ask it.
    #[cold]
    fn place(&self, pos: usize) -> TextPos {
        let before = &self.text[..pos.min(self.text.len())];
        let line = before.rsplit('\n').next().unwrap_or_default();
        let rows = memchr_iter(b'\n', before.as_bytes()).count();
        TextPos::new(rows as u32 + 1, line.chars().count() as u32 + 1)
    }

    fn here(&self) -> TextPos {
        self.place(self.pos)
    }

    fn skip(&mut self, sign: &'static str) -> Result<()> {
        if !self.at(sign) {
            return Err(Error::InvalidString(sign, self.here()));
        }
        self.pos += sign.len();
        Ok(())
    }

    fn skip_byte(&mut self, expected: u8) -> Result<()> {
        let found = self.byte()?;
        if found != expected {
            return Err(Error::InvalidChar(expected, found, self.here()));
        }
        self.pos += 1;
        Ok(())
    }

    #[inline(always)]
    fn skip_spaces(&mut self) {
        while self.peek().is_some_and(is_space) {
            self.pos += 1;
        }
    }

    /// At least one space.
    fn spaces(&mut self) -> Result<()> {
        let found = self.byte()?;
        if !is_space(found) {
            return Err(Error::InvalidChar2("a whitespace", found, self.here()));
        }
        self.skip_spaces();
        Ok(())
    }

    fn quote(&mut self) -> Result<u8> {
        let found = self.byte()?;
        if !matches!(found, b'"' | b'\'') {
            return Err(Error::InvalidChar2("a quote", found, self.here()));
        }
        self.pos += 1;
        Ok(found)
    }

    fn equals(&mut self) -> Result<()> {
        self.skip_spaces();
        self.skip_byte(b'=')?;
        self.skip_spaces();
        Ok(())
    }

    /// All up to a sign or to the end of the text.
    fn until(&mut self, sign: &str) -> Result<&'input str> {
        let rest = self.rest();
        let end = memchr::memmem::find(rest.as_bytes(), sign.as_bytes()).unwrap_or(rest.len());
        self.characters(&rest[..end])?;
        self.pos += end;
        Ok(&rest[..end])
    }

    /// Whether a stretch of the text from here on has only characters that a text may have.
    fn characters(&self, stretch: &str) -> Result<()> {
        if !signs(stretch.as_bytes()).0 {
            return Ok(());
        }
        match stretch.char_indices().find(|&(_, c)| !is_char(c)) {
            Some((at, c)) => Err(Error::NonXmlChar(c, self.place(self.pos + at))),
            None => Ok(()),
        }
    }

    // document ::= prolog element Misc*
    fn document(&mut self) -> Result<()> {
        self.declaration()?;
        self.misc()?;
        self.skip_spaces();
        if self.at("<!DOCTYPE") {
            if !self.options.allow_dtd {
                return Err(Error::DtdDetected);
            }
            self.doctype()?;
            self.misc()?;
        }
        self.skip_spaces();
        if self.peek() == Some(b'<') && self.start_tag()? {
            self.content()?;
        }
        self.misc()?;
        if self.pos < self.text.len() {
            return Err(Error::UnknownToken(self.here()));
        }
        Ok(())
    }

    // Misc ::= Comment | PI | S
    fn misc(&mut self) -> Result<()> {
        loop {
            self.skip_spaces();
            if self.at("<!--") {
                self.comment()?;
            } else if self.at("<?") {
                self.instruction()?;
            } else {
                return Ok(());
            }
        }
    }

    // XMLDecl ::= '<?xml' VersionInfo EncodingDecl? SDDecl? S? '?>'
    fn declaration(&mut self) -> Result<()> {
        if self.at("\u{feff}") {
            self.pos += '\u{feff}'.len_utf8();
        }
        if !self.at("<?xml ") {
            return Ok(());
        }
        self.pos += "<?xml".len();
        self.spaces_before_end()?;
        if !self.at("version") {
            return self.skip("version");
        }
        self.declared()?;
        self.spaces_before_end()?;
        if self.at("encoding") {
            self.declared()?;
            self.spaces_before_end()?;
        }
        if self.at("standalone") {
            self.declared()?;
        }
        self.skip_spaces();
        self.skip("?>")
    }

    /// Spaces, if the declaration does not end here.
    fn spaces_before_end(&mut self) -> Result<()> {
        match self.peek() {
            Some(b) if !is_space(b) && !self.at("?>") => {
                Err(Error::InvalidChar2("a whitespace", b, self.here()))
            }
            _ => {
                self.skip_spaces();
                Ok(())
            }
        }
    }

    /// One of the attributes of the declaration.
    fn declared(&mut self) -> Result<()> {
        self.name()?;
        self.equals()?;
        let quote = self.quote()?;
        let rest = self.rest();
        let end = memchr2(quote, b'<', rest.as_bytes()).unwrap_or(rest.len());
        self.characters(&rest[..end])?;
        self.pos += end;
        self.skip_byte(quote)
    }

    // '<!--' ((Char - '-') | ('-' (Char - '-')))* '-->'
    fn comment(&mut self) -> Result<()> {
        let start = self.pos;
        self.pos += "<!--".len();
        let text = self.until("-->")?;
        self.skip("-->")?;
        if text.contains("--") || text.ends_with('-') {
            return Err(Error::InvalidComment(self.place(start)));
        }
        self.end_text();
        self.append(NodeKind::Comment(text), start)?;
        Ok(())
    }

    // PI       ::= '<?' PITarget (S (Char* - (Char* '?>' Char*)))? '?>'
    // PITarget ::= Name - (('X' | 'x') ('M' | 'm') ('L' | 'l'))
    fn instruction(&mut self) -> Result<()> {
        if self.at("<?xml ") {
            return Err(Error::UnexpectedDeclaration(self.here()));
        }
        let start = self.pos;
        self.pos += "<?".len();
        let target = self.whole_name()?;
        if target.eq_ignore_ascii_case(XML) {
            return Err(Error::InvalidName(self.place(start + "<?".len())));
        }
        self.skip_spaces();
        let value = Some(self.until("?>")?).filter(|value| !value.is_empty());
        self.skip("?>")?;
        self.end_text();
        self.append(NodeKind::Instruction(Instruction { target, value }), start)?;
        Ok(())
    }

    // doctypedecl ::= '<!DOCTYPE' S Name (S ExternalID)? S? ('[' intSubset ']' S?)? '>'
    fn doctype(&mut self) -> Result<()> {
        let start = self.pos;
        self.pos += "<!DOCTYPE".len();
        self.spaces()?;
        self.long_name()?;
        self.skip_spaces();
        self.external()?;
        self.skip_spaces();
        match self.byte()? {
            b'>' => {
                self.pos += 1;
                return Ok(());
            }
            b'[' => self.pos += 1,
            found => return Err(Error::InvalidChar2("'[' or '>'", found, self.here())),
        }
        while self.pos < self.text.len() {
            self.skip_spaces();
            if self.at("<!--") {
                self.comment()?;
            } else if self.at("<?") {
                self.instruction()?;
            } else if self.at("]") {
                self.pos += 1;
                self.skip_spaces();
                match self.byte()? {
                    b'>' => {
                        self.pos += 1;
                        break;
                    }
                    found => return Err(Error::InvalidChar2("'>'", found, self.here())),
                }
            } else if self.at("<!ELEMENT") || self.at("<!ATTLIST") || self.at("<!NOTATION") {
                match memchr(b'>', self.rest().as_bytes()) {
                    Some(end) => self.pos += end + 1,
                    None => {
                        return Err(Error::UnknownToken(self.place(start)));
                    }
                }
            } else {
                // Entities are among these.
                return Err(Error::UnknownToken(self.here()));
            }
        }
        Ok(())
    }

    // ExternalID ::= 'SYSTEM' S SystemLiteral | 'PUBLIC' S PubidLiteral S SystemLiteral
    fn external(&mut self) -> Result<()> {
        let literals = match () {
            () if self.at("SYSTEM") => 1,
            () if self.at("PUBLIC") => 2,
            () => return Ok(()),
        };
        self.pos += "SYSTEM".len();
        for _ in 0..literals {
            self.spaces()?;
            let quote = self.quote()?;
            let rest = self.rest().as_bytes();
            self.pos += memchr(quote, rest).unwrap_or(rest.len());
            self.skip_byte(quote)?;
        }
        Ok(())
    }

    // content ::= CharData? ((element | Reference | CDSect | PI | Comment) CharData?)*
    fn content(&mut self) -> Result<()> {
        while let Some(b) = self.peek() {
            if b != b'<' {
                self.text()?;
                continue;
            }
            match self.bytes().get(self.pos + 1) {
                Some(b'/') => {
                    self.end_tag()?;
                    if self.open.is_empty() {
                        break;
                    }
                }
                Some(b'!') if self.at("<!--") => self.comment()?,
                Some(b'!') if self.at("<![CDATA[") => self.cdata()?,
                Some(b'?') => self.instruction()?,
                Some(b'!') | None => return Err(Error::UnknownToken(self.here())),
                Some(_) => {
                    self.start_tag()?;
                }
            }
        }
        Ok(())
    }

    // EmptyElemTag ::= '<' Name (S Attribute)* S? '/>'
    // STag         ::= '<' Name (S Attribute)* S? '>'
    /// Whether the element stays open.
    fn start_tag(&mut self) -> Result<bool> {
        let start = self.pos;
        self.pos += 1;
        let (prefix, local) = self.name()?;
        let name_end = self.pos;
        self.end_text();
        if prefix == XMLNS {
            return Err(Error::InvalidElementNamePrefix(self.place(start + 1)));
        }
        let mut tag = Tag {
            first: self.doc.attributes.len(),
            scope: match self.doc.nodes[self.parent.get_usize()].kind {
                NodeKind::Element { namespaces, .. } => namespaces,
                _ => Span::default(),
            },
            unsure: false,
            seen: 0,
        };
        while let Some(mut b) = self.peek() {
            let space = is_space(b);
            if space {
                self.skip_spaces();
                b = self.byte()?;
            }
            if b != b'>' && b != b'/' {
                if !(space && self.usual_attribute(&mut tag).is_some()) {
                    self.attribute(&mut tag, space)?;
                }
                continue;
            }
            self.pos += 1;
            if b == b'/' {
                self.skip_byte(b'>')?;
            }
            let (namespaces, attributes) = self.names(&tag)?;
            let namespace = self.bound(namespaces, prefix, start + 1);
            if namespace.is_none() && !prefix.is_empty() {
                let place = self.place(start + 1);
                return Err(Error::UnknownNamespace(prefix.to_owned(), place));
            }
            let kind = NodeKind::Element {
                name: Name { namespace, local },
                attributes,
                namespaces,
            };
            let id = self.append(kind, start)?;
            if b == b'/' {
                self.ended.push(id);
                return Ok(false);
            }
            self.parent = id;
            self.open.push(&self.text[start + 1..name_end]);
            return Ok(true);
        }
        // The text ends in the tag, which the caller finds out.
        Ok(false)
    }

    /// The attribute from here on in its usual form, or nothing.
    #[inline(always)]
    fn usual_attribute(&mut self, tag: &mut Tag) -> Option<()> {
        let (bytes, start) = (self.bytes(), self.pos);
        let (colon, name_end) = usual_name(bytes, start)?;
        let [b'=', quote @ (b'"' | b'\''), ..] = bytes[name_end..] else {
            return None;
        };
        let value = name_end + 2;
        let end = usual_value(bytes, value, quote)?;
        let (namespace, local) = if colon == start {
            (None, &self.text[start..name_end])
        } else {
            let prefix = &self.text[start..colon];
            let namespace = match prefix {
                XMLNS => return None,
                XML => Some(0),
                _ => self.bound(tag.scope, prefix, start),
            };
            tag.unsure |= namespace.is_none();
            (namespace, &self.text[colon + 1..name_end])
        };
        if local == XMLNS {
            return None;
        }
        self.keep(
            tag,
            AttributeData {
                name: Name { namespace, local },
                value: Value::Borrowed(&self.text[value..end]),
                range: start..end + 1,
                qname_len: (name_end - start) as u32,
                eq_len: 1,
            },
        );
        self.pos = end + 1;
        Some(())
    }

    /// Adds an attribute to the tag in hand.
    #[inline(always)]
    fn keep(&mut self, tag: &mut Tag, attribute: AttributeData<'input>) {
        let attributes = &mut self.doc.attributes;
        let local = attribute.name.local.as_bytes();
        let end = |b: Option<&u8>| b.map_or(0, |&b| b as u32);
        let (first, last) = (end(local.first()), end(local.last()));
        let bit = 1 << ((local.len() as u32 ^ first << 2 ^ last << 1) & 63);
        if tag.seen & bit != 0 && !tag.unsure {
            let mut others = attributes[tag.first..].iter();
            tag.unsure = others.any(|other| other.name.local == attribute.name.local);
        }
        tag.seen |= bit;
        tag.unsure |= attributes.len() - tag.first >= FEW;
        attributes.push(attribute);
    }

    /// An attribute in any form.
    #[inline(never)]
    fn attribute(&mut self, tag: &mut Tag, space: bool) -> Result<()> {
        if !space {
            // This is an error.
            self.spaces()?;
        }
        let start = self.pos;
        let (prefix, local) = self.name()?;
        let name_end = self.pos;
        self.equals()?;
        let length = |from: usize, to: usize| u32::try_from(to - from).unwrap_or(u32::MAX);
        let (qname_len, eq_len) = (length(start, name_end), length(name_end, self.pos));
        let quote = self.quote()?;
        let Some(end) = memchr2(quote, b'<', &self.bytes()[self.pos..]) else {
            return Err(Error::UnexpectedEndOfStream);
        };
        let value = &self.rest()[..end];
        self.characters(value)?;
        let value_start = self.pos;
        self.pos += end;
        self.skip_byte(quote)?;
        let value = self.value(value, value_start)?;
        if prefix == XMLNS || local == XMLNS {
            tag.unsure = true;
            return self.bind((prefix == XMLNS).then_some(local), value, start);
        }
        let namespace = match prefix {
            "" => None,
            XML => Some(0),
            _ => self.bound(tag.scope, prefix, start),
        };
        tag.unsure |= namespace.is_none() && !prefix.is_empty();
        let attribute = AttributeData {
            name: Name { namespace, local },
            value,
            range: start..self.pos,
            qname_len,
            eq_len,
        };
        self.keep(tag, attribute);
        Ok(())
    }

    /// Binds a prefix to a namespace in the tag in hand, or none to the default one.
    fn bind(
        &mut self,
        prefix: Option<&'input str>,
        uri: Value<'input>,
        start: usize,
    ) -> Result<()> {
        if uri.as_str() == XMLNS_URI {
            return Err(Error::UnexpectedXmlnsUri(self.place(start)));
        }
        let xml = uri.as_str() == XML_URI;
        if prefix == Some(XML) {
            if !xml {
                return Err(Error::InvalidXmlPrefixUri(self.place(start)));
            }
        } else if xml {
            return Err(Error::UnexpectedXmlUri(self.place(start)));
        }
        let own = self.own..self.doc.namespaces.order.len();
        if own.len() > MOST_PREFIXES {
            return Err(Error::NamespacesLimitReached);
        }
        if self.doc.namespaces.binds(own, prefix) {
            let name = prefix.unwrap_or_default().to_owned();
            return Err(Error::DuplicatedNamespace(name, self.place(start)));
        }
        if !xml {
            self.doc.namespaces.push(prefix, uri)?;
        }
        Ok(())
    }

    /// The place of what a prefix stands for among the bindings of an element. `start` is where the
    /// prefix stands.
    #[inline(always)]
    fn bound(&mut self, scope: Span, prefix: &str, start: usize) -> Option<u16> {
        let length = prefix.len();
        let word = match self
            .bytes()
            .get(start..)
            .and_then(|rest| rest.first_chunk())
        {
            Some(_) if length == 0 => 0,
            Some(word) => u64::from_le_bytes(*word) & u64::MAX >> (64 - 8 * length.min(8)),
            None => return self.find(scope, prefix),
        };
        let place = (word.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 60) as usize;
        let known = self.known[place];
        let whole = |at: Option<u16>| {
            let value = at.map(|at| &self.doc.namespaces.values[usize::from(at)]);
            value.is_some_and(|value| value.name == Some(prefix))
        };
        if known.prefix == word
            && known.length == length
            && known.scope == scope
            && scope.start != scope.end
            && (length <= 8 || whole(known.at))
        {
            return known.at;
        }
        let at = self.find(scope, prefix);
        self.known[place] = Known {
            prefix: word,
            length,
            scope,
            at,
        };
        at
    }

    #[inline(never)]
    fn find(&self, scope: Span, prefix: &str) -> Option<u16> {
        let prefix = Some(prefix).filter(|prefix| !prefix.is_empty());
        self.doc.namespaces.find(scope, prefix)
    }

    /// The bindings in force in the tag in hand and its attributes.
    #[inline(always)]
    fn names(&mut self, tag: &Tag) -> Result<(Span, Span)> {
        let end = self.doc.attributes.len();
        if !tag.unsure {
            // No attribute has the empty stretch at the beginning.
            let first = if tag.first == end { 0 } else { tag.first };
            let end = if tag.first == end { 0 } else { end };
            return Ok((tag.scope, Span::new(first, end)));
        }
        self.unsure_names(tag)
    }

    #[inline(never)]
    fn unsure_names(&mut self, tag: &Tag) -> Result<(Span, Span)> {
        let namespaces = &mut self.doc.namespaces;
        let mut scope = tag.scope;
        let own = self.own..namespaces.order.len();
        if !own.is_empty() {
            // Those around the element go on in it, but for the prefixes that it binds itself.
            for at in tag.scope.range() {
                let inherited = namespaces.order[at];
                let name = namespaces.values[inherited as usize].name;
                if !namespaces.binds(own.clone(), name) {
                    namespaces.order.push(inherited);
                }
            }
            let end = namespaces.order.len();
            if end - self.own > MOST_PREFIXES || end > MOST_LISTED {
                return Err(Error::NamespacesLimitReached);
            }
            scope = Span::new(self.own, end);
            self.own = end;
        }
        let (first, end) = (tag.first, self.doc.attributes.len());
        if first == end {
            return Ok((scope, Span::default()));
        }
        if end - first > u16::MAX as usize || end >= u32::MAX as usize {
            return Err(Error::AttributesLimitReached);
        }
        let mut names = HashSet::new();
        for at in first..end {
            let attribute = &self.doc.attributes[at];
            let (start, local) = (attribute.range.start, attribute.name.local);
            let name = self.text[start..].get(..attribute.qname_len as usize);
            let prefix = parts(name.unwrap_or_default()).0;
            let namespace = match prefix {
                "" => None,
                XML => Some(0),
                _ => match self.find(scope, prefix) {
                    None => {
                        let place = self.place(start);
                        return Err(Error::UnknownNamespace(prefix.to_owned(), place));
                    }
                    found => found,
                },
            };
            self.doc.attributes[at].name.namespace = namespace;
            let uri = |name: &Name<'_>| name.uri(&self.doc).map(str::to_owned);
            let name = self.doc.attributes[at].name;
            let twice = if end - first > FEW {
                !names.insert((local, uri(&name)))
            } else {
                let mut others = self.doc.attributes[first..at].iter();
                others.any(|other| {
                    other.name.local == local && other.name.uri(&self.doc) == name.uri(&self.doc)
                })
            };
            if twice {
                let place = self.place(start);
                return Err(Error::DuplicatedAttribute(local.to_owned(), place));
            }
        }
        Ok((scope, Span::new(first, end)))
    }

    // '</' Name S? '>'
    fn end_tag(&mut self) -> Result<()> {
        let start = self.pos;
        let open = self.open.last().copied().unwrap_or_default();
        let name = start + 2;
        let usual = self.bytes()[name..].strip_prefix(open.as_bytes());
        if usual.is_some_and(|rest| rest.first() == Some(&b'>')) {
            self.pos = name + open.len() + 1;
        } else {
            self.pos = name;
            let found = self.name()?;
            self.skip_spaces();
            self.skip_byte(b'>')?;
            let expected = parts(open);
            if expected != found {
                let place = self.place(start);
                return Err(Error::UnexpectedCloseTag(
                    shown(expected),
                    shown(found),
                    place,
                ));
            }
        }
        self.end_text();
        let node = &mut self.doc.nodes[self.parent.get_usize()];
        node.range.end = self.pos;
        self.ended.push(self.parent);
        // Only an element is open, and it stands in something.
        self.parent = node.parent.unwrap_or(self.parent);
        self.open.pop();
        Ok(())
    }

    // CDSect  ::= '<![CDATA[' (Char* - (Char* ']]>' Char*)) ']]>'
    fn cdata(&mut self) -> Result<()> {
        let start = self.pos;
        self.pos += "<![CDATA[".len();
        let text = self.until("]]>")?;
        self.skip("]]>")?;
        let text = if memchr(b'\r', text.as_bytes()).is_some() {
            Cow::Owned(text.replace("\r\n", "\n").replace('\r', "\n"))
        } else {
            Cow::Borrowed(text)
        };
        self.add_text(text, start)
    }

    fn text(&mut self) -> Result<()> {
        let (start, rest) = (self.pos, self.rest());
        let end = memchr(b'<', rest.as_bytes()).unwrap_or(rest.len());
        let text = &rest[..end];
        let (odd, sign) = signs(text.as_bytes());
        if odd {
            self.characters(text)?;
        }
        self.pos += end;
        if !sign {
            return self.add_text(Cow::Borrowed(text), start);
        }
        if text.contains("]]>") {
            return Err(Error::InvalidCharacterData(self.here()));
        }
        if memchr2(b'&', b'\r', text.as_bytes()).is_none() {
            return self.add_text(Cow::Borrowed(text), start);
        }
        let text = self.resolved(text, start)?;
        if text.is_empty() {
            return Ok(());
        }
        self.add_text(Cow::Owned(text), start)
    }

    /// A text with what its references stand for and with one sign for each end of a line. `start` is where
    /// it stands.
    fn resolved(&self, text: &str, start: usize) -> Result<String> {
        let mut out = String::with_capacity(text.len());
        // A character next to a reference is taken as it is.
        let (mut at, mut plain) = (0, false);
        while let Some(c) = text[at..].chars().next() {
            if c == '&' {
                let (reference, end) = self.reference(text, at, start)?;
                out.push(reference);
                (at, plain) = (end, true);
                continue;
            }
            at += c.len_utf8();
            let last = at == text.len();
            if !std::mem::take(&mut plain) {
                if out.ends_with('\r') {
                    out.pop();
                    out.push('\n');
                    if c != '\n' && !(last && c == '\r') {
                        out.push(c);
                    } else if c == '\r' {
                        out.push('\n');
                    }
                } else if last && c == '\r' {
                    out.push('\n');
                } else {
                    out.push(c);
                }
            } else {
                out.push(c);
            }
            if !out.ends_with('\r') {
                // Up to the next of the two signs each character stands for itself.
                let rest = &text[at..];
                let end = memchr2(b'&', b'\r', rest.as_bytes()).unwrap_or(rest.len());
                out.push_str(&rest[..end]);
                at += end;
            }
        }
        Ok(out)
    }

    /// The value of an attribute with what its references stand for and with blanks for other spaces.
    // https://www.w3.org/TR/REC-xml/#AVNormalize
    fn value(&self, value: &'input str, start: usize) -> Result<Value<'input>> {
        let odd = |b: u8| matches!(b, b'&' | b'\t' | b'\n' | b'\r');
        if !value.bytes().any(odd) {
            return Ok(Value::Borrowed(value));
        }
        let mut out = String::with_capacity(value.len());
        let mut at = 0;
        while let Some(next) = value.bytes().skip(at).position(odd) {
            out.push_str(&value[at..at + next]);
            at += next;
            match value.as_bytes()[at..] {
                [b'&', ..] => {
                    let (reference, end) = self.reference(value, at, start)?;
                    out.push(reference);
                    at = end;
                    continue;
                }
                [b'\r', b'\n', ..] => {}
                _ => out.push(' '),
            }
            at += 1;
        }
        out.push_str(&value[at..]);
        Ok(Value::Owned(out.into()))
    }

    /// The character that a reference at `at` stands for, and the end of the reference. `start` is where the
    /// stretch stands.
    fn reference(&self, stretch: &str, at: usize, start: usize) -> Result<(char, usize)> {
        let place = || self.place(start + at);
        match reference(&stretch[at + 1..]) {
            Some((Reference::Char(c), length)) => Ok((c, at + 1 + length)),
            Some((Reference::Entity(name), _)) => {
                Err(Error::UnknownEntityReference(name.to_owned(), place()))
            }
            None => Err(Error::MalformedEntityReference(place())),
        }
    }

    /// Adds a text. Those that stand side by side become one.
    #[inline(always)]
    fn add_text(&mut self, text: Cow<'input, str>, start: usize) -> Result<()> {
        if self.in_text {
            self.go_on(text);
            return Ok(());
        }
        let text = match text {
            Cow::Borrowed(text) => Value::Borrowed(text),
            Cow::Owned(text) => Value::Owned(text.into()),
        };
        self.append(NodeKind::Text(text), start)?;
        self.in_text = true;
        Ok(())
    }

    #[cold]
    fn go_on(&mut self, text: Cow<'input, str>) {
        if self.texts.is_empty()
            && let Some(NodeKind::Text(first)) = self.doc.nodes.last().map(|node| &node.kind)
        {
            self.texts.push(match first {
                Value::Borrowed(first) => Cow::Borrowed(first),
                Value::Owned(first) => Cow::Owned(first.to_string()),
            });
        }
        self.texts.push(text);
    }

    /// The text in hand ends here, if there is one.
    #[inline(always)]
    fn end_text(&mut self) {
        if std::mem::take(&mut self.in_text) && !self.texts.is_empty() {
            self.join();
        }
    }

    #[cold]
    fn join(&mut self) {
        let text = self.texts.concat();
        self.texts.clear();
        if let Some(node) = self.doc.nodes.last_mut() {
            node.kind = NodeKind::Text(Value::Owned(text.into()));
        }
    }

    /// Adds a node to the open element, from `start` up to here.
    #[inline(always)]
    fn append(&mut self, kind: NodeKind<'input>, start: usize) -> Result<NodeId> {
        let nodes = &mut self.doc.nodes;
        if nodes.len() >= self.options.nodes_limit as usize {
            return Err(Error::NodesLimitReached);
        }
        let id = NodeId::new(nodes.len() as u32);
        let element = matches!(kind, NodeKind::Element { .. });
        for ended in self.ended.drain(..) {
            nodes[ended.get_usize()].next_subtree = Some(id);
        }
        let prev_sibling = nodes[self.parent.get_usize()].last_child.replace(id);
        nodes.push(NodeData {
            parent: Some(self.parent),
            prev_sibling,
            next_subtree: None,
            last_child: None,
            kind,
            range: start..self.pos,
        });
        if !element {
            self.ended.push(id);
        }
        Ok(id)
    }

    /// A name with its prefix.
    // https://www.w3.org/TR/xml-names/#ns-qualnames
    #[inline(always)]
    fn name(&mut self) -> Result<(&'input str, &'input str)> {
        let start = self.pos;
        let Some((colon, end)) = usual_name(self.bytes(), start) else {
            return self.any_name();
        };
        self.pos = end;
        Ok(if colon == start {
            ("", &self.text[start..end])
        } else {
            (&self.text[start..colon], &self.text[colon + 1..end])
        })
    }

    #[inline(never)]
    fn any_name(&mut self) -> Result<(&'input str, &'input str)> {
        let start = self.pos;
        let rest = self.rest();
        let end = rest.find(|c| !in_name(c)).unwrap_or(rest.len());
        let name = &rest[..end];
        self.pos += end;
        let (prefix, local) = parts(name);
        let begins = |name: &str| name.starts_with(|c| begins_name(c) && c != ':');
        if local.contains(':') || !prefix.is_empty() && !begins(prefix) || !begins(local) {
            return Err(Error::InvalidName(self.place(start)));
        }
        Ok((prefix, local))
    }

    /// A name whose colons say nothing.
    // https://www.w3.org/TR/xml/#NT-Name
    fn long_name(&mut self) -> Result<&'input str> {
        let rest = self.rest();
        if rest.starts_with(|c| !begins_name(c)) {
            return Err(Error::InvalidName(self.here()));
        }
        let end = rest.find(|c| !in_name(c)).unwrap_or(rest.len());
        self.pos += end;
        Ok(&rest[..end])
    }

    fn whole_name(&mut self) -> Result<&'input str> {
        let name = self.long_name()?;
        if name.is_empty() {
            return Err(Error::InvalidName(self.here()));
        }
        Ok(name)
    }
}

/// What a reference stands for, and its length without the `&`.
// https://www.w3.org/TR/xml/#NT-Reference
fn reference(rest: &str) -> Option<(Reference<'_>, usize)> {
    if let Some(number) = rest.strip_prefix('#') {
        let (number, radix) = match number.strip_prefix('x') {
            Some(number) => (number, 16),
            None => (number, 10),
        };
        let end = number.find(|c: char| !c.is_digit(radix));
        let end = end.unwrap_or(number.len());
        let c = u32::from_str_radix(&number[..end], radix).ok()?;
        let c = char::from_u32(c).filter(|&c| is_char(c))?;
        number[end..].starts_with(';').then_some(())?;
        return Some((Reference::Char(c), rest.len() - number.len() + end + 1));
    }
    let end = rest.find(|c| !in_name(c)).unwrap_or(rest.len());
    let name = &rest[..end];
    if !name.starts_with(begins_name) || !rest[end..].starts_with(';') {
        return None;
    }
    let reference = match name {
        "quot" => Reference::Char('"'),
        "amp" => Reference::Char('&'),
        "apos" => Reference::Char('\''),
        "lt" => Reference::Char('<'),
        "gt" => Reference::Char('>'),
        _ => Reference::Entity(name),
    };
    Some((reference, end + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// All that a tree of either kind says, or its error.
    macro_rules! told {
        ($document:ty, $options:expr, $text:expr, $($order:tt)*) => {
            match <$document>::parse_with_options($text, $options) {
                Err(error) => format!("{error} at {:?}: {error:?}", error.pos()),
                Ok(doc) => {
                    let mut out = String::new();
                    for n in doc.descendants() {
                        let id = |n: Option<$($order)*<'_, '_>>| n.map(|n| n.id().get());
                        let (name, parent) = (n.tag_name(), id(n.parent()));
                        let around = [n.prev_sibling(), n.next_sibling()].map(id);
                        let inside = [n.first_child(), n.last_child()].map(id);
                        out += &format!("{:?} {parent:?} {around:?} {inside:?}", n.id().get());
                        out += &format!(" {:?} {:?}", name.namespace(), name.name());
                        out += &format!(" {:?} {:?}", n.range(), n.text());
                        out += &format!(" {}{}{}", n.is_element(), n.is_text(), n.is_comment());
                        out += &format!(" {:?}", n.pi().map(|pi| (pi.target, pi.value)));
                        for a in n.attributes() {
                            out += &format!(" {:?} {:?}", a.namespace(), a.name());
                            out += &format!("={:?} {:?}", a.value(), a.range());
                            out += &format!(" {:?}", a.range_value());
                        }
                        for ns in n.namespaces() {
                            out += &format!(" {:?}={:?}", ns.name(), ns.uri());
                        }
                        out.push('\n');
                    }
                    out
                }
            }
        };
    }

    fn check(text: &str, nodes_limit: u32) {
        let options = ParsingOptions {
            allow_dtd: true,
            nodes_limit,
        };
        let known = roxmltree::ParsingOptions {
            allow_dtd: true,
            nodes_limit,
            ..Default::default()
        };
        let ours = told!(Document<'_>, options, text, crate::tree::Node);
        let known = told!(roxmltree::Document<'_>, known, text, roxmltree::Node);
        assert_eq!(ours, known, "{text}");
    }

    const WHOLE: &str = "\u{feff}<?xml version=\"1.0\" encoding='UTF-8' standalone=\"yes\"?>\n\
        <!-- a --><a:r xmlns:a=\"A\" xmlns=\"D\" b=\"1\"><?p q?><a:t a:x=\"1\" y='it&amp;s \"'>one\r\n&lt;two</a:t>\
        <e xmlns:a=\"B\" a:x=\"2\" x=\"\"/><f a:x = \"3\"\n>x &#x4E2D;\u{4e2d}<![CDATA[<\r>]]> y</f ></a:r>\n";

    /// Signs that mean something in one place or another, and what no text may have
    const PIECES: [&str; 74] = [
        "&",
        "<",
        ">",
        "\"",
        "'",
        "=",
        ":",
        " ",
        "/",
        "!",
        "?",
        "-",
        ".",
        "0",
        "b",
        "]]>",
        "<!--",
        "-->",
        "--",
        "<![CDATA[",
        "<![CDATA[c]]>",
        "\r",
        "\r\n",
        "\n",
        "\t",
        "&amp;",
        "&#13;",
        "&#x41;",
        "&#X41;",
        "&#xD800;",
        "&#0;",
        "&#;",
        "&n;",
        "&amp",
        "\u{e9}",
        "\u{4e2d}",
        "\u{ff0c}",
        "\u{ffff}",
        "\u{fffe}",
        "\u{1}",
        "\u{7f}",
        "\u{80}",
        "\u{b7}",
        "\u{feff}",
        " xmlns:b=\"B\"",
        " xmlns:a=\"A\"",
        " xmlns=\"\"",
        " b:xmlns=\"D\"",
        " xmlns:xmlns=\"D\"",
        " xmlns:xml=\"http://www.w3.org/XML/1998/namespace\"",
        " xmlns:q=\"http://www.w3.org/XML/1998/namespace\"",
        " xmlns:q=\"http://www.w3.org/2000/xmlns/\"",
        " xmlns:xml=\"D\"",
        " xml:space=\"preserve\"",
        " b=\"1\"",
        " a:x='2'",
        " c = \"\t\r\n\"",
        " d=\"\u{e9}&lt;\"",
        " c:d=\"1\"",
        " \u{e9}=\"1\"",
        " long-prefix:d=\"1\"",
        "<?p?>",
        "<?xml ?>",
        "<?XmL?>",
        "<a>",
        "</a>",
        "<a/>",
        "<a:b/>",
        "<a::b/>",
        "<:b></b>",
        "<xmlns:b/>",
        "<\u{e9}/>",
        "<!DOCTYPE a>",
        "<!DOCTYPE a PUBLIC 'p' \"s\" [<!ELEMENT a (b)><!-- c --> ] >",
    ];

    #[test]
    fn a_text_gives_the_tree_or_the_error_of_roxmltree() {
        check(WHOLE, u32::MAX);
        for (at, _) in WHOLE.char_indices() {
            for piece in PIECES {
                check(
                    &format!("{}{piece}{}", &WHOLE[..at], &WHOLE[at..]),
                    u32::MAX,
                );
            }
            check(&WHOLE[..at], u32::MAX);
            check(&WHOLE[at..], u32::MAX);
            check(WHOLE, at as u32);
        }
    }

    #[test]
    fn many_attributes_of_one_element_are_compared_by_their_names() {
        let element = |names: &mut dyn Iterator<Item = usize>| {
            let attributes: String = names.map(|n| format!(" a{n}=\"{n}\"")).collect();
            format!("<r xmlns:p=\"P\"{attributes} p:a7=\"\"/>")
        };
        for many in [30, 31, 32, 33, 34, 90] {
            check(&element(&mut (0..many)), u32::MAX);
            check(&element(&mut (0..many).chain([many / 2])), u32::MAX);
        }
        // 60,000 of them take no longer than others of their length.
        let start = std::time::Instant::now();
        let text = element(&mut (0..60_000));
        assert_eq!(
            Document::parse(&text)
                .unwrap()
                .root_element()
                .attributes()
                .len(),
            60_001
        );
        assert!(start.elapsed().as_secs() < 5);
        let text = element(&mut (0..70_000));
        assert_eq!(
            Document::parse(&text).unwrap_err(),
            Error::AttributesLimitReached
        );
    }

    #[test]
    fn long_prefixes_with_the_same_beginning_stay_apart() {
        let names = [
            "presenta",
            "presentation",
            "presentative",
            "presentatio\u{e9}n",
        ];
        let bound = |of: &str| -> String {
            let one = |name: &&str| format!(" xmlns:{name}=\"{of} {name}\"");
            names.iter().map(one).collect()
        };
        let used: String = (names.iter().chain(names.iter().rev()).chain(&names))
            .map(|name| format!("<{name}:a {name}:b=\"1\"/>"))
            .collect();
        let inner = format!("<r{}>{used}</r>", bound("inner"));
        check(
            &format!("<r{}>{used}{inner}{used}</r>", bound("outer")),
            u32::MAX,
        );
        // One that nothing binds is still an error behind one that is bound.
        let odd = "<presentation:a/><presentations:a/>";
        check(&format!("<r{}>{odd}</r>", bound("outer")), u32::MAX);
        check(
            "<r xmlns:presenta=\"a\"><presenta:a/><presentation:a/></r>",
            u32::MAX,
        );
    }

    #[test]
    fn prefixes_have_a_limit() {
        let bound = |many: usize| -> String {
            let prefixes = (0..many).map(|n| format!(" xmlns:p{n}=\"{n}\""));
            prefixes.collect()
        };
        let start = std::time::Instant::now();
        for (many, children, fits) in [
            (4_000, 1_000, true),
            (4_097, 0, false),
            (60_000, 0, false),
            // Each child lists all prefixes that are in force in it.
            (4_000, 9_000, false),
        ] {
            let children: String = (0..children)
                .map(|n| format!("<p{}:c xmlns:q=\"{n}\"/>", n * 7 % many))
                .collect();
            let text = format!("<r{}>{children}</r>", bound(many));
            let read = Document::parse(&text).map(|doc| doc.root_element().children().count());
            assert_eq!(read.is_ok(), fits, "{many} {read:?}");
            if fits {
                check(&text, u32::MAX);
            } else {
                assert_eq!(read, Err(Error::NamespacesLimitReached));
            }
        }
        assert!(start.elapsed().as_secs() < 20);
    }

    #[test]
    fn long_texts_take_time_in_proportion_to_their_length() {
        let start = std::time::Instant::now();
        let many = |piece: &str| piece.repeat(200_000);
        for text in [
            format!("<r>{}</r>", many("<a>")) + "x",
            format!("<r>{}{}</r>", many("<a b='c'>"), many("</a>")),
            format!("<r>{}</r>", many("<a:b xmlns:a='A' a:c='&lt;'/>")),
            format!("<r>{}</r>", many("x<![CDATA[y\r]]>&amp;\r")),
            format!("<r>{}</r>", many("<!---->")),
            format!("<r a='{}'/>", many("\r&#13;")),
            format!("<r>{}</r>", many("&lt")),
            format!("<!DOCTYPE r [{}]><r/>", many("<!ELEMENT r (a)>")),
        ] {
            check(&text, u32::MAX);
        }
        assert!(start.elapsed().as_secs() < 60);
    }
}
