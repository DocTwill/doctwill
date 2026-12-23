//! Recover reading order when a single CJK text column has been segmented
//! into side-by-side columns. Use only visible positioned text from the page.
use super::pdf::paint::wrap;
use doctwill_core::letters::Letter;
use doctwill_pdf::layout::{TextSpan, runs_on};
use doctwill_pdf::pipeline::converters::{Run, Text, Turn};
use std::collections::{HashMap, HashSet};

/// The most lines of a title.
const TITLE_LINES: usize = 8;

fn cjk(c: char) -> bool {
    matches!(c,'一'..='鿿' | '豈'..='﫿' | '㐀'..='䶿')
}

fn compact(text: &str) -> Vec<char> {
    text.chars().filter(|c| c.is_letter_or_digit()).collect()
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
    if let Some(on) = runs_on(prev, next) {
        return on;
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
        && a.ends_with(|c: char| c.is_ascii_alphanumeric())
        && b.starts_with(|c: char| c.is_ascii_alphanumeric())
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
    let mut rows = Vec::new();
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
        let mut field = false;
        for (i, s) in row.iter().enumerate() {
            if i > 0 {
                let previous = row[i - 1];
                let gap = s.bbox.x - previous.bbox.x - previous.bbox.width;
                if gap > previous.font_size * 2.0 {
                    gutter = true
                }
                field |= gap > previous.font_size;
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
        rows.push((text, field));
    }
    let single = broad >= 4 && broad * 3 >= line_count && split * 5 <= line_count;
    let turns = Text::of(baselines(items).map(|row| row.iter().map(|s| Run::of(s)))).turns();
    // The lines of two columns can stand in one row, also on a page with one column of text.
    let goes_on = |i: usize| {
        let field = rows[i - 1].1 || rows[i].1;
        !field && matches!(turns[i], Turn::On | Turn::Sure)
    };
    // The rows as they stand, for a comparison with the current text, or with the lines of each
    // paragraph together.
    let view = |whole: bool| {
        let mut out = String::new();
        let mut at = 0;
        while at < rows.len() {
            // A title can have several lines.
            let most = if single { TITLE_LINES } else { 1 };
            let mut key = Vec::new();
            let title = (at..rows.len().min(at + most)).find_map(|i| {
                key.extend(compact(&rows[i].0));
                Some((*headings.get(&key)?, i + 1))
            });
            let last = || (at + 1..rows.len()).find(|&i| !whole || !goes_on(i));
            let (sign, end) = title.unwrap_or_else(|| ("", last().unwrap_or(rows.len())));
            if !out.is_empty() {
                out.push_str("\n\n");
            }
            if title.is_some() {
                out.push_str(sign);
                out.push(' ');
            }
            for i in at..end {
                if i > at {
                    out.push_str(wrap(&rows[i - 1].0, &rows[i].0));
                }
                out.push_str(&rows[i].0);
            }
            at = end;
        }
        out
    };
    let mut result = view(false);
    let mut whole = single.then(|| view(true));
    for (url, link) in links {
        if result.matches(url).count() != 1 {
            return None;
        }
        result = result.replacen(url, link, 1);
        whole = whole.map(|whole| whole.replacen(url, link, 1));
    }
    // Only relax the single-flow heuristic for positionally
    // corroborated fields. Never replace an inferred table this way.
    let better_fields = !current.contains("|---") && values.improves(current, &result);
    if result.len() > current.len() * 2 || !better_fields && !single {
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
        .then_some(whole.unwrap_or(result))
}

#[cfg(test)]
mod tests {
    use super::*;
    use doctwill_pdf::geometry::Rect;

    const TITLE: [&str; 2] = ["河边水车作坊的面粉产量", "与磨坊主人的历史"];
    const TEXT: [&str; 5] = [
        "河边的水车作坊在1890年由三个兄弟建造，他们从上游的村庄运来木",
        "头，并在冬天开始之前装好了两个轮子。面粉用12条平底船运往港口",
        "，那里的面包师在每个月的月底付钱。二十年以后磨坊有35个工人，",
        "可是春天的大水在1910年冲走了一半的轮子和整个底层，所以剩下的",
        "两个兄弟把它卖给了城里的一位商人，",
    ];
    const AFTER: &str = "那位商人在1912年重新开了工。";

    fn run(text: &str, x: f32, y: f32, size: f32) -> TextSpan {
        let wide = |c: char| if c.is_ascii() { 0.5 } else { 1. };
        TextSpan {
            text: text.into(),
            bbox: Rect::new(x, y, size * text.chars().map(wide).sum::<f32>(), size),
            font_size: size,
            ..TextSpan::default()
        }
    }

    /// The title and the text in one column, each `size` high, and what another view has made of them:
    /// it has lost the numbers in the text.
    fn page(size: f32) -> (Vec<TextSpan>, String) {
        let title = TITLE.iter().enumerate();
        let text = TEXT.iter().enumerate();
        let mut spans: Vec<_> = title
            .map(|(n, line)| run(line, 90., 760. - 24. * n as f32, 1.5 * size))
            .chain(text.map(|(n, line)| run(line, 90., 700. - 18. * n as f32, size)))
            .collect();
        spans.push(run(AFTER, 90. + 2. * size, 610., size));
        let bare = |s: &str| s.replace(|c: char| c.is_ascii_digit(), "");
        let (title, text, after) = (TITLE.concat(), bare(&TEXT.concat()), bare(AFTER));
        let numbers = "1890 12 35 1910 1912";
        let current = format!("## {title}\n\n{text}\n\n{after}\n\n{numbers}");
        (spans, current)
    }

    fn read(spans: &[TextSpan], current: &str) -> Vec<String> {
        let items = visual_order(spans).unwrap();
        let values = crate::pdf_numbers::Values::positioned(spans, Some(&items));
        let view = recover(&items, current, 595., &values).unwrap();
        view.split("\n\n").map(str::to_owned).collect()
    }

    #[test]
    fn a_title_and_a_paragraph_of_several_lines_stay_whole() {
        let (spans, current) = page(12.);
        let title = format!("## {}", TITLE.concat());
        assert_eq!(read(&spans, &current), [title, TEXT.concat(), AFTER.into()]);
    }

    #[test]
    fn the_rows_of_two_columns_are_no_lines_of_a_title() {
        let (mut spans, current) = page(8.);
        let beside = "It cost $1,250.50 in all";
        for y in [760., 700., 682., 664., 646.] {
            spans.push(run(beside, 400., y, 8.));
        }
        // The other view has made one title of both, and torn an amount.
        let title = format!("{}{beside}{}", TITLE[0], TITLE[1]);
        let current = current.replace(&TITLE.concat(), &title);
        let current = format!("{current}\n\nIt cost $1,2 50.50 in all");
        let found = read(&spans, &current);
        assert_eq!(found[1], TITLE[1]);
        assert_eq!(found.len(), TITLE.len() + TEXT.len() + 1);
    }
}
