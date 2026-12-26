//! A line of boxes or a chart can look like rows of a table. Only
//! regroup an isolated band when its own geometry contradicts that order.

use super::super::side_by_side::letters;
use super::{Better, Body, Context, Part, TextSpan, clean_key, displayed, ends_sentence, text_of};
use crate::pdf_sheet::Area;

fn paragraph(runs: &[&TextSpan]) -> Option<Part> {
    let words: Vec<_> = runs.iter().map(|s| s.text.trim()).collect();
    Some(Part {
        rect: runs.iter().map(|s| s.bbox).reduce(|a, b| a.union(&b))?,
        body: Body::Text(words.join(" ")),
    })
}

fn encloses(frame: &Area, s: &TextSpan) -> bool {
    frame.x0 <= s.bbox.x && frame.x1 >= s.bbox.right() && (frame.y0..=frame.y1).contains(&s.bbox.y)
}

/// Adjacent short phrases wrap independently. If the page draws boxes,
/// require a separate box for each caption and no rule through them.
fn captions(band: &[&TextSpan], frames: &[Area]) -> Option<Vec<Part>> {
    let em = band.first()?.font_size;
    let mut runs = band.to_vec();
    runs.sort_by(|a, b| a.bbox.x.total_cmp(&b.bbox.x));
    let mut groups: Vec<_> = runs
        .chunk_by_mut(|a, b| b.bbox.x - a.bbox.x < 0.5 * em)
        .collect();
    if !(3..=10).contains(&groups.len()) || !frames.is_empty() && frames.len() != groups.len() {
        return None;
    }
    let mut frames = frames.to_vec();
    frames.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    if frames.windows(2).any(|f| f[0].x1 >= f[1].x0) {
        return None;
    }
    let mut edge = f32::MIN;
    let mut parts = Vec::new();
    for (i, lines) in groups.iter_mut().enumerate() {
        if !(2..=5).contains(&lines.len()) {
            return None;
        }
        lines.sort_by(|a, b| b.bbox.y.total_cmp(&a.bbox.y));
        let head = lines[0];
        let first = head.text.trim();
        // Short headings over equally short values are not evidence
        // of a phrase continuing into the next line.
        if !first.starts_with(char::is_uppercase)
            || first.split_whitespace().nth(1).is_none()
            || !first
                .split_whitespace()
                .last()?
                .starts_with(char::is_lowercase)
            || (head.bbox.y - band[0].bbox.y).abs() > 0.5 * em
            || lines.iter().any(|line| {
                (line.font_size - em).abs() > 0.1 * em
                    || line.font_weight != head.font_weight
                    || (line.bbox.x - head.bbox.x).abs() > em
                    || frames.get(i).is_some_and(|frame| !encloses(frame, line))
            })
            || lines.windows(2).any(|p| {
                ends_sentence(p[0].text.trim())
                    || !p[1].text.trim().starts_with(char::is_lowercase)
                    || !(0.7..1.9).contains(&((p[0].bbox.y - p[1].bbox.y) / em))
            })
        {
            return None;
        }
        let part = paragraph(lines)?;
        if part.rect.x < edge + em || part.rect.width > 18. * em {
            return None;
        }
        edge = part.rect.right();
        parts.push((head.sequence, part));
    }
    parts.sort_by_key(|(seq, _)| *seq);
    Some(parts.into_iter().map(|(_, part)| part).collect())
}

/// Numbers and labels scattered beside a continuous paragraph. Two
/// regular margins would be a column of values, not a plot.
fn chart(band: &[&TextSpan], frames: &[Area]) -> Option<Vec<Part>> {
    if frames.len() > 1 {
        return None;
    }
    let (text, mut marks): (Vec<_>, Vec<_>) = band
        .iter()
        .copied()
        .partition(|s| s.text.split_whitespace().nth(2).is_some());
    if text.len() < 3 || marks.len() < 3 {
        return None;
    }
    let first = text[0];
    let em = first.font_size;
    if text.iter().any(|s| {
        (s.bbox.x - first.bbox.x).abs() > em
            || (s.font_size - em).abs() > 0.1 * em
            || s.bbox.width < 8. * em
    }) || text
        .windows(2)
        .any(|p| !(0.7..1.9).contains(&((p[0].bbox.y - p[1].bbox.y) / em)))
        || text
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
    let body = paragraph(&text)?;
    let last = text.last()?.bbox.y;
    if marks.iter().any(|s| {
        s.font_size > 1.5 * em
            || s.bbox.width > 0.5 * body.rect.width
            || s.bbox.y > first.bbox.y + em
            || s.bbox.y < last - em
            || frames.first().is_some_and(|f| !encloses(f, s))
    }) {
        return None;
    }
    marks.sort_by(|a, b| a.bbox.x.total_cmp(&b.bbox.x));
    marks
        .windows(2)
        .filter(|p| p[1].bbox.x - p[0].bbox.x > em)
        .nth(1)?;
    marks.sort_by_key(|s| s.sequence);
    let figure = paragraph(&marks)?;
    if figure.rect.right() + 2. * em < body.rect.x {
        Some(vec![figure, body])
    } else if body.rect.right() + 2. * em < figure.rect.x {
        Some(vec![body, figure])
    } else {
        None
    }
}

pub(super) fn read(
    spans: &[TextSpan],
    ctx: &Context,
    reading: Option<&Better>,
) -> Option<Vec<Part>> {
    if !(6..=128).contains(&spans.len())
        || ctx.boxes.len() > 10
        || ctx.view?.contains("](")
        || spans.iter().any(|s| {
            s.is_invisible
                || s.wmode != 0
                || s.rotation_degrees != 0.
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
    let close =
        |a: &&TextSpan, b: &&TextSpan| a.bbox.y - b.bbox.y <= 2.2 * a.font_size.max(b.font_size);
    let mut start = 0;
    for band in runs.chunk_by(close) {
        let end = start + band.len();
        let drawing = || captions(band, ctx.boxes).or_else(|| chart(band, ctx.boxes));
        if band.len() >= 6
            && let Some(group) = drawing()
        {
            let shown = match reading {
                Some(Better::Page(parts)) => Better::written(parts),
                Some(Better::View(Some(text), _)) => text.clone(),
                _ => ctx.view?.to_owned(),
            };
            let key = clean_key(&displayed(&shown));
            let intact = key.contains(&clean_key(&text_of(&group)))
                || group.len() == 2
                    && group
                        .iter()
                        .all(|part| part.text().is_some_and(|s| key.contains(&clean_key(s))));
            if intact && !shown.contains('|') && !shown.contains("<table") {
                return None;
            }
            let rest = |outside: &[&TextSpan]| {
                if outside.is_empty() {
                    return Some(Vec::new());
                }
                let own: Vec<_> = outside.iter().map(|s| (**s).clone()).collect();
                let (parts, _) = super::read(&own, &Context { boxes: &[], ..*ctx })?;
                parts.iter().all(|p| p.text().is_some()).then_some(parts)
            };
            let mut parts = rest(&runs[..start])?;
            parts.extend(group);
            parts.extend(rest(&runs[end..])?);
            let original: String = runs.iter().map(|s| s.text.as_str()).collect();
            return (letters(&original) == letters(&displayed(&text_of(&parts)))).then_some(parts);
        }
        start = end;
    }
    None
}
