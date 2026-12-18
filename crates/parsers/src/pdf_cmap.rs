//! ToUnicode character maps, read as the PostScript tokens they are.
//!
//! pdf_oxide 0.3.78 reads a CMap line by line. When the array of a `bfrange`
//! wraps, it takes the continuation lines for ranges of their own and shifts
//! characters: `0` reads as `2`, `A` as `C`. Line ends carry no meaning in a
//! CMap, so read the tokens, and write the result in the one form every line
//! reader understands: a single entry on each line.
use doctwill_pdf::fonts::cmap::{CMap, LazyCMap, MAX_DESTINATION_DIGITS};
use std::fmt::Write;

/// Twice the two-byte code space. Only hostile input defines more.
const MAX_ENTRIES: usize = 1 << 17;
/// The library makes at most so many entries of one range.
const MAX_RANGE: usize = 10_001;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Token<'a> {
    Hex(&'a [u8]),
    Name(&'a [u8]),
    Word(&'a [u8]),
    Open,
    Close,
    Other,
}

#[derive(Clone, Copy)]
struct Tokens<'a> {
    rest: &'a [u8],
    /// A line end was passed.
    wrapped: bool,
    /// A comment was passed.
    comment: bool,
}

fn blank(c: u8) -> bool {
    matches!(c, 0 | b'\t' | b'\n' | 12 | b'\r' | b' ')
}

fn delimiter(c: u8) -> bool {
    matches!(
        c,
        b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
    )
}

impl<'a> Tokens<'a> {
    fn cut(&mut self, n: usize) -> &'a [u8] {
        let (head, rest) = self.rest.split_at(n.min(self.rest.len()));
        self.rest = rest;
        head
    }
    fn until(&self, stop: impl Fn(u8) -> bool) -> usize {
        let end = self.rest.iter().position(|&c| stop(c));
        end.unwrap_or(self.rest.len())
    }
    fn literal(&mut self) {
        let mut depth = 0usize;
        let mut escaped = false;
        for i in 0..self.rest.len() {
            match self.rest[i] {
                _ if escaped => escaped = false,
                b'\\' => escaped = true,
                b'(' => depth += 1,
                b')' => depth -= 1,
                _ => (),
            }
            if depth == 0 {
                self.cut(i + 1);
                return;
            }
        }
        self.rest = &[];
    }
    /// The next hexadecimal string. Any other token stays in place.
    fn hex(&mut self) -> Option<&'a [u8]> {
        let mut ahead = *self;
        let Some(Token::Hex(digits)) = ahead.next() else {
            self.comment |= ahead.comment;
            return None;
        };
        *self = ahead;
        Some(digits)
    }
}

impl<'a> Iterator for Tokens<'a> {
    type Item = Token<'a>;
    fn next(&mut self) -> Option<Token<'a>> {
        loop {
            match *self.rest.first()? {
                b'%' => {
                    self.comment = true;
                    let end = self.until(|c| matches!(c, b'\n' | b'\r'));
                    self.cut(end);
                }
                c if blank(c) => {
                    self.wrapped |= matches!(c, b'\n' | b'\r');
                    self.cut(1);
                }
                _ => break,
            }
        }
        Some(match self.rest[0] {
            b'<' if self.rest.get(1) != Some(&b'<') => {
                self.cut(1);
                let end = self.until(|c| c == b'>');
                let digits = self.cut(end);
                self.cut(1);
                self.wrapped |= digits.iter().any(|c| matches!(c, b'\n' | b'\r'));
                Token::Hex(digits)
            }
            b'[' => {
                self.cut(1);
                Token::Open
            }
            b']' => {
                self.cut(1);
                Token::Close
            }
            b'/' => {
                self.cut(1);
                let end = self.until(|c| blank(c) || delimiter(c));
                Token::Name(self.cut(end))
            }
            b'(' => {
                self.literal();
                Token::Other
            }
            c if delimiter(c) => {
                self.cut(1);
                Token::Other
            }
            // Broken writers omit the space in `endbfchar 100 beginbfchar`.
            c => {
                let number = c.is_ascii_digit();
                let end = self.until(|c| blank(c) || delimiter(c) || c.is_ascii_digit() != number);
                Token::Word(self.cut(end))
            }
        })
    }
}

/// The value of one to eight hexadecimal digits, and how many there are.
fn number(hex: &[u8]) -> Option<(u32, usize)> {
    let mut value = 0;
    let mut count = 0;
    for &c in hex.iter().filter(|&&c| !blank(c)) {
        count += 1;
        if count > 8 {
            return None;
        }
        value = value << 4 | (c as char).to_digit(16)?;
    }
    (count > 0).then_some((value, count))
}

/// Nearly every code stands for one character. Keep that case small, because a
/// document can define millions of codes.
#[derive(Clone, Debug, PartialEq)]
enum Text {
    One(char),
    Many(Box<str>),
}

impl Text {
    /// The character, unless it lies outside the Basic Multilingual Plane.
    fn basic(&self) -> Option<u32> {
        match self {
            Text::One(c) if *c <= '\u{ffff}' => Some(u32::from(*c)),
            _ => None,
        }
    }
    fn chars(&self) -> impl Iterator<Item = char> {
        let (one, many) = match self {
            Text::One(c) => (Some(*c), ""),
            Text::Many(text) => (None, &**text),
        };
        one.into_iter().chain(many.chars())
    }
}

/// A destination is UTF-16. Some writers shorten it to one plain code point or
/// pad that to four bytes, which no pair of text characters can look like.
fn text(hex: &[u8]) -> Option<Text> {
    // Enforce the same bound before materializing a string or expanding
    // ranges. Keep the missing slot so later entries cannot move up.
    if hex.len() > MAX_DESTINATION_DIGITS
        && hex
            .iter()
            .filter(|&&c| !blank(c))
            .nth(MAX_DESTINATION_DIGITS)
            .is_some()
    {
        return Some(Text::One('\u{fffd}'));
    }
    if let Some((value, 1..=6)) | Some((value @ 0..0x40000, 8)) = number(hex) {
        return char::from_u32(value).map(Text::One);
    }
    let digits = hex.iter().filter(|&&c| !blank(c));
    let digits: Option<Vec<_>> = digits.map(|&c| (c as char).to_digit(16)).collect();
    let digits = digits?;
    let units = digits
        .chunks(4)
        .map(|unit| unit.iter().fold(0, |n, d| n << 4 | *d as u16));
    let mut text: String = char::decode_utf16(units)
        .filter_map(Result::ok)
        .filter(|&c| c != '\u{feff}')
        .collect();
    // One glyph for a blank, a tab and a no-break space is still one space.
    if !text.is_empty() && text.trim().is_empty() {
        return Some(Text::One(' '));
    }
    text.retain(|c| !c.is_control());
    let first = text.chars().next()?;
    if text.chars().any(|c| c > '\u{ffff}') {
        // Word repeats a character beyond the basic plane for each of its
        // halves: one glyph of a formula, written "𝜋𝜋", is one 𝜋.
        if text.chars().all(|c| c == first) {
            return Some(Text::One(first));
        }
        // The library holds no other text with such a character. Keep what it
        // keeps of it, so that no part of the text changes.
        text.retain(|c| c <= '\u{ffff}');
    }
    let mut chars = text.chars();
    let first = chars.next()?;
    Some(match chars.next() {
        None => Text::One(first),
        Some(_) => Text::Many(text.into()),
    })
}

#[derive(Default)]
pub(super) struct Map {
    /// In ascending order, each code once.
    codes: Vec<((u32, usize), Text)>,
    spaces: Vec<(u32, u32, usize)>,
    vertical: bool,
    /// Also those that are not kept.
    entries: usize,
    /// What the library makes of all ranges, at most.
    ranged: usize,
    /// There are more entries than are kept, and any of them can replace one
    /// of these. Such a map says nothing for certain.
    pub cut: bool,
    /// A reader that works by line cannot follow this map.
    unsafe_by_line: bool,
}

impl Map {
    pub fn read(data: &[u8]) -> Self {
        let mut map = Self::default();
        let mut fallbacks = Self::default();
        let mut tokens = Tokens {
            rest: data,
            wrapped: false,
            comment: false,
        };
        while let Some(token) = tokens.next() {
            tokens.comment = false;
            match token {
                Token::Name(b"WMode") => {
                    map.vertical = tokens.next() == Some(Token::Word(b"1"));
                }
                Token::Word(b"begincodespacerange") => {
                    while let (Some(lo), Some(hi)) = (tokens.hex(), tokens.hex()) {
                        if let (Some((lo, a)), Some((hi, b))) = (number(lo), number(hi)) {
                            map.spaces.push((lo, hi, a.max(b).div_ceil(2)));
                        }
                    }
                }
                Token::Word(b"beginbfchar") => map.characters(&mut tokens),
                Token::Word(b"beginbfrange") => map.ranges(&mut tokens),
                Token::Word(b"beginnotdefrange") => {
                    while let (Some(lo), Some(hi)) = (tokens.hex(), tokens.hex()) {
                        let Some(to) = tokens.hex() else { break };
                        if let (Some(lo), Some(hi), Some(to)) = (number(lo), number(hi), text(to)) {
                            map.ranged += MAX_RANGE.min((hi.0.saturating_sub(lo.0) as usize) + 1);
                            for code in lo.0..=hi.0 {
                                if !fallbacks.insert(code, lo.1.div_ceil(2), to.clone()) {
                                    break;
                                }
                            }
                        }
                    }
                }
                _ => continue,
            }
            map.unsafe_by_line |= tokens.comment;
        }
        map.entries += fallbacks.entries;
        map.cut |= fallbacks.cut;
        // A later definition replaces an earlier one, and any a fallback.
        let mut codes = fallbacks.codes;
        codes.append(&mut map.codes);
        // A mixed codespace may give <20> and <0020> different text.
        // Keep the source widths across verification and any rewrite.
        let width = map.width();
        if !map.spaces.iter().any(|s| s.2 != width) {
            for ((_, bytes), _) in &mut codes {
                *bytes = width;
            }
        }
        codes.sort_by_key(|entry| entry.0);
        codes.reverse();
        codes.dedup_by_key(|entry| entry.0);
        codes.reverse();
        map.codes = codes;
        map
    }

    /// False when the map is full.
    fn insert(&mut self, code: u32, width: usize, text: Text) -> bool {
        self.entries += 1;
        self.cut |= self.entries > MAX_ENTRIES;
        if !self.cut {
            self.codes.push(((code, width), text));
        }
        !self.cut
    }

    fn characters(&mut self, tokens: &mut Tokens) {
        while let Some(from) = tokens.hex() {
            tokens.wrapped = false;
            let mut ahead = *tokens;
            let to = match ahead.next() {
                Some(Token::Hex(to)) => text(to),
                Some(Token::Name(_)) => None,
                _ => return,
            };
            *tokens = ahead;
            self.unsafe_by_line |= tokens.wrapped;
            if let (Some((code, digits)), Some(to)) = (number(from), to) {
                self.insert(code, digits.div_ceil(2), to);
            }
        }
    }

    fn ranges(&mut self, tokens: &mut Tokens) {
        while let Some(lo) = tokens.hex() {
            tokens.wrapped = false;
            let Some(hi) = tokens.hex() else { return };
            let width = number(lo).map_or(0, |(_, n)| n.div_ceil(2));
            let mut codes = match (number(lo), number(hi)) {
                (Some((lo, a)), Some((hi, b))) if a.div_ceil(2) == b.div_ceil(2) => {
                    lo..hi.saturating_add(1)
                }
                _ => 0..0,
            };
            let mut ahead = *tokens;
            match ahead.next() {
                Some(Token::Hex(to)) => {
                    self.ranged += MAX_RANGE.min(codes.len());
                    let to = text(to);
                    let mut head: String = to.iter().flat_map(Text::chars).collect();
                    if let Some(last) = head.pop() {
                        for (step, code) in codes.enumerate() {
                            // Skip the surrogates, stop behind the last plane.
                            let next = if last == '\u{fffd}' {
                                0xfffd
                            } else {
                                u32::from(last).saturating_add(step as u32)
                            };
                            let Some(last) = char::from_u32(next) else {
                                if next > 0x10ffff {
                                    break;
                                }
                                continue;
                            };
                            let text = if head.is_empty() {
                                Text::One(last)
                            } else {
                                Text::Many(format!("{head}{last}").into())
                            };
                            if !self.insert(code, width, text) {
                                break;
                            }
                        }
                    }
                }
                Some(Token::Open) => loop {
                    match ahead.next() {
                        Some(Token::Hex(to)) => {
                            if let (Some(code), Some(to)) = (codes.next(), text(to)) {
                                self.insert(code, width, to);
                            }
                        }
                        Some(Token::Name(_)) => {
                            codes.next();
                        }
                        Some(Token::Close | Token::Word(_)) | None => break,
                        Some(Token::Open | Token::Other) => (),
                    }
                },
                _ => return,
            }
            *tokens = ahead;
            self.unsafe_by_line |= tokens.wrapped;
        }
    }

    pub fn len(&self) -> usize {
        self.entries
    }

    /// The most entries that the library makes of this map.
    pub fn expanded(&self) -> usize {
        self.entries.saturating_add(self.ranged)
    }

    /// Two bytes for each code when any of the code spaces is that wide.
    fn width(&self) -> usize {
        let widest = self.spaces.iter().map(|s| s.2).max();
        widest.unwrap_or(1).min(2)
    }

    fn agrees(&self, other: &CMap) -> bool {
        usize::from(other.code_width) == self.width()
            && other.wmode == u8::from(self.vertical)
            && self.codes.iter().all(|((code, width), text)| {
                other
                    .get_with_width(*code, *width)
                    .is_some_and(|known| known.chars().eq(text.chars()))
            })
    }

    /// Whether the library reads other characters than the map defines.
    pub fn misread(&self, data: &[u8]) -> bool {
        !self.codes.is_empty()
            && (self.unsafe_by_line
                || !LazyCMap::new(data.to_vec())
                    .get()
                    .is_some_and(|other| self.agrees(&other)))
    }

    /// The same map with one entry on each line and at most 100 in a section.
    pub fn write(&self) -> Vec<u8> {
        let mut spaces = Vec::new();
        for &(lo, hi, width) in &self.spaces {
            let digits = width * 2;
            spaces.push(format!("<{lo:0digits$X}> <{hi:0digits$X}>"));
        }
        let (mut characters, mut ranges) = (Vec::new(), Vec::new());
        let mut codes = self.codes.iter().peekable();
        while let Some(((first, width), text)) = codes.next() {
            let hex = |code: u32| format!("{code:0width$X}", width = *width * 2);
            let mut last = *first;
            let mut to = text.basic();
            // Neither the code nor the character may carry out of its low byte.
            while let Some(c) = to
                && (last & 0xff) != 0xff
                && (c & 0xff) != 0xff
                && codes
                    .next_if(|((code, w), text)| {
                        *w == *width && *code == last + 1 && text.basic() == Some(c + 1)
                    })
                    .is_some()
            {
                last += 1;
                to = Some(c + 1);
            }
            let mut line = format!("<{}> ", hex(*first));
            if last > *first {
                let _ = write!(line, "<{}> ", hex(last));
            }
            line.push('<');
            for c in text.chars() {
                for unit in c.encode_utf16(&mut [0; 2]) {
                    let _ = write!(line, "{unit:04X}");
                }
            }
            line.push('>');
            if last > *first {
                ranges.push(line);
            } else {
                characters.push(line);
            }
        }
        let mut out =
            String::from("/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n");
        if self.vertical {
            out.push_str("/WMode 1 def\n");
        }
        for (kind, lines) in [
            ("codespacerange", spaces),
            ("bfchar", characters),
            ("bfrange", ranges),
        ] {
            for section in lines.chunks(100) {
                let _ = writeln!(out, "{} begin{kind}", section.len());
                for line in section {
                    out.push_str(line);
                    out.push('\n');
                }
                let _ = writeln!(out, "end{kind}");
            }
        }
        out.push_str("endcmap\nend\nend\n");
        out.into_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(body: &str) -> Map {
        Map::read(body.as_bytes())
    }

    fn pairs(map: &Map) -> Vec<(u32, String)> {
        let codes = map.codes.iter();
        codes
            .map(|((c, _), text)| (*c, text.chars().collect()))
            .collect()
    }

    fn known<const N: usize>(pairs: [(u32, &str); N]) -> Vec<(u32, String)> {
        pairs.map(|(code, text)| (code, text.into())).into()
    }

    #[test]
    fn every_layout_gives_the_same_map() {
        let styles = [" ", "\n", "\r", "\r\n", "\t", "%<05>]\n", ""];
        for sep in styles {
            let map = read(&format!(
                "1 begincodespacerange{sep}<0000>{sep}<FFFF>{sep}endcodespacerange\n\
                 1 beginbfrange{sep}<0001>{sep}<0004>{sep}[<00 41>{sep}<0030>{sep}<00660069>{sep}\
                 <D83DDE00>]{sep}endbfrange1 beginbfchar{sep}<0009>{sep}<0042>{sep}endbfchar"
            ));
            let expected = known([(1, "A"), (2, "0"), (3, "fi"), (4, "\u{1f600}"), (9, "B")]);
            assert_eq!(pairs(&map), expected, "{sep:?}");
            assert_eq!(map.width(), 2);
            let again = Map::read(&map.write());
            assert_eq!(pairs(&again), expected);
            assert!(!again.misread(&map.write()), "{sep:?}");
        }
    }

    #[test]
    fn a_map_the_library_reads_correctly_stays() {
        let plain = "1 begincodespacerange\n<00> <FF>\nendcodespacerange\n\
            2 beginbfrange\n<01> <03> <0041>\n<04> <05> [<0039> <0030>]\nendbfrange\n\
            1 beginbfchar\n<10> <0020>\nendbfchar\n";
        assert!(!read(plain).misread(plain.as_bytes()));
        // Text that the library cannot hold whole reads as it reads it.
        let mixed = "1 begincodespacerange\n<00> <FF>\nendcodespacerange\n\
            3 beginbfchar\n<01> <0061D835DF0B>\n<02> <D83DDC4DD83CDFFD>\n<03> <0042>\nendbfchar\n";
        assert!(!read(mixed).misread(mixed.as_bytes()));
        for other in [
            plain.replace("<0039> <0030>", "<0039>\n<0030>"),
            plain.replace("<03> <0041>\n", "<03> <0041> "),
        ] {
            assert_eq!(pairs(&read(&other)), pairs(&read(plain)));
            assert!(read(&other).misread(other.as_bytes()), "{other}");
        }
        // Nothing to correct without a single readable entry.
        for empty in [
            "",
            "beginbfchar <01> /space endbfchar",
            "%beginbfchar <01> <41>",
        ] {
            assert!(!read(empty).misread(empty.as_bytes()));
        }
    }

    #[test]
    fn codes_have_one_to_four_bytes() {
        for (code, value) in [
            ("1", 1),
            ("7F", 0x7f),
            ("8140", 0x8140),
            ("8EA1A1", 0x8ea1a1),
        ] {
            let map = read(&format!("beginbfchar <{code}>\n<4E00> endbfchar"));
            assert_eq!(pairs(&map), known([(value, "\u{4e00}")]));
        }
        let map = read("beginbfrange <FFFFFFFE> <FFFFFFFF> <0041> endbfrange");
        assert_eq!(pairs(&map), known([(0xffff_fffe, "A")]));
        assert!(
            read("beginbfchar <0123456789> <0041> endbfchar")
                .codes
                .is_empty()
        );
    }

    #[test]
    fn destinations_follow_the_standard_and_common_shortcuts() {
        for (hex, expected) in [
            ("41", Some("A")),
            ("1D44E", Some("\u{1d44e}")),
            ("00000041", Some("A")),
            ("D835DC4E", Some("\u{1d44e}")),
            // The pair a word processor writes twice is one character.
            ("D835DC4ED835DC4E", Some("\u{1d44e}")),
            // Other text with such characters keeps what the library keeps.
            ("D83DDC4DD83CDFFD", None),
            ("0061D835DF0B", Some("a")),
            ("D835DF0BD835DF0F", None),
            ("FEFF0041", Some("A")),
            ("0009000D00A0", Some(" ")),
            ("0041000A0042", Some("AB")),
            ("", None),
            ("XY", None),
            ("D800D800D800", None),
        ] {
            let found = text(hex.as_bytes()).map(|text| text.chars().collect::<String>());
            assert_eq!(found.as_deref(), expected, "{hex}");
        }
        // A scalar range steps over the surrogates and ends with Unicode.
        let map = read("beginbfrange <01> <02> <D7FF> <03> <04> <DBFFDFFF> endbfrange");
        assert_eq!(pairs(&map), known([(1, "\u{d7ff}"), (3, "\u{10ffff}")]));
    }

    #[test]
    fn later_entries_win_and_fallbacks_never_do() {
        let map = read(
            "beginnotdefrange <01> <03> <0020> endnotdefrange \
             beginbfchar <02> <0041> <02> <0042> endbfchar",
        );
        assert_eq!(pairs(&map), known([(1, " "), (2, "B"), (3, " ")]));
    }

    #[test]
    fn broken_and_endless_maps_stop() {
        for body in [
            "beginbfrange <00000000> <FFFFFFFF> <0041>",
            "beginnotdefrange <00000000> <FFFFFFFF> <0041>",
            &format!(
                "beginbfrange <0000> <FFFF> [{}",
                "<0041>".repeat(MAX_ENTRIES + 9)
            ),
            &"beginbfrange <0000> <FFFF> <0041> endbfrange ".repeat(99),
        ] {
            let map = read(body);
            assert!(map.codes.len() <= MAX_ENTRIES);
            assert!(map.write().len() < MAX_ENTRIES * 32);
        }
        // An end before its start covers nothing. What follows still counts.
        let map = read("beginbfrange <05> <01> <0041> <06> <06> <0042> endbfrange");
        assert_eq!(pairs(&map), known([(6, "B")]));
        for body in [
            "beginbfrange <01",
            "beginbfrange <01> <02> [<0041",
            "(((",
            "/",
            "<<<",
        ] {
            assert!(read(body).codes.len() < 2);
        }
    }

    #[test]
    fn vertical_writing_survives() {
        let map = read("/WMode 1 def beginbfchar\n<01>\n<3042>\nendbfchar");
        assert!(map.vertical && Map::read(&map.write()).vertical);
    }
}
