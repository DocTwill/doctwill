//! Reading order and line boundaries in PDF forms.
use super::{Positions, clean_key, depth, links, parted};
use doctwill_pdf::layout::TextSpan;

/// A column cut can place the first fields of a form before the centered
/// title over them. Require a column of short labels with values, an
/// independent heading, and no text beside those first fields on its side.
pub(super) fn title(md: &str, spans: &[TextSpan]) -> Option<String> {
    if !md.contains([':', '：']) || !md.contains("\n#") || spans.len() > 20_000 {
        return None;
    }
    let blocks: Vec<_> = parted(md).take(24).collect();
    let at = blocks.iter().position(|s| depth(s).is_some())?;
    if !(3..=20).contains(&at) {
        return None;
    }
    let field = |s: &&&str| {
        let Some((name, value)) = s.split_once([':', '：']) else {
            return false;
        };
        name.contains(char::is_alphabetic)
            && name.split_whitespace().count() <= 5
            && !value.trim().is_empty()
            && value.split_whitespace().count() <= 8
            && !s.contains(['|', '\n'])
    };
    let count = blocks[..at].iter().take_while(field).count();
    if count < 3 || at - count > 2 {
        return None;
    }
    let headings = blocks[at..]
        .iter()
        .take_while(|s| depth(s).is_some())
        .count();
    if headings > 3 {
        return None;
    }
    let mut positions = Positions::new(spans, clean_key);
    let mut areas = Vec::new();
    for &block in &blocks[..at + headings] {
        positions.locate(block, |_| false)?;
        let actual = positions
            .matched
            .iter()
            .map(|&i| positions.keys[i].as_str())
            .collect::<String>();
        if actual != clean_key(&links::shown(block)) {
            return None;
        }
        areas.push(positions.extent()?);
    }
    let (fields, titles) = areas.split_at(at);
    let (first, last) = (fields[0], fields[count - 1]);
    let size = first.height;
    let mid = titles[0].center().x;
    let base = titles.last()?.y;
    if fields.iter().any(|r| r.bottom() > base - 0.3 * size)
        || fields[..count]
            .iter()
            .any(|r| (r.left() - first.left()).abs() > size || r.right() >= mid - size)
        || fields[..count].windows(2).any(|w| w[0].y <= w[1].y)
        || titles
            .iter()
            .any(|r| (r.center().x - mid).abs() > size || r.height < 0.9 * size)
        || titles.windows(2).any(|w| w[0].y <= w[1].y)
        || base - first.bottom() > 10. * size
    {
        return None;
    }
    let beside = positions.spans.iter().enumerate().any(|(i, s)| {
        let b = s.bbox;
        !positions.used[i] && (b.y >= base || b.x >= mid - size && b.bottom() > last.y)
    });
    if beside {
        return None;
    }
    let offset = |text: &str| text.as_ptr() as usize - md.as_ptr() as usize;
    let start = offset(blocks[at]);
    let last = blocks[at + headings - 1];
    let end = offset(last) + last.len();
    Some(format!(
        "{}\n\n{}{}",
        &md[start..end],
        md[..start].trim_end(),
        &md[end..]
    ))
}
