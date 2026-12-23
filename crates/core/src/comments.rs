//! Comments in a Markdown file, which no viewer shows.
use std::ops::Range;

/// The part of each line that a viewer shows. A comment begins at the start of a line and can go on over
/// many. One inside a line is a matter of whoever reads that line.
pub struct Comments<'t> {
    text: &'t str,
    /// Where the last sign for an end stands, once it is asked for. Behind it no comment begins, or it
    /// would hide all the rest.
    last: Option<usize>,
    open: bool,
}

impl<'t> Comments<'t> {
    pub fn new(text: &'t str) -> Self {
        Self {
            text,
            last: None,
            open: false,
        }
    }

    /// What is shown of the next line. A line of code is none of these.
    #[inline]
    pub fn shown(&mut self, line: Range<usize>) -> Range<usize> {
        let first = self.text.as_bytes().get(line.start);
        match self.open || matches!(first, Some(b'<' | b' ')) {
            true => self.left(line),
            false => line,
        }
    }

    fn left(&mut self, line: Range<usize>) -> Range<usize> {
        let mut at = line.start;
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
            if blanks > 3 || !words.starts_with("<!--") {
                return at..line.end;
            }
            let last = || {
                let mut ends = memchr::memrchr_iter(b'>', self.text.as_bytes());
                ends.find(|at| self.text[..*at].ends_with("--"))
            };
            if at >= *self.last.get_or_insert_with(|| last().unwrap_or(0)) {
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
