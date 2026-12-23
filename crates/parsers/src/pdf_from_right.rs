//! Tables of values on pages that are read from the right.
//!
//! The reading in paint order knows only lines that begin at the left. Such a page is given to it as in a
//! mirror, each stretch of a line as one run whose letters stand in the order in which they are read. Its
//! lines begin at the left then, and so does the first column of its tables. A table can also begin at the
//! left in such a page, so that the page is read once more as it is. Nothing but the tables is taken from
//! both readings, and they go only where the view has their words.
use super::{Body, Context, Group, Links, Part, Plain, Row, compose, grow, paint};
use crate::pdf_sheet::{Area, Blank};
use doctwill_core::titles::{self, Named};
use doctwill_pdf::{geometry::Rect, layout::TextSpan, reads_from_right};

/// No page has more tables.
const MOST: usize = 32;
/// How often the next field of a row is painted on one side of the one before it, for each that is
/// painted on the other side, at least.
const MOSTLY: usize = 2;

/// The tables of values of a page that is read from the right.
pub(super) fn tables(spans: &[TextSpan], ctx: &Context) -> Vec<Part> {
    let placed = spans.iter().any(|s| s.rtl_place.is_some());
    if !placed || !reads_from_right(spans.iter().map(|s| &*s.text)) {
        return Vec::new();
    }
    let Some(runs) = stretches(spans, ctx.blanks).filter(|runs| in_columns(runs)) else {
        return Vec::new();
    };
    let plain = Plain {
        ordered: true,
        ..Plain::default()
    };
    let read = |runs: Vec<TextSpan>, ctx: &Context| {
        let parts = compose(&in_rows(runs), ctx, &plain).map(|read| read.0);
        let mut parts = parts.unwrap_or_default();
        parts.retain(|part| matches!(&part.body, Body::Table(rows, _) if whole(rows)));
        parts.truncate(MOST);
        parts
    };
    let ends = |s: &TextSpan| [s.bbox.x, s.bbox.x + s.bbox.width];
    let ends = || runs.iter().flat_map(ends);
    let width = ends().fold(f32::MAX, f32::min) + ends().fold(f32::MIN, f32::max);
    let mirror = |r: Rect| Rect::new(width - r.x - r.width, r.y, r.width, r.height);
    let mut turned = runs.clone();
    for run in &mut turned {
        run.bbox = mirror(run.bbox);
    }
    let boxes = ctx.boxes.iter().map(|b| Area {
        x0: width - b.x1,
        x1: width - b.x0,
        ..*b
    });
    // The runs have the blanks between their words, and a table has no links. They stand in rows, so that
    // no column is painted by itself.
    let seen = Context {
        blanks: &[],
        links: &Links::default(),
        paired: false,
        ..*ctx
    };
    let mirrored = Context {
        regions: &ctx.regions.iter().map(|r| mirror(*r)).collect::<Vec<_>>(),
        boxes: &boxes.collect::<Vec<_>>(),
        ..seen
    };
    let mut out = read(turned, &mirrored);
    out.retain_mut(|table| {
        table.rect = mirror(table.rect);
        begins(table, &runs, true)
    });
    let mut left = read(runs.clone(), &seen);
    left.retain(|table| begins(table, &runs, false));
    out.append(&mut left);
    out
}

/// Whether a page has two lines or more with figures beside something else, as a table of values has.
fn in_columns(runs: &[TextSpan]) -> bool {
    let mut lines: Vec<&TextSpan> = runs.iter().collect();
    lines.sort_by(|a, b| a.bbox.y.total_cmp(&b.bbox.y));
    let figures = |run: &&TextSpan| {
        let count = |kind: fn(char) -> bool| run.text.chars().filter(|c| kind(*c)).count();
        count(char::is_numeric) > count(char::is_alphabetic)
    };
    let rows = lines.chunk_by(|a, b| beside(a, b));
    let rows = rows.filter(|row| row.len() > 1 && row.iter().any(figures));
    rows.take(2).count() == 2
}

/// The groups of a page, those with several tables parted above the title of each one but the first.
pub(super) fn titled(groups: Vec<Group>) -> Vec<Group> {
    let title = |row: &Row| match &row.cells[..] {
        [cell] => {
            let text = paint::cell_text(cell);
            titles::title(&text).is_some_and(|(named, _)| named == Named::Table)
        }
        _ => false,
    };
    let mut out = Vec::with_capacity(groups.len());
    for mut group in groups {
        let (mut cuts, mut table) = (Vec::new(), false);
        for (n, row) in group.rows.iter().enumerate() {
            if table && title(row) {
                cuts.push(n);
                table = false;
            }
            table |= row.cells.len() > 1;
        }
        let from = out.len() + 1;
        let mut parts = Vec::with_capacity(cuts.len());
        for at in cuts.into_iter().rev() {
            parts.push(Group::of(group.axis, group.rows.split_off(at)));
        }
        if !parts.is_empty() {
            let head = group.head;
            group = Group {
                head,
                ..Group::of(group.axis, group.rows)
            };
        }
        out.push(group);
        out.append(&mut parts);
        out[from..].reverse();
    }
    out
}

/// Whether some rows can be a whole table: its first row has the names of its columns, and none of them
/// numbers the lines of a text.
fn whole(rows: &[Vec<String>]) -> bool {
    let named = |row: &Vec<String>| row.iter().filter(|f| !f.is_empty()).all(|f| grow::label(f));
    rows.first().is_some_and(named) && !numbers_lines(rows)
}

/// Whether some rows are the lines of a text with their numbers at the margin. The numbers count up by one
/// there, and beside them stands a text. Years count too, but beside them stand values.
fn numbers_lines(rows: &[Vec<String>]) -> bool {
    let last = rows.iter().map(Vec::len).max().unwrap_or(0).max(1) - 1;
    let number = |word: &str| {
        let digit = |c: char| match c {
            '0'..='9' | '\u{660}'..='\u{669}' | '\u{6f0}'..='\u{6f9}' => Some(c as u32 & 0xf),
            _ => None,
        };
        let add = |sum: u32, c| digit(c).and_then(|n| sum.checked_mul(10)?.checked_add(n));
        word.chars().try_fold(0, add)
    };
    [0, last].into_iter().any(|column| {
        let (mut numbers, mut lines, mut texts) = (Vec::new(), 0, 0);
        for row in rows {
            let words = row
                .get(column)
                .map_or("", String::as_str)
                .split_whitespace();
            let own: Vec<u32> = words.map(number).collect::<Option<_>>().unwrap_or_default();
            if own.is_empty() {
                continue;
            }
            numbers.extend(own);
            let beside = row.iter().enumerate().filter(|(n, _)| *n != column);
            let mut beside = beside
                .map(|(_, field)| field)
                .filter(|field| !field.is_empty());
            let text = beside.next().is_none_or(|field| !grow::value(field));
            lines += 1;
            texts += usize::from(text && beside.next().is_none());
        }
        let next = numbers
            .windows(2)
            .filter(|pair| pair[1].checked_sub(pair[0]) == Some(1));
        numbers.len() > 2 && next.count() * 4 >= (numbers.len() - 1) * 3 && texts * 4 >= lines * 3
    })
}

/// The runs of a page with those of a row painted from the left, also where the page paints all of them
/// from the right.
fn in_rows(mut runs: Vec<TextSpan>) -> Vec<TextSpan> {
    runs.sort_by_key(|s| s.sequence);
    let backwards = |a: &TextSpan, b: &TextSpan| beside(a, b) && b.bbox.x < a.bbox.x;
    for row in runs.chunk_by_mut(backwards) {
        for i in 0..row.len() / 2 {
            let j = row.len() - 1 - i;
            let last = row[j].sequence;
            row[j].sequence = std::mem::replace(&mut row[i].sequence, last);
        }
    }
    runs
}

/// Whether two runs stand on one line.
fn beside(a: &TextSpan, b: &TextSpan) -> bool {
    (a.bbox.y - b.bbox.y).abs() < 0.4 * a.font_size.max(b.font_size)
}

/// The runs of a page in the order in which they are read, those of one stretch of a line as one run.
fn stretches(spans: &[TextSpan], blanks: &[Blank]) -> Option<Vec<TextSpan>> {
    let (mut placed, rest): (Vec<_>, Vec<_>) = (spans.iter()).partition(|s| s.rtl_place.is_some());
    placed.sort_by_key(|s| s.rtl_place);
    let stretch = |s: &TextSpan| s.rtl_place.map(|place| place.0);
    let mut out = Vec::new();
    for runs in placed.chunk_by(|a, b| stretch(a) == stretch(b)) {
        let longest = runs.iter().max_by_key(|s| s.text.len())?;
        let rect = runs[1..].iter().fold(runs[0].bbox, |r, s| r.union(&s.bbox));
        out.push(TextSpan {
            text: runs.iter().map(|s| s.text.as_str()).collect(),
            bbox: Rect {
                x: rect.x,
                width: rect.width,
                ..longest.bbox
            },
            sequence: runs.iter().map(|s| s.sequence).min()?,
            char_widths: Vec::new(),
            char_x_offsets: Vec::new(),
            rtl_place: None,
            rtl_glyphs: None,
            ..(*longest).clone()
        });
    }
    // Lines of Latin words or numbers alone are read from the left.
    let rest: Vec<TextSpan> = rest.into_iter().cloned().collect();
    for piece in paint::pieces_over(&rest, blanks, true)? {
        let longest = piece.bits.iter().max_by_key(|bit| bit.text.len())?.span;
        let text = piece.text();
        if !piece.level() {
            continue;
        }
        out.push(TextSpan {
            text,
            bbox: Rect::new(piece.x0, piece.y, piece.x1 - piece.x0, longest.bbox.height),
            sequence: piece.bits.iter().map(|bit| bit.span.sequence).min()?,
            char_widths: Vec::new(),
            char_x_offsets: Vec::new(),
            ..longest.clone()
        });
    }
    Some(out)
}

/// Whether the first column of a table is the one at the right, or the one at the left. The fields of a row
/// are painted in the order in which they are read, or all lines of the page from the left. Then the names
/// of the rows tell it, as they do in a table of Latin words.
fn begins(table: &Part, runs: &[TextSpan], right: bool) -> bool {
    let Body::Table(rows, _) = &table.body else {
        return false;
    };
    let inside = |s: &&TextSpan| table.rect.contains_point(&paint::centre(s));
    let mut inside: Vec<&TextSpan> = runs.iter().filter(inside).collect();
    inside.sort_by_key(|s| s.sequence);
    let (mut to_left, mut to_right) = (0, 0);
    for pair in inside.windows(2).filter(|pair| beside(pair[0], pair[1])) {
        let leftwards = pair[1].bbox.x < pair[0].bbox.x;
        to_left += usize::from(leftwards);
        to_right += usize::from(!leftwards);
    }
    let words = reads_from_right(rows.iter().flatten().map(String::as_str));
    if words && to_left > MOSTLY * to_right {
        return right;
    }
    let names = |a: Option<&String>, b: Option<&String>| {
        a.is_some_and(|a| grow::label(a)) && b.is_some_and(|b| grow::value(b))
    };
    let first = rows.iter().filter(|row| names(row.first(), row.last()));
    let last = rows.iter().filter(|row| names(row.last(), row.first()));
    let (first, last) = (first.count(), last.count());
    if first > MOSTLY * last || last > MOSTLY * first {
        return first > last;
    }
    let (on, back) = if right {
        (to_left, to_right)
    } else {
        (to_right, to_left)
    };
    !words && on > MOSTLY * back
}
