//! Where the marks of bold and slanted text can stand.
//!
//! A page can paint the comma behind a title in slanted letters, or the bracket before bold words. A
//! reader of Markdown takes `*` for a mark only beside the right signs (CommonMark 6.2): `Peace*, The
//! Sea*` and `**Open Access.**Dieser` show their stars. So a mark goes to the next place where it is
//! one, as in the other formats ([`doctwill_core::emphasis`]). At most a sign at the edge loses its look.
use doctwill_core::marks::flanks;
use unicode_normalization::char::is_combining_mark;

/// How far a link at the end of a text is looked for.
const REACH: usize = 2_000;

/// Whether a mark between two signs opens words, and whether it closes some. Readers differ about
/// signs such as `€`: all of them have to agree.
fn takes(before: Option<char>, after: Option<char>) -> (bool, bool) {
    let (before, after) = (before.map(known), after.map(known));
    let one = flanks(b'*', before, after, true);
    let other = flanks(b'*', before, after, false);
    (one.0 && other.0, one.1 && other.1)
}

/// A sign as [`flanks`] knows it.
fn known(c: char) -> char {
    match c {
        // Until a page is done, these stand for the blank before an item and for the star of a note.
        '\u{fdd0}' => ' ',
        '\u{fdd6}' => '*',
        // For every reader these are signs of punctuation (the category P of Unicode).
        '¡' | '§' | '«' | '¶' | '·' | '»' | '¿' | '،' | '؛' | '؟' | '۔' | '।' | '॥' => {
            '.'
        }
        '\u{2010}'..='\u{2027}' | '‰'..='⁃' | '⁅'..='⁑' | '⁓'..='\u{205e}' => '.',
        '、'..='〃' | '〈'..='】' | '〔'..='〟' | '・' | '！'..='＃' | '％'..='＊' => {
            '.'
        }
        '，'..='／' | '：' | '；' | '？' | '＠' | '［'..='］' | '＿' | '｛' | '｝' => {
            '.'
        }
        '｟'..='･' => '.',
        // An accent is a part of its letter.
        c if is_combining_mark(c) => 'a',
        c => c,
    }
}

/// How much of `words`, the text behind `line`, a mark goes behind so that it opens the rest. None
/// where it opens nothing, or only by cutting a link or the mark of a note.
pub fn opens(line: &str, words: &str) -> Option<usize> {
    // For a reader the stars that end the words before are a part of the same mark.
    let mut before = line.trim_end_matches('*').chars().next_back();
    let mut signs = words.char_indices();
    let mut looked = false;
    while let Some((at, mut c)) = signs.next() {
        let accent = before.is_some() && is_combining_mark(c);
        if !accent && takes(before, Some(c)).0 {
            return Some(at);
        }
        if c == '[' && !std::mem::replace(&mut looked, true) {
            let rest = &words[at..];
            if rest.contains("](") || rest.contains("[^") {
                return None;
            }
        }
        // A sign with a backslash is one with it.
        if c == '\\' {
            c = signs.next().map_or(c, |(_, next)| next);
        }
        before = Some(c);
    }
    None
}

/// Where in `line` a mark goes to close the words at its end, if `next` follows them.
pub fn closes(line: &str, next: Option<char>) -> usize {
    let end = line.trim_end().len();
    let mut after = next;
    let mut signs = line.char_indices().rev().peekable();
    let mut looked = false;
    while let Some((at, c)) = signs.next() {
        if takes(Some(c), after).1 {
            return at + c.len_utf8();
        }
        if matches!(c, ')' | ']') && !std::mem::replace(&mut looked, true) && whole(&line[..=at]) {
            return end;
        }
        after = Some(c);
        if c.is_ascii_punctuation() && signs.next_if(|(_, c)| *c == '\\').is_some() {
            after = Some('\\');
        }
    }
    end
}

/// Whether a text ends with a link or the mark of a note, which no other mark may cut.
fn whole(text: &str) -> bool {
    let from = text.len().saturating_sub(REACH);
    let tail = &text.as_bytes()[from..];
    let word = tail.rsplit(|b| b.is_ascii_whitespace()).next();
    let wanted: &[u8] = if text.ends_with(')') { b"](" } else { b"[^" };
    word.is_some_and(|word| memchr::memmem::find(word, wanted).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mark_opens_words_behind_a_blank_or_a_sign() {
        for (line, words, wanted) in [
            ("it", " must", Some(1)),
            ("it ", "must", Some(0)),
            ("", "must", Some(0)),
            ("un", "believ", Some(0)),
            ("Peace", ", The Sea", Some(2)),
            ("Peace ", "(The Sea)", Some(0)),
            ("Peace", " (The Sea)", Some(1)),
            ("creation", "」はいかなる", Some(3)),
            ("o", "-benzo", Some(1)),
            // Stars that end other words are a part of the mark.
            ("**Peace**", ". The", Some(2)),
            ("**Peace** ", "“The", Some(0)),
            // Nothing but signs.
            ("Peace", ".", None),
            ("Peace", " ", None),
            ("Peace", "", None),
            // An accent stays with its letter.
            ("क", "\u{94d}ष", Some(3)),
            ("a", "\\|b", Some(2)),
            ("a", "[1] b", Some(1)),
            ("a", "[b](https://b.org) c", None),
            ("a ", "[b](https://b.org) c", Some(0)),
            ("a", "[^1]", None),
        ] {
            assert_eq!(opens(line, words), wanted, "{line} | {words}");
        }
    }

    #[test]
    fn a_mark_closes_words_before_a_blank_or_a_sign() {
        for (line, next, wanted) in [
            ("**must", Some(' '), "**must"),
            ("**must ", Some('b'), "**must"),
            ("**must", None, "**must"),
            ("**must", Some('b'), "**must"),
            ("**Open Access.", Some('D'), "**Open Access"),
            ("**Open Access.", Some(' '), "**Open Access."),
            ("**Open Access.", None, "**Open Access."),
            ("**Open Access. ", Some('D'), "**Open Access."),
            ("*et al. [", Some('1'), "*et al."),
            ("**Table 3 (", Some('C'), "**Table 3"),
            ("**(a)", Some('b'), "**(a"),
            ("**たってから、", Some('電'), "**たってから"),
            ("**अन\u{94d}", Some('क'), "**अन\u{94d}"),
            ("**a\\|", Some('b'), "**a"),
            (
                "**a [b](https://b.org/c)",
                Some('d'),
                "**a [b](https://b.org/c)",
            ),
            ("**a[^1]", Some('d'), "**a[^1]"),
            ("**a (b)[1]", Some('d'), "**a (b)[1"),
        ] {
            assert_eq!(&line[..closes(line, next)], wanted, "{line} | {next:?}");
        }
    }

    #[test]
    fn many_signs_cost_their_number() {
        let signs = "[(\\)] ".repeat(200_000);
        assert_eq!(opens("a", &signs), Some(1));
        let signs = "[".repeat(1 << 20);
        assert_eq!(opens("a", &format!("{signs}b")), Some(1));
        let line = format!("a{}", ")".repeat(1 << 20));
        assert_eq!(closes(&line, Some('b')), line.len() - 1);
        let line = format!("a{}", " .".repeat(1 << 20));
        assert_eq!(closes(&line, Some('b')), line.len() - 2);
    }
}
