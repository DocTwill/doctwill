//! Formulas of a PDF as LaTeX.
//!
//! The text of a page is read as if it had no formulas. Then the signs of each
//! formula are looked up in the finished text, between the words before and
//! after it, and only they are written again. A formula whose signs do not
//! stand together there stays the text that it was. So no formula can move a
//! word, a heading or a table, and none can bring back what the page hides.
use std::collections::{BTreeMap, HashMap};
use std::ops::Range;

use doctwill_core::{Block, Document, Kind, Math, Source, plain::unescape};
use doctwill_pdf::formulas::{Formula, Part};
use serde_json::{Value, json};
use unicode_normalization::{UnicodeNormalization, char::canonical_combining_class};

/// So many signs in a row show the place, if they stand once on the page and
/// once in its text.
const SEED: usize = 8;
/// Signs that one of the two may have more, such as the hyphen of a torn word,
/// and the signs that have to be the same after them.
const SKIP: usize = 3;
const AGREE: usize = 5;
/// The letters after a formula that show where the text goes on, if the formula
/// is not there as a whole, and how many signs more than its own are passed.
const LEAST: usize = 3;
const MORE: usize = 12;
/// Signs of a formula in other places: how far away, and in how many.
const REACH: usize = 300;
const MANY: usize = 24;
/// How often the place of one formula is tried.
const TRIES: u8 = 4;

/// What the pages show, by their number.
#[derive(Default)]
pub struct Formulas(BTreeMap<usize, Vec<Part>>);

impl Formulas {
    pub fn read(&mut self, page: usize, parts: Vec<Part>) {
        if !parts.is_empty() {
            self.0.insert(page, parts);
        }
    }

    /// Write the formulas into the text.
    pub fn finish(self, doc: &mut Document, math: Math, limit: usize) {
        if self.0.is_empty() || math == Math::Text {
            return;
        }
        let mut changes = Vec::new();
        let (mut seen, mut from) = (0, 0);
        let forms = forms(doc);
        while from < doc.blocks.len() {
            let page = page_of(&doc.blocks[from]);
            let same = doc.blocks[from..]
                .iter()
                .take_while(|block| page_of(block) == page);
            let blocks = from..from + same.count();
            from = blocks.end;
            let Some(parts) = page.and_then(|page| self.0.get(&page)) else {
                continue;
            };
            let shown = Shown::read(doc, blocks, &forms);
            let wanted = Wanted::read(parts);
            seen += wanted
                .groups
                .iter()
                .filter(|group| group.formula.is_some())
                .count();
            let good = Formula::is_sure;
            for piece in wanted.pieces(&shown.signs, good) {
                match piece {
                    Piece::Formula(place, formula) => {
                        changes.extend(shown.change(doc, place, &[Out::Formula(formula)]))
                    }
                    Piece::Several(places) => {
                        let found = places
                            .iter()
                            .map(|(place, out)| shown.change(doc, place.clone(), out));
                        // All of them or none: a sign must not be there twice.
                        changes.extend(found.collect::<Option<Vec<_>>>().into_iter().flatten());
                    }
                }
            }
        }
        changes.sort_by_key(|change: &Change| (change.first, change.start));
        let written = write(doc, changes, &forms, limit);
        if written > 0 {
            let found = json!({"latex": written, "text": seen.saturating_sub(written)});
            doc.metadata.fields.insert("math".to_owned(), found);
        }
    }
}

/// How the text of a block is written.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Form {
    /// Words, and formulas between them.
    Words,
    /// Rows of a table between bars.
    Bars,
    /// Rows of a table in HTML, code, the sign of a picture, and what a recognizer has read.
    Own,
}

fn forms(doc: &Document) -> Vec<Form> {
    let mut tables = doc
        .tables
        .iter()
        .map(|table| table.start_block..table.end_block)
        .peekable();
    let (mut fenced, mut page) = (false, None);
    let form = |(at, block): (usize, &Block)| {
        let text = doc.content.get(block.start..block.end).unwrap_or_default();
        // Code that never ends goes no further than its page.
        let here = page_of(block);
        let open = fenced && page == here;
        page = here;
        let code = open || text.starts_with("```");
        fenced = code && !(text.ends_with("```") && (open || text.len() > 6));
        while tables.next_if(|table| table.end <= at).is_some() {}
        let rows = matches!(block.kind, Kind::Table | Kind::TableHeader | Kind::TableRow);
        let rows =
            rows || text.starts_with('|') || tables.peek().is_some_and(|table| table.start <= at);
        match block.kind {
            _ if code || block.reading.is_some() => Form::Own,
            _ if rows && text.trim_start().starts_with('<') => Form::Own,
            _ if rows => Form::Bars,
            Kind::Text | Kind::Heading | Kind::Caption => Form::Words,
            _ => Form::Own,
        }
    };
    doc.blocks.iter().enumerate().map(form).collect()
}

fn page_of(block: &Block) -> Option<usize> {
    match block.source {
        Source::Page { page } => Some(page),
        _ => None,
    }
}

/// The signs that a character stands for, and whether each of them counts. Those
/// do not that one of the two may have in another place or in another form:
/// accents, stars, and the pieces of a large bracket.
fn fold(letter: char, mut sign: impl FnMut(char, bool)) {
    // An accent without its letter, or a piece of a large sign.
    if is_mark(letter) {
        sign(letter, false);
        return;
    }
    if letter.is_ascii() {
        if letter.is_ascii_graphic() {
            sign(letter, !matches!(letter, '^' | '`' | '~' | '*'));
        }
        return;
    }
    for letter in std::iter::once(letter).nfkd() {
        let same = match letter {
            '\u{2010}'..='\u{2015}' | '\u{2212}' => '-',
            '\u{2044}' | '\u{2215}' => '/',
            '\u{2217}' => '*',
            '\u{223c}' => '~',
            '\u{2032}' | '\u{2018}' | '\u{2019}' => '\'',
            '\u{131}' => 'i',
            '\u{237}' => 'j',
            '\u{2206}' => '\u{394}',
            '\u{2211}' => '\u{3a3}',
            '\u{220f}' => '\u{3a0}',
            '\u{ad}' => continue,
            _ if letter.is_whitespace() || letter.is_control() || is_mark(letter) => continue,
            _ => letter,
        };
        let soft = matches!(same, '*' | '~' | '\u{2c6}' | '\u{2c7}' | '\u{239b}'..='\u{23ad}' | '\u{e000}'..='\u{f8ff}');
        sign(same, !soft);
    }
}

/// One sign of the finished text and the bytes of its block that show it.
/// Between two blocks that do not follow each other stands one of its own.
#[derive(Clone, Copy)]
struct Sign {
    letter: char,
    block: usize,
    start: usize,
    end: usize,
}

const END: char = '\0';

/// A tag in the text of a block.
struct Tag {
    place: Range<usize>,
    kind: Mark,
    /// How many marks with one star and with two there are up to this one.
    stars: [usize; 2],
}

impl Tag {
    fn new(place: Range<usize>, kind: Mark) -> Self {
        Self {
            place,
            kind,
            stars: [0; 2],
        }
    }
}

/// Whether an emphasis with one star, and one with two, is open here.
fn open(marks: &[Tag], to: usize) -> [bool; 2] {
    let count = marks.partition_point(|mark| mark.place.end <= to);
    let stars = count
        .checked_sub(1)
        .map_or([0; 2], |last| marks[last].stars);
    stars.map(|count| count % 2 == 1)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mark {
    Opens(char),
    Closes(char),
    /// Two stars and one, where an emphasis begins or ends.
    Bold,
    Star,
    /// The brackets and the address of a link.
    Link,
    /// Code within a line, as a whole.
    Code,
}

/// The text of a page as signs.
struct Shown {
    signs: Vec<Sign>,
    /// The signs that do not count, each with the number of the others before it.
    soft: Vec<(usize, Sign)>,
    /// The marks of each block, by its number.
    marks: BTreeMap<usize, Vec<Tag>>,
}

impl Shown {
    fn read(doc: &Document, blocks: Range<usize>, forms: &[Form]) -> Self {
        let mut shown = Self {
            signs: Vec::new(),
            soft: Vec::new(),
            marks: BTreeMap::new(),
        };
        for at in blocks {
            if forms[at] != Form::Words {
                shown.end(at);
                continue;
            }
            let block = &doc.blocks[at];
            let marks = shown.block(
                at,
                doc.content.get(block.start..block.end).unwrap_or_default(),
            );
            shown.marks.insert(at, marks);
        }
        shown
    }

    fn end(&mut self, block: usize) {
        self.signs.push(Sign {
            letter: END,
            block,
            start: 0,
            end: 0,
        });
    }

    fn block(&mut self, block: usize, text: &str) -> Vec<Tag> {
        let mut marks = links(text);
        let mut addresses = marks
            .iter()
            .map(|mark| mark.place.clone())
            .collect::<Vec<_>>()
            .into_iter()
            .peekable();
        let mut codes = code(text).into_iter().peekable();
        let mut at = lead(text);
        while let Some(letter) = text[at..].chars().next() {
            while codes.next_if(|code| code.start < at).is_some() {}
            if let Some(code) = codes.next_if(|code| code.start == at) {
                // Its letters show where the text goes on, but no formula stands there.
                for (place, letter) in text[code.clone()]
                    .char_indices()
                    .filter(|(_, letter)| *letter != '`')
                {
                    let start = at + place;
                    let end = start + letter.len_utf8();
                    fold(letter, |letter, _| {
                        self.signs.push(Sign {
                            letter,
                            block,
                            start,
                            end,
                        })
                    });
                }
                at = code.end;
                marks.push(Tag::new(code, Mark::Code));
                continue;
            }
            while addresses.next_if(|link| link.end <= at).is_some() {}
            if let Some(link) = addresses.peek().filter(|link| link.start <= at) {
                at = link.end;
                continue;
            }
            let rest = &text[at..];
            let mut end = at + letter.len_utf8();
            let mut shown = letter;
            match letter {
                '\\' if rest[1..].starts_with(|next: char| next.is_ascii_punctuation()) => {
                    end += 1;
                    shown = char::from(rest.as_bytes()[1]);
                }
                // A star between two blanks is one that the page shows, as is one with a
                // backslash.
                '*' if !(blank(text[..at].chars().next_back())
                    && blank(rest[1..].chars().next())) =>
                {
                    let two = rest.starts_with("**");
                    let place = at..at + 1 + usize::from(two);
                    at = place.end;
                    marks.push(Tag::new(place, if two { Mark::Bold } else { Mark::Star }));
                    continue;
                }
                '<' => {
                    if let Some((length, kind)) = tag(rest) {
                        marks.extend(kind.map(|kind| Tag::new(at..at + length, kind)));
                        at += length;
                        continue;
                    }
                }
                '&' => {
                    let known = [("&lt;", '<'), ("&gt;", '>'), ("&amp;", '&')];
                    if let Some((name, sign)) =
                        known.into_iter().find(|(name, _)| rest.starts_with(name))
                    {
                        end = at + name.len();
                        shown = sign;
                    }
                }
                _ => {}
            }
            end += accents(&text[end..]);
            fold(shown, |letter, counts| {
                let sign = Sign {
                    letter,
                    block,
                    start: at,
                    end,
                };
                match counts {
                    true => self.signs.push(sign),
                    false => self.soft.push((self.signs.len(), sign)),
                }
            });
            at = end;
        }
        marks.sort_by_key(|mark| mark.place.start);
        let mut stars = [0; 2];
        for mark in &mut marks {
            stars[0] += usize::from(mark.kind == Mark::Star);
            stars[1] += usize::from(mark.kind == Mark::Bold);
            mark.stars = stars;
        }
        marks
    }

    /// What a formula in this place of the signs changes, if it can.
    fn change(&self, doc: &Document, place: Range<usize>, out: &[Out]) -> Option<Change> {
        let formulas = || {
            out.iter().filter_map(|out| match out {
                Out::Formula(formula) => Some(*formula),
                Out::Letter(_) => None,
            })
        };
        let display = formulas().any(|formula| formula.display);
        let (mut first, mut last) = match place.is_empty() {
            false => (self.signs[place.start], self.signs[place.end - 1]),
            // Between two signs, right after the first one.
            true => {
                let before = self.signs[place.start.checked_sub(1)?];
                let here = Sign {
                    start: before.end,
                    ..before
                };
                (here, here)
            }
        };
        // Accents and stars at the ends come along, if the formula has them.
        let mut missing: HashMap<char, usize> = HashMap::new();
        for letter in formulas().flat_map(|formula| formula.signs.chars()) {
            fold(letter, |sign, counts| {
                *missing.entry(sign).or_default() += usize::from(!counts)
            });
        }
        let from = self.soft.partition_point(|(at, _)| *at <= place.start);
        let to = self.soft.partition_point(|(at, _)| *at < place.end);
        let mut take = |sign: &Sign| {
            let left = missing.get_mut(&sign.letter).filter(|left| **left > 0);
            left.map(|left| *left -= 1).is_some()
        };
        for (_, sign) in &self.soft[from..to.max(from)] {
            take(sign);
        }
        let before = self.soft[..from]
            .iter()
            .rev()
            .take_while(|(at, _)| *at == place.start);
        for (_, sign) in before {
            if sign.block != first.block || !take(sign) {
                break;
            }
            first = *sign;
        }
        let after = self.soft[to.max(from)..]
            .iter()
            .take_while(|(at, _)| *at == place.end);
        for (_, sign) in after {
            if sign.block != last.block || !take(sign) {
                break;
            }
            last = *sign;
        }
        let one = first.block == last.block;
        if !one && !display && !out.is_empty() {
            return None;
        }
        let text = |at: usize| &doc.content[doc.blocks[at].start..doc.blocks[at].end];
        let (head, tail) = (text(first.block), text(last.block));
        // The place must begin and end between two characters.
        let before = place.start.checked_sub(1).map(|at| self.signs[at]);
        let after = self.signs.get(place.end);
        if before.is_some_and(|sign| sign.block == first.block && sign.end > first.start)
            || after.is_some_and(|sign| sign.block == last.block && sign.start < last.end)
        {
            return None;
        }
        let none = Vec::new();
        let marks = |at: usize| self.marks.get(&at).unwrap_or(&none);
        let (start, end) = match one {
            true => balanced(marks(first.block), first.start, last.end)?,
            false => {
                let (start, _) = balanced(marks(first.block), first.start, head.len())?;
                let (_, end) = balanced(marks(last.block), lead(tail).min(last.end), last.end)?;
                (start, end)
            }
        };
        if !one {
            let titles = (first.block..=last.block).any(|at| {
                let whole = at != first.block || start <= lead(head);
                let whole = whole && (at != last.block || end == tail.trim_end().len());
                doc.blocks[at].kind == Kind::Heading && !whole
            });
            if titles {
                return None;
            }
        }
        // An accent over a letter with a script stands behind the script.
        let end = end + accents(&tail[end..]);
        let next = tail[end..].chars().next();
        // The signs of a formula stand in another order than its LaTeX.
        let shown = match out {
            [Out::Formula(formula)] => formula.latex.as_str(),
            _ => "",
        };
        let (a, b) = (shown.chars().next(), shown.chars().next_back());
        let sides = |a: char, b: char| torn((&head[..start], a, b, &tail[end..]));
        let cut = || {
            sides(first.letter, last.letter)
                || sides(a.unwrap_or(first.letter), b.unwrap_or(last.letter))
        };
        if !display && !out.is_empty() && cut() {
            return None;
        }
        // What goes without a formula in its place stands alone between blanks.
        if out.is_empty() && !(blank(next) && blank(head[..start].chars().next_back())) {
            return None;
        }
        let mut change = Change {
            first: first.block,
            last: last.block,
            start,
            end,
            before: String::new(),
            after: String::new(),
            out: out.iter().map(Out::written).collect(),
        };
        let (lefts, rights) = (
            open(marks(first.block), start),
            open(marks(last.block), end),
        );
        // An emphasis with nothing but formulas in it goes.
        let stars = head[..start]
            .bytes()
            .rev()
            .take_while(|byte| *byte == b'*')
            .count();
        let from = start - stars;
        let to = end + tail[end..].bytes().take_while(|byte| *byte == b'*').count();
        if (from < start || to > end)
            && open(marks(first.block), from) == open(marks(last.block), to)
        {
            (change.start, change.end) = (from, to);
            return Some(change);
        }
        for (at, stars) in ["*", "**"].into_iter().enumerate() {
            let (left, right) = (lefts[at], rights[at]);
            if one && left == right {
                continue;
            }
            // An emphasis that ends in the formula ends before it, and one that
            // begins there begins after it.
            if left {
                let words = head[..change.start].trim_end();
                let blank = head[words.len()..change.start].to_owned();
                match words.strip_suffix(stars) {
                    Some(rest) => change.start = rest.len(),
                    None => {
                        change.start = words.len();
                        change.before.push_str(stars);
                    }
                }
                change.before.push_str(&blank);
            }
            if right {
                let words = tail[change.end..].trim_start();
                let blank = tail[change.end..tail.len() - words.len()].to_owned();
                change.end = tail.len() - words.len();
                let stars = match words.starts_with(stars) {
                    true => {
                        change.end += stars.len();
                        ""
                    }
                    false => stars,
                };
                change.after = format!("{blank}{stars}{}", change.after.trim_start());
            }
        }
        Some(change)
    }
}

/// Whether a formula would cut a number or a word in two. What matters is the text before it, its
/// first and its last sign, and the text behind it. An ending such as that of "$n$th" is no part of it.
fn torn((before, first, last, after): (&str, char, char, &str)) -> bool {
    let digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
    let point = |c: Option<char>| matches!(c, Some('.' | ','));
    let mut left = before.chars().rev();
    let mut right = after.chars();
    let (a, b) = (left.next(), left.next());
    let (c, d) = (right.next(), right.next());
    let number = digit(Some(first)) && (digit(a) || point(a) && digit(b));
    if number || digit(c) || digit(Some(last)) && point(c) && digit(d) {
        return true;
    }
    let letters = after.len()
        - after
            .trim_start_matches(|c: char| c.is_ascii_alphabetic())
            .len();
    let ending = ["", "s", "th", "st", "nd", "rd"].contains(&&after[..letters]);
    a.is_some_and(|a| a.is_ascii_alphabetic()) && first.is_ascii_alphabetic()
        || last.is_ascii_alphabetic() && !ending
}

/// What is written in the place of some signs.
#[derive(Clone, Copy)]
enum Out<'p> {
    Formula(&'p Formula),
    /// A sign between two formulas.
    Letter(char),
}

impl Out<'_> {
    fn written(&self) -> Written {
        match self {
            Self::Letter(letter) => Written::Text(letter.to_string()),
            Self::Formula(formula) if formula.display => Written::Display(match &formula.number {
                Some(number) => format!("{} \\tag{{{number}}}", in_markdown(&formula.latex)),
                None => in_markdown(&formula.latex),
            }),
            Self::Formula(formula) => Written::Inline(in_markdown(&formula.latex)),
        }
    }
}

/// LaTeX with words for the commands that a reader of Markdown would take for
/// its own signs: "\{" is a brace to it, "*" an emphasis, and "<b" a tag. All
/// that comes out can be drawn by KaTeX and by MathJax. To KaTeX "@" is a letter.
fn in_markdown(latex: &str) -> String {
    const WORDS: [(&str, &str); 7] = [
        ("[\\![", "⟦"),
        ("]\\!]", "⟧"),
        ("\\\\", "\\\\"),
        ("\\{", "\\lbrace"),
        ("\\}", "\\rbrace"),
        ("\\|", "\\Vert"),
        ("*", "\\ast"),
    ];
    let mut out = String::with_capacity(latex.len() + 8);
    let mut rest = latex;
    while let Some(next) = rest.chars().next() {
        let word = WORDS.iter().find(|(sign, _)| rest.starts_with(sign));
        // The star of a command, as in "\operatorname*", is a part of its name.
        let name = next == '*' && out.ends_with("\\operatorname");
        match word.filter(|_| !name) {
            Some((sign, word)) => {
                out.push_str(word);
                rest = &rest[sign.len()..];
                let ends = word.ends_with(|c: char| c.is_ascii_alphabetic());
                if ends && rest.starts_with(|c: char| c.is_ascii_alphabetic()) {
                    out.push(' ');
                }
            }
            None => {
                if next == '@' && command(&out) {
                    out.push(' ');
                }
                out.push(next);
                rest = &rest[next.len_utf8()..];
                if next == '<' && !rest.starts_with(' ') {
                    out.push(' ');
                }
            }
        }
    }
    out
}

/// Whether a text ends with the name of a command.
fn command(latex: &str) -> bool {
    let name = latex.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    name.len() < latex.len() && name.ends_with('\\')
}

enum Written {
    Text(String),
    Inline(String),
    Display(String),
}

fn blank(letter: Option<char>) -> bool {
    letter.is_none_or(char::is_whitespace)
}

/// Whether a character has its place over, under or in the one before it.
fn is_mark(letter: char) -> bool {
    canonical_combining_class(letter) != 0 || ('\u{fe00}'..='\u{fe0f}').contains(&letter)
}

/// The length of the marks that a text begins with.
fn accents(text: &str) -> usize {
    text.chars()
        .take_while(|letter| is_mark(*letter))
        .map(char::len_utf8)
        .sum()
}

/// Where the words of a block begin: after the mark of a heading or an item.
fn lead(text: &str) -> usize {
    let rest = text.trim_start();
    let marks = rest.trim_start_matches('#');
    let marks = match marks.len() < rest.len() && marks.starts_with(' ') {
        true => marks,
        false => ["- ", "* ", "+ "]
            .iter()
            .find_map(|mark| rest.strip_prefix(mark))
            .unwrap_or(rest),
    };
    text.len() - marks.trim_start().len()
}

/// The length of a tag that begins here, and what it does. A break does nothing.
fn tag(text: &str) -> Option<(usize, Option<Mark>)> {
    let kinds = [
        ("<sub>", Some(Mark::Opens('b'))),
        ("</sub>", Some(Mark::Closes('b'))),
        ("<sup>", Some(Mark::Opens('p'))),
        ("</sup>", Some(Mark::Closes('p'))),
        ("<u>", Some(Mark::Opens('u'))),
        ("</u>", Some(Mark::Closes('u'))),
        ("<br>", None),
        ("<br/>", None),
    ];
    kinds
        .into_iter()
        .find(|(name, _)| text.starts_with(name))
        .map(|(name, kind)| (name.len(), kind))
}

/// The pieces of code in the lines of a text, with their marks: a row of
/// backquotes ends with the next one that is as long.
fn code(text: &str) -> Vec<Range<usize>> {
    let mut rows: Vec<Range<usize>> = Vec::new();
    for (at, _) in text.match_indices('`') {
        match rows.last_mut().filter(|row| row.end == at) {
            Some(row) => row.end += 1,
            None => rows.push(at..at + 1),
        }
    }
    let mut last = HashMap::new();
    let mut next: Vec<Option<usize>> = rows
        .iter()
        .enumerate()
        .rev()
        .map(|(at, row)| last.insert(row.len(), at))
        .collect();
    next.reverse();
    let mut found = Vec::new();
    let mut at = 0;
    while at < rows.len() {
        let end = next[at].filter(|_| !escaped(&text[..rows[at].start]));
        found.extend(end.map(|end| rows[at].start..rows[end].end));
        at = end.unwrap_or(at) + 1;
    }
    found
}

/// Whether a backslash before the next sign takes its meaning from it.
fn escaped(before: &str) -> bool {
    before
        .bytes()
        .rev()
        .take_while(|byte| *byte == b'\\')
        .count()
        % 2
        == 1
}

/// The brackets of the links of a text and their addresses.
fn links(text: &str) -> Vec<Tag> {
    let mut found = Vec::new();
    let (mut from, mut open) = (0, 0);
    while let Some(at) = text[from..].find("](").map(|at| at + from) {
        from = at + 2;
        let address = &text[at + 2..];
        let known = ["http://", "https://", "mailto:", "#", "<", "ftp://", "tel:"];
        if !known.iter().any(|name| address.starts_with(name)) {
            continue;
        }
        let Some(length) = address.find(|c: char| c == ')' || c.is_whitespace()) else {
            break;
        };
        let begins = text[open..at].rfind('[').map(|at| at + open);
        open = at;
        let Some(begins) = begins else { continue };
        from = at + 2 + length;
        open = (from + 1).min(text.len());
        found.extend([begins..begins + 1, at..open].map(|place| Tag::new(place, Mark::Link)));
    }
    found
}

/// A piece of a text with the marks around it that belong to those inside.
/// None if one of them has its other half elsewhere.
fn balanced(marks: &[Tag], mut start: usize, mut end: usize) -> Option<(usize, usize)> {
    let mut open: Vec<char> = Vec::new();
    let mut closed: Vec<char> = Vec::new();
    let from = marks.partition_point(|mark| mark.place.start < start);
    let to = marks.partition_point(|mark| mark.place.start < end);
    for mark in &marks[from..to] {
        match mark.kind {
            Mark::Opens(kind) => open.push(kind),
            Mark::Closes(kind) => {
                if open.last() == Some(&kind) {
                    open.pop();
                } else {
                    closed.push(kind);
                }
            }
            Mark::Bold | Mark::Star => {}
            Mark::Link | Mark::Code => return None,
        }
    }
    if marks[..from]
        .last()
        .is_some_and(|mark| mark.kind == Mark::Code && mark.place.end > start)
    {
        return None;
    }
    // The marks that were opened inside are closed right after it.
    for mark in &marks[to..] {
        let fits = matches!(mark.kind, Mark::Closes(kind) if open.last() == Some(&kind));
        if !fits || mark.place.start != end {
            break;
        }
        open.pop();
        end = mark.place.end;
    }
    let mut closed = closed.into_iter().peekable();
    for mark in marks[..from].iter().rev() {
        let fits = matches!(mark.kind, Mark::Opens(kind) if closed.peek() == Some(&kind));
        if !fits || mark.place.end != start {
            break;
        }
        closed.next();
        start = mark.place.start;
    }
    (open.is_empty() && closed.peek().is_none()).then_some((start, end))
}

/// Signs that belong together, in no order.
struct Group<'p> {
    signs: Vec<char>,
    formula: Option<&'p Formula>,
}

#[derive(Clone, Copy, PartialEq)]
enum Item {
    Letter(char),
    Group(usize),
}

/// What the page itself shows, in the order in which it is read.
struct Wanted<'p> {
    items: Vec<Item>,
    groups: Vec<Group<'p>>,
}

impl<'p> Wanted<'p> {
    fn read(parts: &'p [Part]) -> Self {
        let mut wanted = Self {
            items: Vec::new(),
            groups: Vec::new(),
        };
        for part in parts {
            let (signs, formula) = match part {
                Part::Text(text) => {
                    let items = &mut wanted.items;
                    text.chars().for_each(|c| {
                        fold(c, |sign, counts| {
                            items.extend(counts.then_some(Item::Letter(sign)))
                        })
                    });
                    continue;
                }
                Part::Signs(signs) => (signs, None),
                Part::Formula(formula) => (&formula.signs, Some(formula)),
            };
            let mut group = Vec::new();
            signs
                .chars()
                .for_each(|c| fold(c, |sign, counts| group.extend(counts.then_some(sign))));
            if group.is_empty() {
                continue;
            }
            group.sort_unstable();
            wanted.items.push(Item::Group(wanted.groups.len()));
            wanted.groups.push(Group {
                signs: group,
                formula,
            });
        }
        wanted
    }

    /// Where the formulas stand in the text.
    fn pieces(&self, text: &[Sign], good: impl Fn(&Formula) -> bool) -> Vec<Piece<'p>> {
        let mut search = Search {
            items: &self.items,
            groups: &self.groups,
            text,
            places: vec![None; self.groups.len()],
            tries: vec![0; self.groups.len()],
            met: vec![usize::MAX; self.items.len()],
        };
        let there = seeds(
            text.iter()
                .map(|sign| (sign.letter != END).then_some(sign.letter)),
        );
        let here = seeds(self.items.iter().map(|item| match item {
            Item::Letter(letter) => Some(*letter),
            Item::Group(_) => None,
        }));
        let mut found: Vec<_> = here
            .iter()
            .filter_map(|(seed, at)| Some(((*at)?, (*there.get(seed)?)?)))
            .collect();
        found.sort_unstable();
        for (item, sign) in found {
            if search.met[item] != sign {
                search.on(item, sign);
                search.back(item, sign);
            }
        }
        let mut pieces = Vec::new();
        for (group, place) in self.groups.iter().zip(&search.places) {
            if let (Some(formula), Some(place)) = (group.formula, place)
                && good(formula)
            {
                pieces.push(Piece::Formula(place.clone(), formula));
            }
        }
        pieces.extend(search.scattered(good));
        pieces
    }
}

/// A formula and the place of its signs, or some with all places that they share.
enum Piece<'p> {
    Formula(Range<usize>, &'p Formula),
    Several(Vec<(Range<usize>, Vec<Out<'p>>)>),
}

/// Signs of the text that no letter of the page explains, and the formulas that
/// the page has there. One of the two can be empty.
struct Open<'p> {
    place: Range<usize>,
    out: Vec<Out<'p>>,
    /// The signs of these formulas.
    signs: Vec<char>,
    good: bool,
}

impl<'p> Search<'_, 'p> {
    /// The formulas whose signs the text has in several places, between the words
    /// around them. Where all signs that no word explains are those of formulas,
    /// and none is missing, every one of them is accounted for.
    fn scattered(&self, good: impl Fn(&Formula) -> bool) -> Vec<Piece<'p>> {
        let mut free = vec![true; self.text.len()];
        self.met
            .iter()
            .filter(|at| **at != usize::MAX)
            .for_each(|at| free[*at] = false);
        self.places
            .iter()
            .flatten()
            .for_each(|place| free[place.clone()].fill(false));
        for (at, sign) in self.text.iter().enumerate() {
            free[at] &= sign.letter != END;
        }
        let mut all = self.gaps(&mut free, good);
        // What is left over in the text.
        let mut at = 0;
        while at < free.len() {
            let length = free[at..].iter().take_while(|free| **free).count();
            if length > 0 {
                all.push(Open {
                    place: at..at + length,
                    out: Vec::new(),
                    signs: Vec::new(),
                    good: true,
                });
            }
            at += length + 1;
        }
        all.sort_by_key(|open| (open.place.start, open.place.end));
        let mut found = Vec::new();
        let mut from = 0;
        while from < all.len() {
            match self.closed(&all[from..]) {
                Some(count) => {
                    let several = all[from..from + count].iter();
                    found.push(Piece::Several(
                        several
                            .map(|open| (open.place.clone(), open.out.clone()))
                            .collect(),
                    ));
                    from += count;
                }
                None => from += 1,
            }
        }
        found
    }

    /// The formulas without a place, between what is known before and after them.
    fn gaps(&self, free: &mut [bool], good: impl Fn(&Formula) -> bool) -> Vec<Open<'p>> {
        let mut all = Vec::new();
        let mut last: Option<(usize, usize)> = None;
        for (at, item) in self.items.iter().enumerate() {
            let place = match item {
                Item::Letter(_) => Some(self.met[at])
                    .filter(|at| *at != usize::MAX)
                    .map(|at| at..at + 1),
                Item::Group(group) => self.places[*group].clone(),
            };
            let Some(place) = place else { continue };
            let before = last.replace((at, place.end));
            let Some((item, sign)) = before.filter(|(item, _)| at - item > 1) else {
                continue;
            };
            let items = &self.items[item + 1..at];
            let mut open = Open {
                place: sign..place.start,
                out: Vec::new(),
                signs: Vec::new(),
                good: true,
            };
            let mut some = false;
            for item in items {
                match item {
                    Item::Letter(letter) => {
                        open.good &= matches!(letter, '.' | ',' | ';' | ':');
                        open.signs.push(*letter);
                        open.out.push(Out::Letter(*letter));
                    }
                    Item::Group(group) => {
                        let group = &self.groups[*group];
                        open.signs.extend(&group.signs);
                        match (group.formula, &group.signs[..]) {
                            (Some(formula), _) => {
                                some = true;
                                open.good &= good(formula);
                                open.out.push(Out::Formula(formula));
                            }
                            (None, [letter]) => open.out.push(Out::Letter(*letter)),
                            _ => open.good = false,
                        }
                    }
                }
            }
            let near = sign <= place.start && place.start - sign <= 2 * open.signs.len() + REACH;
            if some && near && free[sign..place.start].iter().all(|free| *free) {
                free[sign..place.start].fill(false);
                all.push(open);
            }
        }
        all
    }

    /// How many of these, from the first on, have together the signs that their
    /// formulas need. The text can have lost a bracket or a sum. A letter or a
    /// digit that is missing there may be hidden on the page.
    fn closed(&self, all: &[Open]) -> Option<usize> {
        let first = all.first()?.place.start;
        let mut more: HashMap<char, isize> = HashMap::new();
        let mut size = 0;
        let mut nearly = None;
        for (count, open) in all.iter().take(MANY).enumerate() {
            if !open.good || open.place.end - first > size + REACH {
                break;
            }
            size += open.signs.len();
            let there = self.text[open.place.clone()]
                .iter()
                .map(|sign| (sign.letter, 1));
            for (letter, one) in there.chain(open.signs.iter().map(|letter| (*letter, -1))) {
                let sum = more.entry(letter).or_default();
                *sum += one;
                if *sum == 0 {
                    more.remove(&letter);
                }
            }
            if more.is_empty() {
                return Some(count + 1);
            }
            let sign = |letter: &char| {
                !letter.is_alphanumeric() || matches!(letter, '\u{3a3}' | '\u{3a0}')
            };
            let lost: isize = more.values().sum();
            let few = more.iter().all(|(letter, sum)| *sum < 0 && sign(letter));
            if few && -lost as usize * 6 <= size && nearly.is_none() {
                nearly = Some(count + 1);
            }
        }
        nearly
    }
}

/// Where each row of [`SEED`] signs begins, none if it stands there twice.
fn seeds(signs: impl Iterator<Item = Option<char>>) -> HashMap<u64, Option<usize>> {
    let mut found = HashMap::new();
    // Eight signs of 21 bits do not fit into 64. Two rows that look alike count
    // as one that stands there twice, or do not agree when they are compared.
    let (mut row, mut length) = ([0u64; SEED], 0);
    for (at, sign) in signs.enumerate() {
        let Some(sign) = sign else {
            length = 0;
            continue;
        };
        row[at % SEED] = u64::from(u32::from(sign));
        length += 1;
        if length >= SEED {
            let from = at + 1 - SEED;
            let hash = (from..=at).fold(0xcbf2_9ce4_8422_2325_u64, |hash, i| {
                (hash ^ row[i % SEED])
                    .wrapping_mul(0x100_0000_01b3)
                    .rotate_left(23)
            });
            found
                .entry(hash)
                .and_modify(|at| *at = None)
                .or_insert(Some(from));
        }
    }
    found
}

struct Search<'s, 'p> {
    items: &'s [Item],
    groups: &'s [Group<'p>],
    text: &'s [Sign],
    places: Vec<Option<Range<usize>>>,
    tries: Vec<u8>,
    /// The sign of the text that each letter was found at.
    met: Vec<usize>,
}

impl Search<'_, '_> {
    /// Whether the signs of a group stand here.
    fn fits(&mut self, group: usize, place: Range<usize>) -> bool {
        if let Some(known) = &self.places[group] {
            return *known == place;
        }
        if self.tries[group] == TRIES {
            return false;
        }
        self.tries[group] += 1;
        let Some(signs) = self.text.get(place.clone()) else {
            return false;
        };
        let mut signs: Vec<_> = signs.iter().map(|sign| sign.letter).collect();
        signs.sort_unstable();
        let fits = signs == self.groups[group].signs;
        if fits {
            self.places[group] = Some(place);
        }
        fits
    }

    /// Whether the next letters are the same.
    fn agree(&self, item: usize, sign: usize, way: isize) -> bool {
        (0..AGREE as isize).all(|i| {
            let item = item
                .checked_add_signed(i * way)
                .and_then(|at| self.items.get(at));
            let sign = sign
                .checked_add_signed(i * way)
                .and_then(|at| self.text.get(at));
            matches!((item, sign), (Some(Item::Letter(a)), Some(b)) if *a == b.letter)
        })
    }

    /// Where the two go on together after a few signs that only one of them has.
    fn again(&self, item: usize, sign: usize, way: isize) -> Option<(usize, usize)> {
        let steps = (0..=SKIP).flat_map(|a| (0..=SKIP).map(move |b| (a, b)));
        let mut steps: Vec<_> = steps.filter(|step| *step != (0, 0)).collect();
        steps.sort_by_key(|(a, b)| (a + b, a.abs_diff(*b)));
        steps.into_iter().find_map(|(a, b)| {
            let skipped = (0..a).all(|i| {
                let at = item.checked_add_signed(i as isize * way);
                matches!(at.and_then(|at| self.items.get(at)), Some(Item::Letter(_)))
            });
            let item = item.checked_add_signed(a as isize * way)?;
            let sign = sign.checked_add_signed(b as isize * way)?;
            (skipped && self.agree(item, sign, way)).then_some((item, sign))
        })
    }

    /// Where the letters after a group go on that does not stand here as a whole.
    fn beyond(&self, item: usize, sign: usize, way: isize) -> Option<(usize, usize)> {
        let Item::Group(group) = self.items[item] else {
            return None;
        };
        let size = self.groups[group].signs.len();
        let next = item.checked_add_signed(way)?;
        let letters = (0..AGREE as isize).map_while(|i| {
            match self.items.get(next.checked_add_signed(i * way)?)? {
                Item::Letter(letter) => Some(*letter),
                Item::Group(_) => None,
            }
        });
        let letters: Vec<char> = letters.collect();
        if letters.len() < LEAST {
            return None;
        }
        let here = |far: &usize| {
            let from = sign.checked_add_signed(*far as isize * way);
            from.is_some_and(|from| {
                letters.iter().enumerate().all(|(i, letter)| {
                    let at = from.checked_add_signed(i as isize * way);
                    at.and_then(|at| self.text.get(at))
                        .is_some_and(|sign| sign.letter == *letter)
                })
            })
        };
        let near = (0..=size + MORE).collect::<Vec<_>>();
        let mut found = near.iter().filter(|far| here(far));
        let (first, more) = (found.next()?, found.next());
        let far = more.is_none().then_some(*first)?;
        Some((next, sign.checked_add_signed(far as isize * way)?))
    }

    fn on(&mut self, mut item: usize, mut sign: usize) {
        while let (Some(&next), Some(there)) = (self.items.get(item), self.text.get(sign)) {
            match next {
                Item::Letter(letter) if letter == there.letter => {
                    if self.met[item] == sign {
                        return;
                    }
                    self.met[item] = sign;
                    (item, sign) = (item + 1, sign + 1);
                }
                Item::Letter(_) => match self.again(item, sign, 1) {
                    Some(next) => (item, sign) = next,
                    None => return,
                },
                Item::Group(group) => {
                    let place = sign..sign + self.groups[group].signs.len();
                    let next = match self.fits(group, place.clone()) {
                        true => Some((item + 1, place.end)),
                        false => self.beyond(item, sign, 1),
                    };
                    let Some(next) = next else { return };
                    (item, sign) = next;
                }
            }
        }
    }

    /// The same towards the beginning. The seed itself is known.
    fn back(&mut self, item: usize, sign: usize) {
        let (mut item, mut sign) = (item.checked_sub(1), sign.checked_sub(1));
        while let (Some(at), Some(there)) = (item, sign) {
            match self.items[at] {
                Item::Letter(letter) if letter == self.text[there].letter => {
                    if self.met[at] == there {
                        return;
                    }
                    self.met[at] = there;
                    (item, sign) = (at.checked_sub(1), there.checked_sub(1));
                }
                Item::Letter(_) => match self.again(at, there, -1) {
                    Some((a, b)) => (item, sign) = (Some(a), Some(b)),
                    None => return,
                },
                Item::Group(group) => {
                    let length = self.groups[group].signs.len();
                    let from = (there + 1).checked_sub(length);
                    match from.filter(|from| self.fits(group, *from..there + 1)) {
                        Some(from) => (item, sign) = (at.checked_sub(1), from.checked_sub(1)),
                        None => match self.beyond(at, there, -1) {
                            Some((a, b)) => (item, sign) = (Some(a), Some(b)),
                            None => return,
                        },
                    }
                }
            }
        }
    }
}

/// A formula and the bytes that it takes the place of: from one in the first
/// block to one in the last.
struct Change {
    first: usize,
    last: usize,
    start: usize,
    end: usize,
    /// What stands before and after the formula in this place: the ends of an
    /// emphasis and the blanks beside them.
    before: String,
    after: String,
    out: Vec<Written>,
}

impl Change {
    fn size(&self) -> usize {
        let written = self.out.iter().map(|out| match out {
            Written::Text(text) | Written::Inline(text) | Written::Display(text) => text.len() + 6,
        });
        written.sum::<usize>() + self.before.len() + self.after.len()
    }

    /// A dollar sign or a new line would end a formula.
    fn is_plain(&self) -> bool {
        self.out.iter().all(|out| match out {
            Written::Text(_) => true,
            Written::Inline(latex) | Written::Display(latex) => !latex.contains(['$', '\n']),
        })
    }
}

/// Write the formulas. Returns how many there are.
fn write(doc: &mut Document, changes: Vec<Change>, forms: &[Form], limit: usize) -> usize {
    let mut kept: Vec<Change> = Vec::new();
    for change in changes {
        let free = kept
            .last()
            .is_none_or(|last| (last.last, last.end) <= (change.first, change.start));
        if free && change.is_plain() {
            kept.push(change);
        }
    }
    let grown: usize = kept.iter().map(Change::size).sum();
    let dollars = doc.content.matches('$').count();
    let formulas = kept.iter().flat_map(|change| &change.out);
    let written = formulas
        .filter(|out| !matches!(out, Written::Text(_)))
        .count();
    if written == 0 || doc.content.len() + grown + dollars > limit {
        return 0;
    }
    let old = std::mem::take(&mut doc.content);
    let blocks = std::mem::take(&mut doc.blocks);
    let plain = std::mem::take(&mut doc.unescaped);
    // The new number of each block.
    let mut numbers = Vec::with_capacity(blocks.len() + 1);
    let mut kept = kept.into_iter().peekable();
    let mut content = String::with_capacity(old.len() + grown + dollars);
    let (mut from, mut at) = (0, 0);
    // The text of a block with the backslashes of Markdown, and without them.
    let markdown = |i: usize| &old[blocks[i].start..blocks[i].end];
    let bare = |i: usize| plain.get(&i).map_or(markdown(i), String::as_str);
    while at < blocks.len() {
        let (first, before) = (at, content.len());
        let block = &blocks[at];
        content.push_str(&old[from..block.start]);
        let start = content.len();
        let mut pen = Pen {
            content: &mut content,
            start,
            plain: String::new(),
            form: forms[at],
        };
        let mut place = block.start;
        let (mut emptied, mut changed) = (false, false);
        while let Some(change) = kept.next_if(|change| change.first == at) {
            changed = true;
            pen.copy(
                &old[place..blocks[at].start + change.start],
                plain.contains_key(&at),
            );
            at = change.last;
            place = blocks[at].start + change.end;
            let rest = &old[place..blocks[at].end];
            pen.push(&change.before);
            emptied |= change.out.is_empty();
            if change.out.is_empty() && blank(pen.content[start..].chars().next_back()) {
                place += rest.len() - rest.trim_start().len();
            }
            for (at, out) in change.out.iter().enumerate() {
                // A single letter beside a formula stands apart from it.
                let letter = |out: &Written| matches!(out, Written::Text(text) if text.contains(char::is_alphanumeric));
                if at > 0 && (letter(out) || letter(&change.out[at - 1])) {
                    pen.push(" ");
                }
                pen.formula(out);
            }
            let display = matches!(change.out.last(), Some(Written::Display(_)));
            match display && !(change.after.trim().is_empty() && rest.trim().is_empty()) {
                true => {
                    pen.push("\n");
                    pen.push(change.after.trim_start());
                    place += rest.len() - rest.trim_start().len();
                }
                false => pen.push(&change.after),
            }
        }
        from = blocks[at].end;
        pen.copy(&old[place..from], plain.contains_key(&at));
        let mut shown = pen.plain;
        if emptied
            && content[start..].trim().len() <= lead(&content[start..]).min(2)
            && doc
                .blocks
                .last()
                .is_some_and(|last| last.source == block.source && last.reading.is_none())
        {
            // Nothing is left of this block: its signs stand in a formula.
            content.truncate(before);
            numbers.resize(at + 1, doc.blocks.len() - 1);
            at += 1;
            continue;
        }
        if emptied {
            content.truncate(content.trim_end().len().max(start));
            shown.truncate(shown.trim_end().len());
        }
        let number = doc.blocks.len();
        let known = (first..=at).any(|i| plain.contains_key(&i));
        // Text that differs from its Markdown by more than backslashes stays what it was.
        let same =
            |i: usize| unescape(markdown(i)).map_or(bare(i) == markdown(i), |text| text == bare(i));
        if !changed || known && !(first..=at).all(same) {
            shown = (first..=at).map(bare).collect::<Vec<_>>().join("\n");
        }
        if known || shown != content[start..] {
            doc.unescaped.insert(number, shown);
        }
        let several = at > first && block.kind == Kind::Heading;
        doc.blocks.push(Block {
            start,
            end: content.len(),
            kind: if several { Kind::Text } else { block.kind },
            level: block.level.filter(|_| !several),
            source: block.source.clone(),
            reading: block.reading,
        });
        numbers.resize(at + 1, number);
        at += 1;
    }
    content.push_str(&old[from..]);
    doc.content = content;
    let count = doc.blocks.len();
    numbers.push(count);
    if numbers.len() > count + 1 {
        renumber(doc, &numbers);
    }
    written
}

/// Writes a block twice: as Markdown, and as the plain text that passages have.
struct Pen<'t> {
    content: &'t mut String,
    /// Where the block begins in the Markdown.
    start: usize,
    plain: String,
    form: Form,
}

impl Pen<'_> {
    /// A piece of the block as it was. `escaped` tells whether it has backslashes that only Markdown
    /// needs. A dollar sign that the page shows gets one, since it opens no formula.
    fn copy(&mut self, text: &str, escaped: bool) {
        dollars_in(text, self.form, self.content);
        match escaped.then(|| unescape(text)).flatten() {
            Some(text) => self.plain.push_str(&text),
            None => self.plain.push_str(text),
        }
    }

    fn push(&mut self, text: &str) {
        self.content.push_str(text);
        self.plain.push_str(text);
    }

    fn formula(&mut self, out: &Written) {
        formula(self.content, self.start, out);
        match out {
            Written::Text(text) => self.plain.push_str(text),
            _ => formula(&mut self.plain, 0, out),
        }
    }
}

/// Put a formula at the end of a text whose block begins at `start`.
fn formula(content: &mut String, start: usize, out: &Written) {
    match out {
        Written::Text(text) => dollars_in(text, Form::Words, content),
        Written::Inline(latex) => {
            if content[start..].ends_with(['$', ',', ';', ':']) {
                content.push(' ');
            }
            content.extend(["$", latex, "$"]);
        }
        Written::Display(latex) => {
            let words = content[start..].trim_end().len();
            if words > lead(&content[start..]).min(content.len() - start)
                || content[start..].ends_with('$')
            {
                content.truncate(start + words);
                content.push('\n');
            }
            content.extend(["$$", latex, "$$"]);
        }
    }
}

/// Put a backslash before each dollar sign that has none. In HTML it would be a sign like any other.
fn dollars_in(text: &str, form: Form, out: &mut String) {
    if form == Form::Own {
        return out.push_str(text);
    }
    let mut codes = code(text).into_iter().peekable();
    let mut from = 0;
    for (at, _) in text.match_indices('$') {
        while codes.next_if(|code| code.end <= at).is_some() {}
        if codes.peek().is_some_and(|code| code.start < at) || escaped(&text[..at]) {
            continue;
        }
        out.extend([&text[from..at], "\\"]);
        from = at;
    }
    out.push_str(&text[from..]);
}

/// Give all that names a block by its number the new one.
fn renumber(doc: &mut Document, numbers: &[usize]) {
    // The end of a range is the number after its last block.
    let end = |at: usize| {
        at.checked_sub(1)
            .and_then(|at| numbers.get(at))
            .map_or(0, |at| at + 1)
    };
    let new = |at: usize| numbers.get(at).copied().unwrap_or(at);
    for table in &mut doc.tables {
        let empty = table.start_block == table.end_block;
        table.start_block = new(table.start_block);
        table.end_block = if empty {
            table.start_block
        } else {
            end(table.end_block)
        };
    }
    for reading in &mut doc.readings {
        let empty = reading.start_block == reading.end_block;
        reading.start_block = new(reading.start_block);
        reading.end_block = if empty {
            reading.start_block
        } else {
            end(reading.end_block)
        };
    }
    let fields = &mut doc.metadata.fields;
    if let Some(Value::Object(boxes)) = fields.get_mut("block_boxes") {
        let old = std::mem::take(boxes);
        for (at, place) in old {
            let Ok(at) = at.parse::<usize>() else {
                continue;
            };
            let place = match boxes.remove(&new(at).to_string()) {
                Some(other) => around(&other, &place).unwrap_or(other),
                None => place,
            };
            boxes.insert(new(at).to_string(), place);
        }
    }
    let figures = fields.get_mut("figure_text").and_then(Value::as_array_mut);
    for figure in figures.into_iter().flatten() {
        if let Some(at) = figure.get("block_index").and_then(Value::as_u64) {
            figure["block_index"] = json!(new(at as usize));
        }
    }
}

/// The box around two boxes.
fn around(a: &Value, b: &Value) -> Option<Value> {
    let side = |value: &Value, at: usize| value.get(at)?.as_f64();
    let low = |at| Some(side(a, at)?.min(side(b, at)?));
    let high = |at| Some(side(a, at)?.max(side(b, at)?));
    Some(json!([low(0)?, low(1)?, high(2)?, high(3)?]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use doctwill_core::{Builder, Format, Table};

    const BEFORE: &str = "Let us look at the case in which ";
    const AFTER: &str = " holds for all of them, as it was said before.";

    fn sum(latex: &str, signs: &str) -> Formula {
        Formula {
            latex: latex.to_owned(),
            display: false,
            number: None,
            area: [0.0; 4],
            places: Vec::new(),
            signs: signs.to_owned(),
            doubts: Vec::new(),
        }
    }

    fn display(latex: &str, signs: &str, number: Option<&str>) -> Formula {
        Formula {
            display: true,
            number: number.map(str::to_owned),
            ..sum(latex, signs)
        }
    }

    fn text(text: &str) -> Part {
        Part::Text(text.to_owned())
    }

    /// A page with these blocks and what it shows, read with this setting.
    fn read(blocks: &[(&str, Kind)], parts: Vec<Part>, math: Math) -> Document {
        let path = std::path::Path::new("a.pdf");
        let mut out = Builder::new(path, Format::Pdf, &[], Default::default()).unwrap();
        for (text, kind) in blocks {
            let level = (*kind == Kind::Heading).then_some(1);
            out.block(text, *kind, Source::Page { page: 1 }, level)
                .unwrap();
        }
        let mut formulas = Formulas::default();
        formulas.read(1, parts);
        let mut doc = out.doc;
        formulas.finish(&mut doc, math, usize::MAX);
        doc
    }

    fn blocks(doc: &Document) -> Vec<&str> {
        doc.blocks
            .iter()
            .map(|block| &doc.content[block.start..block.end])
            .collect()
    }

    /// A line with one formula, as the text has it, and what becomes of it.
    fn line(shown: &str, formula: Formula) -> String {
        let whole = format!("{BEFORE}{shown}{AFTER}");
        let parts = vec![text(BEFORE), Part::Formula(formula), text(AFTER)];
        let doc = read(&[(&whole, Kind::Text)], parts, Math::Latex);
        let found = &doc.content[..doc.content.trim_end().len()];
        match found
            .strip_prefix(BEFORE)
            .and_then(|rest| rest.strip_suffix(AFTER))
        {
            Some(found) => found.to_owned(),
            None => format!("ALL: {found}"),
        }
    }

    #[test]
    fn a_formula_takes_the_place_of_its_own_signs() {
        assert_eq!(
            line("x<sub>i</sub> ≤ 5", sum("x_i \\leq 5", "x≤5i")),
            "$x_i \\leq 5$"
        );
        // An accent stands behind its letter in the text, and before it on the page.
        assert_eq!(line("x̂ = a", sum("\\hat{x} = a", "ˆx=a")), "$\\hat{x} = a$");
        // An emphasis around it goes, and one that ends in it ends before it.
        assert_eq!(line("*x* = *a*", sum("x = a", "x=a")), "$x = a$");
        // One sign is missing in the text, another one stands there twice.
        let other = line("x = 5", sum("x = 7", "x=7"));
        assert_eq!(other, "x = 5");
        // The signs stand there, but not between these words.
        let parts = || {
            vec![
                text("Nothing of the kind stands on this page."),
                Part::Formula(sum("x = a", "x=a")),
            ]
        };
        let doc = read(
            &[("Here we have x = a and more.", Kind::Text)],
            parts(),
            Math::Latex,
        );
        assert_eq!(doc.content.trim_end(), "Here we have x = a and more.");
        assert!(!doc.metadata.fields.contains_key("math"));
    }

    #[test]
    fn a_doubtful_formula_stays_text() {
        let formula = || Formula {
            doubts: vec![doctwill_pdf::formulas::Doubt::Gap],
            ..sum("x = a", "x=a")
        };
        assert_eq!(line("x = a", formula()), "x = a");
        assert_eq!(line("x = a", sum("x = a", "x=a")), "$x = a$");
        // So does every formula if nobody asks for LaTeX.
        let whole = format!("{BEFORE}x = a{AFTER}");
        let parts = vec![
            text(BEFORE),
            Part::Formula(sum("x = a", "x=a")),
            text(AFTER),
        ];
        let doc = read(&[(&whole, Kind::Text)], parts, Math::Text);
        assert_eq!(doc.content.trim_end(), whole);
        assert!(!doc.metadata.fields.contains_key("math"));
    }

    #[test]
    fn a_formula_with_a_letter_that_the_text_has_not_stays_text() {
        let shown = |line: &str| {
            let sum = display("S = \\sum_{i=1}^nx_i + y_i + z", "S=∑i=1nxi+yi+z", None);
            let parts = vec![text(BEFORE), Part::Formula(sum), text(AFTER)];
            let blocks = [BEFORE, "n", line, "i=1", AFTER].map(|text| (text.trim(), Kind::Text));
            read(&blocks, parts, Math::Latex).content
        };
        assert!(shown("S = ∑ x<sub>i</sub> + y<sub>i</sub> + z").contains("$$S = "));
        // The text has lost a sign that is no letter.
        assert!(shown("S = x<sub>i</sub> + y<sub>i</sub> + z").contains("$$S = "));
        // The page may hide a letter.
        assert!(!shown("S = ∑ x<sub>i</sub> + y<sub>i</sub> +").contains('$'));
    }

    #[test]
    fn no_formula_ends_within_a_number_or_a_word() {
        let of = |before, first, last, after| torn((before, first, last, after));
        assert!(of("with ", 'φ', '0', ".5 of"));
        assert!(of("with ", 'φ', '3', ",25"));
        assert!(of("mean 62.", '1', '3', " of"));
        assert!(of("about 6", '1', '3', " of"));
        assert!(of("", 'I', 'o', "ltrk"));
        assert!(of("where fi", 't', ')', " is"));
        // What stands close to a formula is often no part of it.
        assert!(!of("with ", 'φ', '0', ". The"));
        assert!(!of("with ", 'φ', '0', ", and"));
        assert!(!of("the ", 'n', 'n', "th of"));
        assert!(!of("the ", 'x', 'x', "s, and"));
        assert!(!of("5", 'μ', 'μ', "m"));
        assert!(!of("(", 'x', 'x', "), and"));
    }

    #[test]
    fn the_plain_text_has_the_formula_and_no_backslashes() {
        let of = |shown: &str, bare: &str| {
            let path = std::path::Path::new("a.pdf");
            let mut out = Builder::new(path, Format::Pdf, &[], Default::default()).unwrap();
            out.block(shown, Kind::Text, Source::Page { page: 1 }, None)
                .unwrap();
            if shown != bare {
                out.doc.unescaped.insert(0, bare.to_owned());
            }
            let mut formulas = Formulas::default();
            let parts = bare.split("x = a").map(text);
            let mut parts = parts.collect::<Vec<_>>();
            parts.insert(1, Part::Formula(sum("x = a", "x=a")));
            formulas.read(1, parts);
            formulas.finish(&mut out.doc, Math::Latex, usize::MAX);
            let plain = out.doc.plain_text(0).unwrap().into_owned();
            (out.doc.content.trim_end().to_owned(), plain)
        };
        let marked = "For \\# 1 at $5 each we let x = a hold in all that comes behind it here.";
        let bare = "For # 1 at $5 each we let x = a hold in all that comes behind it here.";
        let (content, plain) = of(marked, bare);
        assert_eq!(
            content,
            marked.replace("$5", "\\$5").replace("x = a", "$x = a$")
        );
        assert_eq!(plain, bare.replace("x = a", "$x = a$"));
        // Plain text that differs by more than backslashes stays what it was.
        let other = "For number 1 at $5 each we let x = a hold in all that comes behind it here.";
        assert_eq!(of(marked, other).1, other);
    }

    #[test]
    fn a_display_takes_the_blocks_of_its_pieces() {
        let parts = || {
            vec![
                text(BEFORE),
                Part::Formula(display("S = \\sum_{i=1}^nx_i", "S=∑i=1nxi(4)", Some("4"))),
                text(AFTER),
            ]
        };
        let shown = [BEFORE, "n", "S = ∑ x<sub>i</sub> (4)", "i=1", AFTER]
            .map(|text| (text.trim(), Kind::Text));
        let mut out = read(&shown, parts(), Math::Latex);
        let formula = "$$S = \\sum_{i=1}^nx_i \\tag{4}$$";
        assert_eq!(blocks(&out), [BEFORE.trim(), formula, AFTER.trim()]);
        assert_eq!(out.plain_text(1).unwrap(), formula);
        assert_eq!(out.metadata.fields["math"], json!({"latex": 1, "text": 0}));
        // What names the blocks behind it has their new numbers.
        out = read(&shown, Vec::new(), Math::Latex);
        let table = |start_block: usize, end_block: usize| Table {
            source: Source::Page { page: 1 },
            start_block,
            end_block,
            rows: 1,
            columns: 1,
            headers: Vec::new(),
            header_rows: Vec::new(),
            header_table: None,
            merges: Vec::new(),
            range: None,
            cells: None,
            parent_cell: None,
        };
        out.tables = vec![table(4, 5)];
        out.metadata.fields.insert(
            "block_boxes".into(),
            json!({
                "0": [1.0, 1.0, 9.0, 2.0], "1": [4.0, 3.0, 5.0, 4.0], "2": [2.0, 4.0, 6.0, 5.0],
                "3": [4.0, 5.0, 5.0, 6.0], "4": [1.0, 7.0, 9.0, 8.0],
            }),
        );
        out.metadata
            .fields
            .insert("figure_text".into(), json!([{"page": 1, "block_index": 4}]));
        renumber(&mut out, &[0, 1, 1, 1, 2, 3]);
        assert_eq!((out.tables[0].start_block, out.tables[0].end_block), (2, 3));
        let boxes = json!({"0": [1.0, 1.0, 9.0, 2.0], "1": [2.0, 3.0, 6.0, 6.0], "2": [1.0, 7.0, 9.0, 8.0]});
        assert_eq!(out.metadata.fields["block_boxes"], boxes);
        assert_eq!(out.metadata.fields["figure_text"][0]["block_index"], 2);
    }

    #[test]
    fn no_formula_stands_in_a_table_in_code_or_in_the_text_of_a_picture() {
        let whole = format!("{BEFORE}x = a{AFTER}");
        let parts = || {
            vec![
                text(BEFORE),
                Part::Formula(sum("x = a", "x=a")),
                text(AFTER),
            ]
        };
        let row = format!("| {whole} |");
        let code = format!("```\n{whole}\n```");
        let inside = format!("{BEFORE}`x = a`{AFTER}");
        for (text, kind) in [
            (&row, Kind::TableRow),
            (&code, Kind::Text),
            (&whole, Kind::Ocr),
            (&inside, Kind::Text),
        ] {
            let doc = read(&[(text, kind)], parts(), Math::Latex);
            assert_eq!(doc.content.trim_end(), text);
        }
        // Code beside it does not matter.
        let beside = format!("Call `run(x)` first. {whole}");
        let parts = [vec![text("Call run(x) first. ")], parts()].concat();
        let doc = read(&[(&beside, Kind::Text)], parts, Math::Latex);
        assert_eq!(
            doc.content.trim_end(),
            format!("Call `run(x)` first. {BEFORE}$x = a${AFTER}")
        );
    }

    #[test]
    fn a_dollar_sign_of_the_page_gets_a_backslash() {
        for (form, text, wanted) in [
            (Form::Words, "$5 or \\$6, \\\\$7", "\\$5 or \\$6, \\\\\\$7"),
            (
                Form::Words,
                "`$HOME` and $5 ``a`$`` $ `",
                "`$HOME` and \\$5 ``a`$`` \\$ `",
            ),
            (Form::Bars, "| $5 | a |", "| \\$5 | a |"),
            (Form::Own, "<tr><td>$5</td></tr>", "<tr><td>$5</td></tr>"),
            (Form::Own, "echo $HOME", "echo $HOME"),
        ] {
            let mut out = String::new();
            dollars_in(text, form, &mut out);
            assert_eq!(out, wanted);
        }
        // Only where a formula stands in the file.
        let shown = [("It costs $5, and $6 for two.", Kind::Text)];
        let doc = read(
            &shown,
            vec![text("It costs $5, and $6 for two.")],
            Math::Latex,
        );
        assert_eq!(doc.content.trim_end(), shown[0].0);
    }

    #[test]
    fn latex_has_no_sign_that_markdown_takes_for_its_own() {
        for (latex, wanted) in [
            ("\\{x\\} \\| y", "\\lbrace x\\rbrace \\Vert y"),
            ("a*b * 2", "a\\ast b \\ast 2"),
            ("\\operatorname*{argmax}_x", "\\operatorname*{argmax}_x"),
            ("a \\\\ b*", "a \\\\ b\\ast"),
            ("i<j < k", "i< j < k"),
            ("[\\![x]\\!]", "⟦x⟧"),
            ("\\vdash@_i \\ast@", "\\vdash @_i \\ast @"),
            ("x@", "x@"),
        ] {
            assert_eq!(in_markdown(latex), wanted);
        }
    }

    #[test]
    fn long_texts_take_no_longer_than_their_length_allows() {
        let begun = std::time::Instant::now();
        // Rows of backquotes of every length, and brackets that no address follows.
        let rows: String = (1..700).map(|count| "`".repeat(count) + "$ ").collect();
        for text in [
            rows,
            "`$".repeat(100_000),
            "[a](".repeat(100_000),
            "\\".repeat(200_000) + "$",
            "$".repeat(200_000),
        ] {
            let whole = format!("{text} {BEFORE}x = a{AFTER}");
            let parts = vec![
                super::tests::text(BEFORE),
                Part::Formula(sum("x = a", "x=a")),
                super::tests::text(AFTER),
            ];
            let doc = read(&[(&whole, Kind::Text)], parts, Math::Latex);
            assert!(doc.content.len() >= whole.trim_end().len());
        }
        // The same words again and again, each time with a formula.
        let many = format!("{BEFORE}x = a{AFTER} ").repeat(5_000);
        let parts = (0..5_000)
            .flat_map(|_| {
                [
                    text(BEFORE),
                    Part::Formula(sum("x = a", "x=a")),
                    text(AFTER),
                ]
            })
            .collect();
        read(&[(&many, Kind::Text)], parts, Math::Latex);
        assert!(begun.elapsed().as_secs() < 20, "{:?}", begun.elapsed());
    }
}
