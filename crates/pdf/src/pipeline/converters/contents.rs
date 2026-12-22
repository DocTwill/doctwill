//! The entries of a table of contents, told from the words of a line: a title, a row of leaders and
//! the number of a page.

/// The points of a row of leaders. A full stop and an ellipsis are four.
const ROW: usize = 5;
/// The middle dots of a row of leaders in Japanese or Korean. Three of them are an ellipsis.
const MIDDLE: usize = 4;
/// The letters or digits before the number of a page that is counted by annexes or chapters.
const PART: usize = 4;

/// Whether a row of points or a line stands behind the last word of a text, and the number of a
/// page behind it, as in an entry of a table of contents. `before` tells whether the text stands
/// behind such a row.
pub fn leaders(text: &str, before: bool) -> (bool, bool) {
    let mut rest = text.trim_end_matches(char::is_alphanumeric);
    let number = &text[rest.len()..];
    let digits = number.ends_with(char::is_numeric);
    if !digits && !number.chars().all(|c| "ivxlcIVXLC".contains(c)) {
        return (false, false);
    }
    // "S-1", "A–3" and "4-12" are the numbers of pages as well.
    let part = rest.strip_suffix(['-', '\u{2010}', '\u{2011}', '–']);
    if let Some(part) = part.filter(|_| digits) {
        let before = part.trim_end_matches(char::is_alphanumeric);
        let letters = part[before.len()..].chars().count();
        if (1..=PART).contains(&letters) {
            rest = before;
        }
    }
    let (text, mut row) = match rest.rfind(char::is_alphabetic) {
        Some(at) => (&rest[at..], Row::default()),
        None => (rest, if before { Row(ROW, 0) } else { Row::default() }),
    };
    let whole = row.whole() || text.chars().any(|c| row.goes_on(c));
    (whole, whole && !number.is_empty())
}

/// What a letter adds to a row of leaders, as points and as middle dots, if it is a sign of one.
fn sign(c: char) -> Option<(usize, usize)> {
    match c {
        '.' | '_' | '\u{b7}' | '\u{2024}' => Some((1, 0)),
        '\u{2025}' | '\u{2026}' | '\u{22ef}' => Some((3, 0)),
        '・' | '･' => Some((1, 1)),
        _ => None,
    }
}

/// The signs of a row of leaders so far, as points, and how many of the last ones are middle dots.
#[derive(Default)]
struct Row(usize, usize);

impl Row {
    fn whole(&self) -> bool {
        self.0 >= ROW || self.1 >= MIDDLE
    }

    /// Whether the row is one of leaders with the next letter of its text.
    fn goes_on(&mut self, c: char) -> bool {
        if !c.is_whitespace() {
            *self = match sign(c) {
                Some((points, 0)) => Self(self.0 + points, 0),
                Some((points, middle)) => Self(self.0 + points, self.1 + middle),
                None => Self::default(),
            };
        }
        self.whole()
    }
}

#[cfg(test)]
mod tests {
    use super::leaders;

    #[test]
    fn a_row_of_leaders_and_the_number_of_a_page() {
        for text in [
            "The Flood ........ 12",
            "The Flood . . . . . . xii",
            "The Flood ________ 12",
            "GLOSSARY OF TERMS . . . . . . .S-1",
            "Appendix 3 ........... A–3",
            "Setting up .......... 4-12",
            "課題 ・・・・22",
            "はじめに …… 3",
            "はじめに ⋯⋯ 3",
        ] {
            assert_eq!(leaders(text, false), (true, true), "{text}");
        }
        assert_eq!(leaders("The Flood ........", false), (true, false));
        // The number is a run of its own.
        assert_eq!(leaders("12", true), (true, true));
        assert_eq!(leaders("S-12", true), (true, true));
        assert_eq!(leaders("", true), (true, false));
        for text in [
            "He went south. ... 1902",
            "そして・・・ 2010",
            "The Flood 12",
            "a text of the years 1901-12",
            "The Flood ........ and more",
            "",
        ] {
            assert_eq!(leaders(text, false), (false, false), "{text}");
        }
    }
}
