//! The entries of a table of contents, told from the words of a line: a title, a row of leaders and
//! the number of a page.
use doctwill_core::letters::Letter;

/// The points of a row of leaders. A full stop and an ellipsis are four.
const ROW: usize = 5;
/// The middle dots of a row of leaders in Japanese or Korean. Three of them are an ellipsis.
const MIDDLE: usize = 4;
/// The letters or digits before the number of a page that is counted by annexes or chapters.
const PART: usize = 4;
/// One number in so many can be lower than the one before it, where a part of a book counts anew.
const FALLS: usize = 8;

/// Whether a row of points or a line stands behind the last word of a text, and the number of a
/// page behind it, as in an entry of a table of contents. `before` tells whether the text stands
/// behind such a row.
pub fn leaders(text: &str, before: bool) -> (bool, bool) {
    let text = several(text).map_or(text, |(end, _)| &text[..end]);
    let mut rest = text.trim_end_matches(char::is_letter_or_digit);
    let number = &text[rest.len()..];
    let digits = number.ends_with(char::is_numeric);
    let roman = || number.chars().all(|c| "ivxlcIVXLC".contains(c));
    let capital = number.len() == 1 && number.bytes().all(|b| b.is_ascii_uppercase());
    let page = match capital && !rest.is_empty() {
        true => annex(rest),
        false => digits || roman(),
    };
    if !page {
        return (false, false);
    }
    // "S-1", "A–3" and "4-12" are the numbers of pages as well.
    let part = rest.strip_suffix(['-', '\u{2010}', '\u{2011}', '–']);
    if let Some(part) = part.filter(|_| digits) {
        let before = part.trim_end_matches(char::is_letter_or_digit);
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

/// The pages that an entry can have: a line of numbers is none.
const PAGES: usize = 32;

/// Where the first of several numbers of pages ends with which a text ends, and where it begins:
/// "18 – 19", "78, 181", "47 + 103". An amount has no blank behind its comma, and a range rises.
fn several(text: &str) -> Option<(usize, usize)> {
    let blank = |c: char| c.is_whitespace() || c == '\u{ad}';
    // The text before the number that it ends with, and the number.
    let last = |text: &str| {
        let rest = text.trim_end_matches(|c: char| c.is_ascii_digit());
        let number = &text[rest.len()..];
        let page = (1..=PART).contains(&number.len());
        page.then(|| Some((rest.len(), number.parse::<u32>().ok()?)))?
    };
    let (mut at, mut value) = last(text)?;
    let mut found = None;
    for _ in 1..PAGES {
        let before = text[..at].trim_end_matches(blank);
        let Some(sign) = before.chars().next_back() else {
            return found;
        };
        let apart = before.len() < at;
        let rest = &before[..before.len() - sign.len_utf8()];
        let end = rest.trim_end_matches(blank).len();
        let Some((from, first)) = last(&text[..end]) else {
            return found;
        };
        let joined = match sign {
            '-' | '–' => apart && end < rest.len() && first < value,
            ',' => apart,
            '+' | '&' => true,
            _ => false,
        };
        if !joined {
            return found;
        }
        found = Some((end, from));
        (at, value) = (from, first);
    }
    found
}

/// Whether a capital right behind the leaders is the letter of an annex: "Glossary ..... D". Behind
/// the number of a page it begins the next part of an index.
fn annex(before: &str) -> bool {
    let row = before.trim_end_matches(|c: char| c == '*' || c.is_whitespace());
    row.ends_with(|c| sign(c).is_some())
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

/// Where the values of a line begin that stand behind a row of leaders with words before it. More
/// than one are entries that run on, or those of two columns.
pub fn values(line: &str) -> impl Iterator<Item = usize> + '_ {
    let (mut row, mut title) = (Row::default(), false);
    line.char_indices().filter_map(move |(at, c)| {
        let word = c.is_letter_or_digit();
        let value = title && word && row.whole();
        title |= word;
        // A bracket or the sign of a currency can stand before the value.
        if word || !row.whole() {
            row.goes_on(c);
        }
        value.then_some(at)
    })
}

/// The number of the page that an entry of a table of contents ends with, and the letters of its
/// annex or chapter before it: nothing but leaders stands between the title and them. An amount
/// ("1,204", "3.50") is a value and no page. A roman number has no value here.
fn page(text: &str) -> Option<(&str, Option<u32>)> {
    let text = text.trim_end();
    let text = several(text).map_or(text, |(end, _)| &text[..end]);
    let title = text.trim_end_matches(char::is_alphanumeric);
    let number = &text[title.len()..];
    if number.ends_with(char::is_numeric) && number.chars().count() > PART {
        return None;
    }
    let rest = title.trim_end_matches(['-', '\u{2010}', '\u{2011}', '–']);
    let title = rest.trim_end_matches(char::is_alphanumeric);
    let near = title.chars().rev().filter(|&c| c != '*');
    let mut near = near.take_while(|&c| c.is_whitespace() || sign(c).is_some());
    let mut row = Row::default();
    let leads = title.contains(char::is_alphanumeric) && near.any(|c| row.goes_on(c));
    let page = leads && leaders(text, false).1;
    page.then(|| (&rest[title.len()..], number.parse().ok()))
}

/// The number of a page in a field of its own, and the letters of its annex or chapter before it.
/// The first page stands for a range of pages. A roman number has no value here.
pub fn number(text: &str) -> Option<(&str, Option<u32>)> {
    let text = text.trim_matches(|c: char| c == '*' || c.is_whitespace());
    let text = match several(text) {
        Some((end, 0)) => &text[..end],
        _ => text,
    };
    let digits = |t: &str| (1..=PART).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_digit());
    if digits(text) {
        return Some(("", text.parse().ok()));
    }
    let Some(at) = text.find(['-', '\u{2010}', '\u{2011}', '–']) else {
        // One capital can be a mark or the name of a class.
        let roman = |set: &str| text.chars().all(|c| set.contains(c));
        let roman = !text.is_empty() && roman("ivxlc") || text.len() > 1 && roman("IVXLC");
        return roman.then_some(("", None));
    };
    let (part, last) = (text[..at].trim_end(), &text[at..]);
    let last = last.trim_start_matches(|c: char| !c.is_alphanumeric());
    let letters = part.chars().count();
    if !digits(last) || !(1..=PART).contains(&letters) || !part.chars().all(char::is_alphanumeric) {
        return None;
    }
    let (first, last) = (part.parse::<u32>().ok(), last.parse::<u32>().ok());
    if first.is_some() && first < last {
        return Some(("", first));
    }
    Some((part, last))
}

/// The number of a page that a text begins with behind a row of leaders, and the words after it.
pub fn leading(text: &str) -> Option<(&str, &str)> {
    let signs = |c: char| sign(c).is_some() || c.is_whitespace() || c == '*';
    let rest = text.trim_start_matches(signs);
    let mut row = Row::default();
    let leaders = text[..text.len() - rest.len()].chars();
    if !leaders.filter(|&c| c != '*').any(|c| row.goes_on(c)) {
        return None;
    }
    let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
    let page = rest[..end].trim_end_matches('*');
    number(page)?;
    Some((page, rest[end..].trim_start()))
}

/// The last entry in a text, with what stands before it, and the words behind the number of its
/// page: they begin the next entry.
pub fn parted(text: &str) -> Option<(&str, &str)> {
    let at = values(text).last()?;
    let end = at + text[at..].find(char::is_whitespace)?;
    let (before, rest) = (&text[..end], text[end..].trim_start());
    (!rest.is_empty() && entry(before.trim_end_matches('*'))).then_some((before, rest))
}

/// Whether a text is an entry of a table of contents.
pub fn entry(text: &str) -> bool {
    page(text).is_some()
}

/// The title of an entry without the few points that lead to its number. `brief` cuts off a row of them,
/// and one point, an ellipsis or both belong to the last word.
pub fn unled(title: &str) -> &str {
    let words = title.trim_end_matches(|c: char| c.is_whitespace() || sign(c).is_some());
    let row = title[words.len()..].trim();
    let points: usize = row.chars().filter_map(sign).map(|sign| sign.0).sum();
    let ellipsis = points > 2 && !row.contains(char::is_whitespace);
    match (2..ROW).contains(&points) && !ellipsis {
        true => words,
        false => title,
    }
}

/// Whether a text is an entry as it is written out: a tab stands before the number of its page.
pub fn written(text: &str) -> bool {
    (text.rsplit_once('\t')).is_some_and(|(title, page)| {
        title.contains(char::is_alphanumeric) && number(page).is_some()
    })
}

/// Whether a text is no heading because of its leaders: it is an entry, or the end of one that has
/// lost its title. A title can end with a row of points that leads to nothing.
pub fn led(text: &str) -> bool {
    let text = text.trim_matches(|c: char| c == '*' || c.is_whitespace());
    entry(text) || text.starts_with(|c| sign(c).is_some()) && leaders(text, false).0
}

/// Whether lines are a table of contents: most of them are entries, and the numbers of their pages
/// do not fall, as the values of a table do.
pub fn listed<T: AsRef<str>>(lines: impl Iterator<Item = T>) -> bool {
    let (mut all, mut entries, mut falls) = (0, 0, 0);
    let mut last: Option<(String, u32)> = None;
    for line in lines {
        all += 1;
        let Some((part, number)) = page(line.as_ref()) else {
            continue;
        };
        entries += 1;
        let next = number.map(|number| (part.to_owned(), number));
        if let (Some((before, last)), Some((part, number))) = (&last, &next) {
            falls += usize::from(before == part && number < last);
        }
        last = next;
    }
    entries * 2 > all && falls * FALLS <= entries
}

/// A text with a tab for the leaders before the number of a page, as a Word file has its contents.
/// None if no line of it ends with such a number. A line to write on ("____ 12") stays.
pub fn brief(text: &str) -> Option<String> {
    let ends = |line: &str| entry(line.trim_end_matches('*'));
    if !text.lines().any(ends) {
        return None;
    }
    let mut out = String::with_capacity(text.len());
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        let mut from = 0;
        if ends(line) {
            // Where the signs and blanks before a letter begin, and the row that they are.
            let (mut start, mut row) = (0, Row::default());
            let blank = line.rfind(char::is_whitespace);
            // Whether the text is stressed so far, its last letter, and where it was read to.
            let (mut open, mut last, mut read) = (false, ' ', 0);
            for (at, c) in line.char_indices() {
                if sign(c).is_some() || c.is_whitespace() || c == '*' {
                    row.goes_on(if c == '*' { ' ' } else { c });
                    continue;
                }
                let number = c.is_numeric() || blank.is_none_or(|blank| blank < at);
                if row.whole() && number && !line[start..at].contains('_') {
                    for c in line[read..start].chars() {
                        open ^= c == '*' && last != '*';
                        last = c;
                    }
                    read = start;
                    let (ends, begins) = emphasis(open, last, &line[start..at]);
                    out.push_str(&line[from..start]);
                    out.push_str(&ends);
                    out.push('\t');
                    out.push_str(&begins);
                    from = at;
                }
                (start, row) = (at + c.len_utf8(), Row::default());
            }
        }
        out.push_str(&line[from..]);
    }
    Some(out)
}

/// The asterisks in a row of leaders: those that end the emphasis of the title before it, and those
/// that begin the one of the number. The ones around leaders alone go with them. `open` tells whether
/// the title is stressed at its end, which is the letter `last`.
fn emphasis(mut open: bool, last: char, row: &str) -> (String, String) {
    let (mut ends, mut begins) = (String::new(), String::new());
    let mut rest = row;
    while let Some(at) = rest.find('*') {
        let before = rest[..at].chars().last().unwrap_or(last);
        let behind = rest[at..].trim_start_matches('*');
        let signs = &rest[at..rest.len() - behind.len()];
        if open && !before.is_whitespace() {
            open = false;
            if begins.is_empty() {
                ends.push_str(signs);
            }
            begins.clear();
        } else if behind.starts_with(char::is_whitespace) {
            // A sign of a note behind the title.
            ends.push_str(signs);
        } else {
            open = true;
            begins.push_str(signs);
        }
        rest = behind;
    }
    (ends, begins)
}

#[cfg(test)]
mod tests {
    use super::{brief, entry, leaders, led, listed, values};

    #[test]
    fn an_entry_can_have_several_pages() {
        for (text, want) in [
            ("Complaints ......... 18 – 19", "Complaints\t18 – 19"),
            ("The Mill ........... 78, 181", "The Mill\t78, 181"),
            ("**COSMO ............. 47 + 103**", "**COSMO\t47 + 103**"),
            (
                "The Bakery ........ 3, 14, 15 - 17",
                "The Bakery\t3, 14, 15 - 17",
            ),
        ] {
            assert_eq!(brief(text).as_deref(), Some(want));
        }
        for text in [
            "The Mill ........... 1,204",
            "The Mill ........... 19 – 18",
            "The Mill ........... 380 / 610",
            "Call ............... 419 896 – 2337 – 3",
            "The sum of 78, 181",
        ] {
            assert!(!entry(text), "{text}");
        }
    }

    #[test]
    fn a_tab_stands_for_the_leaders_of_an_entry() {
        for (text, want) in [
            ("1.1 The Flood ........ 12", "1.1 The Flood\t12"),
            ("The Flood. . . . . . .xii", "The Flood\txii"),
            ("**The Flood ........ 12**", "**The Flood\t12**"),
            ("*The Flood ........* 12", "*The Flood*\t12"),
            ("**3. The Flood**........ 12", "**3. The Flood**\t12"),
            ("The Flood* ........ 12", "The Flood*\t12"),
            ("The Flood ........ **12**", "The Flood\t**12**"),
            ("*The Flood ........* **12**", "*The Flood*\t**12**"),
            ("**The** Flood **........** 12", "**The** Flood\t12"),
            (
                "The Flood ...... **12** *The Mill ......* 14",
                "The Flood\t**12** *The Mill*\t14",
            ),
            ("はじめに …… 3", "はじめに\t3"),
            ("The Flood ........ A-3", "The Flood\tA-3"),
            (
                "The Flood ........ 12 The Mill ...... 14",
                "The Flood\t12 The Mill\t14",
            ),
            (
                "Contents\nThe Flood ........ 12\nNo. ...... of",
                "Contents\nThe Flood\t12\nNo. ...... of",
            ),
        ] {
            assert_eq!(brief(text).as_deref(), Some(want));
        }
        for text in [
            "Revenue ........ 1,204",
            "He waited ...... for 12 days",
            "The Flood 12",
            "",
            "......",
        ] {
            assert_eq!(brief(text), None, "{text}");
        }
        assert_eq!(
            brief("Signed ________ 12").as_deref(),
            Some("Signed ________ 12")
        );
    }

    #[test]
    fn a_long_line_takes_no_longer_than_its_length() {
        let entries = ["The Mill ...... 12 ", "*The Mill* ...... 12 ", "ab......"];
        let entries = entries.map(|part| part.repeat(100_000 / part.len()));
        let word = "a".repeat(40_000);
        for text in entries.iter().chain([&word]) {
            let text = format!("{text} ........ 12");
            // On a busy machine one slow reading says nothing.
            let quick = |_| {
                let start = std::time::Instant::now();
                assert!(brief(&text).unwrap().ends_with("\t12"));
                start.elapsed().as_millis() < 1000
            };
            assert!((0..5).any(quick), "{}", &text[..20]);
        }
    }

    #[test]
    fn values_stand_behind_leaders() {
        for (text, want) in [
            ("The Flood ........ 12", &["12"][..]),
            (
                "The Flood ........ 12 The Mill . . . . . . 14 The Oven ……… 20",
                &[
                    "12 The Mill . . . . . . 14 The Oven ……… 20",
                    "14 The Oven ……… 20",
                    "20",
                ],
            ),
            ("課題 ・・・・22", &["22"]),
            (
                "| Anna Miller ........ | (614) 682-6676 |",
                &["614) 682-6676 |"],
            ),
            ("Name ________ Date ________", &["Date ________"]),
            ("The Flood ........", &[]),
            ("........ 12", &[]),
            ("He went south. ... 1902", &[]),
        ] {
            let found: Vec<_> = values(text).map(|at| &text[at..]).collect();
            assert_eq!(found, want, "{text}");
        }
    }

    #[test]
    fn the_numbers_of_contents_do_not_fall() {
        let lines = |numbers: &[&str]| {
            let line = |n: &&str| format!("The Flood ........ {n}");
            listed(numbers.iter().map(line))
        };
        assert!(lines(&["3", "7", "7", "12"]));
        assert!(lines(&["iii", "xii", "1", "4", "9"]));
        assert!(lines(&["1-1", "1-30", "2-1", "2-9"]));
        // A second part of the book counts from one.
        assert!(lines(&["3", "7", "9", "12", "2", "4", "6", "8"]));
        assert!(!lines(&["412", "97", "508", "33"]));
        assert!(!lines(&["3", "7", "a", "b"]));
        assert!(!lines(&["1,204", "2,310", "4,115"]));
    }

    #[test]
    fn an_entry_ends_with_the_number_of_a_page_and_no_amount() {
        for text in [
            "The Flood ........ 12",
            "The Flood . . . . . xviii",
            "GLOSSARY ......S-1",
            "GLOSSARY ...... D",
            "GLOSSARY ...... **C",
            "課題 ・・・・22",
        ] {
            assert!(entry(text), "{text}");
        }
        for text in [
            "Revenue ........ 1,204",
            "Coffee ........ 3.50",
            "Coffee ........ 3 50",
            "Tax ........ 12 %",
            "The Flood ........",
            "The Flood 12",
            "Population ........ 41203",
            "Insulation ........ F4H",
            "Coffee ........ é",
            "The Flood ........ 12 **T**",
            "The Flood ........ 12 C",
            "........ 12",
            "",
        ] {
            assert!(!entry(text), "{text}");
        }
    }

    #[test]
    fn leaders_make_no_heading() {
        for text in [
            "The Flood ........ 12",
            "GLOSSARY ........ D",
            "........ 12",
            "**........ J-1**",
            "............",
            "____________",
        ] {
            assert!(led(text), "{text}");
        }
        for text in [
            "The Flood",
            "And then...",
            "The Flood ............",
            "はじめに …………",
            "He waited ............ for 12 days",
            "Revenue ........ 1,204",
            "........ The Flood",
            "THE EVENING NEWS\n____________",
            "Signature ____________",
            "Part 2",
            "A",
            "2026",
            "",
        ] {
            assert!(!led(text), "{text}");
        }
    }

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
