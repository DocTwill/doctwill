//! Tables that a reading of a page has only in part, or not at all.
//!
//! In a statement of accounts, dotted leaders tie the label of a row to its values. A page has two
//! readings, its first view and the one composed of what was painted together, and only one of them
//! is kept. A table of values that this one shows as lines of text, and the other one as a table,
//! goes to the place of these lines.
use super::{
    columns::enumerator,
    compose::{Body, Part, displayed, ends_sentence},
    merged::{cells, fields, rule},
    paint::{Cell, Piece, Row, cell_text},
};
use doctwill_core::{Merge, Shown, is_currency};
use doctwill_pdf::{
    geometry::Rect, pipeline::converters::written, reads_from_right, structure::TableShape,
};
use std::collections::{HashMap, HashSet};
use std::ops::Range;

/// Dots, points or strokes in a row from here on are a leader.
const LEADERS: [&str; 4] = ["....", ". . .", "……", "____"];
/// Dots from here on are a leader in a field of its own, and not the sign of a value that is missing.
const LONG: usize = 8;
/// Letters of a field from which on its row can be a line of a text.
const PROSE: usize = 60;
/// How much larger than those of the values the letters of a title are.
const LARGE: f32 = 1.75;
/// How often a table is looked for in a reading: lines that begin like it.
const MAX_PLACES: usize = 32;

/// Whether dots or strokes lead from one field to the next one.
pub(super) fn leads(c: &Cell) -> bool {
    let bits = c.lines.iter().flat_map(|l| &l.bits);
    bits.into_iter()
        .any(|b| LEADERS.iter().any(|dots| b.text.contains(dots)))
}

/// Whether a field holds a value: a number, a day or a dash, a figure with its unit or currency as
/// in "7,50 EUR", or figures with a few letters as in "0.7 (n = 12)". A word before the figures, as in
/// "Phone 081 810 15 64", makes a label of them.
pub(super) fn value(text: &str) -> bool {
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
        || entry(text)
        || text.len() <= 40 && (measured || few && (letters(first) <= 1 || code(first)))
}

/// Whether a field is the amount of a credit or a debit, whose sign touches it: "108,613.14CR".
fn entry(text: &str) -> bool {
    let mut signs = ["CR", "DR", "Cr", "Dr"].iter();
    let amount = signs.find_map(|sign| text.strip_suffix(sign));
    amount.is_some_and(|a| a.ends_with(|c: char| c.is_ascii_digit()) && Shown::of(a) != Shown::Text)
}

/// Whether a field can name a row or a column: words, a code, a year or a day, also with the sign of a
/// note as in "2018 (3)".
pub(super) fn label(text: &str) -> bool {
    let period = |text: &str| matches!(Shown::of(text), Shown::Year | Shown::Date);
    match Shown::of(text) {
        Shown::Text if entry(text) => false,
        Shown::Text => text.contains(char::is_alphabetic) || unsigned(text).is_some_and(period),
        _ => period(text),
    }
}

/// A text without the sign of a note behind it.
fn unsigned(text: &str) -> Option<&str> {
    let (text, sign) = text.strip_suffix(')')?.rsplit_once('(')?;
    (sign.len() <= 2).then(|| text.trim_end())
}

/// Whether the leader of a row ties its label to values. At least two fields stand behind it, and
/// one of them is a value. An entry in a list of contents has one number behind its leader, and two
/// entries side by side have two leaders.
pub(super) fn accounts(r: &Row) -> bool {
    let Some(at) = r.cells.iter().position(leads) else {
        return false;
    };
    let behind = &r.cells[at + 1..];
    behind.len() >= 2 && !behind.iter().any(leads) && behind.iter().any(|c| value(&cell_text(c)))
}

/// The bit and the byte in it where the words behind the last leader of a line begin.
fn behind(line: &Piece) -> Option<(usize, usize)> {
    let (mut dots, mut at) = (0, None);
    for (n, bit) in line.bits.iter().enumerate() {
        for (byte, c) in bit.text.char_indices() {
            match c {
                '.' | '_' => dots += 1,
                '…' => dots += 3,
                _ if c.is_whitespace() => (),
                _ => {
                    if dots > 3 {
                        at = Some((n, byte));
                    }
                    dots = 0;
                }
            }
        }
    }
    // Nothing stands behind the last one.
    at.filter(|_| dots <= 3)
}

/// Where the words of a line end that has dots behind them.
fn end(line: &Piece) -> Option<f32> {
    let dots = |c: char| c.is_whitespace() || matches!(c, '.' | '_' | '…');
    let last = line.bits.iter().rposition(|b| !b.text.chars().all(dots))?;
    let bit = &line.bits[last];
    let words = bit.text.trim_end_matches(dots).len();
    if words == bit.text.len() {
        return Some(bit.x1);
    }
    Some(line.parted(last, words)?.0.x1)
}

/// Some writers paint a whole financial row in one text run. A leader and
/// one number can be a contents entry. Two or more separate amounts that
/// recur on aligned rows establish the fields.
pub(super) fn leaders<'a>(pieces: Vec<Piece<'a>>) -> Vec<Piece<'a>> {
    let split = |p: &Piece<'a>| {
        if !p.level() {
            return None;
        }
        let leader = p.bits.iter().enumerate().find_map(|(i, b)| {
            let start = LEADERS.iter().filter_map(|dots| b.text.find(dots)).min()?;
            Some((i, start))
        })?;
        // Bound per-word allocations on long runs of repeated punctuation.
        if p.bits.iter().map(|b| b.text.len()).sum::<usize>() > 4096 {
            return None;
        }
        let (bit, byte) = behind(p)?;
        if leader >= (bit, byte) {
            return None;
        }
        let (label, rest) = p.parted(bit, byte)?;
        // Remove only a leader. A period before it may be part of the label.
        let (label, dots) = label.parted(leader.0, leader.1)?;
        if !dots
            .text()
            .chars()
            .all(|c| c.is_whitespace() || matches!(c, '.' | '_' | '…'))
        {
            return None;
        }
        let text = label.text();
        if !text.contains(char::is_alphabetic) || Shown::of(&rest.text()) != Shown::Text {
            return None;
        }
        let amounts = rest.words()?;
        if !(2..=32).contains(&amounts.len())
            || amounts
                .iter()
                .any(|a| Shown::of(&a.text()) != Shown::Number)
        {
            return None;
        }
        let mut row = vec![label];
        row.extend(amounts);
        Some(row)
    };
    let found: Vec<_> = pieces
        .iter()
        .enumerate()
        .filter_map(|(i, p)| Some((i, split(p)?)))
        .collect();
    if found.len() < 2 {
        return pieces;
    }
    let mut take = vec![false; found.len()];
    let mut any = false;
    for (i, pair) in found.windows(2).enumerate() {
        let (a, b) = (&pair[0].1, &pair[1].1);
        let em = a[0].em.min(b[0].em);
        let near = (0.65 * em..5. * em).contains(&(a[0].y - b[0].y));
        let aligned = |(a, b): (&Piece, &Piece)| {
            (a.x0 - b.x0).abs() < 0.45 * em || (a.x1 - b.x1).abs() < 0.45 * em
        };
        // After a shared first edge, columns can drift by the extra
        // digit or two of an amount in front of them.
        let same = |(a, b): (&Piece, &Piece)| {
            let overlap = a.x1.min(b.x1) - a.x0.max(b.x0);
            aligned((a, b)) || overlap > 0.5 * (a.x1 - a.x0).min(b.x1 - b.x0)
        };
        if near
            && a.len() == b.len()
            && a[..2].iter().zip(b).all(aligned)
            && a[2..].iter().zip(&b[2..]).all(same)
        {
            take[i] = true;
            take[i + 1] = true;
            any = true;
        }
    }
    if !any {
        return pieces;
    }
    let mut rows = found
        .into_iter()
        .zip(take)
        .filter_map(|(item, keep)| keep.then_some(item))
        .peekable();
    let mut result = Vec::with_capacity(pieces.len());
    for (i, p) in pieces.into_iter().enumerate() {
        match rows.next_if(|(at, _)| *at == i) {
            Some((_, fields)) => result.extend(fields),
            None => result.push(p),
        }
    }
    result
}

/// Makes the label, with its dots, and the values of a row fields of their own: a leader that is a
/// field joins the label before it, and a value painted with the dots leaves them. The label then
/// ends with its words, so that dots which run up to the values leave room between the columns. A
/// row with one number behind its dots stays as it is, for this can be an entry in a list of contents.
pub(super) fn cut(row: &mut Row) {
    let Some(mut at) = row.cells.iter().position(leads) else {
        return;
    };
    let after = &row.cells[at + 1..];
    if after.is_empty() || after.iter().any(leads) {
        return;
    }
    let parted = row.cells[at].lines.last().and_then(|line| {
        let (bit, byte) = behind(line)?;
        line.parted(bit, byte)
    });
    let signs = |text: &str| !text.contains(char::is_alphanumeric);
    let parted = parted.filter(|(_, first)| value(&first.text()) || signs(&first.text()));
    let first = parted
        .as_ref()
        .is_some_and(|(_, first)| value(&first.text()));
    let values = first || after.iter().any(|c| value(&cell_text(c)));
    if !values || usize::from(first) + after.len() < 2 {
        return;
    }
    if let Some((label, first)) = parted {
        let lines = &mut row.cells[at].lines;
        lines.pop();
        lines.push(label);
        row.cells.insert(at + 1, Cell::of(vec![first]));
    }
    let dots = |c: &Cell| {
        let text = c
            .lines
            .iter()
            .flat_map(|l| &l.bits)
            .flat_map(|b| b.text.chars());
        let mut ink = text.filter(|c| !c.is_whitespace());
        c.length() >= LONG && ink.all(|c| matches!(c, '.' | '_' | '…'))
    };
    if at > 0 && dots(&row.cells[at]) {
        let leader = row.cells.remove(at);
        at -= 1;
        if let Some(line) = row.cells[at].lines.last_mut() {
            let bits = leader.lines.into_iter().flat_map(|l| l.bits);
            line.bits.extend(bits);
        }
    }
    let mut lines = std::mem::take(&mut row.cells[at].lines);
    if let Some(line) = lines.last_mut()
        && let Some(end) = end(line)
    {
        line.x1 = end;
    }
    row.cells[at] = Cell::of(lines);
}

/// Whether half of the fields behind the first one of a row are values, and at least one is. The
/// sign before an item of a list is no field, so that a date in each item makes no values of them.
pub(super) fn figures<T: AsRef<str>>(row: impl Iterator<Item = T>) -> bool {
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
    let values = || rows.iter().zip(&filled).filter(|(_, filled)| **filled);
    let em = |r: &Row| r.cells.iter().map(Cell::em).fold(f32::MAX, f32::min);
    let mut sizes: Vec<f32> = values().map(|(r, _)| em(r)).collect();
    sizes.sort_by(f32::total_cmp);
    let size = sizes.get(sizes.len() / 2).copied().unwrap_or(f32::MAX);
    // A title with all of its fields in much larger letters is no head, also with a number in it. The
    // letters of a scan can be of any size, but a head has more fields.
    let title = |r: &Row| r.cells.len() < 3 && em(r) > LARGE * size;
    let (Some(first), Some(last), true) = (
        (rows.iter().zip(&filled)).position(|(r, filled)| *filled && !title(r)),
        filled.iter().rposition(|f| *f),
        holds(&texts),
    ) else {
        return 0..rows.len();
    };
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
    // colon that stands right before this column. Dots stand between a label and its values. The first
    // words of a paragraph can stand apart from the others, which then go on over the values.
    let long = |c: &Cell| c.length() > PROSE && !leads(c);
    let before = |c: &Cell| c.x0 - left < edge - c.x0;
    let words = |l: &Piece| {
        let count = |kind: fn(char) -> bool| {
            let letters = l.bits.iter().flat_map(|b| b.text.chars());
            letters.filter(|c| kind(*c)).count()
        };
        count(|_| true) > PROSE && count(char::is_alphabetic) > count(char::is_numeric)
    };
    let prose = |r: &Row| match &r.cells[..] {
        [text] => long(text) && text.x0 < edge,
        [first, text] if long(text) => {
            let sign = before(first) && enumerator(&cell_text(first));
            let near = text.x0 - first.x1 < 2. * em(r);
            sign || near && text.lines.iter().any(words) && text.x0 < edge && text.x1 > edge
        }
        _ => false,
    };
    let over = |r: &Row| r.cells.last().is_some_and(|c| c.x1 > edge);
    // The sentence before the table ends there: its last line goes on in small letters.
    let tail = |r: &Row| match &r.cells[..] {
        [text] if text.x0 < left + em(r) => {
            let words = cell_text(text);
            let first = words.chars().find(|c| c.is_alphanumeric());
            first.is_some_and(char::is_lowercase) && ends_sentence(&words)
        }
        _ => false,
    };
    // Lines of text over the columns, one for every third row of values or more, tell about the
    // entries, as in a list of prices. Then those at the ends do too.
    let told = |r: &&Row| prose(r) && over(r);
    if rows[first..=last].iter().filter(told).count() * 3 >= values().count() {
        return 0..rows.len();
    }
    // The last line of a paragraph can be short. It stands nearer to the others than to the names.
    let rest = |n: usize| {
        let far = |n: usize| rows[n].low() - rows[n + 1].low();
        n > 0 && rows[n].cells.len() == 1 && far(n - 1) < 0.8 * far(n)
    };
    let (mut from, mut head) = (0, false);
    for (n, row) in rows[..first].iter().enumerate() {
        if !head && (title(row) || tail(row) || from == n && rest(n))
            || prose(row) && (!head || over(row))
        {
            (from, head) = (n + 1, false);
        } else {
            head |= row.cells.len() > 1 && over(row);
        }
    }
    // A note below the values can be short. Its sign stands in the column of the labels, which has no
    // signs like it.
    let signs = |r: &Row| enumerator(&cell_text(&r.cells[0]));
    let listed = || values().filter(|(r, _)| signs(r)).count() * 2 > values().count();
    let note = |r: &Row| r.cells.len() == 2 && r.cells[1].x0 < edge && signs(r) && !listed();
    // So is a sentence: the second line of a label begins with a small letter and has no full stop.
    let sentence = |r: &Row| {
        let [text] = &r.cells[..] else {
            return false;
        };
        let words = cell_text(text);
        let first = words.chars().find(|c| c.is_alphanumeric());
        first.is_some_and(char::is_uppercase)
            && words.split_whitespace().nth(4).is_some()
            && words.trim_end().ends_with(['.', '。'])
    };
    let end = (rows[last + 1..].iter()).position(|r| prose(r) || note(r) || sentence(r));
    from..end.map_or(rows.len(), |n| last + 1 + n)
}

/// Whether the only values of a table are whole numbers that never fall from a row to the next one,
/// as those of pages, of formulas and of items do.
pub(super) fn counts(rows: &[Vec<String>]) -> bool {
    let mut last = 0;
    // The number of an entry, as in "2.1:", can stand in a field of its own before the title.
    let entry = |f: &String| {
        let own = f.trim_end_matches(['.', ')', ':']);
        let figures = |c: char| c.is_ascii_digit() || c == '.';
        own.len() < f.len() && !own.is_empty() && own.chars().all(figures)
    };
    rows.iter().all(|row| {
        let own = |f: &&String| !f.is_empty() && value(f) && !entry(f);
        let mut values = row.iter().skip(1).filter(own);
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

/// Whether some rows hold values, as a table of them does.
pub(super) fn values(rows: &[Row]) -> bool {
    let texts = |r: &Row| r.cells.iter().map(cell_text).collect();
    holds(&rows.iter().map(texts).collect::<Vec<_>>())
}

/// The tables of values in a view.
fn shown(view: &str) -> Vec<Vec<Vec<String>>> {
    // A formula can begin with a bar too.
    let tables = view.split("\n\n").map(str::trim);
    let tables = tables.filter(|t| t.starts_with('|') && t.contains("---"));
    let row = |row: Vec<String>| row.iter().map(|f| plain(f)).collect();
    tables
        .map(|t| fields(t).into_iter().map(row).collect::<Vec<_>>())
        .filter(|rows| holds(rows))
        .collect()
}

/// A field of a view as plain text, without the stars around bold and slanted words. A star that
/// the page prints has no other one, or stands behind a letter or a figure.
fn plain(field: &str) -> String {
    let mut marks: Vec<Range<usize>> = Vec::new();
    let mut open: Option<Range<usize>> = None;
    let mut at = 0;
    while let Some(n) = field[at..].find('*') {
        let from = at + n;
        at = from + field[from..].bytes().take_while(|b| *b == b'*').count();
        let before = field[..from].chars().next_back();
        let blank = |c: Option<char>| c.is_none_or(char::is_whitespace);
        match open.take_if(|open| open.len() <= at - from && !blank(before)) {
            Some(open) => marks.extend([open.clone(), at - open.len()..at]),
            None if open.is_none()
                && at - from <= 3
                && !before.is_some_and(char::is_alphanumeric)
                && !blank(field[at..].chars().next()) =>
            {
                open = Some(from..at);
            }
            None => (),
        }
    }
    let mut out = String::with_capacity(field.len());
    let mut at = 0;
    for mark in marks {
        out.push_str(&field[at..mark.start]);
        at = mark.end;
    }
    out.push_str(&field[at..]);
    out.replace("\\\\", "\\")
}

/// The words of a text as it is displayed: runs of letters and digits.
pub(super) fn words(text: &str) -> Vec<String> {
    let shown = displayed(text);
    let words = shown.split(|c: char| !c.is_alphanumeric());
    words
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// The words of a table, row by row.
fn words_of(table: &[Vec<String>]) -> Vec<String> {
    table.iter().flatten().flat_map(|f| words(f)).collect()
}

/// A line of a view, or a part of a page.
struct Line<'a> {
    text: &'a str,
    words: Vec<String>,
    kind: Kind,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Text,
    /// A row of a table that a better one can replace.
    Row,
    /// Its place is taken: by a table that stays, or by code.
    Taken,
}

/// The lines of a page in one of its readings, and which of them begin with a word.
struct Reading<'a> {
    lines: Vec<Line<'a>>,
    begin: HashMap<String, Vec<usize>>,
    /// How many words stand down to the end of each line.
    ends: Vec<usize>,
    /// Whether the page is read from the right. A table can begin at the left there and its lines at
    /// the right, so that the first word of the table is not the first one of its lines.
    from_right: bool,
}

impl<'a> Reading<'a> {
    fn of(lines: Vec<Line<'a>>) -> Self {
        let mut begin: HashMap<String, Vec<usize>> = HashMap::new();
        for (n, line) in lines.iter().enumerate() {
            if let Some(word) = line.words.first() {
                begin.entry(word.clone()).or_default().push(n);
            }
        }
        let ends = lines.iter().scan(0, |sum, line| {
            *sum += line.words.len();
            Some(*sum)
        });
        Self {
            ends: ends.collect(),
            from_right: reads_from_right(lines.iter().map(|line| line.text)),
            lines,
            begin,
        }
    }

    /// Which words of the page are those of a table, in any order, but all together.
    fn window(&self, table: &[String]) -> Option<Range<usize>> {
        if table.is_empty() {
            return None;
        }
        let mut need: HashMap<&str, i32> = HashMap::new();
        for word in table {
            *need.entry(word).or_default() += 1;
        }
        let words = self.lines.iter().flat_map(|line| &line.words);
        let page: Vec<&str> = words.map(String::as_str).collect();
        // How many words the last ones of the page have that the table has not, or not so often.
        let mut other = 0;
        let mut found: Option<(usize, Range<usize>)> = None;
        for (n, word) in page.iter().enumerate() {
            let need_more = need.entry(word).or_default();
            *need_more -= 1;
            other += usize::from(*need_more < 0);
            if let Some(first) = n.checked_sub(table.len()) {
                let need_more = need.entry(page[first]).or_default();
                *need_more += 1;
                other -= usize::from(*need_more <= 0);
            }
            if other > 0 || n + 1 < table.len() {
                continue;
            }
            // The first word can be one before the table and the last one of it, or the other way round.
            let window = n + 1 - table.len()..n + 1;
            let ends = [window.start, window.end].map(|at| usize::from(self.place(at).1 == 0));
            let score = 2 * ends[0] + ends[1];
            if found.as_ref().is_none_or(|(best, _)| score > *best) {
                found = Some((score, window));
            }
        }
        found.map(|(_, window)| window)
    }

    /// The line of a word of the page, and how many words stand before it there.
    fn place(&self, word: usize) -> (usize, usize) {
        let line = self.ends.partition_point(|end| *end <= word);
        let before = line.checked_sub(1).map_or(0, |last| self.ends[last]);
        (line, word - before)
    }

    /// The lines that hold the words of a table, all of them and no others.
    fn find(&self, table: &[Vec<String>]) -> Option<Range<usize>> {
        let all = words_of(table);
        if self.from_right {
            let window = self.window(&all)?;
            let ((from, before), (last, _)) =
                (self.place(window.start), self.place(window.end - 1));
            // A table has no links, and those of its lines would be lost.
            let linked = || (self.lines[from..=last].iter()).any(|line| line.text.contains("]("));
            let whole = before == 0 && self.ends[last] == window.end && !linked();
            return whole.then_some(from..last + 1);
        }
        let places = self.begin.get(all.first()?)?;
        places.iter().take(MAX_PLACES).find_map(|&from| {
            let mut left: HashMap<&str, usize> = HashMap::new();
            for word in &all {
                *left.entry(word).or_default() += 1;
            }
            let mut count = all.len();
            for (n, line) in self.lines.iter().enumerate().skip(from) {
                for word in &line.words {
                    let left = left.get_mut(word.as_str()).filter(|n| **n > 0)?;
                    *left -= 1;
                    count -= 1;
                }
                if count == 0 {
                    return Some(from..n + 1);
                }
            }
            None
        })
    }

    /// The lines for each of some tables, from the top of the page. There are none if other words stand
    /// between its own, or if the reading has these lines as a table that is no worse. Tables that
    /// follow each other can take the place of one. `covers` says which tables have fields that cover
    /// several places and that no line can show so.
    fn take(
        &self,
        tables: &[&[Vec<String>]],
        covers: impl Fn(usize) -> bool,
    ) -> Vec<(Range<usize>, usize)> {
        let places = tables.iter().enumerate();
        let places = places.filter_map(|(n, table)| Some((self.find(table)?, n)));
        let mut places: Vec<(Range<usize>, usize)> = places.collect();
        places.sort_by_key(|(range, n)| (range.start, *n));
        places.dedup_by(|next, last| next.0.start < last.0.end);
        let row = |n: usize| self.lines.get(n).is_some_and(|l| l.kind == Kind::Row);
        let cut = |n: usize| n.checked_sub(1).is_some_and(row) && row(n);
        let mut out = Vec::new();
        for run in places.chunk_by(|(a, _), (b, _)| a.end == b.start && cut(a.end)) {
            let (from, to) = (run[0].0.start, run[run.len() - 1].0.end);
            let own = &self.lines[from..to];
            let has = |kind: Kind| own.iter().any(|l| l.kind == kind);
            let new: Vec<_> = run.iter().map(|(_, n)| tables[*n]).collect();
            let covers = run.len() == 1 && covers(run[0].1);
            let stays = || cut(from) || cut(to) || !improve(own, &new, covers);
            if !(has(Kind::Taken) || has(Kind::Row) && stays()) {
                out.extend_from_slice(run);
            }
        }
        out
    }
}

/// Whether some tables are better than the one that some lines show with the same words. More values
/// stand in a field of their own there. Or they have as many, and it is one table with fields that cover
/// several places, which no line can show, or lines of text are rows of several fields there, or they
/// are several tables with names of their own.
fn improve(lines: &[Line], tables: &[&[Vec<String>]], covers: bool) -> bool {
    let filled = |f: &&String| !f.trim().is_empty();
    let values = |rows: &[Vec<String>]| {
        let fields = rows.iter().flatten().filter(filled);
        fields.filter(|f| value(&plain(f))).count()
    };
    let named = |table: &&[Vec<String>]| {
        let mut names = table
            .iter()
            .take(1)
            .flatten()
            .skip(1)
            .filter(filled)
            .peekable();
        names.peek().is_some() && names.all(|f| label(f))
    };
    let rows = lines.iter().filter(|l| l.kind == Kind::Row);
    let rows = rows.filter(|l| !rule(l.text)).map(|l| cells(l.text));
    let rows: Vec<Vec<String>> = rows.collect();
    let new: usize = tables.iter().map(|rows| values(rows)).sum();
    let old = values(&rows);
    if new != old {
        return new > old;
    }
    let all = |rows: &[Vec<String>]| rows.iter().flatten().filter(filled).count();
    if covers && tables.iter().all(|table| all(table) >= all(&rows)) {
        return true;
    }
    // Lines above the rows are more than titles there, and those below are rows for the most part and
    // not a sum or a heading of the text.
    let first = lines.iter().position(|l| l.kind == Kind::Row).unwrap_or(0);
    let last = lines.iter().rposition(|l| l.kind == Kind::Row).unwrap_or(0);
    let texts = |lines: &[Line]| {
        let texts = lines.iter().filter(|l| l.kind == Kind::Text);
        texts.filter(|l| !l.words.is_empty()).count()
    };
    let (above, below) = (texts(&lines[..first]), texts(&lines[last..]));
    let fields = |row: &Vec<String>| row.iter().filter(filled).count();
    let title = |row: &&Vec<String>| fields(row) == 1 && !row[0].trim().is_empty();
    let titles = (tables.first()).map_or(0, |t| t.iter().take_while(title).count());
    let ends = tables.last().into_iter().flat_map(|t| t.iter().rev());
    let ends = ends.take(below).filter(|row| fields(row) > 1).count();
    above > titles
        || texts(&lines[first..last]) > 0
        || ends * 2 > below
        || tables.len() > 1 && tables.iter().all(named)
}

/// A table in the lines of a view.
pub(super) fn pipes(rows: &[Vec<String>]) -> String {
    let mut out = String::new();
    for (n, row) in rows.iter().enumerate() {
        for field in row {
            out.push_str("| ");
            for (n, word) in field.split_whitespace().enumerate() {
                out.push_str(if n > 0 { " " } else { "" });
                out.push_str(&word.replace('|', "\\|"));
            }
            out.push(' ');
        }
        out.push_str("|\n");
        if n == 0 {
            out.push_str(&"|---".repeat(row.len()));
            out.push_str("|\n");
        }
    }
    out.truncate(out.trim_end().len());
    out
}

/// Puts the tables of values that only a view has in the place of the parts that hold their words.
pub(super) fn add(parts: Vec<Part>, view: &str) -> Vec<Part> {
    let tables = shown(view);
    if tables.is_empty() {
        return parts;
    }
    let line = |p: &Part| match &p.body {
        Body::Text(text) | Body::Heading(text, _) => (words(text), false),
        Body::Table(rows, _) => (rows.iter().flatten().flat_map(|f| words(f)).collect(), true),
        Body::Region(_) => (Vec::new(), true),
    };
    let lines = (parts.iter().map(line)).map(|(words, taken)| Line {
        text: "",
        words,
        kind: if taken { Kind::Taken } else { Kind::Text },
    });
    let reading = Reading::of(lines.collect());
    let rows: Vec<_> = tables.iter().map(Vec::as_slice).collect();
    // A view can have contents as a table. Here they are lines, one for each entry.
    let entry = |p: &&Part| matches!(&p.body, Body::Text(text) if written(text));
    let contents = |own: &Range<usize>| {
        let own = &parts[own.clone()];
        own.iter().filter(entry).count() * 2 > own.len()
    };
    let mut found = reading.take(&rows, |_| false);
    found.retain(|(range, _)| !contents(range));
    let mut found = found.into_iter().peekable();
    let mut out: Vec<Part> = Vec::with_capacity(parts.len());
    for (n, part) in parts.into_iter().enumerate() {
        let Some((range, _)) = found.peek().filter(|(range, _)| range.contains(&n)) else {
            out.push(part);
            continue;
        };
        let (first, last) = (range.start == n, range.end == n + 1);
        if first {
            out.push(Part {
                rect: part.rect,
                body: Body::Table(Vec::new(), Vec::new()),
            });
        }
        let table = out.last_mut().unwrap();
        table.rect = around(table.rect, part.rect);
        if last {
            let (_, n) = found.next().unwrap();
            table.body = Body::Table(tables[n].clone(), Vec::new());
        }
    }
    out
}

fn around(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    let right = (a.x + a.width).max(b.x + b.width);
    let top = (a.y + a.height).max(b.y + b.height);
    Rect::new(x, y, right - x, top - y)
}

/// Whether two rows of a table, each of them one text over all columns, are a paragraph in some lines:
/// the words of a line go on from the end of the first text to the beginning of the second one.
fn torn(rows: &[Vec<String>], merges: &[Merge], lines: &[Line]) -> bool {
    let columns = rows.first().map_or(0, Vec::len);
    let over = merges.iter().filter(|m| m.colspan == columns);
    let text = |m: &Merge| Some((m.row, words(rows.get(m.row.checked_sub(1)?)?.first()?)));
    let texts: HashMap<usize, Vec<String>> = over.filter_map(text).collect();
    let seam = |(row, a): (&usize, &'_ Vec<String>)| {
        let b = texts.get(&(row + 1))?;
        Some([a.iter().rev().nth(1)?, a.last()?, b.first()?, b.get(1)?].map(String::clone))
    };
    let seams: HashSet<[String; 4]> = texts.iter().filter_map(seam).collect();
    let texts = lines.iter().filter(|l| l.kind == Kind::Text);
    let mut runs = texts.flat_map(|l| l.words.windows(4));
    !seams.is_empty() && runs.any(|w| seams.contains(w))
}

/// A key below the contents may have only words. Require an intact
/// rectangle of short fields, including a label in each row. Two
/// columns alone can be ordinary prose on a page with the same tags.
fn descriptions(rows: &[Vec<String>]) -> bool {
    let columns = rows.first().map_or(0, Vec::len);
    let word = |text: &String| {
        text.contains(char::is_alphabetic)
            && !text.contains(char::is_numeric)
            && text.split_whitespace().nth(6).is_none()
    };
    rows.len() >= 2
        && columns >= 3
        && rows.iter().all(|row| {
            row.len() == columns
                && row.iter().all(word)
                && row.iter().any(|text| text.contains([':', '：']))
        })
}

/// The tag text has run the last field of a row and the first field
/// of the next one together. Whole lines in their own tags stay put.
fn run_on(rows: &[Vec<String>], lines: &[Line]) -> bool {
    let mut seams = HashSet::new();
    for pair in rows.windows(2) {
        if let (Some(last), Some(first)) = (pair[0].last(), pair[1].first())
            && let (Some(a), Some(b)) = (words(last).pop(), words(first).into_iter().next())
        {
            seams.insert([a, b]);
        }
    }
    lines
        .iter()
        .filter(|l| l.kind == Kind::Text)
        .any(|line| line.words.windows(2).any(|w| seams.contains(w)))
}

/// A view with tables of values in the place of the lines that hold their words, or of a worse table
/// with these words, and the shapes of these tables. A heading that the page is `tagged` with is no row,
/// and a paragraph is not two of them.
pub(super) fn place(
    view: &str,
    tables: &[Part],
    tagged: bool,
) -> Option<(String, Vec<TableShape>)> {
    let contents = std::cell::OnceCell::new();
    let tables = tables.iter().filter_map(|table| match &table.body {
        Body::Table(rows, merges)
            if holds(rows)
                || tagged
                    && merges.is_empty()
                    && descriptions(rows)
                    && *contents.get_or_init(|| super::contents::shown(view)) =>
        {
            Some((&rows[..], &merges[..]))
        }
        _ => None,
    });
    let (tables, merges): (Vec<_>, Vec<_>) = tables.unzip();
    if tables.is_empty() {
        return None;
    }
    if let Some((parted, count)) = apart(view, &tables)
        && let Some(out) = put(&parted, &tables, &merges, tagged)
        && out.1.len() == count
    {
        return Some(out);
    }
    put(view, &tables, &merges, tagged)
}

/// A view that is read from the right with these tables on lines of their own, and how many of them it has.
/// The line with the last field of a table can go on with the text below it. None, if no line has to be parted.
fn apart(view: &str, tables: &[&[Vec<String>]]) -> Option<(String, usize)> {
    if !reads_from_right(std::iter::once(view)) {
        return None;
    }
    let line = |text| Line {
        text,
        words: words(text),
        kind: Kind::Text,
    };
    let reading = Reading::of(view.lines().map(line).collect());
    let windows = tables.iter().map(|table| reading.window(&words_of(table)));
    let windows: Vec<Range<usize>> = windows.flatten().collect();
    let places = windows.iter().flat_map(|window| [window.start, window.end]);
    let mut cuts: Vec<(usize, usize)> = places.map(|at| reading.place(at)).collect();
    cuts.retain(|(_, words)| *words > 0);
    if cuts.is_empty() {
        return None;
    }
    cuts.sort_unstable();
    cuts.dedup();
    let mut out = String::with_capacity(view.len() + 2 * cuts.len());
    for (n, line) in reading.lines.iter().enumerate() {
        let own = &cuts[cuts.partition_point(|cut| cut.0 < n)..];
        // A line keeps the blanks before it, as those of an item in a list.
        let part = |from: usize, to: usize| match from {
            0 => &line.text[..to],
            _ => line.text[from..to].trim_start(),
        };
        let mut at = 0;
        for (_, words) in own.iter().take_while(|cut| cut.0 == n) {
            let end = parting(line, *words)?;
            out.push_str(part(at, end));
            out.push_str("\n\n");
            at = end;
        }
        out.push_str(part(at, line.text.len()));
        out.push('\n');
    }
    Some((out, windows.len()))
}

/// Where a line of text can be parted behind some of its words.
fn parting(line: &Line, count: usize) -> Option<usize> {
    let blanks: Vec<usize> = line.text.match_indices(' ').map(|(at, _)| at).collect();
    let before = |at: &usize| words(&line.text[..*at]).len() < count;
    let at = *blanks.get(blanks.partition_point(before))?;
    let (left, right) = line.text.split_at(at);
    // A mark around words stays whole, and so do the rows of a table.
    let whole = left.matches("**").count() % 2 == 0
        && left.replace("**", "").matches('*').count() % 2 == 0
        && left.matches('<').count() == left.matches('>').count()
        && !line.text.trim_start().starts_with(['|', '<', '`']);
    let (left, right) = (words(left), words(right));
    (whole && left[..] == line.words[..count] && right[..] == line.words[count..]).then_some(at)
}

/// A view with tables in the place of the lines that hold their words, and their shapes.
fn put(
    view: &str,
    tables: &[&[Vec<String>]],
    merges: &[&[Merge]],
    tagged: bool,
) -> Option<(String, Vec<TableShape>)> {
    let (mut code, mut rows) = (false, false);
    let mut ahead = view.lines().skip(1);
    let lines = view.lines().map(|text| {
        let line = text.trim_start();
        let fence = line.starts_with("```");
        code ^= fence;
        // Rows without a rule below the first one are no table, but the lines of a page that was read
        // row by row.
        rows = line.starts_with('|') && (rows || ahead.clone().next().is_some_and(rule));
        ahead.next();
        let kept = line.starts_with('<') || tagged && line.starts_with('#');
        let kind = if code || fence || kept {
            Kind::Taken
        } else if rows {
            Kind::Row
        } else {
            Kind::Text
        };
        let words = words(text);
        Line { text, words, kind }
    });
    let reading = Reading::of(lines.collect());
    // A line shows a title over all columns as well.
    let beside = |n: usize, m: &Merge| {
        let row = m.row.checked_sub(1).and_then(|row| tables[n].get(row));
        row.is_some_and(|row| row.iter().filter(|f| !f.trim().is_empty()).count() > 1)
    };
    let covers = |n: usize| merges[n].iter().any(|m| m.rowspan > 1 || beside(n, m));
    let mut found = reading.take(tables, covers);
    found.retain(|(range, n)| {
        let lines = &reading.lines[range.clone()];
        !tagged
            || !torn(tables[*n], merges[*n], lines)
                && (holds(tables[*n]) || run_on(tables[*n], lines))
    });
    let shapes = found.iter().map(|(_, n)| shape(tables[*n], merges[*n]));
    let shapes = shapes.collect();
    let found = found
        .into_iter()
        .map(|(range, n)| (range, pipes(tables[n])));
    let lines: Vec<_> = reading.lines.iter().map(|line| line.text).collect();
    Some((replaced(&lines, found.collect())?, shapes))
}

/// The lines of a view with these tables in the place of some of them. None without a table.
pub(super) fn replaced(lines: &[&str], mut found: Vec<(Range<usize>, String)>) -> Option<String> {
    if found.is_empty() {
        return None;
    }
    found.sort_by_key(|(range, _)| range.start);
    let mut out = String::new();
    let mut at = 0;
    for (range, table) in found {
        for line in &lines[at..range.start] {
            out.push_str(line);
            out.push('\n');
        }
        out.push('\n');
        out.push_str(&table);
        out.push_str("\n\n");
        at = range.end;
    }
    for line in &lines[at..] {
        out.push_str(line);
        out.push('\n');
    }
    Some(out)
}

pub(super) fn shape(rows: &[Vec<String>], merges: &[Merge]) -> TableShape {
    let from = |m: &Merge| {
        Some([
            m.row.checked_sub(1)?,
            m.column.checked_sub(1)?,
            m.rowspan,
            m.colspan,
        ])
    };
    TableShape {
        rows: rows.len(),
        columns: rows.first().map_or(0, Vec::len),
        header_rows: 0,
        merges: merges.iter().filter_map(from).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owned(rows: &[&[&str]]) -> Vec<Vec<String>> {
        let row = |row: &&[&str]| row.iter().map(|f| (*f).to_owned()).collect();
        rows.iter().map(row).collect()
    }

    fn table(rows: &[&[&str]]) -> Part {
        Part {
            rect: Rect::new(0., 0., 10., 10.),
            body: Body::Table(owned(rows), Vec::new()),
        }
    }

    const FLEET: [&[&str]; 3] = [
        &["", "2019", "2018"],
        &["Boats ........", "1,204", "988"],
        &["Crews ........", "77", "—"],
    ];

    #[test]
    fn the_sign_of_a_credit_or_a_debit_belongs_to_its_amount() {
        for amount in ["108,613.14CR", "15,000.00DR", "0.00Cr", "2,057Dr"] {
            assert!(value(amount) && !label(amount), "{amount}");
        }
        for name in ["CR", "Total CR", "A7CR x", "MCR"] {
            assert!(!value(name) && label(name), "{name}");
        }
    }

    #[test]
    fn a_table_takes_the_place_of_its_own_lines() {
        let view = "The fleet grew.\n\n2019 2018\nBoats ........ 1,204 988\n**Crews ........** 77 —\n\nAll boats are blue.";
        let (text, shapes) = place(view, &[table(&FLEET)], false).unwrap();
        assert_eq!(
            text,
            "The fleet grew.\n\n\n|  | 2019 | 2018 |\n|---|---|---|\n| Boats ........ | 1,204 | 988 |\n\
             | Crews ........ | 77 | — |\n\n\nAll boats are blue.\n"
        );
        assert_eq!((shapes[0].rows, shapes[0].columns), (3, 3));
    }

    #[test]
    fn a_table_stays_away_if_other_words_stand_between_its_rows() {
        let torn = "2019 2018\nBoats ........ 1,204 988\nAll boats are blue.\nCrews ........ 77 —";
        assert!(place(torn, &[table(&FLEET)], false).is_none());
        let has = "| | 2019 | 2018 |\n|---|---|---|\n| Boats ........ | 1,204 | 988 |\n| Crews ........ | 77 | — |";
        assert!(place(has, &[table(&FLEET)], false).is_none());
    }

    #[test]
    fn contents_with_the_numbers_of_their_entries_in_a_field_are_no_table_of_values() {
        let contents = |sign: &str| {
            let [one, two] = ["1.1", "1.2"].map(|number| number.to_owned() + sign);
            owned(&[
                &["1", "", "The harbour", "", "4"],
                &["", &one, "Boats of the lake", "4", ""],
                &["", &two, "Duties of the crew", "5", ""],
                &["2", "", "The town", "", "7"],
            ])
        };
        for sign in [":", ".", ")"] {
            assert!(!holds(&contents(sign)), "{sign}");
        }
        // A value with a sign behind it is still one.
        assert!(holds(&owned(&[
            &["Boats", "4 kg.", "12"],
            &["Crews", "5 kg.", "14"],
        ])));
    }

    #[test]
    fn a_heading_of_the_tags_is_no_row() {
        let view = "2019 2018\nBoats ........ 1,204 988\n## Crews ........ 77 —";
        assert!(place(view, &[table(&FLEET)], false).is_some());
        assert!(place(view, &[table(&FLEET)], true).is_none());
    }

    #[test]
    fn a_paragraph_of_the_tags_is_not_two_rows() {
        let view = "Quay 4 758 6134\nWe lend boats and nets to anybody who asks for them in the harbour.\nPier 9 758 6574";
        let rows: [&[&str]; 4] = [
            &["Quay 4", "758 6134"],
            &["We lend boats and nets to anybody", ""],
            &["who asks for them in the harbour.", ""],
            &["Pier 9", "758 6574"],
        ];
        let over = |row| Merge {
            row,
            column: 1,
            rowspan: 1,
            colspan: 2,
        };
        let part = |merges| Part {
            rect: Rect::default(),
            body: Body::Table(owned(&rows), merges),
        };
        let paragraph = || part(vec![over(2), over(3)]);
        assert!(place(view, &[paragraph()], false).is_some());
        assert!(place(view, &[paragraph()], true).is_none());
        // A text of two lines in the first column belongs to its row.
        assert!(place(view, &[part(vec![])], true).is_some());
    }

    #[test]
    fn a_line_from_the_right_is_parted_where_a_table_ends() {
        let ships: [&[&str]; 3] = [
            &["רבעון", "ספינות", "מטען"],
            &["ראשון", "128", "4,310"],
            &["שני", "164", "5,275"],
        ];
        let above = "- נמל\n    - רציף\n\n";
        let fields = "רבעון ספינות מטען\nראשון 128 4,310\nשני 164 5,275";
        let below = "המספרים נבדקו (*כולם*) בעיר.";
        let rows = "\n| רבעון | ספינות | מטען |\n|---|---|---|\n| ראשון | 128 | 4,310 |\n| שני | 164 | 5,275 |\n\n";
        for view in [
            format!("{above}{fields} {below}"),
            format!("{above}{fields}\n\n{below}"),
        ] {
            let (text, _) = place(&view, &[table(&ships)], false).unwrap();
            assert_eq!(
                text.replace("\n\n\n", "\n\n"),
                format!("{above}{rows}{below}\n").replace("\n\n\n", "\n\n")
            );
        }
        // Not within bold words, nor in a page that is read from the left.
        let bold = format!("{above}{} {below}**", fields.replace("5,275", "**5,275"));
        assert!(place(&bold, &[table(&ships)], false).is_none());
        let latin = "2019 2018\nBoats ........ 1,204 988\nCrews ........ 77 — All boats are blue.";
        assert!(place(latin, &[table(&FLEET)], false).is_none());
    }

    #[test]
    fn a_table_of_the_view_takes_lines_from_around_it_only_as_rows_of_several_fields() {
        let view = "| Boats | | Weight |\n|---|---|---|\n| 1 | | 1,536 |\n| | Total | 3,087 |\n\n";
        let rows: [&[&str]; 3] = [
            &["Boats", "", "Weight"],
            &["1", "", "1,536"],
            &["", "Total", "3,087"],
        ];
        let taken = |above: &[&[&str]], below: &[&[&str]]| {
            let text =
                |rows: &[&[&str]]| rows.iter().map(|r| r.concat() + "\n\n").collect::<String>();
            let text = [&text(above), view, &text(below)].concat();
            place(&text, &[table(&[above, &rows[..], below].concat())], false).is_some()
        };
        assert!(!taken(
            &[],
            &[&["Mean = 3,087/2", "", ""], &["Results", "", ""]]
        ));
        assert!(taken(&[], &[&["Boats of a day ", "", "none"]]));
        let parts: [&[&str]; 3] = [
            &["Sold with it:", "", ""],
            &["40 m of rope", "", ""],
            &["One ring ", "", "page 20"],
        ];
        assert!(!taken(&[], &parts));
        assert!(!taken(&[&["The harbour of Husum", "", ""]], &[]));
        assert!(taken(&[&["", "Of the ", "year"]], &[]));
    }

    #[test]
    fn a_field_of_a_view_loses_its_marks_but_no_star_of_the_page() {
        for (field, text) in [
            ("**Total** *of* ***all***", "Total of all"),
            ("**0.82****", "0.82**"),
            (".82** .83*", ".82** .83*"),
            ("* p < 0.05", "* p < 0.05"),
            ("*p < 0.05", "*p < 0.05"),
            ("5*3*2", "5*3*2"),
            (r"a \\ b", r"a \ b"),
            ("", ""),
            ("**", "**"),
        ] {
            assert_eq!(plain(field), text);
        }
    }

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
