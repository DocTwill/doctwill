//! How a page number is written: in digits or in Roman numerals, alone, with
//! its word or with the count of the pages, between dashes or bars.
//!
//! Each line at the edges of each page is asked for one. A pattern with all
//! these words and signs costs more to build than a small file to read, so a
//! line is read here sign by sign.
use std::ops::Range;

/// The word "page" and its short forms in the languages of the documents, in
/// small letters. Of two that begin alike the longer one comes first.
const WORDS: [&str; 64] = [
    "orrialdea",
    "bladzijde",
    "stranica",
    "страница",
    "сторінка",
    "старонка",
    "puslapis",
    "lehekülg",
    "stránka",
    "lappuse",
    "halaman",
    "ukurasa",
    "tudalen",
    "página",
    "pagina",
    "pàgina",
    "páxina",
    "strana",
    "strona",
    "страна",
    "bladsy",
    "σελίδα",
    "səhifə",
    "pages",
    "slide",
    "seite",
    "sidan",
    "stran",
    "стор.",
    "oldal",
    "sayfa",
    "trang",
    "पृष्ठ",
    "page",
    "side",
    "sida",
    "sid.",
    "sivu",
    "síða",
    "bls.",
    "pág.",
    "pag.",
    "pàg.",
    "páx.",
    "str.",
    "стр.",
    "psl.",
    "lpp.",
    "blz.",
    "σελ.",
    "hal.",
    "hlm.",
    "עמוד",
    "صفحة",
    "صفحه",
    "หน้า",
    "pg.",
    "ページ",
    "페이지",
    "p.",
    "pg",
    "s.",
    "lk",
    "쪽",
];
/// "of" in "page 2 of 9".
const OF: [&str; 14] = [
    "of", "/", "|", "de", "von", "ze", "z", "из", "sur", "di", "af", "av", "van", "מתוך",
];
/// The same in languages where it is also a common word or a letter, so that
/// only the word for a page before the number tells what it is.
const SAID: [&str; 17] = [
    "dari", "din", "από", "của", "od", "iš", "su", "no", "da", "do", "ng", "от", "із", "من", "از",
    "o", "з",
];
/// The Roman numbers below ten.
const UNITS: [&str; 10] = ["", "i", "ii", "iii", "iv", "v", "vi", "vii", "viii", "ix"];
/// The zeros of the digits that pages are counted with outside of Europe:
/// Arabic, Persian, nine scripts of India, Thai, Lao, Burmese, Khmer, and the
/// wide digits of East Asia. The other digits of a script follow its zero.
const ZEROS: [u32; 16] = [
    0x660, 0x6F0, 0x966, 0x9E6, 0xA66, 0xAE6, 0xB66, 0xBE6, 0xC66, 0xCE6, 0xD66, 0xE50, 0xED0,
    0x1040, 0x17E0, 0xFF10,
];

/// A digit of these scripts as the one in ASCII that is worth as much. Any other sign stays.
pub fn western(c: char) -> char {
    if c < '\u{660}' {
        return c;
    }
    let mut values = ZEROS.iter().map(|zero| u32::from(c).wrapping_sub(*zero));
    let value = values.find(|value| *value < 10);
    value.and_then(|n| char::from_digit(n, 10)).unwrap_or(c)
}

fn digit(c: char) -> bool {
    western(c).is_ascii_digit()
}

/// The value of a text that is only a number.
pub fn lone(text: &str) -> Option<usize> {
    let text = text.trim();
    if text.is_ascii() {
        return text.parse().ok();
    }
    text.chars().map(western).collect::<String>().parse().ok()
}

/// Dashes before and behind a page number, as in "- 3 -", with the hyphens of
/// East Asian fonts.
fn dash(c: char) -> bool {
    matches!(c, '-' | '\u{2010}'..='\u{2015}' | '\u{2212}' | '\u{FF0D}')
}

/// Dashes, bars and dots around a page number, and the signs that turn a text and show nothing.
fn sign(c: char) -> bool {
    let turns = matches!(u32::from(c), 0x61C | 0x200E | 0x200F | 0x202A..=0x202E | 0x2066..=0x2069);
    c.is_whitespace() || dash(c) || matches!(c, '|' | '•' | '·') || turns
}

/// Bars and dots that part a page number from the words of its line.
fn bar(c: char) -> bool {
    matches!(
        c,
        '|' | '•' | '·' | '\u{23AE}' | '\u{2502}' | '\u{2758}' | '\u{25AA}' | '\u{25A0}'
    )
}

/// What follows one of these words at the start of a text, in small or in
/// capital letters.
fn behind<'a>(text: &'a str, words: &[&str]) -> Option<&'a str> {
    // Most texts begin with no letter of a word.
    let first = text.chars().next()?;
    let small = first.to_lowercase().next();
    let begins = |word: &&&str| word.starts_with(|c| c == first || Some(c) == small);
    words.iter().filter(begins).find_map(|word| {
        let mut rest = text.chars();
        let same = |c: char| {
            let next = rest.next();
            next.is_some_and(|d| d == c || d.to_lowercase().eq([c]))
        };
        word.chars().all(same).then_some(rest.as_str())
    })
}

/// What follows the word for a page and the signs behind it.
fn named(text: &str) -> Option<&str> {
    let rest = behind(text, &WORDS)?;
    Some(rest.trim_start_matches(|c| sign(c) || c == ':'))
}

/// How long the digits at the start of a text are, if there are no more.
fn digits(text: &str, most: usize) -> Option<usize> {
    let end = text.find(|c| !digit(c)).unwrap_or(text.len());
    let count = text[..end].chars().count();
    (1..=most).contains(&count).then_some(end)
}

/// How long the page number at the start of a text is: digits, perhaps after
/// the letter of a part, as in "S77", or a Roman number up to 39, as front
/// matter counts its pages, in one case.
fn number(text: &str) -> Option<usize> {
    let part = usize::from(text.starts_with(|c: char| c.is_ascii_uppercase()));
    if let Some(end) = digits(&text[part..], 4) {
        return Some(part + end);
    }
    let roman = |letters: [char; 3]| {
        let end = text.find(|c| !letters.contains(&c)).unwrap_or(text.len());
        let units = text[..end].trim_start_matches(letters[2]);
        let known = UNITS.iter().any(|unit| unit.eq_ignore_ascii_case(units));
        (known && (1..=8).contains(&end) && end - units.len() <= 3).then_some(end)
    };
    roman(['i', 'v', 'x']).or_else(|| roman(['I', 'V', 'X']))
}

/// What follows the count of the pages, as "of 9" or "(9)", and behind a `word` for a page also "od 9".
fn counted(text: &str, word: bool) -> Option<&str> {
    let text = text.trim_start();
    let count = |text: &str| digits(text, 5);
    let said = || behind(text, &SAID).filter(|rest| word && rest.starts_with(char::is_whitespace));
    let of = behind(text, &OF).or_else(said).map(str::trim_start);
    if let Some((rest, end)) = of.and_then(|rest| Some((rest, count(rest)?))) {
        return Some(&rest[end..]);
    }
    let rest = text.strip_prefix('(')?;
    rest[count(rest)?..].strip_prefix(')')
}

/// A line that is only a page number, perhaps with its word and the count of
/// the pages, between dashes or bars. Letters from the north of Europe set
/// the count in brackets: "2 (16)", and Word sets "3 | P a g e".
pub fn alone<'a>(line: &'a str) -> bool {
    let text = line.trim_start_matches(|c| sign(c) || matches!(c, '[' | '('));
    let page = named(text);
    let named = page.is_some();
    let text = page.unwrap_or(text);
    let text = text.strip_prefix('第').map_or(text, str::trim_start);
    let Some(end) = number(text) else {
        return false;
    };
    let rest = &text[end..];
    let page = rest.trim_start().strip_prefix(['页', '頁']);
    let rest = page.unwrap_or(rest);
    let word = || {
        let text = rest.trim_start().strip_prefix('|')?.trim_start();
        let mut letters = ["p", "a", "g", "e"].into_iter();
        let spaced = |rest: &'a str, letter| behind(rest.trim_start(), &[letter]);
        behind(text, &WORDS).or_else(|| letters.try_fold(text, spaced))
    };
    let rest = counted(rest, named).or_else(word).unwrap_or(rest);
    rest.chars().all(|c| sign(c) || matches!(c, ']' | ')'))
}

/// The number of a page, and the count of the pages if there is one, in a text that says no more than
/// these and the word for a page: "Page 3 of 9", "[Seite 3]".
pub fn worded(text: &str) -> Option<(usize, Option<usize>)> {
    let text = named(text.trim_start_matches(|c| sign(c) || matches!(c, '[' | '(')))?;
    let (page, rest) = text.split_at(digits(text, 4)?);
    let after = counted(rest, true);
    let count = after.and_then(|after| value(&rest[..rest.len() - after.len()]));
    let mut signs = after.unwrap_or(rest).chars();
    let ends = signs.all(|c| sign(c) || matches!(c, ']' | ')'));
    ends.then_some((value(page)?, count))
}

/// A page number in a run of its own at one end of a line, perhaps with its
/// word or the count of the pages: "12", "Page 3", "1/9", "1 (9)", "- 3 -".
/// Not in brackets, which hold the number of an equation or of a reference.
pub fn single(run: &str) -> bool {
    let page = named(run);
    let text = page.unwrap_or(run);
    let rest = number(text).map(|end| &text[end..]);
    let ends = |rest: &str| rest.is_empty() || counted(rest, page.is_some()) == Some("");
    rest.is_some_and(ends) || dashed(run) == Some(run.len())
}

/// How long a page number between dashes at the start of a text is.
fn dashed(text: &str) -> Option<usize> {
    let rest = text.strip_prefix(dash)?.trim_start();
    let rest = rest[number(rest)?..].trim_start().strip_prefix(dash)?;
    Some(text.len() - rest.len())
}

/// "Page 4" or "Page 4 of 9" at the start or the end of a line: where it
/// stands, and the number of the page.
pub fn phrase(line: &str) -> Option<(Range<usize>, Option<usize>)> {
    // The number behind the word, and what follows it with and without the
    // count of the pages.
    let read = |text| {
        let text = named(text)?;
        let (page, rest) = text.split_at(digits(text, 4)?);
        Some((value(page), [counted(rest, true).unwrap_or(rest), rest]))
    };
    let blank = |rest: &&str| rest.starts_with(char::is_whitespace);
    if let Some((page, rests)) = read(line)
        && let Some(rest) = rests.into_iter().find(blank)
    {
        return Some((0..line.len() - rest.len(), page));
    }
    let before = |c: char| c.is_whitespace() || matches!(c, '\u{2013}' | '\u{2014}');
    let gaps = line.char_indices().filter(|(_, c)| before(*c));
    let mut starts = gaps.map(|(at, c)| at + c.len_utf8());
    starts.find_map(|at| {
        let (page, rests) = read(&line[at..])?;
        let ends = rests.iter().any(|rest| rest.chars().all(sign));
        ends.then(|| (at..line.trim_end().len(), page))
    })
}

/// A page number at the start or the end of a line, parted from its words by
/// a bar or a dot, by more than one space or by the dashes around it: whether
/// it is at the end, and where it stands.
pub fn parted(line: &str) -> Option<(bool, Range<usize>)> {
    let blank = char::is_whitespace;
    let wide = |gap: &str| gap == "\t" || gap.chars().nth(1).is_some();
    let said = |words: &str| !words.trim().is_empty();
    let start = || {
        let end = number(line)?;
        let rest = &line[end..];
        let text = rest.trim_start();
        let words = text.strip_prefix(bar).filter(|w| w.starts_with(blank));
        let gap = said(text) && wide(&rest[..rest.len() - text.len()]);
        (gap || words.is_some_and(said)).then_some(end)
    };
    let end = || {
        let last = line.rfind(|c: char| blank(c) || bar(c))?;
        let at = last + line[last..].chars().next()?.len_utf8();
        number(&line[at..]).filter(|end| at + end == line.len())?;
        let text = line[..at].trim_end();
        let words = text.strip_suffix(bar).filter(|w| w.ends_with(blank));
        let gap = said(text) && wide(&line[text.len()..at]);
        (gap || words.is_some_and(said)).then_some(at)
    };
    let dashed_start = || {
        let end = dashed(line)?;
        let words = &line[end..];
        (words.starts_with(blank) && said(words)).then_some(end)
    };
    let dashed_end = || {
        let rest = line.strip_suffix(dash)?.trim_end();
        let last = rest.rfind(|c: char| blank(c) || dash(c))?;
        let at = last + rest[last..].chars().next()?.len_utf8();
        number(&rest[at..]).filter(|end| at + end == rest.len())?;
        let words = rest[..at].trim_end().strip_suffix(dash)?;
        (words.ends_with(blank) && said(words)).then_some(words.len())
    };
    let first = start().or_else(dashed_start).map(|end| (false, 0..end));
    first.or_else(|| Some((true, end().or_else(dashed_end)?..line.len())))
}

/// The value of a page number written in digits, as "12", "S7" or "3 of 9".
pub fn value(number: &str) -> Option<usize> {
    let digits: String = number
        .chars()
        .map(western)
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_only_a_page_number() {
        let lines = [
            "12",
            "S77",
            "iv",
            "XXIX",
            "- 3 -",
            "[ 4 ]",
            "Page 3",
            "PAGE: 3",
            "page 2 of 9",
            "Seite 4 von 12",
            "2 (16)",
            "3/9",
            "3 | 9",
            "3 | P a g e",
            "Trang 3/9",
            "strana 3 od 9",
            "σελ. 3 από 9",
            "صفحة ٣ من ٩",
            "3 | P age",
            "7 | page",
            "• 8 •",
            "第 3 页",
            "第3頁",
            "стр. 5 из 9",
            "5 מתוך 9",
            "Pages iii",
            "p. 12",
            "－ 5 －",
            "٣",
            "\u{200F}۱۲\u{200F}",
        ];
        for line in lines {
            assert!(alone(line), "{line}");
        }
        let lines = [
            "",
            "-",
            "page",
            "12345",
            "iiii",
            "xL",
            "Ix",
            "Page 3 of the",
            "12 a",
            "2 (16",
            "3 od 9",
            "strana 3 odd 9",
            "3.",
            "Figure 3",
            "AB12",
            "of 9",
            "½",
        ];
        for line in lines {
            assert!(!alone(line), "{line}");
        }
    }

    #[test]
    fn a_text_says_the_number_of_its_page_with_the_word() {
        for (text, said) in [
            ("Page 3 of 9", (3, Some(9))),
            ("- Pág.  94 de  182 -", (94, Some(182))),
            ("[Seite 3]", (3, None)),
            ("PAGE: 2 (16)", (2, Some(16))),
        ] {
            assert_eq!(worded(text), Some(said), "{text}");
        }
        for text in [
            "3 of 9",
            "Page 3 of the",
            "Page iv",
            "See page 3",
            "Page",
            "",
        ] {
            assert_eq!(worded(text), None, "{text}");
        }
        let found = phrase("WVGS Newsletter June 2021\u{2014}Page 7");
        assert_eq!(found.map(|(_, page)| page), Some(Some(7)));
    }

    #[test]
    fn a_run_at_the_end_of_a_line_is_a_page_number() {
        for run in ["12", "Page 3", "1/9", "1 (9)", "- 3 -", "ii", "S. 4"] {
            assert!(single(run), "{run}");
        }
        for run in [
            "(12)", "[3]", "- 3", "3 -", "• 3", "3 | page", "1/9 x", "4.",
        ] {
            assert!(!single(run), "{run}");
        }
    }

    #[test]
    fn a_line_has_the_word_for_a_page_and_its_number() {
        let found = |line: &str| phrase(line).map(|(at, page)| (line[at].to_owned(), page));
        let some = |at: &str, page| Some((at.to_owned(), Some(page)));
        assert_eq!(found("Page 4 Annual report"), some("Page 4", 4));
        assert_eq!(found("Page 4 of 9 Annual report"), some("Page 4 of 9", 4));
        assert_eq!(
            found("Annual report - Seite 4 von 9 -"),
            some("Seite 4 von 9 -", 4)
        );
        assert_eq!(found("See page 3 and page 14"), some("page 14", 14));
        assert_eq!(found("Report p.7 (12) "), some("p.7 (12)", 7));
        assert_eq!(found("Page 12345 Report"), None);
        assert_eq!(found("Webpage 4"), None);
        assert_eq!(found("Report page iv"), None);
    }

    #[test]
    fn a_page_number_is_parted_from_the_words_of_its_line() {
        let found = |line: &str| parted(line).map(|(end, at)| (end, line[at].to_owned()));
        let some = |end, at: &str| Some((end, at.to_owned()));
        assert_eq!(found("12 | Report"), some(false, "12"));
        assert_eq!(found("12| Report"), some(false, "12"));
        assert_eq!(found("iv  Report"), some(false, "iv"));
        assert_eq!(found("- 4 - Report"), some(false, "- 4 -"));
        assert_eq!(found("12 ⎮ Report"), some(false, "12"));
        assert_eq!(found("Report • 12"), some(true, "12"));
        assert_eq!(found("Report |12"), some(true, "12"));
        assert_eq!(found("Report\tA12"), some(true, "A12"));
        assert_eq!(found("Report ‒ 4 ‒"), some(true, "‒ 4 ‒"));
        for line in [
            "12 Report",
            "Report 12",
            "Report| 12",
            "| 12",
            "12 |",
            "2019  ",
            "- 4 -",
        ] {
            assert_eq!(found(line), None, "{line}");
        }
    }
}
