//! Construct citable line spans without duplicating the text in each block.
use doctwill_core::{Builder, Error, Kind, Result, Source, comments::Comments};
use regex::Regex;
use std::iter::{Enumerate, Peekable};
use std::str::Split;
use std::sync::LazyLock;

mod drawn;
mod markdown;
mod plain;
pub use markdown::front_matter;

type Lines<'a> = Peekable<Enumerate<Split<'a, char>>>;

/// The number of words between white space.
fn words(text: &str) -> usize {
    if !text.is_ascii() {
        return text.split_whitespace().count();
    }
    let space = |b: u8| matches!(b, b' ' | b'\t'..=b'\r');
    let text = text.as_bytes();
    let first = usize::from(text.first().is_some_and(|b| !space(*b)));
    let next = text.get(1..).unwrap_or_default();
    let pairs = text.iter().zip(next);
    first + pairs.filter(|(a, b)| space(**a) & !space(**b)).count()
}

/// Whether every letter of a line is a capital, and there is one.
fn capitals(line: &str) -> bool {
    let mut upper = false;
    for c in line.chars().filter(|c| c.is_alphabetic()) {
        if !c.is_uppercase() {
            return false;
        }
        upper = true;
    }
    upper
}

/// A line of capitals that stands alone: after a blank line, before one if it
/// is indented, and not one of several such lines in a row. Lines that read as
/// code, grammar, tables or sentences stay text, and so do letters without a
/// case, such as Chinese with an acronym in it.
fn uppercase_heading(previous: Option<&str>, line: &str, next: Option<&str>) -> bool {
    let text = line.trim();
    let blank = |line: Option<&str>| line.is_none_or(|l| l.trim().is_empty());
    let word = || {
        text.split(|c: char| !c.is_alphabetic())
            .any(|word| word.chars().count() >= 3)
    };
    // The cheap tests come first: most lines follow another line.
    blank(previous)
        && capitals(text)
        && text.chars().count() < 99
        && word()
        && (blank(next) || !line.starts_with(char::is_whitespace))
        && !next.is_some_and(capitals)
        && !line.contains('\t')
        && !text.contains("  ")
        && !text.contains(['=', '<', '>', '{', '}', '|', '[', ']', '"', '#'])
        && !text.ends_with(['.', ',', ';'])
}

static LINKS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[[^\]]+\]\([^)]+\)").unwrap());
static IMAGES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"!\[[^\]]*\]\([^)]+\)").unwrap());

/// Where a text ends that needs more than there is.
#[derive(Debug)]
pub struct End {
    /// How many lines are read.
    pub lines: usize,
    /// What the next one needs more of.
    pub limit: Error,
}

/// What is counted while the lines are read.
#[derive(Default)]
struct Count {
    lines: usize,
    headings: usize,
}

/// Writes the lines of a text, down to the last that the limits have room for.
pub fn text(out: &mut Builder, input: &str, markdown: bool) -> Result<Option<End>> {
    let first = out.doc.blocks.len();
    let mut count = Count::default();
    let limit = match write(out, input, markdown, &mut count) {
        Ok(()) => None,
        Err(limit @ Error::Limit("max_blocks" | "max_output_bytes", _)) => Some(limit),
        Err(error) => return Err(error),
    };
    let mut read = input;
    if limit.is_some() {
        let blocks = &out.doc.blocks[first..];
        count.headings = blocks.iter().filter(|b| b.kind == Kind::Heading).count();
        let end = blocks.last().map(|block| (block.end, &block.source));
        let (end, last) = match end {
            Some((end, &Source::Lines { last, .. })) => (end, last),
            _ => (0, 0),
        };
        count.lines = last;
        out.doc.content.truncate(end);
        let mut breaks = input.match_indices('\n');
        let next = last.checked_sub(1).and_then(|last| breaks.nth(last));
        read = &input[..next.map_or(input.len(), |(at, _)| at)];
    }
    out.field("line_count", count.lines as u64);
    out.field("word_count", words(read));
    if markdown {
        out.field("header_count", count.headings as u64);
        // Both have this sign, and many files have neither.
        let links = |links: &Regex| match read.contains("](") {
            true => links.find_iter(read).count(),
            false => 0,
        };
        out.field("link_count", links(&LINKS));
        out.field("image_count", links(&IMAGES));
    }
    Ok(limit.map(|limit| End {
        lines: count.lines,
        limit,
    }))
}

fn write(out: &mut Builder, input: &str, markdown: bool, count: &mut Count) -> Result<()> {
    let Count { lines, headings } = count;
    let mut fence: Option<(char, usize)> = None;
    let mut front = markdown && front_matter(input).is_some();
    let mut comments = Comments::new(if markdown { input } else { "" });
    let mut titles = plain::Titles::new(input);
    let mut tables = drawn::Tables::new(input);
    // Whether the next line only underlines this one
    let mut rule = false;
    let mut written = false;
    // Whether an empty line has to follow, since a table ends at one
    let mut parted = false;
    // Each line is judged beside the lines before and after it.
    let mut previous: Option<&str> = None;
    let mut rest = input.split('\n').enumerate().peekable();
    while let Some((i, line)) = rest.next() {
        let before = previous.replace(line);
        // Plain text gets the mark of a heading instead of the lines around a title.
        if !markdown && (std::mem::take(&mut rule) || plain::above(line, &rest)) {
            *lines += 1;
            continue;
        }
        if !markdown && let Some(table) = tables.read(out, line, i, &mut rest) {
            *lines += table.lines.end - i;
            while let Some((_, line)) = rest.next_if(|(at, _)| *at < table.lines.end) {
                previous = Some(line);
            }
            table.write(out)?;
            (written, parted) = (true, true);
            continue;
        }
        if std::mem::replace(&mut written, true) {
            out.append("\n")?;
        }
        if std::mem::take(&mut parted) && !line.trim().is_empty() {
            out.append("\n")?;
        }
        *lines += 1;
        let s = line.trim_start();
        if s.is_empty() || std::mem::take(&mut rule) {
            out.append(line)?;
            continue;
        }
        let start = out.doc.content.len();
        let mut kind = Kind::Text;
        let mut level = None;
        // The title of the whole text and the number of its lines
        let mut whole = None;
        if markdown {
            let next = rest.peek().map(|&(_, next)| next);
            let hidden = |comments: &mut Comments| {
                let at = line.as_ptr() as usize - input.as_ptr() as usize;
                comments.shown(at..at + line.len()).start > at
            };
            if front {
                front = i == 0 || !markdown::ends_front_matter(line);
                previous = previous.filter(|_| front);
            } else if let Some((ch, n)) = fence {
                kind = Kind::Code;
                if s.starts_with(ch)
                    && s.len() - s.trim_start_matches(ch).len() >= n
                    && s.trim_start_matches(ch).trim().is_empty()
                {
                    fence = None;
                }
            } else if hidden(&mut comments) {
                // A comment has no title and no table, and the next line begins a text.
                previous = None;
            } else if s.starts_with("~~~") || s.starts_with("```") {
                let ch = s.as_bytes()[0] as char;
                fence = Some((ch, s.len() - s.trim_start_matches(ch).len()));
                kind = Kind::Code;
            } else if let Some(names) = next.and_then(|next| markdown::header(line, next)) {
                *lines += markdown::table(out, line, i, &names, &mut rest)?;
                continue;
            } else if let Some(depth) =
                next.and_then(|next| markdown::underlined(before, line, next))
            {
                level = Some(depth);
                rule = true;
            } else {
                let rest = s.trim_start_matches('#');
                let depth = s.len() - rest.len();
                if (1..=6).contains(&depth) && (rest.is_empty() || rest.starts_with([' ', '\t'])) {
                    level = Some(depth as u8);
                }
            }
        } else if *headings == 0
            && i < plain::OPENING
            && before.is_none_or(|line| line.trim().is_empty())
            && let Some((title, count)) = plain::centered(input, line, &mut rest)
        {
            *lines += count - 1;
            level = Some(1);
            whole = Some((title, count));
        } else if let Some((depth, underlined)) = titles.level(before, line, &mut rest) {
            level = Some(depth as u8);
            rule = underlined;
        } else if uppercase_heading(before, line, rest.peek().map(|&(_, next)| next)) {
            level = Some(2);
        }
        if let Some(level) = level.filter(|_| !markdown) {
            out.append(&"#".repeat(usize::from(level)))?;
            out.append(" ")?;
        }
        if level.is_some() {
            kind = Kind::Heading;
            *headings += 1;
        }
        out.append(match &whole {
            Some((title, _)) => title,
            None if !markdown && level.is_some() => line.trim(),
            None => line,
        })?;
        out.finish_block(
            start,
            kind,
            Source::Lines {
                first: i + 1,
                last: i + whole.map_or(1, |(_, count)| count),
            },
            level,
        )?;
    }
    Ok(())
}
