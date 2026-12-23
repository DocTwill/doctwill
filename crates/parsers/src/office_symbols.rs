//! Signs of symbol fonts. `w:sym` names a font and the code of a sign in it (ECMA-376 17.3.3.30), and
//! a text can stand in such a font as it is. The shared reader knows the codes of Symbol, the
//! Wingdings fonts and Webdings. For any other font it gives the letter with that code, `Bergr` for
//! `Berg` and an ornament, and it takes the text of a run for letters: `5 mg` for `5 μg`.
//!
//! The signs of other fonts are written into the text here if they are listed. The rest is left out,
//! and a notice names the fonts.
//!
//! Who has no `≤` to type underlines a `<`, and so for `≥`. These are written into the text too.
use super::{
    numbering::{attribute, next, reader},
    package::{self, Edits, Package},
};
use crate::symbol_fonts::{Font, drawn, exists, is_limit, known_to_word, unlisted};
use memchr::{memchr_iter, memmem};
use quick_xml::{
    escape::{escape, unescape},
    events::{BytesStart, Event},
};
use std::{
    collections::{BTreeSet, HashMap},
    ops::Range,
};

#[derive(Default)]
pub(super) struct Symbols {
    /// Whether the fonts hold symbols, as the font table of the document says.
    fonts: Option<HashMap<String, bool>>,
    /// The fonts whose signs are left out.
    pub(super) unknown: BTreeSet<String>,
}

impl Symbols {
    /// The edits that show the signs of a part, or take them out.
    pub(super) fn edits(&mut self, package: &mut Package<'_>, xml: &str) -> Edits {
        let mut edits = runs(xml, |name| self.holds_symbols(package, name) == Some(true));
        edits.extend(limits(xml));
        for start in memmem::find_iter(xml.as_bytes(), b"<w:sym") {
            let mut tags = reader(&xml[start..]);
            let (tag, empty) = match next(&mut tags) {
                Some(Event::Empty(tag)) => (tag, true),
                Some(Event::Start(tag)) => (tag, false),
                _ => continue,
            };
            let Some((name, code)) = symbol(&tag) else {
                continue;
            };
            let font = Font::named(&name);
            if known_to_word(&name) || font.is_none() && unlisted(code, false).is_some() {
                continue;
            }
            let sign = font.and_then(|font| font.sign(code.into()));
            if sign.is_none() && self.holds_symbols(package, &name) == Some(false) {
                continue;
            }
            if !empty && !matches!(next(&mut tags), Some(Event::End(_))) {
                continue;
            }
            let end = start + tags.buffer_position() as usize;
            let text = sign.map(|sign| text(&sign.to_string()));
            if text.is_none() {
                self.unknown.insert(name);
            }
            edits.push((start..end, text.unwrap_or_default()));
        }
        edits
    }

    fn holds_symbols(&mut self, package: &mut Package<'_>, name: &str) -> Option<bool> {
        let fonts = self.fonts.get_or_insert_with(|| fonts(package));
        fonts.get(name).copied()
    }
}

fn text(shown: &str) -> String {
    format!("<w:t xml:space=\"preserve\">{}</w:t>", escape(shown))
}

/// The font of a symbol and its code there.
fn symbol(tag: &BytesStart<'_>) -> Option<(String, u8)> {
    if tag.local_name().as_ref() != "sym" {
        return None;
    }
    let code = u32::from_str_radix(attribute(tag, "char")?.trim(), 16).ok()?;
    let code = u8::try_from(code.checked_sub(0xF000)?).ok()?;
    Some((attribute(tag, "font")?, code))
}

/// The edits that turn the letters of runs in a symbol font into the signs that Word draws.
fn runs(xml: &str, mut holds_symbols: impl FnMut(&str) -> bool) -> Edits {
    const FONTS: &str = "<w:rFonts ";
    let mut edits = Edits::new();
    let mut read = 0;
    // Most runs have such a tag, and its large letter stands nearly nowhere else.
    let begins = |at: usize| at.checked_sub("<w:r".len());
    for at in memchr_iter(b'F', xml.as_bytes()).filter_map(begins) {
        if !xml.as_bytes()[at..].starts_with(FONTS.as_bytes()) {
            continue;
        }
        // Most fonts are none of these, and their name comes first in the tag.
        let name = xml[at + FONTS.len()..].strip_prefix("w:ascii=\"");
        let name = name.and_then(|rest| rest.split('"').next());
        // What was read once is not read again.
        if at >= read && name.is_none_or(|name| Font::named(name).is_some()) {
            read = run(xml, at, &mut holds_symbols, &mut edits);
        }
    }
    edits
}

/// Reads one run from the place in its properties on that names its fonts. Gives where it stopped.
fn run(
    xml: &str,
    start: usize,
    holds_symbols: &mut impl FnMut(&str) -> bool,
    edits: &mut Edits,
) -> usize {
    let mut tags = Tags { xml, at: start };
    let Some(fonts) = tags.next() else {
        return start + 1;
    };
    // The theme wins over a name.
    let name = value(fonts, "w:ascii").filter(|_| !fonts.contains("w:asciiTheme"));
    let Some((name, font)) = name.and_then(|name| Some((name, Font::named(name)?))) else {
        return tags.at;
    };
    let known = known_to_word(name);
    let draws = exists(name) || holds_symbols(name);
    let accents = value(fonts, "w:hAnsi").and_then(Font::named) == Some(font);
    // Which characters are no signs of the font.
    let plain = |code: u32| match code {
        0x21..=0x7E => !draws,
        0xA1..=0xFF => !draws || !accents,
        _ => false,
    };
    loop {
        let Some(tag) = tags.next() else {
            return tags.at;
        };
        match kind(tag) {
            "/w:rPr" => break,
            // Arabic and Hebrew take a font of their own.
            "w:cs" | "w:rtl" if !matches!(value(tag, "w:val"), Some("0" | "false" | "off")) => {
                return tags.at;
            }
            // The properties from before a change.
            "w:rPrChange" => match xml[tags.at..].find("</w:rPrChange>") {
                Some(end) => tags.at += end,
                None => return xml.len(),
            },
            _ => {}
        }
    }
    while let Some(tag) = tags.next() {
        if kind(tag) == "w:t" && !tag.ends_with("/>") {
            let text = &xml[tags.at..];
            let text = &text[..text.find('<').unwrap_or(0)];
            let place = tags.at..tags.at + text.len();
            tags.at = place.end;
            if let Some(shown) = signs(text, font, known, plain) {
                edits.push((place, shown));
            }
            if tags.next() != Some("</w:t>") {
                break;
            }
        } else if !tag.ends_with("/>") {
            break;
        }
    }
    tags.at
}

/// What stands below a text.
#[derive(PartialEq)]
enum Below {
    Nothing,
    Line,
    /// The line belongs to a link, which begins or ends here.
    Link,
}

/// The edits that show an underlined `<` as `≤` and `>` as `≥`. The sign has to be underlined by itself:
/// where the words beside it are too, or where it is a link, it means what it says.
fn limits(xml: &str) -> Edits {
    let mut edits = Edits::new();
    let (mut last, mut read) = (0, 0);
    for at in memmem::find_iter(xml.as_bytes(), "t;") {
        let behind = &xml.as_bytes()[std::mem::replace(&mut last, at)..at];
        let before = xml[..at]
            .strip_suffix("&l")
            .or(xml[..at].strip_suffix("&g"));
        let alone = before.is_some_and(|before| before.trim_end().ends_with('>'))
            && xml[at + 2..].trim_start().starts_with('<');
        // Most signs have no line, as the properties of their run say.
        let own = |place: usize| memmem::find(&behind[place..], b"<w:u ").is_some();
        if at < read || !alone || !memmem::rfind(behind, b"<w:rPr>").is_some_and(own) {
            continue;
        }
        let begins = |at: &usize| matches!(xml.as_bytes()[read + at + "<w:p".len()], b' ' | b'>');
        let Some(begin) = memmem::rfind_iter(&xml.as_bytes()[read..at], "<w:p").find(begins) else {
            read = at;
            continue;
        };
        let (texts, end) = lines(xml, read + begin);
        read = end.max(at);
        let shown = |place: &Range<usize>| match xml[place.clone()].trim() {
            "&lt;" => Some(('<', "≤")),
            "&gt;" => Some(('>', "≥")),
            _ => None,
        };
        let text = |(place, _): &(Range<usize>, Below)| {
            let text = unescape(&xml[place.clone()]).unwrap_or_default();
            text.chars().collect::<Vec<_>>()
        };
        // The line can go on below the blanks beside the sign.
        let blank = |(place, below): &&(Range<usize>, Below)| {
            *below == Below::Line && xml[place.clone()].trim().is_empty()
        };
        let ends = |text: Option<&(Range<usize>, Below)>| {
            text.is_none_or(|(_, below)| *below == Below::Nothing)
        };
        for (i, (place, below)) in texts.iter().enumerate() {
            let (before, behind) = (&texts[..i], &texts[i + 1..]);
            if let (Below::Line, Some((angle, sign))) = (below, shown(place))
                && ends(before.iter().rev().find(|text| !blank(text)))
                && ends(behind.iter().find(|text| !blank(text)))
                && is_limit(
                    angle,
                    before
                        .iter()
                        .rev()
                        .flat_map(|part| text(part).into_iter().rev()),
                    behind.iter().flat_map(text),
                )
            {
                let start = place.start + xml[place.clone()].find('&').unwrap_or(0);
                edits.push((start..start + "&lt;".len(), sign.into()));
            }
        }
    }
    edits
}

/// The places of the texts in a paragraph, and where it ends.
fn lines(xml: &str, start: usize) -> (Vec<(Range<usize>, Below)>, usize) {
    let mut texts = Vec::new();
    let mut underlined = false;
    let mut at = start;
    while let Some(open) = xml[at..].find('<').map(|open| at + open) {
        let Some(end) = xml[open..].find('>').map(|end| open + end + 1) else {
            break;
        };
        let tag = &xml[open..end];
        at = end;
        match kind(tag) {
            "/w:p" => break,
            "w:r" => underlined = false,
            "w:u" => underlined = value(tag, "w:val").is_some_and(|line| line != "none"),
            // The properties from before a change.
            "w:rPrChange" => at += xml[at..].find("</w:rPrChange>").unwrap_or(0),
            "w:hyperlink" | "/w:hyperlink" | "w:fldChar" => texts.push((at..at, Below::Link)),
            "w:t" if !tag.ends_with("/>") => {
                at += xml[at..].find('<').unwrap_or(0);
                let below = match underlined {
                    true => Below::Line,
                    false => Below::Nothing,
                };
                texts.push((end..at, below));
            }
            _ => {}
        }
    }
    (texts, at)
}

/// The text of a run as its symbol font shows it, if that is not what it says.
fn signs(text: &str, font: Font, known: bool, plain: impl Fn(u32) -> bool) -> Option<String> {
    let text = unescape(text).ok()?;
    let show = |c: char| match u32::from(c) {
        code if plain(code) => c,
        // The shared reader has a sign for the code of each letter.
        code @ (0x21..=0x7E | 0xA1..=0xFF) if known => match font.sign(code) {
            Some(_) => char::from_u32(0xF000 + code).unwrap_or(c),
            None => c,
        },
        _ if known => c,
        _ => drawn(c.encode_utf8(&mut [0; 4]), Some(font), None)
            .chars()
            .next()
            .unwrap_or(c),
    };
    let shown: String = text.chars().map(show).collect();
    (shown != text).then(|| escape(&shown).into_owned())
}

/// Tags that follow each other with nothing but blanks between them.
struct Tags<'a> {
    xml: &'a str,
    at: usize,
}

impl<'a> Tags<'a> {
    fn next(&mut self) -> Option<&'a str> {
        let rest = self.xml[self.at..].trim_start();
        self.at = self.xml.len() - rest.len();
        let tag = &rest[..=rest.strip_prefix('<')?.find('>')? + 1];
        self.at += tag.len();
        (!tag.starts_with("<!")).then_some(tag)
    }
}

/// The name of a tag, with the slash of an end tag.
pub(super) fn kind(tag: &str) -> &str {
    let tag = tag.trim_matches(['<', '>']);
    let end = tag.find(|c: char| c.is_whitespace()).unwrap_or(tag.len());
    tag[..end].trim_end_matches('/')
}

/// The value of an attribute as it is written.
pub(super) fn value<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let mut rest = tag;
    loop {
        rest = &rest[rest.find(name)? + name.len()..];
        if let Some(value) = rest.strip_prefix("=\"") {
            return value.split_once('"').map(|(value, _)| value);
        }
    }
}

/// The fonts whose character set is known, and whether it is that of symbols, which is 2.
fn fonts(package: &mut Package<'_>) -> HashMap<String, bool> {
    let mut fonts = HashMap::new();
    let Ok(Some(table)) = package::text(package, "word/fontTable.xml") else {
        return fonts;
    };
    let mut tags = reader(&table);
    let mut font = None;
    while let Some(event) = next(&mut tags) {
        let (Event::Start(tag) | Event::Empty(tag)) = event else {
            continue;
        };
        match tag.local_name().as_ref() {
            "font" => font = attribute(&tag, "name"),
            "charset" => {
                let set = attribute(&tag, "val");
                let set = set.and_then(|set| u8::from_str_radix(set.trim(), 16).ok());
                fonts.extend(font.take().zip(set.map(|set| set == 2)));
            }
            _ => {}
        }
    }
    fonts
}
