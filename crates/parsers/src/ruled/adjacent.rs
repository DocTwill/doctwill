//! Rows just outside a drawn table. Every text inside a larger frame must
//! belong to the new row, since the page will skip the entire rectangle.
use super::{Edge, Merge, Region, Shown, Texts, paint};
use crate::pdf_caption::table_label;

/// Text centered just above the rule at the top of a grid. The names of
/// groups share the same number of columns and cover all the values.
pub(super) fn head(region: &mut Region, texts: &Texts, walls: &[Edge], height: f32, limit: usize) {
    let xs = &region.column_rules;
    let width = xs.len() - 1;
    let Some(first) = region.fields.first() else {
        return;
    };
    if !(3..=64).contains(&width)
        || first.len() != width
        || region.fields.len() < 3
        || (region.fields.len() + 1) * width > limit.min(50_000)
        || region.merges.iter().any(|m| m.row == 1)
    {
        return;
    }
    let top = region.bbox.y + region.bbox.height;
    let at =
        |p: &super::Point| p.x >= xs[0] && p.x <= xs[width] && p.y > top && p.y <= top + height;
    let above = texts
        .band(top, top + height)
        .filter(|(p, s)| at(p) && !s.text.trim().is_empty());
    let spans: Vec<_> = above.map(|(_, s)| *s).take(257).collect();
    if spans.is_empty()
        || spans.len() > 256
        || spans
            .iter()
            .any(|s| s.is_invisible || s.wmode != 0 || s.rotation_degrees.abs() > 0.5)
    {
        return;
    }
    let mut fields = paint::fields(spans.iter().copied(), &[], 1, |_| 0);
    let names = &mut fields[0];
    if names.is_empty() || names.len() > width {
        return;
    }
    names.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    let y = names[0].y;
    let named = |s: &str| {
        s.contains(char::is_alphabetic) || matches!(Shown::of(s), Shown::Year | Shown::Date)
    };
    if names.iter().any(|p| {
        let text = p.text();
        (p.y - y).abs() > 0.35 * p.em
            || p.y < top - 0.2 * p.em
            || p.y > top + 1.1 * p.em
            || !named(&text)
            || text.ends_with(['.', '!', '?', ':'])
            || table_label(&text).is_some()
    }) {
        return;
    }
    let skip = usize::from(names[0].x0 >= xs[1] - 1.);
    let values = width - skip;
    if !values.is_multiple_of(names.len()) {
        return;
    }
    let size = values / names.len();
    let drawn = |c: usize| {
        walls
            .iter()
            .any(|w| (w.axis - xs[c]).abs() < 1.5 && w.hi > top + 0.5 * names[0].em)
    };
    // A single name could be a caption. It needs both sides of its own cell.
    if names.len() == 1 && (skip == 0 || !drawn(skip) || !drawn(width)) {
        return;
    }
    if size == 1 {
        // A row of years amongst values can be their head as well.
        let amounts = |row: &Vec<String>| row.iter().skip(1).all(|s| Shown::of(s) == Shown::Number);
        if !region.fields.iter().take(2).all(amounts) {
            return;
        }
    } else {
        let children = &first[skip..];
        let repeated = children
            .chunks_exact(size)
            .all(|group| group == &children[..size]);
        let divided = (1..names.len()).all(|i| drawn(skip + i * size));
        if !children.iter().all(|text| named(text)) || !(repeated || divided) {
            return;
        }
    }
    let mut row = vec![String::new(); width];
    let mut merges = Vec::new();
    for (n, p) in names.iter().enumerate() {
        let c = skip + n * size;
        let (left, right) = (xs[c], xs[c + size]);
        let center = (left + right - p.x0 - p.x1).abs() * 0.5;
        if p.x0 < left - 1.
            || p.x1 > right + 1.
            || (size > 1
                && (center > 0.75 * p.em
                    || walls.iter().any(|w| {
                        w.axis > left + 1.5 && w.axis < right - 1.5 && w.hi > top + 0.5 * p.em
                    })))
        {
            return;
        }
        row[c] = p.text();
        if size > 1 {
            merges.push(Merge {
                row: 1,
                column: c + 1,
                rowspan: 1,
                colspan: size,
            });
        }
    }
    let extent = names
        .iter()
        .map(|p| p.y + p.em - top)
        .fold(0.0_f32, f32::max);
    region.bbox.height += height.min(extent);
    region.fields.insert(0, row);
    for merge in &mut region.merges {
        merge.row += 1;
    }
    merges.append(&mut region.merges);
    region.merges = merges;
}

/// A final row outside all the rules needs the same pitch, baselines and
/// column edges as the preceding rows. This keeps footnotes outside.
pub(super) fn foot(region: &mut Region, texts: &Texts, ys: &[f32], rules: &[Edge], limit: usize) {
    let xs = &region.column_rules;
    let width = xs.len() - 1;
    let rows = region.fields.len();
    if !(3..=64).contains(&width)
        || rows < 3
        || ys.len() < 4
        || (rows + 1) * width > limit.min(50_000)
        || region.fields[rows - 1].len() != width
        || region.merges.iter().any(|m| m.row + m.rowspan > rows - 1)
    {
        return;
    }
    let n = ys.len() - 1;
    let height = ys[n - 1] - ys[n];
    if height < 6. || (ys[n - 2] - ys[n - 1] - height).abs() > height * 0.2 {
        return;
    }
    let low = ys[n] - height;
    let first = rules.partition_point(|e| e.axis.round() < low.round());
    let mut below = rules[first..]
        .iter()
        .take_while(|e| e.axis.round() < ys[n].round());
    if below.any(|e| e.hi > xs[0] && e.lo < xs[width]) {
        return;
    }
    let at = |p: &super::Point| p.x >= xs[0] && p.x <= xs[width] && p.y >= low && p.y < ys[n - 2];
    let span = texts
        .band(low, ys[n - 2])
        .filter(|(p, s)| at(p) && !s.text.trim().is_empty());
    let spans: Vec<_> = span.take(769).collect();
    if spans.len() > 768
        || !spans.iter().any(|(p, _)| p.y < ys[n])
        || spans
            .iter()
            .any(|(_, s)| s.is_invisible || s.wmode != 0 || s.rotation_degrees.abs() > 0.5)
    {
        return;
    }
    let mut bands = Vec::new();
    for (base, top) in [(ys[n - 1], ys[n - 2]), (ys[n], ys[n - 1]), (low, ys[n])] {
        let runs = spans
            .iter()
            .filter(|(p, _)| p.y >= base && p.y < top)
            .map(|(_, s)| *s);
        let col = |p: super::Point| {
            xs.partition_point(|x| *x <= p.x)
                .saturating_sub(1)
                .min(width - 1)
        };
        let band = paint::fields(runs, xs, width, col);
        if band.iter().enumerate().any(|(c, own)| {
            own.is_empty()
                || own.len() > 2
                || c > 0 && (own.len() != 1 || !super::subrows::amount(&own[0].text()))
                || own
                    .iter()
                    .any(|line| line.x0 < xs[c] - 1. || line.x1 > xs[c + 1] + 1.)
        }) {
            return;
        }
        bands.push(band);
    }
    for rows in bands.windows(2) {
        for (above, below) in rows[0].iter().zip(&rows[1]) {
            if above.len() != below.len() {
                return;
            }
            for (a, b) in above.iter().zip(below) {
                let error = 0.35 * a.em.min(b.em);
                let aligned = (a.x0 - b.x0).abs() < error
                    || (a.x1 - b.x1).abs() < error
                    || (a.x0 + a.x1 - b.x0 - b.x1).abs() < 2. * error;
                if !aligned
                    || (a.y - b.y - height).abs() > error
                    || (a.em - b.em).abs() > 0.15 * a.em
                {
                    return;
                }
            }
        }
    }
    let label = &bands[2][0][0].text();
    if !label.contains(char::is_alphabetic)
        || label.ends_with(['.', ':', '!', '?'])
        || table_label(label).is_some()
    {
        return;
    }
    region.bbox.y = low;
    region.bbox.height += height;
    let row = bands.remove(2).into_iter().map(paint::lines_text).collect();
    region.fields.push(row);
}
