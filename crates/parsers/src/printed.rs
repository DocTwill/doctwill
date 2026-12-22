//! The pages of a printed text. A form feed parts them, and the lines beside it can repeat what
//! names the text on paper, such as `Lin  Standards Track  [Page 3]` in the documents of the IETF.
use serde_json::{Value, json};
use std::ops::Range;

/// So many pages show what repeats on each of them.
const FEWEST: usize = 3;

/// The first or the last line of a page, if an empty line sets it apart from the text.
#[derive(Clone)]
struct Edge<'a> {
    at: Range<usize>,
    words: Vec<&'a str>,
}

/// What a line has in common with the line in the same place some pages before.
#[derive(Clone, Copy, PartialEq)]
enum Like {
    Same,
    /// The same but for a page number that counts on
    Counts,
}

/// A number with the signs around it, such as `3]` and `-3-`
fn number(word: &str) -> Option<(&str, usize, &str)> {
    let from = word.find(|c: char| c.is_ascii_digit())?;
    let digits = word[from..].find(|c: char| !c.is_ascii_digit());
    let to = digits.map_or(word.len(), |length| from + length);
    let value = word[from..to].parse().ok()?;
    let sign = |c: char| !c.is_alphanumeric();
    (word[..from].chars().all(sign) && word[to..].chars().all(sign))
        .then(|| (&word[..from], value, &word[to..]))
}

fn like(before: &Edge, line: &Edge, pages: usize) -> Option<Like> {
    if before.words.len() != line.words.len() || line.words.is_empty() {
        return None;
    }
    let mut like = Like::Same;
    for (a, b) in before.words.iter().zip(&line.words).filter(|(a, b)| a != b) {
        let ((open, first, close), (o, second, c)) = (number(a)?, number(b)?);
        if (open, first + pages, close) != (o, second, c) || like == Like::Counts {
            return None;
        }
        like = Like::Counts;
    }
    Some(like)
}

/// The first line of a page, or its last one, if the line beside it is empty. The only line of a
/// page is its text.
fn edge(page: &str, from: usize, last: bool) -> Edge<'_> {
    let line = |at: usize| {
        let start = page[..at].rfind('\n').map_or(0, |at| at + 1);
        let end = page[at..]
            .find('\n')
            .map_or(page.len(), |length| at + length);
        start..end
    };
    let (first, end) = (page.len() - page.trim_start().len(), page.trim_end().len());
    let (at, beside) = match last {
        true => {
            let at = line(end);
            let above = at.start.checked_sub(1).filter(|_| at.start > first);
            (at, above.map(line))
        }
        false => {
            let at = line(first);
            let below = (at.end < end).then(|| line(at.end + 1));
            (at, below)
        }
    };
    let words = match beside.is_some_and(|beside| page[beside].trim().is_empty()) {
        true => page[at.clone()].split_whitespace().collect(),
        false => Vec::new(),
    };
    Edge {
        at: from + at.start..from + at.end,
        words,
    }
}

/// Clears the lines that repeat at the edges of the pages, so that the text goes on over a page
/// break, and lists them. The first copy stays, unless it only numbers the page.
pub(crate) fn clear(text: &str) -> Option<(String, Vec<Value>)> {
    if text.split('\x0c').take(FEWEST).count() < FEWEST {
        return None;
    }
    let mut at = 0;
    let pages: Vec<(usize, &str)> = text
        .split('\x0c')
        .map(|page| {
            let from = at;
            at += page.len() + 1;
            (from, page)
        })
        .collect();
    let mut gone = Vec::new();
    for (place, last) in [("header", false), ("footer", true)] {
        let edges: Vec<_> = pages
            .iter()
            .map(|(from, page)| edge(page, *from, last))
            .collect();
        // Left and right pages can have lines of their own.
        let before =
            |i: usize| (1..=i.min(2)).find_map(|n| Some((n, like(&edges[i - n], &edges[i], n)?)));
        let found: Vec<_> = (0..edges.len()).map(before).collect();
        if found.iter().flatten().count() < FEWEST - 1 {
            continue;
        }
        for (i, line) in edges.iter().enumerate() {
            let next = (1..=2).any(|n| {
                let after = found.get(i + n).copied().flatten();
                after == Some((n, Like::Counts))
            });
            // Such as `Page 3` and `- 3 -`
            let word = |word: &&&str| word.contains(char::is_alphabetic);
            let only = next && line.words.iter().filter(word).count() < 2;
            if found[i].is_some() || only {
                gone.push((line.at.clone(), i + 1, place, line.words.join(" ")));
            }
        }
    }
    if gone.is_empty() {
        return None;
    }
    gone.sort_by_key(|line| line.0.start);
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    for (line, ..) in &gone {
        out.push_str(&text[from..line.start]);
        from = line.end;
    }
    out.push_str(&text[from..]);
    let list = gone
        .into_iter()
        .map(|(_, page, place, text)| json!({"page": page, "place": place, "text": text}))
        .collect();
    Some((out, list))
}
