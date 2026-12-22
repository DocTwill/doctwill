//! The stars of a line of Markdown: marks of emphasis, or signs of the page.
//!
//! The star of a note stands right behind its word, as the marks that end an
//! emphasis do: `**Ann Lee***` is a bold name with a star.
use std::ops::Range;

/// The groups of stars of a line, and how many of each are marks of emphasis.
/// Those come first in it.
pub struct Stars<'a> {
    line: &'a str,
    at: usize,
    /// The marks of each emphasis that is open, the outer one first.
    open: Vec<usize>,
}

impl<'a> Stars<'a> {
    pub fn of(line: &'a str) -> Self {
        Self {
            line,
            at: 0,
            open: Vec::new(),
        }
    }

    /// How many marks are open where the line ends.
    pub fn open(mut self) -> usize {
        while self.next().is_some() {}
        self.open.iter().sum()
    }
}

impl Iterator for Stars<'_> {
    type Item = (Range<usize>, usize);

    fn next(&mut self) -> Option<Self::Item> {
        let start = self.at + self.line[self.at..].find('*')?;
        let rest = self.line[start..].trim_start_matches('*');
        self.at = self.line.len() - rest.len();
        let count = self.at - start;
        let before = self.line[..start].chars().next_back();
        let mut left = count;
        if before.is_some_and(|c| !c.is_whitespace()) {
            while let Some(last) = self.open.pop() {
                let closed = left.min(last);
                left -= closed;
                if last > closed {
                    self.open.push(last - closed);
                    break;
                }
            }
        }
        // What is left of them is a sign of the page, unless it opens another
        // emphasis. Behind a letter only one that is closed again does so.
        let edge = |c: char| c.is_whitespace() || ",.;:)]".contains(c);
        let apart = left < count || before.is_none_or(|c| !c.is_alphanumeric());
        let opens = !rest.is_empty()
            && !rest.starts_with(edge)
            && self.open.last() != Some(&left)
            && (apart || rest.contains('*'));
        if left > 0 && opens {
            self.open.push(left);
            left = 0;
        }
        Some((start..self.at, count - left))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The line without its marks of emphasis, and `^` for each sign of the page.
    fn signs(line: &str) -> String {
        let mut out = line.to_owned();
        let found: Vec<_> = Stars::of(line).collect();
        for (stars, marks) in found.into_iter().rev() {
            let signs = "^".repeat(stars.len() - marks);
            out.replace_range(stars, &signs);
        }
        out
    }

    #[test]
    fn a_star_behind_a_word_is_no_mark_of_emphasis() {
        for (line, wanted) in [
            ("**Ann Lee**", "Ann Lee"),
            ("**Ann Lee***", "Ann Lee^"),
            (
                "**Ann Lee*** — **Bo Yi*** — **Cy**",
                "Ann Lee^ — Bo Yi^ — Cy",
            ),
            ("**Ann Lee***, Bo Yi", "Ann Lee^, Bo Yi"),
            ("“Ann Lee”*", "“Ann Lee”^"),
            ("until 19** every *day*", "until 19^^ every day"),
            ("*all **bold** here*", "all bold here"),
            ("**all *slanted*** here", "all slanted here"),
            ("***both** one* more", "both one more"),
            ("**4*****f*****-metals**", "4f-metals"),
            ("Part**ial**", "Partial"),
            ("rate a*b", "rate a^b"),
            ("**not closed", "not closed"),
        ] {
            assert_eq!(signs(line), wanted, "{line}");
        }
        for (line, open) in [
            ("**Ann*** and *Bo", 1),
            ("*all **bold", 3),
            ("Bo* and Ann", 0),
        ] {
            assert_eq!(Stars::of(line).open(), open, "{line}");
        }
        // A star before a word can be a mark that nothing closes.
        for (line, wanted) in [
            ("* Ann Lee", "^ Ann Lee"),
            ("*in Bonn *mail: ann*", "in Bonn ^mail: ann"),
            ("***", "^^^"),
        ] {
            assert_eq!(signs(line), wanted, "{line}");
        }
    }

    #[test]
    fn many_stars_cost_their_number() {
        for line in ["a*b ", "*a ", "**a*** "] {
            assert!(Stars::of(&line.repeat(200_000)).count() >= 200_000);
        }
    }
}
