//! The parts of a formula, and which cells calculate the same from where they stand.
use super::model::{Formula, Sheet};
use std::{
    collections::HashMap,
    hash::{BuildHasher, Hash, Hasher, RandomState},
    ops::Range,
};

/// The columns and rows of a sheet.
const COLUMNS: u32 = 16_384;
const ROWS: u32 = 1_048_576;

/// A row or a column, and whether a `$` keeps it when the formula is copied.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Axis {
    pub at: u32,
    pub fixed: bool,
}

/// One corner of a range. A whole column has no row, and a whole row no column.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Corner {
    pub row: Option<Axis>,
    pub column: Option<Axis>,
}

impl Corner {
    /// Leave an out-of-sheet offset unresolved instead of inventing a cell beyond XFD1048576.
    pub fn shifted(mut self, (row, column): (u32, u32)) -> Option<Self> {
        for (axis, by, end) in [
            (&mut self.row, row, ROWS),
            (&mut self.column, column, COLUMNS),
        ] {
            if let Some(axis) = axis
                && !axis.fixed
            {
                axis.at = axis.at.checked_add(by).filter(|at| *at < end)?;
            }
        }
        Some(self)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Token<'a> {
    /// Cells. The sheet stands as it is written, with its quotes and the file before it.
    Place {
        sheet: Option<&'a str>,
        first: Corner,
        last: Corner,
    },
    /// A defined name or a logical value, with the sheet before it.
    Name {
        sheet: Option<&'a str>,
        name: &'a str,
    },
    /// Columns of an Excel table, such as `Sales[Amount]`.
    Table(Option<&'a str>, &'a str),
    Function(&'a str),
    /// Text between quotes, with them.
    Text(&'a str),
    Number(&'a str),
    Error(&'a str),
    /// An operator, a bracket, a comma or a space.
    Mark(char),
}

/// Whether a word has this byte. Every character beyond ASCII is part of one.
fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'$' | b'\\' | b'?') || b > 0x7f
}

/// Where the word at the start of the text ends.
fn word(text: &str) -> usize {
    text.bytes().position(|b| !is_word(b)).unwrap_or(text.len())
}

/// Where a run of characters ends.
fn run(text: &str, fits: impl Fn(char) -> bool) -> usize {
    text.find(|c| !fits(c)).unwrap_or(text.len())
}

/// The end of a text in quotes that starts here. The same quote twice stands for itself.
fn quoted(text: &str, quote: u8) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut i = 1;
    while i < bytes.len() {
        if bytes[i] == quote {
            if bytes.get(i + 1) != Some(&quote) {
                return Some(i + 1);
            }
            i += 1;
        }
        i += 1;
    }
    None
}

/// The end of square brackets that start here. A single quote takes the meaning of the next one.
pub(super) fn bracket(text: &str) -> Option<usize> {
    let (bytes, mut depth, mut i) = (text.as_bytes(), 0usize, 0);
    while i < bytes.len() {
        match bytes[i] {
            b'\'' => i += 1,
            b'[' => depth += 1,
            b']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => (),
        }
        i += 1;
    }
    None
}

/// A corner such as `$B$12`, `C` or `7`.
fn corner(word: &str) -> Option<Corner> {
    let bytes = word.as_bytes();
    let mut i = usize::from(bytes.first() == Some(&b'$'));
    let start = i;
    let mut column = 0u32;
    while bytes.get(i).is_some_and(u8::is_ascii_alphabetic) {
        if i - start == 3 {
            return None;
        }
        column = column * 26 + u32::from(bytes[i].to_ascii_uppercase() - b'A') + 1;
        i += 1;
    }
    let named = i > start;
    let fixed = start == 1;
    let found = Axis {
        at: column.wrapping_sub(1),
        fixed,
    };
    if named && column > COLUMNS {
        return None;
    }
    let mut below = !named && fixed;
    if named && bytes.get(i) == Some(&b'$') {
        (below, i) = (true, i + 1);
    }
    let digits = &word[i..];
    if digits.is_empty() {
        return (named && !below).then_some(Corner {
            row: None,
            column: Some(found),
        });
    }
    if digits.len() > 7 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let row: u32 = digits.parse().ok()?;
    (1..=ROWS).contains(&row).then(|| Corner {
        row: Some(Axis {
            at: row - 1,
            fixed: below,
        }),
        column: named.then_some(found),
    })
}

/// Cells at the start of the text, and where they end.
fn place(text: &str) -> Option<(Corner, Corner, usize)> {
    let end = word(text);
    let first = corner(&text[..end]);
    if let Some(first) = first
        && let Some(rest) = text[end..].strip_prefix(':')
    {
        let more = word(rest);
        if let Some(last) = corner(&rest[..more])
            && first.row.is_some() == last.row.is_some()
            && first.column.is_some() == last.column.is_some()
            && !rest[more..].starts_with(['(', '!', '['])
        {
            return Some((first, last, end + 1 + more));
        }
    }
    let first = first.filter(|c| c.row.is_some() && c.column.is_some())?;
    (!text[end..].starts_with(['(', '!', '['])).then_some((first, first, end))
}

fn number(text: &str) -> usize {
    let mut end = run(text, |c| c.is_ascii_digit() || c == '.');
    let rest = &text[end..];
    if let Some(power) = rest.strip_prefix(['e', 'E']) {
        let sign = usize::from(power.starts_with(['+', '-']));
        let digits = run(&power[sign..], |c| c.is_ascii_digit());
        if digits > 0 {
            end += 1 + sign + digits;
        }
    }
    end
}

/// The parts of a formula, which stands without its sign of equality.
pub(super) struct Tokens<'a> {
    rest: &'a str,
    /// A quote or a bracket has no end. Nobody looks for the end of another one, so that each
    /// character is read a few times at most.
    broken: bool,
}

pub(super) fn tokens(formula: &str) -> Tokens<'_> {
    Tokens {
        rest: formula,
        broken: false,
    }
}

impl<'a> Tokens<'a> {
    fn take(&mut self, end: usize) -> &'a str {
        let (head, rest) = self.rest.split_at(end);
        self.rest = rest;
        head
    }

    /// The end of what a quote or a bracket opens here.
    fn closed(&mut self, at: usize) -> Option<usize> {
        let text = &self.rest[at..];
        let end = match text.as_bytes().first() {
            Some(b'\'') if !self.broken => quoted(text, b'\''),
            Some(b'[') if !self.broken => bracket(text),
            _ => return None,
        };
        self.broken = end.is_none();
        end.map(|end| at + end)
    }

    /// The sheet before a place or a name, without the exclamation mark.
    fn sheet(&self, open: Option<usize>) -> Option<usize> {
        let text = self.rest;
        let mut end = open.unwrap_or(0);
        if !text.starts_with('\'') {
            end += word(&text[end..]);
            // The first and the last one of several sheets.
            if let Some(rest) = text[end..].strip_prefix(':') {
                let more = word(rest);
                if more > 0 && rest[more..].starts_with('!') {
                    end += 1 + more;
                }
            }
        }
        (end > 0 && text[end..].starts_with('!')).then_some(end)
    }
}

impl<'a> Iterator for Tokens<'a> {
    type Item = Token<'a>;

    fn next(&mut self) -> Option<Token<'a>> {
        let b = *self.rest.as_bytes().first()?;
        if b == b'"' {
            let end = quoted(self.rest, b'"').unwrap_or(self.rest.len());
            return Some(Token::Text(self.take(end)));
        }
        if b == b'#' {
            let end = run(&self.rest[1..], |c| {
                c.is_ascii_alphanumeric() || matches!(c, '/' | '_')
            }) + 1;
            let end = end + usize::from(self.rest[end..].starts_with(['!', '?']));
            if end == 1 {
                self.take(1);
                return Some(Token::Mark('#'));
            }
            return Some(Token::Error(self.take(end)));
        }
        if !is_word(b) && !matches!(b, b'\'' | b'[') {
            self.take(1);
            return Some(Token::Mark(b.into()));
        }
        let open = self.closed(0);
        let sheet = self.sheet(open).map(|end| {
            let sheet = self.take(end);
            self.take(1);
            sheet
        });
        if sheet.is_none()
            && let Some(end) = open
        {
            // Only a sheet stands between single quotes, and only a table between brackets.
            let part = self.take(end);
            return Some(match b {
                b'[' => Token::Table(None, part),
                _ => Token::Text(part),
            });
        }
        if let Some((first, last, end)) = place(self.rest) {
            self.take(end);
            return Some(Token::Place { sheet, first, last });
        }
        if sheet.is_some() && self.rest.starts_with('#') {
            return self.next();
        }
        if sheet.is_none() && (b.is_ascii_digit() || b == b'.') {
            let end = number(self.rest);
            return Some(Token::Number(self.take(end)));
        }
        let end = word(self.rest);
        if end == 0 {
            // A quote or a bracket that never ends, or a sheet before nothing.
            return Some(match sheet {
                Some(name) => Token::Name { sheet: None, name },
                None => {
                    self.take(1);
                    Token::Mark(b.into())
                }
            });
        }
        if self.rest[end..].starts_with('[')
            && let Some(end) = self.closed(end)
        {
            return Some(Token::Table(sheet, self.take(end)));
        }
        let name = self.take(end);
        Some(match self.rest.starts_with('(') {
            true => Token::Function(name),
            false => Token::Name { sheet, name },
        })
    }
}

/// The parts of a formula, each with its text.
pub(super) fn pieces(formula: &str) -> impl Iterator<Item = (Token<'_>, &str)> {
    let mut tokens = tokens(formula);
    std::iter::from_fn(move || {
        let before = tokens.rest;
        let token = tokens.next()?;
        Some((token, &before[..before.len() - tokens.rest.len()]))
    })
}

/// A formula that a sheet states once for many cells. Its parts are looked for only once.
///
/// Shared formulas move only the relative axes of cell references. Names such as Q1 inside a quoted
/// sheet, text or table column are not cells.
pub(crate) struct Template {
    text: String,
    /// The cell that states it.
    from: (u32, u32),
    /// Where cells stand in the text, without their sheet, and which.
    places: Vec<(Range<usize>, Corner, Option<Corner>)>,
    /// Whether each of these is a word of its own, and so it stays with any other digits.
    apart: bool,
}

impl Template {
    pub fn new(text: String, from: (u32, u32)) -> Self {
        let (mut places, mut apart, mut at) = (Vec::new(), true, 0);
        for (token, piece) in pieces(&text) {
            if let Token::Place { sheet, first, last } = token {
                let begin = at + sheet.map_or(0, |sheet| sheet.len() + 1);
                let written = begin..at + piece.len();
                let area = text[written.clone()].contains(':');
                apart &= begin == 0 || !is_word(text.as_bytes()[begin - 1]);
                places.push((written, first, area.then_some(last)));
            }
            at += piece.len();
        }
        Self {
            text,
            from,
            places,
            apart,
        }
    }

    /// The formula of another cell. One that reaches over an edge of the sheet goes on at the other
    /// side. All others have the same [mark](Marks). Whether it is one of these.
    pub fn at(&self, to: (u32, u32)) -> (String, bool) {
        let (mut text, mut alike) = (String::with_capacity(self.text.len() + 8), self.apart);
        let mut axis = |axis: Axis, from: u32, to: u32, end: u32| {
            if axis.fixed {
                return axis.at;
            }
            let at = axis.at + to + end - from;
            alike &= (end..2 * end).contains(&at);
            at % end
        };
        let mut write = |text: &mut String, corner: Corner| {
            if let Some(column) = corner.column {
                if column.fixed {
                    text.push('$');
                }
                add(text, b'A', 26, axis(column, self.from.1, to.1, COLUMNS));
            }
            if let Some(row) = corner.row {
                if row.fixed {
                    text.push('$');
                }
                add(text, b'0', 10, axis(row, self.from.0, to.0, ROWS) + 1);
            }
        };
        let mut copied = 0;
        for (written, first, last) in &self.places {
            text.push_str(&self.text[copied..written.start]);
            write(&mut text, *first);
            if let Some(last) = last {
                text.push(':');
                write(&mut text, *last);
            }
            copied = written.end;
        }
        text.push_str(&self.text[copied..]);
        (text, alike)
    }
}

/// Adds a row in digits or a column in letters.
fn add(text: &mut String, first: u8, base: u32, mut number: u32) {
    // From the end: ten digits, or fewer letters.
    let (mut signs, mut at) = ([0; 10], 10);
    loop {
        at -= 1;
        signs[at] = first + (number % base) as u8;
        if number < base {
            break;
        }
        // There is no letter for zero.
        number = number / base - u32::from(first == b'A');
    }
    text.extend(signs[at..].iter().map(|&sign| char::from(sign)));
}

/// Marks formulas, so that those have the same mark that are copies of each other from cell to cell.
///
/// Most rows go on with the formulas of the row above, and passages of all kinds ask whether they
/// do. The parts of a formula are read for its mark, and for no such question again. Two different
/// formulas have the same mark by chance once in 2^64 times, and nobody can look for such two: the
/// keys are others for each workbook.
#[derive(Default)]
pub(super) struct Marks(RandomState);

impl Marks {
    /// The mark of a formula in the cell at this place.
    pub fn of(&self, formula: &str, (row, column): (u32, u32)) -> [u32; 2] {
        // How far away it is. One above or to the left has a very large number.
        let distance = |axis: &mut Option<Axis>, from: u32| {
            if let Some(axis) = axis.as_mut().filter(|axis| !axis.fixed) {
                axis.at = axis.at.wrapping_sub(from);
            }
        };
        let mut hasher = self.0.build_hasher();
        for mut token in tokens(formula) {
            if let Token::Place { first, last, .. } = &mut token {
                for corner in [first, last] {
                    distance(&mut corner.row, row);
                    distance(&mut corner.column, column);
                }
            }
            token.hash(&mut hasher);
        }
        let mark = hasher.finish();
        [mark as u32, (mark >> 32) as u32]
    }
}

/// Cells next to each other that calculate the same, under the formula of the first one.
#[derive(Clone, Copy, Debug)]
pub(super) struct Group<'a> {
    pub first: (u32, u32),
    pub last: (u32, u32),
    pub formula: &'a Formula,
}

impl Group<'_> {
    /// The result may cover more cells than the expression itself.
    pub fn end(&self) -> (u32, u32) {
        let (rows, columns) = self.formula.shape();
        (self.last.0 + rows - 1, self.last.1 + columns - 1)
    }
}

impl Formula {
    /// A one-cell array has precisely the footprint of an ordinary formula.
    pub fn shape(&self) -> (u32, u32) {
        let (row, column) = self.array_end.unwrap_or((self.row, self.column));
        (row - self.row + 1, column - self.column + 1)
    }

    /// Whether one is the other, copied from cell to cell.
    fn copies(&self, other: &Self) -> bool {
        self.mark == other.mark && self.shape() == other.shape()
    }
}

impl Sheet {
    /// Whether the cell above calculates the same.
    pub(super) fn repeats(&self, formula: &Formula) -> bool {
        let above = formula.row.checked_sub(1);
        above
            .and_then(|row| self.formula(row, formula.column))
            .is_some_and(|above| above.copies(formula))
    }

    /// These formulas, which come in reading order, as groups.
    pub(super) fn groups<'a>(
        &'a self,
        formulas: impl Iterator<Item = &'a Formula>,
    ) -> Vec<Group<'a>> {
        let mut groups: Vec<Group<'a>> = Vec::new();
        // The last group of each column.
        let mut open: HashMap<u32, usize> = HashMap::new();
        for formula in formulas {
            let place = (formula.row, formula.column);
            if let Some(&i) = open.get(&place.1)
                && groups[i].end().0 + 1 == place.0
                && groups[i].formula.copies(formula)
            {
                groups[i].last.0 = place.0;
                continue;
            }
            open.insert(place.1, groups.len());
            groups.push(Group {
                first: place,
                last: place,
                formula,
            });
        }
        // The same over several columns.
        groups.sort_unstable_by_key(|group| (group.first.0, group.last.0, group.first.1));
        let mut wide: Vec<Group<'a>> = Vec::new();
        for group in groups {
            if let Some(last) = wide.last_mut()
                && (last.first.0, last.last.0) == (group.first.0, group.last.0)
                && last.end().1 + 1 == group.first.1
                && last.formula.copies(group.formula)
            {
                last.last.1 = group.last.1;
                continue;
            }
            wide.push(group);
        }
        wide
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shared_child_can_move_left_or_up_across_the_origin() {
        let template = Template::new("A1+$B1+C$1".into(), (1, 2));
        assert_eq!(
            template.at((0, 1)),
            ("XFD1048576+$B1048576+B$1".into(), false)
        );
        assert_eq!(template.at((1, 3)), ("B1+$B1+D$1".into(), true));
    }

    /// The same step by step: the parts of the formula are looked for in each cell.
    fn translated(formula: &str, from: (u32, u32), to: (u32, u32)) -> String {
        let write = |corner: Corner| {
            let axis = |a: Axis, from: u32, to: u32, end: u32| match a.fixed {
                true => (a.at, "$"),
                false => ((a.at + to + end - from) % end, ""),
            };
            let column = corner.column.map(|a| axis(a, from.1, to.1, COLUMNS));
            let column =
                column.map(|(at, sign)| format!("{sign}{}", super::super::packet::letters(at)));
            let row = corner.row.map(|a| axis(a, from.0, to.0, ROWS));
            let row = row.map(|(at, sign)| format!("{sign}{}", at + 1));
            column.unwrap_or_default() + &row.unwrap_or_default()
        };
        let mut text = String::new();
        for (token, piece) in pieces(formula) {
            if let Token::Place { sheet, first, last } = token {
                let offset = sheet.map_or(0, |s| s.len() + 1);
                text += &piece[..offset];
                text += &write(first);
                if piece[offset..].contains(':') {
                    text += ":";
                    text += &write(last);
                }
            } else {
                text += piece;
            }
        }
        text
    }

    #[test]
    fn a_template_gives_each_cell_the_formula_and_the_mark_that_it_has_by_itself() {
        let parts = [
            "A1",
            "$B$2",
            "b$7",
            "$XFD12",
            "C:D",
            "$3:9",
            "A1:B$2",
            "Z26",
            "AA27",
            "ZZ1048576",
            "'A 1'!C3",
            "Data!C3:D4",
            "[7]Soy!HV21",
            "First:Last!B2",
            "SUM(",
            "LOG10(",
            ")",
            "+",
            ",",
            " ",
            "\"A1 \"\"x\"\"\"",
            "Rate",
            "A1B2",
            "1.5",
            "1E",
            "2",
            "7",
            "D5",
            "#REF!",
            "!",
            "'",
            "[",
            "Data[[#This Row],[Net]]",
            "\u{e9}",
            ":",
            "$",
        ];
        let mut state = 17_u64;
        let mut next = move |below: u32| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            (state >> 33) as u32 % below
        };
        let marks = Marks::default();
        let mut found = [0; 3];
        for _ in 0..20_000 {
            let count = 1 + next(6);
            let text: String = (0..count)
                .map(|_| parts[next(parts.len() as u32) as usize])
                .collect();
            let mut cell = || match next(4) {
                0 => (next(3), next(3)),
                1 => (ROWS - 1 - next(3), COLUMNS - 1 - next(3)),
                _ => (next(ROWS), next(COLUMNS)),
            };
            let (from, cells) = (cell(), [cell(), cell(), cell()]);
            let template = Template::new(text.clone(), from);
            let mut mark = None;
            for to in cells {
                let (copy, alike) = template.at(to);
                assert_eq!(copy, translated(&text, from, to), "{text} {from:?} {to:?}");
                found[0] += usize::from(!template.apart);
                found[1 + usize::from(alike)] += 1;
                if alike {
                    let own = marks.of(&copy, to);
                    assert_eq!(*mark.get_or_insert(own), own, "{text} {from:?} {to:?}");
                }
            }
        }
        assert!(found.iter().all(|&count| count > 1000), "{found:?}");
    }

    fn say(formula: &str) -> Vec<String> {
        let axis = |axis: Option<Axis>| {
            axis.map_or("-".into(), |axis| {
                format!("{}{}", if axis.fixed { "$" } else { "" }, axis.at)
            })
        };
        let corner = |c: Corner| format!("{},{}", axis(c.row), axis(c.column));
        tokens(formula)
            .map(|token| match token {
                Token::Place { sheet, first, last } => format!(
                    "{}<{}:{}>",
                    sheet.unwrap_or_default(),
                    corner(first),
                    corner(last)
                ),
                Token::Name { sheet, name } => format!("{}name {name}", sheet.unwrap_or_default()),
                Token::Table(_, name) => format!("table {name}"),
                Token::Function(name) => format!("{name}()"),
                Token::Text(text) | Token::Number(text) | Token::Error(text) => text.into(),
                Token::Mark(c) => c.into(),
            })
            .collect()
    }

    #[test]
    fn formulas_fall_into_places_names_and_functions() {
        assert_eq!(
            say("SUM($B$2:C4,'It''s 2'!D1)*Rate"),
            [
                "SUM()",
                "(",
                "<$1,$1:3,2>",
                ",",
                "'It''s 2'<0,3:0,3>",
                ")",
                "*",
                "name Rate"
            ]
        );
        assert_eq!(
            say("A:A&\"A1 \"\"x\"\"\"&2:$3"),
            ["<-,0:-,0>", "&", "\"A1 \"\"x\"\"\"", "&", "<1,-:$2,->"]
        );
        assert_eq!(
            say("[7]Soy!HV21+First:Last!B2"),
            ["[7]Soy<20,229:20,229>", "+", "First:Last<1,1:1,1>"]
        );
        // A function with the name of a cell, a number with a power, an error, a column of a table.
        assert_eq!(say("LOG10(1.5E-3)"), ["LOG10()", "(", "1.5E-3", ")"]);
        assert_eq!(say("Old!#REF!+#N/A"), ["#REF!", "+", "#N/A"]);
        assert_eq!(
            say("Data[[#This Row],[Net ']]]"),
            ["table Data[[#This Row],[Net ']]]"]
        );
        assert_eq!(say("XFE1+A1048577"), ["name XFE1", "+", "name A1048577"]);
    }

    #[test]
    fn broken_formulas_end() {
        for text in [
            "'", "\"", "[", "'a", "[1", "a[", "!", "'a'!", "$", "#", "a:!", "1E", "é[", "''!''!",
        ] {
            assert!(tokens(text).count() <= text.len(), "{text}");
        }
        // Each part is looked at a few times, however the quotes and brackets stand.
        for part in [
            "[", "'", "'[", "'a''", "a[", "a:", "''a", "[a]'", "A1:", "\"'",
        ] {
            let growth = crate::effort::growth(250_000, |size| {
                let long = part.repeat(size / part.len());
                assert!(tokens(&long).count() <= long.len());
            });
            assert!(growth < 10.0, "{part} {growth}");
        }
    }

    #[test]
    fn an_array_never_ends_before_it_begins() {
        let mut book = super::super::Book::new(1 << 10);
        book.sheet("Data", &Default::default());
        // The place of the result and the last cell that the file gives, in reading order.
        for (row, column, end) in [
            (1, 1, (0, 0)),
            (2, 1, (3, 0)),
            (4, 1, (2, 5)),
            (5, 1, (6, 3)),
            (9, 9, (u32::MAX, u32::MAX)),
        ] {
            book.formula((row, column), "SUM(A1:A3)", Some(end), 0);
        }
        book.close(HashMap::new(), false);
        let sheet = &book.sheets[0];
        let shapes: Vec<_> = sheet.formulas.iter().map(Formula::shape).collect();
        assert_eq!(shapes[..4], [(1, 1), (1, 1), (1, 1), (2, 3)]);
        assert_eq!(sheet.groups(sheet.formulas.iter()).len(), 5);
    }

    #[test]
    fn copies_of_a_formula_are_alike() {
        let marks = Marks::default();
        let alike = |a, at, b, to| marks.of(a, at) == marks.of(b, to);
        let yes = |a, at, b, to| assert!(alike(a, at, b, to), "{a} {b}");
        let no = |a, at, b, to| assert!(!alike(a, at, b, to), "{a} {b}");
        yes("B2*$C$1", (1, 3), "B9*$C$1", (8, 3));
        yes("SUM(B2:B9)", (9, 1), "SUM(C2:C9)", (9, 2));
        yes("A:A", (0, 3), "B:B", (5, 4));
        yes("b2", (1, 3), "B2:B2", (1, 3));
        yes("", (1, 3), "", (8, 3));
        no("B2*$C$1", (1, 3), "B9*$C$2", (8, 3));
        no("B2*$C$1", (1, 3), "B9*C$1", (8, 3));
        no("B2", (1, 3), "Other!B9", (8, 3));
        no("Other!B2", (1, 3), "More!B9", (8, 3));
        no("B2+1", (1, 3), "B9+2", (8, 3));
        no("B2", (1, 3), "B9+0", (8, 3));
        no("B:B", (1, 3), "2:2", (1, 3));
        no("Rate", (1, 3), "\"Rate\"", (8, 3));
        no("Rate Rate", (1, 3), "Rate  Rate", (8, 3));
    }
}
