//! The character encoding that a markup file names for itself.
use encoding_rs::{Encoding, ISO_2022_JP, UTF_8, UTF_16BE, UTF_16LE, WINDOWS_1252, X_USER_DEFINED};
use regex::bytes::Regex;
use std::{ops::Range, sync::LazyLock};

/// Declarations stand in the head of a file. Browsers look at the first
/// 1,024 bytes; long scripts and styles before the declaration need more.
const PRESCAN: usize = 8192;

/// The encoding in the XML declaration, which comes first in the file.
static XML: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"\A\s*<\?xml\s[^>]*?\bencoding\s*=\s*["']([A-Za-z][A-Za-z0-9._:-]*)["']"#)
        .expect("valid pattern")
});
/// The bytes that separate the attributes of a tag.
const SPACE: &[u8] = b"\t\n\x0c\r ";
/// Elements whose content HTML reads as text, never as tags: a `meta` that a
/// script writes is no declaration of the page.
const TEXT_ONLY: [&[u8]; 4] = [b"script", b"style", b"textarea", b"title"];

/// The encoding of a file without a byte order mark, when the file itself
/// proves it: UTF-16 by the bytes of its first sign, or a declaration that the
/// bytes need because they are not UTF-8. Text that is valid UTF-8 stays
/// UTF-8, as before, whatever an old declaration says; only ISO-2022-JP, which
/// uses no byte above 127, is told apart by its escape sequences.
pub(crate) fn declared(bytes: &[u8]) -> Option<&'static Encoding> {
    match bytes {
        [0x3c, 0, 0x3f, 0, ..] => return Some(UTF_16LE),
        [0, 0x3c, 0, 0x3f, ..] => return Some(UTF_16BE),
        _ => {}
    }
    let head = &bytes[..bytes.len().min(PRESCAN)];
    let encoding = match XML.captures(head) {
        Some(found) => Encoding::for_label(found.get(1)?.as_bytes())?,
        // Both ways to name an encoding have this word.
        None => find(head, b"charset").and_then(|_| prescan(head))?,
    };
    // A declaration read as ASCII cannot mean UTF-16, which HTML reads as
    // UTF-8. x-user-defined, made for scripts that fetch binary data, means
    // windows-1252 in a document, as browsers read it.
    let encoding = match encoding.output_encoding() {
        named if named == X_USER_DEFINED => WINDOWS_1252,
        named => named,
    };
    if encoding == UTF_8 {
        return None;
    }
    if encoding == ISO_2022_JP && bytes.contains(&0x1b) {
        return Some(encoding);
    }
    std::str::from_utf8(bytes).is_err().then_some(encoding)
}

/// The encoding that the `meta` elements of a page declare, found as browsers
/// find it before they parse (WHATWG HTML, "prescan a byte stream to determine
/// its encoding"): the `charset` attribute, or a `content` such as
/// `text/html; charset=big5` together with `http-equiv="content-type"`.
/// Comments and the content of scripts, styles and titles are skipped.
fn prescan(head: &[u8]) -> Option<&'static Encoding> {
    let mut at = 0;
    while at < head.len() {
        let rest = &head[at..];
        if rest.starts_with(b"<!--") {
            // The comment ends at the first `-->`, which may reuse the dashes of `<!--`.
            at += find(&rest[2..], b"-->").map_or(rest.len(), |end| end + 5);
            continue;
        }
        let closing = rest.get(1) == Some(&b'/');
        let name = &rest[1 + usize::from(closing)..];
        if rest[0] != b'<' || !name.first().is_some_and(u8::is_ascii_alphabetic) {
            // `<!`, `</` and `<?` that open no element end at the next `>`.
            if rest.starts_with(b"<!") || rest.starts_with(b"</") || rest.starts_with(b"<?") {
                at += find(rest, b">").unwrap_or(rest.len());
            }
            at += 1;
            continue;
        }
        let end = name
            .iter()
            .position(|b| SPACE.contains(b) || *b == b'>' || *b == b'/')
            .unwrap_or(name.len());
        let tag = &name[..end];
        at += 1 + usize::from(closing) + end;
        if !closing && tag.eq_ignore_ascii_case(b"meta") && head.get(at) != Some(&b'>') {
            if let Some(encoding) = meta(head, &mut at) {
                return Some(encoding);
            }
        } else {
            while places(head, &mut at).is_some() {}
        }
        if !closing && TEXT_ONLY.iter().any(|text| tag.eq_ignore_ascii_case(text)) {
            at += close(&head[at..], tag).unwrap_or(head.len() - at);
            continue;
        }
        at += 1;
    }
    None
}

/// The encoding a `meta` element declares, read from its attributes on.
fn meta(head: &[u8], at: &mut usize) -> Option<&'static Encoding> {
    let (mut pragma, mut seen) = (false, [false; 3]);
    // Whether the encoding counts only with http-equiv, and the encoding,
    // None while unknown or not named.
    let mut charset: Option<(bool, Option<&'static Encoding>)> = None;
    while let Some((name, value)) = attribute(head, at) {
        // Only the first of attributes with the same name counts.
        let Some(kind) = [&b"http-equiv"[..], b"content", b"charset"]
            .iter()
            .position(|known| *known == name)
        else {
            continue;
        };
        if std::mem::replace(&mut seen[kind], true) {
            continue;
        }
        match kind {
            0 => pragma = value == b"content-type",
            1 => {
                if let (None, Some(encoding)) = (charset, content(&value)) {
                    charset = Some((true, Some(encoding)));
                }
            }
            _ => charset = Some((false, Encoding::for_label(&value))),
        }
    }
    match charset? {
        (true, _) if !pragma => None,
        (_, encoding) => encoding,
    }
}

/// The encoding named in the `content` of a `meta` element, as in
/// `text/html; charset="big5"` (WHATWG HTML, "extracting a character encoding
/// from a meta element").
fn content(value: &[u8]) -> Option<&'static Encoding> {
    let mut at = 0;
    loop {
        at += find(&value[at..], b"charset")? + 7;
        let skip = |at: usize| {
            at + value[at..]
                .iter()
                .take_while(|b| b.is_ascii_whitespace())
                .count()
        };
        at = skip(at);
        if value.get(at) != Some(&b'=') {
            continue;
        }
        let rest = &value[skip(at + 1)..];
        return match *rest.first()? {
            quote @ (b'"' | b'\'') => {
                let end = rest[1..].iter().position(|b| *b == quote)?;
                Encoding::for_label(&rest[1..1 + end])
            }
            _ => {
                let end = rest
                    .iter()
                    .position(|b| b.is_ascii_whitespace() || *b == b';')
                    .unwrap_or(rest.len());
                Encoding::for_label(&rest[..end])
            }
        };
    }
}

/// The next attribute of a tag and its value, both in lower case, as the
/// prescan reads them. None at the end of the tag or of the bytes; `at` then
/// stands on the `>`.
pub(super) fn attribute(bytes: &[u8], at: &mut usize) -> Option<(Vec<u8>, Vec<u8>)> {
    let (name, value) = places(bytes, at)?;
    Some((
        bytes[name].to_ascii_lowercase(),
        bytes[value].to_ascii_lowercase(),
    ))
}

/// Where the name and the value of the next attribute stand.
fn places(bytes: &[u8], at: &mut usize) -> Option<(Range<usize>, Range<usize>)> {
    let byte = |at: usize| bytes.get(at).copied();
    let space = |at: &mut usize| {
        while byte(*at).is_some_and(|b| SPACE.contains(&b)) {
            *at += 1;
        }
    };
    while byte(*at).is_some_and(|b| SPACE.contains(&b) || b == b'/') {
        *at += 1;
    }
    if byte(*at)? == b'>' {
        return None;
    }
    let start = *at;
    let name = loop {
        match byte(*at)? {
            b'=' if *at > start => break start..*at,
            b if SPACE.contains(&b) => {
                let name = start..*at;
                space(at);
                if byte(*at)? != b'=' {
                    return Some((name, 0..0));
                }
                break name;
            }
            b'/' | b'>' => return Some((start..*at, 0..0)),
            _ => *at += 1,
        }
    };
    *at += 1;
    space(at);
    match byte(*at)? {
        quote @ (b'"' | b'\'') => {
            let start = *at + 1;
            let Some(length) = memchr::memchr(quote, &bytes[start..]) else {
                *at = bytes.len();
                return None;
            };
            *at = start + length + 1;
            return Some((name, start..start + length));
        }
        b'>' => return Some((name, 0..0)),
        _ => {}
    }
    let start = *at;
    while !byte(*at).is_some_and(|b| SPACE.contains(&b) || b == b'>') {
        byte(*at)?;
        *at += 1;
    }
    Some((name, start..*at))
}

/// Where the end tag of a text-only element begins, such as `</script>`.
pub(super) fn close(text: &[u8], tag: &[u8]) -> Option<usize> {
    let mut at = 0;
    loop {
        at += find(&text[at..], b"</")?;
        let rest = &text[at + 2..];
        if rest.len() >= tag.len()
            && rest[..tag.len()].eq_ignore_ascii_case(tag)
            && rest
                .get(tag.len())
                .is_none_or(|b| SPACE.contains(b) || *b == b'>' || *b == b'/')
        {
            return Some(at);
        }
        at += 2;
    }
}

/// The first place of `needle` in `bytes`, in any case of ASCII letters.
fn find(bytes: &[u8], needle: &[u8]) -> Option<usize> {
    let first = needle.first()?;
    memchr::memchr2_iter(
        first.to_ascii_lowercase(),
        first.to_ascii_uppercase(),
        bytes,
    )
    .find(|&at| {
        let word = bytes[at..].get(..needle.len());
        word.is_some_and(|word| word.eq_ignore_ascii_case(needle))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The attributes sign by sign, as the standard describes the reading.
    fn slowly(bytes: &[u8], at: &mut usize) -> Option<(Vec<u8>, Vec<u8>)> {
        let byte = |at: usize| bytes.get(at).map(u8::to_ascii_lowercase);
        let space = |b: u8| SPACE.contains(&b);
        while byte(*at).is_some_and(|b| space(b) || b == b'/') {
            *at += 1;
        }
        if byte(*at)? == b'>' {
            return None;
        }
        let (mut name, mut value) = (vec![], vec![]);
        while !(byte(*at)? == b'=' && !name.is_empty()) {
            match byte(*at)? {
                b if space(b) => {
                    while byte(*at).is_some_and(space) {
                        *at += 1;
                    }
                    if byte(*at)? != b'=' {
                        return Some((name, value));
                    }
                    break;
                }
                b'/' | b'>' => return Some((name, value)),
                b => name.push(b),
            }
            *at += 1;
        }
        *at += 1;
        while byte(*at).is_some_and(space) {
            *at += 1;
        }
        let quote = byte(*at).filter(|b| matches!(b, b'"' | b'\''));
        *at += usize::from(quote.is_some());
        loop {
            match (quote, byte(*at)?) {
                (Some(quote), b) if b == quote => {
                    *at += 1;
                    return Some((name, value));
                }
                (None, b) if space(b) || b == b'>' => return Some((name, value)),
                (_, b) => value.push(b),
            }
            *at += 1;
        }
    }

    #[test]
    fn attributes_are_those_of_a_reading_sign_by_sign() {
        let signs = b" \t\n/>='\"Aa=<x\xe9\" ";
        let (mut seed, mut read) = (7_u32, 0);
        for _ in 0..40_000 {
            let text: Vec<u8> = (0..14)
                .map(|_| {
                    seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                    signs[(seed >> 16) as usize % signs.len()]
                })
                .collect();
            let (mut quick, mut slow) = (0, 0);
            loop {
                let found = attribute(&text, &mut quick);
                assert_eq!(found, slowly(&text, &mut slow), "{text:?}");
                assert_eq!(quick, slow, "{text:?}");
                if found.is_none() {
                    break;
                }
                read += 1;
            }
        }
        assert!(read > 40_000, "{read}");
    }

    #[test]
    fn words_are_found_in_any_case() {
        for (text, needle, at) in [
            ("a cCharSet=", "charset", Some(3)),
            ("charse", "charset", None),
            ("", "charset", None),
            ("<<</p", "</", Some(2)),
            ("a--b-->", "-->", Some(4)),
        ] {
            assert_eq!(find(text.as_bytes(), needle.as_bytes()), at, "{text}");
        }
    }

    #[test]
    fn a_page_without_the_word_names_no_encoding() {
        let page = |head: &str| {
            let mut page = format!("<html><head>{head}</head><body>").into_bytes();
            page.extend(b"Stra\xdfe</body></html>");
            page
        };
        for named in [
            "<meta charset=windows-1252>",
            "<META CharSet = 'windows-1252'>",
            "<link rel=x href='a>b'><meta http-equiv=content-type content='text/html; CHARSET=latin1'>",
        ] {
            assert_eq!(declared(&page(named)), Some(WINDOWS_1252), "{named}");
        }
        for nameless in [
            "<meta name=a content=windows-1252>",
            "<title><meta charset=latin1></title>",
            "<meta chars et=latin1>",
        ] {
            assert_eq!(declared(&page(nameless)), None, "{nameless}");
        }
    }
}
