//! What the lines of a Markdown file are to each other. The text itself never changes.
use super::Lines;
use doctwill_core::{Builder, Kind, Result, Source, Table, TableCell};

fn blank(line: &str) -> bool {
    line.trim().is_empty()
}

/// The data about itself at the beginning of a file, such as `title: Pumps`, between two marks:
/// the sign between a name and its value, and the lines. They are no Markdown: `#` begins a
/// comment, and the second mark underlines nothing.
pub fn front_matter(input: &str) -> Option<(char, impl Iterator<Item = &str>)> {
    let mut lines = input.split('\n');
    let mark = lines.next().unwrap_or_default().trim_end();
    let sign = match mark {
        "---" => ':',
        "+++" => '=',
        _ => return None,
    };
    let ends = move |line: &&str| closes(line, mark);
    lines.clone().take(LONGEST).find(ends)?;
    Some((sign, lines.take_while(move |line| !ends(line))))
}

/// The most lines of such data.
const LONGEST: usize = 500;

/// Whether a line ends the data that `mark` begins.
fn closes(line: &str, mark: &str) -> bool {
    let line = line.trim_end();
    line == mark || mark == "---" && line == "..."
}

/// Whether a line below the first one ends the data at the beginning of a file.
pub(super) fn ends_front_matter(line: &str) -> bool {
    closes(line, "---") || closes(line, "+++")
}

/// The level of a heading that a line of `=` or `-` below it marks. It stands alone, and is
/// neither an entry of a list nor another kind of block.
pub(super) fn underlined(before: Option<&str>, line: &str, below: &str) -> Option<u8> {
    let rule = below.trim();
    let level = match rule.as_bytes().first()? {
        b'=' if rule.bytes().all(|b| b == b'=') => 1,
        b'-' if rule.bytes().all(|b| b == b'-') => 2,
        _ => return None,
    };
    if rule.len() < 3 {
        return None;
    }
    let near = |line: &str| line.len() - line.trim_start().len() < 4;
    let text = line.trim();
    let word = text.split_whitespace().next()?;
    let number = word.trim_end_matches(['.', ')']);
    let entry = matches!(word, "-" | "*" | "+")
        || number.len() < word.len() && number.bytes().all(|b| b.is_ascii_digit());
    let alone = before.is_none_or(|before| {
        blank(before) || before.trim().bytes().all(|b| matches!(b, b'=' | b'-'))
    });
    let plain =
        !text.starts_with(['>', '|', '<', '=', '-']) && text.contains(char::is_alphanumeric);
    (alone && near(line) && near(below) && !entry && plain).then_some(level)
}

/// The texts between the bars of a row, which can also stand at its ends.
pub(super) fn cells(line: &str) -> Vec<&str> {
    let line = line.trim();
    let line = line.strip_prefix('|').unwrap_or(line);
    let (mut cells, mut from, mut escaped) = (vec![], 0, false);
    for (at, b) in line.bytes().enumerate() {
        match b {
            _ if escaped => escaped = false,
            b'\\' => escaped = true,
            b'|' => {
                cells.push(line[from..at].trim());
                from = at + 1;
            }
            _ => {}
        }
    }
    let last = line[from..].trim();
    if !last.is_empty() {
        cells.push(last);
    }
    cells
}

/// The names of the columns, if the line below them is one of dashes with as many cells.
pub(super) fn header<'a>(line: &'a str, below: &str) -> Option<Vec<&'a str>> {
    // Most lines are no rule, as their first sign shows.
    let known = below.trim_start().starts_with(['|', '-', ':']);
    if !known || !below.contains('|') || !below.contains('-') || !line.contains('|') {
        return None;
    }
    let dashes = |cell: &&str| {
        let cell = cell.strip_prefix(':').unwrap_or(cell);
        let cell = cell.strip_suffix(':').unwrap_or(cell);
        !cell.is_empty() && cell.bytes().all(|b| b == b'-')
    };
    let rule = cells(below);
    let names = cells(line);
    (rule.len() == names.len() && rule.iter().all(dashes)).then_some(names)
}

/// Whether a line below a table goes on with it. A heading, a quote and a block of code end it, but
/// not a cell that begins with `code`, `~5` or `#5`.
fn is_row(line: &str) -> bool {
    let text = line.trim_start();
    let level = text.len() - text.trim_start_matches('#').len();
    let heading = (1..=6).contains(&level) && text[level..].starts_with([' ', '\t']);
    let other = [">", "```", "~~~"]
        .iter()
        .any(|sign| text.starts_with(sign));
    text.contains('|') && !heading && !other
}

/// Append a table, from its line `at`. Returns how many lines it has below that one.
pub(super) fn table(
    out: &mut Builder,
    line: &str,
    at: usize,
    names: &[&str],
    rest: &mut Lines,
) -> Result<usize> {
    let start_block = out.doc.blocks.len();
    let columns = names.len();
    let named = names.iter().any(|name| !name.is_empty());
    let mut listed = out.include_table_cells.then(Vec::new);
    let mut list = |row: usize, line: &str| {
        let Some(listed) = &mut listed else {
            return;
        };
        let cells = cells(line).into_iter().take(columns).enumerate();
        for (column, text) in cells.filter(|(_, text)| !text.is_empty()) {
            listed.push(TableCell::single(
                row,
                column + 1,
                &text.replace("\\|", "|"),
            ));
        }
    };
    list(1, line);
    let block = |out: &mut Builder, text: &str, more: Option<&str>, kind, first: usize| {
        let start = out.doc.content.len() + text.len() - text.trim_start().len();
        out.append(text)?;
        if let Some(more) = more {
            out.append("\n")?;
            out.append(more)?;
        }
        let last = first + usize::from(more.is_some());
        out.finish_block(start, kind, Source::Lines { first, last }, None)
    };
    let rule = rest.next().map(|(_, rule)| rule);
    block(out, line, rule, Kind::TableHeader, at + 1)?;
    let (mut rows, mut end, mut full) = (1, at + 1, None);
    while let Some((i, line)) = rest.next_if(|&(_, line)| is_row(line)) {
        let place = out.place();
        let written = out.append("\n");
        let written = written.and_then(|()| block(out, line, None, Kind::TableRow, i + 1));
        if let Err(error) = written {
            // The rows above are still a table.
            out.back(place);
            full = Some(error);
            break;
        }
        rows += 1;
        end = i;
        list(rows, line);
    }
    out.doc.tables.push(Table {
        source: Source::Lines {
            first: at + 1,
            last: end + 1,
        },
        start_block,
        end_block: out.doc.blocks.len(),
        rows,
        columns,
        headers: if named {
            names.iter().map(|name| name.replace("\\|", "|")).collect()
        } else {
            vec![]
        },
        // A table without names has an empty first row.
        header_rows: if named { vec![1] } else { vec![] },
        header_table: None,
        merges: vec![],
        range: None,
        cells: listed,
        parent_cell: None,
    });
    full.map_or(Ok(end - at), Err)
}
