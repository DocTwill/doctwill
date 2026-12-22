//! Which signs of a text are markup for a reader of HTML or Markdown.
//!
//! `p < 0.05 & R&D` reads the same with and without references: an HTML parser takes `<` for a tag
//! only before a letter, `/`, `!` or `?`, and `&` for a reference only before a number or a name.
//! `&lt;` in every other place is noise for people and models, so the writer of a table asks here.
use std::borrow::Cow;

/// The text with a reference in place of each sign that a reader could take for markup.
pub fn escaped(text: &str) -> Cow<'_, str> {
    if !text.contains(['&', '<']) {
        return text.into();
    }
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len() + 8);
    let mut from = 0;
    // No byte of a longer character looks like one of these.
    for (at, byte) in bytes.iter().enumerate() {
        let reference = match byte {
            b'<' if opens_tag(&bytes[at + 1..]) => "&lt;",
            b'&' if opens_reference(&bytes[at + 1..]) => "&amp;",
            _ => continue,
        };
        out.push_str(&text[from..at]);
        out.push_str(reference);
        from = at + 1;
    }
    out.push_str(&text[from..]);
    out.into()
}

/// Whether the `<` in front of `rest` can begin a tag, a comment or an address in angle brackets.
pub fn opens_tag(rest: &[u8]) -> bool {
    match rest.first() {
        Some(b'/' | b'!' | b'?') => true,
        Some(first) if first.is_ascii_alphabetic() => true,
        // `<1.2@example.org>` is a link in Markdown.
        _ => {
            let local = |b: &&u8| b.is_ascii_alphanumeric() || b".!#$%&'*+/=?^_`{|}~-".contains(b);
            let name = rest.iter().take_while(local).count();
            name > 0 && rest.get(name) == Some(&b'@')
        }
    }
}

/// Whether the `&` in front of `rest` can begin a character reference: a number, any name that a
/// semicolon ends, or one of the names that HTML also knows without it (`&copy 2020`, `&notable`).
pub fn opens_reference(rest: &[u8]) -> bool {
    if let Some(number) = rest.strip_prefix(b"#") {
        return match number {
            [b'x' | b'X', digit, ..] => digit.is_ascii_hexdigit(),
            [digit, ..] => digit.is_ascii_digit(),
            [] => false,
        };
    }
    let name = rest.iter().take_while(|b| b.is_ascii_alphanumeric());
    let length = name.count();
    if length > 0 && rest.get(length) == Some(&b';') {
        return true;
    }
    (2..=length.min(LONGEST)).any(|end| LOOSE.binary_search(&&rest[..end]).is_ok())
}

/// The longest of the names below.
const LONGEST: usize = 6;
/// The names that end without a semicolon, from the table of HTML (section 13.5), in byte order.
const LOOSE: [&[u8]; 106] = [
    b"AElig", b"AMP", b"Aacute", b"Acirc", b"Agrave", b"Aring", b"Atilde", b"Auml", b"COPY",
    b"Ccedil", b"ETH", b"Eacute", b"Ecirc", b"Egrave", b"Euml", b"GT", b"Iacute", b"Icirc",
    b"Igrave", b"Iuml", b"LT", b"Ntilde", b"Oacute", b"Ocirc", b"Ograve", b"Oslash", b"Otilde",
    b"Ouml", b"QUOT", b"REG", b"THORN", b"Uacute", b"Ucirc", b"Ugrave", b"Uuml", b"Yacute",
    b"aacute", b"acirc", b"acute", b"aelig", b"agrave", b"amp", b"aring", b"atilde", b"auml",
    b"brvbar", b"ccedil", b"cedil", b"cent", b"copy", b"curren", b"deg", b"divide", b"eacute",
    b"ecirc", b"egrave", b"eth", b"euml", b"frac12", b"frac14", b"frac34", b"gt", b"iacute",
    b"icirc", b"iexcl", b"igrave", b"iquest", b"iuml", b"laquo", b"lt", b"macr", b"micro",
    b"middot", b"nbsp", b"not", b"ntilde", b"oacute", b"ocirc", b"ograve", b"ordf", b"ordm",
    b"oslash", b"otilde", b"ouml", b"para", b"plusmn", b"pound", b"quot", b"raquo", b"reg",
    b"sect", b"shy", b"sup1", b"sup2", b"sup3", b"szlig", b"thorn", b"times", b"uacute", b"ucirc",
    b"ugrave", b"uml", b"uuml", b"yacute", b"yen", b"yuml",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_signs_that_can_be_markup_are_told_so() {
        for (rest, tag) in [
            (" 0.05", false),
            ("0.05", false),
            ("= 5", false),
            ("-", false),
            ("", false),
            ("<b>", false),
            ("é>", false),
            ("b>", true),
            ("br>", true),
            ("/td>", true),
            ("!-- x -->", true),
            ("?php", true),
            ("1.2@example.org>", true),
            ("5 kg @ home", false),
        ] {
            assert_eq!(opens_tag(rest.as_bytes()), tag, "<{rest}");
        }
        for (rest, reference) in [
            (" 6.3.4", false),
            ("", false),
            ("D", false),
            ("T Inc.", false),
            ("&", false),
            ("#", false),
            ("# 5", false),
            ("#x", false),
            ("#xg", false),
            ("yellow", false),
            ("amp;", true),
            ("lt;", true),
            ("unknown;", true),
            ("copy 2020", true),
            ("notable", true),
            ("frac12", true),
            ("#38;", true),
            ("#38", true),
            ("#x26", true),
        ] {
            assert_eq!(opens_reference(rest.as_bytes()), reference, "&{rest}");
        }
    }

    #[test]
    fn a_text_gets_references_only_for_signs_that_can_be_markup() {
        assert!(matches!(escaped("no sign"), Cow::Borrowed("no sign")));
        assert_eq!(escaped("p < 0.05 & R&D"), "p < 0.05 & R&D");
        assert_eq!(escaped("é<b>&lt;</b>é&"), "é&lt;b>&amp;lt;&lt;/b>é&");
        assert_eq!(escaped("<<a"), "<&lt;a");
    }

    #[test]
    fn the_names_stand_in_the_order_that_the_search_needs() {
        assert!(LOOSE.is_sorted());
        assert_eq!(LOOSE.iter().map(|name| name.len()).max(), Some(LONGEST));
        assert!(LOOSE.iter().all(|name| name.len() >= 2));
    }
}
