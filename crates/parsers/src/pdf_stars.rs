//! The stars of a piece of Markdown: marks of emphasis, or signs of the page.
//!
//! The star of a note stands right behind its word, as the marks that end an
//! emphasis do: `**Ann Lee***` is a bold name with a star.
use std::ops::Range;

/// The groups of stars of a paragraph or a cell, and which stars of each are
/// signs of the page.
pub struct Stars<'a> {
    text: &'a str,
    at: usize,
    /// Where the text ends but for blanks.
    end: usize,
    /// The marks of each emphasis that is open, the outer one first.
    open: Vec<usize>,
    /// All these marks, and the fewest that were open since the last look.
    marks: usize,
    least: usize,
    /// Where the last group stands that can end an emphasis.
    closer: usize,
}

impl<'a> Stars<'a> {
    pub fn of(text: &'a str) -> Self {
        let ends = text.trim_end();
        let mut rest = text;
        let closer = loop {
            if ends.ends_with('*') {
                break ends.trim_end_matches('*').len();
            }
            let Some(end) = rest.rfind('*') else {
                break 0;
            };
            let start = rest[..end].trim_end_matches('*').len();
            if rest[..start].ends_with(|c: char| !c.is_whitespace()) {
                break start;
            }
            rest = &rest[..start];
        };
        Self {
            text,
            at: 0,
            end: ends.len(),
            open: Vec::new(),
            marks: 0,
            least: 0,
            closer,
        }
    }

    /// Read the groups before this place.
    fn go(&mut self, at: usize) {
        while self.text[self.at..]
            .find('*')
            .is_some_and(|next| self.at + next < at)
        {
            self.next();
        }
    }

    /// Whether an emphasis is open at this place.
    pub fn open(mut self, at: usize) -> bool {
        self.go(at);
        !self.open.is_empty()
    }

    /// The marks of emphasis that are open at the beginning of this range and
    /// end in it, and those that begin in it and are open at its end.
    pub fn cut(mut self, range: Range<usize>) -> (usize, usize) {
        self.go(range.start);
        let first = self.marks;
        self.least = first;
        self.go(range.end);
        (first - self.least, self.marks - self.least)
    }
}

impl Iterator for Stars<'_> {
    type Item = (Range<usize>, Range<usize>);

    fn next(&mut self) -> Option<Self::Item> {
        let start = self.at + self.text[self.at..].find('*')?;
        let rest = self.text[start..].trim_start_matches('*');
        self.at = self.text.len() - rest.len();
        let count = self.at - start;
        let before = self.text[..start].chars().next_back();
        // Behind a blank at the end: `*Ann Lee **` is a slanted name with a star.
        if let [last] = self.open[..]
            && last < count
            && before.is_some_and(char::is_whitespace)
            && self.at >= self.end
        {
            self.open.clear();
            (self.marks, self.least) = (0, 0);
            return Some((start..self.at, start..self.at - last));
        }
        let mut left = count;
        if before.is_some_and(|c| !c.is_whitespace()) {
            // Three marks are a bold and a slanted one, that end one by one. But
            // one star ends no bold.
            while let Some(last) = self
                .open
                .pop_if(|last| left >= *last || left > 0 && *last > 2)
            {
                let closed = left.min(last);
                left -= closed;
                self.marks -= closed;
                if last > closed {
                    self.open.push(last - closed);
                }
            }
            self.least = self.least.min(self.marks);
        }
        // What is left of them is a sign of the page, unless it opens another
        // emphasis. Behind a letter only one that is closed again does so.
        let edge = |c: char| c.is_whitespace() || ",.;:)]，、。．；：）］｝」』】》〉".contains(c);
        let apart = left < count || before.is_none_or(|c| !c.is_alphanumeric());
        let opens = start < self.closer
            && !rest.starts_with(edge)
            && self.open.last() != Some(&left)
            && (apart || rest.contains('*'));
        if left > 0 && opens {
            self.open.push(left);
            self.marks += left;
            left = 0;
        }
        Some((start..self.at, self.at - left..self.at))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The text without its marks of emphasis, and `^` for each sign of the page.
    fn signs(text: &str) -> String {
        let mut out = text.to_owned();
        let found: Vec<_> = Stars::of(text).collect();
        for (stars, own) in found.into_iter().rev() {
            out.replace_range(stars, &"^".repeat(own.len()));
        }
        out
    }

    #[test]
    fn a_star_behind_a_word_is_no_mark_of_emphasis() {
        for (text, wanted) in [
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
            ("*one line\nand two*", "one line\nand two"),
            ("*Ann Lee **", "Ann Lee ^"),
            ("**Ann Lee* and Bo Kim**", "Ann Lee^ and Bo Kim"),
            ("***Ann Lee* and Bo Kim***", "Ann Lee and Bo Kim^"),
            ("Xi Lu *，  Yu Li *", "Xi Lu ^，  Yu Li ^"),
        ] {
            assert_eq!(signs(text), wanted, "{text}");
        }
        for (text, at, open) in [
            ("**Ann*** and *Bo*", 10, false),
            ("**Ann*** and *Bo*", 15, true),
            ("*all **bold***", 8, true),
            ("Bo* and Ann", 9, false),
        ] {
            assert_eq!(Stars::of(text).open(at), open, "{text}");
        }
        for (text, part, cut) in [
            ("*xi*−1 and", "i*−1", (1, 0)),
            ("Fe1−*xS* and", "1−*x", (0, 1)),
            ("**all *xi*−*jy***", "i*−*j", (1, 1)),
            ("***xi* of all**", "i* of", (1, 0)),
            ("**all of H2O**", "2", (0, 0)),
            ("it.**2**–**4** The", "**2**–**4**", (0, 0)),
        ] {
            let at = text.find(part).unwrap();
            let range = at..at + part.len();
            assert_eq!(Stars::of(text).cut(range), cut, "{text}");
        }
        // A star before a word that nothing closes.
        for (text, wanted) in [
            ("* Ann Lee", "^ Ann Lee"),
            ("*in Bonn *mail: ann*", "in Bonn ^mail: ann"),
            ("*mail: ann", "^mail: ann"),
            ("*p < 0.05\n**p < 0.01", "^p < 0.05\n^^p < 0.01"),
            ("***", "^^^"),
        ] {
            assert_eq!(signs(text), wanted, "{text}");
        }
    }

    #[test]
    fn many_stars_cost_their_number() {
        for text in ["a*b ", "*a ", "**a*** "] {
            assert!(Stars::of(&text.repeat(200_000)).count() >= 200_000);
        }
        // Each star that ends one looks at the marks of all that are open, and
        // each group behind a blank at what follows it.
        let ends = "*a **b ".repeat(100_000) + &"c* ".repeat(100_000);
        assert_eq!(Stars::of(&ends).count(), 300_000);
        let blanks = "*a ".to_owned() + &"** ".repeat(100_000) + &" ".repeat(1 << 20);
        assert_eq!(Stars::of(&blanks).count(), 100_001);
    }
}
