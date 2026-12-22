//! The XML of a part of a deck without what the slide graph never looks at.
//!
//! `_deck.py` needs the shapes of a slide with their names, places and text. Most of a part is how
//! all that looks: fonts, colours, freeform paths, animations, tables that the loader itself reads.
//! ElementTree made an object for every element of it.
//!
//! Nothing is judged here. The XML that is left out has to be as well formed as a parser wants it,
//! because no parser sees it any more. So only the plain form that programs write is taken, and for
//! anything else the whole part goes to ElementTree, which gives its own answer.
use std::ops::Range;

const A: &[u8] = b"http://schemas.openxmlformats.org/drawingml/2006/main";
const P: &[u8] = b"http://schemas.openxmlformats.org/presentationml/2006/main";
const MC: &[u8] = b"http://schemas.openxmlformats.org/markup-compatibility/2006";

/// The namespaces that matter here. A tag is told by a number instead of by the whole of its address.
#[derive(Clone, Copy)]
enum Space {
    A,
    P,
    Mc,
    Other,
}

/// Elements that `_deck.py` asks nothing about, with all that is in them.
fn left_out(space: Space, name: &[u8]) -> bool {
    match space {
        Space::A => matches!(
            name,
            b"bodyPr"
                | b"custGeom"
                | b"effectLst"
                | b"endParaRPr"
                | b"extLst"
                | b"gradFill"
                | b"graphic"
                | b"ln"
                | b"lstStyle"
                | b"pPr"
                | b"prstGeom"
                | b"rPr"
                | b"solidFill"
        ),
        Space::P => matches!(
            name,
            b"bg"
                | b"clrMap"
                | b"clrMapOvr"
                | b"custDataLst"
                | b"extLst"
                | b"style"
                | b"timing"
                | b"transition"
                | b"txStyles"
        ),
        Space::Mc => name == b"AlternateContent",
        Space::Other => false,
    }
}

/// Deeper parts and elements with more attributes are left to the parser.
const DEPTH: usize = 128;
const ATTRIBUTES: usize = 64;

/// What a byte may be part of. Text and values hold all but what means something there, and what
/// may be no XML at all: a control character, and the first byte of U+FFFE and U+FFFF.
const FIRST: u8 = 1;
const WORD: u8 = 2;
const TEXT: u8 = 4;
const VALUE: u8 = 8;
const CLASSES: [u8; 256] = {
    let mut classes = [0; 256];
    let mut at = 0;
    while at < 256 {
        let byte = at as u8;
        if byte.is_ascii_alphabetic() || byte == b'_' {
            classes[at] |= FIRST | WORD;
        }
        if byte.is_ascii_digit() || matches!(byte, b'-' | b'.') {
            classes[at] |= WORD;
        }
        if (byte >= b' ' || space(byte)) && !matches!(byte, b'<' | b'&' | 0xef) {
            classes[at] |= if byte == b'>' { 0 } else { TEXT };
            classes[at] |= if matches!(byte, b'"' | b'\'') {
                0
            } else {
                VALUE
            };
        }
        at += 1;
    }
    classes
};

/// The names of a part are short: a call for each comparison takes longer than the comparison.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a == b)
}

/// A name as it stands in the part, and where it goes on behind its prefix.
#[derive(Clone, Copy)]
struct Name<'a> {
    whole: &'a [u8],
    local: usize,
}

impl<'a> Name<'a> {
    /// Empty where there is none.
    fn prefix(&self) -> &'a [u8] {
        &self.whole[..self.local.saturating_sub(1)]
    }

    fn local(&self) -> &'a [u8] {
        &self.whole[self.local..]
    }
}

/// A prefix, and what it stands for.
struct Declared<'a> {
    prefix: &'a [u8],
    uri: &'a [u8],
    space: Space,
}

struct Open<'a> {
    name: Name<'a>,
    /// The declarations that were in force before this element.
    scope: usize,
    /// Whether an element was seen in it.
    parent: bool,
    /// Its first child tells what a shape is, and `t` holds text on both sides of its children.
    keeps: Keeps,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Keeps {
    Nothing,
    First,
    All,
}

struct Reader<'a> {
    xml: &'a [u8],
    at: usize,
    open: Vec<Open<'a>>,
    /// The prefixes in force, the last one of a name first.
    scope: Vec<Declared<'a>>,
    attributes: Vec<Name<'a>>,
    /// What is left out begins here and ends with the element at this depth.
    out: Option<(usize, usize)>,
    left_out: Vec<Range<usize>>,
}

const fn space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\r' | b'\n')
}

impl<'a> Reader<'a> {
    fn peek(&self) -> Option<u8> {
        self.xml.get(self.at).copied()
    }

    fn take(&mut self, text: &[u8]) -> Option<()> {
        self.xml[self.at..]
            .starts_with(text)
            .then(|| self.at += text.len())
    }

    /// Skips white space and says whether there was some.
    fn spaces(&mut self) -> bool {
        let start = self.at;
        while self.peek().is_some_and(space) {
            self.at += 1;
        }
        self.at > start
    }

    /// Skips the bytes of a class.
    fn pass(&mut self, class: u8) {
        let rest = &self.xml[self.at..];
        let end = rest
            .iter()
            .position(|&byte| CLASSES[byte as usize] & class == 0);
        self.at += end.unwrap_or(rest.len());
    }

    fn word(&mut self) -> Option<&'a [u8]> {
        let start = self.at;
        self.peek()
            .filter(|&byte| CLASSES[byte as usize] & FIRST != 0)?;
        self.pass(WORD);
        Some(&self.xml[start..self.at])
    }

    fn name(&mut self) -> Option<Name<'a>> {
        let start = self.at;
        let whole = self.word()?;
        if self.peek() != Some(b':') {
            return Some(Name { whole, local: 0 });
        }
        self.at += 1;
        let local = self.at - start;
        self.word()?;
        let whole = &self.xml[start..self.at];
        (self.peek() != Some(b':')).then_some(Name { whole, local })
    }

    /// What no class takes: a character that XML allows after all, or nothing.
    fn odd(&mut self) -> Option<()> {
        let wrong = match self.xml[self.at..] {
            [0xef, 0xbf, 0xbe | 0xbf, ..] => true,
            [byte, ..] => byte < b' ' && !space(byte),
            [] => true,
        };
        self.at += 1;
        (!wrong).then_some(())
    }

    /// The five names that XML knows itself, and the number of a character that XML allows.
    fn reference(&mut self) -> Option<()> {
        self.at += 1;
        for name in [&b"amp;"[..], b"lt;", b"gt;", b"quot;", b"apos;"] {
            if self.take(name).is_some() {
                return Some(());
            }
        }
        self.take(b"#")?;
        let radix = if self.take(b"x").is_some() { 16 } else { 10 };
        let digits = self.xml[self.at..]
            .iter()
            .take_while(|b| b.is_ascii_hexdigit());
        let digits = &self.xml[self.at..self.at + digits.count()];
        let number = std::str::from_utf8(digits).ok()?;
        let number = u32::from_str_radix(number, radix).ok()?;
        let allowed = match char::from_u32(number)? {
            '\t' | '\r' | '\n' => true,
            c => c >= ' ' && !matches!(c, '\u{fffe}' | '\u{ffff}'),
        };
        self.at += digits.len();
        allowed.then_some(())?;
        self.take(b";")
    }

    fn value(&mut self) -> Option<&'a [u8]> {
        let quote = self.peek().filter(|b| matches!(b, b'"' | b'\''))?;
        self.at += 1;
        let start = self.at;
        loop {
            self.pass(VALUE);
            match self.peek()? {
                b'<' => return None,
                b'&' => self.reference()?,
                b if b == quote => break,
                _ => self.odd()?,
            }
        }
        self.at += 1;
        Some(&self.xml[start..self.at - 1])
    }

    /// What a prefix stands for here. Without one a name can be of no namespace.
    fn declared(&self, prefix: &[u8]) -> Option<&Declared<'a>> {
        const NONE: Declared<'static> = Declared {
            prefix: b"",
            uri: b"",
            space: Space::Other,
        };
        let mut known = self.scope.iter().rev();
        known
            .find(|known| same(known.prefix, prefix))
            .or(prefix.is_empty().then_some(&NONE))
    }

    /// Two names with prefixes can stand for the same one.
    fn distinct(&self) -> Option<()> {
        let mut others = self
            .attributes
            .iter()
            .filter(|name| !matches!(name.prefix(), b"" | b"xmlns" | b"xml"));
        while let Some(name) = others.next() {
            let uri = self.declared(name.prefix())?.uri;
            for other in others.clone().filter(|o| same(o.local(), name.local())) {
                if self.declared(other.prefix())?.uri == uri {
                    return None;
                }
            }
        }
        Some(())
    }

    /// A start tag, from behind its `<` on.
    fn start(&mut self) -> Option<()> {
        let start = self.at - 1;
        let name = self.name()?;
        let scope = self.scope.len();
        self.attributes.clear();
        let mut prefixed = false;
        let empty = loop {
            let spaced = self.spaces();
            match self.peek()? {
                b'>' => break false,
                b'/' => {
                    self.at += 1;
                    break true;
                }
                _ if !spaced || self.attributes.len() == ATTRIBUTES => return None,
                _ => {}
            }
            let attribute = self.name()?;
            self.take(b"=")?;
            let value = self.value()?;
            let mut known = self.attributes.iter();
            if known.any(|known| same(known.whole, attribute.whole)) {
                return None;
            }
            self.attributes.push(attribute);
            let prefix = match (attribute.prefix(), attribute.local()) {
                (b"xmlns", b"xml" | b"xmlns") => return None,
                // Only the default can be taken back.
                (b"xmlns", _) if value.is_empty() => return None,
                (b"xmlns", prefix) => prefix,
                (b"", b"xmlns") => b"",
                (b"", _) => continue,
                _ => {
                    prefixed = true;
                    continue;
                }
            };
            // The two names of XML itself cannot be declared, in whatever way they are written.
            let own = [
                &b"http://www.w3.org/XML/1998/namespace"[..],
                b"http://www.w3.org/2000/xmlns/",
            ];
            if value.contains(&b'&') || own.contains(&value) {
                return None;
            }
            let space = match value {
                A => Space::A,
                P => Space::P,
                MC => Space::Mc,
                _ => Space::Other,
            };
            self.scope.push(Declared {
                prefix,
                uri: value,
                space,
            });
        };
        self.take(b">")?;
        if prefixed {
            self.distinct()?;
        }
        let space = self.declared(name.prefix())?.space;
        if self.out.is_some() {
            // A connector is asked for its ends wherever they stand in it.
            if matches!(name.local(), b"stCxn" | b"endCxn") {
                return None;
            }
        } else if let Some(parent) = self.open.last() {
            let stays = match parent.keeps {
                Keeps::All => true,
                Keeps::First => !parent.parent,
                Keeps::Nothing => false,
            };
            if !stays && left_out(space, name.local()) {
                self.out = Some((start, self.open.len()));
            }
        }
        if let Some(parent) = self.open.last_mut() {
            parent.parent = true;
        }
        let keeps = match name.local() {
            b"t" => Keeps::All,
            b"sp" | b"grpSp" | b"graphicFrame" | b"cxnSp" | b"pic" | b"contentPart" => Keeps::First,
            _ => Keeps::Nothing,
        };
        if self.open.len() == DEPTH {
            return None;
        }
        self.open.push(Open {
            name,
            scope,
            parent: false,
            keeps,
        });
        if empty { self.close() } else { Some(()) }
    }

    /// The end of the innermost element, right behind it.
    fn close(&mut self) -> Option<()> {
        let open = self.open.pop()?;
        self.scope.truncate(open.scope);
        if let Some((start, _)) = self.out.filter(|&(_, depth)| depth == self.open.len()) {
            self.left_out.push(start..self.at);
            self.out = None;
        }
        Some(())
    }

    /// An end tag, from its `/` on. It has the name of the innermost element and nothing else.
    fn end(&mut self) -> Option<()> {
        let name = self.open.last()?.name.whole;
        let start = self.at + 1;
        self.at = start + name.len();
        same(self.xml.get(start..self.at)?, name).then_some(())?;
        self.take(b">")?;
        self.close()
    }

    fn text(&mut self) -> Option<()> {
        let start = self.at;
        loop {
            self.pass(TEXT);
            match self.peek() {
                None | Some(b'<') => return Some(()),
                Some(b'&') => self.reference()?,
                Some(b'>') if self.xml[start..self.at].ends_with(b"]]") => return None,
                Some(_) => self.odd()?,
            }
        }
    }

    /// The first line: the version, then the encoding and whether the part stands alone if it says so.
    fn declaration(&mut self) -> Option<()> {
        const PARTS: [(&[u8], [&[u8]; 2]); 3] = [
            (b"version", [b"1.0"; 2]),
            (b"encoding", [b"UTF-8", b"utf-8"]),
            (b"standalone", [b"yes", b"no"]),
        ];
        let mut next = 0;
        loop {
            let spaced = self.spaces();
            if next > 0 && self.take(b"?>").is_some() {
                return Some(());
            }
            let name = self.word().filter(|_| spaced)?;
            self.take(b"=")?;
            let value = self.value()?;
            let at = PARTS.iter().position(|(part, _)| *part == name)?;
            if at < next || next == 0 && at > 0 || !PARTS[at].1.contains(&value) {
                return None;
            }
            next = at + 1;
        }
    }

    fn read(&mut self) -> Option<()> {
        let _ = self.take(b"\xef\xbb\xbf");
        if self.take(b"<?xml").is_some() {
            self.declaration()?;
        }
        self.spaces();
        self.take(b"<")?;
        self.start()?;
        while !self.open.is_empty() {
            self.text()?;
            self.take(b"<")?;
            match self.peek()? {
                b'/' => self.end()?,
                _ => self.start()?,
            }
        }
        self.spaces();
        (self.at == self.xml.len()).then_some(())
    }
}

/// The part without what nobody looks at, or nothing if a parser has to see it whole.
pub(super) fn outline(xml: &[u8]) -> Option<Vec<u8>> {
    std::str::from_utf8(xml).ok()?;
    let mut reader = Reader {
        xml,
        at: 0,
        open: Vec::new(),
        scope: Vec::new(),
        attributes: Vec::new(),
        out: None,
        left_out: Vec::new(),
    };
    reader.read()?;
    let size: usize = reader.left_out.iter().map(Range::len).sum();
    let (mut kept, mut at) = (Vec::with_capacity(xml.len() - size), 0);
    for range in reader.left_out {
        kept.extend_from_slice(&xml[at..range.start]);
        at = range.end;
    }
    kept.extend_from_slice(&xml[at..]);
    Some(kept)
}
