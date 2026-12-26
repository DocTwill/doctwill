//! One logical line at a time. Keep the spelling for citations and a folded
//! key for VBA's case-insensitive identifiers. Never tokenize quoted text again.
use std::borrow::Cow;

const LINE_BYTES: usize = 32 << 10;
const TOKENS: usize = 4096;

#[derive(Clone, Debug)]
pub(super) struct Token<'a> {
    pub raw: &'a str,
    pub key: Cow<'a, str>,
    /// An indexed name touches its opening parenthesis, including after a type suffix.
    pub indexed: bool,
    span: usize,
}
pub(super) type Words<'a> = [Token<'a>];

pub(super) trait Syntax {
    fn key(&self, at: usize) -> &str;
    fn raw(&self, at: usize) -> &str;
    fn after(&self, at: usize) -> usize;
    fn position(&self, key: &str) -> Option<usize>;
    fn arguments(&self) -> (&Self, &Self);
    fn first_arg(&self) -> &Self;
    fn arg(&self, name: &str, index: usize) -> &Self;
}
impl Syntax for Words<'_> {
    fn key(&self, at: usize) -> &str {
        self.get(at).map_or("", |t| t.key.as_ref())
    }
    fn raw(&self, at: usize) -> &str {
        self.get(at).map_or("", |t| t.raw)
    }
    fn after(&self, at: usize) -> usize {
        at + self.get(at).map_or(0, |t| t.span)
    }
    fn position(&self, key: &str) -> Option<usize> {
        let mut i = 0;
        while i < self.len() {
            if self.key(i) == key {
                return Some(i);
            }
            i = self.after(i);
        }
        None
    }
    fn arguments(&self) -> (&Self, &Self) {
        if self.key(0) != "(" || self.after(0) > self.len() {
            return (&[], self);
        }
        let end = self.after(0);
        (&self[1..end - 1], &self[end..])
    }
    fn first_arg(&self) -> &Self {
        &self[..self.position(",").unwrap_or(self.len())]
    }
    fn arg(&self, name: &str, index: usize) -> &Self {
        let mut args = self;
        let mut at = 0;
        while !args.is_empty() {
            let first = args.first_arg();
            if first.key(1) == ":=" {
                if first.key(0) == name {
                    return &first[2..];
                }
            } else if at == index {
                return first;
            }
            at += 1;
            args = args.get(first.len() + 1..).unwrap_or_default();
        }
        &[]
    }
}

/// Whether a word is a whole number, also one that is written with an exponent: `12`, `1E-07`.
pub(super) fn numeral(s: &str) -> bool {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit());
    let mut parts = s.splitn(2, ['e', 'E']);
    let whole = parts.next().is_some_and(digits);
    whole
        && parts
            .next()
            .is_none_or(|n| digits(n.strip_prefix(['+', '-']).unwrap_or(n)))
}

/// Whether a name can hold a character. VBA takes every one of a code page outside of ASCII: `№`, the
/// marks for tones of Thai, `Total€`.
fn named(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_alphanumeric() || c == '_';
    }
    !c.is_whitespace() && c != char::REPLACEMENT_CHARACTER
}
/// Whether one can begin with it.
fn begins(c: char) -> bool {
    c.is_ascii_alphabetic() || !c.is_ascii() && named(c) && !c.is_numeric()
}

pub(super) fn identifier(s: &str) -> bool {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    s.len() <= 1024 && s.starts_with(begins) && (s.bytes().all(plain) || s.chars().all(named))
}

fn scan<'a>(mut line: &'a str, out: &mut Vec<Token<'a>>) -> Option<()> {
    while !line.is_empty() {
        line = line.trim_start();
        let Some(c) = line.chars().next() else { break };
        if c == '\'' {
            return Some(());
        }
        if out.len() >= TOKENS {
            return None;
        }
        if c == char::REPLACEMENT_CHARACTER {
            return None;
        }
        let mut n = c.len_utf8();
        let key = if c == '"' {
            loop {
                n += line.get(n..)?.find('"')? + 1;
                if line.as_bytes().get(n) != Some(&b'"') {
                    break;
                }
                n += 1;
            }
            Cow::Borrowed("string literal")
        } else if c == '#'
            && line[1..].starts_with(|c: char| c.is_ascii_digit())
            && let Some(end) = line[1..].find('#')
            && line[1..end + 1].contains([':', '/', '-'])
            && line[1..end + 1]
                .chars()
                .all(|v| v.is_ascii_digit() || " -/:aApPmM".contains(v))
        {
            n = end + 2;
            Cow::Borrowed("date literal")
        } else if c == '[' {
            n = line.find(']')? + 1;
            Cow::Borrowed("bracket")
        } else if named(c) {
            n = line.find(|v| !named(v)).unwrap_or(line.len());
            // `1E-07` is one number.
            if c.is_ascii_digit()
                && line[..n].ends_with('E')
                && line[..n - 1].bytes().all(|c| c.is_ascii_digit())
                && line[n..].starts_with(['+', '-'])
            {
                let more = line[n + 1..].bytes().take_while(u8::is_ascii_digit);
                let more = more.count();
                n += if more > 0 { more + 1 } else { 0 };
            }
            let word = &line[..n];
            if word.eq_ignore_ascii_case("rem")
                && out
                    .last()
                    .is_none_or(|t| matches!(t.key.as_ref(), ":" | "then" | "else"))
            {
                break;
            }
            // The type character in f$ is not part of the variable's name, and that in 0# not of
            // the number.
            if (begins(c) || numeral(word))
                && line[n..].starts_with(['$', '%', '@', '#', '&', '!'])
                && !line[n + 1..].starts_with(|c| named(c) || matches!(c, '"' | '['))
            {
                n += 1;
            }
            let small = |b: u8| b.is_ascii() && !b.is_ascii_uppercase();
            if begins(c) && !word.bytes().all(small) {
                Cow::Owned(word.to_lowercase())
            } else {
                Cow::Borrowed(word)
            }
        } else {
            if matches!(line.get(..2), Some(":=" | "<>" | ">=" | "<=")) {
                n = 2
            }
            Cow::Borrowed(&line[..n])
        };
        out.push(Token {
            raw: if named(c) {
                line[..n].trim_end_matches(['$', '%', '@', '#', '&', '!'])
            } else {
                &line[..n]
            },
            key,
            indexed: line[n..].starts_with('('),
            span: 1,
        });
        line = &line[n..];
    }
    Some(())
}

fn balance(words: &mut Words) -> Option<()> {
    let mut stack = Vec::new();
    for i in 0..words.len() {
        match words.key(i) {
            "(" => stack.push(i),
            ")" => {
                let start = stack.pop()?;
                words[start].span = i - start + 1;
            }
            ":" if !stack.is_empty() => return None,
            _ => (),
        }
    }
    stack.is_empty().then_some(())
}

/// VBA permits continuation in comments too. Join before scanning, so the
/// comment consumes subsequent physical lines and a time literal keeps its colons.
/// An empty token list is reserved for one damaged logical line.
pub(super) fn lines(
    code: &str,
    mut visit: impl FnMut(usize, usize, &Words) -> Option<()>,
) -> Option<()> {
    let mut logical = String::new();
    let mut start = 1;
    let mut over = false;
    let mut last = 0;
    for (idx, line) in code.lines().enumerate() {
        last = idx + 1;
        let line = line.trim_end();
        let part = line
            .strip_suffix('_')
            .filter(|s| s.ends_with(char::is_whitespace));
        if logical.len() + line.len() > LINE_BYTES {
            over = true
        }
        if part.is_some() {
            if !over {
                logical.push_str(part.unwrap_or_default());
            }
            continue;
        }
        if over {
            visit(start, last, &[])?
        } else {
            let line = if logical.is_empty() {
                line
            } else {
                logical.push_str(line);
                &logical
            };
            let mut tokens = vec![];
            if scan(line, &mut tokens)
                .and_then(|_| balance(&mut tokens))
                .is_none()
            {
                visit(start, last, &[])?;
            } else if !tokens.is_empty() {
                visit(start, last, &tokens)?
            }
        }
        logical.clear();
        over = false;
        start = last + 1;
    }
    if start <= last {
        visit(start, last, &[])?
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn comments_quotes_and_keywords_survive_continuation() {
        let code = "Rem ignored: Foo\n 'Missing _\nignored \"\nCall 世界( _\n  prompt:=\"Who \"\"me\"\": here\"): Rem ignored: Foo";
        let mut count = 0;
        lines(code, |start, end, t| {
            assert_eq!((start, end), (4, 5));
            let (args, tail) = t[2..].arguments();
            assert_eq!(args.arg("prompt", 0).raw(0), "\"Who \"\"me\"\": here\"");
            assert_eq!(tail.len(), 1);
            count += 1;
            Some(())
        })
        .unwrap();
        assert_eq!(count, 1);
        for broken in ["\"unterminated", "Range(1", "foo: )", "abc _"] {
            assert!(lines(broken, |_, _, t| (!t.is_empty()).then_some(())).is_none());
        }
    }
}
