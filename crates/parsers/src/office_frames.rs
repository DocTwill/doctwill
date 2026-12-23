//! Tables of Word files that say nothing by their rows and columns.
//!
//! The place of a value in a table tells what it belongs to. A table of one cell is a frame around text,
//! and so is one that never has two filled cells side by side but holds paragraphs, lists, pictures or
//! other tables: authors lay out a page with it. What stands in a frame is read as if it had none, so
//! its headings are headings and its tables stand at their place. A form is no frame: the empty cells
//! that it draws beside its lines are the places for the answers.
//!
//! A small table in a cell of another one is mostly a list: the answers to a question with their boxes,
//! or names with a value each. Each line of it says all that it says. Behind the end of the table around
//! it nobody could tell what it belongs to, so its lines go into the cell.
use super::{
    drop_breaks,
    numbering::{self, CLOSE, OPEN},
};
use doctwill_core::titles::{self, Named};
use office_oxide::ir::{
    BorderLine, BorderStyle, Element, InlineContent, List, Paragraph, Table, TableBorder,
    TableCell, TextSpan, inline_to_text,
};
use std::mem::take;

/// A table with more columns than Word has is no small list.
const COLUMNS: usize = 63;

/// So many elements above a table are looked at for its title, most of them blank lines.
const NEAR: usize = 8;
/// A line between the number of a table and the table is no longer than this.
const SECOND: usize = 200;

/// Read what stands in frames as if they were not there, and small lists as lines of their cells. What a
/// title right above it calls a table is one for its author, though it be typed with blanks into one cell.
/// `drawn` says whether the tables know which lines are drawn around their cells: those of DOC files do not.
pub(super) fn open(elements: &mut Vec<Element>, drawn: bool) {
    use Element::{Endnote, Footnote, Table, TextBox};
    let holds = |e: &Element| matches!(e, Table(_) | TextBox(_) | Footnote(_) | Endnote(_));
    if !elements.iter().any(holds) {
        return;
    }
    let mut opened = Vec::with_capacity(elements.len());
    for mut element in take(elements) {
        match &mut element {
            TextBox(frame) => open(&mut frame.content, drawn),
            Footnote(note) | Endnote(note) => open(&mut note.content, drawn),
            Table(table) => {
                let one = table.rows.iter().map(|row| row.cells.len()).sum::<usize>() == 1;
                let single = one || is_single(table);
                if !one {
                    // In a column of cells an inner table of one row is a line of its cell. A longer
                    // one can stand by itself.
                    cells(table).for_each(|cell| settle(&mut cell.content, single));
                }
                let frame = one
                    || single && !is_form(table, drawn) && cells(table).any(|cell| is_long(cell));
                if frame && !(is_typed(table) && is_named(&opened)) {
                    for cell in cells(table) {
                        drop_breaks(&mut cell.content);
                        open(&mut cell.content, drawn);
                        opened.append(&mut cell.content);
                    }
                    continue;
                }
            }
            _ => {}
        }
        opened.push(element);
    }
    *elements = opened;
}

/// Whether the last line, or the one before it, is the title of a table.
fn is_named(elements: &[Element]) -> bool {
    let words = |element: &Element| match element {
        Element::Heading(heading) => Some(plain(&heading.content)),
        element => line(element).map(|line| plain(line)),
    };
    let near = elements.iter().rev().take(NEAR).filter(|e| shows(e));
    let mut lines = near.take(2).map(words);
    let table = |text: &String| titles::title(text).is_some_and(|title| title.0 == Named::Table);
    match lines.next().flatten() {
        Some(text) if table(&text) => true,
        // The number of a table can have a line of its own above the title.
        Some(text) if text.len() <= SECOND => {
            lines.next().flatten().is_some_and(|text| table(&text))
        }
        _ => false,
    }
}

/// Whether a table holds lines of text, with columns made of blanks for all one knows, and no other table.
fn is_typed(table: &Table) -> bool {
    let mut content = table
        .rows
        .iter()
        .flat_map(|row| &row.cells)
        .flat_map(|cell| &cell.content);
    content
        .clone()
        .any(|e| line(e).is_some_and(|line| has_words(line)))
        && !content.any(|e| matches!(e, Element::Table(_)))
}

fn cells(table: &mut Table) -> impl Iterator<Item = &mut TableCell> {
    table.rows.iter_mut().flat_map(|row| &mut row.cells)
}

/// Whether no two filled cells stand side by side. One that reaches down stands beside the rows below.
fn is_single(table: &Table) -> bool {
    let mut free = 0;
    table.rows.iter().enumerate().all(|(at, row)| {
        let mut filled = row.cells.iter().filter(|cell| is_filled(cell));
        let Some(cell) = filled.next() else {
            return true;
        };
        let alone = filled.next().is_none() && at >= free;
        free = at + cell.row_span.max(1) as usize;
        alone
    })
}

/// Whether most of the filled rows, and more than two, hold one line and an empty cell beside it. Where the
/// table knows its lines, they have to be drawn: nobody sees the empty cells that only keep a distance.
fn is_form(table: &Table, drawn: bool) -> bool {
    let (mut texts, mut lines) = (0, 0);
    for row in &table.rows {
        let Some(cell) = row.cells.iter().find(|cell| is_filled(cell)) else {
            continue;
        };
        let place = |cell: &TableCell| !is_filled(cell) && (!drawn || has_lines(cell, table));
        texts += 1;
        lines += usize::from(!is_long(cell) && row.cells.iter().any(place));
    }
    lines > 2 && lines * 2 > texts
}

/// Whether a line is drawn at an edge of a cell. The table draws those that the cell says nothing about.
fn has_lines(cell: &TableCell, table: &Table) -> bool {
    type Edge = fn(&TableBorder) -> &Option<BorderLine>;
    let edges: [(Edge, Edge); 4] = [
        (|b| &b.left, |b| &b.inside_v),
        (|b| &b.right, |b| &b.inside_v),
        (|b| &b.top, |b| &b.inside_h),
        (|b| &b.bottom, |b| &b.inside_h),
    ];
    edges.into_iter().any(|(own, inside)| {
        let own = cell.border.as_ref().and_then(|b| own(b).as_ref());
        let line = own.or(table.border.as_ref().and_then(|b| inside(b).as_ref()));
        line.is_some_and(|line| line.style != BorderStyle::None)
    })
}

fn is_filled(cell: &TableCell) -> bool {
    cell.content.iter().any(shows)
}

/// Whether an element shows something.
fn shows(element: &Element) -> bool {
    match element {
        Element::Paragraph(p) => has_words(&p.content),
        Element::Heading(h) => has_words(&h.content),
        Element::List(list) => shows_list(list),
        Element::Table(table) => table.rows.iter().flat_map(|row| &row.cells).any(is_filled),
        Element::TextBox(frame) => frame.content.iter().any(shows),
        Element::PageBreak | Element::ColumnBreak | Element::ThematicBreak => false,
        _ => true,
    }
}

fn shows_list(list: &List) -> bool {
    let mut items = list.items.iter();
    items.any(|item| item.content.iter().any(shows) || item.nested.as_ref().is_some_and(shows_list))
}

fn has_words(content: &[InlineContent]) -> bool {
    let blank = |c: char| c.is_whitespace() || matches!(c, OPEN | CLOSE);
    content.iter().any(|item| match item {
        InlineContent::Text(span) => !span.text.chars().all(blank),
        InlineContent::LineBreak | InlineContent::CommentStart(_) => false,
        _ => true,
    })
}

/// Whether a cell holds more than a line: several paragraphs, a heading, a list, a picture or a table.
fn is_long(cell: &TableCell) -> bool {
    let mut filled = cell.content.iter().filter(|element| shows(element));
    filled.next().is_some_and(|element| line(element).is_none()) || filled.next().is_some()
}

/// The text of a paragraph, also of one that has a number.
fn line(element: &Element) -> Option<&Vec<InlineContent>> {
    match element {
        Element::Paragraph(p) => Some(&p.content),
        Element::List(list) => match list.items.as_slice() {
            [item] if item.nested.is_none() => match item.content.as_slice() {
                [Element::Paragraph(p)] => {
                    let label = |item: &InlineContent| matches!(item, InlineContent::Text(span) if span.text.starts_with(OPEN));
                    p.content.first().is_some_and(label).then_some(&p.content)
                }
                _ => None,
            },
            _ => None,
        },
        _ => None,
    }
}

/// Put the lines of the lists that stand as tables in a cell into the cell. With `rows` only those of
/// tables with one row: the tables around this cell are frames too, so a longer list can stand by itself.
fn settle(content: &mut Vec<Element>, rows: bool) {
    if !content.iter().any(|e| matches!(e, Element::Table(_))) {
        return;
    }
    let mut settled = Vec::with_capacity(content.len());
    for mut element in take(content) {
        if let Element::Table(table) = &mut element {
            let inner = rows && is_single(table);
            cells(table).for_each(|cell| settle(&mut cell.content, inner));
            let filled = |row: &&office_oxide::ir::TableRow| row.cells.iter().any(is_filled);
            if (!rows || table.rows.iter().filter(filled).count() < 2) && is_list(table) {
                for row in &mut table.rows {
                    lines(&mut row.cells, &mut settled);
                }
                continue;
            }
        }
        settled.push(element);
    }
    *content = settled;
}

/// Whether each row of a table says by itself what it is: no more than one row has several filled cells,
/// or all have a name and a value, or each is an entry behind its mark and no row of amounts.
fn is_list(table: &Table) -> bool {
    let (mut several, mut places) = (0, Vec::new());
    let (mut marked, mut tall) = (true, false);
    let mut taken: Vec<usize> = Vec::new();
    for (at, row) in table.rows.iter().enumerate() {
        let (mut column, mut filled) = (0, Vec::new());
        for cell in &row.cells {
            while taken.get(column).is_some_and(|&end| end > at) {
                column += 1;
            }
            let end = column + cell.col_span.max(1) as usize;
            if end > COLUMNS {
                return false;
            }
            if is_filled(cell) {
                filled.push((column, cell));
                tall |= cell.row_span > 1;
            }
            if cell.row_span > 1 {
                taken.resize(taken.len().max(end), 0);
                taken[column..end].fill(at + cell.row_span as usize);
            }
            column = end;
        }
        if let [(_, first), rest @ ..] = filled.as_slice() {
            let amounts = rest.iter().filter(|(_, cell)| is_amount(&text(cell)));
            marked &= is_mark(&text(first)) && amounts.count() < 2;
        }
        if filled.len() > 1 {
            several += 1;
            for (column, _) in filled {
                if places.len() < 3 && !places.contains(&column) {
                    places.push(column);
                }
            }
        }
    }
    several == 0 || !tall && (several == 1 || places.len() < 3 || marked)
}

/// The text of a cell with a single line, with its number.
fn text(cell: &TableCell) -> String {
    let mut filled = cell.content.iter().filter(|element| shows(element));
    match (filled.next().and_then(line), filled.next()) {
        (Some(line), None) => plain(line),
        _ => String::new(),
    }
}

fn plain(line: &[InlineContent]) -> String {
    numbering::shown(&inline_to_text(line)).trim().to_owned()
}

/// Whether a text is nothing but the mark of an entry: `a.`, `(iv)`, `3)`, a bullet, or a box to tick
/// with the code of the answer behind it, `☐ 3`. A number alone can be a value.
pub(crate) fn is_mark(text: &str) -> bool {
    let sign = |c: char| {
        matches!(c, '•' | '‣' | '⁃' | '∙' | '·' | '\u{25a0}'..='\u{27bf}' | '\u{2b00}'..='\u{2bff}'
            | '\u{e000}'..='\u{f8ff}' | '\u{1f300}'..='\u{1faff}')
    };
    let rest = text.trim_start_matches(sign);
    let signed = rest.len() < text.len();
    let rest = rest.trim();
    if rest.is_empty() || matches!(rest, "-" | "–" | "—" | "*") {
        return !text.is_empty();
    }
    let rest = if signed {
        rest.trim_start_matches('-')
    } else {
        rest
    };
    let core = rest.trim_matches(['(', ')', '[', ']', '.', ':', '、', '（', '）', '．']);
    let digits =
        |part: &str| part.len() < 4 && !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    let roman = |part: &str| part.len() < 6 && part.bytes().all(|b| b"ivxIVX".contains(&b));
    let mut letters = core.chars();
    let letter = letters.next().is_some_and(char::is_alphabetic) && letters.next().is_none();
    (signed || core.len() < rest.len())
        && !core.is_empty()
        && (letter || roman(core) || core.split('.').all(digits))
}

/// Whether a text is an amount, a date or a time.
pub(crate) fn is_amount(text: &str) -> bool {
    text.contains(|c: char| c.is_ascii_digit()) && !text.contains(char::is_alphabetic)
}

/// The cells of a row in one line, with tabs between them. What does not fit into a line stands below it, and
/// where a cell before the last one has more than a line, one cell stands below the other.
fn lines(row: &mut [TableCell], out: &mut Vec<Element>) {
    let mut cells: Vec<Vec<Element>> = Vec::with_capacity(row.len());
    for cell in row {
        let mut content = take(&mut cell.content);
        content.retain(shows);
        if !content.is_empty() {
            cells.push(content);
        }
    }
    let whole = |cell: &Vec<Element>| {
        let broken = |item: &InlineContent| match item {
            InlineContent::Text(span) => span.text.contains('\n'),
            item => matches!(item, InlineContent::LineBreak),
        };
        matches!(cell.as_slice(), [element] if line(element).is_some_and(|line| !line.iter().any(broken)))
    };
    let joined = cells.split_last().is_some_and(|(last, before)| {
        !before.is_empty() && before.iter().all(whole) && line(&last[0]).is_some()
    });
    if joined {
        let mut content = Vec::new();
        for cell in &mut cells {
            if !content.is_empty() {
                content.push(InlineContent::Text(TextSpan::plain("\t")));
            }
            content.extend(line(&cell.remove(0)).into_iter().flatten().cloned());
        }
        out.push(Element::Paragraph(Paragraph {
            content,
            ..Default::default()
        }));
    }
    out.extend(cells.into_iter().flatten());
}
