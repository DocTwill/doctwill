//! The tables that the second reading of a page has whole, on a page that is read by rows.
//!
//! The reading by rows puts the values of a table into their rows and leaves the lines around them as
//! they are. The names above the columns, and the other tables of the page, are lines of text there.
//! Where the second reading has such a table with all its rows, it goes to their place.
use super::{
    clean_key,
    compose::{Body, Part, displayed},
    grow::{counts, figures, pipes, replaced, shape, value, words},
    merged::cells,
};
use doctwill_core::Merge;
use doctwill_pdf::structure::TableShape;
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
};

/// Tables of a page that are looked at.
const MAX_TABLES: usize = 64;
/// Lines beside the rows of a table that can hold its other words.
const MAX_LINES: usize = 40;

struct Line<'a> {
    text: &'a str,
    /// Its letters and figures.
    key: String,
    /// The table of the view that it is a row of.
    table: Option<usize>,
    /// Whether nothing takes its place: a heading, code, or a row of a table that was put here.
    kept: bool,
}

/// How often a text has each word, and each sign that has a meaning in a table.
fn parts(text: &str) -> HashMap<String, isize> {
    let shown = displayed(text);
    let sign = |c: &char| !c.is_alphanumeric() && !c.is_whitespace();
    let mark = |c: &char| "|\\.…_-\u{ad}#[],:;".contains(*c);
    let signs = shown.chars().filter(|c| sign(c) && !mark(c));
    let mut count = HashMap::new();
    for part in words(text).into_iter().chain(signs.map(String::from)) {
        *count.entry(part).or_default() += 1;
    }
    count
}

struct Page<'a> {
    lines: Vec<Line<'a>>,
    /// The rows of each table of the view.
    tables: Vec<Range<usize>>,
}

impl<'a> Page<'a> {
    fn of(view: &'a str) -> Self {
        let mut code = false;
        let mut tables: Vec<Range<usize>> = vec![];
        let mut lines: Vec<Line<'a>> = vec![];
        for (n, text) in view.lines().enumerate() {
            let line = text.trim_start();
            let fence = line.starts_with("```");
            code ^= fence;
            let row = !code && line.starts_with('|');
            let first = row && lines.last().is_none_or(|last| last.table.is_none());
            if first {
                tables.push(n..n);
            }
            if row && let Some(table) = tables.last_mut() {
                table.end = n + 1;
            }
            lines.push(Line {
                text,
                key: clean_key(&displayed(text)),
                table: row.then(|| tables.len() - 1),
                kept: code || fence || line.starts_with(['#', '<']),
            });
        }
        Self { lines, tables }
    }

    /// The tables of the view whose rows are all rows of this one, in its order.
    fn within(&self, rows: &[String]) -> Vec<usize> {
        let mut at = 0;
        let mut found = vec![];
        for (n, table) in self.tables.iter().enumerate() {
            let mut next = at;
            let own = self.lines[table.clone()].iter();
            let mut own = own.filter(|line| !line.key.is_empty());
            let inside = own.all(|line| {
                let place = rows[next..].iter().position(|row| *row == line.key);
                next += place.map_or(0, |n| n + 1);
                place.is_some()
            });
            if inside && next > at && !self.lines[table.start].kept {
                at = next;
                found.push(n);
            }
        }
        found
    }

    /// The lines that hold the words of a table, all of them and no others: rows of the view and the
    /// lines around them.
    fn around(&self, rows: &[Vec<String>], keys: &[String]) -> Option<Range<usize>> {
        let own = self.within(keys);
        let (first, last) = (*own.first()?, *own.last()?);
        let mut range = self.tables[first].start..self.tables[last].end;
        let mut left = parts(
            &rows
                .iter()
                .flatten()
                .fold(String::new(), |all, cell| all + cell + " "),
        );
        let mut take = |line: &Line| {
            let inside = line.table.is_none_or(|table| own.contains(&table));
            let need = parts(line.text);
            let has = |(part, n): (&String, &isize)| left.get(part).is_some_and(|left| left >= n);
            if line.kept || !inside || !need.iter().all(has) {
                return false;
            }
            for (part, n) in need {
                *left.entry(part).or_default() -= n;
            }
            true
        };
        if !self.lines[range.clone()].iter().all(&mut take) {
            return None;
        }
        let above = self.lines[..range.start].iter().rev().take(MAX_LINES);
        let above = above.take_while(|line| take(line)).count();
        let below = self.lines[range.end..].iter().take(MAX_LINES);
        let below = below.take_while(|line| take(line)).count();
        range = range.start - above..range.end + below;
        let words = |(part, n): (&String, &isize)| *n == 0 || !part.contains(char::is_alphanumeric);
        left.iter().all(words).then_some(range)
    }

    /// The lines that have the letters of a table in its order.
    fn alike(&self, all: &str) -> Option<Range<usize>> {
        let begins = |line: &Line| !line.key.is_empty() && all.starts_with(&line.key);
        let free = |line: &Line| !line.kept && line.table.is_none();
        (0..self.lines.len())
            .filter(|&n| begins(&self.lines[n]))
            .find_map(|from| {
                let mut rest = all;
                let mut end = from;
                while !rest.is_empty() {
                    let line = self.lines.get(end).filter(|line| free(line))?;
                    rest = rest.strip_prefix(line.key.as_str())?;
                    end += 1;
                }
                Some(from..end)
            })
    }

    /// The lines whose place a table of the second reading takes: where it has rows, cells or merged
    /// cells that the view has not, and none that hold more than those of the view. `first` are the
    /// rows of the tables of the first view.
    fn take(
        &self,
        rows: &[Vec<String>],
        merges: &[Merge],
        first: &HashSet<&str>,
    ) -> Option<Range<usize>> {
        let cells_of: Vec<Vec<String>> = rows.iter().map(|row| keys(row)).collect();
        let keys: Vec<String> = cells_of.iter().map(|row| row.concat()).collect();
        let Some(range) = self.around(rows, &keys) else {
            let sure = valued(rows) || keys.iter().all(|row| first.contains(row.as_str()));
            return sure.then(|| self.alike(&keys.concat())).flatten();
        };
        let mut places = HashMap::new();
        for (n, row) in keys.iter().enumerate() {
            places.entry(row.as_str()).or_insert(n);
        }
        let own = self.lines[range.clone()].iter();
        let own: Vec<_> = own
            .filter(|line| line.table.is_some() && !line.key.is_empty())
            .collect();
        let mut finer = false;
        for line in &own {
            let mine = self::keys(&cells(line.text));
            let theirs = &cells_of[*places.get(line.key.as_str())?];
            if mine != *theirs && mine.len() >= theirs.len() {
                return None;
            }
            finer |= mine != *theirs;
        }
        // Lines of text above the names of the columns are no row of the table.
        let start = *places.get(own.first()?.key.as_str())?;
        let values = rows.iter().position(|row| figures(row.iter())).unwrap_or(0);
        let wide = |rows: usize| merges.iter().any(|m| m.colspan > 1 && m.row <= rows);
        let named = cells_of[start].len() + 1 >= rows[start].len() && values > start;
        if start > 0 && named && !wide(start) {
            return None;
        }
        let merged = merges.iter().any(|m| m.rowspan > 1) || wide(values);
        (own.len() < rows.len() || finer || merged).then_some(range)
    }

    /// Notes that a table stands in the place of these lines.
    fn close(&mut self, range: &Range<usize>) {
        self.lines[range.clone()]
            .iter_mut()
            .for_each(|line| line.kept = true);
    }
}

/// The letters and figures of each cell of a row that has some.
fn keys(row: &[String]) -> Vec<String> {
    let keys = row.iter().map(|cell| clean_key(&displayed(cell)));
    keys.filter(|key| !key.is_empty()).collect()
}

/// Whether two rows have several texts, and they are no table of contents, whose entries are lines.
fn tabular(rows: &[Vec<String>]) -> bool {
    let filled = |row: &&Vec<String>| row.iter().filter(|cell| !cell.is_empty()).count() > 1;
    let page = |row: &&Vec<String>| {
        let last = row.iter().rfind(|cell| !cell.is_empty());
        last.is_some_and(|cell| cell.ends_with(char::is_numeric))
    };
    let contents = counts(rows) && rows.iter().filter(page).count() * 2 > rows.len();
    rows.iter().filter(filled).count() > 1 && !contents
}

/// A table without the titles in its first rows: a title is the only text of its row, and no name of
/// some of the columns.
fn untitled<'a>(rows: &'a [Vec<String>], merges: &[Merge]) -> (&'a [Vec<String>], Vec<Merge>) {
    let title = |&(n, row): &(usize, &Vec<String>)| {
        let mut names = merges.iter().filter(|m| m.row == n + 1);
        row.iter().filter(|cell| !cell.is_empty()).count() == 1
            && names.all(|m| m.rowspan < 2 && (m.colspan < 2 || m.colspan >= row.len()))
    };
    let titles = rows.iter().enumerate().take_while(title).count();
    let below = merges.iter().filter(|m| m.row > titles);
    let below = below.map(|m| Merge {
        row: m.row - titles,
        ..*m
    });
    (&rows[titles..], below.collect())
}

/// Whether more than half of the rows with several texts have a value behind the first one.
fn valued(rows: &[Vec<String>]) -> bool {
    let filled = |row: &&Vec<String>| row.iter().filter(|cell| !cell.is_empty()).count() > 1;
    let with = |row: &&Vec<String>| {
        let mut texts = row.iter().filter(|cell| !cell.is_empty()).skip(1);
        texts.any(|cell| value(cell))
    };
    let rows = rows.iter().filter(filled);
    rows.clone().filter(with).count() * 2 > rows.count()
}

/// A view with the tables of the second reading in the place of the lines that hold their words, and
/// the shapes of these tables, which leave `tables`. The tables of the `first` view that are only
/// lines now come back too.
pub(super) fn place(
    view: &str,
    first: &str,
    tables: &mut Vec<Part>,
    more: &[Part],
) -> Option<(String, Vec<TableShape>)> {
    let mut page = Page::of(view);
    let first = Page::of(first);
    let known = first.lines.iter().filter(|line| line.table.is_some());
    let known: HashSet<_> = known.map(|line| line.key.as_str()).collect();
    let mut shapes = vec![];
    let mut found = vec![];
    let mut seen = 0;
    let mut stays = |table: &Part| {
        let Body::Table(rows, merges) = &table.body else {
            return true;
        };
        seen += 1;
        let (rows, merges) = &untitled(rows, merges);
        let looked_at = seen <= MAX_TABLES && tabular(rows);
        let place = looked_at.then(|| page.take(rows, merges, &known));
        let Some(range) = place.flatten() else {
            return true;
        };
        page.close(&range);
        shapes.push(shape(rows, merges));
        found.push((range, pipes(rows)));
        false
    };
    tables.retain(&mut stays);
    for table in more {
        stays(table);
    }
    for table in first.tables.iter().take(MAX_TABLES) {
        let lines = || first.lines[table.clone()].iter();
        let rows: Vec<_> = lines()
            .filter(|line| !line.key.is_empty())
            .map(|line| cells(line.text))
            .collect();
        let letters: String = lines().map(|line| line.key.as_str()).collect();
        if let Some(range) = (tabular(&rows) && valued(&rows))
            .then(|| page.alike(&letters))
            .flatten()
        {
            page.close(&range);
            let own: Vec<_> = lines().map(|line| line.text).collect();
            found.push((range, own.join("\n")));
        }
    }
    let lines: Vec<_> = page.lines.iter().map(|line| line.text).collect();
    Some((replaced(&lines, found)?, shapes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use doctwill_pdf::geometry::Rect;

    fn owned(rows: &[&[&str]]) -> Vec<Vec<String>> {
        let row = |row: &&[&str]| row.iter().map(|cell| (*cell).to_owned()).collect();
        rows.iter().map(row).collect()
    }

    fn table(rows: &[&[&str]], merges: Vec<Merge>) -> Part {
        Part {
            rect: Rect::new(0., 0., 10., 10.),
            body: Body::Table(owned(rows), merges),
        }
    }

    fn name(row: usize, column: usize, colspan: usize) -> Merge {
        Merge {
            row,
            column,
            rowspan: 1,
            colspan,
        }
    }

    const CATTLE: [&[&str]; 3] = [
        &["Calves", "up to 4 months", "class 3", "6.60"],
        &["Oxen", "under 26 months", "class 3", "4.50"],
        &["Cows", "below 360 kg", "class 2", "2.43 to 2.75"],
    ];

    #[test]
    fn a_table_takes_the_place_of_lines_with_its_words() {
        let view = "Prices\n\nCalves up to 4 months class 3 6.60\nOxen under 26 months class 3 4.50\n\
                    Cows below 360 kg class 2 2.43 to 2.75\n\nAll per kg.";
        let other: [&[&str]; 2] = [&["Sheep", "class 1", "5.10"], &["Goats", "class 2", "4.80"]];
        let mut tables = vec![table(&other, vec![]), table(&CATTLE, vec![])];
        let (text, shapes) = place(view, "", &mut tables, &[]).unwrap();
        // The other one stays for the next step.
        assert_eq!(tables.len(), 1);
        assert_eq!(
            text,
            "Prices\n\n\n| Calves | up to 4 months | class 3 | 6.60 |\n|---|---|---|---|\n\
             | Oxen | under 26 months | class 3 | 4.50 |\n\
             | Cows | below 360 kg | class 2 | 2.43 to 2.75 |\n\n\nAll per kg.\n"
        );
        assert_eq!((shapes[0].rows, shapes[0].columns), (3, 4));
        // A line between two of its rows leaves all of them lines.
        let torn = view.replace("\nOxen", "\nin May\nOxen");
        assert!(place(&torn, "", &mut vec![table(&CATTLE, vec![])], &[]).is_none());
    }

    #[test]
    fn contents_whose_pages_stand_in_two_columns_become_no_table() {
        let rows: [&[&str]; 4] = [
            &["1", "", "The harbour", "", "4"],
            &["", "1.1:", "Boats of the lake", "4", ""],
            &["", "1.2:", "Duties of the crew", "5", ""],
            &["2", "", "The town", "", "7"],
        ];
        let view = rows.map(|row| row.join(" ")).join("\n");
        assert!(place(&view, "", &mut vec![table(&rows, vec![])], &[]).is_none());
    }

    #[test]
    fn text_in_two_languages_becomes_no_table() {
        let rows: [&[&str]; 2] = [
            &["The council meets in May.", "Le conseil se reunit en mai."],
            &["It elects a chair.", "Il elit un president."],
        ];
        let view = rows.map(|row| row.join("\n")).join("\n");
        assert!(place(&view, "", &mut vec![table(&rows, vec![])], &[]).is_none());
        // The first view has it as a table of the same rows.
        let first = "| The council meets in May. | Le conseil se reunit en mai. |\n|---|---|\n\
                     | It elects a chair. | Il elit un president. |";
        let (text, _) = place(&view, first, &mut vec![table(&rows, vec![])], &[]).unwrap();
        assert_eq!(text.trim(), first);
    }

    #[test]
    fn a_table_gets_the_names_above_its_columns_but_no_title() {
        let rows: [&[&str]; 5] = [
            &["The harbours", "", ""],
            &["", "Ended in March", ""],
            &["", "2010", "2009"],
            &["Boats", "1,204", "988"],
            &["Crews", "77", "65"],
        ];
        let view = "The harbours\nEnded in March\n|  | 2010 | 2009 |\n| --- | --- | --- |\n\
                    | Boats | 1,204 | 988 |\n| Crews | 77 | 65 |";
        let part = table(&rows, vec![name(1, 1, 3), name(2, 2, 2)]);
        let (text, shapes) = place(view, "", &mut vec![part], &[]).unwrap();
        assert!(text.starts_with(
            "The harbours\n\n|  | Ended in March |  |\n|---|---|---|\n|  | 2010 | 2009 |\n"
        ));
        assert_eq!(shapes[0].rows, 4);
        // Without a sign that it spans the columns it stays a line above them.
        assert!(place(view, "", &mut vec![table(&rows, vec![])], &[]).is_none());
    }

    #[test]
    fn a_table_with_coarser_cells_stays_away() {
        let view =
            "| Boats | 1,204 | 988 |\n| --- | --- | --- |\n| Crews | 77 | 65 |\nAnchors 12 9";
        let coarse: [&[&str]; 3] = [
            &["Boats", "1,204 988"],
            &["Crews", "77 65"],
            &["Anchors", "12 9"],
        ];
        assert!(place(view, "", &mut vec![table(&coarse, vec![])], &[]).is_none());
        let fine: [&[&str]; 3] = [
            &["Boats", "1,204", "988"],
            &["Crews", "77", "65"],
            &["Anchors", "12", "9"],
        ];
        assert!(place(view, "", &mut vec![table(&fine, vec![])], &[]).is_some());
    }
}
