//! Borderless numeric tables. Require evidence on both axes, including a
//! matching header band, before treating aligned text as a grid.
use super::{pdf::several, ruled::Region};
use doctwill_core::Merge;
use doctwill_pdf::{geometry::Rect, layout::TextSpan};

struct Cell {
    bbox: Rect,
    text: String,
}

fn numeric(text: &str) -> bool {
    let mut digits = false;
    for c in text.chars() {
        if c.is_ascii_digit() {
            digits = true;
        } else if !"−+-–,.$€£¥()%％ ".contains(c) {
            return false;
        }
    }
    digits
}

impl Cell {
    fn numeric(&self) -> bool {
        numeric(&self.text)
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
    paint: (usize, usize),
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
        let paint = items.iter().fold((usize::MAX, 0), |(first, last), s| {
            (first.min(s.sequence), last.max(s.sequence))
        });
        Self {
            paint,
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
    /// Whether years behind its label name the amounts below.
    fn dated(&self) -> bool {
        self.detail() && several::years(self.cells[1..].iter().map(|c| &*c.text))
    }
    fn near(&self, lower: &Self) -> bool {
        let delta = self.y - lower.y;
        delta >= self.em * 0.65 && delta <= self.em * 2.55
    }
}

/// Whether the third of these rows is no header but a row of a longer table, whose amounts begin in its middle:
/// the two rows above it have their fields at the same places. A row of words below amounts is a header.
fn inside(rows: &[Row], anchor: &Row) -> bool {
    let like = |row: &Row| {
        row.cells.len() == anchor.cells.len()
            && (row.cells.iter().zip(&anchor.cells)).all(|(a, b)| a.aligned(b, anchor.em * 1.5))
    };
    let words = |cell: &Cell| cell.text.chars().any(char::is_alphabetic);
    rows[..2].iter().all(like)
        && rows.windows(2).all(|pair| pair[0].near(&pair[1]))
        && !(rows[1].detail() && rows[2].cells.iter().all(words))
}

/// The letters and digits of a field. The two readings differ in spaces and signs.
fn ink(field: &str) -> String {
    field.chars().filter(|c| c.is_alphanumeric()).collect()
}

/// Whether each of these tables of amounts is a part of one of the others: its rows stand there in their
/// order, with their fields in the same columns, and its names above them. No table has more than `limit`
/// cells.
pub fn within(amounts: &[Region], tables: &[&[Vec<String>]], limit: usize) -> bool {
    let bare = |rows: &&[Vec<String>]| -> Vec<Vec<String>> {
        rows.iter()
            .map(|row| row.iter().map(|field| ink(field)).collect())
            .collect()
    };
    let cells = |rows: &&[Vec<String>]| rows.iter().map(Vec::len).sum::<usize>();
    if tables.iter().map(cells).any(|cells| cells > limit) {
        return false;
    }
    let tables: Vec<_> = tables.iter().map(bare).collect();
    let held = |r: &Region| tables.iter().any(|table| holds(table, &r.fields));
    amounts.iter().all(held)
}

fn holds(table: &[Vec<String>], fields: &[Vec<String>]) -> bool {
    let amounts = |row: &&Vec<String>| {
        row[0].contains(char::is_alphabetic) && row[1..].iter().all(|field| numeric(field))
    };
    let Some(first) = fields.iter().position(|row| amounts(&row)) else {
        return false;
    };
    let mut columns: Option<Vec<usize>> = None;
    let (mut from, mut top) = (0, None);
    for row in &fields[first..] {
        let row: Vec<String> = row.iter().map(|field| ink(field)).collect();
        // The label can go over two lines, of which the smaller table has only one.
        let same = |held: &Vec<String>| {
            let filled = || {
                held.iter()
                    .enumerate()
                    .filter(|(_, field)| !field.is_empty())
            };
            let places: Vec<usize> = filled().map(|(column, _)| column).collect();
            let like = places.len() == row.len()
                && filled()
                    .zip(&row)
                    .enumerate()
                    .all(|(n, ((_, held), field))| {
                        held == field || n == 0 && held.contains(&**field)
                    });
            (like && columns.as_ref().is_none_or(|columns| *columns == places)).then_some(places)
        };
        let Some((n, places)) = (from..table.len()).find_map(|n| Some((n, same(&table[n])?)))
        else {
            return false;
        };
        columns = Some(places);
        top.get_or_insert(n);
        from = n + 1;
    }
    let (columns, top) = (columns.unwrap_or_default(), top.unwrap_or_default());
    let above = |column: usize| {
        table[..top]
            .iter()
            .map(|row| row.get(column).map_or("", |field| field))
            .collect::<String>()
    };
    let all = table[..top].concat().concat();
    fields[..first].iter().enumerate().all(|(n, names)| {
        // A name over several columns can stand in any of them.
        names
            .iter()
            .zip(&columns)
            .all(|(name, &column)| match n + 1 == first {
                true => above(column).contains(&ink(name)),
                false => all.contains(&ink(name)),
            })
    })
}

fn detect(
    rows: &[Row],
    start: usize,
    limit: usize,
    by_rows: &dyn Fn() -> bool,
) -> Option<(usize, Region)> {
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
            || next.dated()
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
    // The page has a reading with the whole table.
    if skip == 0 && start >= 3 && inside(&rows[start - 3..start], anchor) && by_rows() {
        return None;
    }
    // Reject adjacent misaligned detail rows rather than silently making
    // one row part of the table and the next part of the prose.
    let next = rows.get(end).filter(|next| rows[end - 1].near(next));
    if next.is_some_and(|next| next.detail() && !next.dated()) {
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

/// Every run excluded from the surrounding text by this rectangle
/// must be present in the selected cells, in their physical order.
fn covers_print<'a>(
    bbox: &Rect,
    placed: &[(doctwill_pdf::geometry::Point, &str)],
    cells: impl Iterator<Item = &'a str>,
) -> bool {
    let ink = |c: &char| !c.is_whitespace();
    let shown = placed
        .iter()
        .filter(|(p, _)| bbox.contains_point(p))
        .flat_map(|(_, s)| s.chars())
        .filter(ink);
    cells.flat_map(str::chars).filter(ink).eq(shown)
}

/// Several tables can share one printed line of column names. Each must
/// independently account for complete, aligned rows underneath that line.
/// Equal heights throughout are ambiguous with one wide table.
fn neighbors(rows: &[Row], start: usize, limit: usize) -> Option<(usize, Vec<Region>)> {
    let head = &rows[start - 1];
    if !(6..=32).contains(&head.cells.len()) {
        return None;
    }
    // A label followed by a run of periods, or the same measures repeated
    // beside different labels. Other lines of words give no boundary.
    let named = |c: &Cell| c.text.contains(char::is_alphabetic);
    let width = head.cells.len();
    let mut starts: Vec<_> = if head.cells.iter().all(named) {
        let repeated = |&size: &usize| {
            width.is_multiple_of(size)
                && head.cells.chunks_exact(size).skip(1).all(|group| {
                    group[0].text != head.cells[0].text
                        && group[1..]
                            .iter()
                            .zip(&head.cells[1..size])
                            .all(|(a, b)| a.text == b.text)
                })
        };
        let size = (3..=width / 2).find(repeated)?;
        (0..width).step_by(size).collect()
    } else {
        head.cells
            .iter()
            .enumerate()
            .filter_map(|(k, c)| named(c).then_some(k))
            .collect()
    };
    if starts.first() != Some(&0) || starts.len() < 2 {
        return None;
    }
    starts.push(width);
    let mut end = start;
    let mut out = Vec::new();
    let mut rhythm: Option<Vec<f32>> = None;
    let mut independent = false;
    let mut cells = 0;
    for pair in starts.windows(2) {
        let names = &head.cells[pair[0]..pair[1]];
        if names.len() < 3
            || !(names.iter().all(named)
                || several::years(names[1..].iter().map(|c| c.text.as_str())))
        {
            return None;
        }
        let left = if pair[0] == 0 {
            f32::MIN
        } else {
            (head.cells[pair[0] - 1].bbox.right() + names[0].bbox.left()) * 0.5
        };
        let right = head.cells.get(pair[1]).map_or(f32::MAX, |next| {
            (names.last().unwrap().bbox.right() + next.bbox.left()) * 0.5
        });
        let mut fields = vec![names.iter().map(|c| c.text.clone()).collect::<Vec<_>>()];
        let mut bbox = names.iter().map(|c| c.bbox).reduce(|a, b| a.union(&b))?;
        if bbox.left() <= left || bbox.right() >= right {
            return None;
        }
        let mut baselines = vec![];
        let mut last = head.y;
        for (i, row) in rows.iter().enumerate().skip(start) {
            let em = row.em.max(head.em);
            let max = if baselines.is_empty() { 5.0 } else { 3.3 };
            if row.y < last - max * em {
                break;
            }
            let here: Vec<_> = row
                .cells
                .iter()
                .filter(|c| (left..right).contains(&c.bbox.center().x))
                .collect();
            if here.is_empty() {
                continue;
            }
            let data = here.len() == names.len()
                && here[0].text.contains(char::is_alphabetic)
                && here[1..].iter().all(|c| c.numeric())
                && here.iter().zip(names).all(|(c, h)| {
                    c.aligned(h, 0.6 * em) && c.bbox.left() > left && c.bbox.right() < right
                });
            if !data {
                // A partial turn of the same table would leave values outside.
                if here.len() > 1 && here[1..].iter().any(|c| c.numeric()) {
                    return None;
                }
                break;
            }
            let y = here[0].bbox.y;
            if last - y < 0.65 * em {
                return None;
            }
            baselines.push(y);
            last = y;
            end = end.max(i + 1);
            for cell in &here {
                bbox = bbox.union(&cell.bbox);
            }
            fields.push(here.iter().map(|c| c.text.clone()).collect());
        }
        cells += fields.len() * names.len();
        if baselines.len() < 3 || cells > limit {
            return None;
        }
        if let Some(other) = &rhythm {
            independent |= other.len() != baselines.len()
                || other
                    .iter()
                    .zip(&baselines)
                    .any(|(a, b)| (a - b).abs() > 0.35 * head.em);
        }
        rhythm = Some(baselines);
        out.push(Region {
            column_rules: vec![],
            bbox,
            fields,
            merges: vec![],
        });
    }
    independent.then_some((end, out))
}

/// A producer can paint the first or last data row on the other side of
/// the whole table, or of the paragraph immediately beside it. Look for
/// one complete rectangle of amounts with an independently displaced edge.
fn displaced(rows: &[Row], start: usize, limit: usize) -> Option<(usize, Region)> {
    let first = &rows[start];
    let above = start.checked_sub(1).map(|i| &rows[i]);
    let width = first.cells.len();
    if !first.detail()
        || first.dated()
        || above.is_some_and(|r| r.near(first) && r.cells.len() >= width - 1)
    {
        return None;
    }
    let like = |r: &Row| {
        let label = &r.cells[0].text;
        r.cells.len() == width
            && r.detail()
            && !r.dated()
            && !label.ends_with(['.', ':', '!', '?'])
            && crate::pdf_caption::table_label(label).is_none()
            && r.cells
                .iter()
                .zip(&first.cells)
                .all(|(a, b)| a.aligned(b, 0.45 * first.em))
    };
    if !like(first) {
        return None;
    }
    let mut end = start + 1;
    while end < rows.len() && rows[end - 1].near(&rows[end]) && like(&rows[end]) {
        end += 1;
    }
    if end - start < 4 || (end - start) * width > limit {
        return None;
    }
    let body = &rows[start..end];
    let last = &body[body.len() - 1];
    let inside = &body[1..body.len() - 1];
    let begin = inside.iter().map(|r| r.paint.0).min()?;
    let finish = inside.iter().map(|r| r.paint.1).max()?;
    let between = |r: &Row| {
        first.paint.1 < r.paint.0 && r.paint.1 < begin
            || finish < r.paint.0 && r.paint.1 < last.paint.0
    };
    let after = rows.get(end);
    // A caption-like line with dates printed after the prose below it is
    // a boundary. It cannot become a measurement row.
    let footer = after.is_some_and(|r| {
        r.dated()
            && r.cells[0].text.ends_with([':', '：'])
            && rows.get(end + 1).is_some_and(|p| p.paint.1 < r.paint.0)
    });
    let displaced = first.paint.0 > finish
        || last.paint.1 < begin
        || above.is_some_and(between)
        || after.is_some_and(between)
        || footer;
    if !displaced {
        return None;
    }
    let bbox = body
        .iter()
        .flat_map(|r| &r.cells)
        .map(|c| c.bbox)
        .reduce(|a, b| a.union(&b))?;
    let adjacent = above.into_iter().chain(after);
    if adjacent
        .flat_map(|r| &r.cells)
        .any(|c| bbox.contains_point(&c.bbox.center()))
    {
        return None;
    }
    let fields = body
        .iter()
        .map(|r| r.cells.iter().map(|c| c.text.clone()).collect())
        .collect();
    Some((
        end,
        Region {
            column_rules: vec![],
            bbox,
            fields,
            merges: vec![],
        },
    ))
}

/// A repeated short connector between two time columns also supplies
/// boundaries in an unruled timetable without headings.
fn interval(rows: &[Row], start: usize, limit: usize) -> Option<(usize, Region)> {
    let anchor = &rows[start];
    if anchor.cells.len() != 4 {
        return None;
    }
    let clock = |cell: &Cell| {
        let mut text = cell.text.split_whitespace();
        let Some(time) = text.next() else {
            return false;
        };
        time.contains(':')
            && doctwill_core::Shown::of(time) == doctwill_core::Shown::Date
            && text
                .next()
                .is_none_or(|s| s.chars().count() <= 3 && s.chars().all(char::is_alphabetic))
            && text.next().is_none()
    };
    let connector = &anchor.cells[2].text;
    if connector.chars().count() > 4 || !connector.chars().all(char::is_alphabetic) {
        return None;
    }
    let member = |r: &Row| {
        r.cells.len() == 4
            && r.cells[0].text.contains(char::is_alphabetic)
            && r.cells[2].text == *connector
            && clock(&r.cells[1])
            && clock(&r.cells[3])
            && r.cells
                .iter()
                .zip(&anchor.cells)
                .all(|(a, b)| a.aligned(b, 0.5 * anchor.em))
    };
    if !member(anchor) {
        return None;
    }
    let mut end = start + 1;
    while end < rows.len() && rows[end - 1].near(&rows[end]) && member(&rows[end]) {
        end += 1;
    }
    if end - start < 3 || (end - start) * 4 > limit {
        return None;
    }
    let body = &rows[start..end];
    let bbox = body
        .iter()
        .flat_map(|r| &r.cells)
        .map(|c| c.bbox)
        .reduce(|a, b| a.union(&b))?;
    let fields = body
        .iter()
        .map(|r| r.cells.iter().map(|c| c.text.clone()).collect())
        .collect();
    Some((
        end,
        Region {
            bbox,
            fields,
            column_rules: vec![],
            merges: vec![],
        },
    ))
}

/// Display type beside smaller figures can give each record two different
/// baselines. Match their centers and require the complete same column
/// layout on three or more successive records.
fn display(rows: &[Row], start: usize, limit: usize) -> Option<(usize, Region)> {
    let pair = |i: usize| {
        let (a, b) = (rows.get(i)?, rows.get(i + 1)?);
        let (label, values) = if a.cells.len() == 1 { (a, b) } else { (b, a) };
        if label.cells.len() != 1
            || !(2..=24).contains(&values.cells.len())
            || label.em < 1.4 * values.em
            || !values.cells.iter().all(Cell::numeric)
        {
            return None;
        }
        let name = &label.cells[0];
        if !name.text.contains(char::is_alphabetic)
            || name.text.ends_with(['.', '?', ':'])
            || name.bbox.right() + values.em > values.cells[0].bbox.left()
            || (name.bbox.center().y - values.cells[0].bbox.center().y).abs() > 0.6 * values.em
        {
            return None;
        }
        Some((label, values))
    };
    let (first, base) = pair(start)?;
    let width = base.cells.len() + 1;
    let mut fields = Vec::new();
    let mut bbox = first.cells[0].bbox;
    let mut end = start;
    let mut last = None::<f32>;
    while let Some((label, values)) = pair(end) {
        let same = values.cells.len() == base.cells.len()
            && label.cells[0].aligned(&first.cells[0], 0.35 * first.em)
            && values
                .cells
                .iter()
                .zip(&base.cells)
                .all(|(a, b)| a.aligned(b, 0.45 * base.em));
        if !same
            || last.is_some_and(|y| !(0.85 * first.em..3.5 * first.em).contains(&(y - label.y)))
        {
            break;
        }
        last = Some(label.y);
        let mut row = vec![];
        for cell in label.cells.iter().chain(&values.cells) {
            row.push(cell.text.clone());
            bbox = bbox.union(&cell.bbox);
        }
        fields.push(row);
        end += 2;
    }
    if fields.len() < 3 || fields.len() * width > limit {
        return None;
    }
    Some((
        end,
        Region {
            bbox,
            fields,
            column_rules: vec![],
            merges: vec![],
        },
    ))
}

/// A small rotation of the whole page keeps it out of the ordinary
/// horizontal reading. It still has to pass every test of a tilted
/// numeric table, including complete coverage of the enclosed text.
pub(super) fn sloping(spans: &[TextSpan], md: &str, limit: usize) -> Option<Region> {
    if !(12..=5000).contains(&spans.len()) || md.contains("](") || md.contains("<table") {
        return None;
    }
    let first = spans.iter().find(|s| !s.text.trim().is_empty())?;
    let angle = first.rotation_degrees;
    if !(0.5..=5.5).contains(&angle.abs()) {
        return None;
    }
    let items: Vec<_> = spans.iter().filter(|s| !s.text.trim().is_empty()).collect();
    if items.iter().any(|s| {
        s.is_invisible
            || s.wmode != 0
            || s.mcid.is_some()
            || (s.rotation_degrees - angle).abs() > 0.4
            || !s.bbox.x.is_finite()
            || !s.bbox.y.is_finite()
    }) {
        return None;
    }
    tilted(&items, limit)
}

/// On a tilted page the right edges of numeric columns still repeat even
/// when their baselines cross the next row. Estimate one common slope and
/// verify every value against it instead of widening the line tolerance.
fn tilted(items: &[&TextSpan], limit: usize) -> Option<Region> {
    let years = items.iter().filter(|s| {
        s.text.len() == 4 && doctwill_core::Shown::of(&s.text) == doctwill_core::Shown::Year
    });
    if years.take(2).count() < 2 {
        return None;
    }
    let mut values: Vec<_> = items
        .iter()
        .copied()
        .filter(|s| numeric(s.text.trim()))
        .collect();
    if values.len() < 8 {
        return None;
    }
    values.sort_by(|a, b| a.bbox.right().total_cmp(&b.bbox.right()));
    let em = values[0].font_size.clamp(5., 24.);
    let mut columns = Vec::new();
    for column in values.chunk_by_mut(|a, b| (a.bbox.right() - b.bbox.right()).abs() < 0.35 * em) {
        if column.len() < 4 || columns.len() >= 24 {
            return None;
        }
        column.sort_by(|a, b| b.bbox.y.total_cmp(&a.bbox.y));
        if column
            .windows(2)
            .any(|w| !(0.85 * em..3.5 * em).contains(&(w[0].bbox.y - w[1].bbox.y)))
        {
            return None;
        }
        columns.push(&*column);
    }
    let first = columns[0];
    let last = *columns.last()?;
    let count = first.len();
    if columns.len() < 2
        || (columns.len() + 1) * count > limit
        || columns.iter().any(|c| c.len() != count)
        || !several::years(columns.iter().map(|c| c[0].text.trim()))
    {
        return None;
    }
    // Estimate the slope over all records. Rounding on a single
    // heading can move the opposite end of a narrow table by a line.
    let (mut square, mut product) = (0., 0.);
    for (a, b) in first.iter().zip(last) {
        let dx = b.bbox.right() - a.bbox.right();
        if dx < 5. * em {
            return None;
        }
        square += dx * dx;
        product += dx * (b.bbox.y - a.bbox.y);
    }
    let slope = product / square;
    if !(0.005..=0.09).contains(&slope.abs()) {
        return None;
    }
    let y = |s: &TextSpan| s.bbox.y - slope * s.bbox.right();
    let data = |s: &TextSpan| {
        !numeric(s.text.trim())
            && s.text.contains(char::is_alphabetic)
            && s.bbox.right() < first[0].bbox.x - em
    };
    let mut labels: Vec<_> = items.iter().copied().filter(|s| data(s)).collect();
    let level = |s: &TextSpan| s.bbox.y - slope * s.bbox.x;
    labels.sort_by(|a, b| level(b).total_cmp(&level(a)));
    let mut fields = Vec::new();
    let mut bbox = first[0].bbox;
    let mut edge = None::<f32>;
    for (n, reference) in first.iter().enumerate() {
        let target = y(reference);
        let mut row = vec![String::new()];
        if n > 0 {
            let at = labels.partition_point(|s| level(s) > target + 0.4 * em);
            let label = *labels.get(at)?;
            if level(label) < target - 0.4 * em
                || labels
                    .get(at + 1)
                    .is_some_and(|s| level(s) >= target - 0.4 * em)
                || (label.bbox.x - *edge.get_or_insert(label.bbox.x)).abs() > 0.5 * em
            {
                return None;
            }
            bbox = bbox.union(&label.bbox);
            row[0] = label.text.trim().to_string();
        }
        for column in &columns {
            let s = column[n];
            if (y(s) - target).abs() > 0.3 * em {
                return None;
            }
            row.push(s.text.trim().to_string());
            bbox = bbox.union(&s.bbox);
        }
        fields.push(row);
    }
    let inside = items
        .iter()
        .filter(|s| bbox.contains_point(&s.bbox.center()))
        .count();
    if inside != count * (columns.len() + 1) - 1 || slope.abs() * bbox.width < em {
        return None;
    }
    Some(Region {
        bbox,
        fields,
        column_rules: Vec::new(),
        merges: Vec::new(),
    })
}

/// Each region and whether an edge row or shared header requires the whole structure.
fn regions(
    items: &[&TextSpan],
    md: &str,
    limit: usize,
    by_rows: &dyn Fn() -> bool,
) -> Vec<(Region, bool)> {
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
    // The text outside a region is filtered by the center of each
    // printed run. A note just outside the rows can have its center
    // inside their rectangle, even when a nearer line does not.
    // Require the cells to account for exactly the text being removed.
    let placed = std::cell::LazyCell::new(|| {
        items
            .iter()
            .map(|s| (super::pdf::paint::centre(s), s.text.as_str()))
            .collect::<Vec<_>>()
    });
    let complete = |r: &Region| {
        covers_print(
            &r.bbox,
            &placed,
            r.fields.iter().flatten().map(String::as_str),
        )
    };
    let mut result = Vec::new();
    let mut i = 1;
    let visible = !items.iter().any(|s| s.is_invisible || s.wmode != 0);
    if visible && let Some(region) = tilted(items, limit) {
        return vec![(region, true)];
    }
    if visible
        && let Some((end, region)) = displaced(&rows, 0, limit)
        && complete(&region)
    {
        result.push((region, true));
        i = end + 1;
    }
    let printout = |i| {
        let (end, region) = interval(&rows, i, limit).or_else(|| display(&rows, i, limit))?;
        // Display labels can stand on a second baseline. Compare their
        // physical rows before the labels and values trade places.
        let cells = rows[i..end]
            .iter()
            .flat_map(|r| &r.cells)
            .map(|c| c.text.as_str());
        covers_print(&region.bbox, &placed, cells).then_some((end, region))
    };
    if visible
        && i == 1
        && let Some((end, region)) = printout(0)
    {
        result.push((region, false));
        i = end + 1;
    }
    let mut checks = 32;
    while i < rows.len() {
        let wider = visible && checks > 0 && rows[i - 1].cells.len() >= 6;
        if wider {
            checks -= 1;
        }
        if wider
            && let Some((end, tables)) = neighbors(&rows, i, limit)
            && tables.iter().all(complete)
        {
            result.extend(tables.into_iter().map(|r| (r, true)));
            i = end + 1;
        } else if let Some((end, region)) = detect(&rows, i, limit, by_rows)
            && complete(&region)
        {
            result.push((region, false));
            i = end + 1;
        } else if visible && let Some((end, region)) = printout(i) {
            result.push((region, false));
            i = end + 1;
        } else if visible
            && let Some((end, region)) = displaced(&rows, i, limit)
            && complete(&region)
        {
            result.push((region, true));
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
///
/// `by_rows`: whether there is a reading of the page by the rows of its tables.
pub fn supplement(
    regions_out: &mut Vec<Region>,
    items: &[&TextSpan],
    md: &str,
    limit: usize,
    by_rows: &dyn Fn() -> bool,
) {
    for (larger, inferred) in regions(items, md, limit, by_rows) {
        // If the original representation already kept each ordinary
        // data row intact, keep its prose, headings and reading order.
        // Matching each row as a substring cannot tell two tables apart.
        if !inferred
            && regions_out.is_empty()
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

#[cfg(test)]
mod tests {
    use super::*;

    /// How many rows the tables of amounts have, if the page has a reading by its rows or none.
    fn found(rows: &[[&str; 3]], by_rows: bool) -> Vec<usize> {
        let mut spans = Vec::new();
        for (i, row) in rows.iter().enumerate() {
            for (text, x) in row.iter().zip([72., 250., 400.]) {
                spans.push(TextSpan {
                    text: text.to_string(),
                    bbox: Rect::new(x, 700. - 12. * i as f32, 5. * text.len() as f32, 10.),
                    font_size: 10.,
                    ..Default::default()
                });
            }
        }
        let items: Vec<_> = spans.iter().collect();
        let tables = regions(&items, "", 1000, &|| by_rows);
        tables.iter().map(|(table, _)| table.fields.len()).collect()
    }

    const AMOUNTS: [[&str; 3]; 3] = [
        ["prior deviation", "0.1", "0.01"],
        ["dropout rate", "0.001", "0.002"],
        ["random sign", "0.5", "1.0"],
    ];

    #[test]
    fn a_row_in_the_middle_of_a_table_is_no_header() {
        let words = [
            ["alpha initializer", "trainable normal", "trainable cauchy"],
            [
                "alpha regularizer",
                "normal divergence",
                "cauchy divergence",
            ],
            ["gamma initializer", "trainable normal", "trainable cauchy"],
        ];
        let long = [&words[..], &AMOUNTS].concat();
        assert!(found(&long, true).is_empty());
        // A part of the table is better than none of it.
        assert_eq!(found(&long, false), [4]);
        // One row above can be the first line of a header.
        assert_eq!(found(&long[1..], true), [4]);
    }

    #[test]
    fn amounts_with_their_names_are_a_part_of_the_table_that_has_them() {
        let part = Region {
            column_rules: vec![],
            bbox: Rect::new(72., 600., 400., 60.),
            fields: [&[["", "Mean", "Range"]][..], &AMOUNTS]
                .concat()
                .iter()
                .map(|row| row.map(String::from).to_vec())
                .collect(),
            merges: vec![],
        };
        let held = |rows: &[[&str; 4]]| {
            let rows: Vec<_> = rows
                .iter()
                .map(|row| row.map(String::from).to_vec())
                .collect();
            within(std::slice::from_ref(&part), &[&rows], 24)
        };
        let whole = [
            ["", "", "Mean", "Range"],
            ["Model", "", "in all", "in all"],
            ["The prior deviation", "", "0.1", "0.01"],
            ["Part two", "", "", ""],
            ["dropout rate", "", "0.001", "0.002"],
            ["random sign", "", "0.5", "1.0"],
        ];
        assert!(held(&whole));
        assert!(!within(std::slice::from_ref(&part), &[], 100));
        // A name stands above other amounts, a row is missing or comes too early, or an amount stands in
        // another column.
        let mut others = [whole; 4];
        others[0][0] = ["", "Mean", "", "Range"];
        others[1][4] = ["Part three", "", "", ""];
        others[2].swap(4, 5);
        others[3][5] = ["random sign", "0.5", "", "1.0"];
        assert!(others.iter().all(|rows| !held(rows)));
        assert!(!held(&[&whole[..], &whole[5..]].concat()));
    }

    #[test]
    fn a_row_of_words_below_amounts_is_a_header() {
        let ages = [
            ["Female", "5", "5%"],
            ["All", "105", "100%"],
            ["Age", "Number", "Percent"],
            ["14 to 25 years", "25", "25%"],
            ["26 to 37 years", "36", "35%"],
            ["38 years and more", "41", "40%"],
        ];
        assert_eq!(found(&ages, true), [4]);
        // A row without some of its amounts is none.
        let mut sums = ages;
        sums[2] = ["Between the parts", "-", "12"];
        assert!(found(&sums, true).is_empty());
    }
}
