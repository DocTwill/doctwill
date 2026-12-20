//! A numeric subtable can start in the middle of a table if a comparison
//! sign makes one row look unlike the measures below it. Reunite only
//! adjoining native tables, never intervening prose or a drawn grid.
use super::{
    compose::{Body, Part},
    ruled::Region,
};
use crate::pdf_sheet::{Frame, Line, Sheet};

type Fields = Vec<Vec<String>>;

fn fields<'a>(part: &'a Part, regions: &'a [Region]) -> Option<&'a Fields> {
    match &part.body {
        Body::Table(rows, merges) if merges.is_empty() => Some(rows),
        Body::Region(i) => {
            let r = regions.get(*i)?;
            (r.merges.is_empty() && r.column_rules.is_empty()).then_some(&r.fields)
        }
        _ => None,
    }
}

fn take(part: &mut Part, regions: &mut [Region]) -> Fields {
    match &mut part.body {
        Body::Table(rows, _) => std::mem::take(rows),
        Body::Region(i) => std::mem::take(&mut regions[*i].fields),
        _ => unreachable!(),
    }
}

// Spaces inserted at a font change can differ between the two readings.
fn printed(line: &Line, row: &[String]) -> bool {
    let ink = |c: &char| !c.is_whitespace();
    line.cells.len() == row.len()
        && line
            .cells
            .iter()
            .zip(row)
            .all(|(c, s)| !s.is_empty() && s.chars().filter(ink).eq(c.text.chars().filter(ink)))
}

fn joins(a: &Part, b: &Part, regions: &[Region], frame: &Frame, limit: usize) -> Option<()> {
    if !matches!(a.body, Body::Region(_)) && !matches!(b.body, Body::Region(_)) {
        return None;
    }
    let (first, next) = (fields(a, regions)?, fields(b, regions)?);
    let header = first.first()?;
    let width = header.len();
    let last = first.last()?;
    if first.len() < 2
        || next.len() < 2
        || [last, &next[0], &next[1]]
            .iter()
            .any(|row| row.len() != width)
        || (first.len() + next.len()).saturating_mul(width) > limit
    {
        return None;
    }
    // Two columns of measures continue past the cut. The upper table must
    // really name them, and the lower one must begin with data.
    let amount = |s: &str| {
        use doctwill_core::Shown;
        s.contains(char::is_numeric)
            && !s.contains(char::is_alphabetic)
            && !matches!(Shown::of(s), Shown::Year | Shown::Date)
    };
    let mut continued = (1..width).filter(|&i| {
        header[i].contains(char::is_alphabetic) && amount(&last[i]) && amount(&next[0][i])
    });
    // Repeating a unit or symbol with different amounts does not
    // distinguish the column names that may stand above the fragment.
    let label = |i: usize| header[i].chars().filter(|c| c.is_alphabetic());
    let name = label(continued.next()?);
    if !continued.any(|i| label(i).ne(name.clone()))
        || !last[0].contains(char::is_alphabetic)
        || !next[0][0].contains(char::is_alphabetic)
    {
        return None;
    }
    // The whole printed lines, including every field and in this order,
    // must be consecutive. This also excludes a title painted out of order.
    let at = frame.lines.partition_point(|line| line.y >= a.rect.y);
    let above = frame.lines.get(at.checked_sub(1)?)?;
    let below = frame.lines.get(at)?;
    let after = frame.lines.get(at + 1)?;
    if !printed(above, last) || !printed(below, &next[0]) || !printed(after, &next[1]) {
        return None;
    }
    // A real row break follows the local pitch to within the baseline
    // tolerance used in visual_order. A new heading can have its own face.
    let em = above.size.min(below.size).min(after.size);
    let pitch = below.y - after.y;
    if (above.y - below.y - pitch).abs() > 0.2 * em {
        return None;
    }
    for ((x, y), z) in above.cells.iter().zip(&below.cells).zip(&after.cells) {
        if x.bold != y.bold
            || y.bold != z.bold
            || (y.size - z.size).abs() > 0.2 * em
            || (x.size - y.size).abs() > 0.2 * em
        {
            return None;
        }
        // Use the same left, right or centre alignment as pdf_aligned.
        let edge = (x.x0 - y.x0).abs().min((x.x1 - y.x1).abs());
        if edge.min((x.x0 + x.x1 - y.x0 - y.x1).abs() * 0.5) > 0.45 * em {
            return None;
        }
    }
    Some(())
}

pub(super) fn join(
    parts: &mut Vec<Part>,
    regions: &mut [Region],
    sheet: Option<&Sheet>,
    limit: usize,
) {
    let Some(frame) = sheet.and_then(|s| s.frames.iter().find(|f| f.turn == 0)) else {
        return;
    };
    if !regions.iter().any(|r| r.column_rules.is_empty()) {
        return;
    }
    for mut part in std::mem::take(parts) {
        if let Some(prev) = parts.last_mut()
            && joins(prev, &part, regions, frame, limit).is_some()
        {
            let mut rows = take(prev, regions);
            rows.append(&mut take(&mut part, regions));
            prev.body = Body::Table(rows, vec![]);
            prev.rect = prev.rect.union(&part.rect);
        } else {
            parts.push(part);
        }
    }
}
