//! The finished text of a PDF as Markdown that shows what the page says.
//!
//! Each reader of a page writes the marks of its look and of its links between the words, and many
//! passes compare, divide and move them. So this comes last. It tells which stars, brackets and
//! hyphens are ours and which stand on the page, puts the marks of bold and italic text where a reader
//! of Markdown takes them for marks, makes one link of the pieces of one, and puts a backslash before
//! each sign of the page that would be taken for a mark.
use doctwill_core::emphasis::{self, Look, Part};
use doctwill_core::marks::{self, Place};
use doctwill_core::{Block, Document, Kind, Source};
use doctwill_pdf::extractors::raised::letters;
use std::cell::OnceCell;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::ops::Range;

/// So many letters on each side tell the place of a star.
const NEAR: usize = 3;
/// So many are compared where several places have the same letters beside them, and so many places.
const FAR: usize = 12;
const PLACES: usize = 8;
/// So many stars of a page are looked for by the letters of their own run alone.
const LOST: usize = 64;
/// The letters behind a hyphen or a star that begins a line of a page.
const BEHIND: usize = 6;
/// So many characters behind it are looked at for them.
const AHEAD: usize = 64;
/// Raised and lowered text, and what the marks of links, notes and code and of the end of a line in a
/// cell begin with.
const TAGS: [&str; 4] = ["<sup>", "</sup>", "<sub>", "</sub>"];
const MARKS: [&str; 10] = [
    TAGS[0], TAGS[1], TAGS[2], TAGS[3], "<br>", "](", "[^", "```", "\\|", "\\#",
];
const END: usize = 4;
const LINK: usize = 5;
const NOTE: usize = 6;
const TICKS: usize = 7;
/// Where the signs begin that a reader of pages sets a backslash before.
const GUARDS: usize = 8;
/// The signs that these marks and the others of ours have, but for those of a line's beginning.
const SIGNS: [bool; 256] = {
    let mut table = [false; 256];
    let signs = b"*<[]\\`";
    let mut i = 0;
    while i < signs.len() {
        table[signs[i] as usize] = true;
        i += 1;
    }
    table
};

/// The texts of the pages that have a sign which one of our marks could be taken for. A line end parts
/// the runs of a page.
#[derive(Default)]
pub struct Signs(BTreeMap<usize, String>);

impl Signs {
    /// Keeps the runs of a page if there is a star, a hyphen, a bracket or another such sign among them.
    pub fn read<'t>(&mut self, page: usize, runs: impl Iterator<Item = &'t str> + Clone) {
        let ours = |run: &str| {
            run.trim_start().starts_with(['-', '#'])
                || run.bytes().any(|b| SIGNS[usize::from(b)])
                    && (run.contains(['*', '\\', '['])
                        || MARKS.iter().any(|mark| run.contains(mark)))
        };
        if runs.clone().any(ours) {
            let text = self.0.entry(page).or_default();
            for run in runs {
                text.push_str(run);
                text.push('\n');
            }
        }
    }

    /// Writes the blocks of all pages. On the pages in `converted` a backslash before a bar or a number
    /// sign that begins a line is ours.
    pub fn finish(self, doc: &mut Document, converted: &[usize], limit: usize) {
        let mut changed = Vec::new();
        let mut fenced = 0;
        let mut from = 0;
        // The writer of a table whose cells we know has put the marks into them.
        let mut tables = doc.tables.iter().peekable();
        while from < doc.blocks.len() {
            let number = |block: &Block| match block.source {
                Source::Page { page } => Some(page),
                _ => None,
            };
            let page = number(&doc.blocks[from]);
            let to = doc.blocks[from..].iter().take_while(|b| number(b) == page);
            let blocks = from..from + to.count();
            from = blocks.end;
            let Some(page) = page else {
                continue;
            };
            let guarded = converted.binary_search(&page).is_ok();
            let page = Page::new(self.0.get(&page).map_or("", String::as_str), guarded);
            // Such a row of the page itself begins no code.
            let ticks = page.typed[TICKS];
            let least = if ticks {
                crate::markup::fence_width(page.text)
            } else {
                3
            };
            let typed = if ticks {
                page.text.matches("```").count()
            } else {
                0
            };
            let mut lines = Vec::new();
            for at in blocks {
                let block = &doc.blocks[at];
                let Some(text) = doc.content.get(block.start..block.end) else {
                    continue;
                };
                while tables.next_if(|table| table.end_block <= at).is_some() {}
                if tables.peek().is_some_and(|table| table.start_block <= at) {
                    // Their stars stand on the page too, and are not those of another line.
                    if page.starred && text.contains('*') {
                        let cells = text.split('<').map(|part| match part.split_once('>') {
                            Some((tag, words)) if tag.trim_start_matches('/').starts_with('t') => {
                                words
                            }
                            _ => part,
                        });
                        lines.extend(cells.filter(|cell| cell.contains('*')).map(|cell| {
                            let mut line = page.cell(cell);
                            line.known = true;
                            ((at, 0..0), line)
                        }));
                    }
                    continue;
                }
                if block.kind == Kind::Table && block.reading.is_none() {
                    let cells = cells(text).filter(|cell| !marks::fits(&text[cell.clone()]));
                    lines.extend(cells.map(|cell| {
                        let line = page.cell(&text[cell.clone()]);
                        ((at, cell), line)
                    }));
                    continue;
                }
                // The first view can already have enclosed a listing
                // in three ticks. Only change those outer lines if the
                // listing accounts for all literal ticks of the page.
                if ticks
                    && fenced == 0
                    && block.kind == Kind::Text
                    && block.reading.is_none()
                    && let Some(body) = text
                        .strip_prefix("```\n")
                        .and_then(|s| s.strip_suffix("\n```"))
                    && body.matches("```").count() == typed
                    && body.lines().nth(2).is_some()
                {
                    let mut line = page.read(body, None, false);
                    if !line.leads() {
                        line.fence = Some(true);
                        line.rewrap = true;
                        lines.push(((at, 0..text.len()), line));
                        continue;
                    }
                }
                let run = text.len() - text.trim_start_matches('`').len();
                let begins = fenced == 0 && run >= least;
                if begins {
                    fenced = run;
                }
                let code = fenced != 0;
                if code
                    && (!begins || text.len() > run)
                    && text
                        .rsplit('\n')
                        .next()
                        .is_some_and(|end| end.len() >= fenced && end.bytes().all(|b| b == b'`'))
                {
                    fenced = 0;
                }
                let words = matches!(block.kind, Kind::Text | Kind::Heading | Kind::Caption);
                if !words || block.reading.is_some() || !code && clear(text) {
                    continue;
                }
                if code {
                    let inside = code_of(text, begins, fenced == 0);
                    let mut line = page.read(&text[inside.clone()], None, false);
                    // Code can have no link, and the address of one would be lost.
                    let whole = begins && fenced == 0 && line.leads();
                    line.fence = Some(!whole);
                    let place = if whole { 0..text.len() } else { inside };
                    lines.push(((at, place), line));
                    continue;
                }
                let item = |at: usize| {
                    let text = doc
                        .blocks
                        .get(at)
                        .and_then(|b| doc.content.get(b.start..b.end));
                    text.is_some_and(|text| text.trim_start().starts_with("- "))
                };
                let listed = at.checked_sub(1).is_some_and(item) || item(at + 1);
                let level = block.level.filter(|_| block.kind == Kind::Heading);
                let line = page.read(text, level, listed);
                lines.push(((at, 0..text.len()), line));
            }
            page.stars(&mut lines);
            let mut texts = Vec::new();
            for ((at, place), line) in &lines {
                if let Some(written) = line.written() {
                    texts.push((*at, place.clone(), written));
                }
            }
            for same in texts.chunk_by(|a, b| a.0 == b.0) {
                let block = &doc.blocks[same[0].0];
                let text = &doc.content[block.start..block.end];
                let (mut markdown, mut plain) = (String::new(), String::new());
                let mut from = 0;
                for (_, place, (one, other)) in same {
                    markdown.extend([&text[from..place.start], one]);
                    plain.extend([&text[from..place.start], other]);
                    from = place.end;
                }
                markdown.push_str(&text[from..]);
                plain.push_str(&text[from..]);
                changed.push((same[0].0, markdown, plain));
            }
        }
        replace(doc, changed, limit);
    }
}

/// The words of the links in a text, with the length of the `](address)` behind each. `address` gives this
/// length for a text that begins with `[`, and the place where the words end. `typed` tells of the words
/// behind a bracket whether that one is a sign of the page. A link begins at another one, if there is any.
pub(crate) fn links_of(
    text: &str,
    address: impl Fn(&str, usize) -> Option<usize>,
    typed: impl Fn(&str) -> bool,
) -> Vec<(Range<usize>, usize)> {
    let mut found = Vec::new();
    if !text.contains("](") {
        return found;
    }
    let mut open = Vec::new();
    // The words of a link can close a bracket that they do not open: `[].](https://example.org)`.
    let mut closed: Option<usize> = None;
    let mut at = 0;
    while let Some(next) = text[at..].find(['[', ']']) {
        at += next;
        if text[at..].starts_with('[') {
            open.push(at);
        } else if let Some(&last) = open.last().or(closed.as_ref()) {
            let ours = |start: usize| !typed(&text[start + 1..at]);
            if let Some(length) = address(&text[last..], at - last) {
                // Or open one that they do not close: `[Rule 4 [of 5](https://example.org)`. A linked
                // number in brackets of the page is more common: `[[5](https://example.org)]`.
                let mut starts = open.iter().rev().chain(&closed);
                let start = *starts.find(|start| ours(**start)).unwrap_or(&last);
                found.push((start + 1..at, length));
                // No link holds another one.
                open.clear();
                closed = None;
                at += length;
                continue;
            }
            open.pop();
            // Of two pairs the one whose bracket is no sign of the page can begin a link.
            if closed.is_none_or(|before| ours(last) || !ours(before)) {
                closed = Some(last);
            }
        }
        at += 1;
    }
    found
}

/// Puts the new texts into the content, and moves the blocks with it.
fn replace(doc: &mut Document, changed: Vec<(usize, String, String)>, limit: usize) {
    let grown: usize = changed.iter().map(|(_, text, _)| text.len()).sum();
    if changed.is_empty() || doc.content.len() + grown > limit {
        return;
    }
    let content = std::mem::take(&mut doc.content);
    doc.content.reserve(content.len() + 4 * changed.len());
    let mut changed = changed.into_iter().peekable();
    let mut from = 0;
    for (at, block) in doc.blocks.iter_mut().enumerate() {
        doc.content.push_str(&content[from..block.start]);
        from = block.end;
        let old = block.start..block.end;
        block.start = doc.content.len();
        match changed.next_if(|(other, ..)| *other == at) {
            Some((_, markdown, plain)) => {
                doc.content.push_str(&markdown);
                match markdown == plain {
                    true => doc.unescaped.remove(&at),
                    false => doc.unescaped.insert(at, plain),
                };
            }
            None => doc.content.push_str(&content[old]),
        }
        block.end = doc.content.len();
    }
    doc.content.push_str(&content[from..]);
}

/// The lines of a block of code between the rows of ticks that begin and end it.
fn code_of(text: &str, begins: bool, ends: bool) -> Range<usize> {
    let from = match begins {
        true => text.find('\n').map_or(text.len(), |at| at + 1),
        false => 0,
    };
    let to = match ends {
        true => text.trim_end_matches('`').trim_end_matches('\n').len(),
        false => text.len(),
    };
    from..to.max(from)
}

/// Where the cells of a table in Markdown stand, without the rule below the names.
fn cells(text: &str) -> impl Iterator<Item = Range<usize>> + '_ {
    let start = move |line: &str| line.as_ptr() as usize - text.as_ptr() as usize;
    let rule = |line: &str| line.contains("---") && line.trim_matches(['|', '-', ' ']).is_empty();
    let rows = text.split('\n').enumerate();
    let rows = rows.filter(move |(n, line)| *n != 1 || !rule(line));
    rows.flat_map(move |(_, line)| {
        // A bar of the page has a backslash, and no other sign has one: `a\\| b` ends with a bar.
        let mut escaped = false;
        let cells = line.split(move |c: char| {
            let bar = c == '|' && !escaped;
            escaped = c == '\\';
            bar
        });
        cells.map(move |cell| {
            let words = cell.trim();
            let at = start(cell) + cell.len() - cell.trim_start().len();
            at..at + words.len()
        })
    })
}

/// Whether one look tells that a text stays as it is: no sign in it can be a mark, and each line begins
/// with a letter, also behind the mark of an item.
fn clear(text: &str) -> bool {
    text.split('\n').all(|line| {
        let words = line.strip_prefix("- ").unwrap_or(line);
        words.starts_with(char::is_alphabetic) && !line.ends_with("  ") && marks::fits(line)
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Sort {
    Words,
    /// A row of stars, and how many of them stand on the page.
    Stars(usize),
    /// `[` or `<sup>`, and `](address)` or `</sup>`.
    Open,
    Close,
    /// `[^1]`.
    Note,
    /// What stands in front of the text of a line, such as `## `, `  - ` or `[^1]: `.
    Lead,
    Break,
}

/// The text of a block, taken apart.
struct Line<'t> {
    text: &'t str,
    pieces: Vec<(Sort, Range<usize>)>,
    heading: bool,
    /// Whether it is a cell of a table, where a bar needs a backslash.
    cell: bool,
    /// Whether it stands between the ticks of code, and whether these stay.
    fence: Option<bool>,
    /// The original fence was too short for literal ticks.
    rewrap: bool,
    /// Whether its writer has put the marks into it, so that it stays.
    known: bool,
    /// Whether it has to be put together again, wherever its marks stand.
    changed: bool,
}

struct Page<'p> {
    text: &'p str,
    /// Which of the `MARKS` stand on the page itself.
    typed: [bool; MARKS.len()],
    starred: bool,
    /// Whether the reader of this page puts a backslash before a bar or a number sign that begins a line.
    guarded: bool,
    /// The first letters of the runs that begin with a hyphen or a star.
    hyphens: Begun,
    stars: Begun,
    /// Those behind each bracket, once a link asks for them.
    brackets: OnceCell<Begun>,
}

/// The first letters of some runs, in their order.
#[derive(Default)]
struct Begun(Vec<String>);

impl Begun {
    fn read<'t>(words: impl Iterator<Item = &'t str>) -> Self {
        let mut begun: Vec<_> = words.map(Self::first).collect();
        begun.sort_unstable();
        Self(begun)
    }

    fn first(words: &str) -> String {
        let to = words.char_indices().nth(AHEAD);
        let near = &words[..to.map_or(words.len(), |(to, _)| to)];
        letters(near).take(BEHIND).collect()
    }

    fn has(&self, words: &str) -> bool {
        let words = Self::first(words);
        let at = self.0.partition_point(|begun| *begun < words);
        !words.is_empty()
            && self
                .0
                .get(at)
                .is_some_and(|begun| begun.starts_with(&words))
    }
}

impl<'p> Page<'p> {
    fn new(text: &'p str, guarded: bool) -> Self {
        let (mut hyphens, mut stars) = (Vec::new(), Vec::new());
        let mut from = 0;
        for run in text.split('\n') {
            let words = &text[from..];
            from = text.len().min(from + run.len() + 1);
            let begun = match run.trim_start().as_bytes() {
                [b'-', ..] => &mut hyphens,
                [b'*', ..] => &mut stars,
                _ => continue,
            };
            // The words behind the sign are often a run of their own.
            begun.push(words);
        }
        let signs = ['<', ']', '[', '`', '\\'];
        let has = signs.map(|sign| text.contains(sign));
        let typed = MARKS.map(|mark| {
            let sign = signs.iter().position(|sign| mark.starts_with(*sign));
            sign.is_some_and(|sign| has[sign]) && text.contains(mark)
        });
        Self {
            text,
            typed,
            starred: text.contains('*'),
            guarded,
            hyphens: Begun::read(hyphens.into_iter()),
            stars: Begun::read(stars.into_iter()),
            brackets: OnceCell::new(),
        }
    }

    fn brackets(&self) -> &Begun {
        let behind = || {
            let brackets = self.text.match_indices('[');
            Begun::read(brackets.map(|(at, _)| &self.text[at + 1..]))
        };
        self.brackets.get_or_init(behind)
    }

    /// Takes a text apart. `listed`: the blocks beside it are items of a list.
    fn read<'t>(&self, text: &'t str, level: Option<u8>, listed: bool) -> Line<'t> {
        let mut line = Line {
            text,
            pieces: Vec::new(),
            heading: level.is_some(),
            cell: false,
            fence: None,
            rewrap: false,
            known: false,
            changed: false,
        };
        let item = |line: &&str| line.trim_start_matches([' ', '*']).starts_with("- ");
        let listed = listed || text.split('\n').filter(item).count() > 1;
        let mut links = self.links(text).into_iter().peekable();
        let mut start = 0;
        for words in text.split('\n') {
            let end = start + words.len();
            let shown = words.trim_end_matches(' ');
            // Two blanks at the end of a line part it from the next one.
            let stop = match words.len() - shown.len() > 1 {
                true => start + shown.len(),
                false => end,
            };
            let mut from = start;
            let indent = words.len() - words.trim_start_matches(' ').len();
            let inner = &words[indent..];
            let hashes = inner.bytes().take_while(|b| *b == b'#').count();
            // A block that begins with a heading can hold one more.
            let title = match start {
                0 => level.is_some_and(|level| usize::from(level) == hashes),
                _ => level.is_some() && self.guarded && hashes > 0,
            };
            if title && inner[hashes..].starts_with(' ') {
                from += indent + hashes + 1;
            } else if let Some(mark) = self.item(inner, listed) {
                from += indent;
                if mark.start > 0 {
                    // The mark of an item stands before the marks of its words.
                    if indent > 0 {
                        line.pieces.push((Sort::Lead, start..from));
                    }
                    let (stars, words) = (from..from + mark.start, from + mark.end);
                    line.pieces.push((Sort::Lead, stars.end..words));
                    line.pieces.push((Sort::Stars(0), stars));
                    line.changed = true;
                    start = words;
                    from = words;
                } else {
                    from += mark.end;
                }
            } else if let Some(note) = self.note(inner)
                && inner[note..].starts_with(": ")
            {
                from += indent + note + 2;
            }
            from = from.min(end);
            if from > start {
                line.pieces.push((Sort::Lead, start..from));
            } else if self.guards(inner) {
                line.words(start..start + indent);
                line.changed = true;
                from += indent + 1;
            }
            self.inside(&mut line, from..stop.max(from), &mut links);
            if end < text.len() {
                line.pieces.push((Sort::Break, stop.max(from)..end + 1));
            }
            start = end + 1;
        }
        line
    }

    /// Takes the text of a cell apart.
    fn cell<'t>(&self, text: &'t str) -> Line<'t> {
        let mut line = Line {
            text,
            pieces: Vec::new(),
            heading: false,
            cell: true,
            fence: None,
            rewrap: false,
            known: false,
            changed: false,
        };
        let mut links = self.links(text).into_iter().peekable();
        self.inside(&mut line, 0..text.len(), &mut links);
        line
    }

    fn inside(
        &self,
        line: &mut Line,
        range: Range<usize>,
        links: &mut std::iter::Peekable<impl Iterator<Item = (usize, usize)>>,
    ) {
        let text = line.text;
        let bytes = text.as_bytes();
        let (mut from, mut at) = (range.start, range.start);
        while at < range.end {
            let rest = &bytes[at..range.end];
            let sign = |b: &u8| b"*[]<".contains(b) || line.cell && *b == b'\\';
            let Some(next) = rest.iter().position(sign) else {
                break;
            };
            at += next;
            while links.next_if(|(start, _)| *start < at).is_some() {}
            let rest = &text[at..range.end];
            let (sort, length) = if let Some((_, length)) = links.next_if(|(start, _)| *start == at)
            {
                let open = bytes[at] == b'[';
                (if open { Sort::Open } else { Sort::Close }, length)
            } else if bytes[at] == b'*' {
                let row = rest.bytes().take_while(|b| *b == b'*').count();
                (Sort::Stars(0), row)
            } else if line.cell && rest.starts_with("\\|") {
                line.words(from..at);
                line.changed = true;
                from = at + 1;
                at += 2;
                continue;
            } else if line.cell && rest.starts_with("<br>") && !self.typed[END] {
                (Sort::Break, 4)
            } else if let Some(length) = self.note(rest) {
                (Sort::Note, length)
            } else if let Some(length) = self.tag(rest) {
                let end = rest.starts_with("</");
                (if end { Sort::Close } else { Sort::Open }, length)
            } else {
                at += 1;
                continue;
            };
            line.words(from..at);
            line.pieces.push((sort, at..at + length));
            at += length;
            from = at;
        }
        line.words(from..range.end);
    }

    /// Whether a line begins with a backslash of the reader of the page, before a bar or a number sign. Some
    /// lines of that reader stand on pages that another one put together.
    fn guards(&self, line: &str) -> bool {
        let mark = (GUARDS..MARKS.len()).find(|mark| line.starts_with(MARKS[*mark]));
        mark.is_some_and(|mark| self.guarded || !self.typed[mark])
    }

    /// The length of a sign of a note of ours at the start of a text.
    fn note(&self, text: &str) -> Option<usize> {
        let label = text.strip_prefix("[^")?;
        let end = label.find([']', '[', ' ', '\n'])?;
        let whole = text.get(..end + 3)?;
        let typed = self.typed[NOTE] && self.text.contains(whole);
        (end > 0 && whole.ends_with(']') && !typed).then_some(whole.len())
    }

    fn tag(&self, text: &str) -> Option<usize> {
        let at = TAGS.iter().position(|tag| text.starts_with(tag))?;
        (!self.typed[at]).then_some(TAGS[at].len())
    }

    /// Where the links of ours begin and where their words end, with the length of each mark.
    fn links(&self, text: &str) -> Vec<(usize, usize)> {
        let address = |words: &str, at| self.address(words, at);
        let found = links_of(text, address, |words| self.brackets().has(words));
        let marks =
            |(words, length): (Range<usize>, usize)| [(words.start - 1, 1), (words.end, length)];
        found.into_iter().flat_map(marks).collect()
    }

    /// The length of `](https://example.org)` behind the words of a link at the start of a text, if it
    /// does not stand on the page. An address of the page can be the words of a link of ours.
    fn address(&self, text: &str, at: usize) -> Option<usize> {
        let address = text[at..].strip_prefix("](")?;
        let end = address.find(|c: char| c == ')' || c.is_whitespace())?;
        let whole = text[at..].get(..end + 3)?;
        let address = &address[..end];
        if !whole.ends_with(')') || !address.contains(':') || address.contains("](") {
            return None;
        }
        let link = &text[..at + whole.len()];
        let typed = match text[1..at].trim_matches('*') == address {
            true => link,
            false => whole,
        };
        (!self.typed[LINK] || !self.text.contains(typed)).then_some(whole.len())
    }

    /// The mark of an item that a line begins with. Stars of ours can stand before it.
    fn item(&self, line: &str, listed: bool) -> Option<Range<usize>> {
        // Before an amount a hyphen would be read as its sign, so there the mark is a star.
        if let Some(words) = line.strip_prefix("* ")
            && words.starts_with('$')
        {
            return (!self.stars.has(words)).then_some(0..2);
        }
        let mark = line.trim_start_matches('*');
        let stars = line.len() - mark.len();
        let words = mark.trim_start_matches(' ').strip_prefix("- ")?;
        // `- - - cut here - - -` is a line that somebody drew.
        let ours = !words.starts_with("- -") && (listed || !self.hyphens.has(words));
        (ours && (stars == 0 || !self.stars.has(words))).then_some(stars..line.len() - words.len())
    }

    /// Finds the stars of the page in its text. All others are ours.
    fn stars<T>(&self, lines: &mut [(T, Line)]) {
        for (_, line) in lines.iter_mut() {
            line.show_raised();
        }
        if !self.starred {
            return;
        }
        let mut gaps = Gaps::default();
        for (i, (_, line)) in lines.iter().enumerate() {
            gaps.read(i, line);
        }
        let old: Vec<_> = lines.iter().map(|(_, line)| line.level()).collect();
        let (all, mut stars) = shown(self.text);
        // A star that begins a line of the page can be the mark of an item, and we write `- ` for it.
        let mut items: HashMap<String, usize> = HashMap::new();
        for (_, line) in lines.iter() {
            for words in line.items() {
                *items.entry(words).or_default() += 1;
            }
        }
        for star in &mut stars {
            let words = &all[star.at..all.len().min(star.at + BEHIND)];
            let words: String = words.iter().collect();
            star.rows.retain(|row| {
                let mark = row.count == 1 && matches!(row.beside, [None, Some(' ')]);
                let item = items.get_mut(&words).filter(|left| mark && **left > 0);
                item.map(|left| *left -= 1).is_none()
            });
        }
        stars.retain(|star| !star.rows.is_empty());
        let first: Vec<_> = lines.iter().map(|(_, line)| line.first()).collect();
        for (gap, (i, pieces)) in gaps.all.iter().enumerate() {
            let (shown, right) = &first[*i];
            if shown.binary_search(&pieces[0]).is_ok() {
                let count = lines[*i].1.pieces[pieces[0]].1.len();
                let ours = if *right { gaps.stars[gap] - count } else { 0 };
                gaps.first[gap] = Some((count, ours));
            }
        }
        let odd: Vec<bool> = lines.iter().map(|(_, line)| !line.right()).collect();
        let (found, lost) = gaps.pairs(&all, &stars, &odd);
        for same in found.chunk_by(|a, b| a.0 == b.0) {
            if gaps.raised[same[0].0] {
                continue;
            }
            let (i, pieces) = &gaps.all[same[0].0];
            let rows = same.iter().flat_map(|(_, star)| star.rows.iter().copied());
            lines[*i].1.shown(pieces, &rows.collect::<Vec<_>>());
        }
        gaps.lost(&all, &lost, lines);
        for ((_, line), old) in lines.iter_mut().zip(old) {
            // A star that some other pass left out had the letters of one of our marks beside it.
            if old && !line.level() {
                for (sort, _) in &mut line.pieces {
                    if let Sort::Stars(shown) = sort {
                        *shown = 0;
                    }
                }
                line.show_raised();
            }
            for at in line.first().0 {
                line.pieces[at].0 = Sort::Stars(line.pieces[at].1.len());
            }
        }
    }
}

/// The stars of a run between two letters.
struct Star {
    /// The letters before them.
    at: usize,
    rows: Vec<Row>,
    /// The letters of its run before and after them.
    own: [usize; 2],
}

impl Star {
    fn count(&self) -> usize {
        self.rows.iter().map(|row| row.count).sum()
    }
}

/// A row of stars, and what stands before and after it, where the run goes on.
#[derive(Clone, Copy)]
struct Row {
    count: usize,
    beside: [Option<char>; 2],
}

/// The letters of a page, and the stars between them.
fn shown(text: &str) -> (Vec<char>, Vec<Star>) {
    let mut all = Vec::new();
    let mut stars: Vec<Star> = Vec::new();
    for run in text.split('\n').filter(|run| !run.is_empty()) {
        let begin = all.len();
        let known = stars.len();
        let mut from = 0;
        while let Some(next) = run[from..].find('*') {
            let start = from + next;
            all.extend(letters(&run[from..start]));
            from = start + run[start..].bytes().take_while(|b| *b == b'*').count();
            let row = Row {
                count: from - start,
                beside: [run[..start].chars().next_back(), run[from..].chars().next()],
            };
            // The next run can be the next paragraph: `(*)` and `*Ann Lee`.
            match stars[known..]
                .last_mut()
                .filter(|star| star.at == all.len())
            {
                Some(star) => star.rows.push(row),
                None => stars.push(Star {
                    at: all.len(),
                    rows: vec![row],
                    own: [all.len() - begin, 0],
                }),
            }
        }
        all.extend(letters(&run[from..]));
        for star in &mut stars[known..] {
            star.own[1] = all.len() - star.at;
        }
    }
    (all, stars)
}

/// What tells a place: how its stars fit, and the letters before and behind it. One side can be left open.
type Key = (usize, Option<Vec<char>>, Option<Vec<char>>);

/// The marks of the text fit as they stand, or they do not. More than that is a raised row of so many stars.
const EVEN: usize = 0;
const ODD: usize = 1;
const RAISED: usize = 2;
/// So many stars and more: they stand before a blank at the start of a line, and are not ours.
const FIRST: usize = usize::MAX / 2;

/// The places between two letters that have stars.
#[derive(Default)]
struct Gaps {
    /// The text, and its rows of stars there.
    all: Vec<(usize, Vec<usize>)>,
    /// How many stars these are.
    stars: Vec<usize>,
    /// The letters before and after each.
    beside: Vec<(Vec<char>, Vec<char>)>,
    /// Whether it is a raised row, which is one of the page wherever that has it.
    raised: Vec<bool>,
    /// The stars of the first row, if it begins a line and is one of the page, and how many others are ours.
    first: Vec<Option<(usize, usize)>>,
}

impl Gaps {
    fn read(&mut self, i: usize, line: &Line) {
        let mut before: Vec<char> = Vec::new();
        // The places whose letters behind them are not known yet.
        let mut open = self.all.len();
        // The place behind the last letter.
        let mut here = None;
        for (at, (sort, range)) in line.pieces.iter().enumerate() {
            match sort {
                Sort::Stars(_) => {
                    let raised = line.raised(at);
                    let gap = here.filter(|_| !raised).unwrap_or(self.all.len());
                    if gap == self.all.len() {
                        let near = before.len().saturating_sub(FAR);
                        self.all.push((i, Vec::new()));
                        self.stars.push(0);
                        self.beside.push((before[near..].to_vec(), Vec::new()));
                        self.raised.push(raised);
                        self.first.push(None);
                    }
                    self.all[gap].1.push(at);
                    self.stars[gap] += range.len();
                    if !raised {
                        here = Some(gap);
                    }
                }
                Sort::Words => {
                    for letter in letters(&line.text[range.clone()]) {
                        before.push(letter);
                        for (_, after) in &mut self.beside[open..] {
                            after.push(letter);
                        }
                        while self
                            .beside
                            .get(open)
                            .is_some_and(|(_, after)| after.len() == FAR)
                        {
                            open += 1;
                        }
                        here = None;
                    }
                }
                _ => {}
            }
        }
    }

    /// The places that have stars of the page, as far as the letters tell one, and the stars without a
    /// place. `odd`: the texts whose marks do not fit as they stand.
    fn pairs<'s>(
        &self,
        all: &[char],
        stars: &'s [Star],
        odd: &[bool],
    ) -> (Vec<(usize, &'s Star)>, Vec<&'s Star>) {
        let mut search = Search {
            gaps: self,
            all,
            stars,
            places: HashMap::new(),
            used: vec![None; self.all.len()],
            found: Vec::new(),
            placed: vec![false; stars.len()],
            apart: false,
        };
        for (gap, (before, after)) in self.beside.iter().enumerate() {
            let before = last(before, NEAR.min(before.len()));
            let after = after[..NEAR.min(after.len())].to_vec();
            let fit = match self.raised[gap] {
                true => RAISED + self.stars[gap],
                false if odd[self.all[gap].0] => ODD,
                false => EVEN,
            };
            let mut put = |key: Key| search.places.entry(key).or_default().push_back(gap);
            if before.len() == NEAR {
                put((fit, Some(before.clone()), None));
            }
            if after.len() == NEAR {
                put((fit, None, Some(after.clone())));
                if let Some((count, _)) = self.first[gap] {
                    put((FIRST + count, None, Some(after.clone())));
                }
            }
            put((fit, Some(before), Some(after)));
        }
        // First the raised ones, then the places that both sides tell, then those at the start or the end of
        // a text, which have fewer letters beside them. A star that is a run of its own can belong to either
        // side, and can be drawn anywhere: so marks that do not fit without it tell its place.
        let alone = |star: &Star| star.own == [0, 0];
        search.round(0..2 * NEAR + 1, &[RAISED], &|_| true);
        // The star before a note is often a run of its own, and the letters before it are those of the
        // paragraph above.
        for (n, star) in stars.iter().enumerate() {
            if star.own[0] == 0 && all.len() - star.at >= NEAR && !search.placed[n] {
                let after = all[star.at..star.at + NEAR].to_vec();
                search.take(n, vec![(FIRST + star.rows[0].count, None, Some(after))]);
            }
        }
        search.round(NEAR + 1..2 * NEAR + 1, &[ODD, EVEN], &|_| true);
        search.round(0..NEAR + 1, &[ODD, EVEN], &|star| !alone(star));
        search.round(0..NEAR + 1, &[ODD], &alone);
        // Then the stars at an end of their run: other words can stand beside them in the text.
        for (n, star) in stars.iter().enumerate() {
            let mut keys = Vec::new();
            for fit in [ODD, EVEN].into_iter().take(2 - usize::from(alone(star))) {
                if star.own[1] == 0 && star.at >= NEAR {
                    keys.push((fit, Some(last(&all[..star.at], NEAR)), None));
                }
                if star.own[0] == 0 && all.len() - star.at >= NEAR {
                    keys.push((fit, None, Some(all[star.at..star.at + NEAR].to_vec())));
                }
            }
            if !search.placed[n] {
                search.take(n, keys);
            }
        }
        // At last those that a text has without the letters of their run.
        search.apart = true;
        search.round(0..NEAR + 1, &[ODD, EVEN], &|_| true);
        let lost = stars.iter().zip(search.placed);
        let lost = lost.filter_map(|(star, placed)| (!placed).then_some(star));
        search.found.sort_unstable();
        let found = search.found.into_iter().map(|(gap, n)| (gap, &stars[n]));
        (found.collect(), lost.collect())
    }

    /// A raised `1*` is often drawn behind the rest of its line, and has the letters of another place
    /// beside it. So these stars stand where the letters of their own run are beside a row of just as
    /// many stars, in a line whose marks fit better without them.
    fn lost<T>(&self, all: &[char], stars: &[&Star], lines: &mut [(T, Line)]) {
        if stars.is_empty() {
            return;
        }
        let odd: Vec<bool> = lines.iter().map(|(_, line)| !line.right()).collect();
        let odd = |gap: &usize| odd[self.all[*gap].0];
        let mut left: Vec<usize> = (0..self.all.len()).filter(odd).collect();
        let mut places: BTreeMap<usize, Vec<(usize, &Star)>> = BTreeMap::new();
        for star in stars.iter().take(LOST) {
            let [before, after] = star.own.map(|letters| letters.min(NEAR));
            if before + after == 0 {
                continue;
            }
            let before = &all[star.at - before..star.at];
            let after = &all[star.at..star.at + after];
            let place = left.iter().position(|&gap| {
                let (i, pieces) = &self.all[gap];
                let (one, other) = &self.beside[gap];
                one.ends_with(before)
                    && other.starts_with(after)
                    && lines[*i].1.has(pieces, star.rows[0].count)
            });
            if let Some(place) = place {
                let gap = left.remove(place);
                let line = places.entry(self.all[gap].0).or_default();
                line.push((gap, star));
            }
        }
        for (i, found) in places {
            let line = &mut lines[i].1;
            let (old, faults) = (line.pieces.clone(), line.faults());
            for (gap, star) in found {
                line.shown(&self.all[gap].1, &star.rows);
            }
            if line.faults() >= faults {
                line.pieces = old;
            }
        }
    }
}

fn last(letters: &[char], n: usize) -> Vec<char> {
    letters[letters.len() - n..].to_vec()
}

/// The search for the places of the stars of a page.
struct Search<'a> {
    gaps: &'a Gaps,
    /// The letters of the page.
    all: &'a [char],
    stars: &'a [Star],
    places: HashMap<Key, VecDeque<usize>>,
    /// Where the stars that each place has got stand on the page, and how many these are.
    used: Vec<Option<(usize, usize)>>,
    /// The places, each with its star.
    found: Vec<(usize, usize)>,
    placed: Vec<bool>,
    /// Whether a text can end between a star and the letters of its run.
    apart: bool,
}

impl Search<'_> {
    /// Looks for the places that have so many letters beside them, for each star without one.
    fn round(&mut self, lengths: Range<usize>, fits: &[usize], which: &dyn Fn(&Star) -> bool) {
        for length in lengths.rev() {
            for (n, star) in self.stars.iter().enumerate() {
                if self.placed[n] || !which(star) {
                    continue;
                }
                let least = length.saturating_sub(NEAR.min(self.all.len() - star.at));
                let mut sides: Vec<_> = (least..=length.min(NEAR).min(star.at)).collect();
                // A star at the end of its run belongs to the letters before it.
                if star.own[1] == 0 {
                    sides.reverse();
                }
                let mut keys = Vec::with_capacity(sides.len() * fits.len());
                for before in sides {
                    let cut = |n: usize, own: usize| n == 0 && own > 0;
                    if !self.apart
                        && (cut(before, star.own[0]) || cut(length - before, star.own[1]))
                    {
                        continue;
                    }
                    let after = &self.all[star.at..star.at + length - before];
                    let before = last(&self.all[..star.at], before);
                    let more = |fit| if fit == RAISED { star.count() } else { 0 };
                    let key = |fit: &usize| {
                        (fit + more(*fit), Some(before.clone()), Some(after.to_vec()))
                    };
                    keys.extend(fits.iter().map(key));
                }
                self.take(n, keys);
            }
        }
    }

    /// Gives a star the first one of the places with these keys that have most letters beside them as the
    /// page has.
    fn take(&mut self, n: usize, keys: Vec<Key>) {
        let star = &self.stars[n];
        let count = star.count();
        // Two runs can have stars between the same letters, as many as the text has there: those of the
        // next paragraph can have none of their own before them.
        let free = |gap: &usize| {
            let room = |(at, taken)| at == star.at && taken + count <= self.gaps.stars[*gap];
            self.used[*gap].is_none_or(room)
        };
        let alike = |gap: usize| {
            let (before, after) = &self.gaps.beside[gap];
            let same = |(a, b): &(&char, &char)| a == b;
            let left = before.iter().rev().zip(self.all[..star.at].iter().rev());
            let right = after.iter().zip(&self.all[star.at..]);
            left.take_while(same).count() + right.take_while(same).count()
        };
        let mut best: Option<(usize, usize)> = None;
        for key in keys {
            let Some(places) = self.places.get_mut(&key) else {
                continue;
            };
            while places.front().is_some_and(|gap| !free(gap)) {
                places.pop_front();
            }
            let near = places.iter().take(PLACES * PLACES).copied();
            for gap in near.filter(free).take(PLACES) {
                let alike = alike(gap);
                if best.is_none_or(|(most, _)| most < alike) {
                    best = Some((alike, gap));
                }
            }
        }
        if let Some((_, gap)) = best {
            let ours = self.gaps.first[gap].map_or(0, |(_, ours)| ours);
            let taken = self.used[gap].map_or(ours, |(_, taken)| taken);
            self.used[gap] = Some((star.at, taken + count));
            self.found.push((gap, n));
            self.placed[n] = true;
        }
    }
}

/// Bold and italic text that is open.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Open {
    bold: bool,
    italic: bool,
}

impl Open {
    /// All that can be open, each at its number.
    const ALL: [Self; 4] = [
        Self {
            bold: false,
            italic: false,
        },
        Self {
            bold: false,
            italic: true,
        },
        Self {
            bold: true,
            italic: false,
        },
        Self {
            bold: true,
            italic: true,
        },
    ];

    fn number(self) -> usize {
        2 * usize::from(self.bold) + usize::from(self.italic)
    }

    /// What a row of so many stars of ours changes. One row can end marked text and begin the next.
    fn after(self, stars: usize) -> Self {
        let bold = matches!(stars, 2 | 3) || stars == 4 && self.italic;
        let italic = matches!(stars, 1 | 3) || stars == 5 && self.bold;
        Self {
            bold: self.bold ^ bold,
            italic: self.italic ^ italic,
        }
    }

    fn look(self) -> Look {
        Look {
            bold: self.bold,
            italic: self.italic,
            strike: false,
        }
    }
}

impl<'t> Line<'t> {
    /// The first letters of each item.
    fn items(&self) -> impl Iterator<Item = String> + '_ {
        let mark = |(sort, range): &(Sort, Range<usize>)| {
            *sort == Sort::Lead && self.text[range.clone()].ends_with("- ")
        };
        let marks = self.pieces.iter().filter(move |piece| mark(piece));
        marks.map(|(_, range)| {
            let words = &self.text[range.end..];
            let near = words.char_indices().nth(FAR * BEHIND);
            let near = &words[..near.map_or(words.len(), |(at, _)| at)];
            letters(near).take(BEHIND).collect()
        })
    }

    fn words(&mut self, range: Range<usize>) {
        if !range.is_empty() {
            self.pieces.push((Sort::Words, range));
        }
    }

    /// Whether raised or lowered text holds nothing but this row of stars, as the mark of a note.
    fn raised(&self, at: usize) -> bool {
        let is = |at: usize, wanted: Sort| self.pieces.get(at).is_some_and(|p| p.0 == wanted);
        let tag = at.checked_sub(1).filter(|&tag| is(tag, Sort::Open));
        tag.is_some_and(|tag| self.text[self.pieces[tag].1.clone()].starts_with('<'))
            && is(at + 1, Sort::Close)
    }

    /// Such stars are of the page, because text that we mark has words.
    fn show_raised(&mut self) {
        for at in 0..self.pieces.len() {
            if matches!(self.pieces[at].0, Sort::Stars(_)) && self.raised(at) {
                self.pieces[at].0 = Sort::Stars(self.pieces[at].1.len());
            }
        }
    }

    /// Whether a row of stars begins a line and a blank follows it. Marked text of ours begins with its words.
    fn begins(&self, at: usize) -> bool {
        let before = at.checked_sub(1).map(|at| &self.pieces[at].0);
        let (sort, range) = &self.pieces[at];
        *sort == Sort::Stars(0)
            && matches!(before, None | Some(Sort::Break))
            && self.text[range.end..].starts_with(' ')
    }

    /// The rows of stars that begin a line before a blank and fit better as stars of the page, and
    /// whether all others fit as ours then. A note can stand twice in the text and once on the page, or far
    /// from its star.
    fn first(&self) -> (Vec<usize>, bool) {
        let begins: Vec<bool> = (0..self.pieces.len()).map(|at| self.begins(at)).collect();
        if !begins.contains(&true) {
            return (Vec::new(), false);
        }
        // The fewest faults from each piece on, for all that can be open before it.
        let mut rest = vec![Open::ALL.map(|open| usize::from(open != Open::default()))];
        for (piece, begins) in self.pieces.iter().zip(&begins).rev() {
            let behind = rest[rest.len() - 1];
            rest.push(match self.row(piece) {
                Some(row) => Open::ALL.map(|open| {
                    let ours = self.fault(open, &row) + behind[open.after(row.len()).number()];
                    ours.min(if *begins { behind[open.number()] } else { ours })
                }),
                None => behind,
            });
        }
        rest.reverse();
        let mut open = Open::default();
        let mut shown = Vec::new();
        for (at, piece) in self.pieces.iter().enumerate() {
            if let Some(row) = self.row(piece) {
                let next = open.after(row.len());
                let ours = self.fault(open, &row) + rest[at + 1][next.number()];
                match begins[at] && rest[at + 1][open.number()] < ours {
                    true => shown.push(at),
                    false => open = next,
                }
            }
        }
        (shown, rest[0][0] == 0)
    }

    /// These rows of the page stand among the `places`.
    fn shown(&mut self, places: &[usize], rows: &[Row]) {
        let mut rest = Vec::new();
        // A row of just as many stars is the one that is meant, best where the same signs stand beside it.
        let mut left = places;
        for row in rows {
            while let [first, others @ ..] = left
                && self.pieces[*first].0 != Sort::Stars(0)
            {
                left = others;
            }
            let exact = left.iter().take(PLACES).filter(|place| {
                let (sort, range) = &self.pieces[**place];
                *sort == Sort::Stars(0) && range.len() == row.count
            });
            let alike = |place: &usize| {
                let (before, after) = self.beside(&self.pieces[*place].1);
                let same = [before, after].into_iter().zip(row.beside);
                same.filter(|(one, other)| other.is_some() && one == other)
                    .count()
            };
            match exact.max_by_key(|place| (alike(place), std::cmp::Reverse(**place))) {
                Some(&place) => self.pieces[place].0 = Sort::Stars(row.count),
                None => rest.push(*row),
            }
        }
        // Others stand beside marks of ours. A pass before can have left them out.
        for row in rest.into_iter().take(PLACES) {
            let mut count = row.count;
            for &place in places {
                let (before, after) = self.beside(&self.pieces[place].1);
                let same = [before, after].map(|c| c.is_none_or(char::is_whitespace));
                let same = same.iter().zip(row.beside);
                let same = same
                    .into_iter()
                    .all(|(one, other)| other.is_none_or(|other| *one == other.is_whitespace()));
                let (Sort::Stars(shown), range) = &mut self.pieces[place] else {
                    continue;
                };
                if same {
                    let more = count.min(range.len() - *shown);
                    *shown += more;
                    count -= more;
                }
            }
        }
    }

    /// Whether one of these rows has so many stars, and none of them is known to be of the page.
    fn has(&self, places: &[usize], count: usize) -> bool {
        let row = |place: &usize| &self.pieces[*place];
        let mut rows = places.iter().take(PLACES).map(row);
        rows.any(|(sort, range)| *sort == Sort::Stars(0) && range.len() == count)
    }

    fn beside(&self, range: &Range<usize>) -> (Option<char>, Option<char>) {
        let before = self.text[..range.start].chars().next_back();
        (before, self.text[range.end..].chars().next())
    }

    /// The rows of stars of ours: where they stand and how many they are.
    fn rows(&self) -> impl Iterator<Item = Range<usize>> + '_ {
        self.pieces.iter().filter_map(|piece| self.row(piece))
    }

    fn row(&self, (sort, range): &(Sort, Range<usize>)) -> Option<Range<usize>> {
        match sort {
            Sort::Stars(shown) => {
                Some(range.start + shown..range.end).filter(|row| !row.is_empty())
            }
            _ => None,
        }
    }

    /// Whether our stars end all that they begin.
    fn level(&self) -> bool {
        self.end(Open::default()) == Open::default()
    }

    fn end(&self, start: Open) -> Open {
        self.rows().fold(start, |open, row| open.after(row.len()))
    }

    /// What is open at the start. A text that was cut can begin inside of marked text.
    fn start(&self) -> Open {
        let rest = self.end(Open::default());
        if rest == Open::default() {
            return rest;
        }
        match self.wrong(rest) < self.wrong(Open::default()) {
            true => rest,
            false => Open::default(),
        }
    }

    /// How many rows of our stars begin or end marked text where no reader takes them for that.
    fn wrong(&self, start: Open) -> usize {
        let mut open = start;
        let wrong = self.rows().map(|row| {
            let wrong = self.fault(open, &row);
            open = open.after(row.len());
            wrong
        });
        wrong.sum()
    }

    /// One if this row does that.
    fn fault(&self, open: Open, row: &Range<usize>) -> usize {
        let next = open.after(row.len());
        let (begins, ends) = self.sides(row);
        let more = next.bold && !open.bold || next.italic && !open.italic;
        let less = open.bold && !next.bold || open.italic && !next.italic;
        usize::from(more && !begins || less && !ends)
    }

    /// The same, and one more if they do not end all that they begin.
    fn faults(&self) -> usize {
        self.wrong(Open::default()) + usize::from(!self.level())
    }

    /// Whether marked text can begin and end at a row of stars.
    fn sides(&self, row: &Range<usize>) -> (bool, bool) {
        let (before, after) = self.beside(row);
        let one = marks::flanks(b'*', before, after, true);
        let other = marks::flanks(b'*', before, after, false);
        (one.0 && other.0, one.1 && other.1)
    }

    /// Whether every reader takes our stars as they are meant where they stand.
    fn right(&self) -> bool {
        #[derive(PartialEq)]
        enum Held {
            Bold,
            Italic,
            Pair,
        }
        let mut open: Vec<Held> = Vec::new();
        for (sort, range) in &self.pieces {
            match sort {
                Sort::Open => open.push(Held::Pair),
                Sort::Close => {
                    if open.pop() != Some(Held::Pair) {
                        return false;
                    }
                }
                Sort::Lead if !open.is_empty() => return false,
                Sort::Break if self.heading && !open.is_empty() => return false,
                Sort::Stars(shown) if *shown < range.len() => {
                    let row = range.start + shown..range.end;
                    let (begins, ends) = self.sides(&row);
                    let has = |held| open.contains(&held);
                    let is = |held| open.last() == Some(&held);
                    // A row that could do both ends what is open, if that has as many stars. `*` beside `**` and
                    // stars of the page beside ours are read by other rules.
                    let ends = ends
                        && match row.len() {
                            1 => is(Held::Italic) && !has(Held::Bold),
                            2 => is(Held::Bold) && !has(Held::Italic),
                            3 => {
                                let last = open.len().checked_sub(2).map(|n| &open[n..]);
                                last.is_some_and(|last| !last.contains(&Held::Pair))
                            }
                            _ => false,
                        };
                    let free = !has(Held::Bold) && !has(Held::Italic);
                    match row.len() {
                        _ if *shown > 0 => return false,
                        n if ends => open.truncate(open.len() - n.div_ceil(2)),
                        1 if begins && free => open.push(Held::Italic),
                        2 if begins && free => open.push(Held::Bold),
                        3 if begins && free => open.extend([Held::Bold, Held::Italic]),
                        _ => return false,
                    }
                }
                _ => {}
            }
        }
        open.is_empty()
    }

    /// Whether these pieces fall away: `](address)` and the `[` of the next link where only blanks and
    /// marks of ours stand between two pieces of one link.
    fn joints(&self) -> HashSet<usize> {
        let mut gone = HashSet::new();
        // The end of the last link, if nothing else was read since.
        let mut last: Option<usize> = None;
        let mut open = None;
        for (at, (sort, range)) in self.pieces.iter().enumerate() {
            let words = &self.text[range.clone()];
            match sort {
                Sort::Open if words == "[" => open = Some((at, last.take())),
                Sort::Close if words.starts_with(']') => {
                    if let Some((begin, Some(end))) = open.take()
                        && self.text[self.pieces[end].1.clone()] == *words
                    {
                        gone.extend([begin, end]);
                    }
                    last = Some(at);
                }
                Sort::Break if self.heading => last = None,
                Sort::Stars(0) | Sort::Break => {}
                Sort::Words if words.trim().is_empty() => {}
                _ => last = None,
            }
        }
        gone
    }

    /// Whether a link has other words than its address, so that nobody could read this without it.
    fn leads(&self) -> bool {
        let joints = self.joints();
        let mut words = String::new();
        for (at, (sort, range)) in self.pieces.iter().enumerate() {
            let piece = &self.text[range.clone()];
            match sort {
                _ if joints.contains(&at) => {}
                Sort::Open => words.clear(),
                Sort::Words => words.extend(letters(piece)),
                Sort::Close if piece.starts_with(']') => {
                    let address: String = letters(piece).collect();
                    let told = address.contains(&words) || words.contains(&address);
                    if words.is_empty() || !told {
                        return true;
                    }
                }
                _ => {}
            }
        }
        false
    }

    /// The text of code, where no sign is a mark: it has none of ours.
    fn bare(&self) -> String {
        let mut text = String::with_capacity(self.text.len());
        for (sort, range) in &self.pieces {
            let words = &self.text[range.clone()];
            text.push_str(match sort {
                Sort::Stars(shown) => &words[..*shown],
                Sort::Open | Sort::Close => "",
                _ => words,
            });
        }
        text
    }

    /// The Markdown of the text and what a search gets of it, if they are not the old text.
    fn written(&self) -> Option<(String, String)> {
        if self.known {
            return None;
        }
        let written = self.marked();
        let text = written.as_ref().map_or(self.text, |(markdown, _)| markdown);
        // Viewers see no table there, but programs that look for tables line by line do.
        let bar = |line: &str| line.trim_start().starts_with('|');
        if self.cell || self.fence == Some(true) || !text.split('\n').any(bar) {
            return written;
        }
        let lines = text.split('\n').map(|line| match bar(line) {
            true => line.replacen('|', "\\|", 1),
            false => line.to_owned(),
        });
        let markdown = lines.collect::<Vec<_>>().join("\n");
        let plain = written.map_or_else(|| self.text.to_owned(), |(_, plain)| plain);
        Some((markdown, plain))
    }

    fn marked(&self) -> Option<(String, String)> {
        if self.fence == Some(true) {
            let text = self.bare();
            if self.rewrap {
                let mark = crate::markup::fence(&text);
                let block = format!("{mark}\n{text}\n{mark}");
                return Some((block.clone(), block));
            }
            return (text != self.text).then(|| (text.clone(), text));
        }
        let (place, bars): (_, fn(String) -> String) = match self.cell {
            true => (Place::Inside, |text| text.replace('|', "\\|")),
            false => (Place::Lines, |text| text),
        };
        let joints = self.joints();
        if self.fence.is_none() && !self.changed && joints.is_empty() && self.right() {
            let own = self.pieces.iter().filter(|(sort, _)| match sort {
                Sort::Words => false,
                Sort::Stars(shown) => *shown == 0,
                _ => true,
            });
            let own: Vec<_> = own.map(|(_, range)| range.clone()).collect();
            return marks::written(self.text, &own, place);
        }
        let mut open = self.start();
        let mut parts = Vec::new();
        for (at, (sort, range)) in self.pieces.iter().enumerate() {
            let words = &self.text[range.clone()];
            parts.push(match sort {
                _ if joints.contains(&at) => continue,
                Sort::Words => Part::Words(words.into(), open.look()),
                Sort::Stars(shown) => {
                    if *shown > 0 {
                        parts.push(Part::Words(words[..*shown].into(), open.look()));
                    }
                    open = open.after(words.len() - shown);
                    continue;
                }
                Sort::Open => Part::Open(words.into()),
                Sort::Close => Part::Close(words.into()),
                Sort::Note => Part::Mark(words.into()),
                Sort::Lead => Part::Lead(words.into()),
                // A heading ends with its line.
                Sort::Break if self.heading => Part::Lead(words.into()),
                Sort::Break if self.fence.is_some() => Part::Mark("  \n".into()),
                Sort::Break => Part::Mark(words.into()),
            });
        }
        let field = emphasis::join(parts);
        let (text, own) = marks::parts(&field);
        let (markdown, plain) = match marks::written(&text, &own, place) {
            None => (bars(text.clone().into_owned()), bars(text.into_owned())),
            Some((markdown, plain)) => (bars(markdown), bars(plain)),
        };
        let same = markdown == self.text && plain == self.text && self.fence.is_none();
        (!same).then_some((markdown, plain))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use doctwill_core::{Builder, Format};

    /// The blocks of a page with these runs.
    fn page(runs: &[&str], blocks: &[&str], bars: bool) -> Document {
        let path = std::path::Path::new("a.pdf");
        let mut out = Builder::new(path, Format::Pdf, &[], Default::default()).unwrap();
        for text in blocks {
            let level = text.bytes().take_while(|b| *b == b'#').count() as u8;
            let kind = match text.bytes().next() {
                Some(b'#') => Kind::Heading,
                Some(b'|') => Kind::Table,
                _ => Kind::Text,
            };
            let level = Some(level).filter(|level| *level > 0);
            out.block(text, kind, Source::Page { page: 1 }, level)
                .unwrap();
        }
        let mut signs = Signs::default();
        signs.read(1, runs.iter().copied());
        let converted: &[usize] = if bars { &[1] } else { &[] };
        signs.finish(&mut out.doc, converted, usize::MAX);
        out.doc
    }

    fn blocks(doc: &Document) -> Vec<&str> {
        doc.blocks
            .iter()
            .map(|b| &doc.content[b.start..b.end])
            .collect()
    }

    /// The Markdown of one block that has only marks of ours.
    fn ours(text: &str) -> String {
        blocks(&page(
            &["No signs here."],
            &["Before", text, "After"],
            false,
        ))[1]
            .to_owned()
    }

    #[test]
    fn a_star_before_a_note_stays() {
        for (runs, text, wanted) in [
            (
                &[
                    "Vienna ",
                    "* ",
                    "Submitted by the Natural Resources Canada",
                    " ",
                ][..],
                "* **Submitted by the Natural Resources Canada**",
                r"\* **Submitted by the Natural Resources Canada**",
            ),
            (
                &[
                    "article* ",
                    "*",
                    "One member had challenges calling into that ",
                    "meeting ",
                ],
                "* *One member had challenges calling into that meeting*",
                r"\* *One member had challenges calling into that meeting*",
            ),
            (
                &[
                    "COLECTIVO",
                    "* ",
                    "*",
                    "Gloria Mabel Carrillo",
                    ". ",
                    "Profesora ",
                ],
                "* *Gloria Mabel Carrillo. Profesora*",
                r"\* *Gloria Mabel Carrillo. Profesora*",
            ),
            (
                &[
                    "je ",
                    "**",
                    " ",
                    "ili prirodna pozadina koncentracije ",
                    " ",
                ],
                "** *ili prirodna pozadina koncentracije*",
                // No reader takes two stars before a blank for a mark.
                "** *ili prirodna pozadina koncentracije*",
            ),
            (
                &[
                    "Indicates where a score has been",
                    "*",
                    "** No score for these years.",
                    "suppressed",
                ],
                "* Indicates where a score has been suppressed",
                r"\* Indicates where a score has been suppressed",
            ),
        ] {
            assert_eq!(
                blocks(&page(runs, &["Before", text, "After"], false))[1],
                wanted
            );
        }
        // The star of the line above, which ends its words, and the one before the note
        let runs = [
            "The Committee voted 6-0 in favor of this article* ",
            "*",
            "One member had challenges",
        ];
        let texts = [
            "*The Committee voted 6-0 in favor of this article**",
            "* *One member had challenges*",
        ];
        let doc = page(&runs, &texts, false);
        let wanted = [
            r"*The Committee voted 6-0 in favor of this article\**",
            r"\* *One member had challenges*",
        ];
        assert_eq!(blocks(&doc), wanted);
        // Two rows between the same letters: each stands before its own note.
        let runs = [
            "Indicates where a score has been suppressed",
            "*",
            "** No score for these years.",
        ];
        let texts = [
            "** No score for these years.",
            "* Indicates where a score has been suppressed",
        ];
        let wanted = [
            "** No score for these years.",
            r"\* Indicates where a score has been suppressed",
        ];
        assert_eq!(blocks(&page(&runs, &texts, false)), wanted);
        // Two notes in one block, whose stars the page has elsewhere
        let text = "* Note one of the table\n* Note two of the table";
        let doc = page(
            &["one of the table", "*", "* 12", "two of the"],
            &[text],
            false,
        );
        let both = "\\* Note one of the table\n\\* Note two of the table";
        assert_eq!(blocks(&doc), [both]);
        // The page has the star once, and a cell and the text have the note.
        let runs = ["* Number and kind of packages; description  ", "Signature"];
        let note = "* Number and kind of packages; description";
        for block in &blocks(&page(&runs, &[note, "Between", note], false))[..] {
            assert!(!block.starts_with([' ', '*']), "{block}");
        }
    }

    #[test]
    fn a_link_begins_at_the_bracket_that_is_no_sign_of_the_page() {
        let link = "](https://example.org/a)";
        for (page_text, before, label, after, wanted) in [
            (
                "See Rules (see [4] and [5, he said",
                "See ",
                "Rules (see [4] and [5",
                ", he said",
                r"Rules (see \[4\] and \[5",
            ),
            (
                "See Rules] and [4] of, he said",
                "See ",
                "Rules] and [4] of",
                ", he said",
                r"Rules\] and \[4\] of",
            ),
            (
                "See a list ![4 of, he said",
                "See ",
                "a list ![4 of",
                ", he said",
                r"a list !\[4 of",
            ),
            // The number of a note is the link, and its brackets stand around it.
            ("as in [5] and [5, 7]", "as in [", "5", "] and [5, 7]", "5"),
            ("as in [5, 7] of Lee", "as in [5, ", "7", "] of Lee", "7"),
        ] {
            let text = format!("{before}[{label}{link}{after}");
            let doc = page(&[page_text], &["Before", &text, "After"], false);
            assert_eq!(blocks(&doc)[1], format!("{before}[{wanted}{link}{after}"));
        }
    }

    #[test]
    fn an_item_without_words_ends_with_its_line() {
        for text in ["- *one*\n-   \n- two", "-   \n*one*", "- *one*\n-   \ntwo"] {
            assert_eq!(ours(text), text);
        }
    }

    #[test]
    fn our_marks_stand_where_a_reader_takes_them_for_marks() {
        for (text, wanted) in [
            // Right where they are.
            (
                "**Bold** and *italic*, ***both***.",
                "**Bold** and *italic*, ***both***.",
            ),
            ("## **2.** Methods *in vivo*", "## **2.** Methods *in vivo*"),
            // Beside a blank, or inside of a word.
            (
                "22.* From a Logical Point of View,* pp. 127",
                "22. *From a Logical Point of View,* pp. 127",
            ),
            (
                "*our release, your* way out.",
                "*our release, your* way out.",
            ),
            (
                "our release, your* way out.*",
                "our release, your *way out.*",
            ),
            (
                "➔** Fachabteilung Gesundheit**",
                "➔ **Fachabteilung Gesundheit**",
            ),
            (
                "**Keywords***: Emotions, Patience*",
                "**Keywords**: *Emotions, Patience*",
            ),
            ("**AMERICAN*** (continued)*", "**AMERICAN** *(continued)*"),
            // One row that ends one look and begins the next.
            (
                "***Remarque :****Vous pouvez*",
                "***Remarque** :Vous pouvez*",
            ),
            (
                "***Trogoderma variabile***** Ballion, 1787**",
                "***Trogoderma variabile* Ballion, 1787**",
            ),
            ("**one****two**", "**onetwo**"),
            // Cut from the block before or behind.
            (
                "*Manual of Basic Neuropathology ...",
                "*Manual of Basic Neuropathology ...*",
            ),
            ("of the title.* And more", "*of the title.* And more"),
            // Before the mark of an item.
            ("**- **11:59 p.m.", "- 11:59 p.m."),
            (
                "*- *AASB 9\n  **- one** and two",
                "- AASB 9\n  - **one** and two",
            ),
            (
                "- **for *keys,* and\n**- **for codes**",
                "- **for *keys,* and**\n- **for codes**",
            ),
            (
                "- *as needed.\n*  - ***Read** more*",
                "- *as needed.*\n  - ***Read** more*",
            ),
            // Around links and raised text.
            (
                "**[the site**](https://a.example/x)",
                "[**the site**](https://a.example/x)",
            ),
            (
                "H<sub>2</sub>O and* i<sup>th</sup>* item",
                "H<sub>2</sub>O and *i<sup>th</sup>* item",
            ),
            // These could also begin marked text. They end what is open, so they are right.
            (
                "the *E<sub>y</sub>*(*x*,*y*) of it",
                "the *E<sub>y</sub>*(*x*,*y*) of it",
            ),
            (
                "**r<sup>2</sup>**, *n<sub>i</sub>*(**2**)",
                "**r<sup>2</sup>**, *n<sub>i</sub>*(**2**)",
            ),
        ] {
            assert_eq!(ours(text), wanted, "{text}");
        }
    }

    #[test]
    fn the_pieces_of_a_link_are_one_link() {
        let one = "](https://a.example/x)";
        let other = "](https://b.example/y)";
        for (text, wanted) in [
            (
                format!("See [the{one} [report{one}."),
                format!("See [the report{one}."),
            ),
            (
                format!("[the{one} **[big**{one}** [report**{one}"),
                format!("[the **big report**{one}"),
            ),
            (
                format!("[first line{one}\n[second line{one}"),
                format!("[first line\nsecond line{one}"),
            ),
            // Two addresses, or words between them.
            (
                format!("[one{one} [two{other}"),
                format!("[one{one} [two{other}"),
            ),
            (
                format!("[one{one}, [two{one}"),
                format!("[one{one}, [two{one}"),
            ),
            (
                format!("- [one{one}\n- [two{one}"),
                format!("- [one{one}\n- [two{one}"),
            ),
            (
                format!("[[1]{one}[[2]{one}"),
                format!("[\\[1\\]\\[2\\]{one}"),
            ),
            // A bracket that the words only close.
            (
                format!("Read [[https://a.example/x{one}[].{one}"),
                format!("Read [[https://a.example/x\\].{one}"),
            ),
            (
                format!("[a] and [b] c{one}"),
                format!("[a] and [b\\] c{one}"),
            ),
        ] {
            assert_eq!(ours(&text), wanted, "{text}");
        }
    }

    #[test]
    fn a_star_of_the_page_stays_a_star() {
        // Between the letters of two lines stands a star of each.
        let runs = [
            "A second species (*)",
            "*Ann Lee and **Bo Orr",
            "One way (*)",
            "*Ann Lee",
        ];
        let texts = [
            "A second species (*)",
            "*Ann Lee and **Bo Orr",
            "One way (*) *Ann Lee",
        ];
        assert_eq!(blocks(&page(&runs, &texts, false)), texts);
        // The second star is a run of its own.
        assert_eq!(
            blocks(&page(
                &["In the old book*", "*", " Compare the ", "new", " one"],
                &["In the old book*", "* Compare the **new** one"],
                false
            )),
            ["In the old book*", "\\* Compare the **new** one"]
        );
        // So is this one, between a text in italics and a note, and this between a star of a cell and a note
        // that ends with the same word.
        assert_eq!(
            blocks(&page(
                &["34057, Korea", "*", "Corresponding author"],
                &["*Daejeon 34057, Korea*", "*Corresponding author"],
                false
            )),
            ["*Daejeon 34057, Korea*", "*Corresponding author"]
        );
        assert_eq!(
            blocks(&page(
                &["SHIFT + SAT*", "* ", "Press", " the key ", "SAT."],
                &["SHIFT + SAT*", "* **Press** the key **SAT.**"],
                false
            )),
            ["SHIFT + SAT*", "\\* **Press** the key **SAT.**"]
        );
        // A line of stars before a note in bold italics.
        assert_eq!(
            blocks(&page(
                &["the property.", "* * * * *", "Note: The reader"],
                &["the property.", "* * * * *", "***Note: The reader***"],
                false
            )),
            ["the property.", "\\* * * * *", "***Note: The reader***"]
        );
        let read =
            |runs: &[&str], text: &str| blocks(&page(runs, &["Before", text], false))[1].to_owned();
        let runs = ["(15) = (12)*(13)*(14)", "Total"];
        assert_eq!(
            read(&runs, "(15) = (12)*(13)*(14)"),
            "(15) = (12)\\*(13)\\*(14)"
        );
        assert_eq!(
            read(&runs, "**(15) = (12)*(13)*(14)** *Total*"),
            "**(15) = (12)\\*(13)\\*(14)** *Total*"
        );
        let runs = ["Yield", "*p < 0.05, **p < 0.01", "***p < 0.001"];
        assert_eq!(
            read(&runs, "**Yield** *p < 0.05, **p < 0.01 ***p < 0.001"),
            "**Yield** *p < 0.05, **p < 0.01 ***p < 0.001"
        );
        // Two rows between the same letters: the signs beside them tell which is ours.
        assert_eq!(
            read(&["a = (12", ")*(13)", "b"], "a = (12*)*(13)* b"),
            "a = (12)*\\*(13)* b"
        );
        assert_eq!(
            read(&["see \\* not a star"], "see *\\* not a star*"),
            "see *\\\\\\* not a star*"
        );
        // Bold words follow on a star that ends its line.
        let lines = ["Costs of the harbour*", "Lines (12)*(13)"];
        assert_eq!(
            blocks(&page(
                &lines,
                &["# Costs of the harbour*", "**Lines (12)*(13)**"],
                false
            )),
            ["# Costs of the harbour*", "**Lines (12)*(13)**"]
        );
        // The mark of a note beside bold words, and a line of stars.
        assert_eq!(
            read(&["Revenue", "*", "in 2024"], "**Revenue*** in 2024"),
            "**Revenue\\*** in 2024"
        );
        assert_eq!(read(&["*****"], "*****"), "\\*****");
        // Drawn behind the whole line, at their words in the text.
        let runs = ["Ann Lee", ", Bo Day", ", Cy Fox", "1*", "2", "3*"];
        for text in [
            "Ann Lee<sup>1*</sup>, Bo Day<sup>2</sup>, Cy Fox",
            "Ann Lee<sup>1*</sup>, Bo Day<sup>2</sup>, Cy Fox<sup>3*</sup>",
        ] {
            assert_eq!(read(&runs, text), text);
        }
        assert_eq!(
            read(&["Table", " is", "1*"], "*Table 1* is"),
            "*Table 1* is"
        );
        // Drawn behind the next line, whose last letters are those of bold words elsewhere.
        let runs = ["Onions", "Tall burger ", "Bacon, onions", "* ", "13.99"];
        let texts = [
            "**Onions** 1.99",
            "**Tall burger *** 13.99",
            "Bacon, onions",
        ];
        assert_eq!(
            blocks(&page(&runs, &texts, false)),
            [
                "**Onions** 1.99",
                "**Tall burger \\*** 13.99",
                "Bacon, onions"
            ]
        );
        // Raised, as the marks of notes: beside bold words of its own text, not at the start of the next,
        // and two of them between the same letters, one at the start of the note.
        let runs = [
            "H1 [dB]", "*", "H2 [dB]", "**", "Loss", "of sound", "***", "Test",
        ];
        let texts = [
            "**H1 [dB]**<sup>*</sup>",
            "**H2 [dB]**<sup>**</sup>",
            "**Loss of sound**<sup>***</sup>",
            "**Test**",
        ];
        assert_eq!(blocks(&page(&runs, &texts, false)), texts);
        let runs = ["Ann Lee", "*", "—", "Bo Orr", "*", "*", "Harbour office"];
        let texts = [
            "**Ann Lee**<sup>*</sup> — **Bo Orr**<sup>*</sup>",
            "* Harbour office",
        ];
        assert_eq!(
            blocks(&page(&runs, &texts, false)),
            [
                "**Ann Lee**<sup>\\*</sup> — **Bo Orr**<sup>\\*</sup>",
                "\\* Harbour office"
            ]
        );
        let runs = ["∂", "t", "*", "C", "(z)", "*"];
        let texts = ["∂*t*<sup>*</sup>", "*C*(z)<sup>*</sup>"];
        assert_eq!(blocks(&page(&runs, &texts, false)), texts);
        // The star of an item, for which we write a hyphen.
        assert_eq!(
            read(
                &["* Law of 2004", "* Law and practice"],
                "- *Law of 2004*\n- *Law and practice*"
            ),
            "- *Law of 2004*\n- *Law and practice*"
        );
        // Read in another order, and left out by a pass before.
        assert_eq!(
            read(&["Notes", "*Excluding tax", "Page 4"], "*Excluding tax"),
            "*Excluding tax"
        );
        assert_eq!(
            read(&["* Summary *", "of the year"], "**Summary** of the year"),
            "**Summary** of the year"
        );
    }

    #[test]
    fn signs_of_the_page_get_a_backslash_where_a_reader_would_take_them() {
        let read =
            |runs: &[&str], text: &str| blocks(&page(runs, &["Before", text], false))[1].to_owned();
        for text in [
            "Join <Your Brand> now",
            "x <b and c> y",
            "see <https://a.example>",
        ] {
            assert_eq!(read(&[text], text), text.replacen('<', "\\<", 1));
        }
        for text in ["a < b and 0 <a<800", "snake_case and 5 * 3", "R&D at 5 °C"] {
            assert_eq!(read(&[text], text), text);
        }
        assert_eq!(read(&["___________"], "___________"), "\\___________");
        assert_eq!(read(&["1986. A year"], "1986. A year"), "1986\\. A year");
        let line = "- ".repeat(40) + "cut here";
        assert_eq!(read(&[&line], &line), format!("\\{line}"));
        // Links and tags that the page itself shows.
        assert_eq!(
            read(
                &["[a](http://b.example) and <sup>"],
                "[a](http://b.example) and <sup>"
            ),
            "\\[a\\](http://b.example) and \\<sup>"
        );
        // A star of ours is the mark of an item where a hyphen would be read as the sign of an amount.
        assert_eq!(read(&["•", "$5.50 due"], "* $5.50 due"), "* $5.50 due");
        assert_eq!(read(&["* $5.50 due"], "* $5.50 due"), "\\* $5.50 due");
        // A minus of the page, and a bullet that we write as one.
        assert_eq!(read(&["-", "25 °C"], "- 25 °C"), "\\- 25 °C");
        assert_eq!(read(&["• 25 °C"], "- 25 °C"), "- 25 °C");
        assert_eq!(
            read(&["- 25 °C", "- 30 °C"], "- 25 °C\n- 30 °C"),
            "- 25 °C\n- 30 °C"
        );
        // An address of the page that we made a link of, and a row of ticks.
        assert_eq!(
            read(
                &["[a](http://b.example) here"],
                "[a]([http://b.example](http://b.example)) here"
            ),
            "\\[a\\]([http://b.example](http://b.example)) here"
        );
        assert_eq!(read(&["```", "Text"], "```"), "\\`\\`\\`");
        // The converter puts a backslash before a bar and a number sign.
        for text in ["| a | b", "# of units"] {
            let guarded = format!("\\{text}");
            for converted in [true, false] {
                let doc = page(&[text], &[&guarded], converted);
                assert_eq!(blocks(&doc), [guarded.as_str()]);
                assert_eq!(doc.unescaped[&0], text);
            }
            // The page has this one itself.
            let doc = page(&[&guarded], &[&guarded], false);
            assert_eq!(blocks(&doc), [format!("\\{guarded}")]);
        }
    }

    #[test]
    fn code_has_no_marks() {
        let read = |runs: &[&str], blocks_of_page: &[&str]| {
            blocks(&page(runs, blocks_of_page, true)).join("|")
        };
        for (page, text, wanted) in [
            (
                &["int *p = a*b;", "# end"][..],
                "```\n**int *p = a*b;**\n\\# end\n```",
                "```\nint *p = a*b;\n# end\n```",
            ),
            (
                &["See http://a.example now"],
                "```\nSee [http://a.example](http://a.example) now\n```",
                "```\nSee http://a.example now\n```",
            ),
            (
                &["get(http://a.example);"],
                "```\n[get(http://a.example);](http://a.example)\n```",
                "```\nget(http://a.example);\n```",
            ),
            // Code can have no link. The address of this one stands nowhere else.
            (
                &["Order form", "No 5"],
                "```\n[**Order form**](http://a.example/x)\nNo 5\n```",
                "[**Order form**](http://a.example/x)  \nNo 5",
            ),
            (
                &[],
                "```\n[](http://a.example/x)\n```",
                "[](http://a.example/x)",
            ),
        ] {
            assert_eq!(read(page, &[text]), wanted);
        }
        let text = ["```\n**a**", "b*c **d**", "*e*\n```", "*f*"];
        assert_eq!(
            read(&["a", "b*c d", "e", "f"], &text),
            "```\na|b*c d|e\n```|*f*"
        );
    }

    #[test]
    fn a_search_gets_the_words_without_backslashes() {
        let doc = page(
            &["(12)*(13)*(14)", "sum"],
            &["(12)*(13)*(14) **sum**", "Next"],
            false,
        );
        assert_eq!(blocks(&doc), ["(12)\\*(13)\\*(14) **sum**", "Next"]);
        assert_eq!(
            doc.unescaped.get(&0).map(String::as_str),
            Some("(12)*(13)*(14) **sum**")
        );
    }

    #[test]
    fn each_cell_of_a_table_is_a_text_of_its_own() {
        let table = "| (12)*(13)*(14) | **Net*** income |\n| --- | --- |\n\
                     | a \\| b <x> | **one**<br>** two** |\n| C:\\new | *cut |";
        let runs = [
            "(12)*(13)*(14)",
            "Net",
            "*",
            "income",
            "a | b <x>",
            "one",
            "two",
            "C:\\new",
            "cut",
        ];
        let doc = page(&runs, &[table, "End"], false);
        assert_eq!(
            blocks(&doc)[0],
            "| (12)\\*(13)\\*(14) | **Net\\*** income |\n| --- | --- |\n\
             | a \\| b \\<x> | **one<br> two** |\n| C:\\new | *cut* |"
        );
        // In what a search gets, a backslash stands only before a bar and between a star and our marks.
        assert_eq!(
            doc.unescaped[&0],
            "| (12)*(13)*(14) | **Net\\*** income |\n| --- | --- |\n\
             | a \\| b <x> | **one<br> two** |\n| C:\\new | *cut* |"
        );
        // A second row that is no rule, and a table whose cells need nothing.
        let doc = page(
            &runs,
            &["| a*b*c |\n| d*e*f |", "| a | b |\n|---|---|"],
            false,
        );
        assert_eq!(blocks(&doc)[1], "| a | b |\n|---|---|");
        assert!(!doc.unescaped.contains_key(&1));
    }

    #[test]
    fn a_heading_ends_with_its_line() {
        for (text, wanted) in [
            ("# Safety\nThe team worked.", "# Safety\nThe team worked."),
            (
                "# **Safety\nThe team** worked.",
                "# **Safety**\n**The team** worked.",
            ),
            (
                "# [A](http://a.example)\n[B](http://a.example)",
                "# [A](http://a.example)\n[B](http://a.example)",
            ),
        ] {
            assert_eq!(ours(text), wanted);
        }
        // One more heading in the same block.
        let text = "## Fair* of the town\n### In the *square";
        let doc = page(&["Fair* of the town", "In the *square"], &[text], true);
        assert_eq!(blocks(&doc), [text]);
    }

    #[test]
    fn a_file_cannot_make_it_slow() {
        for piece in [
            "*",
            "* a",
            "a*",
            "**a* ",
            "[a](https://a.example/x)",
            "[",
            "](x:y)",
            "<sup>",
            "<sup>*</sup>",
            "a<sup>*</sup> ",
            "- 5\n",
            "*\n",
        ] {
            let growth = crate::effort::growth(2_000, |count| {
                let text = piece.repeat(count);
                let runs: Vec<&str> = text.split_inclusive(' ').collect();
                page(&runs, &[text.trim(), "End"], false);
            });
            assert!(growth < 10.0, "{piece}: {growth}");
        }
    }
}
