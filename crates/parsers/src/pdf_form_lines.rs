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

/// A name and role or a street address can fill its line. A regular
/// sequence of independently named records below a label is a stronger
/// signal than the width of just the preceding line.
fn record(text: &str) -> bool {
    let (name, rest) = text.split_once([',', '，']).unwrap_or((text, ""));
    let mut words = name.split_whitespace();
    let (Some(first), Some(last)) = (words.next(), words.next()) else {
        return false;
    };
    let upper = |word: &str| word.starts_with(char::is_uppercase);
    let number = first.bytes().all(|b| b.is_ascii_digit());
    (number || upper(first))
        && upper(last)
        && words.clone().take(6).count() < 6
        && if rest.is_empty() {
            !name.ends_with(['.', '!', '?', ':']) && words.all(upper)
        } else {
            rest.contains(char::is_alphabetic)
        }
}

pub(super) fn lists(md: &str, spans: &[TextSpan]) -> Option<String> {
    if !md.contains([':', '：'])
        || md.contains("```")
        || spans.len() > 20_000
        || !spans
            .iter()
            .any(|s| s.text.trim_end().ends_with([':', '：']))
    {
        return None;
    }
    let visible = spans
        .iter()
        .filter(|s| !s.is_invisible && s.wmode == 0 && s.rotation_degrees.abs() <= 0.5);
    let mut fields = super::paint::fields(visible, &[], 1, |_| 0);
    let lines = fields.pop()?;
    let mut cuts = vec![];
    let mut work = 0;
    for (n, pair) in lines.windows(2).enumerate() {
        let (label, first) = (&pair[0], &pair[1]);
        if (label.y - first.y).abs() > 0.3 * first.em
            || first.x0 - label.x1 < first.em
            || !super::labels::named(label)
        {
            continue;
        }
        let mut records = Vec::new();
        let mut y = first.y;
        for item in lines[n + 1..].iter().take(128) {
            if (item.x0 - first.x0).abs() > 0.35 * first.em
                || !records.is_empty() && !(0.7 * first.em..1.9 * first.em).contains(&(y - item.y))
            {
                break;
            }
            let text = item.text();
            if !record(&text) {
                break;
            }
            records.push(text);
            y = item.y;
        }
        if records.len() < 2
            || records.len() == 2 && !records.iter().all(|r| r.contains([',', '，']))
        {
            continue;
        }
        for pair in records.windows(2) {
            work += md.len();
            if work > 16 * 1024 * 1024 {
                return None;
            }
            let joint = format!("{} {}", pair[0], pair[1]);
            let mut hits = md.match_indices(&joint);
            if let Some((at, _)) = hits.next()
                && hits.next().is_none()
            {
                // A line break inside a Markdown row or a link would
                // change its meaning. Only split ordinary prose.
                let before = md[..at].rsplit('\n').next().unwrap_or_default();
                if !before.trim_start().starts_with(['|', '<', '#']) && !before.contains('[') {
                    cuts.push(at + pair[0].len());
                }
            }
        }
    }
    if cuts.is_empty() {
        return None;
    }
    cuts.sort_unstable();
    cuts.dedup();
    let mut out = String::with_capacity(md.len() + cuts.len());
    let mut start = 0;
    for at in cuts {
        out.push_str(&md[start..at]);
        out.push_str("\n\n");
        start = at + 1;
    }
    out.push_str(&md[start..]);
    Some(out)
}

/// A short field centered beside two lines can enter the first line
/// of the label. The box belongs at the end of both lines, before
/// the adjacent field starts. Keep each span's original coordinates.
pub(super) fn choices(md: &str, spans: &[TextSpan]) -> Option<String> {
    use doctwill_pdf::extractors::forms::{ends_in_box, has_box};
    if !has_box(md) || spans.len() > 20_000 || md.contains("```") {
        return None;
    }
    let mut out = None::<String>;
    let mut work = 0;
    for triple in spans.windows(3) {
        let (a, b, c) = (&triple[0], &triple[1], &triple[2]);
        let em = a.font_size;
        if !ends_in_box(c.text.trim_end())
            || has_box(&a.text)
            || has_box(&b.text)
            || !a.text.contains(char::is_alphabetic)
            || !c.text.contains(char::is_alphabetic)
            || a.text.trim_end().ends_with(['.', ':', '?', '!'])
            || (a.bbox.x - c.bbox.x).abs() > 0.25 * em
            || b.bbox.x < c.bbox.right()
            || !(0.8 * em..1.65 * em).contains(&(a.bbox.y - c.bbox.y))
            || (2. * b.bbox.y - a.bbox.y - c.bbox.y).abs() > 0.4 * em
            || triple.iter().any(|s| {
                s.is_invisible
                    || s.mcid.is_some()
                    || s.wmode != 0
                    || s.rotation_degrees != 0.
                    || s.rtl_place.is_some()
                    || s.text.len() > 160
                    || s.text.contains(['|', '[', '\n'])
            })
        {
            continue;
        }
        work += md.len();
        if work > 16 * 1024 * 1024 {
            return None;
        }
        let (label, aside, tail) = (a.text.trim(), b.text.trim(), c.text.trim());
        let joined = format!("{label} {aside}\n\n{tail}");
        let mut hits = md.match_indices(&joined);
        let Some((at, _)) = hits.next() else {
            continue;
        };
        let end = at + joined.len();
        if hits.next().is_some()
            || at > 0 && !md[..at].ends_with("\n\n")
            || end < md.len() && !md[end..].starts_with('\n')
        {
            continue;
        }
        let corrected = format!("{label} {tail}\n\n{aside}");
        out.get_or_insert_with(|| md.to_owned())
            .replace_range(at..end, &corrected);
    }
    out
}
