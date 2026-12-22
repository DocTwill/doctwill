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

/// Elements that `_deck.py` asks nothing about, with all that is in them.
const LEFT_OUT: [(&[u8], &[&[u8]]); 3] = [
    (
        A,
        &[
            b"bodyPr",
            b"custGeom",
            b"effectLst",
            b"endParaRPr",
            b"extLst",
            b"gradFill",
            b"graphic",
            b"ln",
            b"lstStyle",
            b"pPr",
            b"prstGeom",
            b"rPr",
            b"solidFill",
        ],
    ),
    (
        P,
        &[
            b"bg",
            b"clrMap",
            b"clrMapOvr",
            b"custDataLst",
            b"extLst",
            b"style",
            b"timing",
            b"transition",
            b"txStyles",
        ],
    ),
    (MC, &[b"AlternateContent"]),
];

/// Deeper parts and elements with more attributes are left to the parser.
const DEPTH: usize = 128;
const ATTRIBUTES: usize = 64;

/// A name with its prefix, which is empty where there is none.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Name<'a> {
    prefix: &'a [u8],
    local: &'a [u8],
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
    /// The prefixes in force and what they stand for, the last one of a name first.
    scope: Vec<(&'a [u8], &'a [u8])>,
    attributes: Vec<Name<'a>>,
    /// What is left out begins here and ends with the element at this depth.
    out: Option<(usize, usize)>,
    left_out: Vec<Range<usize>>,
}

fn space(byte: u8) -> bool {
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

    fn word(&mut self) -> Option<&'a [u8]> {
        let start = self.at;
        let first = |b: u8| b.is_ascii_alphabetic() || b == b'_';
        self.peek().filter(|&b| first(b))?;
        let rest = self.xml[start..].iter();
        let more = |b: &&u8| first(**b) || b.is_ascii_digit() || matches!(**b, b'-' | b'.');
        self.at += rest.take_while(more).count();
        Some(&self.xml[start..self.at])
    }

    fn name(&mut self) -> Option<Name<'a>> {
        let word = self.word()?;
        if self.peek() != Some(b':') {
            return Some(Name {
                prefix: b"",
                local: word,
            });
        }
        self.at += 1;
        let local = self.word()?;
        (self.peek() != Some(b':')).then_some(Name {
            prefix: word,
            local,
        })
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
            match self.peek()? {
                b'<' => return None,
                b'&' => self.reference()?,
                b if b == quote => break,
                _ => self.at += 1,
            }
        }
        self.at += 1;
        Some(&self.xml[start..self.at - 1])
    }

    fn uri(&self, prefix: &[u8]) -> Option<&'a [u8]> {
        let known = self.scope.iter().rev().find(|(name, _)| *name == prefix);
        match known {
            Some(&(_, uri)) => Some(uri),
            None if prefix.is_empty() => Some(b""),
            None => None,
        }
    }

    /// A start tag, from behind its `<` on.
    fn start(&mut self) -> Option<()> {
        let start = self.at - 1;
        let name = self.name()?;
        let scope = self.scope.len();
        self.attributes.clear();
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
            if self.attributes.contains(&attribute) {
                return None;
            }
            self.attributes.push(attribute);
            let declared = match (attribute.prefix, attribute.local) {
                (b"xmlns", b"xml" | b"xmlns") => return None,
                // Only the default can be taken back.
                (b"xmlns", _) if value.is_empty() => return None,
                (b"xmlns", prefix) => prefix,
                (b"", b"xmlns") => b"",
                _ => continue,
            };
            // The two names of XML itself cannot be declared, in whatever way they are written.
            let own = [
                &b"http://www.w3.org/XML/1998/namespace"[..],
                b"http://www.w3.org/2000/xmlns/",
            ];
            if value.contains(&b'&') || own.contains(&value) {
                return None;
            }
            self.scope.push((declared, value));
        };
        self.take(b">")?;
        // Two names can stand for the same one.
        let others = self
            .attributes
            .iter()
            .filter(|n| !matches!(n.prefix, b"" | b"xmlns"));
        let mut known: Vec<(&[u8], &[u8])> = Vec::new();
        for attribute in others {
            if attribute.prefix == b"xml" {
                continue;
            }
            let found = (self.uri(attribute.prefix)?, attribute.local);
            if known.contains(&found) {
                return None;
            }
            known.push(found);
        }
        let uri = self.uri(name.prefix)?;
        if self.out.is_some() {
            // A connector is asked for its ends wherever they stand in it.
            if matches!(name.local, b"stCxn" | b"endCxn") {
                return None;
            }
        } else if let Some(parent) = self.open.last() {
            let stays = match parent.keeps {
                Keeps::All => true,
                Keeps::First => !parent.parent,
                Keeps::Nothing => false,
            };
            let names = LEFT_OUT.iter().find(|(space, _)| *space == uri);
            if !stays && names.is_some_and(|(_, names)| names.contains(&name.local)) {
                self.out = Some((start, self.open.len()));
            }
        }
        if let Some(parent) = self.open.last_mut() {
            parent.parent = true;
        }
        let keeps = match name.local {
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

    fn end(&mut self) -> Option<()> {
        self.at += 1;
        let name = self.name()?;
        self.take(b">")?;
        (self.open.last()?.name == name).then(|| self.close())?
    }

    fn text(&mut self) -> Option<()> {
        let start = self.at;
        while let Some(byte) = self.peek().filter(|&b| b != b'<') {
            match byte {
                b'&' => self.reference()?,
                b'>' if self.xml[start..self.at].ends_with(b"]]") => return None,
                _ => self.at += 1,
            }
        }
        Some(())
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
    // Neither a control character nor the two that are none can stand in XML.
    let text = std::str::from_utf8(xml).ok()?;
    let odd = |b: &u8| *b < b' ' && !space(*b);
    if xml.iter().any(odd) || text.contains(['\u{fffe}', '\u{ffff}']) {
        return None;
    }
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
