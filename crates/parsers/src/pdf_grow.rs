//! Where a table of values ends: at the notes below it, and at the prose above it.
use super::{
    columns::enumerator,
    paint::{Cell, Row, cell_text},
};
use doctwill_core::{Shown, is_currency};
use std::ops::Range;

/// Dots, points or strokes in a row from here on are a leader.
const LEADERS: [&str; 4] = ["....", ". . .", "……", "____"];
/// Letters of a field from which on its row can be a line of a text.
const PROSE: usize = 60;

/// Whether dots or strokes lead from one field to the next one.
fn leads(c: &Cell) -> bool {
    let bits = c.lines.iter().flat_map(|l| &l.bits);
    bits.into_iter()
        .any(|b| LEADERS.iter().any(|dots| b.text.contains(dots)))
}

/// Whether a field holds a value: a number, a day or a dash, a figure with its unit or currency as
/// in "7,50 EUR", or figures with a few letters as in "0.7 (n = 12)". A word before the figures, as in
/// "Phone 081 810 15 64", makes a label of them.
fn value(text: &str) -> bool {
    let formula = text.contains(['∫', '∑', '∏', '√', '∂']);
    if formula || LEADERS.iter().any(|dots| text.contains(dots)) {
        return false;
    }
    let count = |kind: fn(char) -> bool| text.chars().filter(|c| kind(*c)).count();
    let letters = |w: &str| w.chars().filter(|c| c.is_alphabetic()).count();
    let figure = |w: &str| w.contains(char::is_numeric) && letters(w) == 0;
    let code =
        |w: &str| is_currency(w) || w.len() == 3 && w.bytes().all(|b| b.is_ascii_uppercase());
    let mut words = text.split_whitespace();
    let (first, second) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
    let measured = words.next().is_none()
        && (figure(first) && second.chars().count() <= 4 || code(first) && figure(second));
    let few = count(char::is_numeric) > 2 * count(char::is_alphabetic);
    Shown::of(text) != Shown::Text
        || text.len() <= 40 && (measured || few && (letters(first) <= 1 || code(first)))
}

/// Whether a field can name a row or a column: words, a code, a year or a day.
fn label(text: &str) -> bool {
    match Shown::of(text) {
        Shown::Text => text.contains(char::is_alphabetic),
        kind => matches!(kind, Shown::Year | Shown::Date),
    }
}

/// Whether half of the fields behind the first one of a row are values, and at least one is. The
/// sign before an item of a list is no field, so that a date in each item makes no values of them.
fn figures<T: AsRef<str>>(row: impl Iterator<Item = T>) -> bool {
    let sign = |f: &T| {
        let text = f.as_ref().trim();
        !text.is_empty() && !text.contains(char::is_alphanumeric)
    };
    let (mut fields, mut values) = (0, 0);
    for field in row
        .skip_while(sign)
        .skip(1)
        .filter(|f| !f.as_ref().is_empty())
    {
        fields += 1;
        values += usize::from(value(field.as_ref()));
    }
    values > 0 && values * 2 >= fields
}

/// The rows of a band without the notes below its values and the prose above them. A line of a text
/// is a field of its own, or it stands behind the sign of a note. Above the values, the label of
/// their first group can be as long: it ends before their columns, and the head stands above it.
pub(super) fn core(rows: &[Row]) -> Range<usize> {
    let texts: Vec<Vec<String>> = (rows.iter())
        .map(|r| r.cells.iter().map(cell_text).collect())
        .collect();
    let filled: Vec<bool> = texts.iter().map(|row| figures(row.iter())).collect();
    let (Some(first), Some(last), true) = (
        filled.iter().position(|f| *f),
        filled.iter().rposition(|f| *f),
        holds(&texts),
    ) else {
        return 0..rows.len();
    };
    let values = || rows.iter().zip(&filled).filter(|(_, filled)| **filled);
    let mut edges: Vec<f32> = values()
        .filter_map(|(r, _)| r.cells[1..].iter().find(|c| value(&cell_text(c))))
        .map(|c| c.x0)
        .collect();
    edges.sort_by(f32::total_cmp);
    let edge = edges.get(edges.len() / 2).copied().unwrap_or(f32::MIN);
    let left = values()
        .map(|(r, _)| r.cells[0].x0)
        .fold(f32::MAX, f32::min);
    // A text that begins in a column of values goes on with one of them, and so does a text behind a
    // colon that stands right before this column. Dots stand between a label and its values.
    let long = |c: &Cell| c.length() > PROSE && !leads(c);
    let before = |c: &Cell| c.x0 - left < edge - c.x0;
    let prose = |r: &Row| match &r.cells[..] {
        [text] => long(text) && text.x0 < edge,
        [sign, text] => long(text) && before(sign) && enumerator(&cell_text(sign)),
        _ => false,
    };
    let over = |r: &Row| r.cells.last().is_some_and(|c| c.x1 > edge);
    // Lines of text over the columns, one for every third row of values or more, tell about the
    // entries, as in a list of prices. Then those at the ends do too.
    let told = |r: &&Row| prose(r) && over(r);
    if rows[first..=last].iter().filter(told).count() * 3 >= values().count() {
        return 0..rows.len();
    }
    let (mut from, mut head) = (0, false);
    for (n, row) in rows[..first].iter().enumerate() {
        if prose(row) && (!head || over(row)) {
            (from, head) = (n + 1, false);
        } else {
            head |= row.cells.len() > 1 && over(row);
        }
    }
    let end = rows[last + 1..].iter().position(prose);
    from..end.map_or(rows.len(), |n| last + 1 + n)
}

/// Whether the only values of a table are whole numbers that never fall from a row to the next one,
/// as those of pages, of formulas and of items do.
fn counts(rows: &[Vec<String>]) -> bool {
    let mut last = 0;
    rows.iter().all(|row| {
        let mut values = row.iter().skip(1).filter(|f| !f.is_empty() && value(f));
        let Some(only) = values.next() else {
            return true;
        };
        let number = only.trim_matches(['(', ')', '[', ']', '.']);
        // The pages of an article: 46-48.
        let number = number.split(['-', '–']).next().unwrap_or("");
        let before = last;
        last = number.parse::<u32>().unwrap_or(0);
        number.len() <= 4 && last > 0 && last >= before && values.next().is_none()
    })
}

/// Whether a table holds values: half of its rows do, two at least with figures, and labels name
/// them, before them or in a row above.
fn holds(rows: &[Vec<String>]) -> bool {
    let filled = |row: &&Vec<String>| row.iter().filter(|f| !f.is_empty()).count() > 1;
    let (with, without): (Vec<_>, Vec<_>) =
        (rows.iter().filter(filled)).partition(|row| figures(row.iter()));
    let named = with.iter().filter(|row| label(&row[0])).count();
    let names = |row: &Vec<String>| row.iter().all(|f| f.is_empty() || label(f));
    let written = |row: &&&Vec<String>| {
        (row.iter().skip(1)).any(|f| value(f) && f.contains(char::is_numeric))
    };
    with.iter().filter(written).count() >= 2
        && !counts(rows)
        && with.len() >= without.len()
        && (named * 2 >= with.len() || without.into_iter().chain(with).any(names))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owned(rows: &[&[&str]]) -> Vec<Vec<String>> {
        let row = |row: &&[&str]| row.iter().map(|f| (*f).to_owned()).collect();
        rows.iter().map(row).collect()
    }

    const FLEET: [&[&str]; 3] = [
        &["", "2019", "2018"],
        &["Boats ........", "1,204", "988"],
        &["Crews ........", "77", "—"],
    ];

    #[test]
    fn a_table_of_words_holds_no_values() {
        assert!(holds(&owned(&FLEET)));
        let ports: [&[&str]; 3] = [
            &["Port", "Pilot", "Boat", "Crew"],
            &["Ribe", "Ann", "Blue", "12"],
            &["Aarhus", "Bo", "Red", "9"],
        ];
        let nameless: [&[&str]; 2] = [&["50.-", "50.-"], &["80.-", "80.-"]];
        let pages: [&[&str]; 3] = [
            &["1", "Harbours", ". . . . .", "5"],
            &["2", "Boats", ". . . . .", "7"],
            &["", "Crews", "", "7-9"],
        ];
        let blanks: [&[&str]; 2] = [&["Boats =", "-------"], &["Crews =", "-------"]];
        let address: [&[&str]; 3] = [
            &["Harbour Office", "Phone +45 081 810 15 64"],
            &["Quay 7", "Fax +45 081 810 16 09"],
            &["6760 Ribe", "www.example.com"],
        ];
        for rows in [&ports[..], &nameless, &pages, &blanks, &address] {
            assert!(!holds(&owned(rows)), "{rows:?}");
        }
    }
}
