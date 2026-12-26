//! A paper can have several bylines, a short abstract with smaller notes
//! beside it and a different set of columns below. The reliable margins
//! in each of these bands need not agree with those in the others.

use super::{
    clean_key,
    compose::{Better, Body, Part, displayed, ends_sentence, text_of},
    paint,
    side_by_side::letters,
};
use crate::pdf_sheet::Sheet;
use doctwill_pdf::layout::TextSpan;

/// Level lines with one left edge per column. Keep whole runs: a line
/// extending through the proposed gutter rules out that set of columns.
fn columns<'a>(runs: &[&'a TextSpan], em: f32) -> Option<Vec<Vec<&'a TextSpan>>> {
    let mut lines = runs.to_vec();
    lines.sort_by(|a, b| a.bbox.x.total_cmp(&b.bbox.x));
    let mut right = f32::MIN;
    let mut out = Vec::new();
    for group in lines.chunk_by_mut(|a, b| b.bbox.x - a.bbox.x < em) {
        let edge = group[0].bbox.x;
        if edge < right + em || group.last()?.bbox.x - edge > em {
            return None;
        }
        right = group.iter().map(|s| s.bbox.right()).reduce(f32::max)?;
        group.sort_by(|a, b| b.bbox.y.total_cmp(&a.bbox.y));
        if group
            .windows(2)
            .any(|p| !(0.65..2.5).contains(&((p[0].bbox.y - p[1].bbox.y) / em)))
        {
            return None;
        }
        out.push(group.to_vec());
    }
    Some(out)
}

fn line(span: &TextSpan, heading: Option<u8>) -> Part {
    let text = span.text.trim().to_owned();
    let body = match heading {
        Some(level) => Body::Heading(text, level),
        None => Body::Text(text),
    };
    Part {
        rect: span.bbox,
        body,
    }
}

fn prose(lines: &[&TextSpan]) -> Option<Part> {
    let mut text = String::new();
    let mut last = "";
    for span in lines {
        let words = span.text.trim();
        if !text.is_empty() {
            text.push_str(paint::wrap(last, words));
        }
        text.push_str(words);
        last = words;
    }
    let rect = lines.iter().map(|s| s.bbox).reduce(|a, b| a.union(&b))?;
    Some(Part {
        rect,
        body: Body::Text(text),
    })
}

pub(super) fn read(
    spans: &[TextSpan],
    sheet: &Sheet,
    view: &str,
    painted: Option<&[Part]>,
) -> Option<Vec<Part>> {
    if sheet.page != 1
        || !(8..=256).contains(&spans.len())
        || sheet.boxes().len() > 4
        || view.contains("](")
        || spans.iter().any(|s| {
            s.is_invisible
                || s.rotation_degrees != 0.
                || s.wmode != 0
                || s.font_size <= 0.
                || s.text.contains(['\n', '|', '\t'])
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
    let (&title, rest) = runs.split_first()?;
    let name = rest.first()?;
    if title.font_size < 1.2 * name.font_size
        || title.bbox.width < 14. * title.font_size
        || title.bbox.y - name.bbox.y < title.font_size
    {
        return None;
    }
    // A gap across the page separates the bylines from the abstract
    // and the abstract from any columns of running text below.
    let gap = |pair: &[&TextSpan]| {
        pair[0].bbox.y - pair[1].bbox.y > 2. * pair[0].font_size.min(pair[1].font_size)
    };
    let first = rest.windows(2).position(gap)? + 1;
    let (authors, rest) = rest.split_at(first);
    let label = rest.first().copied().filter(|s| {
        s.font_weight.is_bold()
            && rest.get(1).is_some_and(|next| {
                s.font_size > 1.1 * next.font_size && s.bbox.y > next.bbox.y + next.font_size
            })
    });
    let rest = &rest[usize::from(label.is_some())..];
    let end = rest.windows(2).position(gap).map_or(rest.len(), |i| i + 1);
    let (middle, mut lower) = rest.split_at(end);
    let em = middle.iter().map(|s| s.font_size).reduce(f32::max)?;
    let bylines = columns(authors, em)?;
    let divided = columns(middle, em)?;
    let (main, notes, gutter): (&[_], &[_], _) = match divided.as_slice() {
        [left, right] => {
            let seam =
                0.5 * (left.iter().map(|s| s.bbox.right()).reduce(f32::max)? + right[0].bbox.x);
            let (body, aside) = if left[0].font_size > right[0].font_size {
                (left, right)
            } else {
                (right, left)
            };
            if aside.len() < 3 || (body[0].bbox.y - aside[0].bbox.y).abs() > em {
                return None;
            }
            (body, aside, seam)
        }
        // A full-width abstract can follow a row of author blocks.
        // It must cross the outer bylines, not just start below one.
        [whole] if bylines.len() >= 2 => {
            let left = bylines.first()?[0].bbox.x;
            let right = bylines.last()?[0].bbox.x;
            if whole[0].bbox.x > left + em || !whole.iter().any(|s| s.bbox.right() > right) {
                return None;
            }
            (whole, &[], 0.5 * (left + right))
        }
        _ => return None,
    };
    // An isolated rule beneath the byline can cross the full width.
    // Reject any grid or other drawing within a block of text.
    if sheet.boxes().iter().any(|r| {
        r.height() > 0.25 * em
            || r.x0 >= gutter
            || r.x1 <= gutter
            || r.y0 <= middle[0].bbox.y + em
            || r.y1 >= authors[authors.len() - 1].bbox.y
    }) {
        return None;
    }
    if main.len() < 3
        || title.bbox.x >= gutter
        || title.bbox.right() <= gutter
        || main
            .iter()
            .any(|s| s.font_size < 0.95 * em || !s.text.contains(char::is_alphabetic))
        || main
            .windows(2)
            .filter(|p| {
                !ends_sentence(p[0].text.trim())
                    && p[1].text.trim_start().starts_with(char::is_lowercase)
            })
            .nth(1)
            .is_none()
    {
        return None;
    }
    let summary = prose(main)?;
    if summary.rect.width < 20. * em
        || notes.iter().any(|s| {
            s.font_size > 0.9 * em
                || s.bbox.width > 0.5 * summary.rect.width
                || !s.text.contains(char::is_alphabetic)
        })
    {
        return None;
    }
    let mut parts = vec![line(title, Some(1))];
    for author in bylines {
        let by = author[0];
        if author.len() > 4
            || by.font_size < 1.1 * em
            || (by.bbox.y - name.bbox.y).abs() > em
            || by.text.split_whitespace().nth(1).is_none()
            || !by.text.contains(char::is_alphabetic)
            || author
                .iter()
                .skip(1)
                .any(|s| s.font_size > by.font_size || !s.text.contains(char::is_alphabetic))
        {
            return None;
        }
        if notes.is_empty()
            && (author.len() < 2
                || author[1].font_size >= by.font_size
                || by
                    .text
                    .split_whitespace()
                    .filter(|word| word.starts_with(char::is_uppercase))
                    .nth(1)
                    .is_none())
        {
            return None;
        }
        parts.extend(author.iter().map(|s| line(s, None)));
    }
    if let Some(heading) = label {
        parts.push(line(heading, Some(2)));
    }
    parts.push(summary);
    if !lower.is_empty() {
        let crossing = lower.first().copied().filter(|s| {
            lower
                .get(1)
                .is_some_and(|next| s.bbox.y - next.bbox.y > 1.8 * em)
        });
        if crossing.is_some() {
            lower = &lower[1..];
        }
        let body = columns(lower, em)?;
        let [a, b] = body.as_slice() else {
            return None;
        };
        if (a[0].bbox.y - b[0].bbox.y).abs() > em {
            return None;
        }
        if let Some(head) = crossing {
            let seam = 0.5 * (a.iter().map(|s| s.bbox.right()).reduce(f32::max)? + b[0].bbox.x);
            if head.bbox.x >= seam || head.bbox.right() <= seam {
                return None;
            }
            let prominent = head.font_weight.is_bold() || head.font_size > 1.1 * em;
            parts.push(line(head, prominent.then_some(2)));
        }
        for column in [a, b] {
            if column.len() < 2
                || column.iter().any(|s| {
                    (s.font_size - em).abs() > 0.15 * em
                        || s.text.split_whitespace().nth(2).is_none()
                })
            {
                return None;
            }
            parts.push(prose(column)?);
        }
    }
    parts.extend(notes.iter().map(|s| line(s, None)));
    let written = painted.map(Better::written);
    let chosen = written.as_deref().unwrap_or(view);
    let result = text_of(&parts);
    if chosen.contains("](")
        || !chosen.contains('|')
            && !chosen.contains("<table")
            && clean_key(&displayed(chosen)) == clean_key(&result)
    {
        return None;
    }
    let original: String = runs.iter().map(|s| s.text.as_str()).collect();
    (letters(&original) == letters(&displayed(&result))).then_some(parts)
}
