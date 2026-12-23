//! A reader of the markup of an Office part that yields the events of quick-xml at a fraction of
//! its cost.
//!
//! The passes over a document or slide read every tag of the part. quick-xml checks each piece
//! of the part again for UTF-8 and builds its events with general searches, which made a pass
//! cost about thirty instructions for each byte of the part. The part is a `str` already, and
//! this reader finds tags, text and references with plain byte searches. It reads the markup of
//! ordinary parts itself: start, empty and end tags that match, text, references, the XML
//! declaration and processing instructions. At anything else, such as a comment, a section of
//! character data, a document type, a reference or tag without an end, an end tag that does not
//! close the element that is open, or a byte order mark, it hands over to quick-xml, which reads
//! the part again up to that place and goes on from there. Every event and position is therefore
//! the one that quick-xml gives.
use quick_xml::{
    Reader,
    errors::{Error, IllFormedError, Result},
    events::{BytesDecl, BytesEnd, BytesPI, BytesRef, BytesStart, BytesText, Event},
    name::QName,
    reader::Span,
};

pub(crate) struct Tags<'a> {
    xml: &'a str,
    at: usize,
    /// Where the names of the open elements stand in the part.
    open: Vec<(usize, usize)>,
    check_end_names: bool,
    /// quick-xml, once this reader has handed over to it.
    quick: Option<Reader<&'a [u8]>>,
}

impl<'a> Tags<'a> {
    /// A reader of `xml`, with the setting `check_end_names` of quick-xml.
    pub(crate) fn new(xml: &'a str, check_end_names: bool) -> Self {
        Self {
            xml,
            at: 0,
            open: Vec::new(),
            check_end_names,
            quick: None,
        }
    }

    pub(crate) fn buffer_position(&self) -> u64 {
        match &self.quick {
            Some(quick) => quick.buffer_position(),
            None => self.at as u64,
        }
    }

    pub(crate) fn read_event(&mut self) -> Result<Event<'a>> {
        if self.quick.is_none() {
            if let Some(event) = self.event() {
                return Ok(event);
            }
            self.hand_over();
        }
        self.quick
            .as_mut()
            .map_or(Ok(Event::Eof), Reader::read_event)
    }

    /// Read on to the end tag of the element whose start tag was read last, as
    /// [`Reader::read_to_end`] does.
    pub(crate) fn read_to_end(&mut self, end: QName<'_>) -> Result<Span> {
        if let Some(quick) = &mut self.quick {
            return quick.read_to_end(end);
        }
        let start = self.buffer_position();
        let mut depth = 0usize;
        loop {
            let before = self.buffer_position();
            match self.read_event()? {
                Event::Start(tag) if tag.name() == end => depth += 1,
                Event::End(tag) if tag.name() == end => {
                    if depth == 0 {
                        return Ok(start..before);
                    }
                    depth -= 1;
                }
                Event::Eof => {
                    let name = end.as_ref().to_owned();
                    return Err(Error::IllFormed(IllFormedError::MissingEndTag(name)));
                }
                _ => {}
            }
        }
    }

    /// The markup up to the end tag of the element whose start tag was read last, as
    /// [`Reader::read_text`] gives it.
    pub(crate) fn read_text(&mut self, end: QName<'_>) -> Result<BytesText<'a>> {
        let xml = self.xml;
        let span = self.read_to_end(end)?;
        let text = xml.get(span.start as usize..span.end as usize);
        Ok(BytesText::from_escaped(text.unwrap_or_default()))
    }

    /// Let quick-xml read the part up to here, and on from here.
    fn hand_over(&mut self) {
        let mut quick = Reader::from_str(self.xml);
        quick.config_mut().check_end_names = self.check_end_names;
        // The events up to here are those that quick-xml gives, so it reads them without error.
        while (quick.buffer_position() as usize) < self.at {
            if matches!(quick.read_event(), Ok(Event::Eof) | Err(_)) {
                break;
            }
        }
        self.quick = Some(quick);
    }

    /// The next event, or `None` for markup that quick-xml is to read.
    fn event(&mut self) -> Option<Event<'a>> {
        let xml = self.xml;
        let bytes = xml.as_bytes();
        let at = self.at;
        match bytes.get(at) {
            // quick-xml judges a part that ends inside elements.
            None => self.open.is_empty().then_some(Event::Eof),
            Some(_) if at == 0 && xml.starts_with('\u{feff}') => None,
            Some(b'<') => self.markup(),
            Some(b'&') => {
                // A reference ends before the next reference or markup.
                let end = first(bytes, at + 1, *b";&<")?;
                if bytes[end] != b';' || end == at + 1 {
                    return None;
                }
                self.at = end + 1;
                Some(Event::GeneralRef(BytesRef::new(&xml[at + 1..end])))
            }
            Some(_) => {
                let end = first(bytes, at, *b"<&&").unwrap_or(bytes.len());
                self.at = end;
                Some(Event::Text(BytesText::from_escaped(&xml[at..end])))
            }
        }
    }

    fn markup(&mut self) -> Option<Event<'a>> {
        let xml = self.xml;
        let bytes = xml.as_bytes();
        let at = self.at;
        match *bytes.get(at + 1)? {
            // Comments, sections of character data and document types.
            b'!' => None,
            b'?' => {
                // An instruction ends at the first `?>`, whose `?` may be that after `<`.
                let mut end = at + 1;
                let close = loop {
                    end = first(bytes, end + 1, [b'>'; 3])?;
                    if bytes[end - 1] == b'?' {
                        break end;
                    }
                };
                // `<?>` and `<??>` stay with quick-xml.
                let content = xml.get(at + 2..close - 1).filter(|c| !c.is_empty())?;
                self.at = close + 1;
                let head = content.as_bytes();
                Some(
                    match head.starts_with(b"xml") && head.get(3).is_none_or(|&b| space(b)) {
                        true => {
                            Event::Decl(BytesDecl::from_start(BytesStart::from_content(content, 3)))
                        }
                        false => Event::PI(BytesPI::new(content)),
                    },
                )
            }
            b'/' => {
                // Only the end tag of the open element, as it usually stands, is read here.
                let &(start, end) = self.open.last()?;
                let length = end - start;
                let close = at + 2 + length;
                if bytes.get(close) != Some(&b'>') || !alike(bytes, at + 2, start, length) {
                    return None;
                }
                self.open.pop();
                self.at = close + 1;
                Some(Event::End(BytesEnd::new(&xml[at + 2..close])))
            }
            _ => {
                let close = tag_end(bytes, at + 1)?;
                let inner = &xml[at + 1..close];
                let (content, empty) = match inner.strip_suffix('/') {
                    Some(content) => (content, true),
                    None => (inner, false),
                };
                // The name ends at whitespace; a name that ends otherwise stays with quick-xml.
                let length = content.bytes().position(|b| !NAME[usize::from(b)]);
                let length = length.unwrap_or(content.len());
                if length == 0 || content.as_bytes().get(length).is_some_and(|&b| !space(b)) {
                    return None;
                }
                self.at = close + 1;
                let tag = BytesStart::from_content(content, length);
                if empty {
                    return Some(Event::Empty(tag));
                }
                self.open.push((at + 1, at + 1 + length));
                Some(Event::Start(tag))
            }
        }
    }
}

/// The bytes that a name which this reader passes on as it stands may hold.
const NAME: [bool; 256] = {
    let mut table = [true; 256];
    let odd = *b" \t\r\n\"'<>/=&";
    let mut i = 0;
    while i < odd.len() {
        table[odd[i] as usize] = false;
        i += 1;
    }
    table
};

const ONES: u64 = u64::from_ne_bytes([1; 8]);

/// The first of the bytes `wanted` at or after `from`. Eight bytes are looked at in one step,
/// as tags and their attributes are short.
#[inline]
fn first(bytes: &[u8], from: usize, wanted: [u8; 3]) -> Option<usize> {
    let [a, b, c] = wanted.map(|byte| ONES * u64::from(byte));
    let mut at = from;
    while let Some(&chunk) = bytes.get(at..).and_then(|rest| rest.first_chunk::<8>()) {
        let word = u64::from_le_bytes(chunk);
        let found = zero(word ^ a) | zero(word ^ b) | zero(word ^ c);
        if found != 0 {
            return Some(at + found.trailing_zeros() as usize / 8);
        }
        at += 8;
    }
    let rest = bytes.get(at..)?;
    rest.iter()
        .position(|byte| wanted.contains(byte))
        .map(|i| at + i)
}

/// The high bit of each zero byte of `word`. Bits above the lowest one may be set wrongly, so
/// only the lowest counts.
#[inline]
fn zero(word: u64) -> u64 {
    word.wrapping_sub(ONES) & !word & (ONES << 7)
}

/// Whether `length` bytes, at least one, are the same at both places. Nearly every name fits into two
/// steps of eight bytes, and to call the library for each end tag took a twentieth of the time of a deck.
#[inline]
fn alike(bytes: &[u8], a: usize, b: usize, length: usize) -> bool {
    let word = |at: usize| {
        let chunk = bytes.get(at..)?.first_chunk::<8>()?;
        Some(u64::from_le_bytes(*chunk))
    };
    let odd = |step: usize| Some(word(a + step)? ^ word(b + step)?);
    let odd = match length {
        // The bytes behind the name are shifted out.
        1..8 => odd(0).map(|odd| odd << (64 - 8 * length)),
        8..=16 => odd(0).zip(odd(length - 8)).map(|(one, two)| one | two),
        _ => None,
    };
    odd.map_or_else(
        || bytes[a..a + length] == bytes[b..b + length],
        |odd| odd == 0,
    )
}

/// Whitespace as XML and quick-xml know it.
fn space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\r' | b'\n')
}

/// The `>` that ends the tag whose name begins at `from`. Quoted text may hold one.
fn tag_end(bytes: &[u8], from: usize) -> Option<usize> {
    let mut at = from;
    loop {
        at = first(bytes, at, *b">\"'")?;
        match bytes[at] {
            b'>' => return Some(at),
            quote => at = first(bytes, at + 1, [quote; 3])? + 1,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every event of both readers with the position after it, up to the end or the first error.
    /// After the start tag of an element named `t` each reads its text, and after one named `s`
    /// each reads on to its end.
    fn events(xml: &str, check: bool) -> (Vec<String>, Vec<String>) {
        let mut tags = Tags::new(xml, check);
        let mut quick = Reader::from_str(xml);
        quick.config_mut().check_end_names = check;
        let (mut ours, mut theirs) = (Vec::new(), Vec::new());
        for _ in 0..10_000 {
            let (a, b) = (tags.read_event(), quick.read_event());
            let end = matches!(a, Ok(Event::Eof) | Err(_));
            let name = match &a {
                Ok(Event::Start(tag)) => tag.name().as_ref().to_owned(),
                _ => String::new(),
            };
            ours.push(format!("{a:?} at {}", tags.buffer_position()));
            theirs.push(format!("{b:?} at {}", quick.buffer_position()));
            if name == "t" {
                let (a, b) = (tags.read_text(QName(&name)), quick.read_text(QName(&name)));
                ours.push(format!("{a:?} at {}", tags.buffer_position()));
                theirs.push(format!("{b:?} at {}", quick.buffer_position()));
            } else if name == "s" {
                let (a, b) = (
                    tags.read_to_end(QName(&name)),
                    quick.read_to_end(QName(&name)),
                );
                ours.push(format!("{a:?} at {}", tags.buffer_position()));
                theirs.push(format!("{b:?} at {}", quick.buffer_position()));
            }
            if end {
                break;
            }
        }
        (ours, theirs)
    }

    fn same(xml: &str) {
        for check in [false, true] {
            let (ours, theirs) = events(xml, check);
            assert_eq!(ours, theirs, "{xml:?} with end names checked: {check}");
        }
    }

    #[test]
    fn reads_ordinary_markup_as_quick_xml_does() {
        same(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n<w:document \
             xmlns:w=\"w\"><w:body><w:p w:rsidR=\"00A1\"><w:pPr><w:pStyle w:val=\"Heading1\"/>\
             <w:numPr><w:ilvl w:val='0'/></w:numPr></w:pPr><w:r><t xml:space=\"preserve\"> a \
             &amp; b &#x20;</t></w:r><w:hyperlink r:id=\"x>y\" w:tooltip='say \"hi\"'><w:r>\
             <t>&lt;</t></w:r></w:hyperlink></w:p><w:sectPr /></w:body></w:document>\n",
        );
        same("text only");
        same("");
        same("<a><t>x<b/>y</t><t/><t></t><s><s>1</s><t>2</t></s>tail</a>");
        same("<?pi data?><a b=\"1\"\n\tc='2'>\u{e9}\u{4e2d}</a>");
        same("<?xml?><a/><?xml-stylesheet href='a'?><a>&#10;</a>");
    }

    #[test]
    fn hands_over_whatever_else_to_quick_xml() {
        for xml in [
            "\u{feff}<a>x</a>",
            "<a><!-- note --><![CDATA[<x>]]></a>",
            "<!DOCTYPE a [<!ENTITY e \"x\">]><a>&e;</a>",
            "<a>dangling & amp</a>",
            "<a>&amp</a>",
            "<a>&;</a>",
            "<a><b></a></b>",
            "<s><b></s></b><a/>",
            "<s><b></c></s>after",
            "<t><b></c></t>after",
            "</a>",
            "<a></a></a>",
            "<a>",
            "<s>",
            "<s><a>",
            "<a",
            "<",
            "<a b=\"x>",
            "<a></a >",
            "<a></ a>",
            "< a/>",
            "<a/ >",
            "<>",
            "</>",
            "<?>",
            "<??>",
            "<?x",
            "<a>x</a><b>",
            "<a b=\"1\"/><t>x</t><t>&bad",
            "<t>a<t>b</t>c</t><t>",
        ] {
            same(xml);
        }
    }

    #[test]
    fn finds_the_first_of_three_bytes_anywhere() {
        let text = "ab\u{e9}cd>efgh\"ijklmnop'qrstuvwxyz<0123456789&";
        let bytes = text.as_bytes();
        for wanted in [*b">\"'", *b"<&&", *b"zzz", [b'!'; 3]] {
            for from in 0..=bytes.len() + 1 {
                for end in from.min(bytes.len())..=bytes.len() {
                    let naive = (from..end).find(|&i| wanted.contains(&bytes[i]));
                    assert_eq!(
                        first(&bytes[..end], from, wanted),
                        naive,
                        "{wanted:?} {from} {end}"
                    );
                }
            }
        }
    }

    #[test]
    fn names_of_any_length_are_compared_as_a_whole() {
        // Behind each name another byte follows, and the last one stands at the end of the text.
        let name = b"a:lvl1pPrExtension2";
        for length in 1..=name.len() {
            for changed in 0..=length {
                let mut text = [&name[..length], b"/", &name[..length]].concat();
                if changed < length {
                    text[changed] ^= 1;
                }
                assert_eq!(alike(&text, 0, length + 1, length), changed == length);
                assert_eq!(alike(&text, length + 1, 0, length), changed == length);
            }
        }
    }

    #[test]
    fn agrees_with_quick_xml_on_random_markup() {
        // Pieces of markup, well and badly formed, joined in a fixed pseudo-random order.
        const PIECES: [&str; 28] = [
            "<a>",
            "</a>",
            "<t>",
            "</t>",
            "<s>",
            "</s>",
            "<b:c x=\"1\">",
            "</b:c>",
            "<e/>",
            "<e x='>'/>",
            "text",
            " ",
            "&amp;",
            "&#32;",
            "&",
            ";",
            "<!-- c -->",
            "<![CDATA[d]]>",
            "<?p i?>",
            "<?xml v?>",
            "\"",
            "'",
            ">",
            "<",
            "/",
            "\u{e9}",
            "<s/>",
            "</ a>",
        ];
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..20_000 {
            let mut xml = String::new();
            for _ in 0..next() % 16 {
                xml.push_str(PIECES[(next() % PIECES.len() as u64) as usize]);
            }
            same(&xml);
        }
    }
}
