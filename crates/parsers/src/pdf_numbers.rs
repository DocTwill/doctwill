//! Preserve independent digit glyphs which a layout converter can mistake
//! for a double-painted character. A page-wide recall score cannot protect
//! a value that differs by one digit.
use doctwill_pdf::layout::TextSpan;
use std::cell::LazyCell;
use std::collections::HashMap;

fn horizontal(a: &TextSpan, b: &TextSpan) -> bool {
    let em = a.font_size.min(b.font_size);
    let gap = b.bbox.x - (a.bbox.x + a.bbox.width);
    em > 0.
        && a.bbox.width > 0.
        && b.bbox.width > 0.
        && a.rotation_degrees.abs() < 0.1
        && b.rotation_degrees.abs() < 0.1
        && (b.bbox.y - a.bbox.y).abs() < em * 0.15
        && gap >= -em * 0.12
        && gap <= em * 0.7
}

fn adjacent(a: &TextSpan, b: &TextSpan) -> bool {
    horizontal(a, b)
        && (a.font_size - b.font_size).abs() < 0.1
        && b.bbox.x - a.bbox.x >= a.bbox.width * 0.8
        && b.bbox.x - a.bbox.x - a.bbox.width <= a.font_size * 0.1
}

fn repeated(a: &TextSpan, b: &TextSpan) -> bool {
    a.text == b.text
        && !a.text.is_empty()
        && a.text.bytes().all(|c| c.is_ascii_digit())
        && adjacent(a, b)
}

fn key(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

// Build only the exact deletion that could be caused by removing adjacent,
// identical spans. Never interpolate a value from a nearby row, change
// punctuation, or treat a pair of overprinted glyphs as two digits.
pub fn restore(spans: &[TextSpan], md: &mut String) -> usize {
    if !spans.windows(2).any(|p| repeated(&p[0], &p[1])) {
        return 0;
    }
    let mut lines = HashMap::new();
    let mut edits = Vec::new();
    let mut offset = 0;
    for line in md.split_inclusive('\n') {
        if line.bytes().any(|b| b.is_ascii_digit()) && !line.contains('|') {
            lines
                .entry(key(line))
                .and_modify(|v| *v = None)
                .or_insert(Some((offset, line)));
        }
        offset += line.len();
    }
    let mut exact = std::collections::HashSet::new();
    let mut proposals = HashMap::new();
    for run in spans.chunk_by(horizontal) {
        let mut full = String::new();
        let mut collapsed = String::new();
        let mut add = Vec::new();
        for (i, span) in run.iter().enumerate() {
            full.extend(span.text.chars().filter(|c| !c.is_whitespace()));
            if i > 0 && repeated(&run[i - 1], span) {
                add.push((collapsed.len(), span.text.as_str()));
            } else {
                collapsed.extend(span.text.chars().filter(|c| !c.is_whitespace()));
            }
        }
        if !add.is_empty()
            && collapsed.chars().any(char::is_alphabetic)
            && !lines.contains_key(&full)
        {
            proposals
                .entry(collapsed)
                .and_modify(|v| *v = None)
                .or_insert(Some(add));
        }
        exact.insert(full);
    }
    for (short, changes) in proposals {
        if exact.contains(&short) {
            continue;
        }
        let (Some(changes), Some(&(start, line))) =
            (changes, lines.get(&short).and_then(Option::as_ref))
        else {
            continue;
        };
        let mut count = 0;
        let mut next = changes.into_iter().peekable();
        for (i, c) in line.char_indices() {
            if c.is_whitespace() {
                continue;
            }
            count += c.len_utf8();
            while next.peek().is_some_and(|(at, _)| *at == count) {
                edits.push((start + i + c.len_utf8(), next.next().unwrap().1));
            }
        }
    }
    if edits.is_empty() {
        return 0;
    }
    edits.sort_by_key(|e| e.0);
    let mut result = String::with_capacity(md.len());
    let mut last = 0;
    for &(idx, s) in &edits {
        result.push_str(&md[last..idx]);
        result.push_str(s);
        last = idx;
    }
    result.push_str(&md[last..]);
    *md = result;
    edits.len()
}

// Numbered form fields often use a separate bold face. When inference
// turns a form into a table, look for those number/label pairs rather than
// counting characters (a duplicated footer can hide the missing digit).
pub fn form_labels(spans: &[TextSpan]) -> Vec<String> {
    let mut labels = Vec::new();
    for (i, number) in spans.iter().enumerate() {
        let n = number.text.trim();
        if n.is_empty() || n.len() > 3 || !n.bytes().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let Some(label) = spans[i + 1..]
            .iter()
            .take(3)
            .find(|s| !s.text.trim().is_empty())
        else {
            continue;
        };
        let gap = label.bbox.x - number.bbox.x - number.bbox.width;
        let name = label.text.trim();
        if (number.bbox.y - label.bbox.y).abs() > 0.15 * number.font_size
            || gap < -number.font_size * 0.1
            || gap > 1.5 * number.font_size
            || !name.starts_with(char::is_alphabetic)
        {
            continue;
        }
        let text: String = name
            .chars()
            .filter(|c| c.is_alphabetic())
            .take(18)
            .collect();
        if text.chars().count() >= 5 {
            labels.push(format!("{n}{text}"));
        }
        if labels.len() >= 128 {
            break;
        }
    }
    labels
}

pub fn matches(labels: &[String], text: &str) -> usize {
    let content: String = text.chars().filter(|c| c.is_alphanumeric()).collect();
    labels
        .iter()
        .filter(|l| content.contains(l.as_str()))
        .count()
}

// Used only after the caller has established the same baseline, no
// explicit whitespace, a tight gap and (for grids) the same cell.
pub fn numeric_boundary(left: &str, right: &str) -> bool {
    let digit = |c: char| c.is_ascii_digit();
    if right == "-" || right == "/" || left.ends_with(['-', '/']) && right.starts_with(digit) {
        // Restrict date joins to the year and month of an ISO-style date.
        let head = left
            .trim_end_matches(['-', '/'])
            .rsplit(|c: char| !c.is_ascii_digit() && c != '-' && c != '/')
            .next()
            .unwrap_or_default();
        let mut parts = head.split(['-', '/']);
        let year = parts.next().unwrap_or_default();
        return year.len() == 4
            && (year.starts_with("19") || year.starts_with("20"))
            && parts.next().is_none_or(|s| {
                s.len() == 2 && s.parse::<u8>().is_ok_and(|m| (1..=12).contains(&m))
            })
            && parts.next().is_none();
    }
    if left.ends_with(digit) {
        return right.starts_with(digit)
            || right.starts_with(['%', '％'])
            || right
                .strip_prefix(['.', ','])
                .is_some_and(|s| s.is_empty() || s.starts_with(digit));
    }
    if !right.starts_with(digit) {
        return false;
    }
    if let Some(stem) = left.strip_suffix(['.', ',']) {
        return stem.ends_with(digit);
    }
    left.ends_with(['$', '€', '£', '¥']) || matches!(left, "-" | "+" | "−")
}

/// The caller has already excluded spans inside table cells. A short
/// baseline gap keeps adjacent runs in one paragraph. Only remove a
/// boundary when there is no whitespace and the glyphs are touching.
pub fn join_fragments(a: &TextSpan, b: &TextSpan) -> Option<&'static str> {
    if !horizontal(a, b) {
        return None;
    }
    let left = a.text.as_str();
    let right = b.text.as_str();
    if left.ends_with(char::is_whitespace)
        || right.starts_with(char::is_whitespace)
        || !adjacent(a, b)
    {
        return Some(" ");
    }
    let number = left.ends_with(|c: char| c.is_ascii_digit() || "-.,".contains(c))
        && right.starts_with(|c: char| c.is_ascii_digit() || "-.,%％".contains(c));
    let acronym = left
        .chars()
        .rev()
        .take_while(|c| c.is_ascii_uppercase())
        .take(2)
        .count()
        == 2
        && right.starts_with(|c: char| c.is_ascii_uppercase())
        && right.chars().nth(1).is_none_or(|c| !c.is_alphabetic());
    let ideographs = left.ends_with(|c: char| matches!(c, '一'..='鿿'))
        && right.starts_with(|c: char| matches!(c, '一'..='鿿'));
    if number
        || acronym
        || ideographs
        || split_word(left, right)
        || right.starts_with(['。', '，', '、', '）', ')'])
    {
        Some("")
    } else {
        Some(" ")
    }
}

// PDF producers can switch fonts in the middle of a word. Only reunite
// a single-letter fragment with an adjoining lowercase continuation.
pub fn split_word(left: &str, right: &str) -> bool {
    let Some(c) = right.chars().next() else {
        return false;
    };
    if !c.is_lowercase() || !left.ends_with(char::is_alphabetic) {
        return false;
    }
    let a = left
        .chars()
        .rev()
        .take_while(|c| c.is_alphabetic())
        .take(2)
        .count();
    let b = right
        .chars()
        .take_while(|c| c.is_alphabetic())
        .take(2)
        .count();
    (a == 1 && b > 1 && left.ends_with(char::is_uppercase)) || (a > 1 && b == 1 && right == "s")
}

// Compare complete values, not just counts of each digit. Confine the
// source to the original baseline and never join across a visible space.
static VALUE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(
    r"(?x)(?:[0-9]{2,4}\s*[年年]\s*[0-9]{1,2}\s*月\s*[0-9]{1,2}\s*日|[0-9]{4}[-/][01]?[0-9][-/][0-3]?[0-9]|[0-9]{7,}|[$£€¥]\s*[0-9][0-9,]*(?:\.[0-9]+)?|[0-9]+(?:\.[0-9]+)?\s*[%％])"
).unwrap()
});

/// Whether a text may hold one: a sign of money, of a share or of a year, seven
/// digits, or a dash behind four. The others need no pattern.
fn may_hold_value(text: &str) -> bool {
    let mut digits = 0;
    text.chars().any(|c| {
        let before = digits;
        digits = if c.is_ascii_digit() { digits + 1 } else { 0 };
        match c {
            '$' | '£' | '€' | '¥' | '%' | '％' | '年' | '\u{F98E}' => true,
            '-' | '/' => before >= 4,
            _ => digits >= 7,
        }
    })
}

#[derive(Default)]
pub struct Values(HashMap<String, usize>);
impl Values {
    fn collect(&mut self, text: &str) {
        if !may_hold_value(text) {
            return;
        }
        for m in VALUE.find_iter(text) {
            let value = key(m.as_str()).replace('年', "年").replace('％', "%");
            *self.0.entry(value).or_default() += 1;
        }
    }
    pub fn positioned(spans: &[TextSpan], visual: Option<&[&TextSpan]>) -> Self {
        let mut values = Self::default();
        let Some(input) = visual else {
            for span in spans {
                if span.text.bytes().any(|b| b.is_ascii_digit()) {
                    values.collect(&span.text);
                }
            }
            return values;
        };
        for line in input.chunk_by(|a, b| horizontal(a, b)) {
            if line.len() == 1 {
                values.collect(&line[0].text);
                continue;
            }
            let mut text = String::new();
            for (i, span) in line.iter().enumerate() {
                if i > 0 && !adjacent(line[i - 1], span) {
                    text.push(' ');
                }
                text.push_str(&span.text);
            }
            values.collect(&text);
        }
        values
    }
    pub fn contains(&self, value: &str) -> bool {
        self.0.contains_key(value)
    }
    pub fn in_text(text: &str) -> Self {
        let mut values = Self::default();
        values.collect(&text.replace("**", ""));
        values
    }
    // Require a strict improvement over the *same* observed fields,
    // with multiplicity. A new match cannot compensate for losing one.
    pub fn improves(&self, old: &str, new: &str) -> bool {
        if self.0.is_empty() {
            return false;
        }
        let before = Self::in_text(old);
        let after = Self::in_text(new);
        let mut gain = false;
        for (k, count) in &self.0 {
            let a = before.0.get(k).copied().unwrap_or(0).min(*count);
            let b = after.0.get(k).copied().unwrap_or(0).min(*count);
            if b < a {
                return false;
            }
            gain |= b > a;
        }
        gain
    }
    pub fn missing(&self, rendered: &str) -> usize {
        self.absent(rendered).map(|(_, n)| n).sum()
    }
    /// Values which a rendering shows less often than the page. The digits of
    /// one can also stand in a cell of a table each.
    pub fn absent(&self, rendered: &str) -> impl Iterator<Item = (&str, usize)> {
        let plain = if self.0.is_empty() {
            String::new()
        } else {
            rendered.replace("**", "")
        };
        let mut extracted = Self::default();
        extracted.collect(&plain);
        let single = LazyCell::new(move || single_digits(&plain));
        self.0
            .iter()
            .map(move |(k, n)| {
                let mut shown = extracted.0.get(k).copied().unwrap_or(0);
                if shown < *n {
                    shown += single.get(k).copied().unwrap_or(0);
                }
                (k.as_str(), n.saturating_sub(shown))
            })
            .filter(|(_, n)| *n > 0)
    }
}

/// The digits that follow each other in the rows of tables, one in each cell,
/// and how often.
fn single_digits(rendered: &str) -> HashMap<String, usize> {
    let mut found = HashMap::new();
    for row in rendered.lines().filter(|line| line.starts_with('|')) {
        let mut run = String::new();
        // Behind the last bar stands an empty cell, which ends the run.
        for cell in row.split('|') {
            match cell.trim().as_bytes() {
                [digit @ b'0'..=b'9'] => run.push(char::from(*digit)),
                _ if run.len() > 1 => *found.entry(std::mem::take(&mut run)).or_default() += 1,
                _ => run.clear(),
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use doctwill_pdf::geometry::Rect;

    fn span(x: f32, y: f32, text: &str) -> TextSpan {
        TextSpan {
            text: text.into(),
            bbox: Rect {
                x,
                y,
                width: 5. * text.chars().count() as f32,
                height: 10.,
            },
            font_size: 10.,
            ..Default::default()
        }
    }

    #[test]
    fn every_value_is_asked_for() {
        for text in [
            "2024年 3 月 5日",
            "98\u{F98E}3月5日",
            "2024-03-05",
            "on 2024/3/5",
            "1234567",
            "x12345678",
            "$ 5",
            "£1,200.50",
            "€3",
            "¥7",
            "12 %",
            "3.5％",
        ] {
            assert!(may_hold_value(text) && VALUE.is_match(text), "{text}");
        }
        for text in ["", "Table 3", "12-04", "123456", "3.14", "２０２４", "a/b"] {
            assert!(!may_hold_value(text) && !VALUE.is_match(text), "{text}");
        }
    }

    #[test]
    fn restores_only_separately_positioned_digits() {
        for digit in 0..=9 {
            let s = digit.to_string();
            let spans = [
                span(0., 10., "年度"),
                span(10., 10., &s),
                span(15., 10., &s),
                span(20., 10., "年"),
            ];
            let mut rendered = format!("年度 {s} 年\n\n");
            assert_eq!(restore(&spans, &mut rendered), 1);
            assert_eq!(rendered, format!("年度 {s}{s} 年\n\n"));
            assert_eq!(restore(&spans, &mut rendered), 0);
        }
    }

    #[test]
    fn reject_double_paint_other_lines_columns_and_ambiguous_matches() {
        for (x, y) in [(10., 10.), (10.1, 10.), (75., 10.), (15., 30.)] {
            let spans = [span(0., 10., "ID"), span(10., 10., "7"), span(x, y, "7")];
            let mut md = "ID 7".to_owned();
            assert_eq!(restore(&spans, &mut md), 0);
        }
        let mut spans = vec![
            span(0., 10., "ID"),
            span(10., 10., "7"),
            span(15., 10., "7"),
        ];
        let mut md = "ID 7\nID 7".to_owned();
        assert_eq!(restore(&spans, &mut md), 0);
        spans.push(span(0., 20., "ID 7"));
        assert_eq!(restore(&spans, &mut "ID 7".to_owned()), 0);
    }

    #[test]
    fn review_uses_complete_values_and_multiplicity() {
        let values = Values::in_text("105 年2 月3日 5.5% $290 00081002 5.5％");
        assert_eq!(values.missing("105年2月3日 5.5％ $290 00081002 5.5%"), 0);
        assert_eq!(values.missing("15年2月3日 5.5% $209 81002"), 4);
    }
}
