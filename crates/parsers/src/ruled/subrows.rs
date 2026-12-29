//! A column of names and a column of amounts can prove a row boundary even
//! when they were painted down the column. Never divide the text of a piece.
use crate::pdf::paint::{self, Piece, Row};
use doctwill_core::{Merge, Shown};

pub(crate) fn amount(s: &str) -> bool {
    // A comparison sign belongs to the measurement. A parenthesized
    // count or uncertainty can belong to the value immediately above.
    let s = s.strip_prefix(['<', '>', '≤', '≥']).unwrap_or(s).trim();
    !s.ends_with(['-', '−', '+', ',', '.'])
        && !s.contains(['(', ')'])
        && matches!(Shown::of(s), Shown::Number | Shown::Year)
}

fn name(s: &str) -> bool {
    let first = s.split_whitespace().next().unwrap_or_default();
    s.contains(char::is_alphabetic)
        && !s.starts_with(['-', '–', '—', '•', '▪', '●', '*', '+'])
        && !s.ends_with(['-', '(', '['])
        && !s.contains(['=', '×', '÷', '∑', '\n'])
        && !first
            .strip_suffix(['.', ')'])
            .is_some_and(|v| v.chars().all(char::is_numeric))
}

// The same baseline tolerance as paint::flow, measured on the smaller type.
// Compare each line with the witness, not with the previous column.
pub(super) fn level(a: &Piece, b: &Piece) -> bool {
    (a.y - b.y).abs() < 0.4 * a.em.min(b.em)
}

pub(super) struct Split {
    pub rows: Vec<Vec<String>>,
    pub group: Option<usize>,
}

/// If every measurement column has a missing value, none consists entirely
/// of numbers. Require at least one actual measurement on each baseline
/// and a printed placeholder at every missing one.
fn complementary<'a, 'b>(fields: &[&'b [Piece<'a>]]) -> Option<&'b [Piece<'a>]> {
    let mut values = None;
    let mut seen = Vec::new();
    for &column in fields.iter().filter(|column| column.len() > 1) {
        if values.is_none() {
            values = Some(column);
            seen.resize(column.len(), false);
        }
        if column.len() != seen.len() {
            return None;
        }
        for (p, known) in column.iter().zip(&mut seen) {
            let text = p.text();
            if amount(&text) {
                *known = true;
            } else if !matches!(text.as_str(), "-" | "–" | "—" | "−") {
                return None;
            }
        }
    }
    values.filter(|_| seen.iter().all(|known| *known))
}

fn split(fields: &[&[Piece]], room: usize, rules: Option<&[f32]>) -> Option<Split> {
    if fields.iter().filter(|c| c.len() >= 2).take(2).count() != 2
        || fields.iter().flat_map(|c| c.iter()).any(|p| !p.level())
    {
        return None;
    }
    let first = fields.iter().position(|c| c.len() >= 2)?;
    let names = fields[first];
    // A line ending within one full character of a rule may have wrapped,
    // including in scripts without case or spaces between words.
    if let Some(xs) = rules
        && names[..names.len() - 1]
            .iter()
            .any(|p| xs[first + 1] - p.x1 <= p.em)
    {
        return None;
    }
    let columns = &fields[first + 1..];
    let values = columns
        .iter()
        .copied()
        .find(|c| c.len() >= 2 && c.iter().all(|v| amount(&v.text())))
        .or_else(|| complementary(columns))?;
    let count = values.len();
    // Two amounts in one column can describe the same item on two lines.
    // A second measurement column or a longer series corroborates the cut.
    if count == 2 {
        let mut measures = fields[first + 1..]
            .iter()
            .filter(|c| c.iter().any(|p| amount(&p.text())));
        measures.nth(1)?;
    }
    // Two lines close enough to be scripts cannot establish separate rows.
    if count > room
        || !values
            .windows(2)
            .all(|w| w[0].y - w[1].y > w[0].em.min(w[1].em) * 0.5)
    {
        return None;
    }
    let extra = names.len().checked_sub(count)?;
    if extra > 1
        || !names.iter().all(|p| name(&p.text()))
        // An initial capital followed by lower-case lines can be one long name.
        || names[extra].text().starts_with(char::is_uppercase)
            && names[extra + 1..].iter().all(|p| p.text().starts_with(char::is_lowercase))
        || !names[extra..].iter().zip(values).all(|(a, b)| level(a, b))
    {
        return None;
    }
    let mut group = None;
    let mut add = 0;
    if extra == 1 {
        // A heading set to the left of every name introduces a section.
        // A centred word just above a single symbol names that symbol.
        let title = &names[0];
        let child = &names[1];
        if title.y <= child.y || level(title, child) {
            return None;
        }
        if child.text().chars().count() != 1
            || (title.x0 + title.x1 - child.x0 - child.x1).abs() > 0.4 * title.em
        {
            if !names[1..].iter().all(|p| p.x0 > title.x0) {
                return None;
            }
            add = 1;
        }
    }
    if count + add > room {
        return None;
    }
    let mut rows = vec![vec![String::new(); fields.len()]; count + add];
    for (j, &pieces) in fields.iter().enumerate() {
        if pieces.is_empty() {
            continue;
        }
        if j == first {
            for (r, p) in names[extra..].iter().enumerate() {
                rows[r + add][j] = p.text();
            }
            if add == 1 {
                rows[0][j] = names[0].text();
            } else if extra == 1 {
                rows[0][j] = paint::lines_text(names[..2].to_vec());
            }
        } else if let [only] = pieces {
            let text = only.text();
            if j < first {
                // A solitary label between the outer baselines covers the
                // group. A label on the first line alone is ambiguous.
                let middle = (values[0].y + values[count - 1].y) * 0.5;
                if group.is_some()
                    || !name(&text)
                    || add != 0
                    || level(only, &values[0])
                    || (only.y - middle).abs() > 0.4 * only.em
                {
                    return None;
                }
                group = Some(j);
            } else if !level(only, &values[0])
                || !(Shown::of(&text) == Shown::Nothing || rules.is_none() && amount(&text))
            {
                return None;
            }
            rows[add][j] = text;
        } else {
            if pieces.len() != count {
                return None;
            }
            // The same unit may be printed beside every measurement.
            let unit = pieces[0].text();
            let repeats = name(&unit) && pieces.iter().all(|p| p.text() == unit);
            for (r, (v, p)) in values.iter().zip(pieces).enumerate() {
                let s = p.text();
                if !level(v, p) || !(amount(&s) || Shown::of(&s) == Shown::Nothing || repeats) {
                    return None;
                }
                rows[r + add][j] = s;
            }
        }
    }
    Some(Split { rows, group })
}

/// Below a merged heading the subheadings can share a single ruled band
/// with all the readings. Each column must independently show the same
/// baselines, starting with a label. Keep wrapped notes and ranges intact.
pub(super) fn measurements(lines: &[Vec<Piece>], room: usize) -> Option<Vec<Vec<String>>> {
    let first = lines.first()?;
    if lines.len() < 2 || first.len() < 4 || first.len() > room {
        return None;
    }
    for column in lines {
        if column.len() != first.len()
            || !name(&column[0].text())
            || !column.windows(2).all(|w| w[0].y - w[1].y > 0.5 * w[0].em)
            || !column
                .iter()
                .zip(first)
                .all(|(p, q)| p.level() && level(p, q))
            || !column[1..].iter().all(|p| amount(&p.text()))
        {
            return None;
        }
    }
    Some(
        (0..first.len())
            .map(|i| lines.iter().map(|c| c[i].text()).collect())
            .collect(),
    )
}

/// An explicit spanning cell owns its original text, independently of
/// the lines of the other columns. Its ending boundary will move with them.
pub(super) fn drawn(
    lines: &[Vec<Piece>],
    held: &[bool],
    rules: &[f32],
    room: usize,
) -> Option<Split> {
    let fields: Vec<_> = lines
        .iter()
        .zip(held)
        .map(|(c, &keep)| if keep { &[][..] } else { c.as_slice() })
        .collect();
    let mut result = split(&fields, room, Some(rules))?;
    for (j, c) in lines.iter().enumerate().filter(|(j, _)| held[*j]) {
        result.rows[0][j] = paint::lines_text(c.clone());
    }
    Some(result)
}

/// The rows of a body that has rules around it only, where a field wraps, is empty or holds words.
/// The paint order shows them, or else the lines beside the names in the first column do.
pub(super) fn body(fields: &[Vec<Piece>], rules: &[f32], alone: bool) -> Option<Vec<Vec<String>>> {
    if fields.len() > 200
        || fields.iter().all(|c| c.len() < 3)
        || fields.iter().flatten().any(|p| !p.level())
    {
        return None;
    }
    let rows = by_turns(fields, rules).or_else(|| beside(fields, rules).filter(|_| alone))?;
    let text = |row: Fields| row.into_iter().map(paint::lines_text).collect();
    Some(rows.into_iter().map(text).collect())
}

/// The lines of each field of a row.
type Fields<'a> = Vec<Vec<Piece<'a>>>;

/// Whether the first word of a line would have fitted behind another line of its column. A field
/// that wraps ends a line only where the next word does not fit.
pub(super) fn room(line: &Piece, next: &Piece, width: f32) -> bool {
    let text = next.text();
    let word = text.split_whitespace().next().unwrap_or_default();
    // Scripts without spaces between words can wrap behind each character.
    let ems = match word.chars().next() {
        Some('\u{2e80}'..) => 1.,
        _ => 0.5 * word.chars().count() as f32,
    };
    width - (line.x1 - line.x0) - ems * next.em > 1.5 * next.em
}

/// Rows painted one after the other, each field by field: a row is over where the next text stands
/// in an earlier column. The lines of a field that wraps are painted together.
fn by_turns<'a>(fields: &[Vec<Piece<'a>>], rules: &[f32]) -> Option<Vec<Fields<'a>>> {
    let width = |column: usize| rules[column + 1] - rules[column];
    let mut all: Vec<(usize, &Piece)> = Vec::new();
    for (column, lines) in fields.iter().enumerate() {
        all.extend(lines.iter().map(|line| (column, line)));
    }
    all.sort_by_key(|(_, line)| line.painted().0);
    let runs: Vec<_> = all.chunk_by(|a, b| a.0 <= b.0).collect();
    let step = |w: &[&[(usize, &Piece)]]| w[0][0].1.y - w[1][0].1.y;
    let pitch = runs.windows(2).map(step).fold(f32::MAX, f32::min);
    // A row with a text in the first column only is followed by one that starts there too.
    let together = |a: &(usize, &Piece), b: &(usize, &Piece)| {
        a.0 != b.0 || a.1.y - b.1.y <= 0.9 * pitch || !room(a.1, b.1, width(a.0))
    };
    let rows: Vec<_> = runs
        .iter()
        .flat_map(|run| run.chunk_by(&together))
        .collect();
    if rows
        .iter()
        .filter(|row| row[0].0 < row[row.len() - 1].0)
        .count()
        < 3
    {
        return None;
    }
    let mut ends = 0;
    for w in rows.windows(2) {
        let low = w[0].iter().map(|(_, line)| line.y).fold(f32::MAX, f32::min);
        let top = w[1].iter().map(|(_, line)| line.y).fold(f32::MIN, f32::max);
        if low - top < 0.5 * w[0][0].1.em {
            return None;
        }
        // Where the lines of one record were painted across its columns, no word had room.
        ends += usize::from(w[1].iter().any(|(column, line)| {
            let above = w[0].iter().rfind(|(c, _)| c == column);
            above.is_some_and(|(_, above)| room(above, line, width(*column)))
        }));
    }
    if ends * 3 < (rows.len() - 1) * 2 {
        return None;
    }
    let divided = |row: &[(usize, &Piece<'a>)]| {
        let mut out = vec![Vec::new(); fields.len()];
        for (column, line) in row {
            out[*column].push((*line).clone());
        }
        out
    };
    Some(rows.into_iter().map(divided).collect())
}

/// The fewest names below each other that show rows. The lines of an address are fewer.
const NAMES: usize = 6;

/// Rows of a table painted one column at a time: each line of the first column is the name of a
/// row, and other columns start their fields beside the names.
fn beside<'a>(fields: &[Vec<Piece<'a>>], rules: &[f32]) -> Option<Vec<Fields<'a>>> {
    let (names, others) = fields.split_first()?;
    let whole = |line: &Piece| {
        let text = line.text();
        !text.starts_with(char::is_lowercase)
            && !text.starts_with(['-', '–', '—', '•', '▪', '●', '*', '+', '(', '['])
            && !text.ends_with(['-', '(', '[', ',', ';', ':'])
    };
    let width = |column: usize| rules[column + 1] - rules[column];
    let below = |w: &[Piece]| w[0].y - w[1].y > 0.5 * w[0].em && room(&w[0], &w[1], width(0));
    if names.len() < NAMES || !names.iter().all(whole) || !names.windows(2).all(below) {
        return None;
    }
    let mut rows = vec![vec![Vec::new(); fields.len()]; names.len()];
    for (row, line) in rows.iter_mut().zip(names) {
        row[0].push(line.clone());
    }
    let mut full = 0;
    for (column, lines) in (1..).zip(others) {
        let (mut starts, mut ends) = (0, 0);
        let mut above: Option<&Piece> = None;
        for line in lines {
            let row = names.partition_point(|name| name.y > line.y - 0.4 * line.em);
            let row = row.checked_sub(1)?;
            let fits = above.is_none_or(|above| room(above, line, width(column)));
            // No number is the rest of a line that wraps.
            let fits = fits || amount(&line.text());
            let field = &mut rows[row][column];
            if level(&names[row], line) {
                if !field.is_empty() {
                    return None;
                }
                starts += 1;
                ends += usize::from(fits);
            } else if field.is_empty() || fits {
                return None;
            }
            field.push(line.clone());
            above = Some(line);
        }
        if ends * 4 < starts * 3 {
            return None;
        }
        full += usize::from(starts * 4 >= names.len() * 3);
    }
    (full >= 2).then_some(rows)
}

/// A painted table already has columns. A short summary can leave the
/// rightmost values blank, but cannot move any field to another column.
pub(crate) fn painted(rows: &[Row], fields: &mut Vec<Vec<String>>, merges: &[Merge]) {
    if !merges.is_empty() || rows.len() != fields.len() || fields.is_empty() {
        return;
    }
    let width = fields[0].len();
    if width < 2 || fields.len() * width > 50_000 {
        return;
    }
    let mut changes = Vec::new();
    let mut room = 50_000 / width - fields.len();
    for (i, r) in rows.iter().enumerate().skip(1) {
        if !r.cells.iter().any(|c| c.lines.len() >= 2) || r.cells.len() > width {
            continue;
        }
        let mut columns: Vec<_> = r.cells.iter().map(|c| c.lines.as_slice()).collect();
        columns.resize(width, &[]);
        if let Some(split) = split(&columns, room + 1, None)
            && split.group.is_none()
            && fields[i]
                .iter()
                .zip(&columns)
                .all(|(v, c)| *v == paint::lines_text(c.to_vec()))
        {
            room -= split.rows.len() - 1;
            changes.push((i, split.rows));
        }
    }
    if !changes.is_empty() {
        let mut changes = changes.into_iter().peekable();
        for (i, row) in std::mem::take(fields).into_iter().enumerate() {
            match changes.next_if(|(j, _)| i == *j) {
                Some((_, rows)) => fields.extend(rows),
                None => fields.push(row),
            }
        }
    }
}
