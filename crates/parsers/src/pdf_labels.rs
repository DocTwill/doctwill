//! The labels of a form and the values beside them, where the page paints the one column after the other.
use super::paint::{Cell, Group, Piece, Row};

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

/// Whether a block has labels only, each on a line of its own.
fn labels(g: &Group) -> bool {
    let mut lines = g.rows.iter().flat_map(|r| &r.cells).flat_map(|c| &c.lines);
    lines.clone().nth(1).is_some() && lines.all(named) && column(g).is_some()
}

/// Parts the labels at the end of a block from the title above them. Two labels are needed.
fn titled(mut g: Group) -> (Group, Option<Group>) {
    let label = |r: &&Row| {
        let mut lines = r.cells.iter().flat_map(|c| &c.lines);
        r.cells.len() == 1 && lines.all(|p| named(p) && p.level())
    };
    let from = g.rows.len() - g.rows.iter().rev().take_while(label).count();
    if g.axis != 0 || g.head > 0 || from == 0 || g.rows.len() - from < 2 {
        return (g, None);
    }
    let labels = Group::of(0, g.rows.split_off(from));
    (Group::of(0, g.rows), Some(labels))
}

/// Whether the first of these fields is the label of the second one, which has several lines: a label of a
/// few lines, of which only the last one ends in a colon, and the first one stands beside the first line of
/// the text. A text before a field of one line is itself the name of that field.
pub(super) fn before(fields: &[Cell]) -> bool {
    const LINES: usize = 4;
    let label = |c: &Cell| {
        let mut lines = c.lines.iter().map(named).rev();
        lines.next() == Some(true) && !lines.any(|named| named)
    };
    let [name, text, rest @ ..] = fields else {
        return false;
    };
    text.lines.len() > 1
        && name.lines.len() <= LINES.min(text.lines.len())
        && label(name)
        && !text.lines.last().is_some_and(named)
        && level(&name.lines[0], &text.lines[0])
        && name.x1 <= text.x0
        && rest.first().is_none_or(|c| c.lines.len() > 1 || label(c))
}

/// Whether the rows of a block are the lines of a form: most of its rows of several fields begin with a
/// label, and what stands behind it is none.
pub(super) fn form(g: &Group) -> bool {
    let rows = || g.rows.iter().filter(|r| r.cells.len() > 1);
    let label = |c: &Cell| c.lines.len() == 1 && named(&c.lines[0]);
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
    full && (a.trim_end().ends_with(['-', '\u{ad}']) || small.is_some_and(char::is_lowercase))
}

/// For each label the number of the line beside it, if these lines are the values of the labels: more than
/// half of the labels have one, and two at least. The first line stands beside a label or below one. No line
/// beside a label goes on with a sentence, and not all of them are labels.
fn values(labels: &[&Piece], lines: &[&Piece]) -> Option<Vec<Option<usize>>> {
    let (top, first) = (labels.first()?, lines.first()?);
    if labels.len() < 2 || !labels.iter().all(|p| named(p)) {
        return None;
    }
    if first.y > top.y && !level(first, top) || lines.iter().all(|p| named(p)) {
        return None;
    }
    let right = lines.iter().map(|p| p.x1).fold(f32::MIN, f32::max);
    let (mut at, mut last) = (0, None);
    let mut found = Vec::with_capacity(labels.len());
    for label in labels {
        // A sign in large type can be level with two labels. It belongs to the first of them.
        while lines
            .get(at)
            .is_some_and(|p| last == Some(at) || p.y > label.y && !level(p, label))
        {
            at += 1;
        }
        let own = lines
            .get(at)
            .filter(|p| level(p, label) && p.x0 >= label.x1);
        if own.is_some() && at > 0 && goes_on(lines[at - 1], lines[at], right) {
            return None;
        }
        last = own.map(|_| at).or(last);
        found.push(own.map(|_| at));
    }
    let own = found.iter().flatten().count();
    (own > 1 && 2 * own > labels.len()).then_some(found)
}

/// Rows of a label and its value. A value of several lines goes on to the next label.
fn rows<'a>(labels: Vec<Piece<'a>>, lines: Vec<Piece<'a>>, at: &[Option<usize>]) -> Vec<Row<'a>> {
    // The next label with a value ends each of them.
    let ends = at.iter().flatten().skip(1).copied();
    let mut ends = ends.chain([lines.len()]);
    let mut lines = lines.into_iter();
    let mut from = 0;
    let row = |(label, at): (Piece<'a>, &Option<usize>)| {
        let mut cells = vec![Cell::of(vec![label])];
        if let Some(end) = at.and_then(|_| ends.next()) {
            cells.push(Cell::of(lines.by_ref().take(end - from).collect()));
            from = end;
        }
        Row { cells }
    };
    labels.into_iter().zip(at).map(row).collect()
}

/// The rows of a label and its value for a column of labels and the column to its right.
fn paired<'a>(names: &[&Piece<'a>], lines: &[&Piece<'a>]) -> Option<Vec<Row<'a>>> {
    let at = values(names, lines)?;
    let own = |lines: &[&Piece<'a>]| lines.iter().map(|&p| p.clone()).collect();
    Some(rows(own(names), own(lines), &at))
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
    fn a_sign_in_large_type_has_one_label() {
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
        assert_eq!(values(&left, &right), Some(vec![Some(0), Some(1), Some(2)]));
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
        assert!(!stands(&[(&["Purpose"], 700.), (text, 700.)]));
        assert!(!stands(&[(&["Purpose:"], 700.), (&text[..1], 700.)]));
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
        // A sentence goes on from line to line.
        let sentence = [
            ("The pilots of the town meet", 700.),
            ("in the hall of the old mar-", 680.),
            ("ket every year", 660.),
        ];
        assert_eq!(read(&labels, &sentence), None);
        // Names with a line that is no label.
        let names = [("Name:", 700.), ("Address", 680.), ("Telephone:", 660.)];
        assert_eq!(read(&names, &whole), None);
    }
}
