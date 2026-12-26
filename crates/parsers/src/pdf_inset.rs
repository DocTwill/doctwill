//! A pull quote can cover the gutter between two columns. The outer
//! margins stay put. The inner margins move apart beside the quote
//! and come back to their original positions underneath it.

use super::{
    compose::{Better, Part, displayed},
    links, quietly,
    side_by_side::{key, letters},
};
use crate::pdf_sheet::Sheet;
use doctwill_pdf::{PdfDocument, layout::TextSpan};

/// Two long lines at the same height establish the ordinary margins.
fn pair<'a>(lines: &[&'a TextSpan]) -> Option<(&'a TextSpan, &'a TextSpan)> {
    let [a, b] = lines else {
        return None;
    };
    let (l, r) = if a.bbox.x < b.bbox.x {
        (*a, *b)
    } else {
        (*b, *a)
    };
    let em = l.font_size;
    ((l.bbox.y - r.bbox.y).abs() < 0.4 * em
        && (r.font_size - em).abs() < 0.1 * em
        && l.bbox.width.min(r.bbox.width) > 12. * em
        && r.bbox.x >= l.bbox.right() + em)
        .then_some((l, r))
}

fn continuous(runs: &[&TextSpan], em: f32) -> bool {
    runs.iter()
        .all(|s| (s.font_size - em).abs() < 0.15 * em && s.text.contains(char::is_alphabetic))
        && runs
            .windows(2)
            .all(|w| (0.7..2.2).contains(&((w[0].bbox.y - w[1].bbox.y) / em)))
}

/// An unruled grid can start partway down a page. Its exact rows
/// must straddle a change of margins and contain only the simultaneous
/// lines of the two columns, in order.
fn article_rows(
    rows: &[Vec<String>],
    left: &[&TextSpan],
    right: &[&TextSpan],
    start: usize,
    end: usize,
) -> bool {
    if rows.is_empty() || left.len() != right.len() {
        return false;
    }
    let same = |row: &[String], (a, b): (&&TextSpan, &&TextSpan)| {
        row.len() == 2
            && (a.bbox.y - b.bbox.y).abs() < 0.4 * a.font_size
            && key(&displayed(&row[0])) == key(&a.text)
            && key(&displayed(&row[1])) == key(&b.text)
    };
    let lines = left.iter().zip(right);
    let Some(first) = lines.clone().position(|pair| same(&rows[0], pair)) else {
        return false;
    };
    let last = first + rows.len();
    last <= left.len()
        && first < end
        && last > start
        && (first < start || last > end)
        && rows
            .iter()
            .zip(lines.skip(first))
            .all(|(row, pair)| same(row, pair))
}

fn anchors(text: &str) -> Vec<&str> {
    let mut links: Vec<_> = links::LINK.find_iter(text).map(|m| m.as_str()).collect();
    links.sort_unstable();
    links
}

pub(super) fn read(
    pdf: &PdfDocument,
    page: usize,
    spans: &[TextSpan],
    sheet: &Sheet,
    view: &str,
    painted: Option<&[Part]>,
) -> Option<String> {
    if !(14..=512).contains(&spans.len())
        || sheet.boxes().len() > 1
        || spans.iter().any(|s| {
            s.is_invisible
                || s.wmode != 0
                || s.rotation_degrees != 0.
                || s.font_size <= 0.
                || s.text.contains(['\n', '\t', '|'])
        })
    {
        return None;
    }
    let mut runs: Vec<_> = spans.iter().filter(|s| !s.text.trim().is_empty()).collect();
    runs.sort_by(|a, b| {
        b.bbox
            .y
            .total_cmp(&a.bbox.y)
            .then(a.bbox.x.total_cmp(&b.bbox.x))
    });
    let first = runs.windows(2).position(|w| pair(w).is_some())?;
    let (a, b) = pair(&runs[first..first + 2])?;
    let (left_edge, right_edge, em) = (a.bbox.x, b.bbox.x, a.font_size);
    let same = |s: &TextSpan, at: f32| (s.bbox.x - at).abs() < em;
    let last = runs
        .windows(2)
        .rposition(|w| pair(w).is_some_and(|(l, r)| same(l, left_edge) && same(r, right_edge)))?
        + 2;
    let (above, rest) = runs.split_at(first);
    let (body, below) = rest.split_at(last - first);
    if above.len() + below.len() > 4 {
        return None;
    }
    let (mut left, mut right, mut quote) = (Vec::new(), Vec::new(), Vec::new());
    for &s in body {
        if same(s, left_edge) {
            left.push(s);
        } else if s.bbox.x >= right_edge - em {
            right.push(s);
        } else {
            quote.push(s);
        }
    }
    if !(2..=12).contains(&quote.len())
        || !continuous(&left, em)
        || !continuous(&right, em)
        || !continuous(&quote, quote[0].font_size)
        || quote[0].font_size < 0.95 * em
    {
        return None;
    }
    // A single, sustained move of the right column's left edge.
    let start = right.iter().position(|s| !same(s, right_edge))?;
    let end = right.iter().rposition(|s| !same(s, right_edge))? + 1;
    let inside = &right[start..end];
    let margin = inside[0].bbox.x;
    if start < 2
        || right.len() - end < 2
        || inside.len() < 3
        || margin - right_edge < 2. * em
        || inside.iter().any(|s| !same(s, margin))
    {
        return None;
    }
    let top = inside.first()?.bbox.y + 0.5 * em;
    let bottom = inside.last()?.bbox.y - 0.5 * em;
    let quote_left = quote.iter().map(|s| s.bbox.x).reduce(f32::min)?;
    let quote_right = quote.iter().map(|s| s.bbox.right()).reduce(f32::max)?;
    if quote[0].bbox.y > top
        || quote.last()?.bbox.y < bottom
        || quote_left <= left_edge + 4. * em
        || quote_left >= right_edge - em
        || quote_right + em > margin
    {
        return None;
    }
    // The left column must shorten in the same band. In a layout with
    // three independent panels neither column wraps around the middle.
    let from = left.partition_point(|s| s.bbox.y > top);
    let to = left.partition_point(|s| s.bbox.y >= bottom);
    let extends = |lines: &[&TextSpan]| {
        lines
            .iter()
            .filter(|s| s.bbox.right() > quote_left + em)
            .nth(1)
            .is_some()
    };
    let edge = left.iter().map(|s| s.bbox.right()).reduce(f32::max)?;
    if to - from < 3
        || left[from..to]
            .iter()
            .any(|s| s.bbox.right() + em > quote_left)
        || !extends(&left[..from])
        || !extends(&left[to..])
        || edge + 0.5 * em > right_edge
        || quote_right + 2. * em < 0.5 * (edge + right_edge)
    {
        return None;
    }
    if let Some(frame) = sheet.boxes().first() {
        if frame.x0 > quote_left
            || frame.x1 < quote_right
            || frame.y0 > quote.last()?.bbox.y
            || frame.y1 < quote[0].bbox.y
            || frame.x1 >= margin
            || left[from..to].iter().any(|s| s.bbox.right() >= frame.x0)
        {
            return None;
        }
    } else if !quote
        .iter()
        .all(|s| s.font_weight.is_bold() || s.font_size > 1.1 * em)
        && !quote[1..]
            .iter()
            .all(|s| s.text.trim_start().starts_with(char::is_lowercase))
    {
        return None;
    }
    // Only the spurious table made of the two text columns may give way.
    let mut tables = painted.unwrap_or_default().iter().filter_map(Part::table);
    if let Some(table) = tables.next()
        && (tables.next().is_some() || !article_rows(table, &left, &right, start, end))
    {
        return None;
    }
    let old = painted.map(Better::written);
    let old = old.as_deref().unwrap_or(view);
    let shown = key(&displayed(old));
    let joined = |part: &[&TextSpan]| part.iter().map(|s| key(&s.text)).collect::<String>();
    if !old.contains('|')
        && !old.contains("<table")
        && [&left, &right, &quote]
            .iter()
            .all(|p| shown.contains(&joined(p)))
    {
        return None;
    }
    // Render each run of prose in isolation so the gap cannot become a
    // table again. Let the usual document-wide word joining step decide
    // which printed end-of-line hyphens belong to the words.
    let mut blocks = Vec::new();
    for (lines, pull) in [
        (above, false),
        (&left[..], false),
        (&right[..], false),
        (&quote[..], true),
        (below, false),
    ] {
        if lines.is_empty() {
            continue;
        }
        let order = lines.iter().map(|s| (**s).clone()).collect();
        let text = quietly(|| pdf.ordered_markdown(page, &Default::default(), order, (&[], false)))
            .ok()?
            .ok()?;
        let text = links::joined(&text).unwrap_or(text);
        if text.contains('|') || text.contains("<table") || key(&displayed(&text)) != joined(lines)
        {
            return None;
        }
        // Large display type alone must not start a new section.
        let text = text.trim();
        let text = if pull && !lines[0].text.trim_start().starts_with('#') {
            text.trim_start_matches('#').trim_start()
        } else {
            text
        };
        blocks.push(text.to_owned());
    }
    let text = blocks.join("\n\n");
    let raw: String = runs.iter().map(|s| s.text.as_str()).collect();
    // A table can be linked only when it is emitted. The original view
    // already has those annotations. Match full labels and targets,
    // including repetitions, before replacing that reading.
    let linked = if old.contains("](") { old } else { view };
    (letters(&raw) == letters(&displayed(&links::shown(&text)))
        && anchors(linked) == anchors(&text))
    .then_some(text)
}
