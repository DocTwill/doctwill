//! The rows of a table by their place, where the order of the paint tears them.
//!
//! A program can paint the names of a table first and then its values, one column after the other. In
//! the order of such a paint a value stands beside no name, or beside the name of another row. The page
//! has both on one line.
use super::{clean_key, compose::displayed};
use doctwill_core::is_currency;
use doctwill_pdf::layout::TextSpan;
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
};

/// The runs of a line stand no further apart in height, in sizes of its type: the values of a row can
/// stand half a line above its name.
const NEAR: f32 = 0.6;
/// So many rows with a name and two values make a table.
const ROWS: usize = 3;
/// No two rows of a table are further apart, in sizes of its type.
const STEP: f32 = 5.5;
/// So far the names of a table step in, in sizes of its type.
const INDENT: f32 = 4.;
/// So many values of a row are looked at, and the last one.
const VALUES: usize = 48;
/// A row goes on one of so many tables above it.
const OPEN: usize = 8;
/// So many letters at its end tell a name from others, and its first number begins within so many behind it.
const TAIL: usize = 12;
const BEHIND: usize = 48;
/// A name whose last word a text has in more places tells nothing.
const PLACES: usize = 32;

/// Runs on one line without a wide gap between them.
struct Piece {
    x: (f32, f32),
    text: String,
}

/// A printed line: its runs from left to right, and its pieces.
struct Line {
    y: f32,
    em: f32,
    runs: Range<usize>,
    pieces: Vec<Piece>,
}

/// A name with the values behind it.
struct Row {
    line: usize,
    text: String,
    /// The first number behind the name, from its first digit.
    number: String,
    name: (f32, f32),
    values: Vec<(f32, f32)>,
}

/// The printed lines of a page and the tables among them.
pub(super) struct Level {
    /// The runs by line, from left to right.
    runs: Vec<usize>,
    lines: Vec<Line>,
    tables: Vec<Vec<Row>>,
}

fn word(text: &str) -> bool {
    text.chars().filter(|c| c.is_alphabetic()).count() > 2
}

/// Whether a text is the sign for no amount.
fn nil(text: &str) -> bool {
    let mut signs = text.split_whitespace().filter(|sign| !is_currency(sign));
    signs
        .next()
        .is_some_and(|sign| matches!(sign, "-" | "–" | "—" | "−"))
        && signs.next().is_none()
}

fn value(text: &str) -> bool {
    !word(text) && (text.bytes().any(|c| c.is_ascii_digit()) || nil(text))
}

/// The lines of the upright runs, from the top of the page to its foot. The runs of one stand no further
/// apart in height than `near`, in sizes of their type.
fn lines(spans: &[TextSpan], near: f32) -> (Vec<usize>, Vec<Line>) {
    let sound = |s: &TextSpan| {
        let numbers = [s.bbox.x, s.bbox.y, s.bbox.width, s.font_size];
        numbers.iter().all(|n| n.is_finite())
    };
    let shown =
        |s: &TextSpan| s.rotation_degrees.abs() < 0.5 && !s.text.trim().is_empty() && sound(s);
    let mut runs: Vec<usize> = (0..spans.len()).filter(|&i| shown(&spans[i])).collect();
    runs.sort_by(|&a, &b| spans[b].bbox.y.total_cmp(&spans[a].bbox.y));
    let em = |s: &TextSpan| s.font_size.clamp(5., 24.);
    let mut out: Vec<Line> = vec![];
    for (at, &i) in runs.iter().enumerate() {
        let (y, em) = (spans[i].bbox.y, em(&spans[i]));
        match out.last_mut() {
            Some(line) if line.y - y <= near * em.max(line.em) => {
                line.em = line.em.max(em);
                line.runs.end = at + 1;
            }
            _ => out.push(Line {
                y,
                em,
                runs: at..at + 1,
                pieces: vec![],
            }),
        }
    }
    for line in &mut out {
        let runs = &mut runs[line.runs.clone()];
        runs.sort_by(|&a, &b| spans[a].bbox.x.total_cmp(&spans[b].bbox.x));
        for &i in &*runs {
            let run = &spans[i];
            let (start, end) = (run.bbox.x, run.bbox.x + run.bbox.width);
            match line.pieces.last_mut() {
                Some(last) if start - last.x.1 < 0.5 * line.em => {
                    last.x.1 = last.x.1.max(end);
                    last.text.push(' ');
                    last.text.push_str(run.text.trim());
                }
                _ => line.pieces.push(Piece {
                    x: (start, end),
                    text: run.text.trim().to_owned(),
                }),
            }
        }
    }
    (runs, out)
}

/// The names of a line with two values or more behind each.
fn rows(at: usize, line: &Line) -> Vec<Row> {
    let mut out: Vec<Row> = vec![];
    for piece in &line.pieces {
        if word(&piece.text) {
            out.pop_if(|row| row.values.len() < 2);
            out.push(Row {
                line: at,
                text: piece.text.clone(),
                number: String::new(),
                name: piece.x,
                values: vec![],
            });
        } else if value(&piece.text)
            && let Some(row) = out.last_mut()
        {
            if row.number.is_empty() && !nil(&piece.text) {
                let key = clean_key(&piece.text);
                row.number = (key.trim_start_matches(|c: char| !c.is_ascii_digit())).to_owned();
            }
            if row.values.len() == VALUES {
                row.values.pop();
            }
            row.values.push(piece.x);
        }
    }
    out.pop_if(|row| row.values.len() < 2);
    out
}

/// Whether two rows have values in two common columns, by their left, their right or their middle.
fn aligned(a: &Row, b: &Row, em: f32) -> bool {
    let near = 0.73 * em;
    let same = |a: &(f32, f32), b: &(f32, f32)| {
        (a.0 - b.0).abs() < near
            || (a.1 - b.1).abs() < near
            || (a.0 + a.1 - b.0 - b.1).abs() < 2. * near
    };
    let mut from = 0;
    let found = a.values.iter().filter(|a| {
        let at = b.values[from..].iter().position(|b| same(a, b));
        from += at.map_or(0, |at| at + 1);
        at.is_some()
    });
    found.take(2).count() == 2
}

impl Level {
    /// The tables of a page whose runs on one line stand no further apart in height than `near`, in sizes
    /// of their type. None for a page without a table of names and values.
    pub fn of(spans: &[TextSpan], near: f32) -> Option<Self> {
        let (runs, lines) = lines(spans, near);
        let mut tables: Vec<Vec<Row>> = vec![];
        for (at, line) in lines.iter().enumerate() {
            for row in rows(at, line) {
                let em = line.em;
                let goes_on = |table: &&mut Vec<Row>| {
                    let (first, last) = (&table[0], &table[table.len() - 1]);
                    let step = lines[last.line].y - line.y;
                    let near = table.iter().rev().take(ROWS);
                    last.line < at
                        && step <= STEP * em.max(lines[last.line].em)
                        && (row.name.0 - first.name.0).abs() <= INDENT * em
                        && near.into_iter().any(|above| aligned(above, &row, em))
                };
                let open = tables.iter_mut().rev().take(OPEN);
                match open.into_iter().find(goes_on) {
                    Some(table) => table.push(row),
                    None => tables.push(vec![row]),
                }
            }
        }
        tables.retain(|table| table.len() >= ROWS);
        let some = !tables.is_empty();
        some.then_some(Self {
            runs,
            lines,
            tables,
        })
    }

    /// How many printed lines without a row have words beside words. A reading that goes by the place runs
    /// the columns of text there into each other.
    fn woven(&self) -> usize {
        let rows: HashSet<usize> = self.tables.iter().flatten().map(|row| row.line).collect();
        let texts = |line: &Line| line.pieces.iter().filter(|piece| word(&piece.text)).count();
        let lines = self.lines.iter().enumerate();
        let woven = lines.filter(|(at, line)| !rows.contains(at) && texts(line) > 1);
        woven.count()
    }

    /// How many rows a text of the page tears, in tables where these are three or more: the first number
    /// behind the name is not that of its row. A name that the text does not have tells nothing.
    fn torn(&self, text: &str) -> usize {
        let last = |row: &Row| {
            let mut words = row.text.split_whitespace().rev().map(clean_key);
            words.find(|word| !word.is_empty())
        };
        let rows: Vec<Vec<_>> = (self.tables.iter())
            .map(|table| table.iter().map(|row| (row, last(row))).collect())
            .collect();
        // Where the last word of each name ends among the letters of the text.
        let mut places: HashMap<&str, Vec<usize>> = (rows.iter().flatten())
            .filter_map(|(_, last)| Some((last.as_deref()?, vec![])))
            .collect();
        let mut shown = String::new();
        for word in displayed(text).split_whitespace().map(clean_key) {
            shown.push_str(&word);
            if let Some(places) = places.get_mut(word.as_str())
                && places.len() <= PLACES
            {
                places.push(shown.len());
            }
        }
        let kept = |row: &Row, at: usize| {
            let behind = &shown[at..];
            let mut letters = behind.char_indices().take(BEHIND);
            let number = letters.find(|(_, c)| c.is_ascii_digit());
            number.is_some_and(|(n, _)| behind[n..].starts_with(&row.number))
        };
        let torn = |(row, last): &&(&Row, Option<String>)| {
            let places = last.as_deref().and_then(|last| places.get(last));
            let Some(places) = places.filter(|p| p.len() <= PLACES && !row.number.is_empty())
            else {
                return false;
            };
            let name = clean_key(&row.text);
            let tail = name.char_indices().rev().take(TAIL).last();
            let tail = &name[tail.map_or(0, |c| c.0)..];
            let mut named = (places.iter())
                .filter(|at| shown[..**at].ends_with(tail))
                .peekable();
            named.peek().is_some() && !named.any(|at| kept(row, *at))
        };
        let torn = rows.iter().map(|rows| rows.iter().filter(torn).count());
        torn.filter(|torn| *torn >= ROWS).sum()
    }
}

/// Whether a view of the page tears so many rows of names and values that the reading by place, which keeps
/// each of them, is better: a torn row weighs two lines that it weaves.
pub(super) fn tears(spans: &[TextSpan], view: &str) -> bool {
    Level::of(spans, NEAR).is_some_and(|level| 2 * level.torn(view) > level.woven())
}

/// Whether a line of the view has a number behind the name of a row that has other numbers on the page. A
/// view reads the columns of a table without lines one after the other, and can join the end of one with
/// the begin of the next.
pub(super) fn mispaired(spans: &[TextSpan], view: &str) -> bool {
    let Some(level) = Level::of(spans, NEAR) else {
        return false;
    };
    let keys = |text: &str| -> Vec<String> {
        let keys = text.split_whitespace().map(clean_key);
        keys.filter(|key| !key.is_empty()).collect()
    };
    let number = |key: &str| key.bytes().all(|c| c.is_ascii_digit());
    let names = level.tables.iter().flatten();
    let names: HashSet<String> = names.filter_map(|row| keys(&row.text).pop()).collect();
    // The lines that hold each word, and whether nothing but numbers follows it on them.
    let mut places: HashMap<String, (HashSet<usize>, bool)> = HashMap::new();
    for (at, line) in level.lines.iter().enumerate() {
        let runs = level.runs[line.runs.clone()].iter();
        let words: Vec<String> = runs.flat_map(|&i| keys(&spans[i].text)).collect();
        let next: Vec<bool> = words.iter().skip(1).map(|word| number(word)).collect();
        for (word, next) in words.into_iter().zip(next.into_iter().chain([false])) {
            let place = places.entry(word);
            let place = place.or_insert_with(|| (HashSet::new(), true));
            place.0.insert(at);
            place.1 &= next;
        }
    }
    // Each pair is looked up once, in the shorter one of its two lists of lines.
    let mut known = HashSet::new();
    displayed(view).lines().any(|line| {
        keys(line).windows(2).any(|pair| {
            let (name, value) = (&pair[0], &pair[1]);
            if !names.contains(name) || value.len() < 2 || !number(value) {
                return false;
            }
            let (Some(a), Some(b)) = (places.get(name), places.get(value)) else {
                return false;
            };
            let (few, many) = if a.0.len() < b.0.len() {
                (&a.0, &b.0)
            } else {
                (&b.0, &a.0)
            };
            a.1 && known.insert(pair.to_vec()) && !few.iter().any(|line| many.contains(line))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::super::paint::tests::run;
    use super::*;

    /// A table painted by its columns, `step` between two rows, each value `above` the line of its name.
    fn budget(step: f32, above: f32) -> Vec<TextSpan> {
        priced(step, above, "")
    }

    fn priced(step: f32, above: f32, currency: &str) -> Vec<TextSpan> {
        let names = ["Supervisor Fees", "Trustee Services", "Field Management"];
        let values = [
            ["400.00", "3,717.38", "17,600.00"],
            ["533.33", "2,480.00", "12,800.00"],
        ];
        let y = |row: usize| 700. - step * row as f32;
        let names = names.iter().enumerate();
        let mut out: Vec<_> = names
            .map(|(row, name)| run(name, 50., y(row), 5., row))
            .collect();
        for (column, values) in values.iter().enumerate() {
            for (row, value) in values.iter().enumerate() {
                let value = format!("{currency}{value}");
                let start = 300. + 80. * column as f32 - 5. * value.len() as f32;
                out.push(run(&value, start, y(row) + above, 5., out.len()));
            }
        }
        out
    }

    #[test]
    fn a_number_behind_the_name_of_another_row_is_seen() {
        let joined = "Supervisor Fees\n\nTrustee Services\n\nField Management 400.00\n\n3,717.38";
        let rows = "Supervisor Fees 400.00 533.33\nTrustee Services 3,717.38 2,480.00";
        let spans = budget(12., 0.);
        assert!(mispaired(&spans, joined));
        assert!(mispaired(&spans, "| Trustee Services | 400.00 | 533.33 |"));
        assert!(!mispaired(&spans, rows));
        assert!(!mispaired(
            &spans,
            "Supervisor Fees\n400.00\n533.33\nTrustee Services"
        ));
        // The page does not have this number, so that a view cannot have it from another row.
        assert!(!mispaired(&spans, "Trustee Services 2023"));
        // The values of a row stand half a line above its name.
        let size = spans[0].font_size;
        assert!(mispaired(&budget(2. * size, 0.5 * size), joined));
        assert!(!mispaired(&budget(2. * size, 0.5 * size), rows));
        // Rows so far from each other are no table, and neither are names with one number each.
        assert!(!mispaired(&budget(6. * size, 0.), joined));
        let one: Vec<_> = spans.into_iter().filter(|s| s.sequence < 6).collect();
        assert!(!mispaired(&one, joined));
    }

    #[test]
    fn a_row_is_torn_where_another_number_follows_its_name() {
        let mut spans = budget(12., 0.);
        let level = Level::of(&spans, NEAR).unwrap();
        let rows = "| Supervisor Fees | 400.00 |\n\n**Trustee Services**\n\n$ 3,717.38\n\n\
                    Field Management - 17,600.00";
        let names = "Supervisor Fees\n\nTrustee Services\n\nField Management\n\n533.33 400.00";
        assert_eq!(level.torn(rows), 0);
        assert_eq!(level.torn(names), 3);
        // Two rows are too few, and a name that the text does not have tells nothing.
        let two = names.replace("Services", "Services 3,717.38");
        assert_eq!(level.torn(&two), 0);
        assert_eq!(level.torn(&names.replace("Field ", "")), 0);
        // The letters of a currency stand before the number on the page and in the text.
        let level = Level::of(&priced(12., 0., "kr "), NEAR).unwrap();
        assert_eq!(level.torn(&rows.replace("| 400", "| kr 400")), 0);
        assert_eq!(level.torn(names), 3);
        assert!(tears(&spans, names) && !tears(&spans, rows));
        // The reading by place would weave six lines of two columns below the table.
        for n in 0..12 {
            let (x, y) = (50. + 250. * (n % 2) as f32, 600. - 12. * (n / 2) as f32);
            assert!(tears(&spans, names));
            spans.push(run("words of a column", x, y, 5., spans.len()));
        }
        assert!(!tears(&spans, names));
    }
}
