//! Read pages with pdf-extract, the second reader, for a fraction of its cost.
//!
//! The library builds every font again for each page, unpacks a colour profile
//! for each operator that names it and keeps the whole page as objects. But
//! what it makes of a code depends on the font alone. So it is asked once for
//! each document, on a small page that shows the codes, and the operators of
//! the real pages are read here by its rules. A page with anything that these
//! rules leave open is read by the library itself. The streams that it would
//! unpack again at each colour-space operator are empty in its copy, since no
//! text depends on them.
use super::pdf_held::{MAX_STREAM, unpacks_within, within};
use doctwill_core::quietly;
use pdf_extract::{
    Dictionary, Document, MediaBox, Object, ObjectId, OutputDev, OutputError, Stream, Transform,
    content::Content, output_doc_page,
};
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    ops::Range,
    panic::{AssertUnwindSafe, catch_unwind},
};

/// Longer readings are of no use to the callers.
pub const MAX_TEXT: usize = 512_000;
/// Forms in forms. The library follows them until the stack is full.
const MAX_DEPTH: usize = 100;
/// States saved by `q`.
const MAX_SAVED: usize = 1 << 16;
/// Bytes of forms that are read for one page, and of those that are repeated
/// on their page for the whole document.
const MAX_FORMS: usize = 1 << 26;
const MAX_REPEATED: usize = 1 << 26;

/// Why a page has no text from here.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Stop {
    /// The library fails on this page.
    Fails,
    /// Only the library can tell.
    Open,
}
use Stop::{Fails, Open};

/// What stands before an operator. A number keeps its digits, as most of them
/// only draw lines and are never needed.
#[derive(Debug, PartialEq)]
enum Operand<'d> {
    Number(&'d [u8]),
    Name(&'d [u8]),
    Text(Cow<'d, [u8]>),
    Array(Range<usize>),
    Other,
}

/// Matrices and curves have six operands, and no operator read here has more.
const KEPT: usize = 6;

/// The operators of a content stream, split as lopdf splits them.
struct Tokens<'d> {
    data: &'d [u8],
    at: usize,
    /// The first operands, the number of all, and whether all are numbers.
    operands: Vec<Operand<'d>>,
    count: usize,
    numbers: bool,
    /// The members of arrays.
    items: Vec<Operand<'d>>,
}

pub(super) fn white(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | 0 | 12)
}

pub(super) fn regular(byte: u8) -> bool {
    !white(byte) && !b"()<>[]{}/%".contains(&byte)
}

impl<'d> Tokens<'d> {
    fn new(data: &'d [u8]) -> Self {
        let mut tokens = Self {
            data,
            at: 0,
            operands: Vec::with_capacity(KEPT),
            count: 0,
            numbers: true,
            items: Vec::new(),
        };
        tokens.skip();
        tokens
    }

    fn peek(&self) -> Option<u8> {
        self.data.get(self.at).copied()
    }

    fn skip(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\r' | b'\n')) {
            self.at += 1;
        }
    }

    /// The next operator. The library silently ends at the first token that it
    /// does not know. What it knows is not repeated here in full, so that only
    /// the true end is one.
    fn next(&mut self) -> Result<Option<&'d [u8]>, Stop> {
        self.operands.clear();
        self.items.clear();
        (self.count, self.numbers) = (0, true);
        if self.data[self.at..].starts_with(b"BI") {
            return Err(Open);
        }
        while let Some(byte) = self.peek() {
            let operand = match byte {
                b'0'..=b'9' | b'+' | b'-' | b'.' => self.number()?,
                b'/' => self.name()?,
                b'(' => self.text()?,
                b'<' if self.data.get(self.at + 1) == Some(&b'<') => {
                    self.dictionary(0)?;
                    Operand::Other
                }
                b'<' => self.hex()?,
                b'[' => self.array()?,
                b'a'..=b'z' | b'A'..=b'Z' | b'*' | b'\'' | b'"' => {
                    if !self.word() {
                        let start = self.at;
                        while self
                            .peek()
                            .is_some_and(|b| b.is_ascii_alphabetic() || b"*'\"".contains(&b))
                        {
                            self.at += 1;
                        }
                        let operator = &self.data[start..self.at];
                        self.skip();
                        return Ok(Some(operator));
                    }
                    Operand::Other
                }
                _ => return Err(Open),
            };
            self.count += 1;
            self.numbers &= matches!(operand, Operand::Number(_));
            if self.operands.len() < KEPT {
                self.operands.push(operand);
            }
            self.skip();
        }
        Ok(None)
    }

    /// Pass over `null`, `true` or `false`, also when letters follow at once.
    fn word(&mut self) -> bool {
        let rest = &self.data[self.at..];
        let known = [&b"null"[..], b"true", b"false"];
        let found = known.iter().find(|word| rest.starts_with(word));
        self.at += found.map_or(0, |word| word.len());
        found.is_some()
    }

    fn digits(&self, mut at: usize) -> usize {
        while self.data.get(at).is_some_and(u8::is_ascii_digit) {
            at += 1;
        }
        at
    }

    fn number(&mut self) -> Result<Operand<'d>, Stop> {
        let start = self.at;
        let whole = start + usize::from(matches!(self.data[start], b'+' | b'-'));
        let mut end = self.digits(whole);
        // Whole numbers beyond 64 bits end the page for the library.
        let mut fine = (1..=18).contains(&(end - whole));
        if self.data.get(end) == Some(&b'.') {
            let part = self.digits(end + 1);
            fine = end > whole || part > end + 1;
            end = part;
        }
        self.at = end;
        fine.then(|| Operand::Number(&self.data[start..end]))
            .ok_or(Open)
    }

    fn name(&mut self) -> Result<Operand<'d>, Stop> {
        let start = self.at + 1;
        self.at = start;
        while let Some(byte) = self.peek().filter(|b| regular(*b)) {
            // An escaped character.
            if byte == b'#' {
                return Err(Open);
            }
            self.at += 1;
        }
        Ok(Operand::Name(&self.data[start..self.at]))
    }

    fn text(&mut self) -> Result<Operand<'d>, Stop> {
        let start = self.at + 1;
        let first = memchr::memchr3(b'(', b')', b'\\', &self.data[start..]).ok_or(Open)?;
        self.at = start + first;
        // Nearly every string ends at its first bracket.
        if self.data[self.at] == b')' {
            self.at += 1;
            return Ok(Operand::Text(Cow::Borrowed(&self.data[start..self.at - 1])));
        }
        let mut text = self.data[start..self.at].to_vec();
        let mut open = 0;
        loop {
            let byte = self.peek().ok_or(Open)?;
            self.at += 1;
            match byte {
                b')' if open == 0 => return Ok(Operand::Text(Cow::Owned(text))),
                b')' => open -= 1,
                // The library gives up at a hundred.
                b'(' if open == 50 => return Err(Open),
                b'(' => open += 1,
                b'\\' => {
                    text.extend(self.escaped()?);
                    continue;
                }
                _ => {}
            }
            text.push(byte);
        }
    }

    /// The character behind a backslash, none for a line that goes on.
    fn escaped(&mut self) -> Result<Option<u8>, Stop> {
        let byte = self.peek().ok_or(Open)?;
        self.at += 1;
        Ok(match byte {
            b'0'..=b'7' => {
                let mut value = u16::from(byte - b'0');
                for _ in 0..2 {
                    let Some(digit @ b'0'..=b'7') = self.peek() else {
                        break;
                    };
                    value = value * 8 + u16::from(digit - b'0');
                    self.at += 1;
                }
                Some(value as u8)
            }
            b'\r' => {
                self.at += usize::from(self.peek() == Some(b'\n'));
                None
            }
            b'\n' => None,
            b'n' => Some(b'\n'),
            b'r' => Some(b'\r'),
            b't' => Some(b'\t'),
            b'b' => Some(8),
            b'f' => Some(12),
            other => Some(other),
        })
    }

    fn hex(&mut self) -> Result<Operand<'d>, Stop> {
        let mut text = Vec::new();
        let mut half = false;
        loop {
            self.at += 1;
            let byte = self.peek().ok_or(Open)?;
            match (byte as char).to_digit(16) {
                Some(value) if half => {
                    *text.last_mut().ok_or(Open)? |= value as u8;
                    half = false;
                }
                Some(value) => {
                    text.push((value as u8) << 4);
                    half = true;
                }
                None if byte == b'>' => break,
                None if white(byte) => {}
                None => return Err(Open),
            }
        }
        self.at += 1;
        Ok(Operand::Text(Cow::Owned(text)))
    }

    /// Pass over the space between the members of an array or dictionary.
    fn gap(&mut self) -> Result<u8, Stop> {
        while self.peek().is_some_and(white) {
            self.at += 1;
        }
        self.peek().ok_or(Open)
    }

    /// An array of numbers, strings and names. Others belong to no text.
    fn array(&mut self) -> Result<Operand<'d>, Stop> {
        let from = self.items.len();
        self.at += 1;
        loop {
            let item = match self.gap()? {
                b']' => break,
                b'0'..=b'9' | b'+' | b'-' | b'.' => self.number()?,
                b'(' => self.text()?,
                b'/' => self.name()?,
                b'<' if self.data.get(self.at + 1) != Some(&b'<') => self.hex()?,
                _ => return Err(Open),
            };
            self.items.push(item);
        }
        self.at += 1;
        Ok(Operand::Array(from..self.items.len()))
    }

    /// Pass over a dictionary, as marked content has one. Its values matter
    /// to nothing, but one that is broken ends the page.
    fn dictionary(&mut self, depth: usize) -> Result<(), Stop> {
        self.at += 2;
        loop {
            match self.gap()? {
                b'/' => self.name()?,
                b'>' if self.data.get(self.at + 1) == Some(&b'>') => break,
                _ => return Err(Open),
            };
            self.gap()?;
            self.value(depth + 1)?;
        }
        self.at += 2;
        Ok(())
    }

    fn value(&mut self, depth: usize) -> Result<(), Stop> {
        if depth > 20 {
            return Err(Open);
        }
        match self.peek().ok_or(Open)? {
            b'/' => drop(self.name()?),
            b'(' => drop(self.text()?),
            b'<' if self.data.get(self.at + 1) == Some(&b'<') => self.dictionary(depth)?,
            b'<' => drop(self.hex()?),
            b'[' => {
                self.at += 1;
                while self.gap()? != b']' {
                    self.value(depth + 1)?;
                }
                self.at += 1;
            }
            b'0'..=b'9' | b'+' | b'-' | b'.' => {
                self.number()?;
                // A reference: the number of the object, its generation, `R`.
                let end = self.at;
                self.gap()?;
                let second = self.at;
                self.at = self.digits(second);
                if !(1..10).contains(&(self.at - second)) || self.gap()? != b'R' {
                    self.at = end;
                } else {
                    self.at += 1;
                }
            }
            _ if self.word() => {}
            _ => return Err(Open),
        }
        Ok(())
    }
}

/// The value of a number as the library has it: with a point it is a short
/// float.
fn value(number: &[u8]) -> Result<f64, Stop> {
    let text = std::str::from_utf8(number).map_err(|_| Open)?;
    if number.contains(&b'.') {
        text.parse::<f32>().map(f64::from).map_err(|_| Open)
    } else {
        text.parse::<i64>().map(|n| n as f64).map_err(|_| Open)
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Answer {
    #[default]
    Unknown,
    Asked,
    Known,
    /// The library fails on this code.
    Fails,
}

#[derive(Clone, Copy, Default)]
struct Glyph {
    width: f64,
    start: u32,
    len: u16,
    answer: Answer,
}

/// The question to a font with codes of two bytes that is for all of them.
const LAST: usize = 2;

/// What the library makes of the codes of one font.
struct Font {
    /// The font as the resources name it.
    entry: Object,
    /// Two bytes make a code.
    wide: bool,
    /// The first codes to ask for, where the font tells them.
    likely: Range<u16>,
    questions: usize,
    /// Why no page with this font is read here.
    stop: Option<Stop>,
    /// By the upper and the lower byte of the code.
    glyphs: Vec<Option<Box<[Glyph; 256]>>>,
    /// What all other codes are.
    rest: Glyph,
    text: String,
    wanted: Vec<u16>,
}

impl Font {
    fn new(doc: &Document, entry: &Object, font: &Dictionary) -> Result<Self, Stop> {
        let resolved = |key: &[u8]| font.get(key).ok().map(|o| deref(doc, o)).transpose();
        let mut wide = false;
        if let Some(Object::Name(kind)) = resolved(b"Subtype")? {
            match (&kind[..], resolved(b"Encoding")?) {
                (b"Type0", Some(Object::Name(name))) => {
                    wide = name == b"Identity-H" || name == b"Identity-V";
                    if !name.is_ascii() {
                        return Err(Open);
                    }
                }
                // The length of a code depends on the code.
                (b"Type0", Some(Object::Stream(_))) => return Err(Open),
                _ if !kind.is_ascii() => return Err(Open),
                _ => {}
            }
        }
        let edge = |key: &[u8]| match resolved(key) {
            Ok(Some(Object::Integer(code))) => u16::try_from(*code).ok().filter(|c| *c < 256),
            _ => None,
        };
        let likely = match (edge(b"FirstChar"), edge(b"LastChar")) {
            (Some(first), Some(last)) if !wide && first <= last => first..last + 1,
            _ => 0..0,
        };
        Ok(Self {
            entry: entry.clone(),
            wide,
            likely,
            questions: 0,
            stop: None,
            glyphs: Vec::new(),
            rest: Glyph::default(),
            text: String::new(),
            wanted: Vec::new(),
        })
    }

    fn glyph(&self, code: u16) -> Glyph {
        match self.glyphs.get(usize::from(code >> 8)) {
            Some(Some(block)) => block[usize::from(code & 255)],
            _ => self.rest,
        }
    }

    fn set(&mut self, code: u16, glyph: Glyph) {
        let block = usize::from(code >> 8);
        if self.glyphs.len() <= block {
            self.glyphs.resize_with(block + 1, || None);
        }
        let rest = self.rest;
        let block = self.glyphs[block].get_or_insert_with(|| Box::new([rest; 256]));
        block[usize::from(code & 255)] = glyph;
    }

    /// Once all codes are known, keep those that have something of their own.
    fn settle(&mut self) {
        let rest = self.glyph(u16::MAX);
        if rest.answer != Answer::Known || rest.len != 0 {
            return;
        }
        let plain = |g: &Glyph| g.answer == rest.answer && g.len == 0 && g.width == rest.width;
        for block in &mut self.glyphs {
            if block.as_ref().is_some_and(|codes| codes.iter().all(plain)) {
                *block = None;
            }
        }
        self.rest = rest;
    }

    /// The codes to ask for: those that are wanted, then those that will be.
    /// A font with many characters shows new ones on each page. It is asked
    /// for the neighbours first, and at last for all.
    fn codes(&mut self) -> Vec<u16> {
        let mut codes = std::mem::take(&mut self.wanted);
        let mut more: Vec<u16> = self.likely.clone().collect();
        if self.wide {
            let mut blocks: Vec<u16> = codes.iter().map(|code| code >> 8).collect();
            blocks.sort_unstable();
            blocks.dedup();
            if self.questions == LAST {
                blocks = (0..256).collect();
            }
            more = blocks
                .into_iter()
                .flat_map(|block| (0..256).map(move |low| block << 8 | low))
                .collect();
        }
        codes.extend(
            more.into_iter()
                .filter(|code| self.glyph(*code).answer == Answer::Unknown),
        );
        codes
    }
}

/// Objects that the library takes or not, whatever the page does with them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Space,
    State,
    Picture,
}

/// What the library has told about a document. An object is known by its
/// address, as the document does not change.
#[derive(Default)]
struct Known {
    fonts: Vec<Font>,
    places: HashMap<usize, usize>,
    takes: BTreeMap<(Kind, usize), bool>,
    repeated: usize,
}

/// The state of the text and the colours, as `q` saves it.
#[derive(Clone)]
struct State {
    ctm: Transform,
    tm: Transform,
    font: Option<usize>,
    size: f64,
    gap: f64,
    word: f64,
    scale: f64,
    lead: f64,
    rise: f64,
    /// Whether the colour is a pattern. It has a name then.
    pattern: [bool; 2],
}

/// Text in the order of its operators, with the line ends and spaces that
/// the library finds. It adds only the space where the pen goes back on a line:
/// the cells of a row that are drawn in any order do not grow together.
struct Output {
    text: String,
    flip: Transform,
    first: bool,
    /// Where the last glyph starts and ends.
    start: f64,
    end: f64,
    y: f64,
}

impl Output {
    fn new() -> Self {
        Self {
            text: String::new(),
            flip: Transform::identity(),
            first: false,
            start: 0.,
            end: 100_000.,
            y: 0.,
        }
    }

    /// Turn the page over, whose height is given.
    fn page(&mut self, area: [f64; 4]) {
        self.flip = Transform::row_major(1., 0., 0., -1., 0., area[3] - area[1]);
    }

    fn glyph(&mut self, trm: &Transform, width: f64, size: f64, text: &str) {
        let place = trm.post_transform(&self.flip);
        // The side of a square as large as the glyph.
        let side = ((size * trm.m11 + size * trm.m21) * (size * trm.m12 + size * trm.m22)).sqrt();
        let (x, y) = (place.m31, place.m32);
        if self.first {
            if (y - self.y).abs() > side * 1.5 {
                self.text.push('\n');
            }
            if x < self.end && (y - self.y).abs() > side * 0.5 {
                self.text.push('\n');
            }
            let level = (y - self.y).abs() <= side * 0.5;
            if x > self.end + side * 0.1 || level && x + (width + 0.1) * side < self.start {
                self.text.push(' ');
            }
        }
        self.text.push_str(text);
        self.first = false;
        self.y = y;
        self.start = x;
        self.end = x + width * side;
    }
}

impl OutputDev for Output {
    fn begin_page(
        &mut self,
        _: u32,
        area: &MediaBox,
        _: Option<(f64, f64, f64, f64)>,
    ) -> Result<(), OutputError> {
        self.page([area.llx, area.lly, area.urx, area.ury]);
        Ok(())
    }
    fn end_page(&mut self) -> Result<(), OutputError> {
        Ok(())
    }
    fn output_character(
        &mut self,
        trm: &Transform,
        width: f64,
        _: f64,
        size: f64,
        text: &str,
    ) -> Result<(), OutputError> {
        self.glyph(trm, width, size, text);
        Ok(())
    }
    fn begin_word(&mut self) -> Result<(), OutputError> {
        self.first = true;
        Ok(())
    }
    fn end_word(&mut self) -> Result<(), OutputError> {
        Ok(())
    }
    fn end_line(&mut self) -> Result<(), OutputError> {
        Ok(())
    }
}

/// The object behind a reference. The library fails without one.
fn deref<'a>(doc: &'a Document, object: &'a Object) -> Result<&'a Object, Stop> {
    match object {
        Object::Reference(id) => doc.get_object(*id).map_err(|_| Fails),
        _ => Ok(object),
    }
}

/// A member of a dictionary that has to be there: as it stands and resolved.
fn member<'a>(
    doc: &'a Document,
    from: &'a Dictionary,
    key: &[u8],
) -> Result<(&'a Object, &'a Object), Stop> {
    let entry = from.get(key).map_err(|_| Fails)?;
    Ok((entry, deref(doc, entry)?))
}

fn dictionary<'a>(
    doc: &'a Document,
    from: &'a Dictionary,
    key: &[u8],
) -> Result<&'a Dictionary, Stop> {
    member(doc, from, key)?.1.as_dict().map_err(|_| Fails)
}

fn address<T>(object: &T) -> usize {
    std::ptr::from_ref(object) as usize
}

/// The forms of a page and their bytes. The library reads a form each time
/// that it is drawn.
#[derive(Default)]
struct Forms {
    seen: HashSet<usize>,
    read: usize,
}

impl Forms {
    fn allow(&mut self, form: &Stream, size: usize, depth: usize, repeated: &mut usize) -> bool {
        // An empty one takes some time as well.
        let size = size + 64;
        self.read += size;
        let again = !self.seen.insert(address(form));
        if again {
            *repeated += size;
        }
        depth < MAX_DEPTH && self.read <= MAX_FORMS && !(again && *repeated > MAX_REPEATED)
    }
}

/// Whether a form is a picture. The library reads its data all the same.
fn picture(form: &Stream) -> bool {
    matches!(form.dict.get(b"Subtype"), Ok(Object::Name(kind)) if kind == b"Image")
}

struct Run<'a> {
    doc: &'a Document,
    known: &'a mut Known,
    /// The fonts of the page by their names. The library keeps the first font
    /// with a name for the whole page, also for its forms.
    names: HashMap<Vec<u8>, usize>,
    /// Questions which the library has to answer first.
    questions: BTreeMap<(Kind, usize), Object>,
    dry: bool,
    out: Output,
    forms: Forms,
}

impl<'a> Run<'a> {
    fn ask(&mut self, kind: Kind, entry: &Object, object: &Object) -> Result<(), Stop> {
        let key = (kind, address(object));
        match self.known.takes.get(&key) {
            Some(true) => {}
            Some(false) if kind == Kind::Picture => return Err(Open),
            Some(false) => return Err(Fails),
            None => {
                self.dry = true;
                self.questions.entry(key).or_insert_with(|| entry.clone());
            }
        }
        Ok(())
    }

    fn font(&mut self, name: &[u8], resources: &'a Dictionary) -> Result<usize, Stop> {
        let fonts = dictionary(self.doc, resources, b"Font")?;
        if let Some(index) = self.names.get(name) {
            return Ok(*index);
        }
        let (entry, object) = member(self.doc, fonts, name)?;
        let font = object.as_dict().map_err(|_| Fails)?;
        let index = match self.known.places.get(&address(font)) {
            Some(index) => *index,
            None => {
                self.known.fonts.push(Font::new(self.doc, entry, font)?);
                let index = self.known.fonts.len() - 1;
                self.known.places.insert(address(font), index);
                index
            }
        };
        let font = &self.known.fonts[index];
        if let Some(stop) = font.stop {
            return Err(stop);
        }
        self.dry |= font.questions == 0;
        self.names.insert(name.to_owned(), index);
        Ok(index)
    }

    /// Whether a colour space is a pattern.
    fn space(&mut self, name: &[u8], resources: &'a Dictionary) -> Result<bool, Stop> {
        match name {
            b"DeviceGray" | b"DeviceRGB" | b"DeviceCMYK" => return Ok(false),
            b"Pattern" => return Ok(true),
            _ => {}
        }
        let spaces = dictionary(self.doc, resources, b"ColorSpace")?;
        let (entry, space) = member(self.doc, spaces, name)?;
        self.ask(Kind::Space, entry, space)?;
        Ok(matches!(space, Object::Array(parts)
            if matches!(parts.first(), Some(Object::Name(kind)) if kind == b"Pattern")))
    }

    fn show(&mut self, state: &mut State, codes: &[u8]) -> Result<(), Stop> {
        let index = state.font.ok_or(Fails)?;
        let font = &mut self.known.fonts[index];
        self.out.first = true;
        let (wide, step) = (font.wide, 1 + usize::from(font.wide));
        for code in codes.chunks_exact(step) {
            let code = code
                .iter()
                .fold(0u16, |code, byte| code << 8 | u16::from(*byte));
            let glyph = font.glyph(code);
            match glyph.answer {
                Answer::Known => {}
                Answer::Fails => return Err(Fails),
                Answer::Asked => self.dry = true,
                Answer::Unknown => {
                    self.dry = true;
                    font.wanted.push(code);
                    let answer = Answer::Asked;
                    font.set(code, Glyph { answer, ..glyph });
                }
            }
            if self.dry {
                continue;
            }
            let own = Transform::row_major(state.scale, 0., 0., 1., 0., state.rise);
            let trm = own.post_transform(&state.tm.post_transform(&state.ctm));
            let text = &font.text[glyph.start as usize..][..usize::from(glyph.len)];
            self.out.glyph(&trm, glyph.width, state.size, text);
            let space = if code == 32 && !wide {
                state.gap + state.word
            } else {
                state.gap
            };
            state.advance(state.scale * (glyph.width * state.size + space));
        }
        if self.out.text.len() > MAX_TEXT {
            return Err(Fails);
        }
        Ok(())
    }

    fn form(&mut self, name: &[u8], resources: &'a Dictionary, depth: usize) -> Result<(), Stop> {
        let forms = dictionary(self.doc, resources, b"XObject")?;
        let (entry, object) = member(self.doc, forms, name)?;
        let form = object.as_stream().map_err(|_| Fails)?;
        let own = match form.dict.get(b"Resources") {
            Ok(entry) => deref(self.doc, entry)?.as_dict().ok(),
            Err(_) => None,
        };
        let mut large = Fails;
        if picture(form) {
            // The data of a photograph cannot be operators.
            let photograph = form.filters().is_ok_and(|f| f == [b"DCTDecode"]);
            if photograph && form.content.first() == Some(&0xff) {
                return Ok(());
            }
            // The library reads the data like those of a form. Plain samples
            // that begin with `w` or `c` fail there, as the operator has no
            // number, and the whole page with it. So they are read here too.
            large = Open;
            match self.ask(Kind::Picture, entry, object) {
                Err(Open) => {}
                answer => return answer,
            }
        }
        let data = within(form, MAX_FORMS as u64).ok_or(large)?;
        let repeated = &mut self.known.repeated;
        if !self.forms.allow(form, data.len(), depth, repeated) {
            return Err(large);
        }
        self.stream(&data, own.unwrap_or(resources), depth + 1)
    }

    fn stream(&mut self, data: &[u8], resources: &'a Dictionary, depth: usize) -> Result<(), Stop> {
        let mut state = State {
            ctm: Transform::identity(),
            tm: Transform::identity(),
            font: None,
            size: f64::NAN,
            gap: 0.,
            word: 0.,
            scale: 1.,
            lead: 0.,
            rise: 0.,
            pattern: [false; 2],
        };
        let mut saved = Vec::new();
        let mut line = Transform::identity();
        // Whether the path ends at a point, where a curve can begin.
        let mut point = false;
        let mut tokens = Tokens::new(data);
        while let Some(operator) = tokens.next()? {
            let operands = &tokens.operands;
            let number = |i: usize| match operands.get(i) {
                Some(Operand::Number(text)) => value(text),
                _ => Err(Fails),
            };
            let numeric = |n: usize| {
                let mut first = operands.iter().take(n);
                let fine = operands.len() >= n && first.all(|o| matches!(o, Operand::Number(_)));
                fine.then_some(()).ok_or(Fails)
            };
            let name = || match operands.first() {
                Some(Operand::Name(name)) => Ok(*name),
                _ => Err(Fails),
            };
            let matrix = || {
                if tokens.count != 6 {
                    return Err(Fails);
                }
                let [a, b, c, d, e, f] = [0, 1, 2, 3, 4, 5].map(number);
                Ok(Transform::row_major(a?, b?, c?, d?, e?, f?))
            };
            match operator {
                b"BT" | b"ET" => {
                    line = Transform::identity();
                    state.tm = line;
                }
                b"cm" => state.ctm = state.ctm.pre_transform(&matrix()?),
                b"CS" => state.pattern[0] = self.space(name()?, resources)?,
                b"cs" => state.pattern[1] = self.space(name()?, resources)?,
                b"SC" | b"SCN" if !state.pattern[0] && !tokens.numbers => return Err(Fails),
                b"sc" | b"scn" if !state.pattern[1] && !tokens.numbers => return Err(Fails),
                b"TJ" => {
                    let items = match operands.first().ok_or(Fails)? {
                        Operand::Array(range) => &tokens.items[range.clone()],
                        _ => &[],
                    };
                    for item in items {
                        match item {
                            Operand::Text(codes) => self.show(&mut state, codes)?,
                            Operand::Number(text) => {
                                let back = value(text)?;
                                state.advance(state.scale * ((0. - back / 1000.) * state.size));
                            }
                            _ => {}
                        }
                    }
                }
                b"Tj" => match operands.first() {
                    Some(Operand::Text(codes)) => self.show(&mut state, codes)?,
                    _ => return Err(Fails),
                },
                b"Tc" => state.gap = number(0)?,
                b"Tw" => state.word = number(0)?,
                b"Tz" => state.scale = number(0)? / 100.,
                b"TL" => state.lead = number(0)?,
                b"Ts" => state.rise = number(0)?,
                b"Tf" => {
                    state.font = Some(self.font(name()?, resources)?);
                    state.size = number(1)?;
                }
                b"Tm" => {
                    line = matrix()?;
                    state.tm = line;
                }
                b"Td" | b"TD" => {
                    if tokens.count != 2 {
                        return Err(Fails);
                    }
                    let (x, y) = (number(0)?, number(1)?);
                    if operator == b"TD" {
                        state.lead = -y;
                    }
                    line = line.pre_transform(&Transform::create_translation(x, y));
                    state.tm = line;
                }
                b"T*" => {
                    let down = Transform::create_translation(0., -state.lead);
                    line = line.pre_transform(&down);
                    state.tm = line;
                }
                b"q" if saved.len() == MAX_SAVED => return Err(Fails),
                b"q" => saved.push(state.clone()),
                b"Q" => state = saved.pop().unwrap_or(state),
                b"gs" => {
                    let states = dictionary(self.doc, resources, b"ExtGState")?;
                    let (entry, object) = member(self.doc, states, name()?)?;
                    object.as_dict().map_err(|_| Fails)?;
                    self.ask(Kind::State, entry, object)?;
                }
                b"w" => numeric(1)?,
                b"m" | b"l" => {
                    numeric(2)?;
                    point = true;
                }
                b"c" => {
                    numeric(6)?;
                    point = true;
                }
                b"v" | b"y" => {
                    if operator == b"v" && !point {
                        return Err(Fails);
                    }
                    numeric(4)?;
                    point = true;
                }
                b"re" => {
                    numeric(4)?;
                    point = false;
                }
                b"h" | b"S" | b"F" | b"f" | b"n" => point = false,
                b"Do" => self.form(name()?, resources, depth)?,
                _ => {}
            }
        }
        Ok(())
    }
}

impl State {
    fn advance(&mut self, x: f64) {
        let step = Transform::create_translation(x, 0.);
        self.tm = self.tm.pre_transform(&step);
    }
}

/// Whether the library comes to an end with a content. It follows forms into
/// forms without a limit.
fn ends(
    doc: &Document,
    data: &[u8],
    resources: &Dictionary,
    depth: usize,
    read: &mut Forms,
    repeated: &mut usize,
) -> bool {
    if memchr::memmem::find(data, b"Do").is_none() {
        return true;
    }
    let Ok(forms) = dictionary(doc, resources, b"XObject") else {
        return true;
    };
    let all = Content::decode(data).map_or(Vec::new(), |content| content.operations);
    all.iter().filter(|o| o.operator == "Do").all(|operation| {
        let name = operation.operands.first().and_then(|o| o.as_name().ok());
        let form = name.and_then(|name| member(doc, forms, name).ok());
        let Some(Ok(form)) = form.map(|(_, form)| form.as_stream()) else {
            return true;
        };
        let own = form.dict.get(b"Resources").ok();
        let own = own.and_then(|own| deref(doc, own).ok()?.as_dict().ok());
        // The data of a true picture soon end the page.
        let share = if picture(form) { 16 } else { 1 };
        let Some(data) = within(form, (share * MAX_FORMS) as u64) else {
            return false;
        };
        let size = data.len() / share;
        read.allow(form, size, depth, repeated)
            && ends(
                doc,
                &data,
                own.unwrap_or(resources),
                depth + 1,
                read,
                repeated,
            )
    })
}

/// A member that a page can have from the nodes above it.
fn inherited<'a, T>(
    doc: &'a Document,
    page: &'a Dictionary,
    key: &[u8],
    read: impl Fn(&'a Object) -> Result<Option<T>, Stop>,
) -> Result<Option<T>, Stop> {
    let mut node = page;
    for _ in 0..256 {
        if let Ok(entry) = node.get(key)
            && let Some(found) = read(deref(doc, entry)?)?
        {
            return Ok(Some(found));
        }
        let parent = node.get(b"Parent").and_then(Object::as_reference);
        match parent.and_then(|id| doc.get_dictionary(id)) {
            Ok(parent) => node = parent,
            Err(_) => return Ok(None),
        }
    }
    Err(Fails)
}

/// The numbers of a box. The library fails on anything else in it.
fn numbers(object: &Object) -> Result<Option<[f64; 4]>, Stop> {
    let Ok(members) = object.as_array() else {
        return Ok(None);
    };
    let read = |object: &Object| match object {
        Object::Integer(n) => Ok(*n as f64),
        Object::Real(n) => Ok(f64::from(*n)),
        _ => Err(Fails),
    };
    let all = members.iter().map(read).collect::<Result<Vec<_>, _>>()?;
    let corners = all.get(..4).ok_or(Fails)?;
    Ok(Some([corners[0], corners[1], corners[2], corners[3]]))
}

/// Notes what the library shows.
#[derive(Default)]
struct Recorder {
    words: usize,
    glyphs: Vec<(f64, Range<usize>)>,
    text: String,
}

impl OutputDev for Recorder {
    fn begin_page(
        &mut self,
        _: u32,
        _: &MediaBox,
        _: Option<(f64, f64, f64, f64)>,
    ) -> Result<(), OutputError> {
        Ok(())
    }
    fn end_page(&mut self) -> Result<(), OutputError> {
        Ok(())
    }
    fn output_character(
        &mut self,
        _: &Transform,
        width: f64,
        _: f64,
        _: f64,
        text: &str,
    ) -> Result<(), OutputError> {
        let start = self.text.len();
        self.text.push_str(text);
        self.glyphs.push((width, start..self.text.len()));
        Ok(())
    }
    fn begin_word(&mut self) -> Result<(), OutputError> {
        self.words += 1;
        Ok(())
    }
    fn end_word(&mut self) -> Result<(), OutputError> {
        Ok(())
    }
    fn end_line(&mut self) -> Result<(), OutputError> {
        Ok(())
    }
}

/// Match a Tf operand to a decoded dictionary key (§7.3.5).
fn font_name(name: &[u8]) -> Option<Cow<'_, [u8]>> {
    if !name.contains(&b'#') {
        return Some(Cow::Borrowed(name));
    }
    let mut decoded = Vec::with_capacity(name.len());
    let mut bytes = name.iter().copied();
    while let Some(byte) = bytes.next() {
        decoded.push(if byte == b'#' {
            let hi = char::from(bytes.next()?).to_digit(16)?;
            let lo = char::from(bytes.next()?).to_digit(16)?;
            (hi * 16 + lo) as u8
        } else {
            byte
        });
    }
    Some(Cow::Owned(decoded))
}

/// Where `[/ICCBased profile]` and `[/Separation name alternate tint]` name
/// the stream that the library unpacks.
const PROFILE: usize = 1;
const TINT: usize = 3;

/// The place and the stream of a colour space that the library unpacks.
fn unpacked(members: &[Object]) -> Option<(usize, ObjectId)> {
    let at = match members.first()? {
        Object::Name(kind) if kind == b"ICCBased" => PROFILE,
        Object::Name(kind) if kind == b"Separation" => TINT,
        _ => return None,
    };
    match members.get(at)? {
        Object::Reference(id) => Some((at, *id)),
        _ => None,
    }
}

/// The library builds the space of a `cs` or `CS` operator again at each one,
/// and on the way it unpacks the profile of an ICC-based space (§8.6.5.5) and
/// the tint transform of a spot colour (§8.6.6.4). Nothing it reads depends on
/// their bytes, whatever the keys of the stream, and a page that names a large
/// one tens of thousands of times kept it busy for hours. In the second
/// reader's copy, each such space names an added stream with nothing to
/// unpack instead: one empty stream for every profile, and for each tint
/// transform an empty copy with its keys, which the library reads to take or
/// refuse the function as before. The streams themselves stay whole for any
/// other use.
fn empty_spaces(doc: &mut Document) {
    let mut named = BTreeSet::new();
    let mut open: Vec<&Object> = doc.objects.values().collect();
    while let Some(object) = open.pop() {
        match object {
            Object::Array(members) => {
                if let Some((at, id)) = unpacked(members)
                    && matches!(doc.objects.get(&id), Some(Object::Stream(_)))
                {
                    named.insert((at, id));
                }
                open.extend(members);
            }
            Object::Dictionary(members) => open.extend(members.iter().map(|(_, value)| value)),
            Object::Stream(stream) => open.extend(stream.dict.iter().map(|(_, value)| value)),
            _ => {}
        }
    }
    if named.is_empty() {
        return;
    }
    let empty = doc.add_object(Stream::new(Dictionary::new(), Vec::new()));
    let mut instead = HashMap::new();
    for (at, id) in named {
        let keys = match doc.objects.get(&id) {
            Some(Object::Stream(tint)) if at == TINT => Some(tint.dict.clone()),
            _ => None,
        };
        let to = match keys {
            Some(keys) => {
                let mut copy = Stream::new(keys, Vec::new());
                copy.dict.remove(b"Filter");
                copy.dict.remove(b"DecodeParms");
                doc.add_object(copy)
            }
            None => empty,
        };
        instead.insert((at, id), to);
    }
    let mut open: Vec<&mut Object> = doc.objects.values_mut().collect();
    while let Some(object) = open.pop() {
        match object {
            Object::Array(members) => {
                if let Some(found) = unpacked(members)
                    && let Some(to) = instead.get(&found)
                {
                    members[found.0] = Object::Reference(*to);
                }
                open.extend(members.iter_mut());
            }
            Object::Dictionary(members) => open.extend(members.iter_mut().map(|(_, value)| value)),
            Object::Stream(stream) => open.extend(stream.dict.iter_mut().map(|(_, value)| value)),
            _ => {}
        }
    }
}

/// pdf-extract caches a font by name for an entire page, including its
/// forms. Give each form's local selections private names in the secondary
/// reader's copy (§7.8.3). This keeps both its full and its fast reading
/// scoped, without rewriting strings, marked content or inline images.
fn scope_form_fonts(doc: &mut Document) -> Option<()> {
    use super::pdf_actual::{Lexer, Token};

    // A name bound to only one object needs no rewriting. Keep this
    // pass over the dictionaries cheap, even if many pages share one.
    let mut names = HashMap::new();
    let mut seen = HashSet::new();
    let mut forms = Vec::new();
    for (&id, object) in &doc.objects {
        let dict = match object {
            Object::Dictionary(dict) => dict,
            Object::Stream(stream) if matches!(stream.dict.get(b"Subtype"), Ok(Object::Name(s)) if s == b"Form") =>
            {
                forms.push(id);
                &stream.dict
            }
            _ => continue,
        };
        if let Ok(resources) = dictionary(doc, dict, b"Resources")
            && let Ok(fonts) = dictionary(doc, resources, b"Font")
            && seen.insert(address(fonts))
        {
            for (name, entry) in fonts.iter() {
                let object = address(deref(doc, entry).unwrap_or(entry));
                let first = names.entry(name.clone()).or_insert(Some(object));
                if *first != Some(object) {
                    *first = None;
                }
            }
        }
    }
    let mut next = 0usize;
    let mut left = MAX_FORMS;
    for id in forms {
        let form = doc.get_object(id).ok()?.as_stream().ok()?;
        let Ok(resources) = dictionary(doc, &form.dict, b"Resources") else {
            continue;
        };
        let Ok(fonts) = dictionary(doc, resources, b"Font") else {
            continue;
        };
        if !fonts.iter().any(|(name, _)| names.get(name) == Some(&None)) {
            continue;
        }
        let data = within(form, left as u64)?;
        left -= data.len();
        let mut lexer = Lexer { data: &data, at: 0 };
        let mut selected = None;
        let mut aliases = HashMap::new();
        let mut out = Vec::new();
        let mut start = 0;
        while let Some(token) = lexer.next() {
            match token {
                Token::Name(name) => selected = Some((name, lexer.at)),
                Token::Number(_) => {}
                Token::Operator(b"Tf") => {
                    let Some((name, end)) = selected.take() else {
                        continue;
                    };
                    let raw_start = end - name.len();
                    let key = font_name(name)?;
                    if names.get(key.as_ref()) != Some(&None) {
                        continue;
                    }
                    let Ok(entry) = fonts.get(key.as_ref()) else {
                        continue;
                    };
                    let alias = aliases.entry(key).or_insert_with(|| {
                        loop {
                            next += 1;
                            let name = format!("FormFont{next}").into_bytes();
                            if !names.contains_key(&name) {
                                break (name, entry.clone());
                            }
                        }
                    });
                    out.extend_from_slice(&data[start..raw_start]);
                    out.extend_from_slice(&alias.0);
                    start = end;
                }
                _ => selected = None,
            }
        }
        if aliases.is_empty() {
            continue;
        }
        out.extend_from_slice(&data[start..]);
        // Keep the original entries for nested forms without /Resources.
        let mut local = fonts.clone();
        for (alias, font) in aliases.into_values() {
            local.set(alias, font);
        }
        let mut resources = resources.clone();
        resources.set("Font", local);
        let form = doc.get_object_mut(id).ok()?.as_stream_mut().ok()?;
        form.dict.set("Resources", resources);
        form.set_plain_content(out);
    }
    Some(())
}

/// The streams of a font that the library unpacks whole when it builds the
/// font: its program, and its maps of codes (§9.7.5) and to Unicode (§9.10.3).
const FONT_STREAMS: [&[u8]; 5] = [
    b"FontFile",
    b"FontFile2",
    b"FontFile3",
    b"Encoding",
    b"ToUnicode",
];
/// No font has more glyphs than 65,536, the most that its program can number.
const MAX_CODES: u64 = 1 << 20;
/// A map without codes. The library reads no map without a word.
const NO_CODES: &[u8] = b"begincmap endcmap";

/// The library unpacks the streams of a font whole, and it lists each code
/// of a range of a map by itself. In its copy, a font stream that unpacks to
/// more than the main reader unpacks of a stream is empty, and so is a map
/// whose ranges hold more codes than any font can have: a map without codes.
fn empty_fonts(doc: &mut Document) {
    let mut named = BTreeSet::new();
    let mut open: Vec<&Object> = doc.objects.values().collect();
    while let Some(object) = open.pop() {
        let members = match object {
            Object::Array(members) => {
                open.extend(members);
                continue;
            }
            Object::Dictionary(members) => members,
            Object::Stream(stream) => &stream.dict,
            _ => continue,
        };
        for (key, value) in members.iter() {
            if let Object::Reference(id) = value
                && let Some(at) = FONT_STREAMS.iter().position(|name| *name == key.as_slice())
                && matches!(doc.objects.get(id), Some(Object::Stream(_)))
            {
                named.insert((*id, at >= 3));
            }
            open.push(value);
        }
    }
    for (id, map) in named {
        let Some(Object::Stream(stream)) = doc.objects.get_mut(&id) else {
            continue;
        };
        // A program only has to fit, and most are known to without unpacking.
        let held = if map {
            within(stream, MAX_STREAM).is_some_and(|data| codes(&data) <= MAX_CODES)
        } else {
            unpacks_within(stream, MAX_STREAM)
        };
        if !held {
            let empty = if map { NO_CODES.to_vec() } else { Vec::new() };
            stream.set_plain_content(empty);
        }
    }
}

/// Widths that are written out for the glyphs of ranges, in all fonts.
const MAX_WIDTHS: usize = 1 << 18;

/// The library skips the widths that a composite font gives for a range of
/// glyphs, as `first last width` (§9.7.4.3), and takes each of them for as
/// wide as the default, mostly a whole em. Its pen runs ahead of the page
/// then: what stands apart is glued, and what follows seems to go back. In its
/// copy, such a range has a width for each glyph.
fn list_widths(doc: &mut Document) {
    let mut left = MAX_WIDTHS;
    let mut shared = BTreeSet::new();
    for object in doc.objects.values_mut() {
        if let Object::Dictionary(font) = object
            && matches!(font.get(b"Subtype"), Ok(Object::Name(kind)) if kind.starts_with(b"CIDFontType"))
        {
            match font.get_mut(b"W") {
                Ok(Object::Array(widths)) => list(widths, &mut left),
                Ok(Object::Reference(id)) => {
                    shared.insert(*id);
                }
                _ => {}
            }
        }
    }
    for id in shared {
        if let Some(Object::Array(widths)) = doc.objects.get_mut(&id) {
            list(widths, &mut left);
        }
    }
}

/// The widths of a font without ranges, as far as they are well formed.
fn list(widths: &mut Vec<Object>, left: &mut usize) {
    use Object::{Array, Integer, Real};
    let mut out = Vec::with_capacity(widths.len());
    let mut rest = &widths[..];
    loop {
        rest = match rest {
            [first, own @ Array(_), more @ ..] => {
                out.extend([first.clone(), own.clone()]);
                more
            }
            [
                Integer(first),
                Integer(last),
                width @ (Integer(_) | Real(_)),
                more @ ..,
            ] => {
                let count = last.saturating_sub(*first).saturating_add(1);
                let Some(count) = usize::try_from(count).ok().filter(|n| n <= left) else {
                    break;
                };
                *left -= count;
                out.extend([Integer(*first), vec![width.clone(); count].into()]);
                more
            }
            _ => break,
        };
    }
    out.extend_from_slice(rest);
    *widths = out;
}

/// The codes in the ranges of a map, as the library reads them: each range
/// from its first code to its last, of the last four bytes of each.
fn codes(map: &[u8]) -> u64 {
    let mut total = 0u64;
    let mut rest = map;
    while let Some(at) = memchr::memmem::find(rest, b"beginbfrange") {
        rest = &rest[at + b"beginbfrange".len()..];
        let end = memchr::memmem::find(rest, b"endbfrange").unwrap_or(rest.len());
        let (mut at, mut values) = (0, Vec::new());
        let section = &rest[..end];
        // The first, the last and what they map to: a string or a list.
        while let Some(&byte) = section.get(at) {
            match byte {
                b'<' => {
                    let close = section[at..].iter().position(|&b| b == b'>');
                    let close = close.map_or(section.len(), |close| at + close);
                    let digits: Vec<u8> = section[at + 1..close]
                        .iter()
                        .filter_map(|&b| (b as char).to_digit(16).map(|d| d as u8))
                        .collect();
                    let bytes = digits
                        .chunks(2)
                        .map(|pair| (pair[0] << 4) | pair.get(1).copied().unwrap_or(0));
                    values.push(Some(
                        bytes.fold(0u32, |code, byte| (code << 8) | u32::from(byte)),
                    ));
                    at = close + 1;
                }
                b'[' => {
                    let close = section[at..].iter().position(|&b| b == b']');
                    at = close.map_or(section.len(), |close| at + close + 1);
                    values.push(None);
                }
                _ => at += 1,
            }
        }
        for range in values.chunks(3) {
            if let [Some(first), Some(last), ..] = *range
                && last >= first
            {
                total = total.saturating_add(u64::from(last - first) + 1);
            }
        }
        rest = &rest[end..];
    }
    total
}

/// The library looks up what a page inherits from parent to parent, without
/// end where the parents come round. In its copy, a page whose parents do not
/// end within 256 has what it found of them as its own and no parent.
fn end_parents(doc: &mut Document, pages: &[ObjectId]) {
    for &page in pages {
        let Ok(mut node) = doc.get_dictionary(page) else {
            continue;
        };
        let mut found: Vec<(&[u8], Object)> = Vec::new();
        let mut ends = false;
        for _ in 0..256 {
            for key in [b"Resources".as_slice(), b"MediaBox"] {
                if let Ok(value) = node.get(key)
                    && !found.iter().any(|(seen, _)| *seen == key)
                {
                    found.push((key, value.clone()));
                }
            }
            let parent = node.get(b"Parent").and_then(Object::as_reference);
            match parent.and_then(|id| doc.get_dictionary(id)) {
                Ok(parent) => node = parent,
                Err(_) => {
                    ends = true;
                    break;
                }
            }
        }
        if ends {
            continue;
        }
        if let Ok(own) = doc.get_dictionary_mut(page) {
            for (key, value) in found {
                if !own.has(key) {
                    own.set(key, value);
                }
            }
            own.remove(b"Parent");
        }
    }
}

/// A document for the second reader.
pub struct Reader {
    doc: Document,
    pages: Vec<ObjectId>,
    /// The library walks through all pages to find one. So the document has a
    /// second page tree, with the page that is read and no other.
    tree: ObjectId,
    /// The page for questions, and its content.
    page: ObjectId,
    content: ObjectId,
    known: Known,
}

impl Reader {
    #[cfg(test)]
    pub fn new(bytes: &[u8]) -> Option<Self> {
        Self::of(Document::load_mem(bytes).ok()?)
    }

    pub fn of(mut doc: Document) -> Option<Self> {
        if doc.is_encrypted() {
            return None;
        }
        empty_spaces(&mut doc);
        empty_fonts(&mut doc);
        list_widths(&mut doc);
        scope_form_fonts(&mut doc)?;
        let pages: Vec<ObjectId> = doc.get_pages().into_values().collect();
        end_parents(&mut doc, &pages);
        let last = doc.objects.keys().next_back()?.0.max(doc.max_id);
        last.checked_add(4)?;
        doc.max_id = last;
        // All are in place before an object is known by its address.
        let content = doc.add_object(Object::Null);
        let page = doc.add_object(Object::Null);
        let tree = doc.add_object(Object::Null);
        let root = doc.add_object(Dictionary::from_iter([
            ("Type", Object::from("Catalog")),
            ("Pages", tree.into()),
        ]));
        doc.trailer.set("Root", root);
        Some(Self {
            doc,
            pages,
            tree,
            page,
            content,
            known: Known::default(),
        })
    }

    /// Whether the library comes to an end with a page.
    fn ends(&mut self, page: ObjectId) -> bool {
        let doc = &self.doc;
        let Ok(node) = doc.get_dictionary(page) else {
            return false;
        };
        let resources = inherited(doc, node, b"Resources", |object| Ok(object.as_dict().ok()));
        let (Ok(Some(resources)), Ok(data)) = (resources, doc.get_page_content(page)) else {
            return true;
        };
        let repeated = &mut self.known.repeated;
        ends(doc, &data, resources, 0, &mut Forms::default(), repeated)
    }

    /// Put one page into the tree and let the library read it.
    fn library(&mut self, page: ObjectId, out: &mut dyn OutputDev) -> bool {
        let tree = Dictionary::from_iter([
            ("Type", Object::from("Pages")),
            ("Kids", vec![Object::from(page)].into()),
            ("Count", 1.into()),
        ]);
        self.doc.objects.insert(self.tree, tree.into());
        quietly(|| output_doc_page(&self.doc, out, 1).is_ok()).unwrap_or(false)
    }

    /// Whether the data of a picture begin with no operator, as they nearly
    /// always do. The library stops there and does nothing. None when they
    /// unpack to more than a page may read.
    fn blank(&self, entry: &Object) -> Option<bool> {
        let Ok(picture) = deref(&self.doc, entry).and_then(|o| o.as_stream().map_err(|_| Fails))
        else {
            return Some(false);
        };
        let data = within(picture, 16 * MAX_FORMS as u64)?;
        Some(matches!(Content::decode(&data), Ok(content) if content.operations.is_empty()))
    }

    /// What the library makes of a content with one named object.
    fn ask(&mut self, kind: &str, entry: Object, content: Vec<u8>) -> (Recorder, bool) {
        let named = Dictionary::from_iter([("X", entry)]);
        let page = Dictionary::from_iter([
            ("Type", Object::from("Page")),
            (
                "MediaBox",
                vec![0.into(), 0.into(), 1.into(), 1.into()].into(),
            ),
            (
                "Resources",
                Dictionary::from_iter([(kind, Object::from(named))]).into(),
            ),
            ("Contents", self.content.into()),
        ]);
        let content = Stream::new(Dictionary::new(), content);
        self.doc.objects.insert(self.content, content.into());
        self.doc.objects.insert(self.page, page.into());
        let mut seen = Recorder::default();
        let fine = self.ends(self.page) && self.library(self.page, &mut seen);
        (seen, fine)
    }

    fn ask_font(&mut self, index: usize) {
        let font = &mut self.known.fonts[index];
        let (codes, entry) = (font.codes(), font.entry.clone());
        // The empty string is shown by every font that the library can build.
        let mut content = b"BT /X 1 Tf ()Tj(".to_vec();
        for code in &codes {
            let bytes = code.to_be_bytes();
            for byte in &bytes[usize::from(!font.wide)..] {
                match byte {
                    b'(' | b')' | b'\\' | b'\r' | b'\n' => {
                        content.extend(format!("\\{byte:03o}").bytes());
                    }
                    _ => content.push(*byte),
                }
            }
        }
        content.extend(b")Tj ET");
        let (seen, fine) = self.ask("Font", entry, content);
        let font = &mut self.known.fonts[index];
        font.questions += 1;
        if seen.words == 0 {
            font.stop = Some(Fails);
        } else if fine != (seen.glyphs.len() == codes.len()) {
            // The codes are not those that were meant.
            font.stop = Some(Open);
        }
        let start = font.text.len();
        font.text.push_str(&seen.text);
        for (code, (width, text)) in codes.iter().zip(&seen.glyphs) {
            let place = u32::try_from(start + text.start);
            let (Ok(start), Ok(len)) = (place, u16::try_from(text.len())) else {
                font.stop = Some(Open);
                return;
            };
            let glyph = Glyph {
                width: *width,
                start,
                len,
                answer: Answer::Known,
            };
            font.set(*code, glyph);
        }
        if !fine && let Some(code) = codes.get(seen.glyphs.len()) {
            let answer = Answer::Fails;
            font.set(
                *code,
                Glyph {
                    answer,
                    ..Glyph::default()
                },
            );
        }
        // Those behind it were not shown.
        for code in codes.iter().skip(seen.glyphs.len() + 1) {
            font.set(*code, Glyph::default());
        }
        if font.wide && font.questions > LAST {
            font.settle();
        }
    }

    /// The text of a page, as the library would write it.
    fn quick(&mut self, page: ObjectId) -> Result<String, Stop> {
        // At first without the answers, to collect the questions.
        for _ in 0..3 {
            let doc = &self.doc;
            let node = doc.get_object(page).map_err(|_| Fails)?;
            let node = node.as_dict().map_err(|_| Fails)?;
            let empty = Dictionary::new();
            let resources = inherited(doc, node, b"Resources", |object| Ok(object.as_dict().ok()))?;
            let area = inherited(doc, node, b"MediaBox", numbers)?.ok_or(Fails)?;
            if let Ok(art) = node.get(b"ArtBox") {
                numbers(deref(doc, art)?)?;
            }
            let data = doc.get_page_content(page).map_err(|_| Fails)?;
            let mut out = Output::new();
            out.page(area);
            let mut run = Run {
                doc,
                known: &mut self.known,
                names: HashMap::new(),
                questions: BTreeMap::new(),
                dry: false,
                out,
                forms: Forms::default(),
            };
            let done = run.stream(&data, resources.unwrap_or(&empty), 0);
            let (dry, questions, text) = (run.dry, run.questions, run.out.text);
            let mut fonts: Vec<usize> = run.names.into_values().collect();
            done?;
            if !dry {
                return Ok(text);
            }
            for (key, entry) in questions {
                let (group, content) = match key.0 {
                    Kind::Space => ("ColorSpace", "/X cs"),
                    Kind::State => ("ExtGState", "/X gs"),
                    Kind::Picture => ("XObject", "/X Do"),
                };
                let blank = (key.0 == Kind::Picture).then(|| self.blank(&entry));
                let takes = match blank {
                    Some(Some(true)) => true,
                    // The library would unpack it whole.
                    Some(None) => false,
                    _ => {
                        let (seen, fine) = self.ask(group, entry, content.into());
                        fine && seen.words == 0
                    }
                };
                self.known.takes.insert(key, takes);
            }
            fonts.sort_unstable();
            fonts.dedup();
            for index in fonts {
                let font = &self.known.fonts[index];
                if font.questions == 0 || !font.wanted.is_empty() {
                    self.ask_font(index);
                }
            }
        }
        Err(Open)
    }

    /// The text of a page, and whether the library itself has read it.
    pub fn read(&mut self, index: usize) -> Option<(String, bool)> {
        let page = *self.pages.get(index)?;
        let quick = catch_unwind(AssertUnwindSafe(|| self.quick(page)));
        match quick.unwrap_or(Err(Fails)) {
            Ok(text) => Some((text, false)),
            Err(Fails) => None,
            Err(Open) if !self.ends(page) => None,
            Err(Open) => self.whole(index).map(|text| (text, true)),
        }
    }

    /// The text of a page from the library itself.
    pub fn whole(&mut self, index: usize) -> Option<String> {
        let page = *self.pages.get(index)?;
        let mut out = Output::new();
        let fine = self.library(page, &mut out);
        (fine && out.text.len() <= MAX_TEXT).then_some(out.text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dictionary<const N: usize>(members: [(&str, Object); N]) -> Object {
        Dictionary::from_iter(members).into()
    }

    fn name(text: &str) -> Object {
        Object::from(text)
    }

    fn stream(members: &[(&str, Object)], data: &[u8]) -> Object {
        Stream::new(Dictionary::from_iter(members.iter().cloned()), data.into()).into()
    }

    /// Fonts, colour spaces, states and forms, good and bad ones.
    fn resources(doc: &mut Document) -> Object {
        let map = |pairs: &str| {
            format!(
                "/CIDInit /ProcSet findresource begin 12 dict begin begincmap\n\
                 1 begincodespacerange <00> <FF> endcodespacerange\n{pairs}\n\
                 endcmap CMapName currentdict /CMap defineresource pop end end"
            )
        };
        let some = doc.add_object(stream(
            &[],
            map("3 beginbfchar <41> <0391> <42> <00660066> <20> <0020> endbfchar").as_bytes(),
        ));
        let wide = map("1 beginbfrange <0000> <0300> <4E00> endbfrange")
            .replace("<00> <FF>", "<0000> <FFFF>");
        let wide = doc.add_object(stream(&[], wide.as_bytes()));
        let widths =
            |n: i64| Object::from((0..n).map(|i| (300 + i * 7).into()).collect::<Vec<_>>());
        let described = doc.add_object(dictionary([("Type", name("FontDescriptor"))]));
        let cid = doc.add_object(dictionary([
            ("Type", name("Font")),
            ("Subtype", name("CIDFontType2")),
            ("BaseFont", name("Wide")),
            ("FontDescriptor", described.into()),
            ("DW", 900.into()),
            (
                "W",
                vec![1.into(), widths(40), 41.into(), 60.into(), 250.into()].into(),
            ),
        ]));
        let type0 = |encoding: Object| {
            dictionary([
                ("Type", name("Font")),
                ("Subtype", name("Type0")),
                ("BaseFont", name("Wide")),
                ("Encoding", encoding),
                ("DescendantFonts", vec![cid.into()].into()),
                ("ToUnicode", wide.into()),
            ])
        };
        let simple = |kind: &str, more: Vec<(&str, Object)>| {
            let mut font = Dictionary::from_iter([
                ("Type", name("Font")),
                ("Subtype", name(kind)),
                ("BaseFont", name("Some")),
                ("FirstChar", 32.into()),
                ("LastChar", 126.into()),
                ("Widths", widths(95)),
            ]);
            font.extend(&Dictionary::from_iter(more));
            Object::from(font)
        };
        let named = dictionary([(
            "Differences",
            vec![65.into(), name("eacute"), name("nothing"), name("B")].into(),
        )]);
        let own = stream(&[], b"1 begincodespacerange <00> <FF> endcodespacerange");
        let own = doc.add_object(own);
        let fonts = [
            dictionary([
                ("Type", name("Font")),
                ("Subtype", name("Type1")),
                ("BaseFont", name("Helvetica")),
            ]),
            simple("TrueType", vec![("Encoding", name("WinAnsiEncoding"))]),
            simple(
                "TrueType",
                vec![
                    ("Encoding", name("MacRomanEncoding")),
                    ("ToUnicode", some.into()),
                ],
            ),
            type0(name("Identity-H")),
            simple("Type3", vec![("Encoding", named)]),
            // Codes without a character, and fonts that cannot be built.
            simple("Type1", vec![("ToUnicode", some.into())]),
            type0(name("UniJIS-UTF16-H")),
            simple("Type3", vec![]),
            // Codes of any length.
            type0(own.into()),
        ];
        let mut by_name = Dictionary::new();
        for (i, font) in fonts.into_iter().enumerate() {
            // Also one that stands in the resources themselves.
            let entry = if i == 1 {
                font
            } else {
                doc.add_object(font).into()
            };
            by_name.set(format!("F{i}"), entry);
        }
        let profile = doc.add_object(stream(&[("N", 3.into())], b"profile"));
        let spaces = dictionary([
            ("C0", vec![name("ICCBased"), profile.into()].into()),
            ("C1", vec![name("Pattern"), name("DeviceRGB")].into()),
            ("C2", vec![name("Lab")].into()),
            ("C3", name("DeviceRGB")),
        ]);
        let states = dictionary([
            (
                "G0",
                dictionary([("Type", name("ExtGState")), ("CA", 1.into())]),
            ),
            ("G1", dictionary([("SMask", name("None"))])),
            ("G2", dictionary([("SMask", 5.into())])),
        ]);
        let image = |data: &[u8], filter: &str| {
            stream(
                &[("Subtype", name("Image")), ("Filter", name(filter))],
                data,
            )
        };
        let nested = dictionary([
            (
                "Font",
                dictionary([("F0", by_name.get(b"F2").unwrap().clone())]),
            ),
            ("XObject", dictionary([("X1", Object::Null)])),
        ]);
        let forms = [
            stream(
                &[("Subtype", name("Form")), ("Resources", nested)],
                b"BT /F0 9 Tf 1 0 0 1 80 90 Tm (form AB) Tj ET",
            ),
            stream(
                &[("Subtype", name("Form"))],
                b"q BT /F1 7 Tf 5 5 Td (inner) Tj ET Q /X0 Do",
            ),
            image(b"\xff\xd8\xff\xe0 1 w", "DCTDecode"),
            image(b"\x80\x80\x80", "CCITTFaxDecode"),
            // Data that looks like an operator without its operand.
            image(b"w \x80\x80", "CCITTFaxDecode"),
        ];
        let mut objects = Dictionary::new();
        for (i, form) in forms.into_iter().enumerate() {
            objects.set(format!("X{i}"), doc.add_object(form));
        }
        dictionary([
            ("Font", by_name.into()),
            ("ColorSpace", spaces),
            ("ExtGState", states),
            ("XObject", objects.into()),
        ])
    }

    fn document(contents: &[Vec<u8>], resources: fn(&mut Document) -> Object) -> Reader {
        Reader::new(&bytes(contents, resources)).unwrap()
    }

    fn bytes(contents: &[Vec<u8>], resources: fn(&mut Document) -> Object) -> Vec<u8> {
        let mut doc = Document::with_version("1.5");
        let tree = doc.new_object_id();
        let resources = resources(&mut doc);
        let kids: Vec<Object> = contents
            .iter()
            .map(|content| {
                let content = doc.add_object(stream(&[], content));
                doc.add_object(dictionary([
                    ("Type", name("Page")),
                    ("Parent", tree.into()),
                    ("Contents", content.into()),
                ]))
                .into()
            })
            .collect();
        let area = vec![0.into(), 0.into(), 612.into(), 792.into()];
        let node = dictionary([
            ("Type", name("Pages")),
            ("Count", (kids.len() as i64).into()),
            ("Kids", kids.into()),
            ("Resources", resources),
            ("MediaBox", area.into()),
        ]);
        doc.objects.insert(tree, node);
        let root = doc.add_object(dictionary([
            ("Type", name("Catalog")),
            ("Pages", tree.into()),
        ]));
        doc.trailer.set("Root", root);
        let mut bytes = Vec::new();
        doc.save_to(&mut bytes).unwrap();
        bytes
    }

    /// The reading here and the one of the library.
    fn both(reader: &mut Reader, index: usize) -> (Result<String, Stop>, Option<String>) {
        let page = reader.pages[index];
        (reader.quick(page), reader.whole(index))
    }

    /// The resources above with pictures whose samples look like operators.
    fn samples(doc: &mut Document) -> Object {
        let mut seed = 11u64;
        let mut random = |count: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 8) as usize % count
        };
        let likely =
            b"wmlcvyhqQSfFnsbBWJjMidGgKkTDEAaz012345.+-/()<>[]{}%'\"* \n\r\t\0\x0c\x80\xff";
        let operators = [
            "w", "m", "l", "c", "v", "y", "re", "cm", "h", "S", "f", "n", "W", "q", "Q", "BT",
            "ET", "Tm", "Td", "TD", "T*", "Tf", "Tj", "TJ", "Tc", "Tw", "Tz", "TL", "Ts", "cs",
            "CS", "sc", "SCN", "gs", "Do", "BDC", "EMC", "xyz",
        ];
        let mut pictures = Dictionary::new();
        for i in 0..SAMPLES {
            let data: Vec<u8> = match i {
                0 => b"w<\0\0y=\0\0\0\0\0\0".to_vec(),
                1 => b"c+\0\0d,\0\0".to_vec(),
                2 => b"m\x1f\0\x02k\x1f\0\x02".to_vec(),
                3 => b"BT /F0 12 Tf 1 0 0 1 72 600 Tm (samples) Tj ET".to_vec(),
                _ => {
                    let numbers = "3 ".repeat([0, 0, 1, 2, 4, 6][random(6)]);
                    let mut data = numbers + operators[random(operators.len())];
                    data.push([' ', '<', '\0', '9', '/', '\n'][random(6)]);
                    let more = (0..random(9)).map(|_| likely[random(likely.len())]);
                    data.bytes().chain(more).collect()
                }
            };
            let picture = stream(&[("Subtype", name("Image"))], &data);
            pictures.set(format!("P{i}"), doc.add_object(picture));
        }
        let mut all = resources(doc);
        all.as_dict_mut().unwrap().set("XObject", pictures);
        all
    }

    const SAMPLES: usize = 400;

    #[test]
    fn samples_of_pictures_read_like_the_library_reads_them() {
        let line = "BT /F0 9 Tf 1 0 0 1 72 700 Tm (before) Tj 0 -20 Td (after) Tj ET";
        let (before, after) = line.split_at(line.find("0 -20").unwrap());
        let contents: Vec<Vec<u8>> = (0..SAMPLES)
            .map(|i| format!("{before} /P{i} Do {after}").into_bytes())
            .collect();
        let mut reader = document(&contents, samples);
        let (mut same, mut failed, mut open) = (0, 0, 0);
        for i in 0..SAMPLES {
            let (here, library) = both(&mut reader, i);
            match here {
                Ok(text) => {
                    assert_eq!(Some(text), library, "picture {i}");
                    same += 1;
                }
                Err(Fails) => {
                    assert_eq!(None, library, "picture {i}");
                    failed += 1;
                }
                Err(Open) => open += 1,
            }
            // No page is given to the library for samples that end it.
            assert!(i > 2 || failed == i + 1, "picture {i}");
        }
        assert!(
            same > 100 && failed > 100 && open < 40,
            "{same} {failed} {open}"
        );
    }

    /// Forms and a picture that draw themselves or each other without an end,
    /// and forms that draw the next one so often that nobody can wait for it.
    fn endless(doc: &mut Document) -> Object {
        let ids: Vec<ObjectId> = (0..14).map(|_| doc.new_object_id()).collect();
        let next = [1, 0, 2, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 13];
        let mut all = Dictionary::new();
        for (i, (id, next)) in ids.iter().zip(next).enumerate() {
            let data = match i {
                0..=2 => b"q /X Do Q".to_vec(),
                13 => b"q Q".to_vec(),
                _ => [b"/X Do ".repeat(12), vec![b' '; 100_000]].concat(),
            };
            let forms = dictionary([("X", ids[next].into())]);
            let members = [
                ("Subtype", name(if i == 2 { "Image" } else { "Form" })),
                ("Resources", dictionary([("XObject", forms)])),
            ];
            doc.objects.insert(*id, stream(&members, &data));
            all.set(format!("X{i}"), *id);
        }
        dictionary([("XObject", all.into())])
    }

    /// A stream of 4 MiB that compresses to a few kB.
    fn big(doc: &mut Document, members: &[(&str, Object)], fill: &[u8]) -> ObjectId {
        let members = Dictionary::from_iter(members.iter().cloned());
        let mut stream = Stream::new(members, fill.repeat((4 << 20) / fill.len()));
        stream.compress().unwrap();
        doc.add_object(stream)
    }

    /// Spaces that name large streams: ICC profiles with and without the keys
    /// of one, a form that a damaged file names as a profile, and spot colours
    /// with a sampled and a PostScript tint transform.
    fn spaces(doc: &mut Document) -> Object {
        let n = || ("N", Object::from(3));
        let plain = big(doc, &[n()], b"\0");
        let typed = big(doc, &[n(), ("Type", name("ICCProfile"))], b"\0");
        let subtyped = big(doc, &[n(), ("Subtype", name("ICC"))], b"\0");
        let bare = big(doc, &[], b"\0");
        let form = big(doc, &[n(), ("Subtype", name("Form"))], b" ");
        let numbers = |values: &[i64]| {
            Object::from(values.iter().map(|&v| v.into()).collect::<Vec<Object>>())
        };
        let function = |kind: i64| {
            vec![
                ("FunctionType", kind.into()),
                ("Domain", numbers(&[0, 1])),
                ("Range", numbers(&[0, 1, 0, 1, 0, 1])),
            ]
        };
        let sampled = [
            function(0),
            vec![("Size", numbers(&[1024])), ("BitsPerSample", 8.into())],
        ]
        .concat();
        let sampled = big(doc, &sampled, b"\0");
        let program = big(doc, &function(4), b"{ dup dup } ");
        let based = |id: ObjectId| Object::from(vec![name("ICCBased"), id.into()]);
        let spot = |alternate: Object, tint: Object| {
            Object::from(vec![name("Separation"), name("Spot"), alternate, tint])
        };
        let interpolated = dictionary([("FunctionType", 2.into()), ("N", 1.into())]);
        let spaces = dictionary([
            ("C0", based(plain)),
            ("C1", based(typed)),
            ("C2", based(subtyped)),
            ("C3", based(bare)),
            ("C4", based(form)),
            ("C5", spot(based(plain), interpolated)),
            ("C6", spot(name("DeviceRGB"), sampled.into())),
            ("C7", spot(name("DeviceRGB"), program.into())),
        ]);
        let font = dictionary([
            ("Type", name("Font")),
            ("Subtype", name("Type1")),
            ("BaseFont", name("Helvetica")),
        ]);
        dictionary([("Font", dictionary([("F0", font)])), ("ColorSpace", spaces)])
    }

    #[test]
    fn colour_spaces_unpack_no_stream_at_each_operator() {
        let text = b"BT /F0 12 Tf 72 700 Td (Shades of grey) Tj ET ".to_vec();
        let named = b"/C0 cs /C1 CS /C2 cs /C3 CS /C4 cs /C5 CS /C6 cs /C7 CS ".repeat(2048);
        let pdf = bytes(&[[text.clone(), named].concat(), text], spaces);
        // Seven of the eight spaces would unpack 4 MiB at each of the 16,384
        // operators: 56 GiB, minutes of work.
        let (sent, got) = std::sync::mpsc::channel();
        let copy = pdf.clone();
        std::thread::spawn(move || {
            let mut reader = Reader::new(&copy).unwrap();
            let _ = sent.send((reader.whole(0), reader.whole(1)));
        });
        let wait = std::time::Duration::from_secs(10);
        let (named, plain) = got
            .recv_timeout(wait)
            .expect("a stream unpacked at each operator");
        assert!(
            plain
                .as_deref()
                .is_some_and(|t| t.contains("Shades of grey")),
            "{plain:?}"
        );
        assert_eq!(named, plain);
        // Every space names an empty stream, and the large ones keep their bytes.
        let reader = Reader::new(&pdf).unwrap();
        let mut open: Vec<&Object> = reader.doc.objects.values().collect();
        let mut emptied = 0;
        while let Some(object) = open.pop() {
            match object {
                Object::Array(members) => {
                    if let Some((_, id)) = unpacked(members) {
                        let stream = reader.doc.get_object(id).and_then(Object::as_stream);
                        assert!(stream.unwrap().content.is_empty(), "{members:?}");
                        emptied += 1;
                    }
                    open.extend(members);
                }
                Object::Dictionary(members) => open.extend(members.iter().map(|(_, v)| v)),
                _ => {}
            }
        }
        assert_eq!(emptied, 8);
        let streams = reader
            .doc
            .objects
            .values()
            .filter_map(|o| o.as_stream().ok());
        let whole = streams.filter(|s| s.dict.has(b"Filter") && !s.content.is_empty());
        assert_eq!(whole.count(), 7);
    }

    #[test]
    fn forms_without_an_end_are_left_alone() {
        // The comment leaves a page to the library.
        let contents = ["/X0 Do", "/X2 Do", "/X3 Do", "/X13 Do"];
        let contents = contents.map(|draw| [draw.into(), format!("{draw} % open").into_bytes()]);
        let mut reader = document(&contents.concat(), endless);
        let read: Vec<_> = (0..8).map(|page| reader.read(page)).collect();
        assert!(read[..6].iter().all(Option::is_none), "{read:?}");
        assert!(matches!(&read[6..], [Some((_, false)), Some((_, true))]));
    }

    #[test]
    fn form_aliases_do_not_replace_page_fonts_in_either_reading() {
        // F0 maps A to Greek alpha and B to ff only inside X0.
        assert_eq!(font_name(b"F#30").unwrap().as_ref(), b"F0");
        let mut reader = document(
            &[b"BT /F0 9 Tf (AB) Tj ET /X0 Do BT /F0 9 Tf (AB) Tj ET".to_vec()],
            resources,
        );
        let (fast, full) = both(&mut reader, 0);
        let text = fast.unwrap();
        assert_eq!(Some(&text), full.as_ref());
        assert_eq!(text.split_whitespace().collect::<String>(), "ABformΑffAB");
    }

    #[test]
    fn cells_of_a_row_that_are_drawn_in_any_order_stay_apart() {
        let row = |y: u32| {
            format!(
                "BT /F0 9 Tf 1 0 0 1 300 {y} Tm (AB) Tj 1 0 0 1 72 {y} Tm (BA) Tj \
                 1 0 0 1 150 {y} Tm (A) Tj 1 0 0 1 100 {y} Tm (B) Tj ET "
            )
        };
        // The comment leaves a page to the library.
        let rows = row(700) + &row(684);
        let contents = [rows.clone().into_bytes(), (rows + "% open").into_bytes()];
        let mut reader = document(&contents, resources);
        for (index, asked) in [(0, false), (1, true)] {
            let (text, whole) = reader.read(index).unwrap();
            assert_eq!((text.trim(), whole), ("AB BA A B\n AB BA A B", asked));
        }
        // Letters that follow each other from right to left are one word, and so are those that
        // are painted over each other.
        let content = b"BT /F0 10 Tf 1 0 0 1 300 700 Tm (A) Tj 1 0 0 1 293.3 700 Tm (B) Tj \
                        1 0 0 1 293 700 Tm (A) Tj ET";
        let text = document(&[content.to_vec()], resources).read(0).unwrap().0;
        assert_eq!(text.trim(), "ABA");
    }

    #[test]
    fn glyphs_of_a_range_have_their_width() {
        // Six glyphs of a quarter of an em in two strings, a gap and one more glyph.
        let line = "BT /F3 10 Tf 1 0 0 1 100 700 Tm <0029002A002B002C> Tj \
                    1 0 0 1 110 700 Tm <002D002E> Tj 1 0 0 1 118 700 Tm <002F> Tj ET ";
        let contents = [line.into(), format!("{line}% open").into_bytes()];
        let mut reader = document(&contents, resources);
        for (index, asked) in [(0, false), (1, true)] {
            let (text, whole) = reader.read(index).unwrap();
            assert_eq!((text.trim(), whole), ("丩个丫丬中丮 丯", asked));
        }
        // Not well formed, turned round or too many.
        let mut left = 100;
        for rest in [
            vec![7.into(), 9.into()],
            vec![9.into(), 7.into(), 500.into()],
            vec![0.into(), 99.into(), 500.into()],
            vec![7.into(), 9.into(), name("no")],
        ] {
            let mut widths = vec![1.into(), 2.into(), Object::Real(0.5)];
            widths.extend(rest.clone());
            super::list(&mut widths, &mut left);
            let mut listed = vec![1.into(), vec![Object::Real(0.5); 2].into()];
            listed.extend(rest);
            assert_eq!(widths, listed);
        }
        assert_eq!(left, 92);
    }

    #[test]
    fn pages_read_like_the_library_reads_them() {
        let mut seed = 3u64;
        let mut random = |count: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 8) as usize % count
        };
        let strings = [
            "(Some text)",
            "(A B C)",
            "(AB)",
            "(a\\(b\\)c)",
            "(a(b)c)",
            "(\\101\\7z\\\n!)",
            "<414220>",
            "<0001 0002 00A>",
            "()",
            "<00210300>",
            "(\x01\x02\x7f\u{e9})",
            "(\r\n)",
        ];
        let usual = [
            "BT",
            "ET",
            "q",
            "Q",
            "1 0 0 1 72 700 Tm",
            "0.9 0.1 -.1 1. 100 500.25 Tm",
            "0 -14 Td",
            "30.5 -2 TD",
            "T*",
            "12 TL",
            ".5 Tc",
            "2 Tw",
            "90 Tz",
            "3 Ts",
            "2 0 0 2 10 10 cm",
            "0 1 -1 0 300 300 cm",
            "/Tag <</MCID 4/Lang(en)/A[1 0 R 2.5 <41>]>> BDC",
            "EMC",
            "/C0 cs .1 .2 .3 sc",
            "/C1 cs /P0 scn",
            "/DeviceGray CS 0 SC",
            "/C3 CS 1 0 0 SCN",
            "/Pattern cs /P1 scn",
            "/G0 gs",
            "/G1 gs",
            "1 w [3 2] 0 d",
            "0 0 m 10 10 l S",
            "5 5 m 1 2 3 4 v 1 2 3 4 5 6 c h f",
            "0 0 10 10 re W n",
            "/X0 Do",
            "/X1 Do",
            "/X2 Do",
            "/X3 Do",
            "1 0 0 rg",
            "(unused) '",
            "/Sh sh",
            "true false null J",
        ];
        let odd = [
            "/C2 cs",
            "/C9 cs",
            "/C1 cs 1 0 0 sc",
            "/C0 cs /P0 scn",
            "/G2 gs",
            "/X4 Do",
            "/X9 Do",
            "h 1 2 3 4 v",
            "12 Td",
            "1 0 0 1 72 Tm",
            "/F9 5 Tf",
            "Tj",
            "5 Tj",
            "(a) Tc",
            "TJ",
            "% comment",
            "BI /W 1 ID x EI",
            "(open",
            "] 5",
            "/A#20 gs",
            "<</A 1",
            "--5 w",
            "Do",
        ];
        let (mut same, mut failed, mut open) = (0, 0, 0);
        for _ in 0..40 {
            let contents: Vec<Vec<u8>> = (0..25)
                .map(|_| {
                    let mut content = String::from("BT 1 0 0 1 72 720 Tm ");
                    for _ in 0..random(30) {
                        if content.len() < 25 || random(6) == 0 {
                            let font = if random(40) == 0 {
                                random(9)
                            } else {
                                random(5)
                            };
                            content += &format!("/F{font} {} Tf ", 6 + random(20));
                        }
                        let text = strings[random(strings.len())];
                        let kind = if random(120) == 0 { 3 } else { random(3) };
                        match kind {
                            0 => content += &format!("{text} Tj "),
                            1 => {
                                let other = strings[random(strings.len())];
                                let back = random(900) as i32 - 300;
                                content += &format!("[{text}{back}{other} 1.5 /N]TJ ");
                            }
                            2 => content += &format!("{}\n", usual[random(usual.len())]),
                            _ => content += &format!("{}\n", odd[random(odd.len())]),
                        }
                    }
                    content.chars().map(|c| c as u32 as u8).collect()
                })
                .collect();
            let mut reader = document(&contents, resources);
            for (i, content) in contents.iter().enumerate() {
                let (here, library) = both(&mut reader, i);
                let content = String::from_utf8_lossy(content);
                match here {
                    Ok(text) => {
                        assert_eq!(Some(text), library, "{content}");
                        same += 1;
                    }
                    Err(Fails) => {
                        assert_eq!(None, library, "{content}");
                        failed += 1;
                    }
                    Err(Open) => open += 1,
                }
            }
        }
        assert!(
            same > 500 && failed > 100 && open > 10,
            "{same} {failed} {open}"
        );
    }

    /// Bytes of zeros, packed small.
    fn zeros(mib: usize) -> Vec<u8> {
        use std::io::Write;
        let mut packed = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        let chunk = vec![0; 1 << 20];
        for _ in 0..mib {
            packed.write_all(&chunk).unwrap();
        }
        packed.finish().unwrap()
    }

    /// Fonts whose maps to Unicode hold a range of four billion codes (W),
    /// unpack to 300 MiB (D), and map the printable codes to themselves (F).
    fn mapped(doc: &mut Document) -> Object {
        let map = |ranges: &str| {
            format!(
                "/CIDInit /ProcSet findresource begin 12 dict begin begincmap\n\
                 1 begincodespacerange <00> <FF> endcodespacerange\n{ranges}\n\
                 endcmap CMapName currentdict /CMap defineresource pop end end"
            )
        };
        let wide = map("1 beginbfrange <00000000> <FFFFFFFF> <0041> endbfrange");
        let wide = doc.add_object(stream(&[], wide.as_bytes()));
        let deep = doc.add_object(stream(&[("Filter", name("FlateDecode"))], &zeros(300)));
        let own = map("1 beginbfrange <20> <7E> <0020> endbfrange");
        let own = doc.add_object(stream(&[], own.as_bytes()));
        let mut font = |map: ObjectId| {
            let font = dictionary([
                ("Type", name("Font")),
                ("Subtype", name("Type1")),
                ("BaseFont", name("Helvetica")),
                ("Encoding", name("WinAnsiEncoding")),
                ("ToUnicode", map.into()),
            ]);
            Object::from(doc.add_object(font))
        };
        let fonts = dictionary([("W", font(wide)), ("D", font(deep)), ("F", font(own))]);
        dictionary([("Font", fonts)])
    }

    /// Wait for some work that would otherwise not end.
    fn soon<T: Send + 'static>(seconds: u64, work: impl FnOnce() -> T + Send + 'static) -> T {
        let (sent, got) = std::sync::mpsc::channel();
        std::thread::spawn(move || sent.send(work()).ok());
        got.recv_timeout(std::time::Duration::from_secs(seconds))
            .expect("the library reads it without end")
    }

    #[test]
    fn font_maps_too_large_for_the_library_are_held_empty() {
        // The library lists each code of a range by itself, and unpacks a
        // map whole. Both kept it busy until the memory ran out.
        let page = b"BT /W 12 Tf (A) Tj /D 12 Tf (B) Tj /F 12 Tf 72 700 Td (Rain) Tj ET";
        let (sizes, text) = soon(30, || {
            let mut reader = document(&[page.to_vec()], mapped);
            let doc = &reader.doc;
            let node = doc.get_dictionary(reader.pages[0]).unwrap();
            let tree = node.get(b"Parent").and_then(Object::as_reference).unwrap();
            let resources = doc.get_dictionary(tree).unwrap().get(b"Resources").unwrap();
            let fonts = resources
                .as_dict()
                .unwrap()
                .get(b"Font")
                .unwrap()
                .as_dict()
                .unwrap();
            let size = |font: &[u8]| {
                let font = fonts.get(font).and_then(Object::as_reference).unwrap();
                let map = doc.get_dictionary(font).unwrap().get(b"ToUnicode").unwrap();
                doc.get_object(map.as_reference().unwrap())
                    .unwrap()
                    .as_stream()
                    .unwrap()
                    .content
                    .len()
            };
            let sizes = [size(b"W"), size(b"D"), size(b"F")];
            (sizes, reader.whole(0))
        });
        assert_eq!(sizes[..2], [NO_CODES.len(); 2]);
        assert!(sizes[2] > NO_CODES.len());
        assert!(text.unwrap().contains("Rain"));
    }

    /// A page whose parent's parent is the parent itself, with a media box
    /// there or nowhere.
    fn looped(media: bool) -> Vec<u8> {
        let mut doc = Document::with_version("1.5");
        let font = doc.add_object(dictionary([
            ("Type", name("Font")),
            ("Subtype", name("Type1")),
            ("BaseFont", name("Helvetica")),
        ]));
        let content = doc.add_object(stream(&[], b"BT /F 12 Tf 72 700 Td (Rain) Tj ET"));
        let node = doc.new_object_id();
        let mut parent = Dictionary::from_iter([("Type", name("Pages")), ("Parent", node.into())]);
        if media {
            parent.set(
                "MediaBox",
                Object::Array(vec![0.into(), 0.into(), 612.into(), 792.into()]),
            );
        }
        doc.objects.insert(node, parent.into());
        let page = doc.add_object(dictionary([
            ("Type", name("Page")),
            ("Parent", node.into()),
            ("Contents", content.into()),
            (
                "Resources",
                dictionary([("Font", dictionary([("F", font.into())]))]),
            ),
        ]));
        let tree = doc.add_object(dictionary([
            ("Type", name("Pages")),
            ("Kids", vec![Object::from(page)].into()),
            ("Count", 1.into()),
        ]));
        let root = doc.add_object(dictionary([
            ("Type", name("Catalog")),
            ("Pages", tree.into()),
        ]));
        doc.trailer.set("Root", root);
        let mut bytes = Vec::new();
        doc.save_to(&mut bytes).unwrap();
        bytes
    }

    #[test]
    fn a_page_whose_parents_do_not_end_keeps_what_it_inherits() {
        // The library looked the media box up from parent to parent until
        // its stack ran out.
        let read = |media| Reader::new(&looped(media)).and_then(|mut reader| reader.whole(0));
        let (nowhere, there) = soon(10, move || (read(false), read(true)));
        assert_eq!(nowhere, None);
        assert!(there.unwrap().contains("Rain"));
    }

    /// A form and a picture whose data are deflated twice: a few KB that
    /// could unpack to more than a page may read.
    fn heavy(doc: &mut Document) -> Object {
        let twice = Object::Array(vec![name("FlateDecode"), name("FlateDecode")]);
        let packed = zeros(1).repeat(8);
        let form = stream(
            &[("Subtype", name("Form")), ("Filter", twice.clone())],
            &packed,
        );
        let picture = stream(
            &[
                ("Subtype", name("Image")),
                ("Width", 100.into()),
                ("Height", 100.into()),
                ("Filter", twice),
            ],
            &packed,
        );
        let (form, picture) = (doc.add_object(form), doc.add_object(picture));
        dictionary([(
            "XObject",
            dictionary([("Fm", form.into()), ("Im", picture.into())]),
        )])
    }

    #[test]
    fn forms_and_pictures_that_unpack_past_a_page_are_left_unread() {
        // Neither is unpacked further than a page may read, and the library
        // is given neither.
        let pages = [b"/Fm Do".to_vec(), b"/Im Do".to_vec()];
        let read = soon(30, move || {
            let mut reader = document(&pages, heavy);
            (reader.read(0), reader.read(1))
        });
        assert_eq!(read, (None, None));
    }
}
