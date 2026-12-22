//! The titles in a plain text file. It has no marks for them, only the habits of its writers: a line
//! of signs below a title, or titles that begin at the left while all other text is indented.
use crate::Lines;

/// Deeper titles are rare, and Markdown has no more levels.
const DEEPEST: usize = 6;
/// So many lines from the start can hold the title of the whole text.
pub(super) const OPENING: usize = 60;
/// Words that a title does not begin with a capital
const SMALL: [&str; 20] = [
    "a", "an", "and", "as", "at", "by", "for", "from", "in", "its", "of", "on", "or", "that",
    "the", "this", "to", "via", "with", "without",
];

pub(super) struct Titles<'a> {
    text: &'a str,
    /// The signs that underline titles, each with whether they stand above as well. The first
    /// ones belong to the highest level, as in reStructuredText.
    styles: Vec<(u8, bool)>,
    /// Whether most lines are indented, as in the documents of the IETF, once it is asked for
    hanging: Option<bool>,
}

fn blank(line: &str) -> bool {
    line.trim_start().is_empty()
}

fn indented(line: &str) -> bool {
    line.starts_with([' ', '\t'])
}

/// The sign that fills a whole line, such as `-----`, and how often it stands there.
fn rule(line: &str) -> Option<(u8, usize)> {
    let sign = *line.as_bytes().first()?;
    // Outlook draws a line of `_` above the mail that it answers.
    if sign.is_ascii_alphanumeric() || !b"=-~^\"'`*+#".contains(&sign) {
        return None;
    }
    let line = line.trim_end().as_bytes();
    (line.len() > 2 && line.iter().all(|b| *b == sign)).then_some((sign, line.len()))
}

/// Whether a text is short enough for a title, and no row of a table.
fn short(text: &str) -> bool {
    text.chars().count() < 99
        && text.contains(char::is_alphanumeric)
        && !text.contains("  ")
        && !text.contains(['\t', '|'])
}

/// Whether a line below a title is as long as the title. A longer one parts the text.
fn underlines(title: &str, length: usize) -> bool {
    let signs = title.chars().count();
    // An ideograph takes the room of two letters.
    let wide = title.chars().filter(|c| *c >= '\u{1100}').count();
    (signs.saturating_sub(1)..=signs + wide + 3).contains(&length)
}

/// How many numbers a title begins with: three for `3.2.1 Methods`, one for `Appendix A. Terms`.
fn numbers(line: &str) -> Option<usize> {
    let first = line.split(' ').next()?;
    let appendix = first.eq_ignore_ascii_case("appendix");
    let line = if appendix {
        &line[first.len() + 1..]
    } else {
        line
    };
    let (number, title) = line.split_once(' ')?;
    let title = title.trim();
    let digits =
        |part: &str| (1..4).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit());
    let mut parts = number.trim_end_matches(['.', ':']).split('.');
    let first = parts.next()?;
    let letter = first.len() == 1 && first.bytes().all(|b| b.is_ascii_uppercase());
    let known = digits(first) || letter && (appendix || number.contains('.'));
    let depth = 1 + parts.clone().count();
    let ends = title.ends_with(['.', ',', ';', ':']);
    (known && parts.all(digits) && short(title) && !ends).then_some(depth)
}

/// Whether the words of a line begin with capitals, as those of a title.
fn capitalized(line: &str) -> bool {
    let mut words = line.trim_end().split(' ');
    let plain = |word: &str| {
        let word = word.trim_matches(['(', ')', ',']);
        let mut small = false;
        // Names in a program change to capitals inside of a word.
        word.chars().all(|c| {
            let grows = c.is_uppercase() && small;
            small = c.is_lowercase();
            !grows && (c.is_alphabetic() || matches!(c, '\'' | '’' | '-' | '/'))
        })
    };
    let begins = |word: &str| word.trim_start_matches('(').starts_with(char::is_uppercase);
    line.chars().count() < 99
        && line.chars().filter(|c| c.is_alphabetic()).count() > 3
        && words.clone().next().is_some_and(begins)
        && words.all(|word| plain(word) && (begins(word) || SMALL.contains(&word)))
}

/// Whether most lines of a text are indented.
fn hanging(text: &str) -> bool {
    let (mut all, mut hanging) = (0usize, 0usize);
    for line in text.split('\n').filter(|line| !line.is_empty()) {
        match indented(line) {
            true if blank(line) => {}
            true => (all, hanging) = (all + 1, hanging + 1),
            false => all += 1,
        }
    }
    hanging * 2 > all
}

/// Whether a line of signs only stands above a title that has the same line below it.
pub(super) fn above(line: &str, rest: &Lines) -> bool {
    let Some(rule) = rule(line) else {
        return false;
    };
    let mut after = rest.clone().map(|(_, line)| line);
    let title = after.next().map(str::trim).unwrap_or_default();
    short(title)
        && title.chars().count() <= rule.1
        && after.next().and_then(self::rule) == Some(rule)
}

/// How much the margins at the left and at the right of a line differ
fn aside(line: &str, width: usize) -> usize {
    let line = line.trim_end();
    let words = line.trim_start().chars().count();
    let left = line.chars().count() - words;
    (2 * left + words).abs_diff(width)
}

/// The title of a whole text in the middle of its page, as the documents of the IETF have it: below
/// the lines that name the author, and above the first title at the left. Reads the lines that it
/// takes and gives them as one, with their number.
pub(super) fn centered(text: &str, line: &str, rest: &mut Lines) -> Option<(String, usize)> {
    let titled = |line: &str| short(line.trim()) && !line.contains('\t');
    if !indented(line) || !titled(line) {
        return None;
    }
    let opening = text.split('\n').take(OPENING);
    let width = opening.map(|line| line.trim_end().chars().count()).max()?;
    let middle = |line: &str| aside(line, width) <= 2;
    let mut after = rest.clone().map(|(_, line)| line);
    let more: Vec<&str> = after
        .by_ref()
        .take_while(|line| !blank(line))
        .take(4)
        .collect();
    let lines = || more.iter().copied();
    if !middle(line) || more.len() > 3 || !lines().all(|line| titled(line) && middle(line)) {
        return None;
    }
    // The first title at the left has a line of its own, above a text that is indented.
    let mut next = after.skip_while(|line| blank(line));
    let first = next.next()?;
    let alone = !indented(first) && next.next().is_some_and(blank);
    let below = next.find(|line| !blank(line))?;
    if !alone || !indented(below) || numbers(first).is_none() && !capitalized(first) {
        return None;
    }
    let title = std::iter::once(line).chain(lines()).map(str::trim);
    let title = title.collect::<Vec<_>>().join(" ");
    if title.ends_with(['.', ':', ',']) {
        return None;
    }
    let count = 1 + more.len();
    for _ in 1..count {
        rest.next();
    }
    Some((title, count))
}

impl<'a> Titles<'a> {
    pub fn new(text: &'a str) -> Self {
        Self {
            text,
            styles: vec![],
            hanging: None,
        }
    }

    /// The level of the title in a line, and whether the line below only underlines it.
    pub fn level(
        &mut self,
        before: Option<&str>,
        line: &str,
        rest: &mut Lines,
    ) -> Option<(usize, bool)> {
        let above = before.and_then(rule);
        if above.is_none() && !before.is_none_or(blank) || rule(line).is_some() {
            return None;
        }
        let below = rest.peek().map_or("", |&(_, line)| line);
        if let Some(under) = rule(below) {
            let title = line.trim();
            let framed = above == Some(under) && title.chars().count() <= under.1;
            let entry = ["- ", "* ", "+ "]
                .iter()
                .any(|mark| title.starts_with(mark));
            if !short(title) || entry || !framed && (indented(line) || !underlines(title, under.1))
            {
                return None;
            }
            let style = (under.0, framed);
            let known = self.styles.iter().position(|known| *known == style);
            let level = known.unwrap_or_else(|| {
                self.styles.push(style);
                self.styles.len() - 1
            });
            return Some(((level + 1).min(DEEPEST), true));
        }
        if indented(line) || !blank(below) {
            return None;
        }
        let depth = numbers(line);
        if depth.is_none() && !capitalized(line)
            || !*self.hanging.get_or_insert_with(|| hanging(self.text))
        {
            return None;
        }
        // The text of a title is indented. A title of a lower level can come first.
        let next = rest
            .clone()
            .map(|(_, line)| line)
            .find(|line| !blank(line))?;
        let lower = || numbers(next) > depth;
        // The highest level is left to the title of the whole text.
        (indented(next) || depth.is_some() && lower())
            .then(|| ((depth.unwrap_or(1) + 1).min(DEEPEST), false))
    }
}
