//! Recover reading order when a single CJK text column has been segmented
//! into side-by-side columns. Use only visible positioned text from the page.
use doctwill_pdf::layout::TextSpan;
use std::collections::{HashMap, HashSet};

fn cjk(c: char) -> bool {
    matches!(c,'一'..='鿿' | '豈'..='﫿' | '㐀'..='䶿')
}

fn compact(text: &str) -> Vec<char> {
    text.chars().filter(|c| c.is_alphanumeric()).collect()
}

// A number displaced from a sentence breaks the local sequence on
// both sides. Keep multiplicity, so a repeated heading cannot conceal it.
fn breaks(candidate: &str, current: &str) -> usize {
    let current = compact(current);
    let mut groups: HashMap<&[char], usize> = HashMap::new();
    for w in current
        .windows(6)
        .filter(|w| w.iter().any(char::is_ascii_digit))
    {
        *groups.entry(w).or_default() += 1;
    }
    compact(candidate)
        .windows(6)
        .filter(|w| w.iter().any(char::is_ascii_digit))
        .filter(|w| {
            let count = groups.get_mut(*w);
            if let Some(n) = count
                && *n > 0
            {
                *n -= 1;
                false
            } else {
                true
            }
        })
        .count()
}

fn join(prev: &TextSpan, next: &TextSpan) -> bool {
    let a = &prev.text;
    let b = &next.text;
    if a.ends_with(char::is_whitespace) || b.starts_with(char::is_whitespace) {
        return false;
    }
    let em = prev.font_size.min(next.font_size);
    let gap = next.bbox.x - prev.bbox.x - prev.bbox.width;
    let digits = a.ends_with(|c: char| c.is_ascii_digit() || ".,-".contains(c))
        && b.starts_with(|c: char| c.is_ascii_digit() || ".,%％".contains(c));
    let contiguous = gap >= -em * 0.35 && gap <= em * 0.14;
    if digits {
        // Some split glyphs have zero advance in the text layer. Keep
        // the glyph only when its origin still follows a half-em digit.
        return contiguous || (next.bbox.width.abs() < 0.01 && gap >= 0. && gap < 0.55 * em);
    }
    contiguous
        && ((a.ends_with(cjk) && b.starts_with(cjk))
            || (a.ends_with(|c: char| c.is_ascii_alphanumeric())
                && b.starts_with(|c: char| c.is_ascii_alphanumeric())))
}

// A full-height gap between two populated panels must not turn the
// right chart's axis ticks into extra columns of a left-hand data row.
pub fn panel_gutter(items: &[&TextSpan], width: f32) -> Option<f32> {
    if items.len() < 24 || !width.is_finite() || width <= 0.0 {
        return None;
    }
    let mid = width * 0.5;
    let mut left = 0.0_f32;
    let mut right = width;
    let mut counts = [0, 0];
    let mut crossing = 0;
    for s in items {
        if s.bbox.y < width * 0.08 {
            continue;
        }
        let x = s.bbox.x;
        let end = x + s.bbox.width;
        let side = if end <= mid {
            left = left.max(end);
            0
        } else if x >= mid {
            right = right.min(x);
            1
        } else {
            crossing += 1;
            continue;
        };
        if s.text.bytes().any(|c| c.is_ascii_digit()) {
            counts[side] += 1;
        }
    }
    (crossing <= 2 && counts.iter().all(|n| *n >= 8) && right - left >= width * 0.03).then_some(mid)
}

pub fn visual_order(spans: &[TextSpan]) -> Option<Vec<&TextSpan>> {
    if !spans
        .iter()
        .any(|s| s.text.bytes().any(|b| b.is_ascii_digit()))
    {
        return None;
    }
    let mut items: Vec<_> = spans.iter().filter(|s| !s.text.trim().is_empty()).collect();
    if items
        .iter()
        .any(|s| s.rotation_degrees.abs() > 0.5 || !s.bbox.x.is_finite() || !s.bbox.y.is_finite())
    {
        return None;
    }
    sort_lines(&mut items);
    Some(items)
}

// Adjacent font runs can sit on slightly different baselines. Use a
// stable band, then read left-to-right inside it. A pairwise comparator
// with an epsilon is not transitive.
pub fn sort_lines(items: &mut [&TextSpan]) {
    items.sort_by(|a, b| b.bbox.y.total_cmp(&a.bbox.y));
    let mut start = 0;
    while start < items.len() {
        let first = items[start];
        let mut end = start + 1;
        while end < items.len()
            && (items[end].bbox.y - first.bbox.y).abs() < first.font_size.clamp(6., 18.) * 0.20
        {
            end += 1;
        }
        let row = &mut items[start..end];
        row.sort_by(|a, b| a.bbox.x.total_cmp(&b.bbox.x));
        start = end;
    }
}

fn baselines<'a>(items: &'a [&'a TextSpan]) -> impl Iterator<Item = &'a [&'a TextSpan]> {
    items.chunk_by(|a, b| (a.bbox.y - b.bbox.y).abs() < a.font_size.clamp(6., 18.) * 0.20)
}

pub fn recover(
    items: &[&TextSpan],
    current: &str,
    width: f32,
    values: &super::pdf_numbers::Values,
) -> Option<String> {
    if current.len() > 48_000
        || items.len() < 5
        || items.len() > 5000
        || !width.is_finite()
        || width <= 0.
        || current.chars().filter(|c| cjk(*c)).take(50).count() < 50
        || !current.bytes().any(|b| b.is_ascii_digit())
    {
        return None;
    }
    // Self-links duplicate the displayed URL in Markdown. Reapply only
    // an exact, unambiguous, single-line match after recovering the flow.
    // Preserve annotated and partially linked text through the original path.
    let mut links = Vec::new();
    if current.contains("](") {
        for line in current.lines().filter(|l| l.contains("](")) {
            let label = line.strip_prefix('[')?.split_once("](")?.0;
            if !(label.starts_with("https://") || label.starts_with("http://"))
                || line != format!("[{label}]({label})")
                || links.len() >= 16
            {
                return None;
            }
            links.push((label, line));
        }
    }
    let mut result = String::new();
    let mut broad = 0;
    let mut split = 0;
    let mut line_count = 0;
    let headings: HashMap<_, _> = current
        .lines()
        .filter(|s| s.starts_with('#'))
        .map(|s| (compact(s), &s[..s.len() - s.trim_start_matches('#').len()]))
        .collect();
    for row in baselines(items) {
        let mut text = String::new();
        let mut gutter = false;
        for (i, s) in row.iter().enumerate() {
            if i > 0 {
                let previous = row[i - 1];
                let gap = s.bbox.x - previous.bbox.x - previous.bbox.width;
                if gap > previous.font_size * 2.0 {
                    gutter = true
                }
                if !join(previous, s) {
                    text.push(' ');
                }
            }
            text.push_str(s.text.trim());
        }
        let right = row.last()?.bbox;
        let extent = right.x + right.width - row[0].bbox.x;
        if gutter {
            split += 1;
        } else if extent > width * 0.48 && text.chars().count() >= 12 {
            broad += 1;
        }
        line_count += 1;
        if !result.is_empty() {
            result.push_str("\n\n");
        }
        if let Some(title) = headings.get(&compact(&text)) {
            result.push_str(title);
            result.push(' ');
        }
        result.push_str(&text);
    }
    for (url, link) in links {
        if result.matches(url).count() != 1 {
            return None;
        }
        result = result.replacen(url, link, 1);
    }
    // Only relax the single-flow heuristic for positionally
    // corroborated fields. Never replace an inferred table this way.
    let better_fields = !current.contains("|---") && values.improves(current, &result);
    if result.len() > current.len() * 2
        || (!better_fields && (broad < 4 || broad * 3 < line_count || split * 5 > line_count))
    {
        return None;
    }
    let units = |s: &str| s.matches(['％', '%']).count();
    let recovered_unit = units(&result) > units(current);
    let a = super::pdf_evidence::NumberShape::of(current);
    let b = super::pdf_evidence::NumberShape::of(&result);
    if b.digits < a.digits || !super::pdf_evidence::keeps_words(current, &result) {
        return None;
    }
    let existing: HashSet<_> = current
        .split(|c: char| !c.is_ascii_digit())
        .filter(|v| v.len() >= 4)
        .collect();
    let rebuilt: HashSet<_> = result
        .split(|c: char| !c.is_ascii_digit())
        .filter(|v| v.len() >= 4)
        .collect();
    // Restoring an identifier split across columns can legitimately
    // extend a fragment. Only accept extensions on the same baseline
    // with uninterrupted digits in the source.
    if !existing.is_subset(&rebuilt) {
        let mut covered = HashSet::new();
        for pair in items.windows(2) {
            let (left, right) = (pair[0], pair[1]);
            if (left.bbox.y - right.bbox.y).abs() >= 0.15 * left.font_size || !join(left, right) {
                continue;
            }
            let prefix = left.text.rsplit(|c: char| !c.is_ascii_digit()).next()?;
            let suffix = right.text.split(|c: char| !c.is_ascii_digit()).next()?;
            if !prefix.is_empty()
                && !suffix.is_empty()
                && rebuilt.contains(format!("{prefix}{suffix}").as_str())
            {
                covered.insert(prefix);
                covered.insert(suffix);
            }
        }
        for &value in existing.difference(&rebuilt) {
            if covered.contains(value) {
                continue;
            }
            // A column or list number may have been glued onto an ID.
            // Require the original long prefix at an independent span
            // boundary. Never sacrifice an unrelated complete ID.
            if !better_fields
                || !(1..=3).any(|tail| {
                    if value.len() < 7 + tail {
                        return false;
                    }
                    let (id, number) = value.split_at(value.len() - tail);
                    rebuilt.contains(id)
                        && values.contains(id)
                        && items.windows(2).any(|pair| {
                            pair[0].text.trim() == id
                                && pair[1].text.trim() == number
                                && !join(pair[0], pair[1])
                        })
                })
            {
                return None;
            }
        }
    }
    (better_fields
        || recovered_unit
        || breaks(&result, current) >= 4
        || b.isolated < a.isolated && b.digits == a.digits)
        .then_some(result)
}
