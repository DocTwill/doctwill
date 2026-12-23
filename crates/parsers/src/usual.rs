//! The cells of a worksheet in the form that nearly every program gives them.
//!
//! An XML reader finds five parts in `<c r="B7" s="4" t="s"><v>12</v></c>`, and a large sheet has
//! millions of such cells. For this form one look is enough. Whatever has any other form, or could
//! be wrong, is left to the XML reader.
use super::visibility::digits;
use calamine::Dimensions;
use quick_xml::escape::unescape;
use std::io::{self, BufRead, Read};

/// So many bytes are more than any fixed piece of a tag has, with a prefix such as `x:`.
const PIECE: usize = 32;
const PREFIX: usize = 8;

/// What a cell stores, by its attribute `t`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum Kind {
    #[default]
    Number,
    /// The place of a shared text.
    Shared,
    /// The text that a formula returns.
    Text,
    /// A text that stands in the cell itself, and whether the blanks around it count.
    Inline(bool),
    Truth,
    Error,
}

/// How a formula belongs to other cells.
#[derive(Debug, Default, PartialEq)]
pub(crate) enum Group {
    #[default]
    None,
    /// The number of the group, and its area where the formula itself stands.
    Shared(u32, Option<Dimensions>),
    Array(Option<Dimensions>),
    Table,
}

#[derive(Debug, Default, PartialEq)]
pub(crate) struct Formula<'a> {
    pub group: Group,
    pub text: &'a str,
}

/// What a cell says. References such as `&amp;` stand in its texts as in the file.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Cell<'a> {
    /// Its row and its column, from zero.
    pub place: Option<(u32, u32)>,
    /// The letters of its column, as `visibility::letters` gives them.
    pub letters: u32,
    pub style: Option<u32>,
    pub kind: Kind,
    /// The attribute `vm`.
    pub rich: Option<&'a str>,
    pub formula: Option<Formula<'a>>,
    pub value: Option<&'a str>,
    /// The bytes that it takes, with the blanks before it.
    pub size: usize,
}

/// A tag between the cells.
#[derive(Debug, PartialEq)]
pub(crate) enum Tag {
    /// The number of a row, if it says one, and whether the row ends with its tag.
    Row(Option<u32>, bool),
    RowEnd,
    /// The end of all cells.
    End,
}

/// Why these bytes give nothing.
#[derive(Debug, PartialEq)]
pub(crate) enum Miss {
    /// It could go on behind them.
    Cut,
    Other,
}

/// The bytes that nobody has looked at yet.
struct Rest<'a> {
    bytes: &'a [u8],
    prefix: &'a [u8],
}

impl<'a> Rest<'a> {
    /// Whether this comes next. Then it is taken. The length is known when this is compiled, so that
    /// a few bytes are compared at once and without a call.
    #[inline(always)]
    fn takes<const N: usize>(&mut self, text: &[u8; N]) -> bool {
        match self.bytes.split_first_chunk() {
            Some((next, rest)) if next == text => {
                self.bytes = rest;
                true
            }
            _ => false,
        }
    }

    /// The same for a tag, of which the prefix is known.
    #[inline(always)]
    fn tag<const B: usize, const N: usize>(&mut self, before: &[u8; B], name: &[u8; N]) -> bool {
        let whole = self.bytes;
        let found =
            self.takes(before) && (self.prefix.is_empty() || self.prefixed()) && self.takes(name);
        if !found {
            self.bytes = whole;
        }
        found
    }

    fn prefixed(&mut self) -> bool {
        let rest = self.bytes.strip_prefix(self.prefix);
        self.bytes = rest.unwrap_or(self.bytes);
        rest.is_some()
    }

    #[inline(always)]
    fn blanks(&mut self) {
        while let [b' ' | b'\t' | b'\r' | b'\n', rest @ ..] = self.bytes {
            self.bytes = rest;
        }
    }

    /// The bytes before the first one that is a stop. Without a stop, nothing is left.
    #[inline(always)]
    fn until(&mut self, stop: impl Fn(u8) -> bool) -> Option<&'a [u8]> {
        let end = self.bytes.iter().position(|&b| stop(b));
        let (found, rest) = self.bytes.split_at(end.unwrap_or(self.bytes.len()));
        self.bytes = rest;
        end.map(|_| found)
    }

    /// The text up to the next tag.
    #[inline(always)]
    fn text(&mut self) -> Option<&'a str> {
        str::from_utf8(self.until(|b| b == b'<')?).ok()
    }

    /// A number up to a quote.
    #[inline(always)]
    fn number(&mut self) -> Option<u32> {
        let (mut number, mut size) = (0, 0);
        while let [digit @ b'0'..=b'9', rest @ ..] = self.bytes {
            if size == 9 {
                return None;
            }
            number = number * 10 + u32::from(digit - b'0');
            size += 1;
            self.bytes = rest;
        }
        (size > 0 && self.takes(b"\"")).then_some(number)
    }

    /// The place of a cell such as `B12`, from zero, and its letters.
    #[inline(always)]
    fn place(&mut self) -> Option<((u32, u32), u32)> {
        let (mut column, mut letters, mut row) = (0, 0, 0);
        while let [letter @ b'A'..=b'Z', rest @ ..] = self.bytes {
            column = column * 26 + u32::from(letter - b'A') + 1;
            letters = letters << 8 | u32::from(*letter);
            if column > 16_384 {
                return None;
            }
            self.bytes = rest;
        }
        while let [digit @ b'0'..=b'9', rest @ ..] = self.bytes {
            row = row * 10 + u32::from(digit - b'0');
            if row > 1_048_576 {
                return None;
            }
            self.bytes = rest;
        }
        (column > 0 && row > 0).then(|| ((row - 1, column - 1), letters))
    }

    /// The next attribute of a tag, or nothing where there is no other.
    fn attribute(&mut self) -> Option<Option<(&'a [u8], &'a str)>> {
        if !self.takes(b" ") {
            return Some(None);
        }
        let known = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b':' | b'_' | b'-' | b'.');
        let name = self.until(|b| !known(b))?;
        if name.is_empty() {
            return Some(None);
        }
        if !self.takes(b"=\"") {
            return None;
        }
        let value = self.until(|b| matches!(b, b'"' | b'<' | b'&'))?;
        let value = str::from_utf8(value).ok()?;
        self.takes(b"\"").then_some(Some((name, value)))
    }

    /// Takes the end of a tag. Whether nothing stands in the element.
    #[inline(always)]
    fn close(&mut self) -> Option<bool> {
        let empty = self.takes(b"/>");
        (empty || self.takes(b">")).then_some(empty)
    }

    fn formula(&mut self) -> Option<Formula<'a>> {
        let (mut kind, mut group, mut area) = (None, None, None);
        while let Some((name, value)) = self.attribute()? {
            let place = match name {
                b"t" => &mut kind,
                b"si" => &mut group,
                b"ref" => &mut area,
                _ => continue,
            };
            if place.replace(value).is_some() {
                return None;
            }
        }
        let group = match kind {
            None | Some("normal") => Group::None,
            Some("shared") => {
                let group = group.filter(|group| digits(group) && group.len() < 10)?;
                let area = match area {
                    Some(area) => Some(place(area)?),
                    None => None,
                };
                Group::Shared(group.parse().ok()?, area)
            }
            Some("array") => match area {
                Some(area) => Group::Array(Some(place(area)?)),
                None => Group::Array(None),
            },
            Some("dataTable") => Group::Table,
            Some(_) => return None,
        };
        let mut text = "";
        if !self.close()? {
            text = self.text()?;
            if !(known(text) && self.tag(b"</", b"f>")) {
                return None;
            }
        }
        Some(Formula { group, text })
    }

    /// The text of an element that has this name and holds one text of one look. Also whether the
    /// blanks around it count.
    fn plain(&mut self, name: &[u8; 3]) -> Option<(&'a str, bool)> {
        self.blanks();
        if !(self.tag(b"<", name) && self.tag(b"<", b"t")) {
            return None;
        }
        let kept = self.takes(b" xml:space=\"preserve\"");
        let mut text = "";
        if !self.close()? {
            text = self.text()?;
            if !(known(text) && self.tag(b"</", b"t>")) {
                return None;
            }
        }
        self.tag(b"</", name).then_some((text, kept))
    }

    /// Takes the tag of a value if it comes next. Whether nothing stands in the element.
    #[inline(always)]
    fn value(&mut self) -> Option<Option<bool>> {
        if self.tag(b"<", b"v>") {
            return Some(Some(false));
        }
        if !self.tag(b"<", b"v") {
            return Some(None);
        }
        while self.attribute()?.is_some() {}
        self.close().map(Some)
    }

    #[inline(always)]
    fn cell(&mut self) -> Option<Cell<'a>> {
        self.blanks();
        if !self.tag(b"<", b"c") {
            return None;
        }
        let (mut cell, mut kind) = (Cell::default(), None);
        loop {
            if cell.place.is_none() && self.takes(b" r=\"") {
                let (place, letters) = self.place()?;
                (cell.place, cell.letters) = (Some(place), letters);
                if !self.takes(b"\"") {
                    return None;
                }
            } else if cell.style.is_none() && self.takes(b" s=\"") {
                cell.style = Some(self.number()?);
            } else if kind.is_none() && self.takes(b" t=\"") {
                kind = Some(match self.until(|b| b == b'"')? {
                    b"n" => Kind::Number,
                    b"s" => Kind::Shared,
                    b"str" => Kind::Text,
                    b"inlineStr" => Kind::Inline(false),
                    b"b" => Kind::Truth,
                    b"e" => Kind::Error,
                    _ => return None,
                });
                self.takes(b"\"");
            } else {
                match self.attribute()? {
                    None => break,
                    // One that is there already.
                    Some((b"r" | b"s" | b"t", _)) => return None,
                    Some((b"vm", value)) if cell.rich.is_none() => cell.rich = Some(value),
                    Some((b"vm", _)) => return None,
                    Some(_) => (),
                }
            }
        }
        cell.kind = kind.unwrap_or_default();
        if self.close()? {
            return Some(cell);
        }
        self.blanks();
        if self.tag(b"<", b"f") {
            cell.formula = Some(self.formula()?);
            self.blanks();
        }
        if let Kind::Inline(_) = cell.kind {
            let (text, kept) = self.plain(b"is>")?;
            (cell.value, cell.kind) = (Some(text), Kind::Inline(kept));
        } else if let Some(empty) = self.value()? {
            let text = if empty { "" } else { self.text()? };
            let fits = match cell.kind {
                Kind::Number => number(text),
                Kind::Shared => digits(text),
                Kind::Truth => matches!(text, "0" | "1"),
                Kind::Error => !text.contains(['&', '\r']),
                Kind::Text | Kind::Inline(_) => known(text),
            };
            if !(fits || text.is_empty()) || !(empty || self.tag(b"</", b"v>")) {
                return None;
            }
            cell.value = Some(text);
        }
        self.blanks();
        self.tag(b"</", b"c>").then_some(cell)
    }

    fn between(&mut self) -> Option<Tag> {
        self.blanks();
        if self.tag(b"</", b"row>") {
            return Some(Tag::RowEnd);
        }
        if self.tag(b"</", b"sheetData>") {
            return Some(Tag::End);
        }
        if !self.tag(b"<", b"row") {
            return None;
        }
        let mut row = None;
        while let Some((name, value)) = self.attribute()? {
            if name == b"r" {
                let number = Some(value).filter(|row| digits(row) && row.len() < 10)?;
                let number = number.parse().ok()?;
                if !(1..=1_048_576).contains(&number) || row.replace(number).is_some() {
                    return None;
                }
            }
        }
        Some(Tag::Row(row, self.close()?))
    }
}

/// An area such as `B2:C9`, or a single cell.
fn place(text: &str) -> Option<Dimensions> {
    let corner = |text: &str| {
        let bytes = text.as_bytes();
        let mut rest = Rest { bytes, prefix: b"" };
        let (place, _) = rest.place()?;
        rest.bytes.is_empty().then_some(place)
    };
    let (first, last) = text.split_once(':').unwrap_or((text, text));
    Some(Dimensions::new(corner(first)?, corner(last)?))
}

/// Whether every reader takes this text for the same number: digits, with a sign, a point and an
/// exponent at their places.
fn number(text: &str) -> bool {
    let run = |bytes: &mut &[u8]| {
        let size = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
        *bytes = &bytes[size..];
        size > 0
    };
    let mut rest = text.as_bytes();
    rest = rest.strip_prefix(b"-").unwrap_or(rest);
    if !run(&mut rest) {
        return false;
    }
    if let [b'.', more @ ..] = rest {
        rest = more;
        if !run(&mut rest) {
            return false;
        }
    }
    if let [b'e' | b'E', b'+' | b'-', more @ ..] | [b'e' | b'E', more @ ..] = rest {
        rest = more;
        if !run(&mut rest) {
            return false;
        }
    }
    rest.is_empty()
}

/// Whether each `&` in a text begins a reference that stands for a character.
fn known(text: &str) -> bool {
    !text.contains('&') || unescape(text).is_ok()
}

fn miss(rest: &Rest<'_>) -> Miss {
    match rest.bytes.len() < PIECE {
        true => Miss::Cut,
        false => Miss::Other,
    }
}

/// The cell at the beginning of these bytes. All names of the sheet have this prefix.
#[inline]
pub(crate) fn cell<'a>(bytes: &'a [u8], prefix: &'a [u8]) -> Result<Cell<'a>, Miss> {
    let mut rest = Rest { bytes, prefix };
    let mut cell = rest.cell().ok_or_else(|| miss(&rest))?;
    cell.size = bytes.len() - rest.bytes.len();
    Ok(cell)
}

/// The tag at the beginning of these bytes, and how many of them it takes.
pub(crate) fn between(bytes: &[u8], prefix: &[u8]) -> Result<(Tag, usize), Miss> {
    let mut rest = Rest { bytes, prefix };
    let tag = rest.between().ok_or_else(|| miss(&rest))?;
    Ok((tag, bytes.len() - rest.bytes.len()))
}

/// The next text of the table of shared texts, whether the blanks around it count, and how many of
/// the bytes it takes.
pub(crate) fn shared<'a>(
    bytes: &'a [u8],
    prefix: &'a [u8],
) -> Result<(&'a str, bool, usize), Miss> {
    let mut rest = Rest { bytes, prefix };
    let (text, kept) = rest.plain(b"si>").ok_or_else(|| miss(&rest))?;
    Ok((text, kept, bytes.len() - rest.bytes.len()))
}

/// The prefix of a name such as `x:sheetData`, if it is one that is looked for.
pub(crate) fn prefix(name: &str) -> Option<&str> {
    let prefix = name.find(':').map_or("", |at| &name[..=at]);
    (prefix.len() <= PREFIX).then_some(prefix)
}

/// Buffered input that can show more of what comes before anything is taken.
pub(crate) struct Window<R> {
    input: R,
    buffer: Vec<u8>,
    from: usize,
    to: usize,
    /// What went wrong behind the bytes that are here.
    failed: Option<io::Error>,
}

impl<R: Read> Window<R> {
    /// As much as `BufReader` asks for at once. A damaged part gives as much of its text as there.
    const STEP: usize = 8 << 10;
    /// The longest cell that has to be here as a whole.
    const MOST: usize = 64 << 10;

    pub fn new(input: R) -> Self {
        Self {
            input,
            buffer: vec![0; Self::MOST],
            from: 0,
            to: 0,
            failed: None,
        }
    }

    /// What `look` finds in the bytes that come next. Where they end too early, it reads on.
    #[inline]
    pub fn look<T>(&mut self, mut look: impl FnMut(&[u8]) -> Result<T, Miss>) -> Option<T> {
        loop {
            match look(&self.buffer[self.from..self.to]) {
                Ok(found) => return Some(found),
                Err(Miss::Cut) if self.more() => (),
                Err(_) => return None,
            }
        }
    }

    /// Whether there is more to see now.
    fn more(&mut self) -> bool {
        self.buffer.copy_within(self.from..self.to, 0);
        (self.from, self.to) = (0, self.to - self.from);
        if self.failed.is_some() || self.to + Self::STEP > self.buffer.len() {
            return false;
        }
        loop {
            match self
                .input
                .read(&mut self.buffer[self.to..self.to + Self::STEP])
            {
                Ok(size) => {
                    self.to += size;
                    return size > 0;
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => (),
                Err(error) => {
                    self.failed = Some(error);
                    return false;
                }
            }
        }
    }
}

impl<R: Read> BufRead for Window<R> {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        if self.from == self.to {
            if let Some(error) = self.failed.take() {
                return Err(error);
            }
            (self.from, self.to) = (0, 0);
            self.to = self.input.read(&mut self.buffer[..Self::STEP])?;
        }
        Ok(&self.buffer[self.from..self.to])
    }

    fn consume(&mut self, size: usize) {
        self.from = self.to.min(self.from + size);
    }
}

impl<R: Read> Read for Window<R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.from == self.to && self.failed.is_none() && out.len() >= Self::STEP {
            return self.input.read(out);
        }
        let seen = self.fill_buf()?;
        let size = seen.len().min(out.len());
        out[..size].copy_from_slice(&seen[..size]);
        self.consume(size);
        Ok(size)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(first: (u32, u32), last: (u32, u32)) -> Option<Dimensions> {
        Some(Dimensions::new(first, last))
    }

    #[test]
    fn a_usual_cell_is_told_at_one_look() {
        let cell = |place, letters: &[u8], inside: fn(&mut Cell<'static>)| {
            let letters = letters.iter().fold(0, |all, &b| all << 8 | u32::from(b));
            let mut cell = Cell {
                place,
                letters,
                ..Cell::default()
            };
            inside(&mut cell);
            cell
        };
        let b7 = |inside| cell(Some((6, 1)), b"B", inside);
        let formula = |group, text| Some(Formula { group, text });
        let shared = |number, area| formula(Group::Shared(number, area), "A1");
        for (xml, expected) in [
            (r#"<c r="B7"/>"#, b7(|_| ())),
            ("\r\n\t <c r=\"B7\"></c>", b7(|_| ())),
            (
                r#"<c r="XFD1048576" />"#,
                cell(Some((1_048_575, 16_383)), b"XFD", |_| ()),
            ),
            (
                r#"<c r="B7" s="4" t="s"><v>12</v></c>"#,
                b7(|c| (c.style, c.kind, c.value) = (Some(4), Kind::Shared, Some("12"))),
            ),
            (
                r#"<c t="n" cm="1" s="0" vm="3" x:y=">" r="B7"><v>-1.5e+3</v></c>"#,
                b7(|c| (c.style, c.rich, c.value) = (Some(0), Some("3"), Some("-1.5e+3"))),
            ),
            (r#"<c><v></v></c>"#, cell(None, b"", |c| c.value = Some(""))),
            (r#"<c><v/></c>"#, cell(None, b"", |c| c.value = Some(""))),
            (r#"<c><v /></c>"#, cell(None, b"", |c| c.value = Some(""))),
            (
                r#"<c><v xml:space="preserve">1</v></c>"#,
                cell(None, b"", |c| c.value = Some("1")),
            ),
        ] {
            let size = xml.len();
            let found = super::cell(xml.as_bytes(), b"");
            assert_eq!(found, Ok(Cell { size, ..expected }), "{xml}");
        }
        for (xml, expected, value) in [
            ("<f>A1</f><v>1</v>", formula(Group::None, "A1"), Some("1")),
            ("<f/>", formula(Group::None, ""), None),
            (
                r#"<f ca="1">"a"&amp;"&#x31;"</f>"#,
                formula(Group::None, r#""a"&amp;"&#x31;""#),
                None,
            ),
            (
                r#"<f t="shared" ref="C9:B7" si="5">A1</f>"#,
                shared(5, area((6, 1), (8, 2))),
                None,
            ),
            (r#"<f t="shared" si="05">A1</f>"#, shared(5, None), None),
            (
                r#"<f t="array" ref="B7">A1</f>"#,
                formula(Group::Array(area((6, 1), (6, 1))), "A1"),
                None,
            ),
            (
                r#"<f t="dataTable" ref="B7:B8" dt2D="1" r1="A1"/><v>1</v>"#,
                formula(Group::Table, ""),
                Some("1"),
            ),
        ] {
            let xml = format!("<c>{xml}</c>");
            let found = super::cell(xml.as_bytes(), b"").unwrap();
            assert_eq!((found.formula, found.value), (expected, value), "{xml}");
        }
        for (kind, inside, value) in [
            ("str", "<v> a&amp;b\r\n</v>", Some(" a&amp;b\r\n")),
            ("inlineStr", "<is><t>\u{e4} </t></is>", Some("\u{e4} ")),
            ("inlineStr", "<is><t/></is>", Some("")),
            ("b", "<v>1</v>", Some("1")),
            ("e", "<v>#N/A</v>", Some("#N/A")),
            ("s", "", None),
        ] {
            let xml = format!("<c t=\"{kind}\">{inside}</c>");
            let found = super::cell(xml.as_bytes(), b"").unwrap();
            assert_eq!(found.value, value, "{xml}");
        }
    }

    #[test]
    fn any_other_cell_is_left_alone() {
        for xml in [
            "<c r=\"b7\"/>",
            "<c r=\"$B$7\"/>",
            "<c r=\"B0\"/>",
            "<c r=\"XFE1\"/>",
            "<c r=\"B1048577\"/>",
            "<c r=\"B7\" r=\"B8\"/>",
            "<c r='B7'/>",
            "<c\tr=\"B7\"/>",
            "<c s=\"x\"/>",
            "<c x:y=\"&gt;\"/>",
            "<c s=\"1\" s=\"1\"/>",
            "<c t=\"d\"><v>2020-01-01</v></c>",
            "<c><v> 1</v></c>",
            "<c><v>1.</v></c>",
            "<c><v>.5</v></c>",
            "<c><v>1e</v></c>",
            "<c><v>+1</v></c>",
            "<c><v>inf</v></c>",
            "<c><v>1</v><v>2</v></c>",
            "<c><v>1</v><f>A1</f></c>",
            "<c><v><!-- -->1</v></c>",
            "<c t=\"s\"><v>-1</v></c>",
            "<c t=\"b\"><v>true</v></c>",
            "<c t=\"str\"><v>a&b;c</v></c>",
            "<c t=\"str\"><v>&#0;</v></c>",
            "<c t=\"str\"><v><![CDATA[a]]></v></c>",
            "<c t=\"inlineStr\"><is><r><t>a</t></r></is></c>",
            "<c t=\"inlineStr\"><is><t>a</t><t>b</t></is></c>",
            "<c><f t=\"shared\">A1</f></c>",
            "<c><f t=\"other\">A1</f></c>",
            "<c><extLst/></c>",
            "<c></x:c>",
            "<cols/>",
            "<x:c/>",
            "a<c/>",
        ] {
            let more = format!("{xml}{}", " ".repeat(PIECE));
            let found = super::cell(more.as_bytes(), b"");
            assert_eq!(found, Err(Miss::Other), "{xml}");
        }
        let bad = b"<c t=\"str\"><v>\xff</v></c>                                ";
        assert_eq!(super::cell(bad, b""), Err(Miss::Other));
    }

    #[test]
    fn a_cell_that_goes_on_behind_the_bytes_is_cut() {
        let prefix = "a:";
        let cell = r#"<a:c r="AB12" s="4" t="str"><a:f t="shared" ref="AB12:AC13" si="1">A1&amp;B1</a:f><a:v>a text of a cell</a:v></a:c>"#;
        for end in 0..cell.len() {
            let found = super::cell(&cell.as_bytes()[..end], prefix.as_bytes());
            assert_eq!(found, Err(Miss::Cut), "{}", &cell[..end]);
        }
        let row = r#" </a:row> <a:row r="12" spans="1:9">"#;
        let (first, size) = between(row.as_bytes(), prefix.as_bytes()).unwrap();
        let (second, more) = between(&row.as_bytes()[size..], prefix.as_bytes()).unwrap();
        assert_eq!([first, second], [Tag::RowEnd, Tag::Row(Some(12), false)]);
        assert_eq!(size + more, row.len());
        let last = between(b"<row/></sheetData>", b"").unwrap();
        assert_eq!(last, (Tag::Row(None, true), 6));
        assert_eq!(between(b"</sheetData>", b""), Ok((Tag::End, 12)));
    }

    /// Gives its bytes in small pieces, and then what is wrong.
    struct Pieces<'a>(&'a [u8], bool);

    impl Read for Pieces<'_> {
        fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
            if self.0.is_empty() && std::mem::take(&mut self.1) {
                return Err(io::Error::other("a damaged part"));
            }
            let size = out.len().min(self.0.len()).min(100);
            out[..size].copy_from_slice(&self.0[..size]);
            self.0 = &self.0[size..];
            Ok(size)
        }
    }

    #[test]
    fn a_window_gives_all_bytes_before_it_tells_of_damage() {
        let cell = |i: usize| format!("<c r=\"A{}\"><v>{i}</v></c>", i + 1);
        let text: String = (0..5000).map(cell).collect::<String>() + "<c r=\"A1\"><v>";
        let mut window = Window::new(Pieces(text.as_bytes(), true));
        let mut size = 0;
        for i in 0..5000 {
            let found = window.look(|seen| {
                let cell = super::cell(seen, b"")?;
                Ok((cell.place, cell.size))
            });
            let (place, taken) = found.unwrap();
            assert_eq!(place, Some((i, 0)));
            window.consume(taken);
            size += taken;
        }
        // The last cell has no end, and what is there of it is still to be had.
        assert!(
            window
                .look(|seen| super::cell(seen, b"").map(|_| ()))
                .is_none()
        );
        assert_eq!(window.fill_buf().unwrap(), &text.as_bytes()[size..]);
        let rest = text.len() - size;
        window.consume(rest);
        assert!(window.fill_buf().is_err());
        assert!(window.fill_buf().unwrap().is_empty());
    }
}
