//! Construct citable line spans without duplicating the text in each block.
use doctwill_core::{Builder, Kind, Result, Source};
use regex::Regex;
use std::sync::LazyLock;

fn uppercase_heading(line: &str) -> bool {
    let mut upper = false;
    for (i, c) in line.chars().enumerate() {
        if i >= 99 || c.is_lowercase() {
            return false;
        }
        upper |= c.is_uppercase();
    }
    upper
}

static LINKS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[[^\]]+\]\([^)]+\)").unwrap());
static IMAGES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"!\[[^\]]*\]\([^)]+\)").unwrap());

pub fn text(out: &mut Builder, input: &str, markdown: bool) -> Result<()> {
    let mut lines = 0;
    let mut headings = 0;
    let mut fence: Option<(char, usize)> = None;
    for (i, line) in input.split('\n').enumerate() {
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
        } else if uppercase_heading(line) {
            out.append("## ")?;
            level = Some(2);
        }
        if level.is_some() {
            kind = Kind::Heading;
            headings += 1;
        }
        out.append(line)?;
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
