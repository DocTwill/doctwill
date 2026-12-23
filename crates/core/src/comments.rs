//! Comments in a Markdown file, which no viewer shows.
use memchr::memmem;
use std::ops::Range;

/// The part of each line that a viewer shows. A comment begins at the start of a line and can go on over
/// many. One inside a line is a matter of whoever reads that line.
pub struct Comments<'t> {
    text: &'t str,
    /// Where the last sign for an end stands. Behind it no comment begins, or it would hide all the rest.
    last: usize,
    open: bool,
}

impl<'t> Comments<'t> {
    pub fn new(text: &'t str) -> Self {
        let bytes = text.as_bytes();
        let ends = |_| memmem::find_iter(bytes, b"-->").last();
        Self {
            text,
            last: memmem::find(bytes, b"<!--").and_then(ends).unwrap_or(0),
            open: false,
        }
    }

    /// What is shown of the next line. A line of code is none of these.
    pub fn shown(&mut self, line: Range<usize>) -> Range<usize> {
        let mut at = line.start;
        // Few lines begin with a comment.
        let begins = |first: Option<&u8>| matches!(first, Some(b'<' | b' '));
        if !self.open && (at >= self.last || !begins(self.text.as_bytes().get(at))) {
            return line;
        }
        loop {
            let rest = &self.text[at..line.end];
            if self.open {
                let Some(end) = rest.find("-->") else {
                    return line.end..line.end;
                };
                self.open = false;
                at += end + 3;
                continue;
            }
            let words = rest.trim_start_matches(' ');
            let blanks = rest.len() - words.len();
            if at >= self.last || blanks > 3 || !words.starts_with("<!--") {
                return at..line.end;
            }
            self.open = true;
            // `<!-->` is a whole one.
            at += blanks + 2;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(text: &str) -> Vec<&str> {
        let mut comments = Comments::new(text);
        let mut at = 0;
        let lines = text.split('\n').map(|line| {
            let place = at..at + line.len();
            at = place.end + 1;
            &text[comments.shown(place)]
        });
        lines.collect()
    }

    #[test]
    fn a_comment_ends_where_it_says_so() {
        for (text, wanted) in [
            ("a\n<!-- b -->\nc", &["a", "", "c"][..]),
            ("<!-- a\n# b\n\nc --> d\ne", &["", "", "", " d", "e"]),
            ("  <!-- a --><!-- b --> c", &[" c"]),
            ("<!-->a\n<!--->b", &["a", "b"]),
            ("a <!-- b --> c", &["a <!-- b --> c"]),
            ("    <!-- code -->", &["    <!-- code -->"]),
            // Nothing ends the second one.
            ("<!-- a -->\n<!-- b\nc", &["", "<!-- b", "c"]),
            ("<!-- a\nb", &["<!-- a", "b"]),
        ] {
            assert_eq!(shown(text), wanted, "{text}");
        }
    }

    #[test]
    fn a_file_cannot_make_it_slow() {
        for part in ["<!--", "<!-- a\n", "<!---->", "-->\n", "<!-- a -->\n"] {
            shown(&part.repeat(100_000));
        }
    }
}
