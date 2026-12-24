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
