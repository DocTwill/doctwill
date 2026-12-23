//! Marked content whose replacement text is blank (ISO 32000-1, 14.9.4).
//!
//! `/ActualText` stands for the glyphs of a marked-content sequence, and the
//! library prints it in their place. Tagging programs also write one that is
//! empty, a space, a zero-width space or a control character over a whole
//! chart or label that they mean screen readers to skip, and the letters and
//! numbers that a person reads there are then lost without a word. A text
//! with no visible character cannot be the reading of glyphs that show, so
//! such an entry is blanked out before the page is read where its sequence
//! draws, in a render mode that paints them, glyphs that the library reads as
//! a visible character with the font they are drawn in. The glyphs then count
//! as any others.
//!
//! Everything else stays. A replacement with a visible character, however
//! short, is the author's own reading of the glyphs. A soft hyphen over a
//! hyphen says that a word was broken at the end of a line, and a no-break
//! space, a tab or a zero-width space over a space glyph only names the kind
//! of the space. A form drawn in such a sequence counts by the glyphs it
//! draws itself.
use super::pdf_update::Update;
use doctwill_core::quietly;
use doctwill_pdf::{
    PdfDocument,
    content::{Saved, inline_data, name_text},
    extractors::TextExtractor,
    object::{Object, ObjectRef},
};
use memchr::memmem;
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
};

/// Forms within forms deeper than this are drawn by no real producer.
const MAX_DEPTH: usize = 32;
/// Different strings read to see whether they show anything. A file that
/// needs more keeps the rest of its entries.
const MAX_READS: usize = 4096;
/// Bytes before the data of an inline image among which its entries begin.
const MAX_ENTRIES: usize = 4096;

/// The document without blank replacement texts over glyphs that show, and
/// how many it had. At most `budget` bytes of forms are decoded to look.
pub(super) fn shown(pdf: PdfDocument, pages: usize, budget: usize) -> (PdfDocument, usize) {
    let found = {
        let mut search = Search {
            pdf: &pdf,
            update: None,
            forms: HashSet::new(),
            budget,
            edits: Vec::new(),
            inked: HashMap::new(),
            ink: Ink {
                pdf: &pdf,
                readers: HashMap::new(),
                known: HashMap::new(),
            },
        };
        for page in 0..pages {
            search.page(page);
        }
        let count = search.edits.iter().map(|edit| edit.1).sum::<usize>();
        (count > 0).then(|| search.finish(pages).map(|copy| (copy, count)))
    };
    match found.flatten() {
        Some(found) => found,
        None => (pdf, 0),
    }
}

struct Search<'p> {
    pdf: &'p PdfDocument,
    /// Decodes and replaces streams, also of an encrypted file. Made when
    /// first needed; `Some(None)` when the key of the file is not known.
    update: Option<Option<Update<'p>>>,
    /// Forms already looked at.
    forms: HashSet<ObjectRef>,
    budget: usize,
    /// Streams to replace, with the number of entries blanked and the data.
    edits: Vec<(ObjectRef, usize, Vec<u8>)>,
    /// Forms by whether they draw glyphs that show.
    inked: HashMap<ObjectRef, bool>,
    ink: Ink<'p>,
}

/// Where the fonts of a content stream are named.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Fonts {
    Page(usize),
    Form(ObjectRef),
}

/// Whether strings show a visible character, as the library reads them with
/// the font they are drawn in.
struct Ink<'p> {
    pdf: &'p PdfDocument,
    /// `None` where the fonts cannot be loaded.
    readers: HashMap<Fonts, Option<TextExtractor<'p>>>,
    known: HashMap<(Fonts, Vec<u8>), bool>,
}

impl<'p> Ink<'p> {
    /// `piece` is a text-showing operator with its operands.
    fn shows(
        &mut self,
        fonts: Fonts,
        resources: &Object,
        (font, size): (&[u8], i64),
        piece: &[u8],
    ) -> bool {
        let mut content = b"BT /".to_vec();
        content.extend_from_slice(font);
        content.extend_from_slice(format!(" {} Tf\n", size.max(1)).as_bytes());
        content.extend_from_slice(piece);
        content.extend_from_slice(b"\nET");
        let key = (fonts, content);
        if let Some(&known) = self.known.get(&key) {
            return known;
        }
        if self.known.len() >= MAX_READS {
            return false;
        }
        let pdf = self.pdf;
        let reader = self.readers.entry(fonts).or_insert_with(|| {
            let mut reader = TextExtractor::new();
            reader.set_resources(resources.clone());
            reader.set_document(pdf);
            pdf.load_fonts_public(resources, &mut reader)
                .ok()
                .map(|()| reader)
        });
        let shows = match reader
            .as_mut()
            .map(|reader| quietly(|| reader.extract(&key.1)))
        {
            Some(Ok(Ok(chars))) => chars.iter().any(|c| !invisible(c.char)),
            Some(Err(_)) => {
                *reader = None;
                false
            }
            _ => false,
        };
        self.known.insert(key, shows);
        shows
    }
}

impl<'p> Search<'p> {
    fn stream(&mut self, id: ObjectRef) -> Option<Vec<u8>> {
        let pdf = self.pdf;
        self.update
            .get_or_insert_with(|| Update::new(pdf))
            .as_ref()?
            .stream(id)
    }

    /// Whether a string or a form that is drawn shows a visible character.
    fn drawn(&mut self, fonts: Fonts, resources: &Object, drawn: Drawn, depth: usize) -> bool {
        let name = match drawn {
            Drawn::Text(font, piece) => return self.ink.shows(fonts, resources, font, piece),
            Drawn::Form(name) => name,
        };
        let pdf = self.pdf;
        let found = || {
            let name = name_text(name);
            let resources = resolved(pdf, Some(resources))?;
            let xobjects = resolved(pdf, resources.as_dict()?.get("XObject"))?;
            xobjects.as_dict()?.get(&name)?.as_reference()
        };
        let Some(id) = found() else {
            return false;
        };
        if let Some(&known) = self.inked.get(&id) {
            return known;
        }
        // A form that draws itself adds nothing.
        self.inked.insert(id, false);
        let Ok(object) = pdf.load_object(id) else {
            return false;
        };
        let Some(dict) = object.as_dict() else {
            return false;
        };
        if depth > MAX_DEPTH
            || self.budget == 0
            || dict.get("Subtype").and_then(Object::as_name) != Some("Form")
        {
            return false;
        }
        let inner = resolved(pdf, dict.get("Resources")).unwrap_or_else(|| resources.clone());
        let Some(data) = self.stream(id) else {
            return false;
        };
        self.budget = self.budget.saturating_sub(data.len());
        let shows = inked(&data, &mut |drawn| {
            self.drawn(Fonts::Form(id), &inner, drawn, depth + 1)
        });
        self.inked.insert(id, shows);
        shows
    }

    fn page(&mut self, page: usize) {
        let pdf = self.pdf;
        // The library keeps the decoded content of recent pages to read them.
        let Ok(resources) = pdf.get_page_resources(page) else {
            return;
        };
        if pdf
            .cached_page_content(page)
            .is_ok_and(|data| mentioned(&data))
            && let Ok(object) = pdf.page(page)
        {
            let contents = object.as_dict().and_then(|d| d.get("Contents"));
            self.contents(&parts(pdf, contents), Fonts::Page(page), &resources);
        }
        self.forms(&resources, 0);
    }

    /// The streams of one content, read as one: a marked sequence may open in
    /// one stream and close in the next.
    fn contents(&mut self, ids: &[ObjectRef], fonts: Fonts, resources: &Object) {
        let mut all = Vec::new();
        let mut starts = Vec::new();
        for &id in ids {
            let Some(data) = self.stream(id) else {
                continue;
            };
            starts.push((id, all.len(), data.len()));
            all.extend(data);
            all.push(b'\n');
        }
        let ranges = blanks(&all, &mut |drawn| self.drawn(fonts, resources, drawn, 0));
        for (id, start, length) in starts {
            let end = start + length;
            let inside: Vec<_> = ranges
                .iter()
                .filter(|r| r.start >= start && r.end <= end)
                .map(|r| r.start - start..r.end - start)
                .collect();
            self.edit(id, all[start..end].to_vec(), &inside);
        }
    }

    /// Blank the entries of one stream, if it has any.
    fn edit(&mut self, id: ObjectRef, mut data: Vec<u8>, ranges: &[Range<usize>]) {
        if ranges.is_empty() {
            return;
        }
        for range in ranges {
            data[range.clone()].fill(b' ');
        }
        self.edits.push((id, ranges.len(), data));
    }

    fn forms(&mut self, resources: &Object, depth: usize) {
        let pdf = self.pdf;
        let xobjects = resolved(pdf, Some(resources))
            .and_then(|r| resolved(pdf, r.as_dict()?.get("XObject")))
            .and_then(|x| x.as_dict().cloned());
        for value in xobjects.iter().flat_map(|x| x.values()) {
            let Some(id) = value.as_reference() else {
                continue;
            };
            if depth > MAX_DEPTH || !self.forms.insert(id) {
                continue;
            }
            let Ok(object) = pdf.load_object(id) else {
                continue;
            };
            let Some(dict) = object.as_dict() else {
                continue;
            };
            if dict.get("Subtype").and_then(Object::as_name) != Some("Form") {
                continue;
            }
            // A form without fonts draws no glyphs. One without resources
            // of its own takes those of the page.
            let own = resolved(pdf, dict.get("Resources"));
            let fonts = own.as_ref().is_none_or(|r| {
                r.as_dict()
                    .and_then(|r| r.get("Font"))
                    .and_then(|f| resolved(pdf, Some(f)))
                    .and_then(|f| f.as_dict().map(|f| !f.is_empty()))
                    .unwrap_or(false)
            });
            let (key, inner) = match &own {
                Some(own) => (Fonts::Form(id), own),
                None => (Fonts::Form(id), resources),
            };
            if fonts
                && self.budget > 0
                && let Some(data) = self.stream(id)
            {
                self.budget = self.budget.saturating_sub(data.len());
                if mentioned(&data) {
                    let ranges = blanks(&data, &mut |drawn| self.drawn(key, inner, drawn, 0));
                    self.edit(id, data, &ranges);
                }
            }
            if let Some(own) = &own {
                self.forms(own, depth + 1);
            }
        }
    }

    fn finish(mut self, pages: usize) -> Option<PdfDocument> {
        let pdf = self.pdf;
        let mut update = self.update.take().flatten()?;
        for (id, _, data) in self.edits {
            let mut dict = pdf.load_object(id).ok()?.as_dict()?.clone();
            // The new data is stored as it is read.
            for key in [
                "Filter",
                "DecodeParms",
                "DL",
                "Length",
                "F",
                "FFilter",
                "FDecodeParms",
            ] {
                dict.remove(key);
            }
            update.replace(
                id,
                &Object::Stream {
                    dict: dict.into(),
                    data: data.into(),
                },
            );
        }
        update.open(pages)
    }
}

fn resolved(pdf: &PdfDocument, value: Option<&Object>) -> Option<Object> {
    let value = value?;
    match value.as_reference() {
        Some(id) => pdf.load_object(id).ok(),
        None => Some(value.clone()),
    }
}

fn refs(items: &[Object]) -> Vec<ObjectRef> {
    items.iter().filter_map(Object::as_reference).collect()
}

/// The streams of a page's `/Contents`.
fn parts(pdf: &PdfDocument, contents: Option<&Object>) -> Vec<ObjectRef> {
    match contents {
        Some(Object::Reference(id)) => match pdf.load_object(*id) {
            Ok(Object::Array(items)) => refs(&items),
            Ok(Object::Stream { .. }) => vec![*id],
            _ => Vec::new(),
        },
        Some(Object::Array(items)) => refs(items),
        _ => Vec::new(),
    }
}

fn mentioned(data: &[u8]) -> bool {
    memchr::memmem::find(data, b"ActualText").is_some()
}

/// The font of a string: its name in the resources, and its size.
type Font<'a> = (&'a [u8], i64);

/// What an operator draws that can show a character.
enum Drawn<'a> {
    /// A text-showing operator with its operands, and its font.
    Text(Font<'a>, &'a [u8]),
    /// A form, by its name in the resources.
    Form(&'a [u8]),
}

/// The render mode and the font, saved and restored with the graphics state.
#[derive(Default)]
struct State<'a> {
    mode: i64,
    font: Option<Font<'a>>,
    saved: Saved<(i64, Option<Font<'a>>)>,
}

impl<'a> State<'a> {
    /// Follow an operator with its last name and number among its operands,
    /// and tell what it draws.
    fn step(
        &mut self,
        op: &[u8],
        (name, number): (Option<&'a [u8]>, Option<i64>),
        piece: &'a [u8],
    ) -> Option<Drawn<'a>> {
        match op {
            b"q" => self.saved.compare_and_save(&(self.mode, self.font)),
            b"Q" => {
                (self.mode, self.font) = self.saved.restore().unwrap_or((self.mode, self.font));
            }
            b"Tr" => self.mode = number.unwrap_or(self.mode),
            b"Tf" => self.font = name.zip(number),
            // Modes 3 and 7 paint nothing.
            b"Tj" | b"TJ" | b"'" | b"\"" if !matches!(self.mode, 3 | 7) => {
                return self.font.map(|font| Drawn::Text(font, piece));
            }
            b"Do" => return name.map(Drawn::Form),
            _ => {}
        }
        None
    }
}

/// The byte ranges of blank `/ActualText` entries in a content stream whose
/// marked sequences draw glyphs that show. `shows` tells whether what an
/// operator draws shows a visible character.
fn blanks(data: &[u8], shows: &mut dyn FnMut(Drawn) -> bool) -> Vec<Range<usize>> {
    let mut lexer = Lexer { data, at: 0 };
    let mut found = Vec::new();
    // Each open marked sequence: its blank entry, if any.
    let mut marks: Vec<Option<Range<usize>>> = Vec::new();
    // How many of the open sequences, from the outermost, drew something that
    // shows: what a sequence draws, every sequence around it draws as well.
    // With the count of open blank entries that have not drawn, each operator
    // costs the same however many sequences are open.
    let (mut drew, mut waiting) = (0usize, 0usize);
    let mut state = State::default();
    let (mut number, mut name, mut operands) = (None, None, 0);
    // A dictionary being read, and its blank entry.
    let (mut depth, mut key, mut entry, mut pending) = (0usize, None, None, None);
    while let Some(token) = lexer.next() {
        match token {
            Token::Open => depth += 1,
            Token::Close => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    pending = entry.take();
                }
            }
            Token::Name(name) if depth == 1 => {
                key = (name == b"ActualText").then_some(lexer.at - name.len() - 1);
                continue;
            }
            Token::Name(value) if depth == 0 => name = Some(value),
            Token::Text(value) if depth == 1 => {
                if let Some(at) = key.take()
                    && blank(&value)
                {
                    entry = Some(at..lexer.at);
                }
            }
            Token::Number(value) => number = Some(value),
            Token::Image => operands = lexer.at,
            Token::Operator(op) if depth == 0 => {
                let held = pending.take();
                match op {
                    b"BDC" => {
                        waiting += usize::from(held.is_some());
                        marks.push(held);
                    }
                    b"BMC" => marks.push(None),
                    b"EMC" => {
                        if let Some(entry) = marks.pop() {
                            if marks.len() < drew {
                                drew = marks.len();
                                found.extend(entry);
                            } else if entry.is_some() {
                                waiting -= 1;
                            }
                        }
                    }
                    _ => {
                        let drawn = state.step(op, (name, number), &data[operands..lexer.at]);
                        if waiting > 0 && drawn.is_some_and(&mut *shows) {
                            (drew, waiting) = (marks.len(), 0);
                        }
                    }
                }
                (number, name, operands) = (None, None, lexer.at);
            }
            _ => {}
        }
        key = None;
    }
    found.extend(marks.into_iter().take(drew).flatten());
    found.sort_by_key(|r| r.start);
    found
}

/// Whether a content stream draws something that shows a visible character.
fn inked(data: &[u8], shows: &mut dyn FnMut(Drawn) -> bool) -> bool {
    let mut lexer = Lexer { data, at: 0 };
    let mut state = State::default();
    let (mut number, mut name, mut operands, mut depth) = (None, None, 0, 0usize);
    while let Some(token) = lexer.next() {
        match token {
            Token::Open => depth += 1,
            Token::Close => depth = depth.saturating_sub(1),
            Token::Name(value) if depth == 0 => name = Some(value),
            Token::Number(value) => number = Some(value),
            Token::Image => operands = lexer.at,
            Token::Operator(op) if depth == 0 => {
                let drawn = state.step(op, (name, number), &data[operands..lexer.at]);
                if drawn.is_some_and(&mut *shows) {
                    return true;
                }
                (number, name, operands) = (None, None, lexer.at);
            }
            _ => {}
        }
    }
    false
}

/// Characters that leave no mark: white space, controls and the zero-width
/// ones. A soft hyphen is no such character, since it marks a broken word.
fn invisible(c: char) -> bool {
    c.is_whitespace()
        || c.is_control()
        || matches!(
            c,
            '\u{180e}' | '\u{200b}'..='\u{200d}' | '\u{2060}' | '\u{feff}'
        )
}

/// A text string with no visible character (ISO 32000-1, 7.9.2.2).
fn blank(raw: &[u8]) -> bool {
    if let Some(rest) = raw.strip_prefix(&[0xfe, 0xff]) {
        let units = rest
            .chunks(2)
            .map(|p| u16::from_be_bytes([p[0], *p.get(1).unwrap_or(&0)]));
        char::decode_utf16(units).all(|c| c.is_ok_and(invisible))
    } else if let Some(rest) = raw.strip_prefix(&[0xef, 0xbb, 0xbf]) {
        std::str::from_utf8(rest).is_ok_and(|s| s.chars().all(invisible))
    } else {
        // PDFDocEncoding: 0x18 to 0x1f are accents, the rest below 0x20 and
        // 0x7f are not printed.
        raw.iter().all(|&b| b < 0x18 || b == b' ' || b == 0x7f)
    }
}

pub(super) enum Token<'a> {
    Open,
    Close,
    Name(&'a [u8]),
    /// A string, as its bytes.
    Text(Vec<u8>),
    Number(i64),
    Operator(&'a [u8]),
    /// The data of an inline image.
    Image,
    Other,
}

pub(super) struct Lexer<'a> {
    pub(super) data: &'a [u8],
    pub(super) at: usize,
}

fn space(b: u8) -> bool {
    matches!(b, 0 | b'\t' | b'\n' | 0x0c | b'\r' | b' ')
}

fn delimiter(b: u8) -> bool {
    matches!(
        b,
        b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
    )
}

/// The whole part of a number as nearly all are written: what comes out if it is read as an `f64`
/// and cut off at the point. With at most 15 digits it cannot be rounded up to the next one.
fn plain(word: &[u8]) -> Option<i64> {
    let digits = match word {
        [b'-' | b'+', rest @ ..] => rest,
        _ => word,
    };
    let (mut whole, mut count, mut point) = (0, 0, false);
    for &b in digits {
        match b {
            b'0'..=b'9' if count < 15 => {
                count += 1;
                if !point {
                    whole = whole * 10 + i64::from(b - b'0');
                }
            }
            b'.' if !point => point = true,
            _ => return None,
        }
    }
    let whole = if word.first() == Some(&b'-') {
        -whole
    } else {
        whole
    };
    (count > 0).then_some(whole)
}

impl<'a> Lexer<'a> {
    fn peek(&self, ahead: usize) -> Option<u8> {
        self.data.get(self.at + ahead).copied()
    }

    pub(super) fn next(&mut self) -> Option<Token<'a>> {
        let data = self.data;
        loop {
            let b = *data.get(self.at)?;
            if space(b) {
                self.at += 1;
            } else if b == b'%' {
                while self.at < data.len() && !matches!(data[self.at], b'\n' | b'\r') {
                    self.at += 1;
                }
            } else {
                break;
            }
        }
        let start = self.at;
        let b = data[start];
        self.at += 1;
        Some(match b {
            b'(' => Token::Text(self.literal()),
            b'<' if self.peek(0) == Some(b'<') => {
                self.at += 1;
                Token::Open
            }
            b'<' => Token::Text(self.hex()),
            b'>' if self.peek(0) == Some(b'>') => {
                self.at += 1;
                Token::Close
            }
            b'/' => {
                while self.at < data.len() && !space(data[self.at]) && !delimiter(data[self.at]) {
                    self.at += 1;
                }
                Token::Name(&data[start + 1..self.at])
            }
            _ if delimiter(b) => Token::Other,
            _ => {
                while self.at < data.len() && !space(data[self.at]) && !delimiter(data[self.at]) {
                    self.at += 1;
                }
                let word = &data[start..self.at];
                if word == b"ID" {
                    self.image(start);
                    return Some(Token::Image);
                }
                if let Some(number) = plain(word) {
                    return Some(Token::Number(number));
                }
                // Of words, only those for "infinite" and "no number" can be read as a number.
                if b.is_ascii_alphabetic() && !matches!(b, b'i' | b'I' | b'n' | b'N') {
                    return Some(Token::Operator(word));
                }
                match std::str::from_utf8(word)
                    .ok()
                    .and_then(|w| w.parse::<f64>().ok())
                {
                    Some(n) if n.is_finite() => Token::Number(n as i64),
                    Some(_) => Token::Other,
                    None => Token::Operator(word),
                }
            }
        })
    }

    /// A literal string after its opening parenthesis (ISO 32000-1, 7.3.4.2).
    fn literal(&mut self) -> Vec<u8> {
        let (data, mut depth, mut out) = (self.data, 1usize, Vec::new());
        while let Some(&b) = data.get(self.at) {
            self.at += 1;
            match b {
                b'\\' => {
                    let Some(&e) = data.get(self.at) else { break };
                    self.at += 1;
                    match e {
                        b'n' => out.push(b'\n'),
                        b'r' => out.push(b'\r'),
                        b't' => out.push(b'\t'),
                        b'b' => out.push(8),
                        b'f' => out.push(12),
                        b'0'..=b'7' => {
                            let mut value = u32::from(e - b'0');
                            for _ in 0..2 {
                                match data.get(self.at) {
                                    Some(&d @ b'0'..=b'7') => {
                                        value = value * 8 + u32::from(d - b'0');
                                        self.at += 1;
                                    }
                                    _ => break,
                                }
                            }
                            out.push(value as u8);
                        }
                        b'\r' => {
                            if data.get(self.at) == Some(&b'\n') {
                                self.at += 1;
                            }
                        }
                        b'\n' => {}
                        _ => out.push(e),
                    }
                }
                b'(' => {
                    depth += 1;
                    out.push(b);
                }
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                    out.push(b);
                }
                _ => out.push(b),
            }
        }
        out
    }

    /// A hexadecimal string after its `<` (ISO 32000-1, 7.3.4.3).
    fn hex(&mut self) -> Vec<u8> {
        let data = self.data;
        let mut digits = Vec::new();
        while let Some(&b) = data.get(self.at) {
            self.at += 1;
            if b == b'>' {
                break;
            }
            if let Some(d) = (b as char).to_digit(16) {
                digits.push(d as u8);
            }
        }
        digits
            .chunks(2)
            .map(|p| p[0] << 4 | p.get(1).copied().unwrap_or(0))
            .collect()
    }

    /// The data of an inline image, up to and with its `EI` (ISO 32000-1, 8.9.7).
    /// Its `ID` stands at `id`, behind the entries that follow a `BI`.
    fn image(&mut self, id: usize) {
        let head = &self.data[id.saturating_sub(MAX_ENTRIES)..id];
        let entries = head.len() - memmem::rfind(head, b"BI").map_or(head.len(), |at| at + 2);
        let found = inline_data(self.data, id - entries..id);
        self.at = found.map_or(self.data.len(), |image| image.after);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reads a string as ASCII, as a simple font with a standard encoding,
    /// and takes the form `Chart` for one with glyphs that show.
    fn ascii(drawn: Drawn) -> bool {
        let piece = match drawn {
            Drawn::Text(_, piece) => piece,
            Drawn::Form(name) => return name == b"Chart",
        };
        let text = String::from_utf8_lossy(piece);
        text.split('(')
            .skip(1)
            .filter_map(|part| part.split(')').next())
            .any(|shown| shown.chars().any(|c| !invisible(c)))
    }

    fn cleared(content: &str) -> String {
        let mut data = content.as_bytes().to_vec();
        for range in blanks(&data, &mut ascii) {
            data[range].fill(b' ');
        }
        String::from_utf8(data).unwrap()
    }

    #[test]
    fn numbers_and_operators_are_told_apart_as_a_float_is_read() {
        let mut state = 11_u64;
        let mut below = |n: usize| {
            state = (state.wrapping_mul(6364136223846793005)).wrapping_add(1442695040888963407);
            (state >> 33) as usize % n
        };
        let known = |word: &str| match word.parse::<f64>() {
            Ok(n) if n.is_finite() => Some(Some(n as i64)),
            Ok(_) => None,
            Err(_) => Some(None),
        };
        let mut words: Vec<String> = [
            "+",
            "-",
            ".",
            "-.",
            "+.5",
            "-.5",
            "5.",
            "-0",
            "1e3",
            "1e999",
            "inf",
            "-inf",
            "NaN",
            "nan",
            "Infinity",
            "infinite",
            "n",
            "i",
            "N",
            "re",
            "BT",
            "T*",
            "0.99999999999999999999",
            "999999999999999",
            "9999999999999999",
            "99999999999999.9",
            "-9223372036854775809",
            "0x10",
            "1_0",
            "--5",
            "+-5",
            "1.2.3",
        ]
        .map(str::to_owned)
        .to_vec();
        for _ in 0..200_000 {
            let most = [7, 7, 7, 22][below(4)];
            let length = 1 + below(most);
            let signs = [
                &b"0123456789"[..],
                b"0123456789.-+",
                b"0123456789.-+eEinfaNTjd*'",
            ][below(3)];
            words.push(
                (0..length)
                    .map(|_| char::from(signs[below(signs.len())]))
                    .collect(),
            );
        }
        let mut found = [0; 3];
        for word in &words {
            let mut lexer = Lexer {
                data: word.as_bytes(),
                at: 0,
            };
            let token = match lexer.next() {
                Some(Token::Number(n)) => Some(Some(n)),
                Some(Token::Operator(op)) => {
                    assert_eq!(op, word.as_bytes());
                    Some(None)
                }
                Some(Token::Other) => None,
                _ => panic!("{word}"),
            };
            assert_eq!(token, known(word), "{word}");
            found[token.map_or(0, |t| 1 + usize::from(t.is_some()))] += 1;
        }
        assert!(found.iter().all(|&n| n > 3), "{found:?}");
    }

    #[test]
    fn blank_entries_over_shown_glyphs_go() {
        for (content, entry) in [
            (
                "/F1 9 Tf /Figure <</ActualText ( )/MCID 1>> BDC BT (Rain) Tj ET EMC",
                "/ActualText ( )",
            ),
            (
                "BT /F1 9 Tf /Span<</ActualText<FEFF200B>>>BDC 0 Tr [(Ra)2(in)] TJ EMC ET",
                "/ActualText<FEFF200B>",
            ),
            (
                "BT /F1 9 Tf /P <</ActualText (\\000)>> BDC 1 2 (x) \" EMC ET",
                "/ActualText (\\000)",
            ),
            // The glyphs are drawn inside a nested sequence.
            (
                "/Figure <</ActualText ()>> BDC /Span BMC BT /F1 9 Tf (R) Tj ET EMC EMC",
                "/ActualText ()",
            ),
            // A form with glyphs that show.
            (
                "/P <</ActualText ( )>> BDC /Chart Do EMC",
                "/ActualText ( )",
            ),
        ] {
            let expected = content.replace(entry, &" ".repeat(entry.len()));
            assert_eq!(cleared(content), expected);
        }
    }

    #[test]
    fn open_sequences_cost_the_same_for_each_operator() {
        // Many sequences stay open around many glyphs, as a hostile stream
        // writes them: four times as many must cost about four times as much.
        let time = |n: usize| {
            let mut data = b"BT /F1 9 Tf ".to_vec();
            data.extend(b"/Span BMC ".repeat(n));
            data.extend(b"/P <</ActualText ( )>> BDC ");
            data.extend(b"(a) Tj ".repeat(n));
            data.extend(b"EMC ".repeat(n + 1));
            data.extend(b"ET");
            (0..3)
                .map(|_| {
                    let start = std::time::Instant::now();
                    assert_eq!(blanks(&data, &mut ascii).len(), 1);
                    start.elapsed()
                })
                .min()
                .unwrap()
        };
        let (small, large) = (time(4_000), time(16_000));
        let bound = small * 8 + std::time::Duration::from_millis(50);
        assert!(large < bound, "{small:?} for 4,000, {large:?} for 16,000");
    }

    #[test]
    fn other_entries_stay() {
        for content in [
            // A replacement that says something.
            "BT /F1 9 Tf /Span <</ActualText (fi)>> BDC (X) Tj EMC ET",
            "BT /F1 9 Tf /Span <</ActualText <FEFF0066 0069>>> BDC (X) Tj EMC ET",
            // A soft hyphen over a hyphen at the end of a line.
            "BT /F1 9 Tf (infor) Tj /Span <</ActualText <FEFF00AD>>> BDC (-) Tj EMC ET",
            // PDFDocEncoding 0x18 is a breve, a visible accent.
            "BT /F1 9 Tf /Span <</ActualText (\\030)>> BDC (X) Tj EMC ET",
            // Only the kind of a space.
            "BT /F1 9 Tf (a) Tj /Span <</ActualText <FEFF00A0>>> BDC ( ) Tj EMC (b) Tj ET",
            "BT /F1 9 Tf /Span <</ActualText (\\t)>> BDC [( ) -42 ( )] TJ EMC ET",
            // Glyphs in render mode 3 or 7 do not show.
            "BT /F1 9 Tf /Span <</ActualText ( )>> BDC 3 Tr (X) Tj EMC ET",
            "q 7 Tr /Span <</ActualText ( )>> BDC BT /F1 9 Tf (X) Tj ET EMC Q",
            // No font is known.
            "/Span <</ActualText ( )>> BDC BT (X) Tj ET EMC",
            // A form without glyphs that show, and lines.
            "/P <</ActualText ( )>> BDC /X Do EMC",
            "/Figure <</ActualText ( )>> BDC 0 0 m 10 10 l S EMC",
            // Not the operand of BDC.
            "BT /F1 9 Tf /Span <</ActualText ( )>> BMC (X) Tj EMC ET",
            // A value of another key, and an entry of a nested dictionary.
            "BT /F1 9 Tf /Span <</Alt /ActualText /E ( )>> BDC (X) Tj EMC ET",
            "BT /F1 9 Tf /Span <</E <</ActualText ( )>>>> BDC (X) Tj EMC ET",
            // Shown text that holds the same bytes.
            "BT /F1 9 Tf (see /ActualText ( ) >> BDC) Tj ET",
            // Bytes of an inline image.
            "BI /W 4 /H 1 /CS /G /BPC 8 ID /ActualText ( )>> BDC EI BT /F1 9 Tf (X) Tj ET",
        ] {
            assert_eq!(cleared(content), content);
        }
    }

    #[test]
    fn the_graphics_state_is_followed() {
        // Mode 3 and the font are restored before the glyphs are shown.
        let content = "BT /F1 9 Tf q 3 Tr /F2 9 Tf Q /S <</ActualText ( )>> BDC (X) Tj EMC ET";
        let mut fonts = Vec::new();
        let found = blanks(content.as_bytes(), &mut |drawn| {
            if let Drawn::Text(font, piece) = drawn {
                fonts.push((font.0.to_vec(), font.1, piece.to_vec()));
            }
            true
        });
        assert_eq!(found.len(), 1);
        assert_eq!(fonts, [(b"F1".to_vec(), 9, b" (X) Tj".to_vec())]);
        // A sequence left open at the end of the content counts all the same.
        let open = "BT /F1 9 Tf /S <</ActualText ( )>> BDC (X) Tj ET";
        assert_eq!(blanks(open.as_bytes(), &mut ascii).len(), 1);
        // Strings outside a blank sequence are not read.
        let mut reads = 0;
        blanks(b"BT /F1 9 Tf (a) Tj (b) Tj ET /X Do", &mut |_| {
            reads += 1;
            true
        });
        assert_eq!(reads, 0);
        // A form shows what it draws, also by the forms it draws.
        assert!(inked(b"q BT /F1 9 Tf (a) Tj ET Q", &mut ascii));
        assert!(inked(b"/Chart Do", &mut ascii));
        assert!(!inked(
            b"BT /F1 9 Tf 3 Tr (a) Tj ET 0 0 m 1 1 l S /X Do",
            &mut ascii
        ));
    }

    #[test]
    fn texts_are_read_as_written() {
        assert!(blank(b""));
        assert!(blank(b" \t\r\n\0"));
        assert!(blank(&[0xfe, 0xff, 0x20, 0x0b, 0x00, 0xa0, 0x30, 0x00]));
        assert!(blank(&[0xef, 0xbb, 0xbf, 0xe2, 0x80, 0x8b]));
        assert!(!blank(b"a"));
        assert!(!blank(&[0xfe, 0xff, 0x00, 0x41]));
        assert!(!blank(&[0xfe, 0xff, 0x00, 0xad]));
        // An unpaired surrogate is no text one could call blank.
        assert!(!blank(&[0xfe, 0xff, 0xd8, 0x00]));
        // PDFDocEncoding 0xa0 is the euro sign.
        assert!(!blank(&[0xa0]));
        let mut lexer = Lexer {
            data: b"(a\\(b\\)\\101\\\n\\0533) <4 1 4>",
            at: 0,
        };
        assert!(matches!(lexer.next(), Some(Token::Text(t)) if t == b"a(b)A+3"));
        assert!(matches!(lexer.next(), Some(Token::Text(t)) if t == b"\x41\x40"));
    }

    #[test]
    fn damaged_content_ends_cleanly() {
        for content in [
            "/S <</ActualText (",
            "/S <</ActualText <FE",
            "BI /W 1 ID",
            "/S <</ActualText ( )>> BDC EMC EMC EMC Q Q",
            ">> >> << /ActualText",
            "/F1 Tf 9 Tf Tf Tj",
            "\\",
        ] {
            let _ = blanks(content.as_bytes(), &mut ascii);
            let _ = inked(content.as_bytes(), &mut ascii);
        }
    }
}
