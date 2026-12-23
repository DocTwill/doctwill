//! Words side by side on a printed line, and whether a reading keeps them so.
//!
//! A reading may set the words of one line apart only where the page divides
//! them: a rule between them, a column beside another one, a table. Where one
//! reading of a page keeps two neighbours of a line together, and another
//! reading puts other words between them or another order, the other one says
//! something that the page does not. Both readings are counted against each
//! other: the places that a new reading mends, and those that it breaks. So
//! is a reading which puts two lines that begin with a label, such as "2" and
//! "2a" of a form, into one row where the first view kept them in rows of
//! their own: a number then stands beside the wrong text. A label stays beside
//! its words unless the words wrap from the line above.
use doctwill_core::letters::Letter;
use doctwill_pdf::QuickMap;
use std::borrow::Cow;
use std::cell::{Cell, OnceCell};
use std::collections::{BTreeSet, HashMap, HashSet};

use unicode_normalization::UnicodeNormalization;

/// Letters and digits around a place between two pieces, as in the evidence
/// of the paint order. Shorter lines say too little to be found again.
pub(crate) const WINDOW: usize = 8;
/// Labelled lines compared in pairs on one page.
const MAX_LABELS: usize = 256;
/// Pairs of labelled lines in one row.
const MAX_PAIRS: usize = 20_000;
/// Letters that another reading may put into a place: the digits of a note.
const INSERTED: usize = 3;
/// Places looked for once more with letters inside, on one page. A page with
/// more lost places is torn in any case.
const MAX_SEARCHES: usize = 32;

/// The letters and digits of a printed line from left to right, and the
/// places where one of its pieces ends and the next one begins.
#[derive(Debug)]
pub(crate) struct Line {
    chars: Vec<char>,
    joints: Vec<Joint>,
    /// The block of the reading that holds the last piece so far.
    block: usize,
    /// The lowest and the highest baseline of its pieces, and the largest size.
    low: f32,
    high: f32,
    em: f32,
}

impl Default for Line {
    fn default() -> Self {
        Self {
            chars: Vec::new(),
            joints: Vec::new(),
            block: 0,
            low: f32::MAX,
            high: f32::MIN,
            em: 0.,
        }
    }
}

/// A place that a reading breaks: the blocks of the reading on both sides,
/// and the band of the page that holds the printed lines around it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Break {
    pub blocks: (usize, usize),
    pub low: f32,
    pub high: f32,
}

#[derive(Debug, Clone, Copy)]
struct Joint {
    /// Where the next piece starts in the letters of the line.
    at: usize,
    /// The page itself sets the two pieces apart.
    divided: bool,
    /// The piece before is a label at the start of the line, and the words
    /// of the line follow it.
    label: bool,
    /// The blocks of the reading that hold the piece before and the next one.
    blocks: (usize, usize),
}

impl Line {
    /// The next piece of the line, whether the page sets it apart from the
    /// piece before, whether that piece is the label of the line, and the
    /// block of the reading that holds the piece.
    pub fn push(&mut self, text: &str, divided: bool, label: bool, block: usize) {
        if !self.chars.is_empty() {
            self.joints.push(Joint {
                at: self.chars.len(),
                divided,
                label,
                blocks: (self.block, block),
            });
        }
        self.block = block;
        self.chars.extend(letters(text));
    }

    /// The baseline and the size of the piece pushed last.
    pub fn at(&mut self, y: f32, em: f32) {
        self.low = self.low.min(y);
        self.high = self.high.max(y);
        self.em = self.em.max(em);
    }

    /// The band of the page that holds the line, with half a line around
    /// it for raised and lowered marks.
    fn band(&self, blocks: (usize, usize)) -> Break {
        let (low, high) = if self.low <= self.high {
            (self.low - 0.5 * self.em, self.high + 0.5 * self.em)
        } else {
            (f32::MIN, f32::MAX)
        };
        Break { blocks, low, high }
    }

    /// The letters around each place which the page does not divide, where
    /// in them the place is, and the blocks on both sides with the band of
    /// the line.
    fn windows(&self) -> impl Iterator<Item = (&[char], usize, Break)> {
        let n = self.chars.len();
        self.joints
            .iter()
            .filter(|j| !j.divided)
            .filter_map(move |j| {
                let from = j.at.saturating_sub(WINDOW / 2);
                let to = (from + WINDOW).min(n);
                let from = to.saturating_sub(WINDOW);
                (to - from == WINDOW && from < j.at && j.at < to)
                    .then(|| (&self.chars[from..to], j.at - from, self.band(j.blocks)))
            })
    }

    /// Each label with the first words behind it, where these begin, and the
    /// block of the label with the band of the line.
    fn labelled(&self) -> impl Iterator<Item = (&[char], usize, Break)> {
        let labels = self.joints.iter().filter(|j| j.label);
        labels.filter_map(|j| {
            let line = self.chars.get(..j.at + WINDOW)?;
            Some((line, j.at, self.band((j.blocks.0, j.blocks.0))))
        })
    }
}

/// How often the two sides of a place stand in a reading with at most a few
/// letters between them: a note or a digit that the first reading lost.
fn apart(window: &[char], split: usize, chars: &[char]) -> usize {
    let (left, right) = window.split_at(split);
    let mut count = 0;
    for i in 0..chars.len().saturating_sub(WINDOW - 1) {
        if chars[i..].starts_with(left) {
            let rest = &chars[i + left.len()..];
            count += usize::from(
                (1..=INSERTED).any(|g| rest.get(g..).is_some_and(|r| r.starts_with(right))),
            );
        }
    }
    count
}

/// The letters and digits of a text without their accents, which readings
/// can put on another letter, and with ligatures written out.
pub(crate) fn letters(text: &str) -> impl Iterator<Item = char> + '_ {
    // A sign of ASCII stays as it is and lets no accent pass, so what stands between two of them is
    // taken apart by itself.
    let mut rest = text;
    let pieces = std::iter::from_fn(move || {
        let plain = rest.bytes().next()?.is_ascii();
        let end = rest.bytes().position(|c| c.is_ascii() != plain);
        let (piece, after) = rest.split_at(end.unwrap_or(rest.len()));
        rest = after;
        Some(if plain { (piece, "") } else { ("", piece) })
    });
    pieces.flat_map(|(plain, other)| {
        let plain = plain.bytes().filter(u8::is_ascii_alphanumeric);
        let other = other.nfkd().filter(|c| c.is_letter_or_digit());
        plain.map(char::from).chain(other)
    })
}

/// What another reading does with the places that the first one keeps, and
/// with those that it separates.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Kept {
    /// Places between two pieces of a line that the first reading keeps
    /// together, and that the page does not divide.
    pub kept: usize,
    /// Of these, the places that the other reading separates.
    pub lost: usize,
    /// Places that the other reading keeps together and the first one not.
    pub mended: usize,
    /// Pairs of labelled lines which the other reading puts into one row,
    /// and the first one into rows of their own.
    pub merged: usize,
    /// The blocks of the other reading on both sides of each place that it
    /// separates, and of each pair of labelled lines that it merges, with
    /// the bands of their lines.
    pub breaks: Vec<Break>,
}

impl Kept {
    pub fn broken(&self) -> bool {
        self.lost > 0 || self.merged > 0
    }
}

/// How often a reading has each place, its letters one after the other, and
/// the labelled lines in each of its rows.
struct Found {
    places: Vec<usize>,
    chars: Vec<char>,
    rows: Vec<Vec<usize>>,
}

/// The rows of a reading that begin with a label of the page and its words.
struct Homes {
    /// By row: the words it begins with.
    of: Vec<Option<usize>>,
    /// By words: the lines that no row begins with.
    lost: Vec<usize>,
}

impl Homes {
    fn new(lines: &[Line], heads: &HashMap<&[char], usize>, rows: &[String]) -> Self {
        let mut lost = vec![0_usize; heads.len()];
        let mut starts: HashMap<&[char], usize> = HashMap::new();
        for (line, words, _) in lines.iter().flat_map(Line::labelled) {
            if let Some(&id) = heads.get(&line[words..]) {
                starts.insert(line, id);
                lost[id] += 1;
            }
        }
        let sizes: BTreeSet<usize> = starts.keys().map(|line| line.len()).collect();
        let longest = sizes.last().copied().unwrap_or_default();
        let of = rows.iter().map(|row| {
            let row: Vec<char> = letters(row).take(longest).collect();
            let mut found = sizes.iter().filter_map(|n| starts.get(row.get(..*n)?));
            let id = found.next().copied()?;
            lost[id] = lost[id].saturating_sub(1);
            Some(id)
        });
        let of = of.collect();
        Self { of, lost }
    }

    /// Whether words stand in this row by chance: each of their lines begins
    /// a row, and this is none of these.
    fn stranger(&self, words: usize, row: usize) -> bool {
        self.lost[words] == 0 && self.of[row] != Some(words)
    }
}

/// The places of the lines in both readings. A place stands together where
/// its letters follow each other in the text of a reading, also from one of
/// its blocks into the next. A row is a paragraph, a heading or a row of a
/// table, whose fields follow each other: labelled lines are counted by row.
pub(crate) fn kept(lines: &[Line], before: &[String], after: &[String]) -> Kept {
    // The places in the order of the page, so that the searches below go to
    // the same places in every run.
    let mut places: QuickMap<&[char], (usize, usize, Vec<Break>)> = QuickMap::default();
    let mut order: Vec<&[char]> = Vec::new();
    for (window, split, at) in lines.iter().flat_map(Line::windows) {
        let place = places.entry(window).or_insert_with(|| {
            order.push(window);
            (0, split, Vec::new())
        });
        place.0 += 1;
        place.2.push(at);
    }
    let mut heads: HashMap<&[char], usize> = HashMap::new();
    let mut owner: Vec<Break> = Vec::new();
    for (line, words, at) in lines.iter().flat_map(Line::labelled) {
        let (words, next) = (&line[words..], heads.len());
        if next < MAX_LABELS && !heads.contains_key(words) {
            heads.insert(words, next);
            owner.push(at);
        }
    }
    if places.is_empty() && heads.len() < 2 {
        return Kept::default();
    }
    let ids: QuickMap<&[char], usize> = order.iter().enumerate().map(|(i, w)| (*w, i)).collect();
    // A key of the last eight characters tells most places on the page apart
    // from the few that count.
    const { assert!(WINDOW == 8) };
    let next = |key: u64, c: char| key << 8 ^ u64::from(c).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let mut keys = vec![false; 1 << 16];
    for w in places.keys().chain(heads.keys()) {
        keys[(w.iter().fold(0, |k, c| next(k, *c)) >> 48) as usize] = true;
    }
    let find = |rows: &[String]| {
        let mut out = Found {
            places: vec![0; ids.len()],
            chars: Vec::new(),
            rows: Vec::new(),
        };
        // The key runs on from one row into the next, as the places do.
        let mut key = 0;
        for row in rows {
            let from = out.chars.len();
            out.chars.extend(letters(row));
            let mut here = Vec::new();
            for at in from..out.chars.len() {
                key = next(key, out.chars[at]);
                if at + 1 < WINDOW || !keys[(key >> 48) as usize] {
                    continue;
                }
                let window = &out.chars[at + 1 - WINDOW..=at];
                if let Some(&id) = ids.get(window) {
                    out.places[id] += 1;
                }
                // A label counts in the row that holds all of its words.
                if at + 1 - WINDOW >= from
                    && let Some(&id) = heads.get(window)
                {
                    here.push(id);
                }
            }
            here.sort_unstable();
            here.dedup();
            out.rows.push(here);
        }
        out
    };
    let (old, new) = (find(before), find(after));
    let mut out = Kept::default();
    let mut searches = MAX_SEARCHES;
    for (id, window) in order.iter().enumerate() {
        let (count, split, breaks) = &places[window];
        let (a, mut b) = (old.places[id].min(*count), new.places[id].min(*count));
        if a > b && searches > 0 {
            searches -= 1;
            b = b.max(apart(window, *split, &new.chars).min(*count));
        }
        out.kept += a;
        out.lost += a.saturating_sub(b);
        out.mended += b.saturating_sub(a);
        if a > b {
            out.breaks.extend(breaks);
        }
    }
    // Labelled lines which the first reading has, and those it has together.
    let seen: HashSet<usize> = old.rows.iter().flatten().copied().collect();
    let mut together: HashSet<(usize, usize)> = HashSet::new();
    let mut budget = MAX_PAIRS;
    let pairs = |row: &[usize], budget: &mut usize| {
        let mut out = Vec::new();
        for (i, a) in row.iter().enumerate() {
            for b in &row[i + 1..] {
                if *budget == 0 {
                    return out;
                }
                *budget -= 1;
                out.push((*a, *b));
            }
        }
        out
    };
    for row in &old.rows {
        together.extend(pairs(row, &mut budget));
    }
    let mut homes = None;
    for (n, row) in new.rows.iter().enumerate() {
        for (a, b) in pairs(row, &mut budget) {
            if seen.contains(&a) && seen.contains(&b) && !together.contains(&(a, b)) {
                // The words of a line that has a row of its own are other
                // words here: beside "1 High" a cell says "Moderate use", and
                // "2 Moderate" is the next row.
                let homes = homes.get_or_insert_with(|| Homes::new(lines, &heads, after));
                if homes.stranger(a, n) || homes.stranger(b, n) {
                    continue;
                }
                out.merged += 1;
                let (a, b) = (owner[a], owner[b]);
                out.breaks.push(Break {
                    blocks: (a.blocks.0, b.blocks.0),
                    low: a.low.min(b.low),
                    high: a.high.max(b.high),
                });
            }
        }
    }
    out
}

/// How many pieces of a page another reading puts out of the order that the
/// first one gives them, as few as can be: pieces are found by their letters
/// where these stand once in each reading, and a piece that a reading lacks
/// or has twice says nothing.
pub(crate) fn moved(pieces: &[String], before: &[String], after: &[String]) -> usize {
    let (old, new) = (places(pieces, before), places(pieces, after));
    let mut both: Vec<(usize, usize)> = old
        .into_iter()
        .zip(new)
        .filter_map(|(a, b)| Some((a?, b?)))
        .collect();
    both.sort_unstable();
    both.dedup_by_key(|p| p.0);
    // The longest run of pieces in the same order in both readings.
    let mut tails: Vec<usize> = Vec::new();
    for &(_, b) in &both {
        let at = tails.partition_point(|&t| t < b);
        if at == tails.len() {
            tails.push(b);
        } else {
            tails[at] = b;
        }
    }
    both.len() - tails.len()
}

/// Where the letters of each piece stand among the letters of some rows.
fn places(pieces: &[String], rows: &[String]) -> Vec<Option<usize>> {
    let index = Index::of(rows);
    pieces.iter().map(|p| index.place(p)).collect()
}

/// The letters of the rows of a reading, where each row begins among them,
/// and where each run of a few letters does, to look for many pieces in one
/// reading.
pub(crate) struct Index {
    chars: Vec<char>,
    rows: Vec<usize>,
    /// How many pieces were looked for, and the places of the runs, made when there are many.
    asked: Cell<usize>,
    runs: OnceCell<QuickMap<[char; WINDOW], Vec<usize>>>,
}

/// Pieces that are looked for in all the letters. The places of all runs cost as much as these.
const FEW: usize = 32;

impl Index {
    pub fn of(rows: &[String]) -> Self {
        let (mut chars, mut starts) = (Vec::new(), Vec::with_capacity(rows.len()));
        for row in rows {
            starts.push(chars.len());
            chars.extend(letters(row));
        }
        Self {
            chars,
            rows: starts,
            asked: Cell::new(0),
            runs: OnceCell::new(),
        }
    }

    /// Where a run of letters stands. More places than three make a piece ambiguous in any case.
    fn starts(&self, run: &[char; WINDOW]) -> Cow<'_, [usize]> {
        let runs = || self.chars.windows(WINDOW).enumerate();
        self.asked.set(self.asked.get() + 1);
        if self.asked.get() <= FEW {
            let same = runs().filter(|(_, other)| other[0] == run[0] && *other == run);
            return same.map(|(at, _)| at).take(3).collect();
        }
        let all = self.runs.get_or_init(|| {
            let mut all: QuickMap<[char; WINDOW], Vec<usize>> = QuickMap::default();
            for (at, run) in runs() {
                let Ok(run) = run.try_into() else { continue };
                let seen = all.entry(run).or_default();
                if seen.len() < 3 {
                    seen.push(at);
                }
            }
            all
        });
        Cow::Borrowed(all.get(run).map_or(&[], Vec::as_slice))
    }

    /// Where the letters of a piece stand among the letters of all rows, if
    /// they stand there once and the piece has enough of them to be found.
    pub fn place(&self, piece: &str) -> Option<usize> {
        let piece: Vec<char> = letters(piece).collect();
        let starts = self.starts(piece.first_chunk()?);
        let mut found = (starts.iter()).filter(|&&at| self.chars[at..].starts_with(&piece));
        let first = *found.next()?;
        (found.next().is_none() && starts.len() < 3).then_some(first)
    }

    /// The row that holds the letter at a place.
    pub fn row(&self, at: usize) -> usize {
        self.rows.partition_point(|&from| from <= at) - 1
    }

    /// Where a row begins, and its letters.
    pub fn line(&self, row: usize) -> (usize, &[char]) {
        let from = self.rows[row];
        let to = self.rows.get(row + 1).copied();
        (from, &self.chars[from..to.unwrap_or(self.chars.len())])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(pieces: &[(&str, bool, bool)]) -> Line {
        let mut l = Line::default();
        for (i, (text, divided, label)) in pieces.iter().enumerate() {
            l.push(text, *divided, *label, i);
        }
        l
    }

    fn rows(rows: &[&str]) -> Vec<String> {
        rows.iter().map(|r| (*r).to_owned()).collect()
    }

    fn form() -> [Line; 2] {
        [
            line(&[
                ("2", false, false),
                ("Did or will any officer", false, true),
            ]),
            line(&[("2a", false, false), ("Become a director", false, true)]),
        ]
    }

    #[test]
    fn a_label_has_to_stay_beside_its_words() {
        let before = rows(&["2 Did or will any officer", "2a Become a director"]);
        let same = kept(&form(), &before, &before);
        assert_eq!((same.kept, same.lost, same.merged), (2, 0, 0));
        // The first digit of a label alone: its words follow another label.
        let after = rows(&["2", "2", "Did or will any officer", "a | Become a director"]);
        let out = kept(&form(), &before, &after);
        let blocks: Vec<_> = out.breaks.iter().map(|b| b.blocks).collect();
        assert_eq!((out.lost, blocks), (1, vec![(0, 1)]));
    }

    #[test]
    fn two_labelled_lines_stay_in_rows_of_their_own() {
        // Both labels in one field, both lines in the next one.
        let before = rows(&["2", "2a", "Did or will any officer", "Become a director"]);
        let after = rows(&["2 2a | Did or will any officer Become a director"]);
        let out = kept(&form(), &before, &after);
        assert_eq!((out.lost, out.merged), (0, 1));
        let lines = [
            line(&[("1.", false, false), ("First entry here", false, true)]),
            line(&[("2.", false, false), ("Second entry here", false, true)]),
        ];
        let before = rows(&["1. First entry here", "2. Second entry here"]);
        let after = rows(&["1. First entry here 2. Second entry here"]);
        assert_eq!(kept(&lines, &before, &after).merged, 1);
        // The first reading had them in one row as well.
        assert_eq!(kept(&lines, &after, &after).merged, 0);
    }

    #[test]
    fn a_cell_that_repeats_the_words_of_another_row_merges_nothing() {
        let cells = |label, words, visits| {
            line(&[
                (label, false, false),
                (words, false, true),
                (visits, false, false),
            ])
        };
        let lines = [
            cells("1", "High", "Moderate use Visits"),
            cells("2", "Moderate", "Stays"),
            cells("3", "Very high", "Calls"),
        ];
        let before = rows(&[
            "1 High Moderate use Visits",
            "2 Moderate Stays",
            "3 Very high Calls",
        ]);
        // The cell beside the first row reaches down to the third.
        let after = rows(&[
            "1 | High | Moderate use | Visits",
            "2 | Moderate | Moderate use | Stays",
            "3 | Very high | Moderate use | Calls",
        ]);
        assert_eq!(kept(&lines, &before, &after).merged, 0);
        // Without a row of its own the line has moved into another one.
        let after = rows(&[
            "1 | High | Moderate use | Visits",
            "3 2 | Very high Moderate | Calls Stays",
        ]);
        assert_eq!(kept(&lines, &before, &after).merged, 1);
    }

    #[test]
    fn a_note_found_inside_a_place_keeps_it() {
        let lines = [line(&[
            ("in various settings [4, 5-", false, false),
            ("]. It is", false, false),
        ])];
        let before = rows(&["in various settings [4, 5- ]. It is"]);
        let after = rows(&["in various settings [4, 5-7]. It is"]);
        assert!(!kept(&lines, &before, &after).broken());
        let after = rows(&["in various settings [4, 5-", "other words", "]. It is"]);
        assert_eq!(kept(&lines, &before, &after).lost, 1);
    }

    #[test]
    fn a_place_the_page_divides_or_the_first_reading_separates_is_free() {
        let lines = [line(&[
            ("the left column ends", false, false),
            ("while the right one", true, false),
        ])];
        let before = rows(&["the left column ends while the right one"]);
        let after = rows(&["while the right one", "the left column ends"]);
        assert!(!kept(&lines, &before, &after).broken());
        let lines = [line(&[
            ("the left column ends", false, false),
            ("while the right one", false, false),
        ])];
        assert_eq!(kept(&lines, &before, &after).lost, 1);
        assert!(!kept(&lines, &after, &after).broken());
        // One block after the other keeps the place.
        let next = rows(&["the left column ends", "while the right one"]);
        assert!(!kept(&lines, &before, &next).broken());
    }

    #[test]
    fn a_reading_mends_what_the_first_one_separates() {
        let lines = [line(&[
            ("the left column ends", false, false),
            ("while the right one", false, false),
        ])];
        let torn = rows(&["while the right one", "the left column ends"]);
        let whole = rows(&["the left column ends while the right one"]);
        let out = kept(&lines, &torn, &whole);
        assert_eq!((out.kept, out.lost, out.mended), (0, 0, 1));
        let out = kept(&lines, &whole, &torn);
        assert_eq!((out.kept, out.lost, out.mended), (1, 1, 0));
        let blocks: Vec<_> = out.breaks.iter().map(|b| b.blocks).collect();
        assert_eq!(blocks, vec![(0, 1)]);
    }

    /// Texts of a few parts each, drawn by lot.
    fn draw(count: usize, parts: &[&str], mut each: impl FnMut(&[&str])) {
        let mut seed = 7u64;
        let mut next = |count: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 8) as usize % count
        };
        for _ in 0..count {
            let text: Vec<_> = (0..next(9)).map(|_| parts[next(parts.len())]).collect();
            each(&text);
        }
    }

    #[test]
    fn letters_are_those_of_the_text_taken_apart() {
        // The two signs below and above a letter change places.
        let parts = [
            "ab",
            "7",
            " ",
            "-",
            "é",
            "e\u{301}",
            "s\u{307}\u{323}",
            "\u{323}",
            "ﬁ",
            "²",
            "½",
            "가",
            "\u{1100}\u{1161}",
            "中",
            "ſ",
            "…",
            "\u{1d400}",
        ];
        draw(20_000, &parts, |text| {
            let text = text.concat();
            let whole: String = text.nfkd().filter(|c| c.is_alphanumeric()).collect();
            assert_eq!(letters(&text).collect::<String>(), whole, "{text:?}");
        });
    }

    #[test]
    fn a_piece_is_found_in_one_place_with_and_without_the_index() {
        let (mut found, mut none) = (0, 0);
        draw(3_000, &["abcd", "abce", "dabc", "12", "é", "x"], |parts| {
            let rows = rows(&[&parts.concat(), "abcdabce", "12xx12xx1"]);
            let index = Index::of(&rows);
            let pieces = || (1..=parts.len()).map(|end| parts[end / 3..end].concat());
            let first: Vec<_> = pieces().map(|piece| index.place(&piece)).collect();
            index.asked.set(FEW);
            let second: Vec<_> = pieces().map(|piece| index.place(&piece)).collect();
            assert_eq!(first, second, "{rows:?}");
            found += first.iter().flatten().count();
            none += first.len() - first.iter().flatten().count();
        });
        assert!(found > 2_000 && none > 2_000, "{found} {none}");
    }

    #[test]
    fn short_lines_are_not_compared() {
        let lines = [line(&[("1", false, false), ("Yes", false, true)])];
        let before = rows(&["1 Yes"]);
        assert!(!kept(&lines, &before, &rows(&["1", "Yes"])).broken());
    }
}
