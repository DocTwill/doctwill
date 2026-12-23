//! The title of a slide whose author wrote it into a plain text box.
//!
//! No placeholder says so, but one sees it: its letters are the largest of the slide, or bold where the
//! others as large are not, it is short, and it stands above the text. A slide on which nothing stands
//! out like that has no title, because a wrong one is worse than none.
use unicode_normalization::char::is_combining_mark;

/// The most words and rows of a title. One in a hundred of those in placeholders has more.
const WORDS: usize = 25;
const ROWS: f64 = 5.0;
/// How far down a title begins, as a share of the height of the slide.
const TOP: f64 = 0.5;
/// How many times larger than all that follows in the same text its first lines are if they alone are the
/// title.
pub(crate) const ABOVE: f64 = 1.15;
/// How many times larger than all other letters those of a title are that has other text above it.
const FAR: f64 = 1.5;
/// How far a text may reach into the one below it, as a share of the height.
const SLACK: f64 = 0.01;
/// How much of a title may lie on another text that begins above it. That would be a remark on it.
const LAID: f64 = 0.25;
/// The level of a title: that of the deck stands above it.
pub(crate) const LEVEL: u8 = 2;
/// The most lines of a title in a placeholder for text. More of them are points without a mark.
const LINES: usize = 2;
/// The marks of a list and the arrows of a conclusion that people type.
const MARKS: [&str; 12] = ["-", "–", "•", "·", "*", "=>", "->", "→", "⇒", "➔", "➜", "➢"];
/// The most words of a text that is alone on its slide. Its letters are larger than these, in tenths of a
/// point: those of a text box of which nobody has changed the size.
const ALONE: usize = 12;
const USUAL: u32 = 180;

/// A line with words, as one sees it: a paragraph, or what stands in one behind a break.
#[derive(Clone, Debug, Default)]
pub(crate) struct Line {
    pub text: String,
    /// The size of its largest letters, in tenths of a point.
    pub size: u32,
    /// Whether most of it is bold.
    pub bold: bool,
    /// The size of its last letters, and whether they are bold.
    pub end: (u32, bool),
    pub rows: f64,
    /// Whether it has a mark or a number of a list, and whether it is nothing but a formula.
    pub listed: bool,
    pub formula: bool,
    /// Where it begins, in whatever the caller counts.
    pub at: usize,
}

/// A line in hand, up to a break or the end of its paragraph.
#[derive(Default)]
pub(crate) struct Hand {
    pub line: Line,
    /// The size of its largest letters in hundredths of a point, and how many of them are not bold and are.
    size: Option<i32>,
    heavy: [usize; 2],
    /// The size of its last letters in hundredths of a point, and whether they are bold.
    end: (i32, bool),
    /// Whether another one stands above it in its paragraph.
    soft: bool,
}

impl Hand {
    /// The first one of a paragraph.
    pub fn new(at: usize) -> Self {
        let line = Line {
            at,
            formula: true,
            ..Line::default()
        };
        Self {
            line,
            ..Self::default()
        }
    }

    /// The one behind the break that ends this one.
    pub fn below(&self, at: usize) -> Self {
        Self {
            soft: self.soft || self.size.is_some(),
            ..Self::new(at)
        }
    }

    pub fn say(&mut self, words: &str, size: i32, bold: bool) {
        if !words.trim().is_empty() {
            self.size = self.size.max(Some(size));
        }
        if words.contains(char::is_alphanumeric) {
            self.end = (size, bold);
        }
        self.line.text.push_str(words);
        self.heavy[usize::from(bold)] += words.len();
    }

    /// Add it to those of its text if one sees something of it. Its letters are drawn at so much of their
    /// size, and `rows` tells how many rows it takes with letters of a size.
    pub fn end(self, fit: f64, rows: impl FnOnce(f64) -> f64, lines: &mut Vec<Line>) {
        let drawn = |size: i32| f64::from(size) * fit;
        let tenths = |size: f64| (size / 10.0).round() as u32;
        let Some(size) = self.size.map(drawn) else {
            return;
        };
        let line = Line {
            size: tenths(size),
            bold: self.heavy[1] > self.heavy[0],
            end: (tenths(drawn(self.end.0)), self.end.1),
            rows: rows(size),
            ..self.line
        };
        add(lines, line, self.soft);
    }
}

/// A text of a slide, or a table.
pub(crate) struct Text {
    /// Its lines, or none if it is a table.
    pub lines: Vec<Line>,
    /// The left, top, right and bottom of its letters.
    pub seen: [f64; 4],
    /// Whether its lines run across the slide.
    pub level: bool,
    /// Whether it stands in a placeholder for text, which mostly holds points.
    pub body: bool,
}

/// How many of the first lines of a text in a placeholder for the title are the title: all of them if none
/// stands out.
pub(crate) fn within(lines: &[Line]) -> usize {
    match first(lines) {
        0 => lines.len(),
        many => many,
    }
}

/// Whether lines are short enough for a title.
pub(crate) fn short(head: &[Line]) -> bool {
    let words: usize = head.iter().map(|line| words(&line.text)).sum();
    let rows: f64 = head.iter().map(|line| line.rows).sum();
    words <= WORDS && rows <= ROWS
}

impl Text {
    /// Whether it has words and not only numbers, signs and formulas.
    fn speaks(&self) -> bool {
        let words = |line: &Line| !line.formula && letters(&line.text);
        self.lines.is_empty() || self.lines.iter().any(words)
    }

    fn largest(&self) -> u32 {
        self.lines.iter().map(|line| line.size).max().unwrap_or(0)
    }

    /// Its first lines, if they can be a title.
    fn head(&self, height: f64) -> Option<&[Line]> {
        if !self.level || self.seen[1] > TOP * height {
            return None;
        }
        let head = &self.lines[..first(&self.lines)];
        let points = head.iter().filter(|line| point(&line.text)).count();
        let list = points > 1
            || head.len() > 1 && head.iter().any(|line| line.listed)
            || self.body && head.len() > LINES && !head[1..].iter().all(|line| small(&line.text));
        let says = head.iter().any(|line| !line.formula && letters(&line.text))
            && !head.iter().any(|line| address(&line.text));
        (short(head) && says && !list).then_some(head)
    }
}

/// Add a line to those of its text. One behind a `soft` break belongs to the line above unless that stands
/// out from it. A small letter goes on with a sentence, and so does what follows a small word if the letters
/// do not change there: "Study of" and "196 stars" are one title.
fn add(lines: &mut Vec<Line>, line: Line, soft: bool) {
    if let Some(last) = lines.last_mut().filter(|_| soft) {
        let stands_out = |(size, bold): (u32, bool)| {
            larger(size, line.size, ABOVE) || bold && !line.bold && size >= line.size
        };
        let goes_on = small(&line.text) || small_end(&last.text) && !stands_out(last.end);
        if goes_on && !address(&line.text) || !stands_out((last.size, last.bold)) {
            if line.text.len() > last.text.len() {
                last.bold = line.bold;
            }
            last.text.push(' ');
            last.text.push_str(&line.text);
            last.size = last.size.max(line.size);
            last.end = line.end;
            last.rows += line.rows;
            last.formula &= line.formula;
            return;
        }
    }
    lines.push(line);
}

/// How many of these lines stand out from all below them: they are larger, or bold where the others are
/// not. All of them if they are alike, and none if it is otherwise.
pub(crate) fn first(lines: &[Line]) -> usize {
    let Some(top) = lines.first() else {
        return 0;
    };
    let alike = |line: &&Line| (line.size, line.bold) == (top.size, top.bold);
    let many = lines.iter().take_while(alike).count();
    let below = &lines[many..];
    let most = below.iter().map(|line| line.size).max().unwrap_or(0);
    let bolder = top.bold && most <= top.size && !below.iter().any(|line| line.bold);
    match larger(top.size, most, ABOVE) || bolder {
        true => many,
        false => 0,
    }
}

/// Which of the texts of a slide of this height is its title, and how many of its lines.
pub(crate) fn title(texts: &[Text], height: f64) -> Option<(usize, usize)> {
    let heads = texts.iter().enumerate();
    let heads = heads.filter_map(|(at, text)| Some((at, text.head(height)?)));
    let heads: Vec<(usize, &[Line])> = heads.collect();
    let weight = |head: &[Line]| (head[0].size, head[0].bold);
    let most = heads.iter().map(|(_, head)| weight(head)).max()?;
    let mut best = heads.iter().filter(|(_, head)| weight(head) == most);
    // Several that are alike are the heads of columns, or labels.
    let (Some(&(at, head)), None) = (best.next(), best.next()) else {
        return None;
    };
    let (own, (size, bold)) = (&texts[at], most);
    let others = texts.iter().enumerate().filter(|(other, _)| *other != at);
    let others: Vec<&Text> = others
        .map(|(_, text)| text)
        .filter(|t| t.speaks())
        .collect();
    let largest = others.iter().map(|text| text.largest()).max().unwrap_or(0);
    let above = |text: &&Text| text.seen[3] <= own.seen[1] + SLACK * height;
    let below = |text: &&Text| text.seen[1] < own.seen[1] && share(own.seen, text.seen) > LAID;
    // Two lines in a placeholder for text are what somebody says below that other text.
    let far = larger(size, largest, FAR) && !(own.body && head.len() > 1);
    if others.iter().any(above) && !far || others.iter().any(below) {
        return None;
    }
    let alone = others.iter().all(|text| text.lines.is_empty()) && head.len() == own.lines.len();
    if alone {
        let words: usize = head.iter().map(|line| words(&line.text)).sum();
        return (words <= ALONE && size > USUAL).then_some((at, head.len()));
    }
    let as_bold = |line: &Line| line.bold && line.size >= size;
    let bolder = bold && !others.iter().any(|text| text.lines.iter().any(as_bold));
    (size > largest || size == largest && bolder).then_some((at, head.len()))
}

/// Whether a line begins with a small letter, as the rest of a sentence does.
fn small(text: &str) -> bool {
    text.trim_start().starts_with(char::is_lowercase)
}

/// Whether the last word of a line is a small one, as "of" and "the" are, which seldom ends a title.
fn small_end(text: &str) -> bool {
    let last = text.split_whitespace().next_back().unwrap_or_default();
    last.chars().count() < 4 && !last.is_empty() && last.chars().all(char::is_lowercase)
}

/// Whether somebody typed the mark of a list or an arrow before a line.
pub(crate) fn marked(text: &str) -> bool {
    let first = text.split_whitespace().next();
    first.is_some_and(|own| MARKS.contains(&own))
}

/// Whether somebody typed the mark or the number of a list before a line.
fn point(text: &str) -> bool {
    let first = text.split_whitespace().next().unwrap_or_default();
    let number = first.trim_start_matches('(').strip_suffix(['.', ')']);
    marked(text)
        || number.is_some_and(|own| {
            (1..=2).contains(&own.len()) && own.bytes().all(|own| own.is_ascii_digit())
        })
}

pub(crate) fn larger(size: u32, other: u32, times: f64) -> bool {
    f64::from(size) >= f64::from(other) * times
}

/// The share of the first area that the other one covers.
fn share([a, b, c, d]: [f64; 4], [p, q, r, s]: [f64; 4]) -> f64 {
    let shared = (c.min(r) - a.max(p)).max(0.0) * (d.min(s) - b.max(q)).max(0.0);
    shared / ((c - a) * (d - b)).max(1.0)
}

/// Whether a text names a place on the web or a mailbox.
pub(crate) fn address(text: &str) -> bool {
    let mailbox = |word: &str| {
        let parts = word.split_once('@');
        parts.is_some_and(|(name, host)| !name.is_empty() && host.contains('.'))
    };
    text.contains("://") || text.contains("www.") || text.split_whitespace().any(mailbox)
}

/// The signs that stand for a word or a part of one, without blanks between them.
fn sign(c: char) -> bool {
    c >= '\u{2E80}' && c.is_alphabetic()
}

/// Whether a text has two letters in a row, or a sign of East Asia.
pub(crate) fn letters(text: &str) -> bool {
    let mut before = false;
    text.chars().any(|c| {
        let letter = c.is_alphabetic();
        sign(c) || letter && std::mem::replace(&mut before, letter) || {
            before = letter;
            false
        }
    })
}

/// The words of a text. Two signs of East Asia count as one.
pub(crate) fn words(text: &str) -> usize {
    let (mut words, mut signs, mut within) = (0, 0, false);
    for c in text.chars() {
        if sign(c) {
            (signs, within) = (signs + 1, false);
        } else if c.is_alphanumeric() {
            words += usize::from(!std::mem::replace(&mut within, true));
        } else if !is_combining_mark(c) {
            within = false;
        }
    }
    words + usize::div_ceil(signs, 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEIGHT: f64 = 100.0;

    fn line(text: &str, size: u32, bold: bool) -> Line {
        Line {
            text: text.to_owned(),
            size,
            bold,
            end: (size, bold),
            rows: 1.0,
            ..Line::default()
        }
    }

    fn text(seen: [f64; 4], lines: &[Line]) -> Text {
        Text {
            lines: lines.to_vec(),
            seen,
            level: true,
            body: false,
        }
    }

    const HEAD: [f64; 4] = [5.0, 5.0, 60.0, 15.0];
    const BODY: [f64; 4] = [5.0, 30.0, 95.0, 90.0];

    #[test]
    fn the_largest_letters_above_the_text_are_the_title() {
        let body = text(BODY, &vec![line("Sales grew", 180, false); 3]);
        let of = |head: Text| title(&[text(BODY, &body.lines), head], HEIGHT);
        assert_eq!(of(text(HEAD, &[line("Results", 280, false)])), Some((1, 1)));
        assert_eq!(of(text(HEAD, &[line("Results", 180, true)])), Some((1, 1)));
        assert_eq!(of(text(HEAD, &[line("Results", 180, false)])), None);
        assert_eq!(of(text(HEAD, &[line("Results", 160, true)])), None);
        // Numbers, addresses, long texts, and what stands in the lower half.
        assert_eq!(of(text(HEAD, &[line("2026", 280, false)])), None);
        assert_eq!(of(text(HEAD, &[line("www.example.org", 280, false)])), None);
        assert_eq!(
            of(text(HEAD, &[line("Mail to me@example.org", 280, false)])),
            None
        );
        assert_eq!(
            of(text(HEAD, &[line("Results @ home", 280, false)])),
            Some((1, 1))
        );
        let long = "word ".repeat(26);
        assert_eq!(of(text(HEAD, &[line(&long, 280, false)])), None);
        let low = [5.0, 92.0, 60.0, 99.0];
        assert_eq!(of(text(low, &[line("Results", 280, false)])), None);
        let mut turned = text(HEAD, &[line("Results", 280, false)]);
        turned.level = false;
        assert_eq!(of(turned), None);
    }

    #[test]
    fn a_title_below_other_text_is_much_larger() {
        let above = [5.0, 5.0, 95.0, 20.0];
        let of = |size| {
            let head = text([5.0, 30.0, 95.0, 45.0], &[line("Results", size, false)]);
            title(
                &[text(above, &[line("Yearly meeting", 200, false)]), head],
                HEIGHT,
            )
        };
        assert_eq!((of(290), of(300)), (None, Some((1, 1))));
        // Two lines in a placeholder for text are none, however large.
        let two = |body: bool, many: usize| {
            let lines = [line("Thank you", 400, false), line("Ask us", 400, false)];
            let mut head = text([5.0, 30.0, 95.0, 45.0], &lines[..many]);
            head.body = body;
            title(
                &[text(above, &[line("Yearly meeting", 200, false)]), head],
                HEIGHT,
            )
        };
        assert_eq!(two(true, 2), None);
        assert_eq!((two(false, 2), two(true, 1)), (Some((1, 2)), Some((1, 1))));
    }

    #[test]
    fn several_that_are_alike_or_lie_on_the_text_are_none() {
        let body = || text(BODY, &[line("Sales grew", 180, false)]);
        let head = |left: f64| {
            let seen = [left, 5.0, left + 30.0, 15.0];
            text(seen, &[line("Results", 280, false)])
        };
        assert_eq!(title(&[head(5.0), body()], HEIGHT), Some((0, 1)));
        assert_eq!(title(&[head(5.0), head(50.0), body()], HEIGHT), None);
        let at = |top: f64| {
            let mut head = head(5.0);
            head.seen = [10.0, top, 60.0, top + 10.0];
            title(&[body(), head], HEIGHT)
        };
        assert_eq!((at(26.0), at(40.0)), (Some((1, 1)), None));
    }

    #[test]
    fn the_first_lines_of_a_text_can_be_the_title() {
        let lines = |first: Line| {
            let below = line("Sales grew", 200, false);
            text(HEAD, &[first, below.clone(), below])
        };
        assert_eq!(
            title(&[lines(line("Results", 230, false))], HEIGHT),
            Some((0, 1))
        );
        assert_eq!(
            title(&[lines(line("Results", 200, true))], HEIGHT),
            Some((0, 1))
        );
        assert_eq!(title(&[lines(line("Results", 220, false))], HEIGHT), None);
        // A list is no title of several lines.
        let mut list = text(HEAD, &[line("One", 280, false), line("Two", 280, false)]);
        let body = || text(BODY, &[line("Sales grew", 180, false)]);
        list.lines[1].listed = true;
        assert_eq!(title(&[list, body()], HEIGHT), None);
    }

    #[test]
    fn points_without_a_mark_are_no_title() {
        let of = |body, lines: &[&str]| {
            let lines: Vec<Line> = lines.iter().map(|text| line(text, 280, false)).collect();
            let many = lines.len();
            let mut head = text(HEAD, &lines);
            head.body = body;
            title(
                &[head, text(BODY, &[line("Sales grew", 180, false)])],
                HEIGHT,
            ) == Some((0, many))
        };
        assert!(of(false, &["National Chapter", "Poland"]));
        // Somebody typed the marks, or the numbers.
        assert!(
            !of(false, &["- Sales", "- Costs"]) && !of(false, &["Thanks", "- Sales", "- Costs"])
        );
        assert!(!of(false, &["1. Sales", "2) Costs"]) && !of(false, &["(1) Sales", "• Costs"]));
        assert!(of(false, &["Results:", "2. Costs"]) && of(false, &["2025.", "2026. A year"]));
        // Three lines of a placeholder for text, unless they are one sentence.
        assert!(of(true, &["National Chapter", "Poland"]));
        assert!(
            !of(true, &["Title", "Author", "Source"]) && of(false, &["Title", "Author", "Source"])
        );
        assert!(of(
            true,
            &["A reader", "designed for labs", "that supports your work"]
        ));
    }

    #[test]
    fn a_line_behind_a_break_is_one_of_its_own_if_the_one_above_stands_out() {
        let of = |parts: &[(&str, u32, bool)]| {
            let mut lines = Vec::new();
            for (at, (text, size, bold)) in parts.iter().enumerate() {
                add(&mut lines, line(text, *size, *bold), at > 0);
            }
            let lines = lines.into_iter();
            lines.map(|line| (line.text, line.size)).collect::<Vec<_>>()
        };
        let two = |a: &str, b: &str| vec![(a.to_owned(), 400), (b.to_owned(), 200)];
        let one = |text: &str, size| vec![(text.to_owned(), size)];
        assert_eq!(of(&[("A", 400, false), ("B", 200, false)]), two("A", "B"));
        assert_eq!(of(&[("A", 400, false), ("B", 380, false)]), one("A B", 400));
        assert_eq!(of(&[("A", 200, false), ("B", 400, false)]), one("A B", 400));
        assert_eq!(of(&[("A", 200, false), ("B", 200, true)]), one("A B", 200));
        assert_eq!(of(&[("A", 200, true), ("B", 200, false)]).len(), 2);
        assert_eq!(of(&[("A", 400, false), ("b", 200, false)]), one("A b", 400));
        assert_eq!(
            of(&[("A", 400, false), ("www.b.org", 200, false)]),
            two("A", "www.b.org")
        );
    }

    #[test]
    fn a_title_whose_letters_change_before_the_break_goes_on_behind_a_small_word() {
        let of = |above: &str, end: (u32, bool), below: &str| {
            let mut lines = vec![Line {
                end,
                ..line(above, 440, true)
            }];
            add(&mut lines, line(below, 280, false), true);
            lines.len()
        };
        assert_eq!(of("The stars Analysis of", (280, false), "196 stars"), 1);
        // The letters change at the break, the words above it are complete, or an address follows.
        assert_eq!(of("The stars Analysis of", (440, true), "196 stars"), 2);
        assert_eq!(of("The stars Analysis", (280, false), "Ada Novak"), 2);
        assert_eq!(
            of("The stars Analysis of", (280, false), "www.stars.org"),
            2
        );
    }

    #[test]
    fn a_text_alone_on_its_slide_is_a_title_if_somebody_made_it_large() {
        let of = |words: &str, size| title(&[text(HEAD, &[line(words, size, false)])], HEIGHT);
        assert_eq!(of("Questions?", 400), Some((0, 1)));
        assert_eq!(of("Questions?", 180), None);
        assert_eq!(of(&"word ".repeat(13), 400), None);
    }

    #[test]
    fn words_are_counted_in_all_writings() {
        assert_eq!(words("Costs, and 3.5 more"), 5);
        assert_eq!(words("今年の予算"), 3);
        assert_eq!(words("مُحَمَّد يكتب"), 2);
        assert!(letters("of") && letters("章") && !letters("A 4 b") && !letters("12 %"));
    }
}
