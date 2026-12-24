//! Plan rectangular mosaics before the existing one-column band pass.
//! Work from image-space edges so an out-of-order page, mirror or quarter
//! turn still gives the original sample order.
use super::pictures::Direction;
use doctwill_pdf::extractors::images::PdfImageHandle;
use std::collections::HashMap;

pub(super) struct Grid {
    pub cells: Vec<usize>,
    pub columns: usize,
}

const EDGE: f32 = 0.5;

/// Use a small spatial index. Ambiguous corners must not choose one of
/// several drawings that happen to start at the same place.
fn key(x: f32, y: f32) -> (i64, i64) {
    (x.floor() as i64, y.floor() as i64)
}

fn meets(a: &PdfImageHandle<'_>, b: &PdfImageHandle<'_>, across: bool) -> bool {
    if a.has_mask() != b.has_mask()
        || a.color_space != b.color_space
        || a.indexed_base() != b.indexed_base()
        || a.bits_per_component != b.bits_per_component
        || (across && a.height != b.height)
        || (!across && a.width != b.width)
    {
        return false;
    }
    let (m, n) = (a.placement(), b.placement());
    let same = |x: f32, y: f32| x.hypot(y) < EDGE;
    let w = b.width as f32 / a.width as f32;
    let h = b.height as f32 / a.height as f32;
    Direction::of(m, 0) == Direction::of(n, 0)
        && same(m.a * w - n.a, m.b * w - n.b)
        && same(m.c * h - n.c, m.d * h - n.d)
        && if across {
            same(m.e + m.a - n.e, m.f + m.b - n.f)
        } else {
            same(m.e + m.a - n.e - n.a - n.c, m.f + m.b - n.f - n.b - n.d)
        }
}

pub(super) fn grids(pics: &[PdfImageHandle<'_>], limit: u64) -> Vec<Grid> {
    if pics.len() < 4 {
        return vec![];
    }
    let mut origins = HashMap::new();
    for (i, p) in pics.iter().enumerate() {
        let m = p.placement();
        if p.width == 0 || p.height == 0 || m.a.hypot(m.b) < 1.0 || m.c.hypot(m.d) < 1.0 {
            continue;
        }
        origins
            .entry(key(m.e + m.c, m.f + m.d))
            .and_modify(|j| *j = usize::MAX)
            .or_insert(i);
    }
    let mut edges = vec![[None; 2]; pics.len()];
    let mut incoming = vec![0usize; pics.len()];
    for (i, p) in pics.iter().enumerate() {
        let m = p.placement();
        if origins.get(&key(m.e + m.c, m.f + m.d)) != Some(&i) {
            continue;
        }
        let mut neighbour = |x: f32, y: f32, across| {
            let (u, v) = key(x, y);
            let mut pick = None;
            for dx in -1..=1 {
                for dy in -1..=1 {
                    let cell = (u.saturating_add(dx), v.saturating_add(dy));
                    let Some(&j) = origins.get(&cell) else {
                        continue;
                    };
                    let Some(other) = pics.get(j) else { continue };
                    let n = other.placement();
                    if (n.e + n.c - x).hypot(n.f + n.d - y) < EDGE && meets(p, other, across) {
                        if pick.is_some() {
                            return None;
                        }
                        pick = Some(j);
                    }
                }
            }
            if let Some(j) = pick {
                incoming[j] += 1;
            }
            pick
        };
        edges[i] = [
            neighbour(m.e + m.c + m.a, m.f + m.d + m.b, true),
            neighbour(m.e, m.f, false),
        ];
    }
    let mut seen = vec![false; pics.len()];
    let mut grids = Vec::new();
    for first in 0..pics.len() {
        if incoming[first] != 0 || edges[first].contains(&None) {
            continue;
        }
        let mut cells: Vec<usize> = Vec::new();
        let mut columns = 0;
        let mut area = 0u64;
        let mut next = Some(first);
        // Each tile is visited at most once, even if a malformed graph
        // has a cycle or two neighbours compete for the same place.
        let mut rectangle = || {
            while let Some(start) = next {
                let row = cells.len();
                next = edges[start][1];
                let mut right = Some(start);
                while let Some(i) = right {
                    let col = cells.len() - row;
                    if std::mem::replace(&mut seen[i], true)
                        || incoming[i] != usize::from(col != 0) + usize::from(row != 0)
                        || (row != 0
                            && (col >= columns || edges[cells[row - columns + col]][1] != Some(i)))
                        || edges[i][1].is_some() != next.is_some()
                    {
                        return None;
                    }
                    let p = &pics[i];
                    area = area.checked_add(u64::from(p.width) * u64::from(p.height))?;
                    if area > limit {
                        return None;
                    }
                    cells.push(i);
                    right = edges[i][0];
                }
                if row == 0 {
                    columns = cells.len();
                } else if cells.len() - row != columns {
                    return None;
                }
            }
            Some(())
        };
        if rectangle().is_some() {
            grids.push(Grid { cells, columns });
        }
    }
    grids
}
