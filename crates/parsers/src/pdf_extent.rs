//! How far a table reaches below its caption.
use super::{
    pdf_caption::{Mark, title},
    pdf_sheet::{Area, Frame, Line},
    pdf_side::run,
};

/// Number of cells of a line between the sides of `edge`.
fn inside(l: &Line, edge: &Area) -> usize {
    let cells = l.cells.iter();
    cells
        .filter(|c| c.x0 < edge.x1 - 2. && c.x1 > edge.x0 + 2.)
        .count()
}

/// Below the names of the columns the rows follow closely. Below the last row
/// come notes and, after a gap, the next text.
fn goes_on(above: &[&Line], below: &[&Line], edge: &Area) -> bool {
    let mut y = edge.y0;
    for (i, l) in below.iter().take(4).enumerate() {
        let limit = match i {
            0 if above.len() <= 3 => 3.5,
            0 => 2.2,
            _ => 1.8,
        };
        if y - l.y > limit * l.size {
            return false;
        }
        if inside(l, edge) >= 2 {
            return true;
        }
        y = l.y;
    }
    false
}

/// The rows under a caption and its title. Prose below the table is no part of
/// it. The other page tells the line above the footer. `cells` are the boxes
/// that are no background.
pub fn under(
    (frame, skip, cells): (&Frame, &[bool], &[Area]),
    other: &Frame,
    mark: &Mark,
    marks: &[Mark],
) -> Area {
    let line = &frame.lines[mark.line];
    let name = line.cells[mark.cell].x0;
    let next = marks
        .iter()
        .filter(|m| m.line > mark.line && frame.lines[m.line].cells[m.cell].x0 >= name - 6.)
        .map(|m| m.line)
        .min()
        .unwrap_or(frame.lines.len());
    // A header that all parts repeat looks like a running line.
    let usual = |i: &usize| !skip[*i];
    let start = mark.line + title(frame, mark).len();
    let end = (start..next).rev().find(usual).map_or(start, |i| i + 1);
    // The first edge under the title shows how wide the table is.
    let head = frame.lines.get(start).filter(|_| start < end);
    let side = head.and_then(|l| {
        let (high, low) = (frame.lines[start - 1].y, l.y - 1.2 * l.size);
        let mut edges = frame.edges(true).iter().copied();
        edges.find(|e| {
            (low..high).contains(&e.y0) && e.width() >= 60. && e.x0 < name + 6. && e.x1 > name
        })
    });
    let side = side.unwrap_or(Area {
        x0: name - 6.,
        y0: 0.,
        x1: f32::INFINITY,
        y1: 0.,
    });
    let body: Vec<usize> = (start..end)
        .filter(|&i| inside(&frame.lines[i], &side) > 0)
        .collect();
    let lines: Vec<&Line> = body.iter().map(|&i| &frame.lines[i]).collect();
    let join = |lines: &[&Line]| lines.iter().map(|l| l.area()).reduce(Area::join);
    // The last edge with the same sides closes the table.
    let close = |p: f32, q: f32, by: f32| (p - q).abs() < by;
    let footer = |e: &Area| {
        let edges = other.edges(false);
        let from = edges.partition_point(|f| f.y0 >= e.y0 + 3.);
        let mut level = edges[from..].iter().take_while(|f| f.y0 > e.y0 - 3.);
        level.any(|f| close(f.width(), e.width(), 1.))
    };
    let last = frame.edges(false).iter().rfind(|e| {
        close(e.x0, side.x0, 4.)
            && close(e.x1, side.x1, 4.)
            && lines.first().is_some_and(|l| e.y0 < l.y)
            && frame.lines.get(next).is_none_or(|l| e.y0 > l.y)
            && !footer(e)
    });
    let closed = last.and_then(|e| {
        let (above, below) = lines.split_at(lines.partition_point(|l| l.y > e.y0));
        (!goes_on(above, below, e)).then(|| join(above)).flatten()
    });
    let rows = || {
        let areas = (0..frame.lines.len()).filter(usual);
        let text = areas.map(|i| frame.lines[i].area()).reduce(Area::join)?;
        join(&run(frame, cells, &body, text.width()).0)
    };
    let mut area = closed.or_else(rows).unwrap_or_else(|| line.area());
    area.x0 = area.x0.max(side.x0 - 2.);
    area.x1 = area.x1.min(side.x1 + 2.);
    area
}
