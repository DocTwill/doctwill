//! A column of names and a column of amounts can prove a row boundary even
//! when they were painted down the column. Never divide the text of a piece.
use crate::pdf::paint::{self, Piece, Row};
use doctwill_core::{Merge, Shown};

pub(super) fn amount(s: &str) -> bool {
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
fn level(a: &Piece, b: &Piece) -> bool {
    (a.y - b.y).abs() < 0.4 * a.em.min(b.em)
}

pub(super) struct Split {
    pub rows: Vec<Vec<String>>,
    pub group: Option<usize>,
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
    let values = *fields[first + 1..]
        .iter()
        .find(|c| c.len() >= 2 && c.iter().all(|v| amount(&v.text())))?;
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
