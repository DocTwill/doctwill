//! Marks of bold, italic and struck text that every reader of Markdown takes.
//!
//! A file can end its bold text behind a space, before a bracket or in the middle of a word. A reader
//! takes `**` for a mark only beside the right signs: `**net **`, `a**(b)**` and `**“x”**y` show their
//! stars. [`join`] moves each mark to the next place where it is one, so that all words keep their
//! look and at most a bracket or a point at the edge loses it.
use crate::marks::{flanks, put};
use std::borrow::Cow;

/// How a piece of text looks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Look {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
}

/// A piece of a paragraph.
pub enum Part<'a> {
    Words(Cow<'a, str>, Look),
    /// A mark that stands for itself, such as the end of a line or `[^1]`.
    Mark(Cow<'a, str>),
    /// The start of a new line, such as `- `. No emphasis reaches over it.
    Lead(Cow<'a, str>),
    /// A pair of marks around what stands between them: `[` and `](address)`, `<sup>` and `</sup>`.
    Open(Cow<'a, str>),
    Close(Cow<'a, str>),
}

/// Puts a pair of marks around the parts from `from` on. The blanks at their ends stay outside.
pub fn wrap<'a>(
    parts: &mut Vec<Part<'a>>,
    from: usize,
    open: impl Into<Cow<'a, str>>,
    close: impl Into<Cow<'a, str>>,
) {
    let blank = |part: &Part| matches!(part, Part::Words(text, _) if text.trim().is_empty());
    let inside = |part: &Part| !blank(part);
    let Some(first) = parts[from..].iter().position(inside) else {
        return;
    };
    let mut first = from + first;
    let mut last = parts.iter().rposition(inside).unwrap_or(first);
    if let Part::Words(text, look) = &mut parts[last] {
        let (look, end) = (*look, text.trim_end().len());
        if end < text.len() {
            let rest = cut(text, end);
            let words = std::mem::replace(text, rest);
            parts.insert(last, Part::Words(words, look));
        }
    }
    if let Part::Words(text, look) = &mut parts[first] {
        let (look, lead) = (*look, text.len() - text.trim_start().len());
        if lead > 0 {
            let words = cut(text, lead);
            let blanks = std::mem::replace(text, words);
            parts.insert(first, Part::Words(blanks, look));
            first += 1;
            last += 1;
        }
    }
    parts.insert(last + 1, Part::Close(close.into()));
    parts.insert(first, Part::Open(open.into()));
}

/// Takes what stands from `at` on out of a text.
fn cut<'a>(text: &mut Cow<'a, str>, at: usize) -> Cow<'a, str> {
    match text {
        Cow::Borrowed(whole) => {
            let (words, rest) = whole.split_at(at);
            *whole = words;
            rest.into()
        }
        Cow::Owned(whole) => whole.split_off(at).into(),
    }
}

const BOLD: u8 = 1;
const ITALIC: u8 = 2;
const STRIKE: u8 = 4;
const KINDS: [(u8, &str); 3] = [(STRIKE, "~~"), (BOLD, "**"), (ITALIC, "*")];

#[derive(PartialEq)]
enum Kind {
    Mark,
    Lead,
    Open,
    Close,
}

struct Mark<'a> {
    /// The sign that it stands before.
    at: usize,
    text: Cow<'a, str>,
    kind: Kind,
    /// The kinds of emphasis that reach over a pair.
    over: u8,
}

/// The parts as one text, in which each mark is one of the writer (see [`crate::marks::own`]).
pub fn join(parts: Vec<Part<'_>>) -> String {
    let marked = |part: &Part| matches!(part, Part::Words(_, look) if *look != Look::default());
    if !parts.iter().any(marked) {
        return plain(&parts);
    }
    let mut line = Line::default();
    for part in parts {
        let (text, kind) = match part {
            Part::Words(text, look) => {
                line.words(&text, look);
                continue;
            }
            Part::Mark(text) => (text, Kind::Mark),
            Part::Lead(text) => (text, Kind::Lead),
            Part::Open(text) => (text, Kind::Open),
            Part::Close(text) => (text, Kind::Close),
        };
        let at = line.signs.len();
        line.marks.push(Mark {
            at,
            text,
            kind,
            over: 0,
        });
    }
    line.settle();
    line.write()
}

/// The same where no words have a look of their own, which is so for most paragraphs.
fn plain(parts: &[Part<'_>]) -> String {
    let length = |part: &Part| match part {
        Part::Words(text, _) => text.len(),
        Part::Mark(text) | Part::Lead(text) | Part::Open(text) | Part::Close(text) => {
            text.len() + 6
        }
    };
    let mut out = String::with_capacity(parts.iter().map(length).sum());
    for part in parts {
        match part {
            Part::Words(text, _) => out.push_str(text),
            Part::Mark(text) | Part::Lead(text) | Part::Open(text) | Part::Close(text) => {
                put(&mut out, text);
            }
        }
    }
    out
}

#[derive(Default)]
struct Line<'a> {
    text: String,
    /// The signs that a mark can stand beside, each with where it ends in the text. What lies between
    /// the first and the last letter of a piece never changes its look, so it is one letter here.
    signs: Vec<char>,
    ends: Vec<usize>,
    looks: Vec<u8>,
    marks: Vec<Mark<'a>>,
}

impl Line<'_> {
    fn words(&mut self, text: &str, look: Look) {
        let look = [
            (look.bold, BOLD),
            (look.italic, ITALIC),
            (look.strike, STRIKE),
        ];
        let look = look.iter().filter(|(on, _)| *on).map(|(_, kind)| kind);
        let look = look.fold(0, |all, kind| all | kind);
        let from = self.text.len();
        self.text.push_str(text);
        let first = text.find(char::is_alphanumeric).unwrap_or(text.len());
        let (lead, rest) = text.split_at(first);
        let tail = rest.trim_end_matches(|c: char| !c.is_alphanumeric()).len();
        let mut end = from;
        let mut add = |sign: char, length: usize| {
            end += length;
            self.signs.push(sign);
            self.ends.push(end);
        };
        lead.chars().for_each(|c| add(c, c.len_utf8()));
        let mut words = &rest[..tail];
        // A second look that begins inside of another one may have to wait for the next word.
        let last = self.looks.last().copied().unwrap_or(0);
        if last & look > 0
            && look & !last > 0
            && let Some(end) = words.find(char::is_whitespace)
        {
            let next = words[end..].find(char::is_alphanumeric);
            let next = end + next.unwrap_or_default();
            add('a', end);
            words[end..next].chars().for_each(|c| add(c, c.len_utf8()));
            words = &words[next..];
        }
        if !words.is_empty() {
            add('a', words.len());
        }
        rest[tail..].chars().for_each(|c| add(c, c.len_utf8()));
        self.looks.resize(self.signs.len(), look);
    }

    /// The marks before a sign.
    fn marks(&self, at: usize) -> &[Mark<'_>] {
        let from = self.marks.partition_point(|mark| mark.at < at);
        let to = self.marks.partition_point(|mark| mark.at <= at);
        &self.marks[from..to]
    }

    /// What a reader sees before and after the place before a sign.
    fn before(&self, at: usize) -> Option<char> {
        match self.marks(at).last() {
            Some(mark) => mark.text.chars().next_back(),
            None => at.checked_sub(1).map(|at| self.signs[at]),
        }
    }

    fn after(&self, at: usize) -> Option<char> {
        match self.marks(at).first() {
            Some(mark) => mark.text.chars().next(),
            None => self.signs.get(at).copied(),
        }
    }

    /// Takes the look from the signs at an edge that cannot have it.
    fn settle(&mut self) {
        let all = self.looks.iter().fold(0, |all, look| all | look);
        if all == 0 {
            return;
        }
        self.blanks();
        for (kind, _) in KINDS.into_iter().filter(|(kind, _)| all & kind > 0) {
            self.edges(kind);
        }
        if all & STRIKE > 0 && all != STRIKE {
            self.struck();
        }
        let both = BOLD | ITALIC;
        if self.looks.iter().any(|look| look & both == both) {
            self.again(BOLD, ITALIC);
            self.again(ITALIC, BOLD);
        }
        self.pairs();
    }

    /// `***a** b**c d***`: both looks begin in one row, and one of them ends and begins again inside of a
    /// word. A reader takes these stars for the end of the other look, so this one begins at the next word.
    fn again(&mut self, kind: u8, other: u8) {
        // Whether the other look, where it is open, began together with this one.
        let mut both = false;
        for at in 0..self.signs.len() {
            let last = match at.checked_sub(1).filter(|_| !self.led(at)) {
                Some(last) => self.looks[last],
                None => 0,
            };
            let look = self.looks[at];
            if look & other > 0 && last & other == 0 {
                both = look & kind > 0 && last & kind == 0;
            } else if both
                && look & other > 0
                && look & kind > 0
                && last & kind == 0
                && takes(kind, self.before(at), Some(self.signs[at])).1
            {
                self.looks[at] &= !kind;
            }
        }
    }

    /// Signs between two words that look alike look like them, and blanks like the signs around them.
    fn blanks(&mut self) {
        let words = |c: &char| c.is_alphanumeric();
        self.between(words, |look, both| *look |= both);
        let signs = |c: &char| !c.is_whitespace();
        self.between(signs, |look, both| *look = both);
    }

    /// Gives each sign that stands between two of the `known` ones on one line what these have in common.
    fn between(&mut self, known: fn(&char) -> bool, give: fn(&mut u8, u8)) {
        let mut last: Option<usize> = None;
        for at in 0..=self.signs.len() {
            if self.signs.get(at).is_some_and(|c| !known(c)) {
                continue;
            }
            let from = last.map_or(0, |last| last + 1);
            if from < at {
                let first = self.marks.partition_point(|mark| mark.at < from);
                let marks = self.marks[first..].iter().take_while(|mark| mark.at <= at);
                let lead = marks.into_iter().any(|mark| mark.kind == Kind::Lead);
                let both = match (last, self.looks.get(at)) {
                    (Some(last), Some(look)) if !lead => self.looks[last] & look,
                    _ => 0,
                };
                self.looks[from..at]
                    .iter_mut()
                    .for_each(|look| give(look, both));
            }
            last = Some(at);
        }
    }

    /// Moves the edges of one kind inwards to places where a mark is taken for one.
    fn edges(&mut self, kind: u8) {
        let opens = |before, after| takes(kind, before, after).0;
        let closes = |before, after| takes(kind, before, after).1;
        for at in 0..self.signs.len() {
            let starts = self.looks[at] & kind > 0
                && (at == 0 || self.looks[at - 1] & kind == 0 || self.led(at));
            if starts && !opens(self.before(at), Some(self.signs[at])) {
                self.looks[at] &= !kind;
            }
        }
        for at in (0..self.signs.len()).rev() {
            let next = self.looks.get(at + 1).is_some_and(|look| look & kind > 0);
            let ends = self.looks[at] & kind > 0 && (!next || self.led(at + 1));
            if ends && !closes(Some(self.signs[at]), self.after(at + 1)) {
                self.looks[at] &= !kind;
            }
        }
        if kind == STRIKE {
            return;
        }
        // A dash or a bracket alone has no weight that anyone could see.
        let mut from = 0;
        for at in 0..=self.signs.len() {
            if self.looks.get(at).is_some_and(|look| look & kind > 0) {
                continue;
            }
            if !self.signs[from..at].iter().any(|c| c.is_alphanumeric()) {
                self.looks[from..at]
                    .iter_mut()
                    .for_each(|look| *look &= !kind);
            }
            from = at + 1;
        }
    }

    /// Whether a line begins before a sign.
    fn led(&self, at: usize) -> bool {
        self.marks(at).iter().any(|mark| mark.kind == Kind::Lead)
    }

    /// `a~~**b**~~` shows its marks, since each stands beside another. What is struck says more.
    fn struck(&mut self) {
        let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
        let mut at = 0;
        while at < self.signs.len() {
            let from = at;
            while self.looks.get(at).is_some_and(|look| look & STRIKE > 0) {
                at += 1;
            }
            if at > from && (word(self.before(from)) || word(self.after(at))) {
                self.looks[from..at].fill(STRIKE);
            }
            at += 1;
        }
    }

    /// Finds the emphasis that can reach over each pair of marks.
    fn pairs(&mut self) {
        let mut open = Vec::new();
        for i in 0..self.marks.len() {
            match self.marks[i].kind {
                Kind::Open => open.push(i),
                Kind::Close => {
                    let Some(first) = open.pop() else {
                        continue;
                    };
                    let (from, to) = (self.marks[first].at, self.marks[i].at);
                    let inside = self.looks[from..to].iter().fold(7, |all, look| all & look);
                    let look = |at: Option<usize>| at.and_then(|at| self.looks.get(at)).copied();
                    let left = look(from.checked_sub(1)).unwrap_or(0);
                    let right = look(Some(to)).unwrap_or(0);
                    let mut over = left & right;
                    if from < to {
                        // Emphasis can also begin or end beside a mark of the pair.
                        let (begin, end) = (self.beside(first), self.beside(i));
                        for (kind, _) in KINDS {
                            if right & kind > 0 && takes(kind, begin.0, begin.1).0
                                || left & kind > 0 && takes(kind, end.0, end.1).1
                            {
                                over |= kind;
                            }
                        }
                        over &= inside;
                    }
                    self.marks[first].over = over;
                    self.marks[i].over = over;
                    self.trim(from, over);
                    self.trim(to, over);
                }
                Kind::Mark | Kind::Lead => {}
            }
        }
    }

    /// What stands at the outer side of a mark that opens or closes a pair: before and after the
    /// place where emphasis can begin or end.
    fn beside(&self, i: usize) -> (Option<char>, Option<char>) {
        let mark = &self.marks[i];
        let here = |other: &&Mark| other.at == mark.at;
        if mark.kind == Kind::Open {
            let other = i.checked_sub(1).and_then(|i| self.marks.get(i));
            let before = match other.filter(here) {
                Some(other) => other.text.chars().next_back(),
                None => mark.at.checked_sub(1).map(|at| self.signs[at]),
            };
            return (before, mark.text.chars().next());
        }
        let after = match self.marks.get(i + 1).filter(here) {
            Some(other) => other.text.chars().next(),
            None => self.signs.get(mark.at).copied(),
        };
        (mark.text.chars().next_back(), after)
    }

    /// Leaves the blanks on both sides of a mark only the look that reaches over it.
    fn trim(&mut self, at: usize, over: u8) {
        let blank = |c: &&char| c.is_whitespace();
        let before = self.signs[..at].iter().rev().take_while(blank).count();
        let after = self.signs[at..].iter().take_while(blank).count();
        for look in &mut self.looks[at - before..at + after] {
            *look &= over;
        }
    }

    fn write(&self) -> String {
        let mut out = String::with_capacity(self.text.len() + 16 * self.marks.len() + 16);
        // The kinds that are open, and how many were when each pair began.
        let mut open: Vec<u8> = Vec::new();
        let mut pairs: Vec<usize> = Vec::new();
        let mut held = 0;
        let mut marks = self.marks.iter().peekable();
        for at in 0..=self.signs.len() {
            let look = self.looks.get(at).copied().unwrap_or(0);
            while let Some(mark) = marks.next_if(|mark| mark.at == at) {
                let stay = match mark.kind {
                    // The end of a line before an item: what is open ends on that line.
                    Kind::Mark if self.led(at) => 0,
                    Kind::Mark => look,
                    Kind::Lead => 0,
                    Kind::Open => mark.over,
                    Kind::Close => {
                        let depth = pairs.pop().unwrap_or(0);
                        while open.len() > depth {
                            close(&mut out, &mut open);
                        }
                        7
                    }
                };
                held |= drop(&mut out, &mut open, stay, pairs.last().copied());
                if mark.kind == Kind::Open {
                    self.open(&mut out, &mut open, at, mark.over & !held);
                    pairs.push(open.len());
                }
                put(&mut out, &mark.text);
                held = 0;
            }
            held |= drop(&mut out, &mut open, look, pairs.last().copied());
            let Some(&sign) = self.signs.get(at) else {
                break;
            };
            if at
                .checked_sub(1)
                .is_none_or(|at| self.signs[at].is_whitespace())
            {
                held = 0;
            }
            // No reader takes a mark before a blank for the start of anything.
            if look & !held > 0 && !sign.is_whitespace() {
                self.open(&mut out, &mut open, at, look & !held);
            }
            let from = at.checked_sub(1).map_or(0, |at| self.ends[at]);
            out.push_str(&self.text[from..self.ends[at]]);
        }
        out
    }

    /// Opens the kinds of a look that are not open yet. What ends last stands outside.
    fn open(&self, out: &mut String, open: &mut Vec<u8>, at: usize, look: u8) {
        let mut new: Vec<_> = KINDS
            .iter()
            .filter(|(kind, _)| look & kind > 0 && !open.contains(kind))
            .map(|(kind, mark)| (self.reach(at, *kind), *kind, *mark))
            .collect();
        new.sort_by_key(|(reach, ..)| std::cmp::Reverse(*reach));
        for (_, kind, mark) in new {
            put(out, mark);
            open.push(kind);
        }
    }

    /// How far a kind goes on from here, up to a bound.
    fn reach(&self, at: usize, kind: u8) -> usize {
        let looks = self.looks[at..].iter().take(4_000);
        looks.take_while(|look| **look & kind > 0).count()
    }
}

/// Whether a mark can open and close between two signs. Readers differ about signs such as `€`: all
/// of them have to agree.
fn takes(kind: u8, before: Option<char>, after: Option<char>) -> (bool, bool) {
    let sign = if kind == STRIKE { b'~' } else { b'*' };
    let one = flanks(sign, before, after, true);
    let other = flanks(sign, before, after, false);
    (one.0 && other.0, one.1 && other.1)
}

fn close(out: &mut String, open: &mut Vec<u8>) {
    let kind = open.pop();
    if let Some((_, mark)) = KINDS.iter().find(|(known, _)| Some(*known) == kind) {
        put(out, mark);
    }
}

/// Closes every open kind that does not `stay`. The kinds that had to close with one of them go on
/// only at the next word: a longer row of stars would not be read as it is meant.
fn drop(out: &mut String, open: &mut Vec<u8>, stay: u8, depth: Option<usize>) -> u8 {
    let mut held = 0;
    while let Some(last) = open.iter().rposition(|kind| stay & kind == 0)
        && last >= depth.unwrap_or(0)
    {
        while open.len() > last {
            held |= open.last().copied().unwrap_or(0) & stay;
            close(out, open);
        }
    }
    held
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::marks::{Place, markdown};

    /// `B`, `I`, `S` and `P` begin bold, italic, struck and plain text; `[` and `{` pairs and `|`.
    fn shown(parts: &[(&'static str, &'static str)]) -> String {
        let parts = parts.iter().map(|(kind, text)| {
            let text = Cow::Borrowed(*text);
            match *kind {
                "[" => Part::Open(text),
                "]" => Part::Close(text),
                "|" => Part::Mark(text),
                "-" => Part::Lead(text),
                look => {
                    let on = |sign| look.contains(sign);
                    let look = Look {
                        bold: on('B'),
                        italic: on('I'),
                        strike: on('S'),
                    };
                    Part::Words(text, look)
                }
            }
        });
        markdown(&join(parts.collect()), Place::Lines).into_owned()
    }

    #[test]
    fn a_mark_stands_where_a_reader_takes_it_for_one() {
        for (parts, markdown) in [
            (&[("B", "Note "), ("", "on it")][..], "**Note** on it"),
            (
                &[("", "in"), ("I", " situ "), ("", "work")],
                "in *situ* work",
            ),
            (&[("B", "“Net”"), ("", "to")], "**“Net**”to"),
            (&[("", "“"), ("B", "Net."), ("", "”")], "“**Net.**”"),
            (&[("", "only…"), ("B", "$5"), ("", " ")], "only…**$5** "),
            (
                &[("", "Period"), ("I", "[any member]"), ("", " x")],
                "Period[*any member]* x",
            ),
            (&[("I", "Funds,"), ("", "88")], "*Funds*,88"),
            (
                &[("I", "A"), ("", "."), ("I", " polonicus"), ("", ".")],
                "*A. polonicus*.",
            ),
            (&[("BI", "Note:"), ("I", "You may")], "***Note**:You may*"),
            (&[("B", "bold"), ("I", "slant")], "**bold***slant*"),
            (&[("I", "slant"), ("B", "bold")], "*slant***bold**"),
            (&[("B", "a "), ("BI", "b"), ("B", " c")], "**a *b* c**"),
            (&[("BI", "b"), ("B", " c"), ("", " d")], "***b* c** d"),
            (&[("BI", "b"), ("I", " c"), ("", " d")], "***b** c* d"),
            (
                &[("BI", "Note"), ("I", " to all"), ("BI", "in the hall.")],
                "***Note** to allin **the hall.***",
            ),
            (
                &[("I", "to all"), ("BI", "in the hall.")],
                "*to all**in the hall.***",
            ),
            (
                &[("I", "a "), ("BI", "b "), ("B", "c"), ("", " d")],
                "*a **b*** **c** d",
            ),
            (&[("", "x"), ("BS", "y"), ("", "z")], "x~~y~~z"),
            (&[("", "x "), ("BS", "y"), ("", " z")], "x ~~**y**~~ z"),
            (&[("B", " - ")], r" \- "),
            (&[("B", "4* hotel")], r"**4\* hotel**"),
            (&[("B", "5 °C"), ("", "x")], "**5 °C**x"),
            (&[("B", "5 €"), ("", "x")], "**5** €x"),
            // Bold text ends on its line, before the next item.
            (
                &[
                    ("-", "- "),
                    ("B", "for keys,"),
                    ("|", "\n"),
                    ("-", "- "),
                    ("B", "for codes"),
                ],
                "- **for keys,**\n- **for codes**",
            ),
        ] {
            assert_eq!(shown(parts), markdown);
        }
    }

    #[test]
    fn a_pair_leaves_the_blanks_at_its_ends_outside() {
        let bold = Look {
            bold: true,
            ..Look::default()
        };
        let words = |text, look| Part::Words(Cow::Borrowed(text), look);
        for (texts, joined) in [
            (
                &["see ", " the ", "net", " "][..],
                "see  [the **net**](a.b) ",
            ),
            (&["see ", " net ", " "], "see  [**net**](a.b)  "),
            (&["see ", " ", ""], "see  "),
        ] {
            let last = texts.iter().rposition(|text| !text.trim().is_empty());
            let look = |at| {
                if Some(at) == last && at > 0 {
                    bold
                } else {
                    Look::default()
                }
            };
            let parts = texts.iter().enumerate();
            let mut parts = parts.map(|(at, text)| words(text, look(at))).collect();
            wrap(&mut parts, 1, "[", "](a.b)");
            assert_eq!(markdown(&join(parts), Place::Inside), joined);
        }
    }

    #[test]
    fn emphasis_reaches_over_pairs_of_marks_or_stays_inside() {
        let link = "](a.b)";
        for (parts, markdown) in [
            (
                &[("", "see "), ("[", "["), ("B", "x"), ("]", link), ("", ".")][..],
                "see [**x**](a.b).",
            ),
            (
                &[
                    ("[", "<sup>"),
                    ("B", "a"),
                    ("]", "</sup>"),
                    ("B", " Ann Lee"),
                ],
                "**<sup>a</sup> Ann Lee**",
            ),
            (
                &[
                    ("", "("),
                    ("[", "["),
                    ("B", "Frame,"),
                    ("]", link),
                    ("B", " "),
                    ("[", "["),
                    ("B", "Arxiv"),
                    ("]", link),
                    ("", ")"),
                ],
                "(**[Frame,](a.b) [Arxiv](a.b)**)",
            ),
            (
                &[
                    ("", "2015 – "),
                    ("[", "["),
                    ("B", "D"),
                    ("]", link),
                    ("B", " -"),
                    ("", " the"),
                ],
                "2015 – **[D](a.b) -** the",
            ),
            // Older readers take a sum for a letter.
            (
                &[
                    ("", "∑"),
                    ("[", "<sub>"),
                    ("I", "r"),
                    ("]", "</sub>"),
                    ("I", " a"),
                    ("", " = 1"),
                ],
                "∑<sub>*r*</sub> *a* = 1",
            ),
            (
                &[
                    ("B", "see "),
                    ("[", "["),
                    ("B", "x"),
                    ("]", link),
                    ("B", " now"),
                ],
                "**see [x](a.b) now**",
            ),
            (
                &[
                    ("B", "see "),
                    ("[", "["),
                    ("B", "x"),
                    ("]", link),
                    ("", " now"),
                ],
                "**see [x](a.b)** now",
            ),
            (
                &[
                    ("B", "see "),
                    ("[", "["),
                    ("B", "x"),
                    ("]", link),
                    ("", "s"),
                ],
                "**see** [**x**](a.b)s",
            ),
            (
                &[
                    ("B", "see "),
                    ("[", "["),
                    ("", "x"),
                    ("]", link),
                    ("B", " now"),
                ],
                "**see** [x](a.b) **now**",
            ),
            (
                &[
                    ("B", "see "),
                    ("[", "["),
                    ("B", "x"),
                    ("", " y"),
                    ("]", link),
                ],
                "**see** [**x** y](a.b)",
            ),
            (
                &[
                    ("B", "x"),
                    ("[", "<sup>"),
                    ("B", "2"),
                    ("]", "</sup>"),
                    ("", " = 4"),
                ],
                "**x<sup>2</sup>** = 4",
            ),
            (
                &[("", "x"), ("[", "<sup>"), ("B", "2"), ("]", "</sup>")],
                "x<sup>**2**</sup>",
            ),
            (
                &[("B", "one"), ("|", "  \n"), ("B", "two")],
                "**one  \ntwo**",
            ),
            (
                &[("B", "one"), ("|", "[^1]"), ("", " two")],
                "**one**[^1] two",
            ),
            (
                &[("-", "- "), ("B", "one\n"), ("-", "- "), ("B", "two")],
                "- **one**\n- **two**",
            ),
        ] {
            assert_eq!(shown(parts), markdown);
        }
    }
}
