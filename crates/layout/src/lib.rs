//! Construct citable line spans without duplicating the text in each block.
use doctwill_core::{Builder, Kind, Result, Source};
use regex::Regex;
use std::sync::LazyLock;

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

pub fn text(out: &mut Builder, input: &str, markdown: bool) -> Result<()> {
    let mut lines = 0;
    let mut headings = 0;
    let mut fence: Option<(char, usize)> = None;
    // Each line is judged beside the lines before and after it.
    let mut previous: Option<&str> = None;
    let mut rest = input.split('\n').enumerate().peekable();
    while let Some((i, line)) = rest.next() {
        let before = previous.replace(line);
        if i > 0 {
            out.append("\n")?;
        }
        lines += 1;
        if line.trim().is_empty() {
            out.append(line)?;
            continue;
        }
        let s = line.trim_start();
        let start = out.doc.content.len();
        let mut kind = Kind::Text;
        let mut level = None;
        if markdown {
            if let Some((ch, n)) = fence {
                kind = Kind::Code;
                if s.starts_with(ch)
                    && s.len() - s.trim_start_matches(ch).len() >= n
                    && s.trim_start_matches(ch).trim().is_empty()
                {
                    fence = None;
                }
            } else if s.starts_with("~~~") || s.starts_with("```") {
                let ch = s.as_bytes()[0] as char;
                fence = Some((ch, s.len() - s.trim_start_matches(ch).len()));
                kind = Kind::Code;
            } else {
                let rest = s.trim_start_matches('#');
                let depth = s.len() - rest.len();
                if (1..=6).contains(&depth) && (rest.is_empty() || rest.starts_with([' ', '\t'])) {
                    level = Some(depth as u8);
                }
            }
        } else if uppercase_heading(before, line, rest.peek().map(|&(_, next)| next)) {
            out.append("## ")?;
            level = Some(2);
        }
        if level.is_some() {
            kind = Kind::Heading;
            headings += 1;
        }
        out.append(if !markdown && level.is_some() {
            line.trim()
        } else {
            line
        })?;
        out.finish_block(
            start,
            kind,
            Source::Lines {
                first: i + 1,
                last: i + 1,
            },
            level,
        )?;
    }
    out.field("line_count", lines as u64);
    out.field("word_count", input.split_whitespace().count());
    if markdown {
        out.field("header_count", headings as u64);
        out.field("link_count", LINKS.find_iter(input).count());
        out.field("image_count", IMAGES.find_iter(input).count());
    }
    Ok(())
}
