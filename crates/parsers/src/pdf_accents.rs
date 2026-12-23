//! Accents that a PDF draws as characters of their own.
//!
//! Many fonts have no "ć", so a PDF prints "´" over "c". The library gives the
//! accent to the letter that follows it in the file. Depending on the program
//! that wrote the file, that is the wrong one: "Flávia" becomes "Flav́ia" and
//! "Domínguez" becomes "Domıńguez". Other accents stay beside their letter, as
//! in "Lasi´c" and "Ekstro¨ m". Their places on the page tell where they belong.
//! Only accents move: every letter keeps the form the text gives it.
use doctwill_pdf::{
    PdfDocument,
    geometry::{Point, Rect},
    layout::{TextChar, TextSpan},
};
use std::cell::Cell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;
use unicode_normalization::{UnicodeNormalization, char::compose};

/// Larger pages keep their text as it is.
const MAX_CHARS: usize = 100_000;
/// Bytes to search on one page.
const MAX_WORK: usize = 1 << 26;

/// The combining form of an accent.
pub(super) fn mark(c: char) -> Option<char> {
    Some(match c {
        '`' | 'ˋ' => '\u{300}',
        '´' | 'ˊ' => '\u{301}',
        'ˆ' => '\u{302}',
        '˜' => '\u{303}',
        '¯' | 'ˉ' => '\u{304}',
        '˘' => '\u{306}',
        '˙' => '\u{307}',
        '¨' => '\u{308}',
        '˚' => '\u{30a}',
        '˝' => '\u{30b}',
        'ˇ' => '\u{30c}',
        '¸' => '\u{327}',
        '˛' => '\u{328}',
        '\u{300}'..='\u{304}' | '\u{306}'..='\u{308}' | '\u{30a}'..='\u{30c}' => c,
        '\u{327}' | '\u{328}' => c,
        _ => return None,
    })
}

/// A Latin letter without its accents, and the accents. The small letters "ı"
/// and "ȷ" serve as "i" and "j" under an accent.
fn split(c: char) -> (char, Vec<char>) {
    match c {
        'ı' => ('i', Vec::new()),
        'ȷ' => ('j', Vec::new()),
        '\u{c0}'..='\u{24f}' | '\u{1e00}'..='\u{1eff}' => {
            let mut parts = std::iter::once(c).nfd();
            (parts.next().unwrap_or(c), parts.collect())
        }
        _ => (c, Vec::new()),
    }
}

/// A Latin letter without its accents.
fn plain(c: char) -> char {
    if c.is_ascii() { c } else { split(c).0 }
}

/// The letters and digits of a text in lower case and without accents: the
/// same whether the accents of a word stand on its letters or beside them.
pub(super) fn key(text: &str) -> String {
    let mut key = String::with_capacity(text.len());
    let letters = || text.chars().filter(|c| c.is_alphanumeric());
    let bases = letters().filter(|c| mark(*c).is_none()).map(plain);
    bases.for_each(|c| super::pdf_evidence::lower(&mut key, c));
    if key.is_empty() {
        // Accents alone are found by themselves.
        letters().for_each(|c| super::pdf_evidence::lower(&mut key, c));
    }
    key
}

/// A letter on the page with the accents above and below it.
struct Letter {
    from: f32,
    to: f32,
    em: f32,
    c: char,
    marks: Vec<char>,
}

/// The letters of a word without its accents, and its accents in order.
type Spelling = (String, Vec<char>);

/// The letters and accents of a word, and how the page writes it. None if the
/// page has two words of them.
type Words = HashMap<Spelling, Option<String>>;

/// The words of a page that have accents.
fn words(chars: &[TextChar]) -> Words {
    let level = |c: &&TextChar| {
        c.rotation_degrees.abs() < 1. && c.bbox.x.is_finite() && c.origin_y.is_finite()
    };
    let (accents, mut letters): (Vec<_>, Vec<_>) = chars
        .iter()
        .filter(level)
        .filter(|c| c.char.is_alphabetic() || mark(c.char).is_some())
        .partition(|c| mark(c.char).is_some());
    letters.sort_by(|a, b| b.origin_y.total_cmp(&a.origin_y));
    let mut lines: Vec<(f32, Vec<Letter>)> = Vec::new();
    for c in letters {
        let letter = Letter {
            from: c.bbox.x,
            to: c.bbox.x + c.bbox.width,
            em: c.font_size,
            c: c.char,
            marks: split(c.char).1,
        };
        match lines.last_mut() {
            Some((y, line)) if *y - c.origin_y < c.font_size * 0.2 => line.push(letter),
            _ => lines.push((c.origin_y, vec![letter])),
        }
    }
    for (_, line) in &mut lines {
        line.sort_by(|a, b| a.from.total_cmp(&b.from));
    }
    for accent in accents {
        // A mark drawn without a width of its own does not show its letter.
        let drawn = accent.bbox.width >= accent.font_size * 0.1;
        if !drawn {
            continue;
        }
        let (x, y) = (accent.bbox.x + accent.bbox.width / 2., accent.origin_y);
        let reach = accent.font_size * 0.6;
        let first = lines.partition_point(|(line, _)| *line > y + reach);
        let near = lines[first..]
            .iter_mut()
            .take_while(|(line, _)| *line >= y - reach);
        let under = near.filter_map(|(line, letters)| {
            let next = letters.partition_point(|letter| letter.from <= x);
            let letter = letters[..next].last_mut()?;
            (letter.to >= x).then_some(((*line - y).abs(), letter))
        });
        let Some((_, letter)) = under.min_by(|a, b| a.0.total_cmp(&b.0)) else {
            continue;
        };
        let base = if letter.marks.is_empty() {
            split(letter.c).0
        } else {
            letter.c
        };
        if let Some(mark) = mark(accent.char)
            && let Some(c) = compose(base, mark)
        {
            letter.c = c;
            letter.marks.push(mark);
        }
    }
    let mut words = Words::new();
    for (_, line) in &lines {
        for word in line.chunk_by(|a, b| b.from - a.to < a.em * 0.15) {
            let mut marks: Vec<_> = word
                .iter()
                .flat_map(|letter| &letter.marks)
                .copied()
                .collect();
            if marks.is_empty() {
                continue;
            }
            marks.sort_unstable();
            let letters = word.iter().map(|letter| plain(letter.c)).collect();
            let text: String = word.iter().map(|letter| letter.c).collect();
            let known = words
                .entry((letters, marks))
                .or_insert_with(|| Some(text.clone()));
            if known.as_ref() != Some(&text) {
                *known = None;
            }
        }
    }
    words
}

/// The letters of a text without accents, and the accents beside them.
struct Text<'a> {
    text: &'a str,
    plain: String,
    /// By the byte in the plain letters.
    index: Vec<usize>,
    letters: Vec<(Range<usize>, Vec<char>)>,
    /// Accents by the letter that follows them.
    marks: HashMap<usize, Vec<(usize, char)>>,
}

impl<'a> Text<'a> {
    fn new(text: &'a str) -> Self {
        let mut found = Self {
            text,
            plain: String::new(),
            index: Vec::new(),
            letters: Vec::new(),
            marks: HashMap::new(),
        };
        for (at, c) in text.char_indices() {
            if mark(c).is_some() {
                let next = found.letters.len();
                found.marks.entry(next).or_default().push((at, c));
            } else if c.is_alphabetic() {
                let (plain, marks) = split(c);
                found.plain.push(plain);
                found.index.resize(found.plain.len(), found.letters.len());
                found.letters.push((at..at + c.len_utf8(), marks));
            }
        }
        found
    }

    /// The text between two letters.
    fn between(&self, next: usize) -> &'a str {
        let start = next
            .checked_sub(1)
            .map_or(0, |last| self.letters[last].0.end);
        let end = self
            .letters
            .get(next)
            .map_or(self.text.len(), |next| next.0.start);
        &self.text[start..end]
    }

    /// The accents that belong to these letters if they are those of the word.
    fn accents(
        &self,
        place: Range<usize>,
        marks: &[char],
        used: &HashSet<usize>,
    ) -> Option<Vec<(usize, char)>> {
        let mut open = marks.to_vec();
        let mut take = |mark: char| {
            let at = open.iter().position(|open| *open == mark)?;
            open.swap_remove(at);
            Some(())
        };
        for (_, marks) in &self.letters[place.clone()] {
            marks.iter().try_for_each(|mark| take(*mark))?;
        }
        let mut found = Vec::new();
        let accented = |letter: usize| !self.letters[letter].1.is_empty();
        for next in place.start + 1..place.end {
            let between = self.between(next);
            if !between.chars().all(|c| c == ' ' || mark(c).is_some()) {
                return None;
            }
            // Only an accent can part the letters of a word.
            let loose = self.marks.contains_key(&next);
            if between.contains(' ') && !loose && !accented(next - 1) && !accented(next) {
                return None;
            }
            for &(at, c) in self.marks.get(&next).into_iter().flatten() {
                take(mark(c)?)?;
                found.push((at, c));
            }
        }
        // An accent can precede the first letter, or follow the last one and
        // a comma.
        let after = self.marks.get(&place.end).into_iter().flatten();
        let after = after.take_while(|(at, _)| {
            let gap = &self.text[self.letters[place.end - 1].0.end..*at];
            gap.chars().filter(|c| mark(*c).is_none()).count() < 2 && !gap.contains('\n')
        });
        let before = self.marks.get(&place.start).into_iter().flatten().rev();
        let before = before.take_while(|(at, c)| {
            let gap = &self.text[at + c.len_utf8()..self.letters[place.start].0.start];
            gap.chars().all(|c| mark(c).is_some())
        });
        for &(at, c) in after.chain(before) {
            if take(mark(c)?).is_some() {
                found.push((at, c));
            }
        }
        (open.is_empty() && found.iter().all(|(at, _)| !used.contains(at))).then_some(found)
    }

    /// The letters of the text with the accents of the page. A letter without
    /// an accent on the page keeps its form, a dotless "ı" included.
    fn spelled(&self, place: Range<usize>, word: &str) -> String {
        let letters = self.letters[place].iter().zip(word.chars());
        letters
            .map(|((range, marks), page)| {
                let own = self.text[range.clone()].chars().next().unwrap_or(page);
                match (split(page).1.is_empty(), marks.is_empty()) {
                    (false, _) => page,
                    (true, true) => own,
                    (true, false) => split(own).0,
                }
            })
            .collect()
    }
}

/// The text of a page with its accents on their letters. None if none is loose.
pub(super) fn attach(pdf: &PdfDocument, page: usize, text: &str) -> Option<String> {
    let chars = holds(text).then(|| pdf.extract_chars(page).ok())??;
    if chars.len() > MAX_CHARS {
        return None;
    }
    restore(&chars, text)
}

/// The words of a page whose accents stand beside their letters in its runs.
pub(super) struct Loose {
    words: Vec<(Spelling, Option<String>)>,
    /// The middle of each run that has such an accent.
    places: Vec<Point>,
    /// The bytes searched so far.
    work: Cell<usize>,
}

impl Loose {
    /// None if the first view has nothing to repair on the page.
    pub fn of(chars: &[TextChar], spans: &[TextSpan]) -> Option<Self> {
        let places: Vec<_> = (spans.iter().filter(|s| holds(&s.text)))
            .map(|s| s.bbox.center())
            .collect();
        if chars.len() > MAX_CHARS || places.is_empty() {
            return None;
        }
        let words = sorted(chars);
        let text: Vec<_> = spans.iter().map(|s| s.text.as_str()).collect();
        repair(&words, &text.join(" "))?;
        Some(Self {
            words,
            places,
            work: Cell::new(0),
        })
    }

    /// Whether all of them stand in a box.
    pub fn within(&self, bbox: &Rect) -> bool {
        self.places.iter().all(|p| bbox.contains_point(p))
    }

    /// Puts the accents of a text on their letters.
    pub fn attach(&self, text: &mut String) {
        if !holds(text) {
            return;
        }
        // A search costs more than a few bytes, so a short text counts as a longer one.
        self.work
            .update(|work| work + self.words.len() * text.len().max(16));
        if self.work.get() <= MAX_WORK
            && let Some(new) = repair(&self.words, text)
        {
            *text = new;
        }
    }
}

/// Whether a text has an accent that is a character of its own. A grave accent in plain ASCII is more often
/// a quotation mark or code.
fn holds(text: &str) -> bool {
    text.chars().any(|c| !c.is_ascii() && mark(c).is_some())
}

fn restore(chars: &[TextChar], text: &str) -> Option<String> {
    repair(&sorted(chars), text)
}

/// The longest words first, so that a short word cannot take their accents.
fn sorted(chars: &[TextChar]) -> Vec<(Spelling, Option<String>)> {
    let mut words: Vec<_> = words(chars).into_iter().collect();
    words.sort_by(|a, b| b.0.0.len().cmp(&a.0.0.len()).then_with(|| a.0.cmp(&b.0)));
    words
}

/// Replacements by their first byte, with their end.
type Edits = BTreeMap<usize, (usize, String)>;

fn repair(words: &[(Spelling, Option<String>)], text: &str) -> Option<String> {
    let found = Text::new(text);
    let (mut edits, mut used, mut work) = (Edits::new(), HashSet::new(), 0);
    for ((letters, marks), word) in words {
        work += found.plain.len();
        if work > MAX_WORK {
            break;
        }
        for (start, _) in found.plain.match_indices(letters.as_str()) {
            let first = found.index[start];
            let place = first..first + letters.chars().count();
            let Some(accents) = found.accents(place.clone(), marks, &used) else {
                continue;
            };
            used.extend(accents.iter().map(|(at, _)| *at));
            let Some(word) = word else {
                continue;
            };
            let span = found.letters[place.start].0.start..found.letters[place.end - 1].0.end;
            let new = found.spelled(place, word);
            if text[span.clone()] == new {
                continue;
            }
            let loose = accents.iter().filter(|(at, _)| !span.contains(at));
            let mut parts: Vec<_> = loose
                .map(|(at, c)| (*at..at + c.len_utf8(), String::new()))
                .collect();
            parts.push((span, new));
            // A word changes as a whole or not at all.
            if parts.iter().all(|(range, _)| free(&edits, range)) {
                let parts = parts.into_iter();
                edits.extend(parts.map(|(range, new)| (range.start, (range.end, new))));
            }
        }
    }
    if edits.is_empty() {
        return None;
    }
    let (mut new, mut last) = (String::with_capacity(text.len()), 0);
    for (start, (end, part)) in &edits {
        new.push_str(&text[last..*start]);
        new.push_str(part);
        last = *end;
    }
    new.push_str(&text[last..]);
    Some(new)
}

/// Whether no replacement touches this range.
fn free(edits: &Edits, range: &Range<usize>) -> bool {
    let last = edits.range(..range.end).next_back();
    last.is_none_or(|(_, (end, _))| *end <= range.start)
}

#[cfg(test)]
mod tests {
    use super::*;
    use doctwill_pdf::geometry::Rect;

    /// Runs of 10 pt type, every character 5 pt wide, as (x, baseline, text).
    fn page(runs: &[(f32, f32, &str)]) -> Vec<TextChar> {
        let mut chars = Vec::new();
        for &(x, y, text) in runs {
            for (i, c) in text.chars().enumerate() {
                chars.push(TextChar {
                    char: c,
                    bbox: Rect::new(x + 5. * i as f32, y, 5., 10.),
                    font_size: 10.,
                    origin_y: y,
                    ..TextChar::default()
                });
            }
        }
        chars
    }

    #[test]
    fn accents_return_to_the_letters_they_are_drawn_on() {
        for (runs, text, expected) in [
            // Drawn after the next letter, given to it by the library.
            (
                &[(0., 100., "Flavia"), (10., 100., "´")][..],
                "Project: Flav\u{301}ia Barros",
                "Project: Flávia Barros",
            ),
            (
                &[(0., 100., "Domınguez"), (15., 100., "´")],
                "Netea, Domıńguez, Andrés",
                "Netea, Domínguez, Andrés",
            ),
            // Drawn after their letter, apart from it in the text.
            (
                &[(0., 100., "Cerda"), (20., 100., "´")],
                "Mehta RL, Cerda´ J",
                "Mehta RL, Cerdá J",
            ),
            (
                &[(0., 100., "Ekstrom"), (25., 100., "¨")],
                "Eva Ekstro¨ m, Ann",
                "Eva Ekström, Ann",
            ),
            (
                &[
                    (0., 100., "Šereviciene"),
                    (30., 100., "ˇ"),
                    (50., 100., "˙"),
                ],
                "21. Šereviˇciene,˙ V.",
                "21. Šerevičienė, V.",
            ),
            // Drawn before their letter.
            (
                &[(0., 100., "etude"), (0., 100., "´")],
                "une ´etude",
                "une étude",
            ),
            (
                &[(0., 100., "Baczek"), (5., 100., "˛")],
                "B ˛aczek, J.",
                "Bączek, J.",
            ),
        ] {
            assert_eq!(
                restore(&page(runs), text).as_deref(),
                Some(expected),
                "{text}"
            );
        }
    }

    #[test]
    fn letters_keep_their_own_form() {
        // The page and the text agree on the accent: nothing to do, even
        // where they differ on a dotless "ı".
        for (runs, text) in [
            (&[(0., 100., "Kılıç")][..], "Kiliç"),
            (&[(0., 100., "Flavia"), (10., 100., "´")], "Flávia"),
        ] {
            assert_eq!(restore(&page(runs), text), None, "{text}");
        }
        // The accent moves, the dotted "i" of the text stays.
        let runs = [(0., 100., "Kılıc"), (20., 100., "´")];
        assert_eq!(restore(&page(&runs), "Kili´c").as_deref(), Some("Kilić"));
    }

    #[test]
    fn nothing_is_added_or_guessed() {
        for (runs, text) in [
            // The text lacks the accent.
            (&[(0., 100., "Saude"), (10., 100., "´")][..], "Saude"),
            // The page writes the same letters with the accent on two places.
            (
                &[
                    (0., 100., "Lopez"),
                    (5., 100., "´"),
                    (0., 80., "Lopez"),
                    (15., 80., "´"),
                ],
                "Lo´pez and Lope´z",
            ),
            // An accent between two words belongs to neither.
            (
                &[(0., 100., "da"), (10., 100., "´"), (15., 100., "ca")],
                "da ´ ca",
            ),
            // A space beside no accent ends a word.
            (&[(0., 100., "Saude"), (10., 100., "´")], "Sa ud´e"),
            // A mark without width does not show its letter.
            (&[(0., 100., "resume")], "re\u{301}sume"),
        ] {
            let mut chars = page(runs);
            if text.starts_with("re") {
                chars.push(TextChar {
                    char: '\u{301}',
                    bbox: Rect::new(10., 100., 0., 10.),
                    font_size: 10.,
                    origin_y: 100.,
                    ..TextChar::default()
                });
            }
            assert_eq!(restore(&chars, text), None, "{text}");
        }
    }

    #[test]
    fn a_word_changes_whole_or_not_at_all() {
        let runs = [
            (0., 100., "Gomez"),
            (5., 100., "´"),
            (0., 80., "mezo"),
            (15., 80., "´"),
        ];
        // Both words claim "mez". The longer one wins, the other keeps its accent.
        assert_eq!(
            restore(&page(&runs), "Go´mezo´").as_deref(),
            Some("Gómezo´")
        );
    }

    #[test]
    fn a_long_page_stops_searching() {
        let mut runs = Vec::new();
        let names: Vec<String> = (0..4_000).map(|n| format!("Name{n:04}")).collect();
        for (n, name) in names.iter().enumerate() {
            let name = name.replace(char::is_numeric, "").to_string() + &"abcdefghij"[n % 10..];
            runs.push((0., 10_000. - 20. * n as f32, name));
        }
        let mut chars = Vec::new();
        for (x, y, name) in &runs {
            chars.extend(page(&[(*x, *y, name), (5., *y, "´")]));
        }
        let text: String = runs
            .iter()
            .map(|(_, _, name)| format!("{name}´ "))
            .collect();
        let start = std::time::Instant::now();
        let _ = restore(&chars, &text.repeat(20));
        assert!(start.elapsed() < std::time::Duration::from_secs(20));
    }
}
