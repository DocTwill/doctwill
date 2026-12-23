//! HTML's tree builder searches the stack of open elements on each block.
//! Keep the part that fits the recursive renderers, then read deeper content
//! as text. A missing end tag on an old page must not cost the whole page.
use super::{charset, elements, skipped, xhtml};
use std::{borrow::Cow, collections::HashMap};

// Leave room below the walk's 160 nodes for generated html, head, body,
// tbody and text nodes. A table path can add one implicit tbody per table.
const DEPTH: usize = 128;
const TABLES: usize = 25;

#[derive(Default)]
pub(super) struct Changes {
    pub flat: bool,
    pub missing: Vec<&'static str>,
    /// Whether the page has a style sheet
    pub styled: bool,
    /// Whether it can have a button
    pub buttons: bool,
    /// Whether two links can stand side by side in it, with nothing between them
    pub beside: bool,
}

impl Changes {
    /// What has to be said about them
    pub(super) fn notices(&self) -> Vec<String> {
        let missing = self.missing.iter();
        let mut notices: Vec<String> = missing
            .map(|name| {
                format!("Missing HTML closing tag </{name}>. The element may have ended early.")
            })
            .collect();
        if self.flat {
            notices.push("Deeply nested HTML was flattened to keep its text.".into());
        }
        notices
    }
}

struct Open<'a> {
    name: &'a str,
    flat: bool,
    hidden: bool,
}

pub(super) fn block(tag: &str) -> bool {
    matches!(tag, "div" | "p" | "li" | "table" | "td" | "th" | "tr") || elements::block(tag)
}

/// End tags can be left out for adjacent rows, cells, items and paragraphs.
fn ends(last: &str, next: &str) -> bool {
    match last {
        "p" => block(next),
        "td" | "th" => matches!(next, "td" | "th" | "tr" | "tbody" | "tfoot"),
        "tr" => matches!(next, "tr" | "tbody" | "tfoot"),
        "thead" | "tbody" => matches!(next, "tbody" | "tfoot"),
        "li" => next == "li",
        "dt" | "dd" => matches!(next, "dt" | "dd"),
        "option" => matches!(next, "option" | "optgroup"),
        _ => false,
    }
}

/// How many of the open elements a start tag leaves open. A cell ends the one before it, a row also
/// the row before it, with all that is still open in them. `last` holds the places of the open
/// elements of each name.
fn left_open(open: &[Open], last: &HashMap<String, Vec<usize>>, tag: &str) -> usize {
    let at = |name: &str| last.get(name)?.last().copied();
    let parts: &[&str] = match tag {
        "td" | "th" => &["td", "th"],
        "tr" => &["td", "th", "tr"],
        "tbody" | "thead" | "tfoot" => &["td", "th", "tr", "tbody", "thead", "tfoot"],
        _ => &[],
    };
    let table = if parts.is_empty() { None } else { at("table") };
    let ended = parts.iter().filter_map(|part| at(part));
    let mut left = ended
        .filter(|&part| table.is_none_or(|table| part > table))
        .min()
        .unwrap_or(open.len());
    while left > 0 && ends(&open[left - 1].name.to_ascii_lowercase(), tag) {
        left -= 1;
    }
    left
}

fn tag_end(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut at = 0;
    loop {
        at += memchr::memchr3(b'>', b'\'', b'"', &bytes[at..])?;
        let quote = bytes[at];
        at += 1;
        if quote == b'>' {
            return Some(at);
        }
        at += memchr::memchr(quote, &bytes[at..])? + 1;
    }
}

fn hides(tag: &str, attrs: &str) -> bool {
    if skipped(tag) {
        return true;
    }
    let mut at = 0;
    while let Some((name, value)) = charset::attribute(attrs.as_bytes(), &mut at) {
        match name.as_slice() {
            b"hidden" if value != b"until-found" => return true,
            b"style" if super::unseen::hiding(None, std::str::from_utf8(&value).ok()).is_some() => {
                return true;
            }
            _ => {}
        }
    }
    false
}

/// An unclosed RCDATA or style element swallows the page that follows.
/// Recover only at a possible tag, never at a plain less-than sign.
fn next_tag(text: &str) -> usize {
    memchr::memchr_iter(b'<', text.as_bytes())
        .find(|&at| {
            let name = &text[at + 1..];
            name.strip_prefix('/')
                .unwrap_or(name)
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_alphabetic)
        })
        .unwrap_or(text.len())
}

/// Most pages are already shallow. Prove this without allocating a
/// folded name or a stack of positions for every tag. Leave any mismatch
/// or markup inside a text-only element to the full scan below.
fn balanced(text: &str, changes: &mut Changes) -> bool {
    let bytes = text.as_bytes();
    let mut names = [&b""[..]; DEPTH];
    let (mut depth, mut tables) = (0, 0);
    let mut raw = false;
    let mut after_comment = 0;
    let mut after_tag = 0;
    for at in memchr::memchr_iter(b'<', bytes) {
        if at < after_comment {
            continue;
        }
        // A less-than sign inside a quoted value is data, even after a
        // greater-than sign. Leave such markup to the full scanner.
        if at < after_tag {
            return false;
        }
        let after = &bytes[at + 1..];
        if let Some(body) = after.strip_prefix(b"!--") {
            if raw {
                return false;
            }
            let Some(end) = memchr::memmem::find(body, b"-->") else {
                return false;
            };
            after_comment = at + 4 + end + 3;
            continue;
        }
        let closing = after.first() == Some(&b'/');
        let rest = &after[usize::from(closing)..];
        if !rest.first().is_some_and(u8::is_ascii_alphabetic) {
            if !raw
                && rest
                    .get(..8)
                    .is_some_and(|h| h.eq_ignore_ascii_case(b"!doctype"))
            {
                continue;
            }
            return false;
        }
        let Some(end) = rest
            .iter()
            .position(|b| b.is_ascii_whitespace() || matches!(b, b'/' | b'>' | b'<'))
        else {
            return false;
        };
        let name = &rest[..end];
        if rest[end] == b'<' {
            return false;
        }
        if rest[end] != b'>' {
            let from = at + 1 + usize::from(closing) + end;
            let Some(len) = tag_end(&text[from..]) else {
                return false;
            };
            after_tag = from + len;
        }
        if closing {
            if depth == 0 || !name.eq_ignore_ascii_case(names[depth - 1]) {
                return false;
            }
            changes.beside |= matches!(name, [b'a' | b'A']) && {
                let next = rest.get(end + 1..end + 3).unwrap_or_default();
                next.eq_ignore_ascii_case(b"<a")
            };
            depth -= 1;
            tables -= usize::from(name.eq_ignore_ascii_case(b"table"));
            raw = false;
        } else {
            if raw || depth == DEPTH {
                return false;
            }
            // Void elements never remain on the stack of open tags.
            if matches!(
                name,
                b"area"
                    | b"base"
                    | b"br"
                    | b"col"
                    | b"embed"
                    | b"hr"
                    | b"img"
                    | b"input"
                    | b"link"
                    | b"meta"
                    | b"param"
                    | b"source"
                    | b"track"
                    | b"wbr"
            ) {
                continue;
            }
            let style = name.eq_ignore_ascii_case(b"style");
            changes.styled |= style;
            changes.buttons |= name.eq_ignore_ascii_case(b"button");
            raw = style
                || name.eq_ignore_ascii_case(b"title")
                || name.eq_ignore_ascii_case(b"textarea")
                || name.eq_ignore_ascii_case(b"script");
            tables += usize::from(name.eq_ignore_ascii_case(b"table"));
            if tables > TABLES {
                return false;
            }
            names[depth] = name;
            depth += 1;
        }
    }
    !raw && depth == 0
}

/// Return borrowed markup on the ordinary path. On a deep path, omit only
/// its excess wrappers. Keep breaks and images; never promote code or
/// invisible text by taking out its parent.
pub(super) fn prepare(text: &str) -> (Cow<'_, str>, Changes) {
    let mut changes = Changes::default();
    if balanced(text, &mut changes) {
        return (Cow::Borrowed(text), changes);
    }
    (changes.buttons, changes.beside) = (true, true);
    let mut out = String::new();
    let mut open = Vec::<Open>::new();
    let (mut at, mut copied, mut tables) = (0, 0, 0);
    let mut hidden = false;
    let mut last = HashMap::<String, Vec<usize>>::new();
    while let Some(start) = memchr::memchr(b'<', &text.as_bytes()[at..]).map(|n| at + n) {
        at = start + 1;
        let rest = &text[at..];
        if let Some(comment) = rest.strip_prefix("!--") {
            let Some(end) = comment.find("-->") else {
                break;
            };
            at += 3 + end + 3;
            continue;
        }
        let closing = rest.starts_with('/');
        let name = &rest[usize::from(closing)..];
        if !name.as_bytes().first().is_some_and(u8::is_ascii_alphabetic) {
            if rest.starts_with(['!', '?']) {
                let Some(len) = tag_end(rest) else { break };
                at += len;
            }
            continue;
        }
        let bytes = name
            .bytes()
            .position(|b| b.is_ascii_whitespace() || matches!(b, b'>' | b'/'))
            .unwrap_or(name.len());
        let Some(width) = tag_end(&name[bytes..]) else {
            break;
        };
        at += usize::from(closing) + bytes + width;
        let name = &name[..bytes];
        let tag = name.to_ascii_lowercase();
        let tag = tag.as_str();
        let mut remove = false;
        let mut line = false;
        if hidden {
            copied = at;
        }
        let target = if closing {
            last.get(tag).and_then(|ids| ids.last().copied())
        } else {
            Some(left_open(&open, &last, tag))
        };
        let target = target.unwrap_or(open.len());
        if closing || target < open.len() {
            while open.len() > target {
                let Some(o) = open.pop() else { break };
                let key = o.name.to_ascii_lowercase();
                if let Some(ids) = last.get_mut(&key) {
                    ids.pop();
                }
                if key == "table" {
                    tables -= 1;
                }
                if closing && open.len() == target {
                    remove = o.flat;
                    line = block(tag);
                }
            }
            hidden = open.last().is_some_and(|o| o.hidden);
        }
        if !closing {
            changes.styled |= tag == "style";
            let raw = matches!(
                tag,
                "title"
                    | "textarea"
                    | "style"
                    | "script"
                    | "xmp"
                    | "iframe"
                    | "noembed"
                    | "noframes"
            );
            let flat = open.len() >= DEPTH
                || tables >= TABLES && tag == "table"
                || open.last().is_some_and(|o| o.flat);
            if flat && !matches!(tag, "br" | "img" | "hr" | "textarea" | "xmp") {
                remove = true;
                changes.flat = true;
                line = block(tag);
                hidden |= hides(tag, &text[start + 1 + bytes..at]);
            }
            if raw {
                // Once a search has reached EOF there is no closing tag of
                // that name left. Do not scan the same suffix again.
                let repair = ["title", "style", "textarea"]
                    .into_iter()
                    .find(|&n| n == tag);
                let missing = repair.is_some_and(|name| changes.missing.contains(&name));
                if let Some(end) = (!missing)
                    .then(|| charset::close(&text.as_bytes()[at..], tag.as_bytes()))
                    .flatten()
                {
                    at += end;
                } else if let Some(name) = repair {
                    let end = at + next_tag(&text[at..]);
                    if !missing {
                        changes.missing.push(name);
                    }
                    if !remove && !hidden {
                        out.push_str(&text[copied..end]);
                        out.push_str("</");
                        out.push_str(name);
                        out.push('>');
                    } else if copied < start {
                        out.push_str(&text[copied..start]);
                    }
                    at = end;
                    copied = end;
                    hidden = open.last().is_some_and(|o| o.hidden);
                    continue;
                } else {
                    // Scripts and embedded source stay opaque even in a
                    // truncated document.
                    if remove || hidden {
                        out.push_str(&text[copied..start.max(copied)]);
                        copied = text.len();
                    }
                    break;
                }
            }
            if !xhtml::void(tag) {
                last.entry(tag.to_owned()).or_default().push(open.len());
                open.push(Open {
                    name,
                    flat: remove,
                    hidden,
                });
                if tag == "table" {
                    tables += 1;
                }
            } else {
                hidden = open.last().is_some_and(|o| o.hidden);
            }
        }
        if remove {
            if copied < start {
                out.push_str(&text[copied..start]);
            }
            if line && !hidden && !out.ends_with("<br>") {
                out.push_str("<br>");
            }
            copied = at;
        }
    }
    if copied == 0 {
        (Cow::Borrowed(text), changes)
    } else {
        if !hidden {
            out.push_str(&text[copied..]);
        }
        (Cow::Owned(out), changes)
    }
}
