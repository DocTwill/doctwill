//! Signs that Markdown would take for its own.
//!
//! A tax form says `(12)*(13)*(14)`, and a reader of Markdown shows it as (12)(13)(14), with the middle
//! in italics. [`escape`] puts a backslash before each sign that such a reader would take for a mark
//! where it stands, by the rules of CommonMark and of the tables and the struck text of GitHub. Every
//! other sign stays as it is: `snake_case`, `5 * 3` and `R&D` need nothing.
//!
//! A writer that adds marks of its own says where they are. They stay, and the signs of the file
//! around them must not pair with them.
use crate::{
    Builder, Kind, Result, Source,
    scripts::{self, Script},
};
use std::{borrow::Cow, collections::HashMap, ops::Range};

/// Where a text stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    /// In lines of its own: a paragraph, a list or a heading.
    Lines,
    /// Inside a line that a mark begins, such as a cell of a table.
    Inside,
}

/// How far a search looks for the end of a tag or of an address. A file can hold a million openings.
const REACH: usize = 2_000;

/// No reader takes a longer text for a label.
const LABEL: usize = 1_000;

/// `text` with the escapes that it needs, or None where it needs none. `own` are the marks that the
/// writer put in, in their order. Code is one mark with all that it holds, and so is what stands in
/// front of the text of a line, such as `  - ` or `## `.
pub fn escape(text: &str, own: &[Range<usize>], place: Place) -> Option<String> {
    let edits = edits(text, own, place);
    (!edits.is_empty()).then(|| edited(text, edits.into_iter()))
}

/// The Markdown of such a text, and what a search gets of it. None where it needs no escape.
pub fn written(text: &str, own: &[Range<usize>], place: Place) -> Option<(String, String)> {
    let edits = edits(text, own, place);
    if edits.is_empty() {
        return None;
    }
    let markdown = edited(text, edits.iter().copied());
    // A row can have a million signs, so one look at each is enough.
    let mut row = (0..0, false);
    let kept = edits.into_iter().filter(|&(at, cut)| {
        if cut == 0 && !row.0.contains(&at) {
            row = touching(text, own, at);
        }
        cut > 0 || row.1
    });
    Some((markdown, edited(text, kept)))
}

/// Where a backslash goes (0), and where as many bytes go.
type Edit = (usize, usize);

fn edits(text: &str, own: &[Range<usize>], place: Place) -> Vec<Edit> {
    // One look tells of most texts that they need nothing, also behind a mark such as `- ` or `# `.
    let begins = || {
        let front = own.first().filter(|mark| mark.start == 0);
        let (front, words) = text.split_at(front.map_or(0, |mark| mark.end));
        let lines = || memchr::memchr_iter(b'\n', words.as_bytes()).map(|end| &words[end + 1..]);
        begins(words) || lines().any(begins) || front.starts_with('#') && words.contains('#')
    };
    let begins = || place == Place::Lines && begins();
    let first = first_sign(text.as_bytes());
    let mut page = Page {
        text,
        own,
        first: first.unwrap_or(text.len()),
        edits: Vec::new(),
        fences: Vec::new(),
    };
    if first.is_none() && !begins() {
        return page.edits;
    }
    match place {
        Place::Lines => page.lines(),
        Place::Inside => page.inline(0..text.len()),
    }
    page.edits.sort_unstable();
    page.edits.dedup();
    page.edits
}

fn edited(text: &str, edits: impl Iterator<Item = Edit>) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    let mut from = 0;
    for (at, cut) in edits {
        out.push_str(&text[from..at]);
        if cut == 0 {
            out.push('\\');
        }
        from = at + cut;
    }
    out.push_str(&text[from..]);
    out
}

/// The row of equal signs that holds `at`, if it touches a mark of the writer with the same sign, as in
/// `**\*note**`. Without their backslashes the signs of the file would be taken for a part of that mark.
fn touching(text: &str, own: &[Range<usize>], at: usize) -> (Range<usize>, bool) {
    let bytes = text.as_bytes();
    let sign = bytes[at];
    let before = bytes[..at].iter().rev().take_while(|b| **b == sign).count();
    let row = at - before..at + same(bytes, at, bytes.len());
    let next = own.partition_point(|mark| mark.end <= row.start);
    let touches = row.len() > 1
        && matches!(sign, b'*' | b'_' | b'~' | b'`')
        && own[next..].first().is_some_and(|mark| mark.start < row.end);
    (row, touches)
}

/// The signs that can be a mark wherever they stand.
const SIGNS: [bool; 256] = {
    let mut table = [false; 256];
    let marks = *b"\\`*_~[]<&";
    let mut i = 0;
    while i < marks.len() {
        table[marks[i] as usize] = true;
        i += 1;
    }
    table
};

/// Where the first of them stands. Most texts have none, so sixteen bytes at once are compared with all
/// of them, and with `^`.
fn first_sign(bytes: &[u8]) -> Option<usize> {
    let sign = |b: &u8| SIGNS[usize::from(*b)];
    // The six signs from `[` to the backtick stand side by side.
    let near =
        |b: u8| (b.wrapping_sub(b'[') < 6) | (b == b'&') | (b == b'*') | (b == b'<') | (b == b'~');
    let (blocks, rest) = bytes.as_chunks::<16>();
    for (i, block) in blocks.iter().enumerate() {
        if block.iter().fold(false, |any, &b| any | near(b))
            && let Some(at) = block.iter().position(sign)
        {
            return Some(16 * i + at);
        }
    }
    let at = rest.iter().position(sign)?;
    Some(16 * blocks.len() + at)
}

/// The same with those that a cell of a table cannot hold, and the first byte of [`OPEN`].
const CELL: [bool; 256] = {
    let mut table = SIGNS;
    table[b'|' as usize] = true;
    table[b'\n' as usize] = true;
    table[b'\r' as usize] = true;
    table[0xef] = true;
    table
};

/// Whether a text can stand in the cell of a table as it is. Most can, and one look at it tells.
pub fn fits(text: &str) -> bool {
    !text.bytes().any(|b| CELL[usize::from(b)])
}

/// Whether the first signs of a line of plain text need a backslash. `inside` the item of a list, a
/// number that somebody typed would begin one more.
pub fn opens(line: &str, inside: bool) -> bool {
    let mut page = Page {
        text: line,
        own: &[],
        first: line.len(),
        edits: Vec::new(),
        fences: Vec::new(),
    };
    page.begin(0..line.len(), true, inside);
    !page.edits.is_empty()
}

/// Whether the first sign of a line can be a mark, or blanks before it make it code. More lines can
/// follow. Many texts are a number alone, as `12.5` and `-5`.
fn begins(line: &str) -> bool {
    let bytes = line.as_bytes();
    let apart = |at: usize| bytes.get(at).is_none_or(|b| *b <= b' ' || !b.is_ascii());
    match bytes.first() {
        Some(b'>' | b'|' | b':' | b' ' | b'\t') => true,
        Some(sign @ (b'#' | b'=')) => apart(1) || bytes[1] == *sign,
        Some(b'-') => apart(1) || matches!(bytes[1], b'-' | b':' | b'|'),
        Some(b'+') => apart(1),
        Some(b'0'..=b'9') => {
            let digits = bytes.iter().take(10).take_while(|b| b.is_ascii_digit());
            let digits = digits.count();
            matches!(bytes.get(digits), Some(b'.' | b')')) && apart(digits + 1)
        }
        _ => false,
    }
}

/// A row of equal signs that opens or closes marked text.
struct Run {
    at: usize,
    length: usize,
    sign: u8,
    open: bool,
    close: bool,
    /// All readers agree about `open` and `close`. They differ about signs such as `€`.
    sure: bool,
    own: bool,
    /// The signs that no partner has taken.
    left: usize,
    escaped: bool,
}

/// The marked text of the writer that is open at the start of a line.
#[derive(Default)]
struct Held {
    look: usize,
    /// The marks that were read.
    next: usize,
}

impl Held {
    fn read(&mut self, text: &str, own: &[Range<usize>], to: usize) {
        while let Some(mark) = own.get(self.next).filter(|mark| mark.start < to) {
            let mark = &text[mark.clone()];
            match mark.as_bytes()[0] {
                // One star is italic, two are bold.
                b'*' if mark.len() < 4 && !mark.contains(' ') => self.look ^= mark.len(),
                b'~' if mark.len() == 2 => self.look ^= 4,
                b'[' if mark.len() == 1 => self.look |= 8,
                b']' => self.look &= !8,
                _ => {}
            }
            self.next += 1;
        }
    }
}

struct Page<'a> {
    text: &'a str,
    own: &'a [Range<usize>],
    /// Where the first sign stands that can be a mark in the middle of a line.
    first: usize,
    edits: Vec<Edit>,
    /// The rows of backticks that would open a block of code. They have their backslashes.
    fences: Vec<usize>,
}

impl Page<'_> {
    fn put(&mut self, at: usize) {
        self.edits.push((at, 0));
    }

    /// The mark of the writer that holds this place.
    fn owned(&self, at: usize) -> Option<&Range<usize>> {
        let next = self.own.partition_point(|mark| mark.end <= at);
        self.own.get(next).filter(|mark| mark.start <= at)
    }

    /// The blanks at the start of a line that are not marks themselves.
    fn gap(&self, line: Range<usize>) -> usize {
        match self.owned(line.start) {
            Some(_) => 0,
            None => blanks(&self.text[line]).0,
        }
    }

    /// Reads paragraph by paragraph. Marks never reach from one into another.
    fn lines(&mut self) {
        let text = self.text;
        let mut open = None;
        let mut held = Held::default();
        let mut at = 0;
        loop {
            let end = text[at..].find('\n').map_or(text.len(), |n| at + n);
            if text[at..end].trim().is_empty() {
                if let Some(start) = open.take() {
                    self.inline(start..at);
                }
                held.look = 0;
            } else {
                let mut from = at;
                // `  - `, `> ` or the blanks below them, which the writer put in front of the text.
                while let Some(mark) = self.owned(from + self.gap(from..end))
                    && let Some(kind) = lead(&text[mark.clone()])
                    && mark.end > from
                {
                    from = mark.end.min(end);
                    if kind != Lead::Blank
                        && let Some(start) = open.take()
                    {
                        self.inline(start..at);
                    }
                    // The blanks at the end of a line reach over it when they break it.
                    if kind == Lead::Heading || from == end {
                        break;
                    }
                }
                let heading = from > at && text[at..from].trim_start().starts_with('#');
                if heading {
                    self.closing(from..end);
                } else {
                    held.read(text, self.own, from);
                    self.begin(from..end, open.is_none(), held.look != 0);
                }
                open.get_or_insert(from);
            }
            if end == text.len() {
                break;
            }
            at = end + 1;
        }
        if let Some(start) = open {
            self.inline(start..text.len());
        }
    }

    /// `## Languages: C #` loses its last sign.
    fn closing(&mut self, line: Range<usize>) {
        let text = self.text[line.clone()].trim_end();
        let words = text.trim_end_matches('#');
        if words.len() < text.len() && words.chars().next_back().is_none_or(char::is_whitespace) {
            self.put(line.start + words.len());
        }
    }

    /// The first signs of a line. `first`: a paragraph begins with it. `inside`: marked text goes on
    /// in it, and an item of a list would end that.
    fn begin(&mut self, line: Range<usize>, first: bool, inside: bool) {
        // Most lines begin with a letter.
        let letter = |b: &u8| b.is_ascii_alphabetic() || !b.is_ascii();
        if self.text.as_bytes().get(line.start).is_none_or(letter) {
            return;
        }
        let (indent, columns) = blanks(&self.text[line.clone()]);
        let at = line.start + indent;
        let text = self.text[at..line.end].trim_end();
        let Some(&sign) = text.as_bytes().first() else {
            return;
        };
        if columns > 3 {
            // A writer can own the indentation itself, as in a line of a fenced program.
            if !first || self.owned(line.start).is_some() {
                return;
            }
            self.edits.push((line.start, indent));
        }
        if !sign.is_ascii() || self.owned(at).is_some() {
            return;
        }
        let run = text.bytes().take_while(|b| *b == sign).count();
        let rest = &text[run..];
        let apart = rest.is_empty() || rest.starts_with([' ', '\t']);
        // `* * *` and `_____`.
        let alone = |least: usize| {
            text.bytes().all(|b| b == sign || matches!(b, b' ' | b'\t'))
                && text.bytes().filter(|b| *b == sign).count() >= least
        };
        let mark = match sign {
            b'#' => run <= 6 && apart,
            b'>' => true,
            b'*' => run == 1 && apart || alone(3),
            b'+' => run == 1 && apart,
            b'_' => alone(3),
            b'=' => !first && rest.is_empty(),
            // Words can stand in a line that somebody drew: `- - - cut here - - -`.
            b'-' if alone(3) || rest.is_empty() || text.starts_with("- - -") => true,
            b'-' if !first && columns_of_a_table(text) => true,
            b'-' if run == 1 && apart && !inside && !amount(rest) => {
                self.item(at + 1..line.end);
                false
            }
            b'-' => run == 1 && apart,
            b'|' | b':' => !first && columns_of_a_table(text),
            b'<' => block(text),
            b'`' | b'~' if run > 2 && !(sign == b'`' && rest.contains('`')) => {
                for sign in at..at + run {
                    if self.owned(sign).is_none() {
                        self.put(sign);
                    }
                }
                self.fences.push(at);
                false
            }
            // A list has no item of a thousand, and a year begins a sentence. So does a date: no item
            // begins with another one, as `4. 5. 2024` does.
            b'0'..=b'9' => {
                if let Some(digits) = number(text) {
                    let words = text[digits + 1..].trim_start_matches([' ', '\t']);
                    if inside || digits > 3 || number(words).is_some() {
                        self.put(at + digits);
                    } else {
                        self.item(at + digits + 1..line.end);
                    }
                }
                false
            }
            _ => false,
        };
        if mark {
            self.put(at);
        }
    }

    /// The text of an item that somebody typed, behind its hyphen or number. It begins like a line, and
    /// no other item begins with it.
    fn item(&mut self, words: Range<usize>) {
        let (indent, columns) = blanks(&self.text[words.clone()]);
        if indent == words.len() {
            return;
        }
        // More blanks would make it code.
        if columns > 4 {
            self.edits.push((words.start + 1, indent - 1));
        }
        self.begin(words.start + indent..words.end, true, true);
    }

    /// The signs inside one paragraph or cell.
    fn inline(&mut self, range: Range<usize>) {
        let (text, own) = (self.text, self.own);
        let bytes = text.as_bytes();
        let mut runs: Vec<Run> = Vec::new();
        let mut ticks: Vec<(usize, usize, bool)> = Vec::new();
        let mut brackets = Vec::new();
        let mut linked = false;
        let mut at = range.start.max(self.first);
        if at >= range.end {
            return;
        }
        let mut next = own.partition_point(|mark| mark.end <= at);
        let words = range.end - text[range.clone()].trim_start().len();
        while at < range.end {
            let stop = match own.get(next) {
                Some(mark) if mark.start <= at => {
                    let length = same(bytes, at, mark.end);
                    match bytes[at] {
                        b'*' | b'_' | b'~' if at + length == mark.end => {
                            self.run(&mut runs, at, length, true);
                        }
                        b'`' => {
                            let mut at = at;
                            while at < mark.end {
                                let length = same(bytes, at, mark.end);
                                if bytes[at] == b'`' {
                                    ticks.push((at, length, true));
                                }
                                at += length;
                            }
                        }
                        b'[' if at + 1 == mark.end => linked = true,
                        b'!' if at + 2 == mark.end => linked = true,
                        b']' => {
                            linked = false;
                            let guards = guards(&text[mark.clone()]);
                            guards.for_each(|sign| self.put(mark.start + sign));
                        }
                        _ => {}
                    }
                    at = mark.end.max(at + 1);
                    next += 1;
                    continue;
                }
                Some(mark) => mark.start.min(range.end),
                None => range.end,
            };
            let plain = bytes[at..stop].iter();
            at += plain.take_while(|b| !SIGNS[usize::from(**b)]).count();
            if at >= stop {
                continue;
            }
            match bytes[at] {
                b'\\' => {
                    let ends = at + 1 >= range.end;
                    // Before the end of a line it would break the line.
                    let breaks = |b| matches!(b, b'\n' | b'\r');
                    if !ends && (bytes[at + 1].is_ascii_punctuation() || breaks(bytes[at + 1])) {
                        self.put(at);
                    }
                    at += 1;
                }
                b'`' => {
                    let length = same(bytes, at, stop);
                    ticks.push((at, length, false));
                    at += length;
                }
                b'[' => {
                    match linked {
                        true => self.put(at),
                        false => brackets.push(at),
                    }
                    at += 1;
                }
                b']' => {
                    let rest = &text[at + 1..range.end];
                    if linked {
                        self.put(at);
                    } else if let Some(open) = brackets.pop() {
                        let label = &text[open + 1..at];
                        if rest.strip_prefix('(').is_some_and(target)
                            || open == words && rest.strip_prefix(':').is_some_and(definition)
                            || label.starts_with('^')
                                && label.len() < LABEL
                                && !label.contains([' ', '\t', '\n'])
                        {
                            self.put(open);
                            self.put(at);
                        }
                    }
                    at += 1;
                }
                b'<' => {
                    if tag(&text[at..range.end]) {
                        self.put(at);
                    }
                    at += 1;
                }
                b'&' => {
                    if reference(&bytes[at + 1..range.end]) {
                        self.put(at);
                    }
                    at += 1;
                }
                sign => {
                    let length = same(bytes, at, stop);
                    // `snake_case`: no reader takes it for a mark inside a word.
                    let word = |at: Option<usize>| {
                        at.and_then(|at| bytes.get(at))
                            .is_some_and(u8::is_ascii_alphanumeric)
                    };
                    if sign != b'_' || !word(at.checked_sub(1)) || !word(Some(at + length)) {
                        self.run(&mut runs, at, length, false);
                    }
                    at += length;
                }
            }
        }
        self.code(&ticks);
        self.emphasis(runs, &range);
    }

    /// Adds a run. The marks of the writer that follow each other are one to a reader.
    fn run(&self, runs: &mut Vec<Run>, at: usize, length: usize, own: bool) {
        let sign = self.text.as_bytes()[at];
        if let Some(last) = runs.last_mut()
            && last.sign == sign
            && last.at + last.length == at
        {
            if own && last.own {
                last.length += length;
                last.left += length;
                return;
            }
            // A sign of the file that touches a mark would be taken for a part of it.
            last.escaped |= !last.own;
            let escaped = !own;
            runs.push(Run::new(sign, at, length, own, escaped));
            return;
        }
        runs.push(Run::new(sign, at, length, own, false));
    }

    /// A run of backticks opens code where a later one has its length. In code a backslash is a sign
    /// like all others, so for a run that is open before them the signs of a longer one that have
    /// backslashes are runs of one.
    fn code(&mut self, ticks: &[(usize, usize, bool)]) {
        if !ticks.iter().any(|(.., own)| !own) {
            return;
        }
        let mut later: HashMap<usize, Option<usize>> = HashMap::new();
        for &(at, length, own) in ticks.iter().rev() {
            if own {
                later.insert(length, None);
                continue;
            }
            let partner = later.insert(length, Some(at));
            if partner.is_none() && self.fences.binary_search(&at).is_err() {
                continue;
            }
            let last = partner.flatten().unwrap_or(at);
            for at in [at, last] {
                (at..at + length).for_each(|sign| self.put(sign));
            }
            if length > 1
                && let Some(Some(one)) = later.insert(1, None)
                && one < last
            {
                self.put(one);
            }
        }
    }

    /// Pairs the runs as a reader does, and escapes each of the file that finds a partner.
    fn emphasis(&mut self, mut runs: Vec<Run>, range: &Range<usize>) {
        for run in &mut runs {
            let before = self.text[range.start..run.at].chars().next_back();
            let after = self.text[run.at + run.length..range.end].chars().next();
            run.flank(before, after);
        }
        let mut stacks: [Vec<usize>; 3] = Default::default();
        for i in 0..runs.len() {
            if runs[i].escaped {
                continue;
            }
            let stack = &mut stacks[match runs[i].sign {
                b'*' => 0,
                b'_' => 1,
                _ => 2,
            }];
            let mut look = match runs[i].close {
                true => stack.len(),
                false => 0,
            };
            let mut steps = 0;
            while look > 0 && runs[i].left > 0 {
                look -= 1;
                steps += 1;
                let other = stack[look];
                let (open, close) = (&runs[other], &runs[i]);
                if !open.pairs(close) && steps < 64 {
                    continue;
                }
                match (open.own, close.own) {
                    (true, true) => {
                        let taken = if open.left > 1 && close.left > 1 {
                            2
                        } else {
                            1
                        };
                        runs[other].left -= taken;
                        runs[i].left -= taken;
                        stack.truncate(look + usize::from(runs[other].left > 0));
                        look = stack.len();
                    }
                    (false, true) => {
                        runs[other].escaped = true;
                        stack.remove(look);
                    }
                    // A line to fill in is a long row. One of two needs no backslashes.
                    (false, false) if open.length.max(close.length) > 3 => {
                        let first = open.length <= close.length;
                        let short = if first { other } else { i };
                        runs[short].escaped = true;
                        if !first {
                            break;
                        }
                        stack.remove(look);
                    }
                    (partner, false) => {
                        if !partner {
                            runs[other].escaped = true;
                            stack.remove(look);
                        }
                        runs[i].escaped = true;
                        break;
                    }
                }
            }
            if runs[i].open && !runs[i].escaped && runs[i].left > 0 {
                stack.push(i);
            }
        }
        for run in runs.iter().filter(|run| run.escaped) {
            (run.at..run.at + run.length).for_each(|sign| self.put(sign));
        }
    }
}

impl Run {
    fn new(sign: u8, at: usize, length: usize, own: bool, escaped: bool) -> Self {
        Self {
            at,
            length,
            sign,
            open: false,
            close: false,
            sure: true,
            own,
            left: length,
            escaped,
        }
    }

    /// Whether the run can open and close between these signs. Where readers differ about one of
    /// them, a sign of the file is taken for a mark if any reader takes it so.
    fn flank(&mut self, before: Option<char>, after: Option<char>) {
        let first = flanks(self.sign, before, after, true);
        let ascii = |c: Option<char>| c.is_none_or(|c| c.is_ascii());
        let second = match ascii(before) && ascii(after) {
            true => first,
            false => flanks(self.sign, before, after, false),
        };
        self.sure = first == second;
        (self.open, self.close) = (first.0 || second.0, first.1 || second.1);
    }

    fn pairs(&self, close: &Self) -> bool {
        if self.sign == b'~' {
            let (a, b) = (self.length, close.length);
            return a == b || a.min(b) > 1 && a.max(b) > 2;
        }
        // A run that could do both takes no partner with which it has a multiple of three signs.
        let three = |n: usize| n.is_multiple_of(3);
        !(self.sure
            && close.sure
            && (self.close || close.open)
            && three(self.length + close.length)
            && !(three(self.length) && three(close.length)))
    }
}

/// Punctuation outside of ASCII, such as `“`, `…` and `、`. Every reader counts it as such. That of the
/// less common scripts is not here, and counts as a symbol.
fn point(c: char) -> bool {
    matches!(c,
        '¡' | '§' | '«' | '¶' | '·' | '»' | '¿'
        | '\u{5be}' | '\u{5f3}' | '\u{5f4}' | '\u{60c}' | '\u{61b}' | '\u{61f}' | '\u{6d4}'
        | '\u{964}' | '\u{965}'
        | '\u{2010}'..='\u{2027}' | '\u{2030}'..='\u{2043}' | '\u{2045}'..='\u{2051}'
        | '\u{2053}'..='\u{205e}' | '\u{3001}'..='\u{3003}' | '\u{3008}'..='\u{3011}'
        | '\u{3014}'..='\u{301f}' | '\u{ff01}'..='\u{ff03}' | '\u{ff05}'..='\u{ff0a}'
        | '\u{ff0c}'..='\u{ff0f}' | '\u{ff1a}' | '\u{ff1b}' | '\u{ff1f}' | '\u{ff20}'
        | '\u{ff3b}'..='\u{ff3d}' | '\u{ff3f}' | '\u{ff5b}' | '\u{ff5d}' | '\u{ff5f}'..='\u{ff65}')
}

/// Whether a run of `sign` can open and close marked text here. `symbols`: the other signs outside of
/// ASCII that are not letters count as punctuation too. Older readers do not count `€` or `°`.
pub fn flanks(sign: u8, before: Option<char>, after: Option<char>, symbols: bool) -> (bool, bool) {
    let space = |c: Option<char>| c.is_none_or(char::is_whitespace);
    let mark = |c: Option<char>| {
        c.is_some_and(|c| match c.is_ascii() {
            true => c.is_ascii_punctuation(),
            false => point(c) || symbols && !c.is_alphanumeric() && !c.is_whitespace(),
        })
    };
    let left = !space(after) && (!mark(after) || space(before) || mark(before));
    let right = !space(before) && (!mark(before) || space(after) || mark(after));
    match sign {
        b'_' => (
            left && (!right || mark(before)),
            right && (!left || mark(after)),
        ),
        _ => (left, right),
    }
}

/// How many bytes from `at` on are the same.
fn same(bytes: &[u8], at: usize, stop: usize) -> usize {
    bytes[at..stop]
        .iter()
        .take_while(|b| **b == bytes[at])
        .count()
}

/// The blanks at the start of a line: their bytes and their columns.
fn blanks(line: &str) -> (usize, usize) {
    let mut columns = 0;
    let mut length = 0;
    for b in line.bytes() {
        match b {
            b' ' => columns += 1,
            b'\t' => columns += 4 - columns % 4,
            _ => break,
        }
        length += 1;
    }
    (length, columns)
}

#[derive(PartialEq)]
enum Lead {
    Blank,
    Item,
    Heading,
}

/// The digits of `12. ` or `12) ` at the start of a text that a reader takes for the number of an item.
fn number(text: &str) -> Option<usize> {
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    let rest = text[digits..].strip_prefix(['.', ')'])?;
    let apart = rest.is_empty() || rest.starts_with([' ', '\t']);
    (apart && (1..10).contains(&digits)).then_some(digits)
}

/// Whether a mark stands in front of a line rather than inside it. A star with no blank behind it is
/// that of text in italics.
fn lead(mark: &str) -> Option<Lead> {
    if mark == "*" {
        return None;
    }
    let mark = mark.trim();
    if mark.bytes().all(|b| b == b'#') {
        return Some(match mark.is_empty() {
            true => Lead::Blank,
            false => Lead::Heading,
        });
    }
    let number = mark.strip_suffix(['.', ')']);
    let number = number.is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    let note = mark.starts_with("[^") && mark.ends_with("]:");
    (number || note || matches!(mark, "-" | "*" | "+" | ">")).then_some(Lead::Item)
}

/// `- 5 °C`: a minus. `- five items` is an item of a list, as its author typed it.
fn amount(rest: &str) -> bool {
    let rest = rest.trim_start_matches([' ', '\t']);
    let digits = rest.trim_start_matches(|c| "$€£¥.,(<>≤≥~≈".contains(c));
    digits.starts_with(|c: char| c.is_ascii_digit())
}

/// `| --- | :-: |` below a line makes a table of both.
fn columns_of_a_table(line: &str) -> bool {
    let line = line.strip_prefix('|').unwrap_or(line);
    let line = line.strip_suffix('|').unwrap_or(line);
    line.split('|').all(|cell| {
        let cell = cell.trim();
        let cell = cell.strip_prefix(':').unwrap_or(cell);
        let cell = cell.strip_suffix(':').unwrap_or(cell);
        !cell.is_empty() && cell.bytes().all(|b| b == b'-')
    })
}

/// Whether what follows `](` is an address with an optional title and the closing bracket.
fn target(rest: &str) -> bool {
    let blank = [' ', '\t', '\n'];
    let rest = rest.trim_start_matches(blank);
    let after = match rest.strip_prefix('<') {
        Some(inner) => match inner.find(['>', '<', '\n']) {
            Some(at) if inner[at..].starts_with('>') => &inner[at + 1..],
            _ => return false,
        },
        None => {
            let mut depth = 0;
            let mut end = rest.len();
            for (at, b) in rest.bytes().enumerate() {
                match b {
                    // Readers take no more than 32 of them.
                    b'(' if depth == 32 => return false,
                    b'(' => depth += 1,
                    b')' if depth == 0 => end = at,
                    b')' => depth -= 1,
                    b if b.is_ascii_whitespace() || b.is_ascii_control() => end = at,
                    _ if at > REACH => return true,
                    _ => {}
                }
                if end == at {
                    break;
                }
            }
            if depth != 0 {
                return false;
            }
            &rest[end..]
        }
    };
    let tail = after.trim_start_matches(blank);
    if tail.starts_with(')') {
        return true;
    }
    let close = match tail.chars().next() {
        Some('"') => '"',
        Some('\'') => '\'',
        Some('(') => ')',
        _ => return false,
    };
    // A long title is taken for one.
    tail.len() < after.len()
        && match tail[1..].bytes().take(REACH).position(|b| b == close as u8) {
            Some(at) => tail[at + 2..].trim_start_matches(blank).starts_with(')'),
            None => tail.len() > REACH,
        }
}

/// A line of Markdown in which only the words of its links are left: `see [the list](address)` says
/// `see the list`. A link without words keeps its address, which is all that it says.
pub fn unlinked(line: &str) -> Cow<'_, str> {
    if !line.contains("](") {
        return line.into();
    }
    let bytes = line.as_bytes();
    let (mut open, mut cuts) = (Vec::new(), Vec::new());
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'\\' => at += 1,
            b'[' => open.push(at),
            b']' => {
                if let Some(start) = open.pop()
                    && !line[start + 1..at].trim().is_empty()
                    && let Some(end) = line[at + 1..].strip_prefix('(').and_then(past)
                {
                    let picture = usize::from(start > 0 && bytes[start - 1] == b'!');
                    cuts.push(start - picture..start + 1);
                    cuts.push(at..at + 2 + end);
                    at += 1 + end;
                }
            }
            _ => {}
        }
        at += 1;
    }
    if cuts.is_empty() {
        return line.into();
    }
    // A picture in a link is closed before it.
    cuts.sort_unstable_by_key(|cut| cut.start);
    let mut out = String::with_capacity(line.len());
    let mut done = 0;
    for cut in cuts {
        out.push_str(&line[done..cut.start]);
        done = cut.end;
    }
    out.push_str(&line[done..]);
    out.into()
}

/// Where the closing bracket behind an address and its title ends. Words with blanks are no address,
/// and what holds another link is none either.
fn past(rest: &str) -> Option<usize> {
    let (mut depth, mut quote, mut blank, mut last) = (0, None, false, b' ');
    for (at, b) in rest.bytes().enumerate().take(2 * REACH) {
        let before = std::mem::replace(&mut last, b);
        match b {
            _ if quote.is_some() => quote = quote.filter(|quote| *quote != b),
            b'"' | b'\'' if blank => quote = Some(b),
            b'(' if before == b']' => return None,
            b'(' => depth += 1,
            b')' if depth == 0 => return Some(at + 1),
            b')' => depth -= 1,
            b' ' => blank = true,
            _ if blank => return None,
            _ => {}
        }
    }
    None
}

/// Whether what follows `[label]:` makes it the address of a label. A reader then shows none of it.
fn definition(rest: &str) -> bool {
    let rest = rest.trim_start_matches([' ', '\t', '\n']);
    let line = rest.split('\n').next().unwrap_or_default();
    let mut words = line.splitn(2, [' ', '\t']);
    let address = words.next().unwrap_or_default();
    let title = words.next().unwrap_or_default().trim_start();
    !address.is_empty() && (title.is_empty() || title.starts_with(['"', '\'', '(']))
}

/// Whether what follows `&` makes it a reference such as `&amp;`, `&#65;` or `&#x41;`.
fn reference(rest: &[u8]) -> bool {
    type Digit = fn(&u8) -> bool;
    let (rest, digit, least, most): (_, Digit, _, _) = match rest {
        [b'#', b'x' | b'X', rest @ ..] => (rest, u8::is_ascii_hexdigit, 1, 6),
        [b'#', rest @ ..] => (rest, u8::is_ascii_digit, 1, 7),
        // No name is shorter than `&lt;`.
        [first, ..] if first.is_ascii_alphabetic() => (rest, u8::is_ascii_alphanumeric, 2, 32),
        _ => return false,
    };
    let length = rest.iter().take(most + 1).take_while(|b| digit(b)).count();
    (least..=most).contains(&length) && rest.get(length) == Some(&b';')
}

/// Whether a reader takes `text`, which begins with `<`, for HTML or for an address.
fn tag(text: &str) -> bool {
    let bytes = &text.as_bytes()[..text.len().min(REACH)];
    let long = text.len() > REACH;
    let name = |from: usize| {
        let rest = bytes[from..].iter();
        from + rest
            .take_while(|b| b.is_ascii_alphanumeric() || **b == b'-')
            .count()
    };
    match bytes.get(1) {
        Some(b'!' | b'?') => {
            return text.starts_with("<!--")
                || text.starts_with("<?")
                || text.starts_with("<![CDATA[")
                || bytes.get(2).is_some_and(u8::is_ascii_alphabetic);
        }
        Some(b'/') => {
            let end = name(2);
            let rest = bytes[end..].iter().find(|b| !b.is_ascii_whitespace());
            return bytes.get(2).is_some_and(u8::is_ascii_alphabetic)
                && rest.is_none_or(|b| *b == b'>')
                && (rest.is_some() || long);
        }
        Some(b) if b.is_ascii_alphanumeric() => {}
        _ => return false,
    }
    // `<https://example.org>` and `<ada@example.org>`.
    let word = bytes[1..]
        .iter()
        .position(|b| b.is_ascii_whitespace() || matches!(b, b'<' | b'>'));
    if let Some(end) = word
        && bytes[end + 1] == b'>'
    {
        let word = &text[1..end + 1];
        let scheme = word.split_once(':').is_some_and(|(scheme, _)| {
            (2..33).contains(&scheme.len())
                && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
                && scheme
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'.' | b'-'))
        });
        let mail = word
            .split_once('@')
            .is_some_and(|(name, host)| !name.is_empty() && !host.is_empty());
        if scheme || mail {
            return true;
        }
    }
    if !bytes[1].is_ascii_alphabetic() {
        return false;
    }
    let mut at = name(1);
    loop {
        let blank = bytes[at..].iter().take_while(|b| b.is_ascii_whitespace());
        let blank = blank.count();
        at += blank;
        match bytes.get(at) {
            Some(b'>') => return true,
            Some(b'/') => return bytes.get(at + 1) == Some(&b'>'),
            None => return long,
            Some(b) if blank > 0 && (b.is_ascii_alphabetic() || matches!(b, b'_' | b':')) => {}
            _ => return false,
        }
        let rest = bytes[at..].iter();
        at += rest
            .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b':' | b'.' | b'-'))
            .count();
        // A value, in quotes or without.
        let rest = &bytes[at..];
        let gap = rest.iter().take_while(|b| b.is_ascii_whitespace()).count();
        if rest.get(gap) != Some(&b'=') {
            continue;
        }
        let value = &rest[gap + 1..];
        let lead = value.iter().take_while(|b| b.is_ascii_whitespace()).count();
        let value = &value[lead..];
        let length = match value.first() {
            Some(quote @ (b'"' | b'\'')) => match value[1..].iter().position(|b| b == quote) {
                Some(end) => end + 2,
                None => return long,
            },
            _ => value
                .iter()
                .take_while(|b| !b.is_ascii_whitespace() && !b"\"'=<>`".contains(b))
                .count(),
        };
        if length == 0 {
            return false;
        }
        at += gap + 1 + lead + length;
    }
}

/// Whether a line that begins so is HTML up to the next blank line, or up to its end tag, even where
/// the tag does not end.
fn block(line: &str) -> bool {
    const NAMES: [&str; 66] = [
        "address",
        "article",
        "aside",
        "base",
        "basefont",
        "blockquote",
        "body",
        "caption",
        "center",
        "col",
        "colgroup",
        "dd",
        "details",
        "dialog",
        "dir",
        "div",
        "dl",
        "dt",
        "fieldset",
        "figcaption",
        "figure",
        "footer",
        "form",
        "frame",
        "frameset",
        "h1",
        "h2",
        "h3",
        "h4",
        "h5",
        "h6",
        "head",
        "header",
        "hr",
        "html",
        "iframe",
        "legend",
        "li",
        "link",
        "main",
        "menu",
        "menuitem",
        "nav",
        "noframes",
        "ol",
        "optgroup",
        "option",
        "p",
        "param",
        "pre",
        "script",
        "search",
        "section",
        "style",
        "summary",
        "table",
        "tbody",
        "td",
        "textarea",
        "tfoot",
        "th",
        "thead",
        "title",
        "tr",
        "track",
        "ul",
    ];
    let name = line[1..].strip_prefix('/').unwrap_or(&line[1..]);
    let length = name.bytes().take_while(u8::is_ascii_alphanumeric).count();
    let (name, rest) = name.split_at(length);
    length > 0
        && (rest.is_empty() || rest.starts_with([' ', '\t', '>']) || rest.starts_with("/>"))
        && NAMES.iter().any(|known| known.eq_ignore_ascii_case(name))
}

/// A writer says which signs of a text are its own: they stand between these two. No text of a file
/// may hold them (Unicode calls them noncharacters). The four before them are those of [`scripts`].
const OPEN: char = '\u{fdd6}';
const CLOSE: char = '\u{fdd7}';

/// The tags of raised and lowered text, each with its sign in [`scripts`].
const TAGS: [(&str, &str); 4] = {
    let (raised, lowered) = (Script::Raised, Script::Lowered);
    [
        (raised.tags()[0], raised.marks()[0]),
        (raised.tags()[1], raised.marks()[1]),
        (lowered.tags()[0], lowered.marks()[0]),
        (lowered.tags()[1], lowered.marks()[1]),
    ]
};

/// Adds a mark of the writer to a text that [`Builder::prose`] or a field of a table row takes. No
/// mark reaches over the end of a line, so such a text can be taken apart into its lines.
///
/// The tags of raised and lowered text are written as the marks of [`scripts`], which know where such
/// text says something.
pub fn put(text: &mut String, mark: &str) {
    let script = mark.starts_with('<') || mark.as_bytes().first() == Some(&0xef);
    if let Some((_, sign)) = TAGS
        .iter()
        .filter(|_| script)
        .find(|(tag, sign)| [*tag, *sign].contains(&mark))
    {
        return text.push_str(sign);
    }
    let mut rest = mark;
    loop {
        let end = rest.bytes().position(|b| b == b'\n');
        let line = &rest[..end.unwrap_or(rest.len())];
        if !line.is_empty() {
            text.push(OPEN);
            text.push_str(line);
            text.push(CLOSE);
        }
        let Some(end) = end else {
            return;
        };
        text.push('\n');
        rest = &rest[end + 1..];
    }
}

/// A mark of the writer, as [`put`] adds it.
pub fn own(mark: &str) -> String {
    let mut text = String::with_capacity(mark.len() + 2 * OPEN.len_utf8());
    put(&mut text, mark);
    text
}

/// A text without the blanks at its ends, also those that are marks, such as the end of a line. The
/// blanks that a writer puts in front of the first line stay.
pub fn trim(text: &str) -> &str {
    let mut text = text.trim();
    let blank = |mark: &str| mark.bytes().all(|b| b == b' ');
    while let Some((words, mark)) = last(text)
        && blank(mark)
    {
        text = words.trim_end();
    }
    while let Some((mark, words)) = first(text)
        && blank(mark)
        && words.starts_with('\n')
    {
        text = words.trim_start();
    }
    text
}

/// Takes the end of a link to `address` away that stands right before `at`, so that the words behind it
/// belong to that link, if `more` says so of what stands before that end. Tells whether it did.
pub fn rejoin(text: &mut String, at: usize, address: &str, more: impl Fn(&str) -> bool) -> bool {
    let Some((words, mark)) = last(&text[..at]) else {
        return false;
    };
    let own = mark
        .strip_prefix("](")
        .and_then(|own| own.strip_suffix(')'));
    let same = own == Some(address) && more(words);
    if same {
        let place = words.len();
        text.replace_range(place..at, "");
    }
    same
}

/// The mark that a text ends with, and what stands before it.
fn last(text: &str) -> Option<(&str, &str)> {
    let [.., 0xef, 0xb7, sign @ 0x92..=0x97] = text.as_bytes() else {
        return None;
    };
    let words = &text[..text.len() - CLOSE.len_utf8()];
    match TAGS.get(usize::from(sign - 0x92)) {
        Some((tag, _)) => Some((words, tag)),
        None => words.rsplit_once(OPEN).filter(|_| text.ends_with(CLOSE)),
    }
}

/// The mark of the writer that a text begins with
pub fn leading(text: &str) -> Option<&str> {
    first(text).map(|(mark, _)| mark)
}

/// The mark that a text begins with, and what stands behind it.
fn first(text: &str) -> Option<(&str, &str)> {
    let [0xef, 0xb7, sign @ 0x92..=0x97, ..] = text.as_bytes() else {
        return None;
    };
    let words = &text[OPEN.len_utf8()..];
    match TAGS.get(usize::from(sign - 0x92)) {
        Some((tag, _)) => Some((tag, words)),
        None if *sign == 0x97 => None,
        None => {
            next(words.as_bytes(), 0).map(|end| (&words[..end], &words[end + CLOSE.len_utf8()..]))
        }
    }
}

/// An address as `](address)` can hold it, where a blank or a bracket would end it. In Markdown it is
/// [`guarded`].
pub fn address(url: &str) -> Cow<'_, str> {
    // Most have none of these. The control characters beyond ASCII begin with this byte.
    let looks = |b: u8| b <= b' ' || matches!(b, b'(' | b')' | b'<' | b'>' | 0x7f | 0xc2);
    if !url.bytes().any(looks) {
        return url.into();
    }
    let ends = |c: char| matches!(c, ' ' | '(' | ')' | '<' | '>') || c.is_control();
    let mut out = String::with_capacity(url.len() + 8);
    for c in url.chars() {
        match c {
            c if c.is_control() => {}
            c if ends(c) => out.push_str(&format!("%{:02X}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.into()
}

/// An address as it stands in Markdown. A reader takes a backslash before a sign, and a reference such
/// as `&amp;`, for what they are in a text, so both have a backslash.
pub fn guarded(address: &str) -> Cow<'_, str> {
    let mark = format!("{address})");
    let mut out = edited(&mark, guards(&mark).map(|at| (at, 0)));
    if out.len() == mark.len() {
        return address.into();
    }
    out.pop();
    out.into()
}

/// The signs in `](address)` that need a backslash.
fn guards(mark: &str) -> impl Iterator<Item = usize> + '_ {
    let bytes = mark.as_bytes();
    memchr::memchr2_iter(b'\\', b'&', bytes).filter(|at| match bytes[*at] {
        b'\\' => bytes.get(at + 1).is_some_and(u8::is_ascii_punctuation),
        _ => reference(&bytes[at + 1..]),
    })
}

/// Takes away the pairs of marks that hold nothing any more, after something between `before` and
/// `after` was cut out. Returns what is left of `after`.
pub fn close_up<'t>(before: &mut String, mut after: &'t str) -> &'t str {
    while let (Some((words, open)), Some((close, rest))) = (last(before), first(after))
        && match open {
            "*" | "**" | "***" | "~~" => open == close,
            "[" => close.starts_with("]("),
            _ => open
                .strip_prefix('<')
                .is_some_and(|tag| close.strip_prefix("</") == Some(tag)),
        }
    {
        let length = words.len();
        before.truncate(length);
        after = rest;
    }
    after
}

/// Whether a line begins with a mark of the writer that makes it more than a line of a paragraph: a
/// heading, an item of a list or a row of a table.
pub fn led(line: &str) -> bool {
    let mut rest = line;
    while let Some((mark, words)) = first(rest) {
        match lead(mark) {
            Some(Lead::Blank) => rest = words,
            None => return ["|", "<t", "</t"].iter().any(|row| mark.starts_with(row)),
            _ => return true,
        }
    }
    false
}

/// Whether a text has nothing but marks, such as those of a heading or of a list, and blanks.
pub fn bare(text: &str) -> bool {
    text.trim_matches(['#', '*', '-', ' ', '\n', OPEN, CLOSE])
        .is_empty()
}

/// The Markdown of a text with marks.
pub fn markdown(field: &str, place: Place) -> Cow<'_, str> {
    let (text, own) = parts(field);
    match escape(&text, &own, place) {
        Some(escaped) => escaped.into(),
        None => text,
    }
}

impl Builder {
    /// Adds a block of words from the file, if it has any. What [`own`] holds is Markdown. Any other
    /// sign is text, and gets a backslash where a reader of Markdown would take it for a mark.
    pub fn prose(
        &mut self,
        text: &str,
        kind: Kind,
        source: Source,
        level: Option<u8>,
    ) -> Result<()> {
        let text = trim(text);
        if text.is_empty() {
            return Ok(());
        }
        if !self.doc.content.is_empty() {
            self.append("\n\n")?;
        }
        let start = self.start_block()?;
        self.finish_prose(start, text, kind, source, level)
    }

    /// The same for a block that has begun.
    pub fn finish_prose(
        &mut self,
        start: usize,
        text: &str,
        kind: Kind,
        source: Source,
        level: Option<u8>,
    ) -> Result<()> {
        let (text, mut own) = parts(text);
        // An item without words is `-`, without the blank of its mark.
        let text = text.trim_end();
        own.retain(|mark| mark.start < text.len());
        if let Some(mark) = own.last_mut() {
            mark.end = mark.end.min(text.len());
        }
        let Some((markdown, plain)) = written(text, &own, Place::Lines) else {
            self.append(text)?;
            return self.finish_block(start, kind, source, level);
        };
        self.append(&markdown)?;
        self.finish_block(start, kind, source, level)?;
        self.doc.unescaped.insert(self.doc.blocks.len() - 1, plain);
        Ok(())
    }
}

/// Whether a text has such marks. Most have none, and this says so quickly: a number is too short.
pub fn marked(field: &str) -> bool {
    field.len() > 2 * OPEN.len_utf8() && next(field.as_bytes(), 0).is_some()
}

/// Where the next sign for a mark stands. All six differ in their last byte only: the first four are
/// those of [`TAGS`].
fn next(bytes: &[u8], mut at: usize) -> Option<usize> {
    loop {
        at += memchr::memchr(0xef, &bytes[at..])?;
        if matches!(bytes[at + 1..], [0xb7, 0x92..=0x97, ..]) {
            return Some(at);
        }
        at += 1;
    }
}

/// Whether raised or lowered text begins or ends at this sign.
fn script(bytes: &[u8], sign: usize) -> bool {
    bytes[sign + 2] < 0x96
}

/// A text with its marks as they are written, but for those of [`scripts`], which stay.
pub fn unmarked(field: &str) -> Cow<'_, str> {
    match marked(field) {
        true => field.replace([OPEN, CLOSE], "").into(),
        false => field.into(),
    }
}

/// The text where no tag can stand, such as the value of a cell: raised and lowered text has the form
/// of [`scripts::plain`], and of a link only its words are left.
pub fn words(field: &str) -> Cow<'_, str> {
    if !marked(field) {
        return scripts::plain(field);
    }
    let text = wordy(field);
    let text = unmarked(&text);
    scripts::plain(&text).into_owned().into()
}

/// A text without the marks of its links. What stands around the description of a picture stays.
pub fn wordy(field: &str) -> Cow<'_, str> {
    if !field.contains("](") {
        return field.into();
    }
    let bytes = field.as_bytes();
    let mut out = String::with_capacity(field.len());
    // Whether each mark that is open belongs to a link
    let mut open = Vec::new();
    let (mut done, mut at) = (0, 0);
    while let Some(sign) = next(bytes, at) {
        at = sign + OPEN.len_utf8();
        if script(bytes, sign) {
            continue;
        }
        let Some(end) = next(bytes, at) else {
            break;
        };
        let mark = &field[at..end];
        at = end + CLOSE.len_utf8();
        let link = match mark {
            "[" | "![" => {
                open.push(mark == "[");
                mark == "["
            }
            _ => mark.starts_with("](") && open.pop() == Some(true),
        };
        if link {
            out.push_str(&field[done..sign]);
            done = at;
        }
    }
    out.push_str(&field[done..]);
    out.into()
}

/// Only links whose opening and closing signs the writer marked.
/// A literal Markdown link, or an image, must remain plain text.
#[doc(hidden)]
pub fn cell_links(field: &str) -> impl Iterator<Item = (Range<usize>, &str, &str)> {
    let bytes = field.as_bytes();
    let mut at = 0;
    std::iter::from_fn(move || {
        let mut opened = None;
        while let Some(sign) = next(bytes, at) {
            at = sign + OPEN.len_utf8();
            if script(bytes, sign) {
                continue;
            }
            let end = next(bytes, at)?;
            let mark = &field[at..end];
            at = end + CLOSE.len_utf8();
            match mark {
                "[" => opened = Some((sign, at)),
                "![" => opened = None,
                _ => {
                    if let Some(url) = mark
                        .strip_prefix("](")
                        .and_then(|rest| rest.strip_suffix(')'))
                        && let Some((start, label)) = opened.take()
                    {
                        return Some((start..at, &field[label..sign], url));
                    }
                }
            }
        }
        None
    })
}

/// A text with its marks as they are written, and where they stand.
pub fn parts(field: &str) -> (Cow<'_, str>, Vec<Range<usize>>) {
    let mut sign = next(field.as_bytes(), 0);
    if sign.is_none() {
        return (field.into(), Vec::new());
    }
    while let Some(at) = sign.filter(|&at| !script(field.as_bytes(), at)) {
        sign = next(field.as_bytes(), at + OPEN.len_utf8());
    }
    let settled = sign.map(|_| scripts::settled(field));
    let field = settled.as_deref().unwrap_or(field);
    let mut text = String::with_capacity(field.len());
    let mut own = Vec::new();
    let mut from = None;
    let mut at = 0;
    while let Some(sign) = next(field.as_bytes(), at) {
        text.push_str(&field[at..sign]);
        at = sign + OPEN.len_utf8();
        if script(field.as_bytes(), sign) {
            let (tag, _) = TAGS[usize::from(field.as_bytes()[sign + 2] - 0x92)];
            own.push(text.len()..text.len() + tag.len());
            text.push_str(tag);
        } else if field[sign..at].starts_with(OPEN) {
            from = Some(text.len());
        } else if let Some(start) = from.take()
            && start < text.len()
        {
            own.push(start..text.len());
        }
    }
    text.push_str(&field[at..]);
    (text.into(), own)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str) -> String {
        escape(text, &[], Place::Lines).unwrap_or_else(|| text.to_owned())
    }

    fn inside(text: &str) -> String {
        escape(text, &[], Place::Inside).unwrap_or_else(|| text.to_owned())
    }

    #[test]
    fn a_sign_that_a_reader_would_take_for_a_mark_gets_a_backslash() {
        for (text, markdown) in [
            ("(15) = (12)*(13)*(14)", r"(15) = (12)\*(13)\*(14)"),
            ("2*3*4 = 24", r"2\*3\*4 = 24"),
            (
                "the *net* and the **gross** weight",
                r"the \*net\* and the \*\*gross\*\* weight",
            ),
            (
                "call _private_ and __init__",
                r"call \_private\_ and \_\_init\_\_",
            ),
            (
                "from ~~old~~ to new, 10~12 or 15~20",
                r"from \~\~old\~\~ to new, 10\~12 or 15\~20",
            ),
            ("press `Enter` now", r"press \`Enter\` now"),
            // A longer row with backslashes would close a single one before it.
            ("`yes', ``no'' or ``so''", r"\`yes', \`\`no'' or \`\`so''"),
            ("x `` y ` z `` w", r"x \`\` y \` z \`\` w"),
            ("``no'' or ``so'' 5`", r"\`\`no'' or \`\`so'' 5`"),
            ("see [a](b), ![c](d.png)", r"see \[a\](b), !\[c\](d.png)"),
            ("[1]: https://example.org", r"\[1\]: https://example.org"),
            ("the <draft> of <b>it</b>", r"the \<draft> of \<b>it\</b>"),
            (
                "<https://example.org/a> <ada@example.org>",
                r"\<https://example.org/a> \<ada@example.org>",
            ),
            ("typed as &amp; or &#65;", r"typed as \&amp; or \&#65;"),
            ("a<b and c>d", r"a\<b and c>d"),
            (r"\\server\share\*.txt", r"\\\server\share\\*.txt"),
            // The first of three stars has a partner, and the last has none.
            ("a*b*c*d", r"a\*b\*c*d"),
            // Two readers do not agree about signs such as `°`.
            ("20*°C*", r"20\*°C\*"),
            // Of two lines to fill in, the shorter one gets the backslashes.
            ("Phone: (____)_________", r"Phone: (\_\_\_\_)_________"),
            ("(____)_________ (____)", r"(\_\_\_\_)_________ (____)"),
            ("*****Note*** and ****", r"*****Note\*\*\* and ****"),
        ] {
            assert_eq!(lines(text), markdown);
            assert_eq!(inside(text), markdown);
            assert_eq!(crate::plain::unescape(markdown).unwrap(), text);
        }
    }

    #[test]
    fn an_address_ends_where_its_link_ends() {
        for (url, written) in [
            (
                "https://example.org/a_b?c=*&d=[2]#e",
                "https://example.org/a_b?c=*&d=[2]#e",
            ),
            ("https://example.org/a(1)", "https://example.org/a%281%29"),
            ("an old plan.docx", "an%20old%20plan.docx"),
            (
                "https://example.org/<id>\r\n",
                "https://example.org/%3Cid%3E",
            ),
            (r"\\server\plans\_old", r"\\server\plans\_old"),
            (
                "https://example.org/\u{85}Übersicht",
                "https://example.org/Übersicht",
            ),
        ] {
            assert_eq!(address(url), written);
        }
        // A backslash before a letter stays one for each reader.
        for (url, written) in [
            (r"\\server\plans\_old", r"\\\server\plans\\_old"),
            (r"C:\plans\", r"C:\plans\\"),
            (
                "https://example.org/?a=1&copy=2",
                "https://example.org/?a=1&copy=2",
            ),
            (
                "https://example.org/?a&amp;b",
                r"https://example.org/?a\&amp;b",
            ),
        ] {
            assert_eq!(guarded(url), written);
            assert_eq!(
                marks(&format!("{{[}}x{{]({url})}}")),
                format!("[x]({written})")
            );
        }
    }

    #[test]
    fn a_sign_that_means_itself_stays_as_it_is() {
        for text in [
            "snake_case_name and x_1",
            "a * b * c = d",
            "* p < 0.05, ** p < 0.01"[2..].trim(),
            "*p < 0.05 and **p < 0.01",
            "4* hotel and 5* hotel",
            "R&D, AT&T, a&b;c, ?a=1&copy=2",
            "5` or ``no''",
            "a<b, c>d, <5 mg>, x <- y",
            "see [1], [2, 3] and f[0] (x)",
            "[1]: see the note below",
            r"C:\temp\new and \alpha",
            "one ` tick",
            "~5 kg and ~6 kg",
            "#5 and #hashtag",
            "12. May 1986",
            "- five items",
            "-5 °C",
            "https://example.org/a_b_c?x=1&y=2",
            "___init and ____ blank ____",
        ] {
            assert_eq!(lines(text), text);
        }
    }

    #[test]
    fn the_first_signs_of_a_line_get_a_backslash_where_they_would_change_the_line() {
        for (text, markdown) in [
            ("# 5", r"\# 5"),
            ("## of units", r"\## of units"),
            ("> 65 years", r"\> 65 years"),
            ("+ 3 pieces", r"\+ 3 pieces"),
            ("- 5 °C", r"\- 5 °C"),
            ("- $5", r"\- $5"),
            ("* Without tax", r"\* Without tax"),
            ("-", r"\-"),
            ("-----", r"\-----"),
            ("_____ _____", r"\_____ _____"),
            ("***", r"\***"),
            ("1986. A year", r"1986\. A year"),
            // No item begins with a number, so this is a date. The text of an item begins like a line.
            ("4. 5. 2024 in Bonn", r"4\. 5. 2024 in Bonn"),
            ("1) ________", r"1) \________"),
            ("2. # of units", r"2. \# of units"),
            ("- > 65 years", r"- \> 65 years"),
            ("- - x", r"- \- x"),
            ("- - - cut here - - -", r"\- - - cut here - - -"),
            ("3.      a figure", "3. a figure"),
            ("Total\n=====", "Total\n\\====="),
            ("Total\n---", "Total\n\\---"),
            ("a | b\n--- | ---", "a | b\n\\--- | ---"),
            ("```\ntext", "\\`\\`\\`\ntext"),
            ("5` or\n```\ntext", "5\\` or\n\\`\\`\\`\ntext"),
            ("~~~ text", r"\~\~\~ text"),
            ("<table", r"\<table"),
            ("    far in", "far in"),
            ("one\n    far in", "one\n    far in"),
            ("one\n\n    far in", "one\n\nfar in"),
            ("    вдали", "вдали"),
        ] {
            assert_eq!(lines(text), markdown);
        }
        // None of them is at the start of a line in a cell.
        for text in ["# 5", "- 5 °C", "-----", "1986. A year", "<table"] {
            assert_eq!(inside(text), text);
        }
        for text in ["=====", "+3", "-5", "#5", ">", "1. one\n2. two"] {
            assert_eq!(lines(text), if text == ">" { r"\>" } else { text });
        }
    }

    #[test]
    fn the_first_look_at_a_line_misses_nothing() {
        let signs: Vec<char> = "#>-+=|: \t\n1.)a\u{a0}".chars().collect();
        for n in 0..signs.len().pow(4) {
            let digits = (0..4).map(|at| n / signs.len().pow(at) % signs.len());
            let short: String = digits.map(|digit| signs[digit]).collect();
            for before in ["", "a\n", "- ", "12"] {
                let text = format!("{before}{short}");
                let mut page = Page {
                    text: &text,
                    own: &[],
                    first: text.len(),
                    edits: Vec::new(),
                    fences: Vec::new(),
                };
                page.lines();
                page.edits.sort_unstable();
                page.edits.dedup();
                assert_eq!(edits(&text, &[], Place::Lines), page.edits, "{text:?}");
            }
        }
    }

    /// Text between `{` and `}` is a mark of the writer.
    fn marks(text: &str) -> String {
        let field: String = text
            .split_inclusive(['{', '}'])
            .map(|part| part.replace('{', "\u{fdd6}").replace('}', "\u{fdd7}"))
            .collect();
        let (text, own) = parts(&field);
        escape(&text, &own, Place::Lines).unwrap_or_else(|| text.into_owned())
    }

    #[test]
    fn marks_of_the_writer_stay_and_pair_with_each_other() {
        for (text, markdown) in [
            ("{**}net{**} weight", "**net** weight"),
            ("{**}4* hotel{**}", r"**4\* hotel**"),
            ("{**}4 * 3{**} and 5* hotel", "**4 * 3** and 5* hotel"),
            ("{**}Note*{**}", r"**Note\***"),
            ("{*}a *b c{*}", r"*a \*b c*"),
            ("{**}a_b{**} _c_", r"**a_b** \_c\_"),
            ("{***}a{**} b{*} c", "***a** b* c"),
            (
                "{[}see [1]{](https://example.org/a_b)}",
                r"[see \[1\]](https://example.org/a_b)",
            ),
            ("{`a*b`} c*d*", r"`a*b` c\*d\*"),
            ("one ` and {`a`}", r"one \` and `a`"),
            ("~{~~}~~x{~~}", r"\~~~\~\~x~~"),
            ("{~~}~x{~~} y", r"~~\~x~~ y"),
            ("one ` and {`` a`b ``}", r"one \` and `` a`b ``"),
            ("{- }5 °C", "- 5 °C"),
            ("{- }    {**}one{**}", "- **one**"),
            ("{    keep}", "    keep"),
            ("    {**}trim{**}", "**trim**"),
            ("{- }- 5 °C", r"- \- 5 °C"),
            ("{## }C #", r"## C \#"),
            ("{## }# 5", "## # 5"),
            ("{3. }1986. A year", r"3. 1986\. A year"),
            ("{- }a*b\n{- }c*d", "- a*b\n- c*d"),
            (r"C:\{**}x{**}", r"C:\\**x**"),
            (
                "{[^1]: }# 5 of [2]\n\n{    }# 6",
                "[^1]: \\# 5 of [2]\n\n    \\# 6",
            ),
            ("{- }one{  \n  }# 5", "- one  \n  \\# 5"),
            ("see {[^1]} and [^2]", r"see [^1] and \[^2\]"),
            ("{}§ 5 *a*", r"§ 5 \*a\*"),
            // An item of a list would end the marked text that goes on in the next line.
            ("{**}one{  }\n1. two{**}", "**one  \n1\\. two**"),
            ("{*}one{  }\n- two{*}", "*one  \n\\- two*"),
            ("{[}one{  }\n1) two{](x)}", "[one  \n1\\) two](x)"),
            ("{**}one{**}{  }\n1. two", "**one**  \n1. two"),
            // The star that opens a line in italics is not the mark of an item.
            ("{*}Price*: net{*}", r"*Price\*: net*"),
            ("{*}Lee*, Day* and Fox{*}", r"*Lee\*, Day\* and Fox*"),
            ("{- }{*}Rate 5*, 6** a day{*}", r"- *Rate 5\*, 6\*\* a day*"),
            ("{* }5*, {*}6*, 7{*}", r"* 5*, *6\*, 7*"),
        ] {
            assert_eq!(marks(text), markdown);
        }
    }

    #[test]
    fn a_mark_can_reach_over_the_end_of_its_line() {
        // The blanks that break a line, with its end, behind the sign of an item without words.
        for (text, own, markdown) in [
            ("-   \n*a* b", vec![0..2, 2..5], "-   \n\\*a\\* b"),
            (
                "- one\n-   \n# 5",
                vec![0..2, 6..8, 8..11],
                "- one\n-   \n\\# 5",
            ),
            ("#   \n*a* b", vec![0..2, 2..5], "#   \n\\*a\\* b"),
            (
                "- *a*\n-   \n",
                vec![0..2, 6..8, 8..11],
                "- \\*a\\*\n-   \n",
            ),
        ] {
            assert_eq!(escape(text, &own, Place::Lines).as_deref(), Some(markdown));
        }
    }

    #[test]
    fn a_link_leaves_its_words() {
        let link = |mark: &str, words: &str| own(mark) + words + &own("](https://example.org/a)");
        for (field, plain) in [
            (format!("see {}.", link("[", "the list")), "see the list."),
            (
                link("[", &link("![", "plan")),
                "![plan](https://example.org/a)",
            ),
            (link("[", &(own("**") + "b" + &own("**"))), "**b**"),
            ("typed [a](b)".into(), "typed [a](b)"),
        ] {
            assert_eq!(words(&field), plain);
        }
        for (line, bare) in [
            (
                "| a [b](c) d | [e [1]](f?g=(h) \"i j\") |",
                "| a b d | e [1] |",
            ),
            ("[![plan](a.png)](b.html)", "plan"),
            (r"\[a](b) [c\]](d) `[e](f)`", r"\[a](b) c\] `e`"),
            ("[](a) [ ](b) [c](d e) [f](g", "[](a) [ ](b) [c](d e) [f](g"),
            ("[a](b[c](d)", "[a](bc"),
        ] {
            assert_eq!(unlinked(line), bare, "{line}");
        }
        let many = "[a](".repeat(50_000);
        assert_eq!(unlinked(&many), many);
    }

    #[test]
    fn a_search_gets_the_words_of_the_file_and_code_keeps_its_backslashes() {
        let mut out = Builder::new(
            std::path::Path::new("a.txt"),
            crate::Format::Txt,
            b"",
            crate::Limits::default(),
        )
        .unwrap();
        let code = "~~~\n\\*\n~~~";
        let below = |title: &str| format!("{title}\n\n{code}");
        for (text, markdown, plain) in [
            (
                own("**") + "net*" + &own("**"),
                r"**net\***".into(),
                Some(r"**net\***".into()),
            ),
            (
                own("**") + "a*b*" + &own("**") + " _c_",
                r"**a*b\*** \_c\_".into(),
                Some(r"**a*b\*** _c_".into()),
            ),
            (
                "# 5\n\n".to_owned() + &own(code),
                below(r"\# 5"),
                Some(below("# 5")),
            ),
            ("5 * 3".to_owned(), "5 * 3".into(), None),
            // The writer of a formula has signs that no reader knows, so they are text.
            (
                "_a x_{2}".into(),
                r"\_a x\_{2}".into(),
                Some("_a x_{2}".into()),
            ),
            (
                "CO".to_owned() + &own("<sub>") + "2" + &own("</sub>") + " <x>",
                r"CO<sub>2</sub> \<x>".into(),
                Some("CO<sub>2</sub> <x>".into()),
            ),
            // What is raised by custom has no mark.
            (
                "the 7".to_owned() + &own("<sup>") + "th" + &own("</sup>") + " <x>",
                r"the 7th \<x>".into(),
                Some("the 7th <x>".into()),
            ),
        ] {
            out.prose(&text, Kind::Text, Source::Document, None)
                .unwrap();
            let last = out.doc.blocks.len() - 1;
            assert_eq!(out.doc.block_text(&out.doc.blocks[last]), Some(&*markdown));
            assert_eq!(out.doc.unescaped.get(&last), plain.as_ref());
        }
    }

    #[test]
    fn blanks_at_the_ends_go_with_the_marks_that_hold_only_blanks() {
        let text = own("  \n") + " one" + &own("  \n") + "two " + &own("  \n");
        assert_eq!(markdown(trim(&text), Place::Lines), "one  \ntwo");
        assert_eq!(trim(&own("  \n")), "");
        assert_eq!(trim(&own("    - ")), own("    - "));
    }

    #[test]
    fn a_file_cannot_make_it_slow() {
        for part in [
            "*a ", "a* ", "*a*b", "_a *b ", "[", "](", "[a](", "<a ", "<a b=\"", "&a", "`a ``b ",
            "\\*", "~a",
        ] {
            let text = part.repeat(50_000);
            let escaped = escape(&text, &[], Place::Inside);
            assert!(escaped.is_none_or(|e| e.len() <= 2 * text.len()));
        }
    }
}
