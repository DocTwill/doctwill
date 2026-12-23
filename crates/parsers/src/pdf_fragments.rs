//! A numeric subtable can start in the middle of a table if a comparison
//! sign makes one row look unlike the measures below it. Reunite only
//! adjoining native tables, never intervening prose or a drawn grid.
use super::{
    compose::{Body, Part},
    ruled::Region,
};
use crate::pdf_sheet::{Frame, Line, Sheet};
use doctwill_core::Merge;

type Fields = Vec<Vec<String>>;

fn fields<'a>(part: &'a Part, regions: &'a [Region]) -> Option<(&'a Fields, &'a [Merge])> {
    match &part.body {
        Body::Table(rows, merges) => Some((rows, merges)),
        Body::Region(i) => {
            let r = regions.get(*i)?;
            (r.column_rules.is_empty()).then_some((&r.fields, &r.merges))
        }
        _ => None,
    }
}

fn take(part: &mut Part, regions: &mut [Region]) -> (Fields, Vec<Merge>) {
    match &mut part.body {
        Body::Table(rows, merges) => (std::mem::take(rows), std::mem::take(merges)),
        Body::Region(i) => {
            let r = &mut regions[*i];
            (std::mem::take(&mut r.fields), std::mem::take(&mut r.merges))
        }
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
    let ((first, merges), (next, lower)) = (fields(a, regions)?, fields(b, regions)?);
    if !lower.is_empty() {
        return None;
    }
    // Headings over several columns stand above the names of the columns.
    let headings = merges.iter().map(|m| m.row + m.rowspan - 1).max();
    let first = first.get(headings.unwrap_or(0)..)?;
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
            let (mut rows, merges) = take(prev, regions);
            rows.append(&mut take(&mut part, regions).0);
            prev.body = Body::Table(rows, merges);
            prev.rect = prev.rect.union(&part.rect);
        } else {
            parts.push(part);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::paint::tests::run;
    use super::*;
    use doctwill_pdf::geometry::Rect;

    const ROWS: [[&str; 3]; 6] = [
        ["", "In 2024", ""],
        ["Site", "Visits", "Tests"],
        ["North", "411", "20"],
        ["South", "418", "23"],
        ["East", "425", "26"],
        ["West", "432", "29"],
    ];

    #[test]
    fn the_ruled_end_of_a_table_joins_rows_below_a_heading_over_two_columns() {
        let mut spans = Vec::new();
        for (i, row) in ROWS.iter().enumerate() {
            for (text, x) in row
                .iter()
                .zip([72., 200., 300.])
                .filter(|t| !t.0.is_empty())
            {
                spans.push(run(text, x, 700. - 14. * i as f32, 5., spans.len()));
            }
        }
        let sheet = Sheet::new(1, (612., 792.), &spans, &[], &[], false);
        let fields = |rows: &[[&str; 3]]| -> Fields {
            rows.iter().map(|r| r.map(String::from).to_vec()).collect()
        };
        let part = |y: f32, height: f32, body: Body| Part {
            rect: Rect::new(72., y, 260., height),
            body,
        };
        let merge = |row: usize| Merge {
            row,
            column: 2,
            rowspan: 1,
            colspan: 2,
        };
        // Four rows, and two of a region that is ruled below its rows only.
        let joined = |upper: Vec<Merge>, lower: Vec<Merge>| {
            let mut parts = vec![
                part(657., 53., Body::Table(fields(&ROWS[..4]), upper)),
                part(629., 25., Body::Region(0)),
            ];
            let mut regions = vec![Region {
                column_rules: vec![],
                bbox: parts[1].rect,
                fields: fields(&ROWS[4..]),
                merges: lower,
            }];
            join(&mut parts, &mut regions, Some(&sheet), 10_000);
            match &parts[..] {
                [
                    Part {
                        body: Body::Table(rows, merges),
                        ..
                    },
                ] => Some((
                    rows.len(),
                    merges.iter().map(|m| (m.row, m.colspan)).collect(),
                )),
                _ => None,
            }
        };
        assert_eq!(joined(vec![merge(1)], vec![]), Some((6, vec![(1, 2)])));
        // The names stand below the last heading, and merged values say nothing of the columns.
        assert_eq!(joined(vec![merge(3)], vec![]), None);
        assert_eq!(joined(vec![merge(1)], vec![merge(1)]), None);
    }
}
