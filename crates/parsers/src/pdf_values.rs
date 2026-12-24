//! Raised and lowered text in the values of the tables of a PDF.
//!
//! The marks come into the text of a document at the very end. Its tables hold
//! the words of their cells and columns a second time. There such text gets the
//! form that needs no tags: `10³`, `CO₂` and `1,234^(a)`. A fraction gets the
//! space that parts it from the whole number before it.
use super::merged;
use crate::pdf_raised::{filler, same};
use doctwill_core::{Document, scripts};
use std::collections::HashMap;

/// The cells of a row and its values follow each other in one order. A value
/// can stand for a merged cell without text, which is passed over.
const NEAR: usize = 8;

/// Gives the values and the names of the columns of each table the marks that
/// its text has.
pub fn settle(doc: &mut Document) {
    for table in &mut doc.tables {
        let rows = doc.blocks.get(table.start_block..table.end_block);
        let rows = rows.unwrap_or_default();
        let shown = |at: usize| doc.content.get(rows[at].start..rows[at].end);
        let shown = |at: usize| shown(at).unwrap_or_default();
        let tagged: Vec<usize> = (0..rows.len())
            .filter(|&at| shown(at).contains("</su") || mixed(shown(at)))
            .collect();
        for &at in &tagged {
            let Some(values) = &mut table.cells else {
                break;
            };
            let from = values.partition_point(|value| value.row <= at);
            let to = values.partition_point(|value| value.row <= at + 1);
            let values = values.get_mut(from..to).unwrap_or_default();
            let mut next = 0;
            for cell in cells(shown(at)) {
                let words = letters(&cell);
                if words.is_empty() {
                    continue;
                }
                let near = values[next..].iter().take(NEAR);
                let same = |value: &doctwill_core::TableCell| letters(&value.text) == words;
                let Some(found) = near.map(same).position(|same| same) else {
                    continue;
                };
                next += found + 1;
                if scripts::marked(&cell) || mixed(&cell) {
                    let text = &mut values[next - 1].text;
                    *text = carried(&cell, text);
                }
            }
        }
        let head = table.header_rows.iter().copied().max().unwrap_or(1);
        if tagged.first().is_none_or(|&at| at >= head) {
            continue;
        }
        // What each cell above the values shows, by its letters. Two cells of
        // the same letters can differ in their marks: neither counts then.
        let mut names: HashMap<String, Option<String>> = HashMap::new();
        for cell in (0..head.min(rows.len())).flat_map(|at| cells(shown(at))) {
            let known = names
                .entry(letters(&cell))
                .or_insert_with(|| Some(cell.clone()));
            if known.as_ref() != Some(&cell) {
                *known = None;
            }
        }
        let marked = |name: &str| {
            let cell = names.get(&letters(name))?.as_ref()?;
            (scripts::marked(cell) || mixed(cell)).then(|| carried(cell, name))
        };
        for name in &mut table.headers {
            *name = marked(name).unwrap_or_else(|| {
                // The names of several rows: `Area / km²`.
                let parts = name.split(" / ");
                let parts = parts.map(|part| marked(part).unwrap_or_else(|| part.to_owned()));
                parts.collect::<Vec<_>>().join(" / ")
            });
        }
    }
}

/// The texts of the cells of a row, with the marks of [`scripts`] for its tags.
fn cells(row: &str) -> Vec<String> {
    let cells: Vec<String> = match row.split_once("<tr>") {
        Some((_, mut row)) => {
            let mut cells = Vec::new();
            while let Some((_, text, rest)) = doctwill_core::plain::html_cell(row) {
                cells.push(text.to_owned());
                row = rest;
            }
            cells
        }
        None => {
            let line = row.lines().find(|line| line.starts_with('|'));
            merged::cells(line.unwrap_or_default())
        }
    };
    let read = |cell: &String| {
        let text = scripts::untagged(cell).replace("<br>", " ");
        let text = text.replace("&lt;", "<").replace("&gt;", ">");
        text.trim_end_matches(" ⊕").replace("&amp;", "&")
    };
    cells.iter().map(read).collect()
}

/// Whether a character says nothing about the words of a cell.
fn passed(c: char) -> bool {
    c.is_whitespace() || filler(c) || is_mark(c)
}

fn is_mark(c: char) -> bool {
    matches!(c, '\u{fdd2}'..='\u{fdd5}')
}

/// Whether a fraction begins here behind a whole number and a space: `33 1/3`.
fn parts(text: &str, at: usize) -> bool {
    let digit = |c: char| c.is_ascii_digit();
    let whole = text[..at].strip_suffix(' ');
    if !whole.is_some_and(|whole| whole.ends_with(digit)) {
        return false;
    }
    let rest = text[at..].trim_start_matches(digit);
    let mut next = rest.chars();
    rest.len() < text.len() - at
        && next.next().is_some_and(|c| same(c) == '/')
        && next.next().is_some_and(digit)
}

fn mixed(text: &str) -> bool {
    text.match_indices(' ').any(|(at, _)| parts(text, at + 1))
}

/// What a cell shows, to compare it with a value.
fn letters(text: &str) -> String {
    text.chars().filter(|c| !passed(*c)).map(same).collect()
}

/// A value of the same letters as this cell, with the raised and lowered text
/// that the cell has.
fn carried(cell: &str, value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 6);
    let mut left = value.chars().peekable();
    let (mut before, mut inside, mut upper) = (' ', false, false);
    for (at, c) in cell.char_indices() {
        if is_mark(c) {
            inside = !inside;
            // The cell has the run at its word, wherever the page has a gap.
            while inside && left.next_if(|c| c.is_whitespace()).is_some() {}
            if inside && before.is_whitespace() && !out.is_empty() {
                out.push(' ');
            }
            out.push(c);
        } else if !passed(c) {
            let fraction = parts(cell, at);
            if fraction && left.peek().is_some_and(|c| !c.is_whitespace()) {
                out.push(' ');
            }
            // The value can have the upper number in raised signs.
            upper = (upper || fraction) && c.is_ascii_digit();
            for own in left.by_ref() {
                let last = !passed(own);
                out.push(if last && upper { c } else { own });
                if last {
                    break;
                }
            }
        } else if inside {
            out.extend(left.next_if_eq(&c));
        }
        before = c;
    }
    out.extend(left);
    scripts::plain(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use doctwill_core::{Builder, Format, Merge, Source};

    /// A table in which the text gets these tags after it was written.
    fn settled(rows: &[&[&str]], merges: Vec<Merge>, tags: &[(&str, &str)]) -> Document {
        let path = std::path::Path::new("a.pdf");
        let mut out = Builder::new(path, Format::Pdf, &[], Default::default()).unwrap();
        out.include_table_cells = true;
        let row = |row: &&[&str]| row.iter().map(|cell| (*cell).to_owned()).collect();
        let rows: Vec<Vec<String>> = rows.iter().map(row).collect();
        doctwill_renderers::grid(&mut out, &rows, merges, Source::Page { page: 1 }).unwrap();
        let doc = &mut out.doc;
        for (plain, tagged) in tags {
            let at = doc.content.find(plain).unwrap();
            doc.content.replace_range(at..at + plain.len(), tagged);
            let more = tagged.len() - plain.len();
            for block in &mut doc.blocks {
                block.start += more * usize::from(block.start > at);
                block.end += more * usize::from(block.end > at);
            }
        }
        settle(doc);
        out.doc
    }

    fn values(doc: &Document) -> Vec<&str> {
        let cells = doc.tables[0].cells.iter().flatten();
        cells.map(|cell| cell.text.as_str()).collect()
    }

    #[test]
    fn a_value_has_the_marks_of_its_cell() {
        let rows: [&[&str]; 4] = [
            &["Site", "Area, km2", "Cells", "Gas <x>"],
            &["Bonn", "", "103", "CO2 & <x>"],
            &["103", "1,234 a", "10 3", "x*"],
            &["Rom", "7", "8", "9"],
        ];
        let tags = [
            ("km2", "km<sup>2</sup>"),
            ("| 103 | CO2", "| 10<sup>3</sup> | CO<sub>2</sub>"),
            ("1,234 a", "1,234<sup>a</sup>"),
            ("10 3 |", "10<sup>3</sup> |"),
        ];
        let doc = settled(&rows, Vec::new(), &tags);
        let table = &doc.tables[0];
        assert_eq!(table.headers, ["Site", "Area, km²", "Cells", "Gas <x>"]);
        assert_eq!(
            values(&doc)[4..11],
            ["Bonn", "10³", "CO₂ & <x>", "103", "1,234^(a)", "10³", "x*"]
        );
    }

    #[test]
    fn a_value_has_the_space_before_a_fraction() {
        let rows: [&[&str]; 4] = [
            &["Size, 11/2", "Name"],
            &["19¹⁰/20 x 7", "a"],
            &["2 3/4", "b"],
            &["31/12", "c"],
        ];
        let tags = [("11/2", "1 1/2"), ("19¹⁰/20", "**19 10/20**")];
        let doc = settled(&rows, Vec::new(), &tags);
        assert_eq!(doc.tables[0].headers[0], "Size, 1 1/2");
        let first: Vec<&str> = values(&doc).into_iter().step_by(2).collect();
        assert_eq!(first, ["Size, 1 1/2", "19 10/20 x 7", "2 3/4", "31/12"]);
    }

    #[test]
    fn a_script_in_a_merged_heading_stays_in_its_cell_with_implicit_end_tags() {
        let brief = r#"<tr><th>Site<th colspan="2">Area, km<sup>2</sup><th>Units</tr>"#;
        let full =
            r#"<tr><th>Site</th><th colspan="2">Area, km<sup>2</sup></th><th>Units</th></tr>"#;
        let fields = cells(brief);
        assert_eq!(fields, cells(full));
        assert_eq!(fields.len(), 3);
        assert_eq!(scripts::plain(&fields[1]), "Area, km²");
    }

    #[test]
    fn the_names_of_merged_columns_have_them_too() {
        let merge = Merge {
            row: 1,
            column: 2,
            rowspan: 1,
            colspan: 2,
        };
        let rows: [&[&str]; 4] = [
            &["Site", "Area, km2", ""],
            &["", "2024", "2025"],
            &["Bonn", "1", "2"],
            &["Rom", "3", "4"],
        ];
        let doc = settled(&rows, vec![merge], &[("km2", "km<sup>2</sup>")]);
        let names = &doc.tables[0].headers;
        assert_eq!(names[1..], ["Area, km² / 2024", "Area, km² / 2025"]);
        assert_eq!(values(&doc)[1], "Area, km²");
    }

    #[test]
    fn two_names_of_the_same_letters_stay_as_they_are() {
        let rows: [&[&str]; 3] = [&["", "m2", "m2"], &["a", "1", "2"], &["b", "3", "4"]];
        let doc = settled(&rows, Vec::new(), &[("m2", "m<sup>2</sup>")]);
        assert_eq!(doc.tables[0].headers, ["", "m2", "m2"]);
        assert_eq!(values(&doc)[..2], ["m²", "m2"]);
    }
}
