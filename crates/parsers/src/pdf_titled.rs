//! The title that a PDF table holds in its first rows.
//!
//! Many tables print their title, and often the unit of the values, right above the names of the
//! columns, and the page then reads them as rows with a single field. Markdown has one header row,
//! which every passage of the table repeats: it had the title, and nothing named the columns. The
//! title is the caption of the table, and the table begins with the names. So it is with a caption
//! that has a number, "Table 3", which a journal prints within the lines of its tables.
use crate::pdf_caption::table_label;
use doctwill_core::Merge;

/// The most rows and characters of a title without a number.
const ROWS: usize = 4;
const LENGTH: usize = 240;

/// A number followed by caption punctuation is stronger evidence than
/// a sentence that refers to a table by its number.
pub(super) fn numbered(text: &str) -> bool {
    let text = text.trim_matches('*');
    text.len() <= 256
        && !text.contains('\n')
        && table_label(text).is_some_and(|n| {
            let rest = text[n..].trim_start();
            rest.starts_with(['.', ':', '：', '–', '—']) && rest.contains(char::is_alphabetic)
        })
}

/// Put a numbered caption immediately before the one table it names.
/// Two tables side by side can have their captions printed together,
/// or both captions can be printed after all of the rows.
pub(super) fn position(parts: &mut Vec<super::compose::Part>) {
    use super::compose::{Body, Part};
    let table = |p: &Part| matches!(p.body, Body::Region(_) | Body::Table(..));
    let caption = |p: &Part| p.text().is_some_and(numbered);
    if parts.len() > 256 || !parts.iter().any(table) {
        return;
    }
    let mut pairs = vec![];
    for (at, title) in parts.iter().enumerate().filter(|(_, p)| caption(p)) {
        let rect = title.rect;
        let em = rect.height;
        let fits = |p: &Part| {
            let b = p.rect;
            table(p)
                && (-0.15 * em..2.8 * em).contains(&(rect.y - b.bottom()))
                && rect.x >= b.x - em
                && rect.right() <= b.right() + em
        };
        let mut found = (0..parts.len()).filter(|&i| fits(&parts[i]));
        let Some(index) = found.next().filter(|_| found.next().is_none()) else {
            continue;
        };
        let passing = at.min(index) + 1..at.max(index);
        if at < index && parts[passing].iter().any(|p| !caption(p) && !table(p)) {
            continue;
        }
        pairs.push((at, index));
    }
    if pairs.is_empty() {
        return;
    }
    let mut order: Vec<_> = (0..parts.len()).map(|n| 2 * n + 1).collect();
    let mut moved = false;
    for &(i, table) in &pairs {
        if i + 1 != table && pairs.iter().filter(|(_, t)| *t == table).count() == 1 {
            order[i] = 2 * table;
            moved = true;
        }
    }
    if moved {
        let mut tagged: Vec<_> = order.into_iter().zip(std::mem::take(parts)).collect();
        tagged.sort_unstable_by_key(|(at, _)| *at);
        parts.extend(tagged.into_iter().map(|(_, part)| part));
    }
}

/// The title of a pipe table, and the table from the names of its columns on.
pub(super) fn split(table: &str) -> Option<(String, String)> {
    let lines: Vec<&str> = table.lines().collect();
    let (&[first, rule], rest) = lines.split_first_chunk()?;
    if rule.contains(|c| !matches!(c, '|' | '-' | ':' | ' ')) {
        return None;
    }
    let rows = std::iter::once(&first).chain(rest);
    let rows: Vec<Vec<String>> = rows.map(|line| super::merged::cells(line)).collect();
    let count = match captioned(&rows) {
        0 => leading(&rows)?,
        count => count,
    };
    let title = words(&rows[..count]);
    let mut table = vec![rest[count - 1], rule];
    table.extend(&rest[count..]);
    Some((title, table.join("\n")))
}

/// Takes the numbered caption out of the first rows of a table with merged cells.
pub(super) fn lift(rows: &mut Vec<Vec<String>>, merges: &mut Vec<Merge>) -> Option<String> {
    let count = captioned(rows);
    // The last row that a merged cell reaches.
    let foot = |m: &Merge| m.row + m.rowspan - 1;
    if count == 0 || merges.iter().any(|m| m.row <= count && foot(m) > count) {
        return None;
    }
    merges.retain(|m| m.row > count);
    merges.iter_mut().for_each(|m| m.row -= count);
    Some(words(&rows.drain(..count).collect::<Vec<_>>()))
}

fn words(rows: &[Vec<String>]) -> String {
    let fields = rows.iter().flat_map(|row| filled(row));
    fields.map(|(_, text)| text).collect::<Vec<_>>().join(" ")
}

/// The fields of a row that hold a text, each with its column.
fn filled(row: &[String]) -> Vec<(usize, &str)> {
    let fields = row.iter().map(|field| field.trim()).enumerate();
    fields.filter(|(_, text)| !text.is_empty()).collect()
}

/// How many of the first rows are a caption with a number: "Table 3" with its title behind it, in
/// the next field or in the next row, and the lines that go on with the title in small letters. A
/// list of tables has a number in other rows too.
pub(super) fn captioned(rows: &[Vec<String>]) -> usize {
    let Some(top) = rows.first().map(|row| filled(row)) else {
        return 0;
    };
    let Some((at, end)) = (top.first()).and_then(|&(at, text)| Some((at, table_label(text)?)))
    else {
        return 0;
    };
    let named = |text: &str| table_label(text).is_some();
    let mut bare = !top[0].1[end..].contains(char::is_alphanumeric);
    // Whether a title goes on in small letters.
    let goes_on = |title: &str, next: &str| {
        let first = next.chars().find(|c| c.is_alphanumeric());
        first.is_some_and(char::is_lowercase) && !title.ends_with(['.', '!', '?', ':'])
    };
    // The columns cut the title, and their names follow.
    let cut = || {
        let names = rows.get(1).map(|row| filled(row)).unwrap_or_default();
        let name = |&(_, text): &(usize, &str)| !value(text) || year(text);
        top.windows(2).all(|pair| goes_on(pair[0].1, pair[1].1))
            && names.len() > top.len()
            && names.iter().all(name)
    };
    let mut last = match top[..] {
        [label] => label,
        [_, title] if bare && !named(title.1) => {
            bare = false;
            title
        }
        [_, .., end] if !bare && cut() => end,
        _ => return 0,
    };
    let mut count = 1;
    while let Some(&[line]) = rows.get(count).map(|row| filled(row)).as_deref() {
        let below = line.0 == at || line.0 == last.0;
        if !(bare && line.0 <= at || !bare && below && goes_on(last.1, line.1)) {
            break;
        }
        (bare, last) = (false, line);
        count += 1;
    }
    let rest: Vec<_> = rows[count..].iter().map(|row| filled(row)).collect();
    let listed = |row: &Vec<(usize, &str)>| row.first().is_some_and(|field| named(field.1));
    let table = rest.len() > 1 && rest.iter().any(|row| row.len() > 1);
    if table && !rest.iter().any(listed) {
        count
    } else {
        0
    }
}

/// How many of the first rows are a title without a number. The names of the columns follow, and
/// below them the values.
fn leading(rows: &[Vec<String>]) -> Option<usize> {
    let count = rows.iter().take_while(|row| title(row)).count();
    let (names, body) = rows[count..].split_first()?;
    let own = || names.iter().filter(|cell| !cell.is_empty());
    // A scan can misread the year of a column.
    let named = own().filter(|cell| !value(cell) || year(cell)).count();
    if !(1..=ROWS).contains(&count)
        || body.len() < 2
        || own().count() < 2
        || named * 4 < own().count() * 3
    {
        return None;
    }
    // Names in bold above rows that are not, or names above numbers.
    let bold = |cell: &String| cell.starts_with("**") && cell.ends_with("**");
    let below = |skip| {
        let cells = body.iter().flat_map(move |row| row.iter().skip(skip));
        cells.filter(|cell| !cell.is_empty())
    };
    let apart = own().all(bold) && !below(0).all(bold);
    let numbers = below(1).filter(|cell| value(cell)).count();
    if !apart && (numbers == 0 || numbers * 5 < below(1).count() * 3) {
        return None;
    }
    let title = words(&rows[..count]);
    (title.chars().count() <= LENGTH && title.contains(char::is_alphabetic)).then_some(count)
}

/// Whether a row holds a line of the title: one text that starts in the left half, as the name of
/// a few columns need not, or a note in brackets that the columns cut.
fn title(row: &[String]) -> bool {
    let filled = |cell: &String| !cell.is_empty();
    let ends = (row.iter().position(filled), row.iter().rposition(filled));
    let (Some(first), Some(last)) = ends else {
        return false;
    };
    let cut = || {
        let bracket = |c: char| matches!(c, '(' | ')');
        row[first..=last].iter().all(filled)
            && row[first..=last].concat().matches(bracket).count() == 2
            && row[first].contains('(')
            && row[last].contains(')')
    };
    first * 2 <= row.len() && (first == last || cut())
}

fn plain(cell: &str) -> &str {
    cell.trim_matches(|c: char| matches!(c, '*' | '_' | '\\') || c.is_whitespace())
}

/// A number, or a sign that stands for a missing one.
fn value(cell: &str) -> bool {
    let cell = plain(cell);
    let letters = cell.chars().filter(|c| c.is_alphabetic()).count();
    if cell.contains(char::is_numeric) {
        return letters <= 1;
    }
    letters == 0 || ["n.a.", "n.a", "n/a", "na"].contains(&cell.to_lowercase().as_str())
}

/// A year or a range of years, as it stands above values: 1985, 1985/86, FY2010, 2006Est.
pub(super) fn year(cell: &str) -> bool {
    let cell = plain(cell).trim_start_matches(|c: char| c.is_alphabetic() || c == ' ');
    let digits = cell.bytes().take_while(u8::is_ascii_digit).count();
    digits == 4 && matches!(cell.get(..2), Some("18" | "19" | "20")) && cell.chars().count() <= 12
}

#[cfg(test)]
mod tests {
    use super::{lift, split};
    use doctwill_core::Merge;

    const BODY: [&str; 2] = ["| Bonds | 14 | 17.5 |", "| Loans | .. | 1,210 |"];

    fn table(head: &[&str], body: [&str; 2]) -> String {
        [&head[..1], &["| --- | --- | --- |"], &head[1..], &body]
            .concat()
            .join("\n")
    }

    #[test]
    fn a_title_leaves_the_table_and_the_names_head_it() {
        let years = "|  | 1970 | 1980 |";
        let head = ["| ALBANIA |  |  |", "| **(US$ million)** |  |  |", years];
        let (title, rest) = split(&table(&head, BODY)).unwrap();
        assert_eq!(title, "ALBANIA **(US$ million)**");
        assert_eq!(rest, table(&[years], BODY));
    }

    #[test]
    fn the_columns_can_cut_a_note_in_brackets() {
        let years = "|  | 1970 | /980 | 1982 | 1983 |";
        let (title, rest) = split(&table(&["|  | (US$ | millions) |", years], BODY)).unwrap();
        assert_eq!(title, "(US$ millions)");
        assert!(rest.starts_with(years));
        let units = "|  | (US$) | (tons) |";
        let (_, rest) = split(&table(&["| Coal |  |  |", units], BODY)).unwrap();
        assert!(rest.starts_with(units));
    }

    #[test]
    fn a_name_above_the_last_columns_is_no_title() {
        let names = "| Kind | 1970 | 1980 |";
        assert!(split(&table(&["|  |  | Later |", names], BODY)).is_none());
        assert!(split(&table(&["|  | Sums |  |", names], BODY)).is_some());
    }

    #[test]
    fn names_in_bold_need_no_numbers_below_them() {
        let title = "| Members of the board |  |  |";
        let body = ["| Aldby | Ann | north |", "| Barrow | Ben | south |"];
        assert!(split(&table(&[title, "| **Town** | **Name** | **Part** |"], body)).is_some());
        assert!(split(&table(&[title, "| Town | Name | Part |"], body)).is_none());
    }

    #[test]
    fn a_caption_with_a_number_leaves_the_table() {
        let names = "| Harbour | Ships | Goods |";
        let rows = ["| Wood | oak | elm |", "| Iron | red | grey |"];
        let split = |head: &[&str]| split(&table(head, rows));
        let of = |head: &[&str]| split(&[head, &[names]].concat()).map(|(title, _)| title);
        assert_eq!(of(&["| Table 3. Goods |  |  |"]).unwrap(), "Table 3. Goods");
        // The title stands in the next field or row, and goes on in small letters.
        let cut = [
            "| Table 3 | Goods of the |  |",
            "|  | northern harbours |  |",
        ];
        assert_eq!(of(&cut).unwrap(), "Table 3 Goods of the northern harbours");
        let below = [
            "| TABLE II |  |  |",
            "| Goods of the |  |  |",
            "| north |  |  |",
        ];
        assert_eq!(of(&below).unwrap(), "TABLE II Goods of the north");
        // The names of columns, a label of the rows below and a list of tables stay.
        assert!(of(&["| Table 3 | Ships | Goods |"]).is_none());
        let label = ["| Table 3. Goods |  |  |", "| North |  |  |"];
        assert_eq!(of(&label).unwrap(), "Table 3. Goods");
        assert!(of(&["| Table 1. Goods |  |  |", "| Table 2. Ships | 4 | |"]).is_none());
        // The columns cut the title within its line.
        let halves = "| Table 3 Goods of the | northern harbours |  |";
        assert_eq!(
            of(&[halves]).unwrap(),
            "Table 3 Goods of the northern harbours"
        );
        // Names of columns beside the caption have no other names below them.
        let beside = ["| Table 3 Goods | ships | crews |", "| Aldby | 14 | 210 |"];
        assert!(split(&beside).is_none());
        assert!(split(&["| Tables of the north |  |  |", names]).is_none());
    }

    #[test]
    fn a_merged_caption_leaves_the_table() {
        let cells = |row: [&str; 3]| row.map(str::to_owned).to_vec();
        let merge = |row, column, rowspan, colspan| Merge {
            row,
            column,
            rowspan,
            colspan,
        };
        let rows = [
            cells(["Table 1: goods", "", ""]),
            cells(["Harbour", "Ships", ""]),
            cells(["", "in", "out"]),
            cells(["Aldby", "4", "5"]),
        ];
        let below = [merge(2, 1, 2, 1), merge(2, 2, 1, 2)];
        let (mut left, mut merges) = (rows.to_vec(), [&[merge(1, 1, 1, 3)], &below[..]].concat());
        assert_eq!(lift(&mut left, &mut merges).unwrap(), "Table 1: goods");
        assert_eq!(left, rows[1..]);
        let places: Vec<_> = merges.iter().map(|m| (m.row, m.column)).collect();
        assert_eq!(places, [(1, 1), (1, 2)]);
        // A cell that reaches into the rows below is no title.
        let (mut left, mut merges) = (rows.to_vec(), vec![merge(1, 1, 3, 1)]);
        assert!(lift(&mut left, &mut merges).is_none());
        assert_eq!((left.len(), merges.len()), (4, 1));
    }

    #[test]
    fn a_label_above_its_rows_is_no_title() {
        let rows = ["| Assets |  |  |", "| Cash | 11 | 12 |", "| Gold | 9 | 8 |"];
        assert!(split(&table(&rows, BODY)).is_none());
        // Without rows below the names there is nothing to head.
        assert!(split("| Stocks |  |\n| --- | --- |\n|  | 1970 |\n| Coal | 1 |").is_none());
    }
}
