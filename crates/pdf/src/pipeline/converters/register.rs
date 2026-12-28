//! The index at the end of a book, told from the lines of its page.
//!
//! Its entries end with the numbers of pages, "word, 12, 14–16", and stand in the order of the
//! alphabet. No text has both, so there the line behind such a number begins an entry. A line
//! without a number names the entries below it, or goes on where the next word had no room.
use unicode_normalization::UnicodeNormalization;

/// Entries that show an index, and those behind the one above them in the alphabet.
const LEAST: usize = 5;
/// One entry in so many can stand before the one above it: every language has its own order.
const FALLS: usize = 8;
/// The letters that are compared.
const LETTERS: usize = 4;
/// The digits of the number of a page.
const DIGITS: usize = 4;
/// Lines above and below a line that show the right edge of its column.
const NEAR: usize = 40;
/// How far the lines of one column can be set in, in the size of their type. A title in the middle
/// of the page stands further away.
const SET_IN: f32 = 5.;

/// What the words of a line say for an index.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Words {
    /// The first letters.
    first: Option<[char; LETTERS]>,
    /// Whether it begins with a number, and whether with a bracket, which no entry does.
    digit: bool,
    bracket: bool,
    /// Whether it ends with the number of a page, and whether that has as many digits as a year.
    number: bool,
    year: bool,
    /// Whether that number is a field of its own, as a price is.
    apart: bool,
    /// Whether more numbers follow, "12," or "14–".
    open: bool,
}

impl Words {
    pub(super) fn of(text: &str) -> Self {
        let text = text.trim();
        let end = text.strip_suffix([',', '-', '–', ';']);
        let mut first = ['\0'; LETTERS];
        let mut letters = text.chars().skip_while(|c| !c.is_alphabetic()).peekable();
        let lettered = letters.peek().is_some();
        first.iter_mut().zip(letters).for_each(|(to, c)| *to = c);
        let digits = number(end.unwrap_or(text).trim_end());
        Self {
            first: lettered.then_some(first),
            digit: (text.trim_start_matches(['(', '['])).starts_with(|c: char| c.is_numeric()),
            bracket: text.starts_with(['(', '[']),
            number: digits.is_some(),
            year: digits == Some(DIGITS),
            apart: false,
            open: end.is_some(),
        }
    }

    /// The words of a line with those of the run behind it. `gap` tells whether a wide space parts
    /// the two, with no leaders in it.
    pub(super) fn with(self, next: Self, gap: bool) -> Self {
        let apart = next.number && next.first.is_none() && (gap || self.apart);
        Self {
            first: self.first.or(next.first),
            digit: self.digit,
            bracket: self.bracket,
            number: next.number && !apart,
            apart,
            ..next
        }
    }

    /// Its place in the alphabet, without accents and capitals.
    fn place(&self) -> Option<[char; LETTERS]> {
        let small = |c: char| c.to_lowercase().nfd().next().unwrap_or(c);
        self.first.map(|first| first.map(small))
    }
}

/// How many digits the number of a page has with which a text ends: "word, 12", "word 14–16", "word 12 f.".
fn number(text: &str) -> Option<usize> {
    let text = text.strip_suffix("f.").unwrap_or(text);
    let text = text.trim_end_matches(['f', 'n', ')', ' ']);
    let from = text.trim_end_matches(|c: char| c.is_ascii_digit() || matches!(c, '-' | '–'));
    let page = |n: &str| (1..=DIGITS).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit());
    let pages = &text[from.len()..];
    let before = from.chars().next_back();
    let journal = || {
        let (volume, issue) = from.strip_suffix("):")?.rsplit_once('(')?;
        let volume = volume.rsplit([',', ' ']).next()?;
        (page(volume) && page(issue)).then_some(())
    };
    let whole = (before.is_none_or(|c| c.is_whitespace() || matches!(c, ',' | '(' | '.'))
        || journal().is_some())
        && pages.split(['-', '–']).all(page);
    whole.then(|| pages.rsplit(['-', '–']).next().map_or(0, str::len))
}

/// A line of a page.
#[derive(Clone, Copy, Debug)]
pub(super) struct Row {
    pub(super) x0: f32,
    pub(super) x1: f32,
    pub(super) y: f32,
    pub(super) em: f32,
    /// The width of its first word.
    pub(super) word: f32,
    /// Whether leaders stand before its number.
    pub(super) led: bool,
    pub(super) words: Words,
}

/// The lines of an index that surely begin an entry, and those that surely go on with the one above
/// them, for which it is false. None of a page without one.
pub(super) fn turns(lines: impl Iterator<Item = Row> + Clone) -> Vec<(usize, bool)> {
    let (mut entries, mut lettered, mut values, mut years) = (0, 0, 0, 0);
    let mut open = false;
    for Row { words, led, .. } in lines.clone() {
        // Leaders tell the entries by themselves.
        let entry = words.first.is_some() && words.number && !led;
        entries += usize::from(entry);
        years += usize::from(entry && words.year);
        lettered += usize::from(words.first.is_some());
        // A column of numbers is one of a table.
        values += usize::from(words.apart || led || !open && words.number && !entry);
        open = words.open;
    }
    if entries < LEAST || 2 * entries < lettered || 2 * values > entries || 2 * years > entries {
        return Vec::new();
    }
    let rows: Vec<Row> = lines.collect();
    let turns: Vec<_> = (0..rows.len()).map(|i| turn(&rows, i)).collect();
    if !sorted(&rows, &turns) {
        return Vec::new();
    }
    let sure = turns.into_iter().enumerate();
    sure.filter_map(|(i, turn)| Some((i, turn?))).collect()
}

/// Whether a line begins an entry, or goes on with the one above it, if their words say so.
fn turn(rows: &[Row], i: usize) -> Option<bool> {
    let (a, b) = (&rows[i.checked_sub(1)?], &rows[i]);
    let em = a.em.max(b.em);
    // Parts of one line.
    if (a.y - b.y).abs() < 0.5 * em {
        return None;
    }
    if a.words.open {
        return b.words.digit.then_some(false);
    }
    if b.words.digit || b.words.bracket || b.words.first.is_none() {
        return None;
    }
    if a.words.number {
        return Some(true);
    }
    let near = &rows[i.saturating_sub(NEAR)..rows.len().min(i + NEAR)];
    let beside = near.iter().filter(|r| (r.x0 - a.x0).abs() < SET_IN * em);
    let edge = beside.map(|r| r.x1).fold(f32::MIN, f32::max);
    (b.y < a.y && edge - a.x1 > b.word + 0.5 * em).then_some(true)
}

/// Whether the entries stand in the order of the alphabet, all of them or those that stand furthest
/// out: the ones below another entry can have their own order.
fn sorted(rows: &[Row], turns: &[Option<bool>]) -> bool {
    // The entries behind the one above them, and those before it: the outer ones, and all.
    let mut order = [(0, 0); 2];
    // The last entry of each depth.
    let mut above: Vec<(f32, [char; LETTERS])> = Vec::new();
    let mut last = f32::MAX;
    for (row, turn) in rows.iter().zip(turns) {
        // Another column.
        let column = row.y > last;
        last = row.y;
        if column {
            above.clear();
        }
        let Some(word) = row.words.place().filter(|_| column || *turn == Some(true)) else {
            continue;
        };
        let near = 0.5 * row.em;
        while above.pop_if(|entry| entry.0 > row.x0 + near).is_some() {}
        let outer = above.len() == 1;
        match above.last_mut() {
            Some(entry) if row.x0 - entry.0 < near => {
                for (rises, falls) in &mut order[usize::from(!outer)..] {
                    *rises += usize::from(entry.1 < word);
                    *falls += usize::from(word < entry.1);
                }
                entry.1 = word;
            }
            _ => above.push((row.x0, word)),
        }
    }
    let rising =
        |&(rises, falls): &(usize, usize)| rises >= LEAST && falls * FALLS <= rises + falls;
    order.iter().any(rising)
}

#[cfg(test)]
mod tests {
    use super::{turns, Row, Words};

    #[test]
    fn a_line_can_end_with_the_numbers_of_pages() {
        for (text, number, open) in [
            ("Bakery, 12", true, false),
            ("Bakery 14–16", true, false),
            ("Bakery (12, 14)", true, false),
            ("Bakery, 3, 12,", true, true),
            ("41, 43 f.", true, false),
            ("Bakery, 12ff.", true, false),
            ("Bakery, 12 n", true, false),
            ("Bakery", false, false),
            ("Bakery B12", false, false),
            ("1,204 loaves", false, false),
            ("0612345678", false, false),
        ] {
            let words = Words::of(text);
            assert_eq!((words.number, words.open), (number, open), "{text}");
        }
        let far = Words::of("Bakery").with(Words::of("12"), true);
        assert!(far.apart && !far.number);
        let near = Words::of("Bakery,").with(Words::of("12, 14"), false);
        assert!(near.number && !near.apart);
    }

    /// The lines that surely begin an entry, and those that surely go on. A blank before a line sets
    /// it in.
    fn of(lines: &[&str]) -> (Vec<usize>, Vec<usize>) {
        let row = |(i, text): (usize, &&str)| Row {
            x0: 72. + 10. * text.chars().take_while(|&c| c == ' ').count() as f32,
            x1: 72. + 5. * text.chars().count() as f32,
            y: 700. - 12. * i as f32,
            em: 10.,
            word: 5. * text.split_whitespace().next().map_or(0, str::len) as f32,
            led: false,
            words: Words::of(text),
        };
        let turns = turns(lines.iter().enumerate().map(row));
        let of = |begins| turns.iter().filter(move |t| t.1 == begins).map(|t| t.0);
        (of(true).collect(), of(false).collect())
    }

    const WORDS: [&str; 13] = [
        "Abbey, 3",
        "Bakery, 12, 14–16",
        "Čapek, 7, 11, 19, 23,",
        "27, 31",
        "Dam",
        " of the miller, 9",
        "(repaired), 10",
        " after the flood, 11",
        "Families of the millers after",
        "the flood, 40",
        "Mill, 2",
        "Oven, 31",
        "Railway, 21",
    ];

    #[test]
    fn entries_in_the_order_of_the_alphabet_are_an_index() {
        assert_eq!(of(&WORDS), (vec![1, 2, 4, 5, 7, 8, 10, 11, 12], vec![3]));
    }

    #[test]
    fn a_title_above_two_columns_shows_no_room_in_one() {
        // It begins above the end of the longest entry, and ends far to the right of it.
        let mut lines = vec!["              Words of the history of Millbridge"];
        lines.extend(WORDS);
        assert_eq!(of(&lines), (vec![2, 3, 5, 6, 8, 9, 11, 12, 13], vec![4]));
    }

    #[test]
    fn other_lines_with_numbers_are_none() {
        let none = (vec![], vec![]);
        // In the order of their pages.
        let pages = [
            "The Mill 3",
            "Bakery 5",
            "Dam 9",
            "Čapek 12",
            "Flood 14",
            "Abbey 20",
            "Oven 31",
        ];
        assert_eq!(of(&pages), none);
        // Most of them without a number.
        let few = [
            "Abbey", "Bakery", "Dam", "Flood 9", "Mill", "Oven 3", "River", "Wheel",
        ];
        assert_eq!(of(&few), none);
        // Books with their years.
        let books = [
            "Abbey, Mills, 1988",
            "Baker, Ovens, 2003",
            "Dam, Floods, 1975",
            "Miller, Wheels, 1999",
            "Oven, Bread, 2011",
            "Rivers, Boats, 1964",
        ];
        assert_eq!(of(&books), none);
    }
}
