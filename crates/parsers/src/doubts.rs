//! Which words of a picture are not sure. A model names them itself, and a second reading of the same
//! picture in another size differs where the first one guessed. What differs only in capitals, blanks or
//! marks is no doubt about a word.
use doctwill_core::Doubt;
use std::collections::{HashMap, HashSet};

/// The sign for a word that cannot be read.
pub(crate) const GAP: &str = "[?]";
/// What a doubt says that comes out of a second reading.
const SECOND: &str = "read in another way a second time";
/// The longest passage that one doubt names.
const LONGEST: usize = 160;
/// Longer texts are compared by their words alone, not by the places of the words.
const CELLS: usize = 6_000_000;

fn single(c: char) -> bool {
    matches!(c, '々' | '\u{3041}'..='\u{30fa}' | '\u{30fc}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '\u{f900}'..='\u{faff}')
}

/// A word as it stands in the text, and as it is compared.
struct Word<'a> {
    shown: &'a str,
    plain: String,
}

fn plain(word: &str) -> String {
    word.chars()
        .flat_map(char::to_lowercase)
        .map(|c| if c == '’' { '\'' } else { c })
        .collect::<String>()
        .replace('ß', "ss")
}

/// The words of an answer without its Markdown: runs of letters, numbers with their points and commas,
/// and each sign of Chinese and Japanese for itself.
fn words(text: &str) -> Vec<Word<'_>> {
    let mut out = Vec::new();
    let mut chars = text.char_indices().peekable();
    while let Some((start, c)) = chars.next() {
        // A tag, a command of LaTeX: how something is written, not what.
        if c == '<'
            && text[start + 1..].starts_with(|c: char| c == '/' || c.is_ascii_alphabetic())
            && let Some(end) = text[start..].find('>').filter(|&n| n < 120)
        {
            while chars.next_if(|&(i, _)| i <= start + end).is_some() {}
            continue;
        }
        if c == '\\' && chars.peek().is_some_and(|(_, c)| c.is_ascii_alphabetic()) {
            while chars.next_if(|(_, c)| c.is_ascii_alphabetic()).is_some() {}
            continue;
        }
        let mut end = start + c.len_utf8();
        if single(c) {
        } else if c.is_numeric() {
            while let Some(&(i, next)) = chars.peek() {
                let after = text[i + next.len_utf8()..].chars().next();
                let inside = matches!(next, '.' | ',' | ':') && after.is_some_and(char::is_numeric);
                if !(next.is_numeric() || inside) {
                    break;
                }
                end = i + next.len_utf8();
                chars.next();
            }
        } else if c.is_alphabetic() {
            while let Some(&(i, next)) = chars.peek() {
                let after = text[i + next.len_utf8()..].chars().next();
                let inside = matches!(next, '\'' | '’') && after.is_some_and(char::is_alphabetic);
                let mark = !next.is_alphanumeric() && !next.is_whitespace() && next >= '\u{300}';
                let joined = mark && !next.is_ascii_punctuation() && combining(next);
                if !((next.is_alphabetic() && !single(next)) || inside || joined) {
                    break;
                }
                end = i + next.len_utf8();
                chars.next();
            }
        } else {
            continue;
        }
        let shown = &text[start..end];
        out.push(Word {
            shown,
            plain: plain(shown),
        });
    }
    out
}

/// Marks that belong to the letter before them, as in the Indic scripts.
fn combining(c: char) -> bool {
    matches!(c, '\u{300}'..='\u{36f}' | '\u{591}'..='\u{5c7}' | '\u{610}'..='\u{65f}'
        | '\u{900}'..='\u{903}' | '\u{93a}'..='\u{94f}' | '\u{951}'..='\u{957}' | '\u{962}'..='\u{963}'
        | '\u{980}'..='\u{983}' | '\u{9bc}'..='\u{9cd}' | '\u{a01}'..='\u{a03}' | '\u{a3c}'..='\u{a4d}'
        | '\u{b01}'..='\u{b03}' | '\u{b3c}'..='\u{b57}' | '\u{b82}' | '\u{bbe}'..='\u{bcd}'
        | '\u{c00}'..='\u{c04}' | '\u{c3e}'..='\u{c56}' | '\u{c81}'..='\u{c83}' | '\u{cbc}'..='\u{cd6}'
        | '\u{d00}'..='\u{d03}' | '\u{d3b}'..='\u{d4d}' | '\u{e31}' | '\u{e34}'..='\u{e3a}'
        | '\u{e47}'..='\u{e4e}' | '\u{200c}' | '\u{200d}')
}

fn bare(text: &str) -> String {
    let kept = text
        .chars()
        .filter(|c| c.is_alphanumeric() || combining(*c));
    plain(&kept.collect::<String>())
}

/// Whether a doubt is one about a word. "Singen" or "singen", "Lakeshore" or "Lake Shore" and the same
/// word again are none.
pub(crate) fn real(doubt: &Doubt) -> bool {
    let (read, instead) = (doubt.read.trim(), doubt.instead.trim());
    if read.is_empty() {
        return !instead.is_empty() && instead != GAP;
    }
    instead.is_empty() || instead.contains(GAP) || read.contains(GAP) || bare(read) != bare(instead)
}

/// The words of the first reading that the second one does not have, each with what stands there in the
/// second, and the words that only the second one has.
pub(crate) fn between(first: &str, second: &str) -> Vec<Doubt> {
    let (a, b) = (words(first), words(second));
    let count = |words: &[Word]| {
        let mut out: HashMap<String, usize> = HashMap::new();
        for word in words {
            *out.entry(word.plain.clone()).or_default() += 1;
        }
        out
    };
    let (in_a, in_b) = (count(&a), count(&b));
    let pairs = matching(&a, &b);
    let (in_pair_a, in_pair_b): (HashSet<usize>, HashSet<usize>) = pairs.iter().copied().unzip();
    // A word that both have equally often only stands at another place: a layout, not a doubt.
    let mut missing: HashMap<&str, usize> = in_a
        .iter()
        .map(|(word, &n)| {
            (
                &**word,
                n.saturating_sub(in_b.get(word).copied().unwrap_or(0)),
            )
        })
        .collect();
    let mut lost = vec![false; a.len()];
    for (i, word) in a.iter().enumerate() {
        if !in_pair_a.contains(&i)
            && let Some(left) = missing.get_mut(&*word.plain).filter(|left| **left > 0)
        {
            *left -= 1;
            lost[i] = true;
        }
    }
    let mut extra: Vec<bool> = (b.iter().enumerate())
        .map(|(j, word)| !in_pair_b.contains(&j) && !in_a.contains_key(&word.plain))
        .collect();
    unglue(&a, &b, &mut lost, &mut extra);
    unglue(&b, &a, &mut extra, &mut lost);
    let mut out = Vec::new();
    let (mut i, mut j) = (0, 0);
    for (next_a, next_b) in pairs.into_iter().chain([(a.len(), b.len())]) {
        let read: Vec<usize> = (i..next_a).filter(|&i| lost[i]).collect();
        let instead: Vec<usize> = (j..next_b).filter(|&j| extra[j]).collect();
        // A word that the second reading has only once less, with nothing else at its place, is a
        // title that one of them writes again, as over the columns of a table. A number counts.
        let again = instead.is_empty()
            && read
                .iter()
                .all(|&i| in_b.contains_key(&a[i].plain) && !a[i].plain.contains(char::is_numeric));
        if !again || !instead.is_empty() {
            out.push((phrase(first, &a, &read), phrase(second, &b, &instead)));
        }
        (i, j) = (next_a + 1, next_b + 1);
    }
    // A word that stands at another place in the second reading finds its like by its letters.
    for i in 0..out.len() {
        if out[i].1.is_empty()
            && let Some(j) = (0..out.len()).find(|&j| {
                out[j].0.is_empty() && !out[j].1.is_empty() && alike(&out[i].0, &out[j].1)
            })
        {
            out[i].1 = std::mem::take(&mut out[j].1);
        }
    }
    (out.into_iter())
        .filter(|(read, instead)| !read.is_empty() || !instead.is_empty())
        .map(|(read, instead)| Doubt {
            read,
            instead,
            why: SECOND.into(),
        })
        .collect()
}

/// One word written as two or three in the other reading is the same word.
fn unglue(a: &[Word], b: &[Word], one: &mut [bool], several: &mut [bool]) {
    for (i, word) in a
        .iter()
        .enumerate()
        .filter(|(_, w)| w.shown.chars().count() > 1)
    {
        if !one[i] {
            continue;
        }
        for n in [2, 3] {
            let same = |parts: &[Word]| {
                let mut rest = &*word.plain;
                parts
                    .iter()
                    .all(|part| match rest.strip_prefix(&*part.plain) {
                        Some(left) => {
                            rest = left;
                            true
                        }
                        None => false,
                    })
                    && rest.is_empty()
            };
            if let Some(j) = b.windows(n).position(same) {
                one[i] = false;
                several[j..j + n].fill(false);
                break;
            }
        }
    }
}

/// The words at these places as they stand in the text, with what is between neighbours.
fn phrase(text: &str, words: &[Word], places: &[usize]) -> String {
    let at = |word: &Word| word.shown.as_ptr() as usize - text.as_ptr() as usize;
    let mut out = String::new();
    let mut last: Option<usize> = None;
    for &i in places {
        if out.len() > LONGEST {
            out.push_str(" …");
            break;
        }
        let start = at(&words[i]);
        if let Some(before) = last {
            let end = at(&words[before]) + words[before].shown.len();
            match text[end..start].trim_matches(' ') {
                _ if before + 1 != i => out.push(' '),
                "" if start == end => {}
                mark if mark.len() < 4 && !mark.contains(['\n', '|', '*', '#']) => {
                    out.push_str(&text[end..start]);
                }
                _ => out.push(' '),
            }
        }
        out.push_str(words[i].shown);
        last = Some(i);
    }
    out
}

/// The pairs of equal words in the same order, as many as possible.
fn matching(a: &[Word], b: &[Word]) -> Vec<(usize, usize)> {
    let same = |i: usize, j: usize| a[i].plain == b[j].plain;
    let most = a.len().min(b.len());
    let head = (0..most).take_while(|&i| same(i, i)).count();
    let tail = (0..most - head)
        .take_while(|&i| same(a.len() - 1 - i, b.len() - 1 - i))
        .count();
    let (rows, columns) = (a.len() - head - tail, b.len() - head - tail);
    let mut out: Vec<(usize, usize)> = (0..head).map(|i| (i, i)).collect();
    if rows * columns <= CELLS && rows.max(columns) < usize::from(u16::MAX) {
        // The usual table: how many words the rest of both can share.
        let width = columns + 1;
        let mut most = vec![0u16; (rows + 1) * width];
        for i in (0..rows).rev() {
            for j in (0..columns).rev() {
                most[i * width + j] = match same(head + i, head + j) {
                    true => most[(i + 1) * width + j + 1] + 1,
                    false => most[(i + 1) * width + j].max(most[i * width + j + 1]),
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < rows && j < columns {
            if same(head + i, head + j) {
                out.push((head + i, head + j));
                (i, j) = (i + 1, j + 1);
            } else if most[(i + 1) * width + j] >= most[i * width + j + 1] {
                i += 1;
            } else {
                j += 1;
            }
        }
    }
    out.extend((0..tail).rev().map(|i| (a.len() - 1 - i, b.len() - 1 - i)));
    out
}

/// Whether two words share at least half of their letters in the same order.
fn alike(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (plain(a).chars().collect(), plain(b).chars().collect());
    if a.len().max(b.len()) > 60 {
        return false;
    }
    let mut row = vec![0usize; b.len() + 1];
    for x in &a {
        let mut before = 0;
        for (j, y) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = if x == y {
                before + 1
            } else {
                above.max(row[j])
            };
            before = above;
        }
    }
    4 * row[b.len()] >= a.len() + b.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(first: &str, second: &str) -> Vec<(String, String)> {
        between(first, second)
            .into_iter()
            .map(|d| (d.read, d.instead))
            .collect()
    }
    fn pair(read: &str, instead: &str) -> (String, String) {
        (read.into(), instead.into())
    }

    #[test]
    fn a_word_that_was_guessed_differs_the_second_time() {
        assert_eq!(
            found(
                "Haingen 1504 März 23\n20\n17",
                "Haingen 1564 März 23\n\n20 17"
            ),
            [pair("1504", "1564")]
        );
        assert_eq!(
            found("可开发利用的铬铁矿储量均居", "可开发利用的钴资源储量均居"),
            [pair("铬铁矿", "钴资源")]
        );
        assert_eq!(
            found("Royal York Rd.", "Royal York [?]\nThe Queensway"),
            [pair("Rd", "The Queensway")]
        );
    }

    #[test]
    fn the_way_that_an_answer_is_written_is_no_doubt() {
        for (first, second) in [
            (
                "# Flow\n\n| A | B |\n|---|---|\n| 1 | 2 |",
                "**Flow**\n\nA B\n1 2",
            ),
            ("Have a day setaside", "Have a day set aside"),
            ("<table><tr><td>Oslo</td></tr></table>", "Oslo"),
            ("x = $$\\frac{a}{b}$$", "x = a b"),
            ("Straße des 17. Juni", "STRASSE DES 17. JUNI"),
            ("left column\nright column", "right column\nleft column"),
            // A title that is written once more as the name of a column.
            (
                "Flow\n\n| Hall | Flow |\n|---|---|\n| N | 3 |",
                "Flow\nHall\nN 3",
            ),
        ] {
            assert_eq!(found(first, second), [], "{first:?} and {second:?}");
        }
    }

    #[test]
    fn a_line_that_only_one_reading_has_is_a_doubt() {
        assert_eq!(
            found(
                "CENTRAL WATER\nCOMMISSION",
                "CENTRAL WATER\nCOMMISSION\nआपो ज्योति"
            ),
            [pair("", "आपो ज्योति")]
        );
        assert_eq!(found("Park 1902", "Park"), [pair("1902", "")]);
        // The numbers of a table count, not only whether they are there at all.
        assert_eq!(found("118 118 131", "118 124 131"), [pair("118", "124")]);
    }

    #[test]
    fn capitals_blanks_and_marks_make_no_doubt() {
        let doubt = |read: &str, instead: &str| Doubt {
            read: read.into(),
            instead: instead.into(),
            why: String::new(),
        };
        for (read, instead) in [
            ("Singen", "singen"),
            ("Lakeshore Blvd.", "Lake Shore Blvd"),
            ("Clapps", "Clapp's"),
            ("112.0", "112.0"),
            ("", ""),
            ("", "[?]"),
        ] {
            assert!(!real(&doubt(read, instead)), "{read:?} or {instead:?}");
        }
        for (read, instead) in [
            ("1504", "1564"),
            ("fast", "[?]"),
            ("[?]signation", "Designation"),
            ("MCC", "SMCC"),
            ("", "Queensway"),
            ("Rd.", ""),
        ] {
            assert!(real(&doubt(read, instead)), "{read:?} or {instead:?}");
        }
    }

    #[test]
    fn long_texts_are_compared_without_a_table_of_all_pairs() {
        let words: Vec<String> = (0..9000).map(|i| format!("word{i}")).collect();
        let mut other = words.clone();
        other[4000] = "wort4000".into();
        other.rotate_left(1);
        // A run of letters and a number are two words.
        assert_eq!(
            found(&words.join(" "), &other.join(" ")),
            [pair("word", "wort")]
        );
    }
}
