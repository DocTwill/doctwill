//! A formula as a sentence: what is calculated from what.
//!
//! The parts keep their order, and brackets stand wherever a reader could take them together in
//! another way. Functions with a rule below read as words. All others keep their name, with what
//! stands between their brackets.
use super::{
    expression::{Node, Op, parse},
    formula::Corner,
};
use std::collections::HashSet;

/// Bytes of one sentence. A longer one explains nothing.
const LONG: usize = 700;
/// Bytes to write for one sentence, with all that is written again inside of brackets.
const WORK: usize = 64 * LONG;
/// Values of a formula that fit in a sentence, each with a sign behind it.
const MOST: usize = LONG / 2;
/// Bytes of a text that stands in the formula itself.
const QUOTE: usize = 120;

/// Signs around an aside. Cell labels can contain them via SpreadsheetML
/// escapes. Remove the marks from source words before adding real asides.
const OPEN: char = '\u{1}';
const CLOSE: char = '\u{2}';

/// Words that only say where something stands. A reader wants them, but they say nothing about what
/// is calculated, so that a search has to do without them.
pub(super) fn aside(words: &str) -> String {
    format!("{OPEN}{words}{CLOSE}")
}

/// A sentence with its asides.
pub(super) fn whole(sentence: &str) -> String {
    sentence.replace([OPEN, CLOSE], "")
}

/// A sentence without its asides.
pub(super) fn brief(sentence: &str) -> String {
    let mut inside = 0usize;
    let mut text = String::with_capacity(sentence.len());
    for c in sentence.chars() {
        match c {
            OPEN => inside += 1,
            CLOSE => inside = inside.saturating_sub(1),
            _ if inside == 0 => text.push(c),
            _ => (),
        }
    }
    text
}

/// The names in a text that are written as one word, each once and in the words that people use for
/// them: `Safety_Stock`, `dueDate`. A search by words does not see those inside of the name. What
/// stands between quotes is a text of its own.
pub(super) fn spoken(text: &str) -> String {
    let mut names: Vec<String> = Vec::new();
    let mut seen = HashSet::new();
    for part in text.split('“') {
        let part = part.rsplit_once('”').map_or(part, |(_, after)| after);
        for word in part.split(|c: char| !c.is_alphanumeric() && c != '_') {
            if word.starts_with(char::is_alphabetic) && seen.insert(word) {
                names.extend(words_of(word).filter(|words| !names.contains(words)));
            }
        }
    }
    names.join(", ")
}

/// The words of a name that writes several of them as one.
fn words_of(name: &str) -> Option<String> {
    let mixed = name.chars().any(char::is_lowercase);
    let (mut words, mut before) = (vec![String::new()], '_');
    // `Q1FY25` is a code, and the capital in `kWh` or `GmbH` begins no word.
    let mut joined = name.trim_matches('_').contains('_');
    let mut letters = name.chars().enumerate().peekable();
    while let Some((i, c)) = letters.next() {
        let last = std::mem::replace(&mut before, c);
        if c == '_' {
            words.push(String::new());
            continue;
        }
        let next = letters.peek().map_or('_', |&(_, next)| next);
        let after = last.is_lowercase() || mixed && last.is_numeric();
        joined |= c.is_uppercase() && after && i > 1 && next.is_alphanumeric();
        // The last capital of `myPDFReport` belongs to the next word.
        let capital = c.is_uppercase()
            && last.is_alphabetic()
            && (!last.is_uppercase() || next.is_lowercase());
        if capital || last != '_' && c.is_numeric() != last.is_numeric() {
            words.push(String::new());
        }
        words.last_mut()?.push(c);
    }
    words.retain(|word| !word.is_empty());
    if !joined || words.len() < 2 {
        return None;
    }
    // `myPDFReport` keeps its `PDF`, but `SAFETY_STOCK` is written in small letters like all others.
    let word = |word: String| match mixed && word.len() > 1 && !word.contains(char::is_lowercase) {
        true => word,
        false => word.to_lowercase(),
    };
    Some(words.into_iter().map(word).collect::<Vec<_>>().join(" "))
}

/// What the workbook calls the things that a formula names.
pub(super) trait Namer {
    /// `through` says that a function looks through these cells, so that none of their rows is
    /// meant.
    fn place(&mut self, sheet: Option<&str>, first: Corner, last: Corner, through: bool) -> String;
    /// Where cells stand, for one that only marks a thing and is none of its values.
    fn address(&mut self, sheet: Option<&str>, first: Corner, last: Corner) -> String;
    fn name(&mut self, sheet: Option<&str>, name: &str) -> String;
    fn table(&self, sheet: Option<&str>, table: &str) -> String {
        let words = super::structured::words(table);
        sheet.map_or(words.clone(), |sheet| format!("{sheet}!{words}"))
    }
    fn area_of(&self, _: &Node<'_>) -> Option<(usize, calamine::Dimensions)> {
        None
    }
    fn aligned(&self, a: &Node<'_>, b: &Node<'_>) -> bool {
        if aligned(a, b) {
            return true;
        }
        let (Some((s, a)), Some((t, b))) = (self.area_of(a), self.area_of(b)) else {
            return false;
        };
        s == t
            && ((a.start.1 == a.end.1
                && b.start.1 == b.end.1
                && (a.start.0, a.end.0) == (b.start.0, b.end.0))
                || (a.start.0 == a.end.0
                    && b.start.0 == b.end.0
                    && (a.start.1, a.end.1) == (b.start.1, b.end.1)))
    }
}

/// A part of a sentence, and how loosely it holds together.
struct Said {
    text: String,
    level: Level,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Level {
    /// A name, a number or something between brackets.
    Atom,
    /// Words before one thing, such as `sum of B2:B9`.
    Phrase,
    Power,
    Product,
    Sum,
    Join,
    /// Words with a condition or more than one part.
    Where,
    Test,
    And,
    Or,
    Choice,
}

fn atom(text: impl Into<String>) -> Said {
    Said {
        text: text.into(),
        level: Level::Atom,
    }
}

impl Said {
    /// The text, between brackets where it is looser than the place allows.
    fn within(self, most: Level) -> String {
        match self.level > most {
            true => format!("({})", self.text),
            false => self.text,
        }
    }
}

/// The sentence would be too long.
struct Endless;
type Told<T = Said> = Result<T, Endless>;

struct Teller<'n> {
    namer: &'n mut dyn Namer,
    left: usize,
    /// The part that is read now is an area that a function looks through.
    through: bool,
    /// Cells that are added one by one and lie next to each other are the sum of their range.
    ranges: bool,
    /// All functions keep their names and all comparisons their signs, which takes less room.
    short: bool,
}

/// The sentence for a formula, unless it would be too long.
pub(super) fn say(formula: &str, namer: &mut dyn Namer) -> Option<String> {
    let node = parse(formula, MOST)?;
    // Each way takes less room than the one before it.
    let ways = [(false, false), (true, false), (true, true)];
    ways.into_iter().find_map(|(ranges, short)| {
        let mut teller = Teller {
            namer: &mut *namer,
            left: WORK,
            through: false,
            ranges,
            short,
        };
        teller.value(&node).ok().map(|said| said.text)
    })
}

/// The name of a function as Excel shows it.
pub(super) fn plain(name: &str) -> &str {
    let mut name = name;
    for mark in ["_xlfn.", "_xlws.", "_xludf.", "_xlpm."] {
        name = name.strip_prefix(mark).unwrap_or(name);
    }
    name
}

/// Whether a function finds its cells only when Excel calculates.
pub(super) fn is_dynamic(name: &str) -> bool {
    let name = plain(name);
    ["INDIRECT", "OFFSET"]
        .iter()
        .any(|known| name.eq_ignore_ascii_case(known))
}

fn number(node: &Node<'_>) -> Option<i64> {
    match node {
        Node::Number(text) => text.parse().ok(),
        Node::Flag(flag) => Some(i64::from(*flag)),
        Node::Sign(inner) => number(inner).map(|n| -n),
        _ => None,
    }
}

/// `A`, `A and B`, or `A, B and C`.
pub(super) fn list(mut parts: Vec<String>, last: &str) -> String {
    let Some(end) = parts.pop() else {
        return String::new();
    };
    match parts.is_empty() {
        true => end,
        false => format!("{} {last} {end}", parts.join(", ")),
    }
}

/// CONCAT reduces a whole range to one text. The & operator instead
/// produces one result per element. Rewrite only proven scalar arguments.
fn scalar(node: &Node<'_>) -> bool {
    match node {
        Node::Text(_) | Node::Number(_) | Node::Flag(_) => true,
        Node::Place { first, last, .. } => {
            first == last && first.row.is_some() && first.column.is_some()
        }
        Node::Call(name, args) if plain(name).eq_ignore_ascii_case("CHAR") => {
            matches!(&args[..], [Node::Number(_)])
        }
        _ => false,
    }
}

/// A row or a column of an area, counted from one.
fn part<'a>(area: &Node<'a>, n: i64, column: bool) -> Option<Node<'a>> {
    let &Node::Place {
        sheet,
        mut first,
        mut last,
    } = area
    else {
        return None;
    };
    let (from, to) = match column {
        true => (first.column.as_mut(), last.column.as_mut()),
        false => (first.row.as_mut(), last.row.as_mut()),
    };
    let (from, to) = (from?, to?);
    let at = from
        .at
        .min(to.at)
        .checked_add(u32::try_from(n.checked_sub(1)?).ok()?)?;
    if at > from.at.max(to.at) {
        return None;
    }
    (from.at, to.at) = (at, at);
    Some(Node::Place { sheet, first, last })
}

/// Whether a cell is the next one below another (true) or at its right (false), and moves with it
/// when the formula is copied.
fn follows(one: &Node<'_>, next: &Node<'_>) -> Option<bool> {
    let cell = |node: &Node<'_>| match node {
        Node::Place { first, last, .. } if first == last => Some((first.row?, first.column?)),
        _ => None,
    };
    let sheet = |node: &Node<'_>| match node {
        Node::Place { sheet, .. } => sheet.map(str::to_owned),
        _ => None,
    };
    let ((row, column), (below, right)) = (cell(one)?, cell(next)?);
    let same = (row.fixed, column.fixed) == (below.fixed, right.fixed) && sheet(one) == sheet(next);
    match (
        below.at.checked_sub(row.at)?,
        right.at.checked_sub(column.at)?,
    ) {
        (1, 0) if same => Some(true),
        (0, 1) if same => Some(false),
        _ => None,
    }
}

/// How many of these values, from the last one of the list on, are cells in a row that are added.
/// Two of them are as long as their range.
fn neighbours(values: &[(Op, &Node<'_>)]) -> usize {
    let (mut count, mut way) = (1, None);
    for pair in values.windows(2).rev() {
        let [(op, next), (_, one)] = pair else { break };
        let found = follows(one, next).filter(|_| *op == Op::Plus);
        if found.is_none() || way.is_some_and(|way| found != Some(way)) {
            break;
        }
        way = found;
        count += 1;
    }
    if count > 2 { count } else { 1 }
}

/// The sum of all cells from one to another.
fn sum<'a>(one: &Node<'a>, end: &Node<'a>) -> Node<'a> {
    let mut area = one.clone();
    if let (Node::Place { last, .. }, Node::Place { last: to, .. }) = (&mut area, end) {
        *last = *to;
    }
    Node::Call("SUM", vec![area])
}

/// Excel matches positions, not worksheet row numbers. "Where" is safe
/// only for aligned vectors, including when the formula is copied.
fn aligned(a: &Node<'_>, b: &Node<'_>) -> bool {
    let (
        Node::Place { sheet, first, last },
        Node::Place {
            sheet: other,
            first: from,
            last: to,
        },
    ) = (a, b)
    else {
        return false;
    };
    let column = first.column.is_some()
        && first.column == last.column
        && from.column.is_some()
        && from.column == to.column
        && (first.row, last.row) == (from.row, to.row);
    let row = first.row.is_some()
        && first.row == last.row
        && from.row.is_some()
        && from.row == to.row
        && (first.column, last.column) == (from.column, to.column);
    sheet == other && (column || row)
}

/// A rule that tells functions in words. It has nothing to say about those that it does not know.
type Rule<'n> = fn(&mut Teller<'n>, &str, &[Node<'_>]) -> Told<Option<Said>>;

fn phrase(text: String) -> Told<Option<Said>> {
    let level = Level::Where;
    Ok(Some(Said { text, level }))
}

fn choice(text: String) -> Told<Option<Said>> {
    let level = Level::Choice;
    Ok(Some(Said { text, level }))
}

impl<'n> Teller<'n> {
    fn spend(&mut self, said: Said) -> Told {
        self.left = self.left.checked_sub(said.text.len()).ok_or(Endless)?;
        match said.text.len() <= LONG {
            true => Ok(said),
            false => Err(Endless),
        }
    }

    /// An area that a function looks through, in a form that fits behind other words.
    fn area(&mut self, node: &Node<'_>) -> Told<String> {
        let before = std::mem::replace(&mut self.through, true);
        let said = self.value(node)?;
        self.through = before;
        Ok(said.within(Level::Phrase))
    }

    /// A part as it stands behind or before other words.
    fn part(&mut self, node: &Node<'_>) -> Told<String> {
        Ok(self.value(node)?.within(Level::Phrase))
    }

    fn quote(&mut self, text: &str) -> Said {
        // Spaces inside quotes are data. Count only literal spaces as such.
        let text = text.replace("\"\"", "\"");
        let label = match text.as_str() {
            "\n" | "\r" | "\r\n" => "line break".into(),
            "\t" => "tab".into(),
            " " => "a space".into(),
            t if t.bytes().all(|c| c == b' ') => format!("{} spaces", t.len()),
            _ => {
                let mut literal = String::new();
                for ch in text.chars() {
                    match ch {
                        '\n' => literal.push_str("\\n"),
                        '\r' => literal.push_str("\\r"),
                        '\t' => literal.push_str("\\t"),
                        c if c.is_control() || (c != ' ' && c.is_whitespace()) => {
                            literal.push_str(&c.escape_unicode().to_string())
                        }
                        _ => literal.push(ch),
                    }
                    if literal.len() > QUOTE {
                        literal.push('…');
                        break;
                    }
                }
                format!("“{literal}”")
            }
        };
        atom(label)
    }

    /// Arguments as a list of things.
    fn all(&mut self, nodes: &[Node<'_>], most: Level) -> Told<Vec<String>> {
        let nodes = nodes.iter();
        nodes
            .map(|node| Ok(self.value(node)?.within(most)))
            .collect()
    }

    /// Words before one thing or several.
    fn of(&mut self, words: &str, nodes: &[Node<'_>]) -> Told<Option<Said>> {
        let parts = self.all(nodes, Level::Phrase)?;
        let level = match parts.len() {
            0 => return Ok(None),
            1 => Level::Phrase,
            _ => Level::Where,
        };
        let text = format!("{words} {}", list(parts, "and"));
        Ok(Some(Said { text, level }))
    }

    fn value(&mut self, node: &Node<'_>) -> Told {
        let said = match node {
            Node::Number(number) => atom(*number),
            Node::Text("") => atom("empty text"),
            Node::Text(text) => self.quote(text),
            Node::Flag(flag) => atom(if *flag { "TRUE" } else { "FALSE" }),
            Node::Error(error) if error.eq_ignore_ascii_case("#REF!") => {
                atom("#REF! (a cell that was deleted)")
            }
            Node::Error(error) => atom(*error),
            Node::Array(text) => atom(text.clone()),
            Node::Place { sheet, first, last } => {
                atom(self.namer.place(*sheet, *first, *last, self.through))
            }
            Node::Name { sheet, name } => atom(self.namer.name(*sheet, name)),
            Node::Table(sheet, table) => atom(self.namer.table(*sheet, table)),
            Node::Empty => atom("0"),
            Node::Union(areas) => {
                let text = list(self.all(areas, Level::Phrase)?, "and");
                let level = Level::Where;
                Said { text, level }
            }
            Node::Sign(inner) => match &**inner {
                // Two signs make a number of TRUE or FALSE.
                Node::Sign(value) => return self.value(value),
                _ => Said {
                    text: format!("−{}", self.part(inner)?),
                    level: Level::Sum,
                },
            },
            Node::Percent(inner) => atom(format!("{}%", self.value(inner)?.within(Level::Atom))),
            Node::Pair(..) => return self.chain(node),
            Node::Call(name, nodes) => return self.call(name, nodes),
        };
        self.spend(said)
    }

    /// Values with signs between them. Excel goes from the left to the right, so that each sign
    /// has all the ones before it on its left side.
    fn chain(&mut self, node: &Node<'_>) -> Told {
        let (mut first, mut rest) = (node, Vec::new());
        while let Node::Pair(op, left, right) = first {
            rest.push((*op, &**right));
            first = &**left;
        }
        // The first value is added like those behind a plus.
        rest.push((Op::Plus, first));
        let mut said = None;
        while let Some(&(op, right)) = rest.last() {
            let count = match self.ranges && op == Op::Plus {
                true => neighbours(&rest),
                false => 1,
            };
            let end = rest[rest.len() - count].1;
            rest.truncate(rest.len() - count);
            let area = (count > 1).then(|| sum(right, end));
            let right = area.as_ref().unwrap_or(right);
            said = Some(match said {
                Some(left) => self.pair(op, left, right)?,
                None => self.value(right)?,
            });
        }
        said.ok_or(Endless)
    }

    fn pair(&mut self, op: Op, left: Said, right: &Node<'_>) -> Told {
        let (mark, level, beside) = match op {
            Op::Range => (":", Level::Atom, Level::Atom),
            Op::Cross => {
                let left = left.within(Level::Phrase);
                let right = self.part(right)?;
                return self.spend(Said {
                    text: format!("the part of {left} in {right}"),
                    level: Level::Where,
                });
            }
            Op::Power => (" ^ ", Level::Power, Level::Phrase),
            Op::Times => (" × ", Level::Product, Level::Product),
            Op::Over => (" ÷ ", Level::Product, Level::Power),
            Op::Plus => (" + ", Level::Sum, Level::Product),
            Op::Minus => (" − ", Level::Sum, Level::Product),
            Op::Join => (" & ", Level::Join, Level::Sum),
            _ if self.short => {
                let mark = match op {
                    Op::Is => " = ",
                    Op::IsNot => " <> ",
                    Op::Less => " < ",
                    Op::More => " > ",
                    Op::AtMost => " <= ",
                    _ => " >= ",
                };
                (mark, Level::Test, Level::Join)
            }
            _ => {
                let text = format!("whether {}", self.compare(op, left, right)?);
                let level = Level::Choice;
                return self.spend(Said { text, level });
            }
        };
        // A sum can go on after a sum, but a power after a power needs brackets.
        let own = match op {
            Op::Power => Level::Phrase,
            _ => level,
        };
        let left = match (op, left.level, left.text.starts_with('−')) {
            (Op::Plus | Op::Minus, Level::Sum, _) => left.text,
            // `−2 ^ 2` reads as if the power came first.
            (_, _, true) => left.within(Level::Phrase),
            _ => left.within(own),
        };
        let right = self.value(right)?.within(beside);
        let text = format!("{left}{mark}{right}");
        self.spend(Said { text, level })
    }

    fn compare(&mut self, op: Op, left: Said, right: &Node<'_>) -> Told<String> {
        let left = left.within(Level::Join);
        if *right == Node::Text("") && matches!(op, Op::Is | Op::IsNot) {
            let not = if op == Op::IsNot { "not " } else { "" };
            return Ok(format!("{left} is {not}empty"));
        }
        let words = match op {
            Op::Is => "is",
            Op::IsNot => "is not",
            Op::Less => "is less than",
            Op::More => "is more than",
            Op::AtMost => "is at most",
            _ => "is at least",
        };
        let right = self.value(right)?.within(Level::Join);
        Ok(format!("{left} {words} {right}"))
    }

    /// A part that is true or false.
    fn test(&mut self, node: &Node<'_>) -> Told {
        let known = match node {
            Node::Pair(
                op @ (Op::Is | Op::IsNot | Op::Less | Op::More | Op::AtMost | Op::AtLeast),
                left,
                right,
            ) => {
                let left = self.value(left)?;
                let text = self.compare(*op, left, right)?;
                let level = Level::Test;
                return Ok(Said { text, level });
            }
            Node::Flag(_) => return self.value(node),
            Node::Call(name, nodes) => self.condition(&plain(name).to_ascii_uppercase(), nodes)?,
            _ => None,
        };
        if let Some(said) = known {
            return Ok(said);
        }
        let text = format!("{} is not 0", self.value(node)?.within(Level::Join));
        let level = Level::Test;
        Ok(Said { text, level })
    }

    /// A function that is true or false, behind the word `if`.
    #[inline(never)]
    fn condition(&mut self, name: &str, nodes: &[Node<'_>]) -> Told<Option<Said>> {
        let what = match (name, nodes) {
            ("AND" | "OR", [_, ..]) => {
                let (word, level) = match name {
                    "AND" => (" and ", Level::And),
                    _ => (" or ", Level::Or),
                };
                let tests = nodes
                    .iter()
                    .map(|node| Ok(self.test(node)?.within(Level::Test)));
                let text = tests.collect::<Told<Vec<_>>>()?.join(word);
                return Ok(Some(Said { text, level }));
            }
            ("NOT", [node]) => {
                let text = format!("not ({})", self.test(node)?.text);
                let level = Level::Test;
                return Ok(Some(Said { text, level }));
            }
            ("ISBLANK", [_]) => "is a blank cell",
            ("ISERROR", [_]) => "is an error",
            ("ISERR", [_]) => "is an error other than #N/A",
            ("ISNA", [_]) => "is #N/A",
            ("ISNUMBER", [_]) => "is a number",
            ("ISTEXT", [_]) => "is text",
            ("ISNONTEXT", [_]) => "is not text",
            ("ISLOGICAL", [_]) => "is TRUE or FALSE",
            ("ISFORMULA", [_]) => "holds a formula",
            _ => return Ok(None),
        };
        let text = format!("{} {what}", self.value(&nodes[0])?.within(Level::Join));
        let level = Level::Test;
        Ok(Some(Said { text, level }))
    }

    /// What cells have to be like for a function that takes only some of them.
    fn fits(&mut self, criterion: &Node<'_>) -> Told<String> {
        if let Node::Text(text) = criterion {
            let pattern = text.starts_with(['<', '>', '=']) || text.contains(['*', '?', '~']);
            let word = if pattern { "fits" } else { "is" };
            return Ok(match text.is_empty() {
                true => "is empty".into(),
                false => format!("{word} {}", self.quote(text).text),
            });
        }
        let number = matches!(criterion, Node::Number(_) | Node::Sign(_));
        let word = if number { "is" } else { "fits" };
        Ok(format!("{word} {}", self.part(criterion)?))
    }

    /// Pairs of an area and what its cells have to be like.
    fn conditions(&mut self, nodes: &[Node<'_>]) -> Told<Option<String>> {
        if nodes.is_empty() || !nodes.len().is_multiple_of(2) {
            return Ok(None);
        }
        let mut parts = Vec::new();
        for pair in nodes.chunks(2) {
            let area = self.area(&pair[0])?;
            parts.push(format!("{area} {}", self.fits(&pair[1])?));
        }
        Ok(Some(parts.join(" and ")))
    }

    fn call(&mut self, name: &str, nodes: &[Node<'_>]) -> Told {
        let name = plain(name).to_ascii_uppercase();
        // What a function gets is looked through only where that function does so.
        let through = std::mem::take(&mut self.through);
        let rules: [Rule<'n>; 7] = [
            Self::of_all,
            Self::logic,
            Self::totals,
            Self::forms,
            Self::math_and_dates,
            Self::arrays_and_choices,
            Self::found,
        ];
        let mut said = None;
        for rule in rules {
            if said.is_none() && !self.short {
                said = rule(self, &name, nodes)?;
            }
        }
        let said = match said {
            Some(said) => said,
            None => {
                let parts = nodes.iter().map(|node| match node {
                    Node::Empty => Ok(String::new()),
                    node => Ok(self.value(node)?.within(Level::Choice)),
                });
                let parts = parts.collect::<Told<Vec<_>>>()?;
                atom(format!("{name}({})", parts.join(", ")))
            }
        };
        self.through = through;
        self.spend(said)
    }

    /// Functions that are some words before the things they get.
    #[inline(never)]
    fn of_all(&mut self, name: &str, nodes: &[Node<'_>]) -> Told<Option<Said>> {
        let words = match name {
            "SUM" => "sum of",
            "AVERAGE" => "average of",
            "MEDIAN" => "median of",
            "MIN" => "smallest of",
            "MAX" => "largest of",
            "PRODUCT" => "product of",
            "COUNT" => "number of numbers in",
            "COUNTA" => "number of filled cells in",
            "COUNTBLANK" => "number of empty cells in",
            "STDEV" | "STDEV.S" | "STDEVP" | "STDEV.P" => "standard deviation of",
            "VAR" | "VAR.S" | "VARP" | "VAR.P" => "variance of",
            "ABS" if nodes.len() == 1 => "absolute value of",
            "SQRT" if nodes.len() == 1 => "square root of",
            "LEN" if nodes.len() == 1 => "length of",
            "YEAR" if nodes.len() == 1 => "year of",
            "MONTH" if nodes.len() == 1 => "month of",
            "DAY" if nodes.len() == 1 => "day of",
            "UNIQUE" if nodes.len() == 1 => "different values of",
            // What else it gets says which ends to leave out, 3 stands for both.
            "TRIMRANGE" if !nodes.is_empty() && nodes[1..].iter().all(|n| number(n) == Some(3)) => {
                return self.of("filled part of", &nodes[..1]);
            }
            "_TRO_ALL" => "filled part of",
            "INDIRECT" if nodes.len() == 1 => "cells at the address",
            _ => return Ok(None),
        };
        // How many have a value does not depend on which rows they are.
        self.through = name.starts_with("COUNT");
        let mut said = self.of(words, nodes)?;
        // A scalar prefix can otherwise swallow the following operator:
        // ABS(x)-y must read differently from ABS(x-y).
        if matches!(name, "ABS" | "SQRT" | "LEN" | "YEAR" | "MONTH" | "DAY")
            && let Some(said) = &mut said
        {
            said.level = Level::Where;
        }
        self.through = false;
        Ok(said)
    }

    #[inline(never)]
    fn logic(&mut self, name: &str, nodes: &[Node<'_>]) -> Told<Option<Said>> {
        if let Some(said) = self.condition(name, nodes)? {
            return choice(format!("whether {}", said.text));
        }
        match (name, nodes) {
            ("TRUE" | "FALSE", []) => Ok(Some(atom(name))),
            ("TODAY", []) => Ok(Some(atom("today"))),
            ("NOW", []) => Ok(Some(atom("now"))),
            ("NA", []) => Ok(Some(atom("#N/A"))),
            ("IF", [condition, yes, rest @ ..]) if rest.len() < 2 => {
                let condition = self.test(condition)?.text;
                let yes = self.value(yes)?.within(Level::Or);
                let no = match rest.first() {
                    Some(no) => self.value(no)?.text,
                    None => "FALSE".into(),
                };
                choice(format!("if {condition}: {yes}; otherwise {no}"))
            }
            ("IFS", [_, _, ..]) if nodes.len().is_multiple_of(2) => {
                let mut text = String::new();
                for pair in nodes.chunks(2) {
                    let last = pair[0] == Node::Flag(true);
                    if !text.is_empty() {
                        text.push_str(if last { "; " } else { "; otherwise " });
                    }
                    text.push_str(&match last {
                        true => "otherwise ".into(),
                        false => format!("if {}: ", self.test(&pair[0])?.text),
                    });
                    text.push_str(&self.value(&pair[1])?.within(Level::Or));
                }
                choice(text)
            }
            ("IFERROR" | "IFNA", [value, other]) => {
                let value = self.value(value)?.within(Level::Where);
                let other = self.value(other)?.within(Level::Or);
                let what = if name == "IFNA" { "#N/A" } else { "an error" };
                choice(format!("{value}, or {other} where that is {what}"))
            }
            _ => Ok(None),
        }
    }

    /// Functions that make one number of many.
    #[inline(never)]
    fn totals(&mut self, name: &str, nodes: &[Node<'_>]) -> Told<Option<Said>> {
        match (name, nodes) {
            ("SUBTOTAL", [Node::Number(kind), areas @ ..]) if !areas.is_empty() => {
                let words = [
                    "average of",
                    "number of numbers in",
                    "number of filled cells in",
                    "largest of",
                    "smallest of",
                    "product of",
                    "standard deviation of",
                    "standard deviation of",
                    "sum of",
                    "variance of",
                    "variance of",
                ];
                let kind: usize = kind.parse().unwrap_or_default();
                let words = words.get((kind % 100).wrapping_sub(1));
                let (Some(words), 1..=11 | 101..=111) = (words, kind) else {
                    return Ok(None);
                };
                let without = match kind > 100 {
                    false => "rows that a filter hides",
                    true => "hidden rows",
                };
                match self.of(words, areas)? {
                    Some(said) => phrase(format!("{} without {without}", said.text)),
                    None => Ok(None),
                }
            }
            ("SUMIF" | "AVERAGEIF", [area, criterion, rest @ ..])
                if rest.len() < 2
                    && rest
                        .first()
                        .is_none_or(|values| self.namer.aligned(area, values)) =>
            {
                let word = if name == "SUMIF" { "sum" } else { "average" };
                let values = match rest.first() {
                    Some(values) => self.area(values)?,
                    None => "the cells".into(),
                };
                let area = self.area(area)?;
                let fits = self.fits(criterion)?;
                phrase(format!("{word} of {values} where {area} {fits}"))
            }
            ("SUMIFS" | "AVERAGEIFS" | "MINIFS" | "MAXIFS", [values, conditions @ ..])
                if conditions
                    .iter()
                    .step_by(2)
                    .all(|area| self.namer.aligned(area, values)) =>
            {
                let word = match name {
                    "SUMIFS" => "sum",
                    "AVERAGEIFS" => "average",
                    "MINIFS" => "smallest",
                    _ => "largest",
                };
                let values = self.area(values)?;
                match self.conditions(conditions)? {
                    Some(conditions) => phrase(format!("{word} of {values} where {conditions}")),
                    None => Ok(None),
                }
            }
            ("COUNTIF" | "COUNTIFS", _)
                if nodes
                    .iter()
                    .step_by(2)
                    .skip(1)
                    .all(|area| self.namer.aligned(area, &nodes[0])) =>
            {
                match self.conditions(nodes)? {
                    Some(conditions) => phrase(format!("number of cells where {conditions}")),
                    None => Ok(None),
                }
            }
            ("SUMPRODUCT", [one]) => phrase(format!("sum of {} over all entries", self.part(one)?)),
            ("SUMPRODUCT", [_, _, ..]) => {
                let parts = self.all(nodes, Level::Power)?.join(" × ");
                phrase(format!("sum of ({parts}) over all entries"))
            }
            ("RANK" | "RANK.EQ", [value, area, rest @ ..]) if rest.len() < 2 => {
                let first = match rest.first().map(|order| (order, number(order))) {
                    None | Some((Node::Empty, _) | (_, Some(0))) => "largest",
                    Some((_, Some(_))) => "smallest",
                    Some((_, None)) => return Ok(None),
                };
                let (value, area) = (self.part(value)?, self.area(area)?);
                phrase(format!("rank of {value} among {area}, the {first} first"))
            }
            _ => Ok(None),
        }
    }

    /// Functions that give a value another form.
    #[inline(never)]
    fn forms(&mut self, name: &str, nodes: &[Node<'_>]) -> Told<Option<Said>> {
        let how = match (name, nodes) {
            ("INT", [_]) => "rounded down to a whole number",
            ("TRIM", [_]) => "without extra spaces",
            ("UPPER", [_]) => "in capital letters",
            ("LOWER", [_]) => "in small letters",
            ("PROPER", [_]) => "with a capital at the start of each word",
            // How Excel stores `A1.:E9` and `A1:.E9`.
            ("_TRO_LEADING", [_]) => "without the empty rows and columns at its start",
            ("_TRO_TRAILING", [_]) => "without the empty rows and columns at its end",
            _ => return self.parts(name, nodes),
        };
        phrase(format!("{} {how}", self.part(&nodes[0])?))
    }

    #[inline(never)]
    fn parts(&mut self, name: &str, nodes: &[Node<'_>]) -> Told<Option<Said>> {
        match (name, nodes) {
            ("ROUND" | "ROUNDUP" | "ROUNDDOWN", [value, places]) => {
                let how = match name {
                    "ROUND" => "rounded",
                    "ROUNDUP" => "rounded away from zero",
                    _ => "rounded toward zero",
                };
                let to = match number(places).or((*places == Node::Empty).then_some(0)) {
                    Some(0) => "a whole number".into(),
                    Some(1) => "1 decimal".into(),
                    Some(n @ 2..=15) => format!("{n} decimals"),
                    Some(n @ -9..=-1) => format!("multiples of 1{}", "0".repeat(-n as usize)),
                    _ => format!("{} decimals", self.part(places)?),
                };
                phrase(format!("{} {how} to {to}", self.part(value)?))
            }
            ("MOD", [value, by]) => {
                let (value, by) = (self.part(value)?, self.part(by)?);
                phrase(format!("remainder of {value} ÷ {by}"))
            }
            ("CONCATENATE" | "CONCAT", [_, _, ..]) if nodes.iter().all(scalar) => {
                let text = self.all(nodes, Level::Join)?.join(" & ");
                let level = Level::Join;
                Ok(Some(Said { text, level }))
            }
            ("CHAR", [code]) if matches!(number(code), Some(10 | 13)) => {
                Ok(Some(atom("line break")))
            }
            ("TEXTJOIN", [delim, _ignore, parts @ ..]) if !parts.is_empty() => {
                let delim = self.part(delim)?;
                let items = self.all(parts, Level::Phrase)?;
                phrase(format!("{} joined with {delim}", list(items, "and")))
            }
            ("MID", [value, start, count]) => phrase(format!(
                "{} characters of {} from character {}",
                self.part(count)?,
                self.part(value)?,
                self.part(start)?
            )),
            ("SUBSTITUTE", [value, old, new]) => phrase(format!(
                "{} with {} in place of {}",
                self.part(value)?,
                self.part(new)?,
                self.part(old)?
            )),
            ("REPT", [value, count]) => phrase(format!(
                "{} repeated {} times",
                self.part(value)?,
                self.part(count)?
            )),
            ("FIND" | "SEARCH", [what, value]) => phrase(format!(
                "position of {} in {}",
                self.part(what)?,
                self.part(value)?
            )),
            ("TEXT", [value, Node::Number(format)]) => {
                phrase(format!("{} written as “{format}”", self.part(value)?))
            }
            ("TEXT", [value, Node::Text(format)]) => {
                let format = self.quote(format).text;
                phrase(format!("{} written as {format}", self.part(value)?))
            }
            ("LEFT" | "RIGHT", [value, rest @ ..]) if rest.len() < 2 => {
                let end = if name == "LEFT" { "first" } else { "last" };
                let count = match rest.first() {
                    Some(count) if number(count) != Some(1) => {
                        format!("{} characters", self.part(count)?)
                    }
                    _ => "character".into(),
                };
                phrase(format!("{end} {count} of {}", self.part(value)?))
            }
            ("HYPERLINK", [_, text]) => {
                let text = self.value(text)?.within(Level::Join);
                phrase(format!("link with the text {text}"))
            }
            _ => Ok(None),
        }
    }

    #[inline(never)]
    fn math_and_dates(&mut self, name: &str, nodes: &[Node<'_>]) -> Told<Option<Said>> {
        match (name, nodes) {
            ("POWER", [base, exp]) => {
                let base = self.value(base)?.within(Level::Phrase);
                let exp = self.value(exp)?.within(Level::Phrase);
                Ok(Some(Said {
                    text: format!("{base} ^ {exp}"),
                    level: Level::Power,
                }))
            }
            ("FLOOR" | "FLOOR.MATH" | "FLOOR.PRECISE", [value, rest @ ..]) if rest.len() < 2 => {
                let to = match rest.first() {
                    None | Some(Node::Empty) => "a whole number".into(),
                    Some(sig) => format!("multiples of {}", self.part(sig)?),
                };
                phrase(format!("{} rounded down to {to}", self.part(value)?))
            }
            (
                "CEILING" | "CEILING.MATH" | "CEILING.PRECISE" | "ISO.CEILING",
                [value, rest @ ..],
            ) if rest.len() < 2 => {
                let to = match rest.first() {
                    None | Some(Node::Empty) => "a whole number".into(),
                    Some(sig) => format!("multiples of {}", self.part(sig)?),
                };
                phrase(format!("{} rounded up to {to}", self.part(value)?))
            }
            ("MROUND", [value, mult]) => phrase(format!(
                "{} rounded to the nearest multiple of {}",
                self.part(value)?,
                self.part(mult)?
            )),
            ("TRUNC", [value, rest @ ..]) if rest.len() < 2 => {
                let to = match rest.first() {
                    None | Some(Node::Empty) => "a whole number".into(),
                    Some(places) => match number(places) {
                        Some(0) => "a whole number".into(),
                        Some(1) => "1 decimal".into(),
                        Some(n) if n > 1 => format!("{n} decimals"),
                        _ => format!("{} decimals", self.part(places)?),
                    },
                };
                phrase(format!("{} truncated to {to}", self.part(value)?))
            }
            ("RANDBETWEEN", [low, high]) => phrase(format!(
                "random whole number from {} to {}",
                self.part(low)?,
                self.part(high)?
            )),
            ("EDATE", [start, months]) => phrase(format!(
                "{} shifted by {} months",
                self.part(start)?,
                self.part(months)?
            )),
            ("EOMONTH", [start, months]) => {
                let start = self.part(start)?;
                let text = match number(months) {
                    Some(0) => format!("end of the month of {start}"),
                    _ => format!("end of month {} months from {start}", self.part(months)?),
                };
                phrase(text)
            }
            ("WORKDAY", [start, days]) => phrase(format!(
                "{} working days after {}",
                self.part(days)?,
                self.part(start)?
            )),
            ("NETWORKDAYS", [start, end]) => phrase(format!(
                "working days from {} to {}",
                self.part(start)?,
                self.part(end)?
            )),
            ("DAYS", [end, start]) => phrase(format!(
                "days from {} to {}",
                self.part(start)?,
                self.part(end)?
            )),
            ("DATE", [y, m, d]) => phrase(format!(
                "date {}-{}-{}",
                self.part(y)?,
                self.part(m)?,
                self.part(d)?
            )),
            ("DATEDIF", [start, end, Node::Text(unit)]) => {
                let what = match unit.to_ascii_uppercase().as_str() {
                    "Y" => "whole years",
                    "M" => "whole months",
                    "D" => "days",
                    _ => return Ok(None),
                };
                phrase(format!(
                    "{what} from {} to {}",
                    self.part(start)?,
                    self.part(end)?
                ))
            }
            _ => Ok(None),
        }
    }

    #[inline(never)]
    fn arrays_and_choices(&mut self, name: &str, nodes: &[Node<'_>]) -> Told<Option<Said>> {
        match (name, nodes) {
            ("SORT", [area]) => self.of("sorted values of", std::slice::from_ref(area)),
            ("TRANSPOSE", [area]) => {
                phrase(format!("rows and columns of {} swapped", self.area(area)?))
            }
            ("ANCHORARRAY", [cell]) => phrase(format!("spilled results of {}", self.part(cell)?)),
            ("SINGLE", [inner]) => Ok(Some(self.value(inner)?)),
            ("FILTER", [area, include, rest @ ..]) if rest.len() < 2 => {
                let area = self.area(area)?;
                let include = self.test(include)?.text;
                let other = match rest.first() {
                    None | Some(Node::Empty) => String::new(),
                    Some(other) => {
                        format!(", or {} where none", self.value(other)?.within(Level::Join))
                    }
                };
                phrase(format!("{area} where {include}{other}"))
            }
            ("SWITCH", [expr, rest @ ..]) if rest.len() >= 2 => {
                let expr = self.part(expr)?;
                let mut arms = Vec::new();
                let (pairs, remainder) = rest.as_chunks::<2>();
                for [key, val] in pairs {
                    let key = self.value(key)?.within(Level::Join);
                    let val = self.value(val)?.within(Level::Or);
                    arms.push(format!("if {key}: {val}"));
                }
                if let [default] = remainder {
                    arms.push(format!(
                        "otherwise {}",
                        self.value(default)?.within(Level::Or)
                    ));
                }
                choice(format!("by {expr}: {}", arms.join("; ")))
            }
            ("CHOOSE", [index, choices @ ..]) if !choices.is_empty() => {
                let index = self.part(index)?;
                let parts = self.all(choices, Level::Join)?;
                phrase(format!("choice {index} from {}", list(parts, "or")))
            }
            ("LARGE" | "SMALL", [area, k]) => {
                let which = if name == "LARGE" {
                    "largest"
                } else {
                    "smallest"
                };
                let area = self.area(area)?;
                let rank = match number(k) {
                    Some(1) => format!("{which} of {area}"),
                    Some(2) => format!("2nd {which} of {area}"),
                    Some(3) => format!("3rd {which} of {area}"),
                    Some(n) if n > 3 => format!("{n}th {which} of {area}"),
                    _ => format!("entry {} ({which} first) of {area}", self.part(k)?),
                };
                phrase(rank)
            }
            _ => Ok(None),
        }
    }

    /// Functions that find a value somewhere else.
    #[inline(never)]
    fn found(&mut self, name: &str, nodes: &[Node<'_>]) -> Told<Option<Said>> {
        match (name, nodes) {
            ("GETPIVOTDATA", [field, place, items @ ..]) if items.len().is_multiple_of(2) => {
                let field = self.part(field)?;
                let place = match place {
                    Node::Place { sheet, first, last } => self.namer.address(*sheet, *first, *last),
                    place => self.part(place)?,
                };
                let mut parts = Vec::new();
                for pair in items.chunks(2) {
                    let (name, item) = (self.part(&pair[0])?, self.part(&pair[1])?);
                    parts.push(format!("{name} = {item}"));
                }
                let of = match parts.is_empty() {
                    true => String::new(),
                    false => format!(" for {}", list(parts, "and")),
                };
                let at = aside(&format!(" at {place}"));
                phrase(format!("{field} in the pivot table{at}{of}"))
            }
            ("VLOOKUP" | "HLOOKUP", [value, area, at, rest @ ..]) if rest.len() < 2 => {
                self.lookup(name == "VLOOKUP", value, area, at, rest.first())
            }
            ("XLOOKUP", [value, keys, results, rest @ ..])
                if rest.len() <= 3 && self.namer.aligned(keys, results) =>
            {
                self.xlookup(value, keys, results, rest)
            }
            ("INDEX", [area, rest @ ..]) if matches!(rest.len(), 1 | 2) => self.index(area, rest),
            ("MATCH", [value, area, exact]) if number(exact) == Some(0) => {
                let (value, area) = (self.part(value)?, self.area(area)?);
                phrase(format!("position of {value} in {area}"))
            }
            ("XMATCH", [value, area, rest @ ..])
                if rest.is_empty()
                    || (rest.len() == 1
                        && (matches!(rest[0], Node::Empty) || number(&rest[0]) == Some(0))) =>
            {
                let (value, area) = (self.part(value)?, self.area(area)?);
                phrase(format!("position of {value} in {area}"))
            }
            _ => Ok(None),
        }
    }

    #[inline(never)]
    fn xlookup(
        &mut self,
        value: &Node<'_>,
        keys: &Node<'_>,
        results: &Node<'_>,
        rest: &[Node<'_>],
    ) -> Told<Option<Said>> {
        let mode = match rest.get(1) {
            None | Some(Node::Empty) => Some(0),
            Some(node) => number(node).filter(|n| matches!(n, -1..=2)),
        };
        let Some(mode) = mode else {
            return Ok(None);
        };
        let tail = match rest.get(2) {
            None | Some(Node::Empty) => "",
            Some(node) if matches!(number(node), Some(1 | 2)) => "",
            Some(node) if matches!(number(node), Some(-1 | -2)) => " (from the end)",
            Some(_) => return Ok(None),
        };
        let (results, keys) = (self.area(results)?, self.area(keys)?);
        let value = self.part(value)?;
        let other = match rest.first() {
            None | Some(Node::Empty) => String::new(),
            Some(other) => {
                let other = self.value(other)?.within(Level::Join);
                format!(", or {other} where there is none")
            }
        };
        let cond = match mode {
            0 => format!("where {keys} is {value}"),
            -1 => format!("at {value} or the next smaller entry of {keys}"),
            1 => format!("at {value} or the next larger entry of {keys}"),
            _ => format!("where {keys} fits {value}"),
        };
        phrase(format!("{results} {cond}{tail}{other}"))
    }

    #[inline(never)]
    fn index(&mut self, area: &Node<'_>, rest: &[Node<'_>]) -> Told<Option<Said>> {
        match rest {
            [Node::Call(inner, keys)]
                if plain(inner).eq_ignore_ascii_case("MATCH")
                    && keys.len() == 3
                    && number(&keys[2]) == Some(0)
                    && self.namer.aligned(area, &keys[1]) =>
            {
                let (area, keyed) = (self.area(area)?, self.area(&keys[1])?);
                phrase(format!("{area} where {keyed} is {}", self.part(&keys[0])?))
            }
            [Node::Call(row_fn, row_args), Node::Call(col_fn, col_args)]
                if plain(row_fn).eq_ignore_ascii_case("MATCH")
                    && plain(col_fn).eq_ignore_ascii_case("MATCH")
                    && row_args.len() == 3
                    && col_args.len() == 3
                    && number(&row_args[2]) == Some(0)
                    && number(&col_args[2]) == Some(0) =>
            {
                let area = self.area(area)?;
                let (r_keys, r_val) = (self.area(&row_args[1])?, self.part(&row_args[0])?);
                let (c_keys, c_val) = (self.area(&col_args[1])?, self.part(&col_args[0])?);
                phrase(format!(
                    "{area} at the row where {r_keys} is {r_val} and the column where {c_keys} is {c_val}"
                ))
            }
            [Node::Call(row_fn, row_args), col]
                if plain(row_fn).eq_ignore_ascii_case("MATCH")
                    && row_args.len() == 3
                    && number(&row_args[2]) == Some(0)
                    && !matches!(col, Node::Empty)
                    && number(col) != Some(0) =>
            {
                let (r_keys, r_val) = (self.area(&row_args[1])?, self.part(&row_args[0])?);
                let n = number(col).filter(|&n| n > 0);
                let picked = n.and_then(|n| part(area, n, true));
                if n.is_some() && picked.is_none() && matches!(area, Node::Place { .. }) {
                    return Ok(None);
                }
                match picked {
                    Some(slice) if self.namer.aligned(&slice, &row_args[1]) => {
                        phrase(format!("{} where {r_keys} is {r_val}", self.area(&slice)?))
                    }
                    Some(slice) => phrase(format!(
                        "{} at the row where {r_keys} is {r_val}",
                        self.area(&slice)?
                    )),
                    None => phrase(format!(
                        "column {} of {} at the row where {r_keys} is {r_val}",
                        self.part(col)?,
                        self.area(area)?
                    )),
                }
            }
            [at] if !matches!(at, Node::Empty) && number(at) != Some(0) => {
                let (area, at) = (self.area(area)?, self.part(at)?);
                phrase(format!("entry {at} of {area}"))
            }
            _ => Ok(None),
        }
    }

    /// The value beside a key: in a column of the same row, or in a row of the same column.
    #[inline(never)]
    fn lookup(
        &mut self,
        column: bool,
        value: &Node<'_>,
        area: &Node<'_>,
        at: &Node<'_>,
        near: Option<&Node<'_>>,
    ) -> Told<Option<Said>> {
        // The default is approximate. An expression or reference is not the
        // default: without evaluating it no choice of matching mode is justified.
        let exact = match near {
            None => false,
            Some(Node::Empty) => true,
            Some(Node::Flag(flag)) => !flag,
            Some(Node::Call(name, args))
                if args.is_empty() && name.eq_ignore_ascii_case("FALSE") =>
            {
                true
            }
            Some(Node::Call(name, args))
                if args.is_empty() && name.eq_ignore_ascii_case("TRUE") =>
            {
                false
            }
            Some(Node::Number(text)) => match text.parse::<f64>() {
                Ok(0.0) => true,
                Ok(n) if n.is_finite() => false,
                _ => return Ok(None),
            },
            Some(_) => return Ok(None),
        };
        let n = number(at).filter(|n| *n > 0);
        if n.is_none() && matches!(at, Node::Number(_) | Node::Sign(_) | Node::Empty) {
            return Ok(None);
        }
        let found = n.and_then(|n| Some((part(area, n, column)?, part(area, 1, column)?)));
        // Only an explicit rectangle proves the offset is out of bounds.
        // A table or name can still be described by the ordinal in the call.
        if n.is_some() && found.is_none() && matches!(area, Node::Place { .. }) {
            return Ok(None);
        }
        let (result, key) = match found {
            Some((result, key)) => (self.area(&result)?, self.area(&key)?),
            None => {
                let what = if column { "column" } else { "row" };
                let (at, area) = (self.part(at)?, self.area(area)?);
                (
                    format!("{what} {at} of {area}"),
                    format!("its first {what}"),
                )
            }
        };
        let value = self.part(value)?;
        phrase(match exact {
            true => format!("{result} where {key} is {value}"),
            false => format!("{result} at the last entry of {key} up to {value}"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_are_written_as_one_word_are_told_in_words() {
        let text =
            "tbl_Sales: dueDate − myPDFReport × SAFETY_STOCK + “not_this” ÷ dueDate + Größe_in_cm";
        let names = "tbl sales, due date, my PDF report, safety stock, größe in cm";
        assert_eq!(spoken(text), names);
        // Words, codes and units are none.
        let none = "Total of KPIs in B7:C9 − Q1FY25 × 12 kWh ÷ Qty2024 & GmbH · _x · TODAY(iPhone) + 2010_11";
        assert_eq!(spoken(none), "");
    }

    /// Names each area by its address.
    struct Plain;

    impl Namer for Plain {
        fn place(&mut self, sheet: Option<&str>, first: Corner, last: Corner, _: bool) -> String {
            self.address(sheet, first, last)
        }
        fn address(&mut self, sheet: Option<&str>, first: Corner, last: Corner) -> String {
            let corner = |c: Corner| {
                let column = c.column.map(|c| super::super::packet::letters(c.at));
                let row = c.row.map(|r| (r.at + 1).to_string());
                format!("{}{}", column.unwrap_or_default(), row.unwrap_or_default())
            };
            let whole = first.row.is_none() || first.column.is_none();
            let cells = match first == last && !whole {
                true => corner(first),
                false => format!("{}:{}", corner(first), corner(last)),
            };
            sheet.map_or(cells.clone(), |sheet| format!("{sheet}!{cells}"))
        }
        fn name(&mut self, _: Option<&str>, name: &str) -> String {
            name.to_owned()
        }
    }

    fn words(formula: &str) -> Option<String> {
        say(formula, &mut Plain).map(|said| whole(&said))
    }

    #[test]
    fn the_order_of_calculation_stays() {
        for (formula, expected) in [
            ("B12*C12", "B12 × C12"),
            ("(A1+B1)*C1", "(A1 + B1) × C1"),
            ("A1+B1*C1", "A1 + B1 × C1"),
            ("A1-(B1-C1)", "A1 − (B1 − C1)"),
            ("A1-B1-C1", "A1 − B1 − C1"),
            ("A1/(B1*C1)", "A1 ÷ (B1 × C1)"),
            ("A1/B1*C1", "A1 ÷ B1 × C1"),
            ("-A1^2", "(−A1) ^ 2"),
            ("2^-A1", "2 ^ (−A1)"),
            ("A1+(-5)", "A1 + (−5)"),
            ("-A1+B1", "−A1 + B1"),
            ("+J4-(G4/M4)", "J4 − G4 ÷ M4"),
            ("A1*5%", "A1 × 5%"),
            ("(A1+B1)%", "(A1 + B1)%"),
            ("SUM(B5:B7)/SUM(D5:D7)", "sum of B5:B7 ÷ sum of D5:D7"),
            ("SUM(A1,B1)/2", "(sum of A1 and B1) ÷ 2"),
            ("SUM(A1*B1)", "sum of (A1 × B1)"),
            ("A1=B1", "whether A1 is B1"),
            (
                "(A1=1)*(B1>=2)",
                "(whether A1 is 1) × (whether B1 is at least 2)",
            ),
            ("\"a\"&B1&\"\"\"c\"\"\"", "“a” & B1 & “\"c\"”"),
            ("A1&\" \"&B1&\"  \"", "A1 & a space & B1 & 2 spaces"),
            ("SUM(A:A 3:3)", "sum of (the part of A:A in 3:3)"),
            ("SUM(A1:INDEX(B1:B9,2))", "sum of A1:(entry 2 of B1:B9)"),
        ] {
            assert_eq!(words(formula).as_deref(), Some(expected), "{formula}");
        }
    }

    #[test]
    fn functions_with_a_rule_read_as_words() {
        for (formula, expected) in [
            (
                "IF(D20=0,\"0.0\",C20/D20)",
                "if D20 is 0: “0.0”; otherwise C20 ÷ D20",
            ),
            (
                "IF(AND(A1>0,OR(B1=1,B1=2)),A1,)",
                "if A1 is more than 0 and (B1 is 1 or B1 is 2): A1; otherwise 0",
            ),
            ("ISBLANK(A1)", "whether A1 is a blank cell"),
            ("IF(A1=\"\",1)", "if A1 is empty: 1; otherwise FALSE"),
            (
                "IF(A1,IF(B1,1,2),IF(C1,3,4))",
                "if A1 is not 0: (if B1 is not 0: 1; otherwise 2); otherwise if C1 is not 0: 3; otherwise 4",
            ),
            (
                "IFS(A1=1,\"a\",TRUE,\"b\")",
                "if A1 is 1: “a”; otherwise “b”",
            ),
            (
                "IFERROR(B53/$B$74,0)",
                "B53 ÷ B74, or 0 where that is an error",
            ),
            (
                "VLOOKUP($B$3,Data!$A$1:$JC$506,3,FALSE)",
                "Data!C1:C506 where Data!A1:A506 is B3",
            ),
            (
                "VLOOKUP(B3,A1:C9,2)",
                "B1:B9 at the last entry of A1:A9 up to B3",
            ),
            ("HLOOKUP(B3,A1:C9,4,0)", "A4:C4 where A1:C1 is B3"),
            (
                "VLOOKUP(B3,Items[Part],1,FALSE)",
                "column 1 of Part (the table Items) where its first column is B3",
            ),
            (
                "VLOOKUP(B3,A1:C9,D1,0)",
                "column D1 of A1:C9 where its first column is B3",
            ),
            ("INDEX(C1:C9,MATCH(A1,B1:B9,0))", "C1:C9 where B1:B9 is A1"),
            (
                "SUMIFS(C:C,A:A,\"x\",B:B,\">5\")",
                "sum of C:C where A:A is “x” and B:B fits “>5”",
            ),
            (
                "COUNTIF(H6:H149,E155)/2",
                "(number of cells where H6:H149 fits E155) ÷ 2",
            ),
            (
                "GETPIVOTDATA(\"Sum of X\",Pivot!$A$7,\"Area\",\"North\")",
                "“Sum of X” in the pivot table at Pivot!A7 for “Area” = “North”",
            ),
            (
                "RANK(Q25,(C25:Q25),1)",
                "rank of Q25 among C25:Q25, the smallest first",
            ),
            (
                "SUBTOTAL(109,Big[Size])",
                "sum of Size (the table Big) without hidden rows",
            ),
            (
                "ROUNDDOWN(A2,0)",
                "A2 rounded toward zero to a whole number",
            ),
            (
                "ROUNDUP(A2,0)",
                "A2 rounded away from zero to a whole number",
            ),
            ("ROUND(A2*B2,-3)", "(A2 × B2) rounded to multiples of 1000"),
            (
                "INT((NOW()-E2)/365.25)",
                "((now − E2) ÷ 365.25) rounded down to a whole number",
            ),
            ("TRIMRANGE(A1:F5)", "filled part of A1:F5"),
            ("TRIMRANGE(A1:F5,3,3)", "filled part of A1:F5"),
            // Nothing is left out here, and only empty columns at the left there.
            ("TRIMRANGE(A1:F5,0,0)", "TRIMRANGE(A1:F5, 0, 0)"),
            ("TRIMRANGE(A1:F5,0,1)", "TRIMRANGE(A1:F5, 0, 1)"),
            ("_TRO_ALL(A1:F5)", "filled part of A1:F5"),
            (
                "SUM(_TRO_TRAILING(A:A))",
                "sum of (A:A without the empty rows and columns at its end)",
            ),
            ("_xlfn.CONCAT(A1,CHAR(10),B1)", "A1 & line break & B1"),
            ("NPV(B1,C1:C9)", "NPV(B1, C1:C9)"),
            (
                "Data[[#This Row],[Amount LCY]]",
                "Amount LCY (this row of the table Data)",
            ),
            (
                "Big[[#Totals],[Size]]",
                "Size (the total row of the table Big)",
            ),
            ("Big[[Jan]:[Mar]]", "Jan to Mar (the table Big)"),
            ("Sheet1!#REF!+1", "#REF! (a cell that was deleted) + 1"),
        ] {
            assert_eq!(words(formula).as_deref(), Some(expected), "{formula}");
        }
    }

    #[test]
    fn a_function_keeps_its_name_where_no_rule_fits_it() {
        for (formula, expected) in [
            ("ABS(A1,B1)", "ABS(A1, B1)"),
            ("ABS(A1)-B1", "(absolute value of A1) − B1"),
            ("ABS(A1-B1)", "absolute value of (A1 − B1)"),
            ("CONCATENATE(A1,,B1)", "CONCATENATE(A1, , B1)"),
            (
                "VLOOKUP(A1,B1:D9,4294967296,0)",
                "VLOOKUP(A1, B1:D9, 4294967296, 0)",
            ),
            ("HLOOKUP(A1,B1:D9,2,B2)", "HLOOKUP(A1, B1:D9, 2, B2)"),
            (
                "SUMPRODUCT(B2:C2,B3:C3)",
                "sum of (B2:C2 × B3:C3) over all entries",
            ),
            ("ROUND(A1)", "ROUND(A1)"),
            ("SUBTOTAL(12,A1:A9)", "SUBTOTAL(12, A1:A9)"),
            ("SUBTOTAL(B1,A1:A9)", "SUBTOTAL(B1, A1:A9)"),
            ("RANK(A1,A1:A9,B1)", "RANK(A1, A1:A9, B1)"),
            ("COUNTIFS(A1:A9,1,B1:B9)", "COUNTIFS(A1:A9, 1, B1:B9)"),
            ("IF(A1,1,2,3)", "IF(A1, 1, 2, 3)"),
            ("IFS(A1,1,B1)", "IFS(A1, 1, B1)"),
            ("MATCH(A1,B1:B9)", "MATCH(A1, B1:B9)"),
            ("INDEX(A1:C9,2,3)", "INDEX(A1:C9, 2, 3)"),
            ("MY.FUNCTION(A1,,\"x\")", "MY.FUNCTION(A1, , “x”)"),
            ("SUM()", "SUM()"),
        ] {
            assert_eq!(words(formula).as_deref(), Some(expected), "{formula}");
        }
    }

    #[test]
    fn a_long_formula_has_short_words_or_none() {
        // The function keeps its name in a sentence that would be too long with the words for it.
        let choice = |n: usize| format!("{}0{}", "IF(A1>1,2,".repeat(n), ")".repeat(n));
        let short = words(&choice(15)).unwrap();
        assert!(
            short.starts_with("if A1 is more than 1: 2; otherwise if A1 is"),
            "{short}"
        );
        let long = words(&choice(30)).unwrap();
        assert!(
            long.starts_with("IF(A1 > 1, 2, IF(A1 > 1, 2, IF("),
            "{long}"
        );
        assert!(long.len() <= LONG);
        assert_eq!(words(&choice(60)), None);
        assert_eq!(words(&vec!["A1"; 4000].join("+")), None);
        assert!(words(&vec!["A1"; 100].join("+")).is_some());
        // Nothing is tried again and again for each function around a part that is too long.
        let name = "x".repeat(2 * LONG);
        assert_eq!(
            words(&format!("{}{name}{}", "ABS(".repeat(64), ")".repeat(64))),
            None
        );
    }

    #[test]
    fn asides_inside_of_asides_are_left_out() {
        let said = format!("Cost{} + Tax", aside(&format!(" (see {})", aside("B2"))));
        assert_eq!(whole(&said), "Cost (see B2) + Tax");
        assert_eq!(brief(&said), "Cost + Tax");
        // Signs that stand alone hide the rest at most.
        assert_eq!(brief("a\u{2}b\u{1}c"), "ab");
    }

    #[test]
    fn the_deepest_formulas_fit_on_a_small_stack() {
        let nested = |open: &str, close: &str| format!("{}A1{}", open.repeat(64), close.repeat(64));
        let formulas = [
            nested("ABS(", ")"),
            nested("IF(1,", ")"),
            nested("AND(", ")"),
            nested("ROUND(", ",1)"),
            nested("VLOOKUP(", ",B1:C9,2,0)"),
            nested("SUMIF(B1:B9,", ")"),
            nested("X(", ")"),
            format!("{}A1{}", "(1+".repeat(39), ")".repeat(39)),
            vec!["A1"; 4000].join("+"),
        ];
        let tell = move || {
            formulas
                .iter()
                .map(|f| words(f).is_some())
                .collect::<Vec<_>>()
        };
        let small = std::thread::Builder::new().stack_size(768 << 10);
        let told = small.spawn(tell).unwrap().join().unwrap();
        assert_eq!(
            told,
            [true, true, true, true, false, false, true, true, false]
        );
    }

    #[test]
    fn extended_lookup_rounding_date_text_and_dynamic_functions_read_as_words() {
        for (formula, expected) in [
            (
                "INDEX(B2:D4,MATCH(I2,A2:A4,0),MATCH(D2,B1:D1,0))",
                "B2:D4 at the row where A2:A4 is I2 and the column where B1:D1 is D2",
            ),
            (
                "INDEX(B2:D4,MATCH(I2,A2:A4,0),2)",
                "C2:C4 where A2:A4 is I2",
            ),
            (
                "XLOOKUP(I3,A2:A4,B2:B4,\"Missing\",0,1)",
                "B2:B4 where A2:A4 is I3, or “Missing” where there is none",
            ),
            (
                "XLOOKUP(I3,A2:A4,B2:B4,,0,-1)",
                "B2:B4 where A2:A4 is I3 (from the end)",
            ),
            ("XMATCH(A1,B1:B9)", "position of A1 in B1:B9"),
            (
                "SWITCH(A1,\"A\",1,\"B\",2,0)",
                "by A1: if “A”: 1; if “B”: 2; otherwise 0",
            ),
            (
                "CHOOSE(B1,\"Low\",\"Medium\",\"High\")",
                "choice B1 from “Low”, “Medium” or “High”",
            ),
            ("CEILING.MATH(G2,10)", "G2 rounded up to multiples of 10"),
            ("FLOOR.MATH(G4,50)", "G4 rounded down to multiples of 50"),
            ("MROUND(G3,5)", "G3 rounded to the nearest multiple of 5"),
            ("TRUNC(A1,2)", "A1 truncated to 2 decimals"),
            ("POWER(A1,3)", "A1 ^ 3"),
            ("EDATE(E2,D2)", "E2 shifted by D2 months"),
            ("EOMONTH(E3,0)", "end of the month of E3"),
            ("WORKDAY(E4,90)", "90 working days after E4"),
            ("NETWORKDAYS(A1,B1)", "working days from A1 to B1"),
            ("DATEDIF(A1,B1,\"Y\")", "whole years from A1 to B1"),
            ("TEXTJOIN(\", \",TRUE,A2:A4)", "A2:A4 joined with “, ”"),
            ("TEXT(B2,0)", "B2 written as “0”"),
            ("MID(A1,2,4)", "4 characters of A1 from character 2"),
            ("SUBSTITUTE(A1,\"-\",\"/\")", "A1 with “/” in place of “-”"),
            ("REPT(\"*\",5)", "“*” repeated 5 times"),
            ("LARGE(A1:A9,2)", "2nd largest of A1:A9"),
            ("_xlfn.ANCHORARRAY(B2)", "spilled results of B2"),
            ("_xlfn.SINGLE(A1:A4+0)", "A1:A4 + 0"),
            ("SORT(A2:A5)", "sorted values of A2:A5"),
            ("TRANSPOSE(A1:A4)", "rows and columns of A1:A4 swapped"),
            (
                "FILTER(A2:B9,B2:B9>0,\"none\")",
                "A2:B9 where B2:B9 is more than 0, or “none” where none",
            ),
        ] {
            assert_eq!(words(formula).as_deref(), Some(expected), "{formula}");
        }
    }
}
