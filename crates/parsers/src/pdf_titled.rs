//! The title that a PDF table holds in its first rows.
//!
//! Many tables print their title, and often the unit of the values, right above the names of the
//! columns, and the page then reads them as rows with a single field. Markdown has one header row,
//! which every passage of the table repeats: it had the title, and nothing named the columns. The
//! title is the caption of the table, and the table begins with the names.

/// The most rows and characters of a title.
const ROWS: usize = 4;
const LENGTH: usize = 240;

/// The title of a pipe table, and the table from the names of its columns on.
pub(super) fn split(table: &str) -> Option<(String, String)> {
    let lines: Vec<&str> = table.lines().collect();
    let (&[first, rule], rest) = lines.split_first_chunk()?;
    if rest.len() < 3 || rule.contains(|c| !matches!(c, '|' | '-' | ':' | ' ')) {
        return None;
    }
    let first = super::merged::cells(first);
    if !title(&first) {
        return None;
    }
    let rows: Vec<Vec<String>> = (rest.iter())
        .map(|line| super::merged::cells(line))
        .collect();
    let more = rows.iter().take_while(|row| title(row)).count();
    let (names, body) = rows[more..].split_first()?;
    let own = || names.iter().filter(|cell| !cell.is_empty());
    // A scan can misread the year of a column.
    let named = own().filter(|cell| !value(cell) || year(cell)).count();
    if more >= ROWS || body.len() < 2 || own().count() < 2 || named * 4 < own().count() * 3 {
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
    let words: Vec<&str> = (first.iter().chain(rows[..more].iter().flatten()))
        .filter(|cell| !cell.is_empty())
        .map(String::as_str)
        .collect();
    let title = words.join(" ");
    let mut table = vec![rest[more], rule];
    table.extend(&rest[more + 1..]);
    (title.chars().count() <= LENGTH && title.contains(char::is_alphabetic))
        .then(|| (title, table.join("\n")))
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
    use super::split;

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
    fn a_label_above_its_rows_is_no_title() {
        let rows = ["| Assets |  |  |", "| Cash | 11 | 12 |", "| Gold | 9 | 8 |"];
        assert!(split(&table(&rows, BODY)).is_none());
        // Without rows below the names there is nothing to head.
        assert!(split("| Stocks |  |\n| --- | --- |\n|  | 1970 |\n| Coal | 1 |").is_none());
    }
}
