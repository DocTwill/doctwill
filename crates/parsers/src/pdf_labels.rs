//! The labels of a form and the values beside them, where the page paints the one column after the other.
use super::compose::{Better, Body, Part};
use super::paint::{Cell, Group, Piece, Row};
use doctwill_pdf::layout::TextSpan;

#[derive(PartialEq)]
enum Pairing {
    Label,
    Amount,
    Description,
}

/// Two independent forms can be painted as two columns of labels
/// followed by two columns of values. A continuation in one then sits
/// beside a new name in the other. Establish the baselines of each
/// form separately, leaving an ordinary grid alone.
pub(super) fn forms(spans: &[TextSpan], view: &str, reading: Option<&Better>) -> Option<Vec<Part>> {
    if !(12..=256).contains(&spans.len())
        || view.contains("](")
        || !view.contains([':', '：', '.', '!', '?'])
        || spans
            .iter()
            .any(|s| s.is_invisible || s.wmode != 0 || s.rotation_degrees != 0.)
    {
        return None;
    }
    let mut runs: Vec<_> = spans.iter().filter(|s| !s.text.trim().is_empty()).collect();
    let label = |s: &TextSpan| s.text.trim_end().ends_with([':', '：']);
    let short = |s: &TextSpan| {
        let word = s.text.trim();
        word.starts_with(char::is_alphabetic)
            && word.split_whitespace().nth(2).is_none()
            && word
                .chars()
                .all(|c| c.is_alphabetic() || c.is_whitespace() || matches!(c, '-' | '_'))
    };
    runs.iter().filter(|s| short(s) || label(s)).nth(5)?;
    // A shared heading can be split into the fields of a table
    // when a small baseline shift puts all amounts on their own rows.
    let top = runs
        .iter()
        .enumerate()
        .max_by(|(_, a), (_, b)| a.bbox.y.total_cmp(&b.bbox.y))?
        .0;
    let title = runs[top];
    let below = |s: &&TextSpan| {
        std::ptr::eq(*s, title)
            || title.bbox.y > s.bbox.y + 2. * s.font_size && title.font_size >= 1.2 * s.font_size
    };
    let mut parts = Vec::new();
    if title.font_weight.is_bold() && short(title) && runs.iter().all(below) {
        runs.remove(top);
        let body = runs.first()?.font_size;
        let level = if title.font_size >= 1.8 * body {
            1
        } else if title.font_size >= 1.4 * body {
            2
        } else {
            3
        };
        parts.push(Part {
            rect: title.bbox,
            body: Body::Heading(title.text.trim().to_owned(), level),
        });
    }
    runs.sort_by(|a, b| a.bbox.x.total_cmp(&b.bbox.x));
    let em = runs.first()?.font_size;
    let same = |a: &&TextSpan, b: &&TextSpan| b.bbox.x - a.bbox.x < 0.35 * em;
    let mut groups: Vec<_> = runs.chunk_by_mut(same).collect();
    if groups.len() != 4 || groups.iter().any(|g| g.len() < 3) {
        return None;
    }
    let mut right = f32::MIN;
    for column in &mut groups {
        let x = column[0].bbox.x;
        if x - right < em
            || column.iter().any(|s| {
                s.bbox.x - x > 0.5 * em
                    || (s.font_size - em).abs() > 0.15 * em
                    || s.text.contains(['\n', '|', '\t'])
            })
        {
            return None;
        }
        right = column.iter().map(|s| s.bbox.right()).reduce(f32::max)?;
        column.sort_by(|a, b| b.bbox.y.total_cmp(&a.bbox.y));
    }
    let form = |name: &[&TextSpan], values: &[&TextSpan]| {
        if values.iter().any(|s| label(s)) || values.len() < name.len() {
            return None;
        }
        let kind = if name.len() < values.len()
            && name
                .iter()
                .all(|s| label(s) && s.text.contains(char::is_alphabetic))
        {
            Pairing::Label
        } else if !name.iter().all(|s| short(s)) {
            return None;
        } else if name.len() < values.len() {
            Pairing::Description
        } else if values
            .iter()
            .all(|s| doctwill_core::Shown::of(&s.text) == doctwill_core::Shown::Number)
        {
            Pairing::Amount
        } else {
            return None;
        };
        let shift = values[0].bbox.y - name[0].bbox.y;
        if shift.abs() > 0.55 * em {
            return None;
        }
        let mut rows = Vec::new();
        let mut wrapped = false;
        let mut rest = values;
        for (i, field) in name.iter().enumerate() {
            let y = field.bbox.y + shift;
            let edge = name
                .get(i + 1)
                .map_or(f32::MIN, |s| s.bbox.y + shift + 0.25 * em);
            let n = rest.partition_point(|s| s.bbox.y > edge);
            let (lines, more) = rest.split_at(n);
            if (lines.first()?.bbox.y - y).abs() > 0.25 * em
                || lines.len() > 5
                || lines
                    .windows(2)
                    .any(|w| !(0.75..2.0).contains(&((w[0].bbox.y - w[1].bbox.y) / em)))
            {
                return None;
            }
            let value = lines
                .iter()
                .map(|s| s.text.trim())
                .collect::<Vec<_>>()
                .join(" ");
            if kind == Pairing::Description {
                // Adjacent headings also have short names. Require
                // complete explanations and a lowercase continuation
                // at the margin of each column of explanations.
                if value.split_whitespace().nth(2).is_none()
                    || !super::compose::ends_sentence(&value)
                {
                    return None;
                }
                wrapped |= lines
                    .get(1)
                    .is_some_and(|s| s.text.trim_start().starts_with(char::is_lowercase));
            }
            rows.push(vec![field.text.trim().to_owned(), value]);
            rest = more;
        }
        if kind == Pairing::Description && !wrapped {
            return None;
        }
        let rect = name
            .iter()
            .chain(values)
            .map(|s| s.bbox)
            .reduce(|a, b| a.union(&b))?;
        let part = Part {
            rect,
            body: Body::Table(rows, Vec::new()),
        };
        Some((part, kind))
    };
    let (left, kind) = form(groups[0], groups[1])?;
    let (right, other) = form(groups[2], groups[3])?;
    if kind != other {
        return None;
    }
    parts.extend([left, right]);
    // The first view can have every pair intact, and a later reading
    // can still tear it. Keep an intact list or grid in its own form.
    if kind != Pairing::Label {
        let chosen = match reading {
            Some(Better::Page(parts)) => super::compose::text_of(parts),
            Some(Better::View(Some(text), _)) => text.clone(),
            _ => view.to_owned(),
        };
        if keeps_pairs(&parts, &chosen) {
            return None;
        }
    }
    let rendered = super::compose::displayed(view);
    let original: String = spans.iter().map(|s| s.text.as_str()).collect();
    let letters = super::side_by_side::letters;
    (letters(&rendered) == letters(&original)).then_some(parts)
}

fn keeps_pairs(parts: &[Part], text: &str) -> bool {
    let shown = super::clean_key(text);
    parts
        .iter()
        .filter_map(Part::table)
        .flatten()
        .all(|row| shown.contains(&super::clean_key(&row.join(" "))))
}

/// A final pass by gutters can undo a correct reading even when the
/// composed page kept every pair. Leave the earlier text in that case.
pub(super) fn separates(spans: &[TextSpan], before: &str, after: &str) -> bool {
    forms(spans, after, None)
        .is_some_and(|pairs| keeps_pairs(&pairs, before) && !keeps_pairs(&pairs, after))
}

/// A label ends in a colon.
pub(super) fn named(p: &Piece) -> bool {
    let mut texts = p.bits.iter().rev().map(|b| b.text.trim_end());
    let last = texts.find(|t| !t.is_empty());
    last.is_some_and(|t| t.ends_with([':', '：']))
}

/// The lines of a block of one column from the top, if all of them are level.
fn column<'g, 'a>(g: &'g Group<'a>) -> Option<Vec<&'g Piece<'a>>> {
    let one = g.axis == 0 && g.head == 0 && g.rows.iter().all(|r| r.cells.len() == 1);
    let lines = || g.rows.iter().flat_map(|r| &r.cells).flat_map(|c| &c.lines);
    if !one || !lines().all(|p| p.level()) {
        return None;
    }
    let mut lines: Vec<_> = lines().collect();
    lines.sort_by(|a, b| b.y.total_cmp(&a.y));
    Some(lines)
}

/// How many lines a label in a column of labels has at most.
const LINES: usize = 3;

/// The labels of a column, each with its lines. The last line of a label ends in a colon. What has none above
/// it are the first lines of the label, or a title.
fn split<'s, 'g, 'a>(lines: &'s [&'g Piece<'a>]) -> Option<Vec<&'s [&'g Piece<'a>]>> {
    let labels: Vec<_> = lines.split_inclusive(|p| named(p)).collect();
    let mut all = labels.iter();
    let label = |l: &&[&Piece]| l.len() <= LINES && l.last().is_some_and(|p| named(p));
    (labels.len() > 1 && all.all(label)).then_some(labels)
}

/// Whether a block has labels only.
fn labels(g: &Group) -> bool {
    column(g).is_some_and(|lines| split(&lines).is_some())
}

/// Parts the labels at the end of a block from the title above them. Two labels are needed.
fn titled(mut g: Group) -> (Group, Option<Group>) {
    let level = |r: &Row| r.cells.len() == 1 && r.cells[0].lines.iter().all(Piece::level);
    let label = |r: &Row| r.cells[0].lines.iter().all(named);
    // From the last line up: where the labels begin, how many there are, and the lines above without a colon.
    let (mut from, mut own, mut above) = (g.rows.len(), 0, 0);
    for (i, row) in g.rows.iter().enumerate().rev() {
        match level(row) {
            true if label(row) => (from, own, above) = (i, own + 1, 0),
            true if own > 0 && above + 1 < LINES => above += 1,
            _ => break,
        }
    }
    if g.axis != 0 || g.head > 0 || from == 0 || own < 2 {
        return (g, None);
    }
    if labels(&g) {
        return (Group::of(0, g.rows), None);
    }
    let labels = Group::of(0, g.rows.split_off(from));
    (Group::of(0, g.rows), Some(labels))
}

/// Whether a field is a label: only its last line ends in a colon.
fn label(c: &Cell) -> bool {
    let mut lines = c.lines.iter().map(named).rev();
    lines.next() == Some(true) && !lines.any(|named| named)
}

/// Whether the first of these fields is the label of the second one, and one of them has several lines: a
/// label of a few lines, of which the first one stands beside the first line of the text. A text before a
/// field of one line is itself the name of that field.
pub(super) fn before(fields: &[Cell]) -> bool {
    let [name, text, rest @ ..] = fields else {
        return false;
    };
    // All lines of a field can have gone to the ones beside it.
    let (Some(from), Some(first)) = (name.lines.first(), text.lines.first()) else {
        return false;
    };
    (text.lines.len() > 1 || name.lines.len() > 1)
        && name.lines.len() <= LINES
        && label(name)
        && !text.lines.last().is_some_and(named)
        && level(from, first)
        && name.x1 <= text.x0
        && rest.first().is_none_or(|c| c.lines.len() > 1 || label(c))
}

/// Whether the rows of a block are the lines of a form: most of its rows of several fields begin with a
/// label, and what stands behind it is none.
pub(super) fn form(g: &Group) -> bool {
    let rows = || g.rows.iter().filter(|r| r.cells.len() > 1);
    let label = |c: &Cell| c.lines.len() <= LINES && label(c);
    let own = rows()
        .filter(|r| label(&r.cells[0]) && !label(&r.cells[1]))
        .count();
    own > 1 && 2 * own > rows().count()
}

/// Whether two pieces stand on one baseline.
fn level(a: &Piece, b: &Piece) -> bool {
    (a.y - b.y).abs() <= 0.2 * a.em.max(b.em)
}

/// Whether a line goes on with the sentence of the line above it: that one is not much shorter than the
/// widest line, and this one begins in small letters or that one ends in a hyphen.
fn goes_on(above: &Piece, line: &Piece, right: f32) -> bool {
    let (a, b) = (above.text(), line.text());
    let word = b.split_whitespace().next().unwrap_or_default();
    let share = word.chars().count() as f32 / b.chars().count().max(1) as f32;
    let full = above.x1 + 0.25 * above.em + share * (line.x1 - line.x0) > right;
    let small = word.chars().find(|c| c.is_alphanumeric());
    // An address begins in small letters wherever it stands.
    let address = word.contains('@') || word.contains("://") || word.starts_with("www.");
    full && !address
        && (a.trim_end().ends_with(['-', '\u{ad}']) || small.is_some_and(char::is_lowercase))
}

/// The line of a column that stands beside a piece to its left.
fn beside_piece(p: &Piece, lines: &[&Piece]) -> Option<usize> {
    let at = lines.partition_point(|line| line.y > p.y && !level(line, p));
    let line = lines.get(at)?;
    (level(line, p) && line.x0 >= p.x1).then_some(at)
}

/// A date or other short value can be centered beside the full height of
/// a wrapped label. A second value beside those lines makes this ambiguous.
fn centered(label: &[&Piece], lines: &[&Piece]) -> Option<usize> {
    let [first, .., last] = label else {
        return None;
    };
    let em = first.em.max(last.em);
    let at = lines.partition_point(|p| p.y > first.y + 0.2 * em);
    let own = lines.get(at)?;
    let center = (first.y + last.y) * 0.5;
    let alone = lines
        .get(at + 1)
        .is_none_or(|next| next.y < last.y - 0.2 * em);
    (alone && (own.y - center).abs() < 0.2 * em && (first.y - last.y) > 0.6 * em).then_some(at)
}

/// Whether the lines of a label are one text, if its value stands beside the first of them: they are nearer to
/// each other than the labels are, or the second one begins in small letters or beside a line that goes on
/// with the value. A label can have no colon.
fn whole(label: &[&Piece], lines: &[&Piece], (pitch, right): (f32, f32)) -> bool {
    label.windows(2).all(|w| {
        let (a, b) = (w[0], w[1]);
        let drop = a.y - b.y;
        let small = || {
            let text = b.text();
            let first = text.chars().find(|c| c.is_alphanumeric());
            first.is_some_and(char::is_lowercase)
        };
        let value = || {
            let (a, b) = (beside_piece(a, lines)?, beside_piece(b, lines)?);
            (b == a + 1).then(|| goes_on(lines[a], lines[b], right))
        };
        drop <= 1.6 * a.em.max(b.em) && (drop <= 0.85 * pitch || small() || value() == Some(true))
    })
}

/// For each label the number of the line beside it, if these lines are the values of the labels: more than
/// half of the labels have one, and two at least. The first line stands beside a label or below one. No line
/// beside a label goes on with a sentence, and not all of them are labels. The value of a label of several
/// lines stands beside the first one; if it stands beside the last one only, those above are titles, which come
/// apart here.
fn values<'s, 'g, 'a>(
    labels: &'s [&'g Piece<'a>],
    lines: &[&Piece],
) -> Option<Vec<(&'s [&'g Piece<'a>], Option<usize>)>> {
    let (top, first) = (labels.first()?, lines.first()?);
    let labels = split(labels)?;
    if first.y > top.y && !level(first, top) || lines.iter().all(|p| named(p)) {
        return None;
    }
    let right = lines.iter().map(|p| p.x1).fold(f32::MIN, f32::max);
    let drops = labels.windows(2);
    let drops = drops.filter_map(|w| Some(w[0].last()?.y - w[1].first()?.y));
    let pitch = drops.fold(f32::MAX, f32::min);
    let mut found = Vec::with_capacity(labels.len());
    let mut last = None;
    for &label in &labels {
        let (name, above) = label.split_last()?;
        let title = above.iter().all(|p| beside_piece(p, lines).is_none())
            && !above.is_empty()
            && beside_piece(name, lines).is_some();
        let label = match title {
            true => {
                found.extend(above.chunks(1).map(|line| (line, None)));
                std::slice::from_ref(name)
            }
            false if !whole(label, lines, (pitch, right)) => return None,
            false => label,
        };
        let own = beside_piece(label[0], lines).or_else(|| centered(label, lines));
        let own = own.filter(|&at| label.iter().all(|p| lines[at].x0 >= p.x1));
        if let Some(at) = own {
            // A line in large type can be level with two labels, and nothing tells whose value it is. The
            // fields of a row can have their lines in another order than from the top.
            if last >= Some(at) || at > 0 && goes_on(lines[at - 1], lines[at], right) {
                return None;
            }
            last = Some(at);
        }
        found.push((label, own));
    }
    let own = found.iter().filter(|(_, at)| at.is_some()).count();
    (own > 1 && 2 * own > labels.len()).then_some(found)
}

/// The rows of a label and its value for a column of labels and the column to its right. A value of several
/// lines goes on to the next label.
fn paired<'a>(names: &[&Piece<'a>], lines: &[&Piece<'a>]) -> Option<Vec<Row<'a>>> {
    let found = values(names, lines)?;
    // The next label with a value ends each of them.
    let ends = found.iter().filter_map(|(_, at)| *at).skip(1);
    let mut ends = ends.chain([lines.len()]);
    let own = |lines: &[&Piece<'a>]| Cell::of(lines.iter().map(|&p| p.clone()).collect());
    let mut from = 0;
    let row = |(label, at): &(&[&Piece<'a>], Option<usize>)| {
        let mut cells = vec![own(label)];
        if let Some(end) = at.and_then(|_| ends.next()) {
            cells.push(own(&lines[from..end]));
            from = end;
        }
        Row { cells }
    };
    Some(found.iter().map(row).collect())
}

/// Parts a row of two fields, a column of labels and one of values, into the rows that the page shows.
fn opened(mut g: Group) -> Group {
    let form = |r: &Row| r.cells.len() == 2 && r.cells[0].lines.len() > 1;
    if g.axis != 0 || g.head > 0 || !g.rows.iter().any(form) {
        return g;
    }
    let mut out = Vec::with_capacity(g.rows.len());
    for row in g.rows {
        let lines = |i: usize| row.cells[i].lines.iter().collect::<Vec<_>>();
        let rows = form(&row).then(|| paired(&lines(0), &lines(1))).flatten();
        match rows {
            Some(rows) => out.extend(rows),
            None => out.push(row),
        }
    }
    g.rows = out;
    g
}

/// Puts the values of a form beside their labels. A page can paint the column of labels before the column
/// of values, as two blocks or as two fields of one row. A block of lines of which each ends in a colon is
/// such a column, and what stands to its right on the same baselines are the values.
pub(super) fn beside<'a>(groups: Vec<Group<'a>>) -> Vec<Group<'a>> {
    // The labels that are parted from the title above them come right behind it.
    let (mut below, mut parts) = (Vec::with_capacity(groups.len()), Vec::new());
    for (group, labels) in groups.into_iter().map(opened).map(titled) {
        let parted = labels.is_some();
        parts.extend([Some(group), labels].into_iter().flatten());
        below.push(false);
        below.extend(parted.then_some(true));
    }
    let mut groups: Vec<Group> = parts;
    let named: Vec<bool> = groups.iter().map(labels).collect();
    if !named.contains(&true) {
        return groups;
    }
    // The pieces of the page by their baselines from the top, each from the left, and the blocks to the
    // right and to the left of the lines of each block.
    let mut pieces = Vec::new();
    for (i, g) in groups.iter().enumerate().filter(|(_, g)| g.axis == 0) {
        let lines = g.rows.iter().flat_map(|r| &r.cells).flat_map(|c| &c.lines);
        pieces.extend(lines.map(|p| (p.y, p.em, p.x0, i)));
    }
    pieces.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut right = vec![Vec::new(); groups.len()];
    let mut left = vec![Vec::new(); groups.len()];
    let mut from = 0;
    while from < pieces.len() {
        let top = pieces[from].0;
        let line = pieces[from..].iter().take_while(|p| top - p.0 <= 0.2 * p.1);
        let n = line.count().max(1);
        let line = &mut pieces[from..from + n];
        line.sort_by(|a, b| a.2.total_cmp(&b.2));
        for w in line.windows(2).filter(|w| w[0].3 != w[1].3) {
            right[w[0].3].push(w[1].3);
            left[w[1].3].push(w[0].3);
        }
        from += n;
    }
    for i in (0..groups.len()).filter(|&i| named[i]) {
        let own = &mut right[i];
        own.sort_unstable();
        own.dedup();
        // Beside a line of the values that no label stands before, there is nothing.
        if own
            .iter()
            .any(|&j| named[j] || left[j].iter().any(|&k| k != i))
        {
            continue;
        }
        let Some(blocks) = own
            .iter()
            .map(|&j| column(&groups[j]))
            .collect::<Option<Vec<_>>>()
        else {
            continue;
        };
        let mut lines = blocks.concat();
        lines.sort_by(|a, b| b.y.total_cmp(&a.y));
        if lines.windows(2).any(|w| level(w[0], w[1])) {
            continue;
        }
        let rows = column(&groups[i]).and_then(|names| paired(&names, &lines));
        if let Some(rows) = rows {
            groups[i] = Group::of(0, rows);
            own.iter().for_each(|&j| groups[j].rows.clear());
            below[i] = false;
        }
    }
    // Without values they stay below their title.
    for i in (1..groups.len()).filter(|&i| below[i]) {
        let mut rows = std::mem::take(&mut groups[i - 1].rows);
        rows.append(&mut groups[i].rows);
        groups[i - 1] = Group::of(0, rows);
    }
    groups.retain(|g| !g.rows.is_empty());
    groups
}

#[cfg(test)]
mod tests {
    use super::super::paint::{cell_text, pieces, tests::run};
    use super::*;

    /// The rows of a column of labels and the lines beside it, each given with its height.
    fn read(labels: &[(&str, f32)], lines: &[(&str, f32)]) -> Option<Vec<String>> {
        let spans = |texts: &[(&str, f32)], x: f32| -> Vec<_> {
            let texts = texts.iter().enumerate();
            texts.map(|(i, &(t, y))| run(t, x, y, 5., i)).collect()
        };
        let (left, right) = (spans(labels, 72.), spans(lines, 200.));
        let (left, right) = (pieces(&left).unwrap(), pieces(&right).unwrap());
        let [left, right] = [&left, &right].map(|p| p.iter().collect::<Vec<_>>());
        let text = |r: &Row| r.cells.iter().map(cell_text).collect::<Vec<_>>();
        let rows = paired(&left, &right)?;
        Some(rows.iter().map(|r| text(r).join(" | ")).collect())
    }

    #[test]
    fn a_value_goes_on_to_the_next_label() {
        let lines = [
            ("The Club of the Pilots", 700.),
            ("12 Harbour Street", 680.),
            ("Old Town", 666.),
            ("555 1234", 640.),
        ];
        let rows = |labels| read(labels, &lines).unwrap();
        assert_eq!(
            rows(&[("Name:", 700.), ("Address:", 680.), ("Telephone:", 640.)]),
            [
                "Name: | The Club of the Pilots",
                "Address: | 12 Harbour Street Old Town",
                "Telephone: | 555 1234"
            ]
        );
        // One of the labels can have no value.
        assert_eq!(
            rows(&[
                ("Name:", 700.),
                ("Address:", 680.),
                ("Seal:", 652.),
                ("Telephone:", 640.)
            ])[2..],
            ["Seal:", "Telephone: | 555 1234"]
        );
    }

    #[test]
    fn a_label_can_have_several_lines() {
        let last = |labels: &[(&str, f32)], lines: &[(&str, f32)]| {
            read(labels, lines).map(|rows| rows[1..].join(" / "))
        };
        let boat = [
            "The Club looks at the wood of",
            "each boat before the first ice",
        ];
        let lines = [
            ("Mary Stone", 700.),
            (boat[0], 680.),
            (boat[1], 668.),
            ("555 1234", 640.),
        ];
        let own = "Work of the year: | The Club looks at the wood of each boat before the first ice / Telephone: | 555 1234";
        // Its lines are nearer to each other than the labels are.
        let labels = [
            ("Name:", 700.),
            ("Work of", 680.),
            ("the year:", 668.),
            ("Telephone:", 640.),
        ];
        assert_eq!(last(&labels, &lines).as_deref(), Some(own));
        // As far apart as the labels, the second one begins in small letters, or beside a line that goes on.
        let near = [
            ("Mary Stone", 692.),
            (boat[0], 680.),
            (boat[1], 668.),
            ("555 1234", 640.),
        ];
        let labels = [
            ("Name:", 692.),
            ("Work of", 680.),
            ("the year:", 668.),
            ("Telephone:", 640.),
        ];
        assert_eq!(last(&labels, &near).as_deref(), Some(own));
        let labels = [
            ("Name:", 692.),
            ("Arbeit im", 680.),
            ("Winter:", 668.),
            ("Telefon:", 640.),
        ];
        assert!(
            last(&labels, &near).is_some_and(|rows| rows.starts_with("Arbeit im Winter: | The"))
        );
        let other = [
            ("Mary Stone", 692.),
            ("Lake Road", 680.),
            ("88 metres", 668.),
            ("555 1234", 640.),
        ];
        assert_eq!(last(&labels, &other), None);
        // A label has three lines at most, and no wide gap.
        let labels = [
            ("Name:", 700.),
            ("Work", 680.),
            ("of", 668.),
            ("the", 656.),
            ("year:", 644.),
            ("Day:", 620.),
        ];
        assert_eq!(last(&labels, &lines), None);
        let labels = [
            ("Name:", 700.),
            ("Work of", 660.),
            ("the year:", 640.),
            ("Telephone:", 600.),
        ];
        let far = [("Mary Stone", 700.), (boat[0], 660.), ("555 1234", 600.)];
        assert_eq!(last(&labels, &far), None);
    }

    #[test]
    fn a_title_between_labels_has_no_value() {
        let labels = [
            ("Boat:", 700.),
            ("Owner", 680.),
            ("Name:", 666.),
            ("Telephone:", 652.),
        ];
        let lines = [("Heron", 700.), ("Mary Stone", 666.), ("555 1234", 652.)];
        let rows = [
            "Boat: | Heron",
            "Owner",
            "Name: | Mary Stone",
            "Telephone: | 555 1234",
        ];
        assert_eq!(read(&labels, &lines).unwrap(), rows);
        // Before the first label too, though it stands near to it.
        let labels = [("Owner", 680.), ("Name:", 666.), ("Telephone:", 652.)];
        assert_eq!(read(&labels, &lines[1..]).unwrap(), rows[1..]);
    }

    #[test]
    fn a_column_of_labels_finds_its_values() {
        // The labels are painted first, below a text of their own.
        let read = |labels: &[(&str, f32)]| {
            let lines = [
                ("Mary Stone", 640.),
                ("The Club looks at the wood of", 620.),
                ("each boat before the first ice", 608.),
            ];
            let spans = |texts: &[(&str, f32)], x: f32| -> Vec<_> {
                let texts = texts.iter().enumerate();
                texts.map(|(i, &(t, y))| run(t, x, y, 5., i)).collect()
            };
            let (left, right) = (spans(labels, 72.), spans(&lines, 200.));
            let blocks = [&left, &right].map(|p| super::super::paint::groups(pieces(p).unwrap()));
            let groups = beside(blocks.into_iter().flatten().collect());
            let text = |r: &Row| {
                r.cells
                    .iter()
                    .map(cell_text)
                    .collect::<Vec<_>>()
                    .join(" | ")
            };
            groups
                .iter()
                .flat_map(|g| &g.rows)
                .map(text)
                .collect::<Vec<_>>()
        };
        let form = [("Name:", 640.), ("Work of", 620.), ("the year:", 608.)];
        let rows = [
            "Name: | Mary Stone",
            "Work of the year: | The Club looks at the wood of each boat before the first ice",
        ];
        assert_eq!(read(&form), rows);
        let text = [
            ("Every owner gets", 700.),
            ("a sheet in the", 688.),
            ("spring and sends", 676.),
            ("it back in May.", 664.),
        ];
        let read = read(&[&text[..], &form].concat());
        assert!(read.ends_with(&rows.map(String::from)), "{read:?}");
    }

    #[test]
    fn a_line_that_two_labels_claim_belongs_to_none() {
        // The type of the dash is so large that it is level with two labels.
        let labels = [("Boat:", 700.), ("Captain:", 688.), ("Pier:", 676.)];
        let labels = labels.map(|(text, y)| run(text, 72., y, 5., 0));
        let mut dash = run("-", 200., 682., 20., 1);
        dash.font_size = 60.;
        let lines = [
            run("11400", 200., 700., 5., 0),
            dash,
            run("Lake Road 1117", 200., 676., 5., 2),
        ];
        // Read by itself, for a line in small type beside so large a sign would be one piece with it.
        let alone = lines.iter().map(|line| pieces(std::slice::from_ref(line)));
        let right: Vec<_> = alone.flat_map(Option::unwrap).collect();
        let left = pieces(&labels).unwrap();
        let [left, right] = [&left, &right].map(|p| p.iter().collect::<Vec<_>>());
        assert!(level(left[1], right[1]) && level(left[2], right[1]));
        assert!(values(&left, &right).is_none());
    }

    #[test]
    fn only_a_label_level_with_a_text_stands_before_it() {
        // Fields from the left, each with its first line at a height and the others below it.
        let stands = |fields: &[(&[&str], f32)]| {
            let spans = |(i, &(lines, top)): (usize, &(&[&str], f32))| -> Vec<_> {
                let lines = lines.iter().enumerate();
                let span = |(n, t): (usize, &&str)| {
                    run(t, 72. + 150. * i as f32, top - 12. * n as f32, 5., n)
                };
                lines.map(span).collect()
            };
            let spans: Vec<Vec<_>> = fields.iter().enumerate().map(spans).collect();
            let cells = spans.iter().map(|s| Cell::of(pieces(s).unwrap()));
            before(&cells.collect::<Vec<_>>())
        };
        let text: &[&str] = &[
            "The pilots of the harbour",
            "meet the captains",
            "at the lake",
        ];
        assert!(stands(&[(&["Purpose:"], 700.), (text, 700.)]));
        assert!(stands(&[
            (&["Purpose of", "the visit:"], 700.),
            (text, 700.)
        ]));
        let (day, other) = (&["Day:"][..], &["Die Lotsen", "am See"][..]);
        assert!(stands(&[(&["Purpose:"], 700.), (text, 700.), (day, 700.)]));
        assert!(stands(&[
            (&["Purpose:"], 700.),
            (text, 700.),
            (other, 700.)
        ]));
        // The value of a name of several lines stands behind that name.
        let value = &["12"][..];
        assert!(!stands(&[
            (&["Purpose:"], 700.),
            (text, 700.),
            (value, 700.)
        ]));
        assert!(!stands(&[(&["Purpose:"], 688.), (text, 700.)]));
        // A field whose lines have gone to the ones beside it.
        let spans = [
            run("Purpose of", 72., 700., 5., 0),
            run("the visit:", 72., 688., 5., 1),
        ];
        let name = Cell::of(pieces(&spans).unwrap());
        assert!(!before(&[name.clone(), Cell::of(Vec::new())]));
        assert!(!before(&[Cell::of(Vec::new()), name]));
        assert!(!stands(&[(&["Purpose"], 700.), (text, 700.)]));
        assert!(!stands(&[(&["Purpose:"], 700.), (&text[..1], 700.)]));
        assert!(stands(&[
            (&["Purpose of", "the visit:"], 700.),
            (&text[..1], 700.)
        ]));
        assert!(!stands(&[
            (&["Purpose:"], 700.),
            (&["Day", "of the visit:"], 700.)
        ]));
        let long = &["Purpose", "of", "this", "visit:"][..];
        assert!(!stands(&[(long, 700.), (text, 700.)]));
        // Two labels, and the values of both of them.
        let two = &["Purpose:", "Day:"][..];
        assert!(!stands(&[(two, 700.), (text, 700.)]));
    }

    #[test]
    fn a_text_beside_labels_is_none_of_their_values() {
        let labels = [("Name:", 700.), ("Address:", 680.), ("Telephone:", 660.)];
        let whole = [
            ("The Club of the Pilots", 700.),
            ("12 Harbour Street", 680.),
            ("555 1234", 660.),
        ];
        assert!(read(&labels, &whole).is_some());
        // Most of the labels need a value, and more than one.
        assert_eq!(read(&labels, &whole[..1]), None);
        let more = [&labels[..], &[("Seal:", 640.)]].concat();
        assert_eq!(read(&more, &whole[..2]), None);
        // A text that begins above the labels, and labels beside labels.
        let above = [("The Club of the Pilots", 720.)];
        assert_eq!(read(&labels, &[&above[..], &whole].concat()), None);
        let second = [("Day:", 700.), ("Hour:", 680.), ("Place:", 660.)];
        assert_eq!(read(&labels, &second), None);
        // Labels that are painted in another order than from the top.
        let turned = [labels[0], labels[2], labels[1]];
        assert_eq!(read(&turned, &whole), None);
        for order in [[0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]] {
            read(&labels, &order.map(|i| whole[i]));
            read(&order.map(|i| labels[i]), &whole);
        }
        // A sentence goes on from line to line.
        let sentence = [
            ("The pilots of the town meet", 700.),
            ("in the hall of the old mar-", 680.),
            ("ket every year", 660.),
        ];
        assert_eq!(read(&labels, &sentence), None);
        // An address begins in small letters too, and is as wide as the line above leaves room.
        let address = [
            ("The Pilots", 700.),
            ("mary@harbour.example", 680.),
            ("555 1234", 660.),
        ];
        let rows = read(&labels, &address).unwrap();
        assert_eq!(rows[1], "Address: | mary@harbour.example");
        // Names with a line that is no label.
        let names = [("Name:", 700.), ("Address", 680.), ("Telephone:", 660.)];
        assert_eq!(read(&names, &whole), None);
    }
}
