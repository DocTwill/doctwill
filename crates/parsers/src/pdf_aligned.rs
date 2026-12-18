//! Borderless numeric tables. Require evidence on both axes, including a
//! matching header band, before treating aligned text as a grid.
use super::ruled::Region;
use doctwill_core::Merge;
use doctwill_pdf::{geometry::Rect, layout::TextSpan};

struct Cell {
    bbox: Rect,
    text: String,
}

impl Cell {
    fn numeric(&self) -> bool {
        let mut digits = false;
        for c in self.text.chars() {
            if c.is_ascii_digit() {
                digits = true;
            } else if !"−+-–,.$€£¥()%％ ".contains(c) {
                return false;
            }
        }
        digits
    }

    fn aligned(&self, other: &Self, tolerance: f32) -> bool {
        let a = self.bbox;
        let b = other.bbox;
        (a.x - b.x).abs() < tolerance
            || (a.x + a.width - b.x - b.width).abs() < tolerance
            || (a.center().x - b.center().x).abs() < tolerance
    }
}

struct Row {
    y: f32,
    em: f32,
    cells: Vec<Cell>,
}

impl Row {
    fn new(items: &[&TextSpan]) -> Self {
        let mut cells: Vec<Cell> = Vec::new();
        for s in items {
            let t = s.text.trim();
            if let Some(previous) = cells.last_mut() {
                let gap = s.bbox.x - previous.bbox.x - previous.bbox.width;
                let em = s.font_size.min(previous.bbox.height);
                if gap >= -0.08 * em && gap < 0.38 * em {
                    let close = gap < 0.12 * em && !s.text.starts_with(char::is_whitespace);
                    if !(close
                        && (super::pdf_numbers::numeric_boundary(&previous.text, t)
                            || previous.text.ends_with(char::is_alphabetic)
                                && t.starts_with(char::is_lowercase)))
                    {
                        previous.text.push(' ');
                    }
                    previous.text.push_str(t);
                    previous.bbox = previous.bbox.union(&s.bbox);
                    continue;
                }
            }
            cells.push(Cell {
                bbox: s.bbox,
                text: t.to_string(),
            });
        }
        Self {
            y: items[0].bbox.y,
            em: items[0].font_size.clamp(5., 24.),
            cells,
        }
    }
    fn detail(&self) -> bool {
        (3..=32).contains(&self.cells.len())
            && self.cells[0].text.chars().any(char::is_alphabetic)
            && self.cells[1..].iter().all(Cell::numeric)
    }
    fn near(&self, lower: &Self) -> bool {
        let delta = self.y - lower.y;
        delta >= self.em * 0.65 && delta <= self.em * 2.55
    }
}

fn detect(rows: &[Row], start: usize, limit: usize) -> Option<(usize, Region)> {
    let anchor = &rows[start];
    let header = &rows[start - 1];
    if !anchor.detail() || !header.near(anchor) || header.detail() {
        return None;
    }
    let n = anchor.cells.len();
    let skip = n.checked_sub(header.cells.len())?;
    if skip > 1
        || !header
            .cells
            .iter()
            .any(|c| c.text.chars().any(char::is_alphabetic))
        || !header
            .cells
            .iter()
            .zip(&anchor.cells[skip..])
            .all(|(h, v)| h.aligned(v, anchor.em * 1.5))
    {
        return None;
    }
    let mut end = start + 1;
    while end < rows.len() {
        let next = &rows[end];
        if !next.detail()
            || !rows[end - 1].near(next)
            || next.cells.len() != n
            || !anchor
                .cells
                .iter()
                .zip(&next.cells)
                .all(|(a, b)| a.aligned(b, anchor.em * 0.45))
        {
            break;
        }
        end += 1;
    }
    if end - start < 3 || (end - start + 2) * n > limit {
        return None;
    }
    // Reject adjacent misaligned detail rows rather than silently making
    // one row part of the table and the next part of the prose.
    if end < rows.len() && rows[end - 1].near(&rows[end]) && rows[end].detail() {
        return None;
    }
    let mut first = start - 1;
    let mut fields = Vec::new();
    let mut merges = Vec::new();
    if skip == 1 && first > 0 {
        let parent = &rows[first - 1];
        if parent.near(header)
            && (2..header.cells.len()).contains(&parent.cells.len())
            && parent
                .cells
                .iter()
                .all(|c| c.text.chars().any(char::is_alphabetic))
        {
            // Infer spanning headers only when all groups have a unique
            // center and the children are fully accounted for.
            let mut top = vec![String::new(); n];
            let mut j = 1;
            for h in &parent.cells {
                let left = anchor.cells[j].bbox.x;
                let mut possible = (j..n).filter(|&right| {
                    let last = anchor.cells[right].bbox;
                    ((left + last.x + last.width) * 0.5 - h.bbox.center().x).abs() < anchor.em * 1.5
                });
                let last = possible.next()?;
                if possible.next().is_some() {
                    return None;
                }
                top[j] = h.text.clone();
                if last > j {
                    merges.push(Merge {
                        row: 1,
                        column: j + 1,
                        rowspan: 1,
                        colspan: last - j + 1,
                    });
                }
                j = last + 1;
                if j == n {
                    break;
                }
            }
            if j != n || top.iter().filter(|v| !v.is_empty()).count() != parent.cells.len() {
                return None;
            }
            fields.push(top);
            first -= 1;
        }
    }
    for row in &rows[start - 1..end] {
        let mut parts = vec![String::new(); n - row.cells.len()];
        parts.extend(row.cells.iter().map(|c| c.text.clone()));
        fields.push(parts);
    }
    let bbox = rows[first..end]
        .iter()
        .flat_map(|r| r.cells.iter())
        .map(|c| c.bbox)
        .reduce(|a, b| a.union(&b))?;
    // The caller excludes spans by center. Adjacent bands must not collide.
    for i in [first.checked_sub(1), Some(end)].into_iter().flatten() {
        if rows.get(i).is_some_and(|r| {
            r.cells
                .iter()
                .any(|c| bbox.contains_point(&c.bbox.center()))
        }) {
            return None;
        }
    }
    Some((
        end,
        Region {
            column_rules: vec![],
            bbox,
            fields,
            merges,
        },
    ))
}

fn regions(items: &[&TextSpan], md: &str, limit: usize) -> Vec<Region> {
    if !(12..=5000).contains(&items.len())
        || md.contains("](")
        || md.contains("<table")
        || items
            .iter()
            .filter(|s| s.text.as_bytes().first().is_some_and(u8::is_ascii_digit))
            .take(6)
            .count()
            < 6
    {
        return vec![];
    }
    let rows = items
        .chunk_by(|a, b| (a.bbox.y - b.bbox.y).abs() < a.font_size.clamp(6., 18.) * 0.18)
        .map(Row::new)
        .collect::<Vec<_>>();
    let mut result = Vec::new();
    let mut i = 1;
    while i < rows.len() {
        if let Some((end, region)) = detect(&rows, i, limit) {
            result.push(region);
            i = end + 1;
        } else {
            i += 1;
        }
    }
    result
}

// An incomplete rectangle often outlines just the middle of a table.
// Extend a lattice only when its columns and its rows form a contiguous
// submatrix of the larger grid. Never replace a declared spanning cell.
pub fn supplement(regions_out: &mut Vec<Region>, items: &[&TextSpan], md: &str, limit: usize) {
    for larger in regions(items, md, limit) {
        // If the original representation already kept each ordinary
        // data row intact, keep its prose, headings and reading order.
        if regions_out.is_empty()
            && larger.merges.is_empty()
            && md.contains('|')
            && larger
                .fields
                .iter()
                .skip(1)
                .all(|r| md.contains(&r.join(" | ")))
        {
            continue;
        }
        let b = larger.bbox;
        let overlaps = |r: &Region| {
            let a = r.bbox;
            a.x < b.x + b.width
                && b.x < a.x + a.width
                && a.y < b.y + b.height
                && b.y < a.y + a.height
        };
        let covered = |r: &Region| {
            if !r.merges.is_empty() || r.fields.is_empty() || r.fields.len() > larger.fields.len() {
                return false;
            }
            let width = r.fields[0].len();
            if width == 0 || width > larger.fields[0].len() {
                return false;
            }
            larger.fields.windows(r.fields.len()).any(|rows| {
                (0..=rows[0].len() - width).any(|offset| {
                    rows.iter()
                        .zip(&r.fields)
                        .all(|(a, b)| a[offset..offset + width] == b[..])
                })
            })
        };
        // Keep the original boundary coordinates when both readers agree.
        // An identical borderless replacement would discard the physical
        // rules needed to determine continuity across a page break.
        if regions_out
            .iter()
            .any(|r| overlaps(r) && r.fields == larger.fields)
        {
            continue;
        }
        if regions_out.iter().filter(|r| overlaps(r)).all(covered) {
            regions_out.retain(|r| !overlaps(r));
            regions_out.push(larger);
        }
    }
}
