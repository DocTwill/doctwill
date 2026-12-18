//! Local repairs for field boundaries lost during Markdown conversion.
//! No inference from other pages or from the distribution of values.
use doctwill_pdf::layout::TextSpan;
use regex::Regex;
use std::sync::LazyLock;

static DATE_WRAP: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"([0-9]{2,4}[ \t]*[年年][ \t]*[0-9]{1,2}[ \t]*月[ \t]*[0-9]{1,2})(\*\*)?[ \t]*\n{1,2}(?:#{1,6} |[-*] )日"
).unwrap()
});
static DATE_PARTS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"((?:19|20)[0-9]{2})\s{1,4}/\s{1,4}([01]?[0-9])\s{1,4}/\s{1,4}([0-3]?[0-9])")
        .unwrap()
});

fn prefix(s: &str) -> String {
    s.chars()
        .rev()
        .filter(|c| c.is_alphanumeric())
        .take(7)
        .collect()
}

// A percent sign can be an independent font run, sometimes with zero
// advance. Only attach it to the number on its immediate left. Require
// the same unique local text in the output, never just the same number.
fn restore_percent(items: &[&TextSpan], text: &mut String) {
    if items.len() > 5000 {
        return;
    }
    let marks = |s: &str| s.matches(['%', '％']).count();
    let expected: usize = items.iter().map(|s| marks(&s.text)).sum();
    let mut missing = expected.saturating_sub(marks(text));
    if missing == 0 || missing > 64 || expected > 128 {
        return;
    }
    let mut edits = Vec::new();
    for (i, span) in items.iter().enumerate().skip(1) {
        let mark = match span.text.trim_start().chars().next() {
            Some('%') => "%",
            Some('％') => "％",
            _ => continue,
        };
        let last = items[i - 1];
        if !last.text.ends_with(|c: char| c.is_ascii_digit()) {
            continue;
        }
        let adjacent = |a: &TextSpan, b: &TextSpan| {
            let em = a.font_size.min(b.font_size);
            let gap = b.bbox.x - a.bbox.x - a.bbox.width;
            em > 0.
                && (a.bbox.y - b.bbox.y).abs() < em * 0.15
                && gap >= -0.12 * em
                && (gap <= em * 0.15 || (b.bbox.width.abs() < 0.01 && gap <= 0.55 * em))
        };
        if !adjacent(last, span) {
            continue;
        }
        // Different font runs can split "77%" into "7", "7", "%".
        // Walk only contiguous digit glyphs on the same baseline.
        let mut run = last.text.clone();
        for j in (i.saturating_sub(8)..i - 1).rev() {
            let prior = items[j];
            if !run.bytes().all(|b| b.is_ascii_digit() || b == b'.')
                || !adjacent(prior, items[j + 1])
                || !prior
                    .text
                    .ends_with(|c: char| c.is_ascii_digit() || c == '.')
            {
                break;
            }
            run.insert_str(0, &prior.text);
        }
        let digits = run
            .rsplit(|c: char| !c.is_ascii_digit() && c != '.')
            .next()
            .unwrap_or_default();
        if digits.is_empty() {
            continue;
        }
        let mut source = prefix(&last.text);
        for j in (i.saturating_sub(4)..i - 1).rev() {
            let a = items[j];
            let b = items[j + 1];
            let em = a.font_size.min(b.font_size);
            let gap = b.bbox.x - a.bbox.x - a.bbox.width;
            if (a.bbox.y - b.bbox.y).abs() >= em * 0.15
                || gap < -0.15 * em
                || gap > 0.35 * em
                || source.chars().count() >= 7
            {
                break;
            }
            source.extend(
                prefix(&items[j].text)
                    .chars()
                    .take(7 - source.chars().count()),
            );
        }
        if source.chars().filter(|c| c.is_alphabetic()).count() < 2 {
            // A detached, decimal chart label has no prose prefix.
            // Require a unique occurrence in the source and destination.
            if !digits.contains('.')
                || digits.len() < 4
                || items
                    .iter()
                    .map(|s| s.text.matches(digits).count())
                    .sum::<usize>()
                    != 1
            {
                continue;
            }
            source = prefix(digits);
        }
        let mut found = text.match_indices(digits).filter_map(|(start, _)| {
            let end = start + digits.len();
            let prior = &text[..start];
            let clipped = prior.rsplit(['\n', '|', '[', ']', '(', ')']).next()?;
            let local = prefix(clipped);
            let context = format!("{}{}", prefix(digits), local);
            if !context.starts_with(&source)
                || prior.ends_with(|c: char| c.is_ascii_digit() || c == '.')
            {
                return None;
            }
            Some(end)
        });
        let Some(end) = found.next() else {
            continue;
        };
        if found.next().is_some() {
            continue;
        }
        let suffix = &text[end..];
        if suffix.starts_with(|c: char| c.is_ascii_digit() || c == '.')
            || suffix
                .trim_start_matches([' ', '\t', '*', '\n'])
                .starts_with(['%', '％'])
        {
            continue;
        }
        edits.push((end, mark));
        missing -= 1;
        if missing == 0 {
            break;
        }
    }
    edits.sort_unstable();
    edits.dedup_by_key(|e| e.0);
    for (pos, mark) in edits.into_iter().rev() {
        text.insert_str(pos, mark);
    }
}

pub fn repair(spans: &[TextSpan], visual: Option<&[&TextSpan]>, md: &mut String) {
    if md.len() > 64_000 || spans.len() > 5000 {
        return;
    }
    if let Some(items) = visual {
        restore_percent(items, md);
    }
    if md.contains('日') && md.contains('月') {
        if md.contains("](") {
            coalesce_date_links(md);
        }
        // A line wrap inside a date is not a new heading or list item.
        if let std::borrow::Cow::Owned(s) = DATE_WRAP.replace_all(md, "${1}日${2}") {
            *md = s;
        }
    }
    if md.contains("\n/")
        && let Some(items) = visual
    {
        let observed = items
            .windows(5)
            .filter(|p| {
                p[1].text.trim() == "/"
                    && p[3].text.trim() == "/"
                    && p.windows(2).all(|pair| {
                        let (a, b) = (pair[0], pair[1]);
                        let em = a.font_size.min(b.font_size);
                        let gap = b.bbox.x - a.bbox.x - a.bbox.width;
                        (a.bbox.y - b.bbox.y).abs() < em * 0.15
                            && gap >= -0.12 * em
                            && gap <= 0.55 * em
                    })
            })
            .map(|p| p.iter().map(|s| s.text.trim()).collect::<String>())
            .collect::<Vec<_>>();
        if !observed.is_empty() {
            *md = DATE_PARTS
                .replace_all(md, |c: &regex::Captures| {
                    let date = format!("{}/{}/{}", &c[1], &c[2], &c[3]);
                    if observed.iter().any(|s| s.contains(&date)) {
                        date
                    } else {
                        c[0].to_owned()
                    }
                })
                .into_owned();
        }
    }
    // A generated hyphen in front of a positive amount looks like a sign.
    // Keep a source minus, including any standalone dash on the page.
    if md.contains("- $") {
        let mut offset = 0;
        let mut edits = Vec::new();
        for line in md.split_inclusive('\n') {
            if let Some(amount) = line.strip_prefix("- ").filter(|s| s.starts_with('$')) {
                let value = amount.split_whitespace().next().unwrap();
                if spans.iter().any(|s| {
                    if !s
                        .text
                        .trim_start_matches([' ', '•', '\t'])
                        .starts_with(value)
                    {
                        return false;
                    }
                    !spans.iter().any(|other| {
                        let gap = s.bbox.x - other.bbox.x - other.bbox.width;
                        other.text.trim().ends_with(['-', '−'])
                            && (other.bbox.y - s.bbox.y).abs() < 0.2 * s.font_size
                            && gap >= -0.2 * s.font_size
                            && gap <= s.font_size
                    })
                }) && !spans.iter().any(|s| s.text.contains(&format!("- {value}")))
                {
                    edits.push(offset);
                }
            }
            offset += line.len();
        }
        for offset in edits {
            md.replace_range(offset..offset + 1, "*");
        }
    }
}

// In some PDFs, numbers are drawn separately into gaps inside a run of
// other text. Reassemble only an exact, unique pair within one baseline.
// No columns, markup or other glyphs can be crossed by the edit.
pub fn inline_numbers(
    pdf: &doctwill_pdf::PdfDocument,
    page: usize,
    items: &[&TextSpan],
    md: &mut String,
) {
    if items.len() > 5000 || md.len() > 64_000 || !md.contains(['年', '月', '日', '％', '%']) {
        return;
    }
    let mut glyphs = None;
    for pair in items
        .windows(2)
        .filter(|p| {
            let (a, b) = (p[0], p[1]);
            let em = a.font_size.min(b.font_size);
            let x = b.bbox.x;
            let right = x + b.bbox.width;
            em > 0.0
                && (a.bbox.y - b.bbox.y).abs() < em * 0.15
                && x > a.bbox.x + em * 0.3
                && b.bbox.width > 0.0
                && right <= a.bbox.x + a.bbox.width + 0.1 * em
                && a.text.len() <= 384
                && b.text.len() <= 80
                && a.text.contains(['年', '月', '日', '％', '%'])
                && b.text.bytes().any(|x| x.is_ascii_digit())
        })
        .take(32)
    {
        let (a, b) = (pair[0], pair[1]);
        let mut old = format!("{} {}", a.text.trim(), b.text.trim());
        if !md.contains(&old) {
            old = format!("{}{}", a.text.trim(), b.text.trim());
        }
        if md.match_indices(&old).take(2).count() != 1 {
            continue;
        }
        let mut locations: Vec<_> = a
            .char_x_offsets
            .iter()
            .copied()
            .zip(a.text.chars())
            .collect();
        if locations.len() != a.text.chars().count()
            || locations.iter().any(|(x, c)| {
                !c.is_whitespace() && *x >= b.bbox.x - 0.25 && *x < b.bbox.x + b.bbox.width - 0.25
            })
        {
            // Some runs don't carry per-glyph coordinates. Recover the
            // slot only if the raw text has the identical glyph inventory.
            let Some(chars) = glyphs.get_or_insert_with(|| pdf.extract_chars(page).ok()) else {
                continue;
            };
            if chars.len() > 16000 {
                continue;
            }
            locations = chars
                .iter()
                .filter(|c| !doctwill_pdf::layout::is_slanted(c.rotation_degrees))
                .filter(|c| {
                    (c.origin_y - a.bbox.y).abs() < a.font_size * 0.32
                        && c.origin_x >= a.bbox.x - 0.25
                        && c.origin_x < a.bbox.x + a.bbox.width - 0.25
                })
                .map(|c| (c.origin_x, c.char))
                .collect();
            locations.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut rest = locations.iter().map(|x| x.1).collect::<String>();
            if rest.matches(b.text.trim()).count() != 1 {
                continue;
            }
            rest = rest.replacen(b.text.trim(), "", 1);
            if rest != a.text {
                continue;
            }
            locations.retain(|(x, _)| *x < b.bbox.x - 0.25 || *x >= b.bbox.x + b.bbox.width - 0.25);
            if !locations.iter().map(|x| x.1).eq(a.text.chars()) {
                continue;
            }
        }
        if !locations.windows(2).all(|p| p[0].0 <= p[1].0) {
            continue;
        }
        let slot = locations.partition_point(|p| p.0 < b.bbox.x - 0.25);
        let Some((pos, c)) = locations.get(slot) else {
            continue;
        };
        if !matches!(c, '年' | '月' | '日' | '%' | '％' | ' ') {
            continue;
        }
        let end = b.bbox.x + b.bbox.width;
        if *c != ' ' && (*pos - end).abs() > a.font_size * 0.6 {
            continue;
        }
        let Some((byte, _)) = a.text.char_indices().nth(slot) else {
            continue;
        };
        let (first, rest) = a.text.split_at(byte);
        let joined = format!("{}{}{}", first.trim_end(), b.text.trim(), rest.trim_start());
        *md = md.replacen(&old, joined.trim(), 1);
    }
}

// A PDF annotation can cover an entire footnote. Some renderers emit a
// separate hyperlink per number, splitting the date with repeated URLs.
// Only merge a run of links to the *same* destination within one line.
fn coalesce_date_links(md: &mut String) {
    static LINK: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\[([^\[\]\n|]+)\]\((https?://[^()\s]+)\)").unwrap());
    let mut matches = LINK.captures_iter(md).peekable();
    let mut edits = Vec::new();
    while let Some(first) = matches.next() {
        let start = first.get(0).unwrap().start();
        let mut end = first.get(0).unwrap().end();
        let mut label = first[1].to_owned();
        while let Some(next) = matches.peek() {
            let between = &md[end..next.get(0).unwrap().start()];
            if next[2] != first[2] || !matches!(between, "" | " ") {
                break;
            }
            label.push_str(between);
            label.push_str(&next[1]);
            end = next.get(0).unwrap().end();
            matches.next();
        }
        if end > first.get(0).unwrap().end()
            && label.contains(['年', '月', '日'])
            && label.chars().any(|c| c.is_ascii_digit())
        {
            edits.push((start..end, format!("[{label}]({})", &first[2])));
        }
    }
    for (range, value) in edits.into_iter().rev() {
        md.replace_range(range, &value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use doctwill_pdf::geometry::Rect;

    fn item(text: &str, x: f32, y: f32, width: f32) -> TextSpan {
        TextSpan {
            text: text.into(),
            font_size: 10.,
            bbox: Rect {
                x,
                y,
                width,
                height: 10.,
            },
            ..Default::default()
        }
    }

    #[test]
    fn unit_needs_a_unique_context_and_matching_baseline() {
        let rate = item("Average rate 13", 10., 150., 85.);
        let mark = item("%", 95., 150., 5.);
        let other = item("%", 95., 140., 5.);
        let mut output = "Average rate 13 and estimate 13".to_owned();
        restore_percent(&[&rate, &other], &mut output);
        assert!(!output.contains('%'));
        restore_percent(&[&rate, &mark], &mut output);
        assert_eq!(output, "Average rate 13% and estimate 13");
        let mut output = "Average rate 13, average rate 13".to_owned();
        restore_percent(&[&rate, &mark], &mut output);
        assert!(!output.contains('%'));
    }

    #[test]
    fn preserve_real_signs_and_date_emphasis() {
        let money = item("$5.50 due", 50., 20., 60.);
        let minus = item("-", 44., 20., 5.);
        let mut line = "- $5.50 due".to_owned();
        repair(&[minus, money.clone()], None, &mut line);
        assert_eq!(line, "- $5.50 due");
        repair(&[money], None, &mut line);
        assert_eq!(line, "* $5.50 due");
        let mut text = "**valid 113年12月31**\n\n#### 日成交".to_owned();
        repair(&[], None, &mut text);
        assert_eq!(text, "**valid 113年12月31日**成交");
    }

    #[test]
    fn keep_separate_destinations() {
        let mut text =
            "[114](https://example.com/x) [年](https://example.com/x) [4](https://example.com/y)"
                .to_owned();
        coalesce_date_links(&mut text);
        assert_eq!(
            text,
            "[114 年](https://example.com/x) [4](https://example.com/y)"
        );
    }

    #[test]
    fn panel_gap_requires_evidence_on_both_sides() {
        let mut items = Vec::new();
        for i in 0..12 {
            let y = 100. + i as f32 * 20.;
            items.push(item("Amount 107.56", 40., y, 80.));
            items.push(item("800", 240., y, 15.));
        }
        let gap = |spans: &[TextSpan]| {
            crate::pdf_flow::panel_gutter(&spans.iter().collect::<Vec<_>>(), 400.)
        };
        assert_eq!(gap(&items), Some(200.));
        for i in 0..4 {
            items.push(item("other data", 165., 100. + i as f32 * 20., 80.));
        }
        assert_eq!(gap(&items), None);
    }
}
