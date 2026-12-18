//! A constrained alternate reading for fragmented, single-flow PDF pages.
//! Keep measured baselines and glyph origins, without inventing a reading
//! order for a table, running columns or a link annotation.
use super::{
    pdf_evidence::{keeps_words, right_to_left},
    pdf_numbers::Values,
};
use doctwill_pdf::{
    PdfDocument,
    layout::{TextChar, TextSpan},
};
use std::collections::HashMap;

fn uncertain(spans: &[TextSpan], md: &str) -> bool {
    if md.len() > 32_000
        || spans.len() > 2500
        || md.contains("](")
        || md.contains("<table")
        || !md.bytes().any(|c| c.is_ascii_digit())
    {
        return false;
    }
    if md.contains('|')
        && !(md.len() < 750
            && md.contains("年")
            && md.contains("月")
            && md.contains("日")
            && md.lines().filter(|l| l.starts_with('|')).count() <= 5)
    {
        return false;
    }
    let marks = |s: &str| s.matches(['%', '％', '$', '€', '£', '¥']).count();
    if spans.iter().map(|s| marks(&s.text)).sum::<usize>() > marks(md) {
        return true;
    }
    if !md.contains(['年', '月', '日']) {
        return false;
    }
    md.contains("\n/\n")
        || md.contains("年 月")
        || md.contains("年月")
        || md.contains("月日")
        || md.contains("| 年")
        || spans.iter().any(|s| {
            s.text.contains('.')
                && s.text.bytes().filter(u8::is_ascii_digit).take(2).count() == 2
                && s.text.chars().count() as f32 * 0.36 * s.font_size > s.bbox.width
        })
}

// A number and its punctuation must be close along one baseline. Reject
// mixed orientations, multi-column layouts and invalid coordinates.
fn lines(chars: &[TextChar]) -> Option<String> {
    if chars.len() > 16_000
        || chars.iter().any(|c| {
            !c.origin_x.is_finite()
                || !c.origin_y.is_finite()
                || !c.font_size.is_finite()
                || c.rotation_degrees.abs() > 0.5
                || c.char == '\u{fffd}'
        })
    {
        return None;
    }
    let mut chars: Vec<_> = chars
        .iter()
        .filter(|c| !c.char.is_control() || c.char.is_whitespace())
        .collect();
    chars.sort_by(|a, b| b.origin_y.total_cmp(&a.origin_y));
    let mut start = 0;
    let mut output = String::new();
    let mut split = 0;
    let mut rows = 0;
    while start < chars.len() {
        let first = &chars[start];
        let mut end = start + 1;
        let band = first.font_size.clamp(6., 18.) * 0.16;
        while end < chars.len() && first.origin_y - chars[end].origin_y < band {
            end += 1;
        }
        let line = &mut chars[start..end];
        line.sort_by(|a, b| a.origin_x.total_cmp(&b.origin_x));
        let mut text = String::new();
        let mut gap = false;
        for (j, g) in line.iter().enumerate() {
            if j > 0 {
                let last = &line[j - 1];
                let em = last.font_size.min(g.font_size).clamp(5., 40.);
                let dx = g.origin_x - last.origin_x - last.bbox.width;
                if dx > em * 2. {
                    gap = true;
                }
                if dx > em * 0.18 && !last.char.is_whitespace() && !g.char.is_whitespace() {
                    text.push(' ');
                }
            }
            text.push(g.char);
        }
        if !text.trim().is_empty() {
            if !output.is_empty() {
                output.push_str("\n\n");
            }
            output.push_str(text.trim());
            rows += 1;
            split += usize::from(gap);
        }
        start = end;
    }
    (rows > 0 && split * 4 <= rows).then_some(output)
}

pub fn recover(pdf: &PdfDocument, page: usize, spans: &[TextSpan], md: &str) -> Option<String> {
    // The glyphs are put in order from left to right.
    let turned = |s: &TextSpan| s.text.chars().any(right_to_left);
    if !uncertain(spans, md) || spans.iter().any(turned) {
        return None;
    }
    let candidate = lines(&pdf.extract_chars(page).ok()?)?;
    let observed = Values::in_text(&candidate);
    if !observed.improves(md, &candidate)
        || Values::in_text(md).missing(&candidate) != 0
        || !keeps_words(md, &candidate)
    {
        return None;
    }
    // A glyph run may have been overprinted in several fonts. Every
    // emitted letter and digit must be backed by the visible spans. A
    // shortfall larger than a few repeated characters is too ambiguous.
    let mut inventory = HashMap::new();
    for c in spans
        .iter()
        .flat_map(|s| s.text.chars())
        .filter(|c| c.is_alphanumeric())
    {
        *inventory.entry(c).or_insert(0usize) += 1;
    }
    let total = inventory.values().sum::<usize>();
    for c in candidate.chars().filter(|c| c.is_alphanumeric()) {
        let n = inventory.get_mut(&c)?;
        *n = n.checked_sub(1)?;
    }
    if total < 20 || inventory.values().sum::<usize>() * 10 > total {
        return None;
    }
    Some(candidate)
}
