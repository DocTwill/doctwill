//! XHTML, and HTML kept inside XML. An HTML parser ignores `/>`, CDATA marks
//! and name prefixes, so documents that follow XML rules are rewritten first.
use htmd::HtmlToMarkdown;
use std::collections::HashMap;

pub(super) const NAMESPACE: &str = "http://www.w3.org/1999/xhtml";
/// Vocabularies an HTML parser knows, by the names they have without prefix.
const KNOWN: [&str; 3] = [
    NAMESPACE,
    "http://www.w3.org/2000/svg",
    "http://www.w3.org/1998/Math/MathML",
];

enum Token<'a> {
    Text(&'a str),
    /// Characters of a CDATA section.
    Data(&'a str),
    Open {
        name: &'a str,
        attributes: &'a str,
        empty: bool,
    },
    Close(&'a str),
    Doctype,
    /// A comment or processing instruction.
    Other,
}

/// Tokens of well-formed markup. Anything else yields one `None`.
struct Tokens<'a>(&'a str);

impl<'a> Tokens<'a> {
    fn until(&mut self, start: usize, end: &str) -> Option<&'a str> {
        let (value, rest) = self.0[start..].split_once(end)?;
        self.0 = rest;
        Some(value)
    }

    fn doctype(&mut self) -> Option<Token<'a>> {
        let text = self.0;
        let (mut at, mut subset) = (0, false);
        while let Some(c) = text.as_bytes().get(at) {
            match c {
                b'"' | b'\'' => at += 1 + text[at + 1..].find(*c as char)?,
                b'<' if text[at..].starts_with("<!--") => at += 6 + text[at + 4..].find("-->")?,
                b'[' => subset = true,
                b']' => subset = false,
                b'>' if !subset => {
                    self.0 = &text[at + 1..];
                    return Some(Token::Doctype);
                }
                _ => {}
            }
            at += 1;
        }
        None
    }

    fn tag(&mut self) -> Option<Token<'a>> {
        let text = &self.0[1..];
        let mut quote = None;
        let end = text.bytes().position(|c| {
            match (quote, c) {
                (Some(open), _) if open == c => quote = None,
                (None, b'"' | b'\'') => quote = Some(c),
                (None, b'>' | b'<') => return true,
                _ => {}
            }
            false
        })?;
        self.0 = text[end..].strip_prefix('>')?;
        let raw = text[..end].trim_end();
        let close = raw.strip_prefix('/');
        let empty = raw.ends_with('/');
        let body = close.unwrap_or(raw.strip_suffix('/').unwrap_or(raw));
        let length = body
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '=' | '/'))
            .unwrap_or(body.len());
        let (name, attributes) = body.split_at(length);
        if !name.starts_with(|c: char| c.is_alphabetic() || c == '_') {
            return None;
        }
        if close.is_some() {
            return attributes.is_empty().then_some(Token::Close(name));
        }
        Some(Token::Open {
            name,
            attributes,
            empty,
        })
    }
}

impl<'a> Iterator for Tokens<'a> {
    type Item = Option<Token<'a>>;

    fn next(&mut self) -> Option<Self::Item> {
        let text = self.0;
        if text.is_empty() {
            return None;
        }
        let token = if !text.starts_with('<') {
            let (value, rest) = text.split_at(text.find('<').unwrap_or(text.len()));
            self.0 = rest;
            Some(Token::Text(value))
        } else if text.starts_with("<!--") {
            self.until(4, "-->").map(|_| Token::Other)
        } else if text.starts_with("<![CDATA[") {
            self.until(9, "]]>").map(Token::Data)
        } else if text.starts_with("<?") {
            self.until(2, "?>").map(|_| Token::Other)
        } else if text.starts_with("<!") {
            self.doctype()
        } else {
            self.tag()
        };
        if token.is_none() {
            self.0 = "";
        }
        Some(token)
    }
}

pub(super) fn void(tag: &str) -> bool {
    matches!(
        tag,
        "area"
            | "base"
            | "br"
            | "col"
            | "embed"
            | "hr"
            | "img"
            | "input"
            | "link"
            | "meta"
            | "param"
            | "source"
            | "track"
            | "wbr"
    )
}

/// The same document for an HTML parser, or None if its tags do not nest as
/// XML requires. Such a page only claims to be XHTML, and HTML rules repair it.
/// `prefixes` lists those a fragment inherits.
pub(super) fn rewrite(text: &str, prefixes: &[&str]) -> Option<String> {
    let mut prefixes: Vec<String> = prefixes.iter().map(|p| format!("{p}:")).collect();
    let mut result = String::with_capacity(text.len() + text.len() / 16);
    let mut open = vec![];
    for token in Tokens(text) {
        match token? {
            Token::Text(value) => result.push_str(value),
            Token::Data(value) => {
                result.push_str(&value.replace('&', "&amp;").replace('<', "&lt;"));
            }
            Token::Doctype => result.push_str("<!DOCTYPE html>"),
            Token::Other => {}
            Token::Open {
                name,
                attributes,
                empty,
            } => {
                for part in attributes.split("xmlns:").skip(1) {
                    let Some((prefix, uri)) = part.split_once('=') else {
                        continue;
                    };
                    let uri = uri.trim_start().get(1..).unwrap_or_default();
                    let known = KNOWN.iter().any(|known| {
                        uri.strip_prefix(known)
                            .is_some_and(|rest| rest.starts_with(['"', '\'']))
                    });
                    if known && prefixes.len() < 16 {
                        prefixes.push(format!("{}:", prefix.trim()));
                    }
                }
                let local = prefixes
                    .iter()
                    .find_map(|prefix| name.strip_prefix(prefix.as_str()))
                    .unwrap_or(name);
                result.push('<');
                result.push_str(local);
                result.push_str(attributes);
                result.push('>');
                if !empty {
                    open.push((name, local));
                } else if !void(local) {
                    result.push_str(&format!("</{local}>"));
                }
            }
            Token::Close(name) => {
                let (_, local) = open.pop().filter(|(last, _)| *last == name)?;
                if !void(local) {
                    result.push_str(&format!("</{local}>"));
                }
            }
        }
    }
    open.is_empty().then_some(result)
}

/// The prefixes bound to HTML, SVG and MathML at this element.
pub(super) fn prefixes<'a>(node: crate::tree::Node<'a, 'a>) -> Vec<&'a str> {
    KNOWN
        .into_iter()
        .filter_map(|uri| node.lookup_prefix(uri))
        .collect()
}

fn block(tag: &str) -> bool {
    matches!(
        tag,
        "p" | "div"
            | "ul"
            | "ol"
            | "dl"
            | "table"
            | "blockquote"
            | "pre"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "figure"
            | "section"
            | "article"
    )
}

fn inline(tag: &str) -> bool {
    matches!(
        tag,
        "a" | "abbr"
            | "b"
            | "big"
            | "button"
            | "caption"
            | "center"
            | "cite"
            | "code"
            | "colgroup"
            | "del"
            | "em"
            | "figcaption"
            | "font"
            | "footer"
            | "header"
            | "i"
            | "iframe"
            | "ins"
            | "kbd"
            | "mark"
            | "nav"
            | "picture"
            | "q"
            | "s"
            | "samp"
            | "script"
            | "small"
            | "span"
            | "strike"
            | "strong"
            | "style"
            | "sub"
            | "sup"
            | "time"
            | "tt"
            | "u"
            | "var"
            | "video"
    )
}

/// Elements whose end tag may be left out.
fn optional(tag: &str) -> bool {
    matches!(
        tag,
        "p" | "li" | "dt" | "dd" | "tr" | "td" | "th" | "thead" | "tbody" | "tfoot"
    )
}

/// Whether a value is HTML source, as feeds and content systems store it.
/// Every tag must be an HTML one and they must nest. Where the place of the
/// value says that it holds HTML, any such tag counts. Elsewhere emphasis
/// alone does not, and neither does a lone tag as in `use <p> for paragraphs`.
pub(super) fn markup(text: &str, declared: bool) -> bool {
    if !declared && !text.contains("</") && !text.contains("<img") {
        return false;
    }
    let mut open: Vec<String> = vec![];
    let (mut tags, mut found) = (false, false);
    for token in Tokens(text) {
        match token {
            Some(Token::Open {
                name,
                attributes,
                empty,
            }) => {
                let tag = name.to_ascii_lowercase();
                let known = void(&tag) || block(&tag) || inline(&tag) || optional(&tag);
                if !known || open.len() > 160 {
                    return false;
                }
                found |= tag == "img" && attributes.contains("src")
                    || tag == "a" && attributes.contains("href") && !empty;
                if !empty && !void(&tag) {
                    open.push(tag);
                }
                tags = true;
            }
            Some(Token::Close(name)) => {
                let tag = name.to_ascii_lowercase();
                let Some(at) = open.iter().rposition(|last| *last == tag) else {
                    return false;
                };
                if !open[at + 1..].iter().all(|last| optional(last)) {
                    return false;
                }
                found |= block(&tag);
                open.truncate(at);
            }
            Some(Token::Doctype) | None => return false,
            Some(_) => {}
        }
    }
    (found || declared && tags) && open.iter().all(|last| optional(last))
}

/// Replace the names HTML gives to characters, such as `&nbsp;`, by character
/// references. XML defines them in an external DTD, which is never fetched.
pub(super) fn entities(text: &str) -> Option<(String, usize)> {
    let converter = HtmlToMarkdown::new();
    let mut known: HashMap<&str, Option<String>> = HashMap::new();
    let mut result = String::with_capacity(text.len());
    let mut count = 0;
    let mut rest = text;
    while let Some(at) = rest.find(['&', '<']) {
        result.push_str(&rest[..at]);
        rest = &rest[at..];
        // A name is ordinary text in here.
        let verbatim = [("<![CDATA[", "]]>"), ("<!--", "-->"), ("<?", "?>")]
            .into_iter()
            .find(|(start, _)| rest.starts_with(start));
        let length = if let Some((_, end)) = verbatim {
            rest.find(end)? + end.len()
        } else if let Some(name) = reference(rest)
            && known.len() < 4096
            && let Some(value) = known
                .entry(name)
                .or_insert_with(|| character(&converter, name))
        {
            result.push_str(value);
            count += 1;
            rest = &rest[name.len() + 2..];
            continue;
        } else {
            1
        };
        result.push_str(&rest[..length]);
        rest = &rest[length..];
    }
    result.push_str(rest);
    (count > 0).then_some((result, count))
}

/// The name in `&name;` at the start of the text, unless XML defines it.
fn reference(text: &str) -> Option<&str> {
    let tail = text.strip_prefix('&')?;
    let length = tail
        .bytes()
        .take(32)
        .take_while(u8::is_ascii_alphanumeric)
        .count();
    let name = &tail[..length];
    (length > 1
        && tail[length..].starts_with(';')
        && !matches!(name, "amp" | "lt" | "gt" | "quot" | "apos"))
    .then_some(name)
}

fn character(converter: &HtmlToMarkdown, name: &str) -> Option<String> {
    let tree = converter.html_to_tree(&format!("<p>&{name};")).ok()?;
    let node = tree.root().find(|n| n.text().is_some())?;
    let text = node.text()?;
    // An unknown name keeps its semicolon, as does one known only in part.
    (!text.ends_with(';')).then(|| text.chars().map(|c| format!("&#{};", c as u32)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_source_needs_structure_or_links() {
        for text in [
            "<p>Rain</p>",
            "Read <a href=\"https://example.test\">more</a>.",
            "<ul><li>one<li>two</ul>",
            "<p>First<p>Second</p>",
            "<img src=\"map.png\"/> Map",
        ] {
            assert!(markup(text, false), "{text}");
        }
        for text in [
            "a < b and c > d",
            "Vec<T> holds </T>",
            "H<sub>2</sub>O and <b>bold</b>",
            "use <p> for paragraphs",
            "<div>open",
            "<p>cut <a href=\"https://exa",
            "<field>x</field>",
            "</p>",
        ] {
            assert!(!markup(text, false), "{text}");
        }
        // Where the place says HTML, emphasis and breaks count, but not
        // other tags, unclosed ones or a lone sign.
        for text in [
            "H<sub>2</sub>O and <b>bold</b>",
            "Rain<br>now",
            "use <p> for paragraphs",
        ] {
            assert!(markup(text, true), "{text}");
        }
        for text in [
            "a < b and c > d",
            "Vec<T> holds </T>",
            "<div>open",
            "plain text",
        ] {
            assert!(!markup(text, true), "{text}");
        }
    }

    #[test]
    fn rewrite_follows_xml_rules_or_declines() {
        let text = r#"<?xml version="1.0"?><!DOCTYPE html [<!-- ]> --><!ELEMENT x (a>b)> ]>
<h:html xmlns:h="http://www.w3.org/1999/xhtml"><h:script src="a.js"/><h:p>1 &lt; 2<![CDATA[ <&> ]]><h:br/></h:p><x:y/></h:html>"#;
        assert_eq!(
            rewrite(text, &[]).unwrap(),
            "<!DOCTYPE html>\n<html xmlns:h=\"http://www.w3.org/1999/xhtml\"><script src=\"a.js\"></script>\
             <p>1 &lt; 2 &lt;&amp;> <br></p><x:y></x:y></html>"
        );
        assert_eq!(rewrite("<br></br>", &[]).unwrap(), "<br>");
        assert_eq!(rewrite("<h:p>x</h:p>", &["h"]).unwrap(), "<p>x</p>");
        for text in [
            "<p>one<br></p>",
            "<p>",
            "</p>",
            "<p a='>",
            "<!-- ",
            "<p",
            "<",
            "< p>",
            "<!DOCTYPE html",
        ] {
            assert!(rewrite(text, &[]).is_none(), "{text}");
        }
    }

    #[test]
    fn only_undefined_html_names_are_replaced() {
        let text = "<a t=\"&copy;\">&nbsp;&amp;&nope;&notit;<![CDATA[&nbsp;]]><!--&nbsp;--></a>&";
        let (fixed, count) = entities(text).unwrap();
        assert_eq!(count, 2);
        assert_eq!(
            fixed,
            "<a t=\"&#169;\">&#160;&amp;&nope;&notit;<![CDATA[&nbsp;]]><!--&nbsp;--></a>&"
        );
        assert!(entities("<a>&amp; &;</a>").is_none());
        assert!(entities("<a>&nbsp;<!-- ").is_none());
    }
}
