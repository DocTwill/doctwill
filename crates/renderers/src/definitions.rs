//! The addresses that a Markdown file writes apart from its links: `[words][label]`, and in a line of
//! its own `[label]: https://example.org "Title"`. A viewer shows only the words.
use crate::inline::{address, title};
use doctwill_core::comments::Comments;
use std::{collections::HashMap, ops::Range};

pub struct Definitions<'t> {
    /// The address and the title of each label. The first of two that are the same counts.
    known: HashMap<String, (&'t str, &'t str)>,
    /// Where the lines stand that say so.
    places: Vec<Range<usize>>,
}

/// The most bytes of a label.
const LONGEST: usize = 999;

impl<'t> Definitions<'t> {
    /// None for a text without any, as most are.
    pub fn of(text: &'t str) -> Option<Self> {
        text.contains("]:").then_some(())?;
        let mut found = Self {
            known: HashMap::new(),
            places: Vec::new(),
        };
        let mut comments = Comments::new(text);
        // The sign and the length of the row that began a block of code.
        let mut code: Option<(u8, usize)> = None;
        // Whether the line above is a text that goes on, where no definition begins.
        let (mut goes_on, mut next) = (false, 0);
        while next < text.len() {
            let start = next;
            let end = text[start..].find('\n').map_or(text.len(), |at| start + at);
            next = end + 1;
            if let Some((sign, length)) = code {
                let row = text[start..end].trim();
                if row.len() >= length && row.bytes().all(|b| b == sign) {
                    code = None;
                }
                continue;
            }
            let shown = comments.shown(start..end);
            let line = &text[shown.clone()];
            let words = line.trim_start_matches(' ');
            let near = line.len() - words.len() < 4;
            let sign = words.as_bytes().first().copied().unwrap_or(b'\n');
            let row = words.bytes().take_while(|b| *b == sign).count();
            if near && matches!(sign, b'`' | b'~') && row > 2 && !words[row..].contains('`') {
                (code, goes_on) = (Some((sign, row)), false);
                continue;
            }
            if near
                && !goes_on
                && sign == b'['
                && let Some((label, target, end)) = definition(text, shown.end - words.len())
            {
                found.known.entry(folded(label)).or_insert(target);
                found.places.push(start..end);
                next = end + 1;
                continue;
            }
            let heading = near && sign == b'#' && row < 7 && words[row..].starts_with([' ', '\t']);
            let rule =
                near && words.trim_end().bytes().all(|b| b == sign) && b"=-*_".contains(&sign);
            goes_on = !words.trim().is_empty() && !heading && !rule;
        }
        (!found.places.is_empty()).then_some(found)
    }

    /// Whether the line that begins at `at` belongs to a definition.
    pub fn hold(&self, at: usize) -> bool {
        let next = self.places.partition_point(|place| place.start <= at);
        next > 0 && at < self.places[next - 1].end
    }

    /// The address and the title for the words between the brackets at `open` and `close`, and where the
    /// text goes on: `[words][label]`, `[label][]` or `[label]`.
    pub(crate) fn target(
        &self,
        text: &str,
        open: usize,
        close: usize,
    ) -> Option<(&'t str, &'t str, usize)> {
        let (named, end) = match label(text, close + 1) {
            Some((label, end)) => (label, end),
            None => {
                let empty = text[close + 1..].starts_with("[]");
                let (label, end) = label(text, open).filter(|(_, end)| *end == close + 1)?;
                (label, end + 2 * usize::from(empty))
            }
        };
        let (address, title) = *self.known.get(&folded(named))?;
        Some((address, title, end))
    }
}

/// The words between the bracket at `at` and the next one, and where the text goes on.
fn label(text: &str, at: usize) -> Option<(&str, usize)> {
    let bytes = text.as_bytes();
    bytes.get(at).filter(|b| **b == b'[')?;
    let mut end = at + 1;
    loop {
        end += match bytes.get(end)? {
            b']' => break,
            b'[' => return None,
            _ if end - at > LONGEST => return None,
            b'\\' if bytes.get(end + 1).is_some_and(u8::is_ascii_punctuation) => 2,
            _ => 1,
        };
    }
    let label = &text[at + 1..end];
    (!label.trim().is_empty()).then_some((label, end + 1))
}

/// Two labels are the same if only their blanks and the size of their letters differ.
fn folded(label: &str) -> String {
    let words: Vec<_> = label.split_whitespace().collect();
    words.join(" ").to_lowercase()
}

/// The label, the address with its title, and the end of the last line of a definition at `at`.
fn definition(text: &str, at: usize) -> Option<(&str, (&str, &str), usize)> {
    let (label, behind) = label(text, at)?;
    // `[^1]: words` is a note, and its words are to be read.
    if label.starts_with('^') || !text[behind..].starts_with(':') {
        return None;
    }
    let bytes = text.as_bytes();
    let blanks = |from: usize| {
        let blank = |b: &&u8| matches!(b, b' ' | b'\t' | b'\r');
        from + bytes[from..].iter().take_while(blank).count()
    };
    // The address and the title can stand on the next line each.
    let below = |from: usize| match bytes.get(blanks(from)) {
        Some(b'\n') => blanks(blanks(from) + 1),
        _ => blanks(from),
    };
    let ends = |from: usize| {
        let end = blanks(from);
        matches!(bytes.get(end), None | Some(b'\n')).then_some(end)
    };
    let from = below(behind + 1);
    let (target, after) = address(text, from)?;
    if target.is_empty() && bytes.get(from) != Some(&b'<') {
        return None;
    }
    let titled = title(text, below(after))
        .filter(|_| below(after) > after)
        .and_then(|(title, end)| Some(((target, title), ends(end)?)));
    let (target, end) = titled.or_else(|| Some(((target, ""), ends(after)?)))?;
    Some((label, target, end))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known(text: &str) -> Vec<(String, &str, &str)> {
        let found = Definitions::of(text);
        let mut known: Vec<_> = found
            .iter()
            .flat_map(|found| &found.known)
            .map(|(label, (address, title))| (label.clone(), *address, *title))
            .collect();
        known.sort();
        known
    }

    #[test]
    fn a_line_can_name_the_address_of_a_label() {
        for (text, address, title) in [
            ("[a]: https://example.org/x", "https://example.org/x", ""),
            ("words\n\n   [A]: <b c>  'T'  \n", "b c", "T"),
            ("# Links\n[a]: b (T)\n", "b", "T"),
            ("[a]:\n  b\n  \"T\"\nwords", "b", "T"),
            // What stands below is no title, so it is a text of its own.
            ("[a]: b\n\"T\" is a letter", "b", ""),
            ("[a]: b\r\n", "b", ""),
            ("```\n[a]: c\n```\n[a]: b", "b", ""),
            ("<!--\n[a]: c\n-->\n[a]: b", "b", ""),
            ("---\n[  a ]: b\n[a]: c", "b", ""),
        ] {
            assert_eq!(known(text), [("a".to_owned(), address, title)], "{text:?}");
        }
        assert_eq!(known("[x\n  Y]: b\n[ẞ]: c")[0].0, "x y");
        for text in [
            "words\n[a]: b",
            "- item\n[a]: b",
            "[a]: b c",
            "[a]: b \"T\" c",
            "[a]: <b>\"T\"",
            "[a]:",
            "[a]:\n\nb",
            "[ ]: b",
            "[a[b]]: c",
            "[^1]: note",
            "    [a]: b",
            "```\n[a]: b\n```",
            "[a] : b",
        ] {
            assert_eq!(known(text), [], "{text:?}");
        }
    }

    #[test]
    fn a_line_of_a_definition_is_known_by_its_place() {
        let text = "[a]: b\n  'T'\nwords\n\n[c]: d";
        let found = Definitions::of(text).unwrap();
        let lines = text.split('\n').scan(0, |at, line| {
            let start = *at;
            *at += line.len() + 1;
            Some(found.hold(start))
        });
        assert_eq!(lines.collect::<Vec<_>>(), [true, true, false, false, true]);
    }
}
