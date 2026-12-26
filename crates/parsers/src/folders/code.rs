//! The same for code that quotes its texts: formulas, queries in M and commands in SQL.
use super::{known::*, *};
use crate::workbook::plain;
use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};

#[derive(Clone, Copy, PartialEq)]
enum Language {
    /// Of the cells.
    Formula,
    /// Of a Power BI model.
    Dax,
    /// Of Power Query.
    M,
}

/// What stands between two signs `&`.
#[derive(Clone)]
enum Shape<'a> {
    Text(Range<usize>),
    Name(&'a str),
    /// What a function makes of the text of a name.
    Part(&'a str),
    /// A conditional result or a statically selected collection item.
    Slot(usize),
    Gap,
}

/// Where a joined text goes.
#[derive(Clone, Copy, Default, PartialEq)]
enum Goal<'a> {
    #[default]
    Line,
    /// It is what the query gives.
    Query,
    Step(&'a str),
    /// The code compares it with that, or it is a choice for a parameter. The query itself has no
    /// name here.
    Like(&'a str),
    /// To a function, by its place among the arguments.
    Param(&'a str, usize),
    Slot(usize),
    /// It picks a row by its name: `Source{[Name="Maria"]}`.
    Name,
}

struct Join<'a> {
    pieces: Vec<Shape<'a>>,
    goal: Goal<'a>,
    /// What the function takes that gets it, and whether that can be a part of a path.
    last: Last,
    part: bool,
}
impl Join<'_> {
    /// What this says about the text.
    fn takes(&self) -> Facts {
        let facts = match self.last {
            Last::File => Fact::File.into(),
            Last::Folder => Fact::Folder.into(),
            Last::Unknown => Facts::default(),
        };
        match self.part {
            true => facts.and(Fact::Among.into()),
            false => facts,
        }
    }
}

/// Whether `[Folder Path]`, the column with the folders of files, stands in a comparison.
#[derive(Clone, Copy, Default, PartialEq)]
enum Column {
    #[default]
    Other,
    /// In the text that is open.
    Here,
    /// Before it, so that the text names folders, too.
    Before,
}

/// What stands between two brackets.
struct Frame<'a> {
    /// The pieces of the text that is open, and whether the next word begins another one.
    pieces: Vec<Shape<'a>>,
    fresh: bool,
    goal: Goal<'a>,
    /// Those of the texts around `let` and `if`.
    around: Vec<Goal<'a>>,
    /// Whether a step begins here.
    step: bool,
    /// The function behind whose bracket it stands, what that takes, how many arguments came
    /// before, and the name that is the first one.
    call: &'a str,
    last: Last,
    args: usize,
    first: Option<&'a str>,
    /// The bracket. The record behind a parameter has more texts for it.
    open: char,
    choices: Goal<'a>,
    column: Column,
    /// The word right before.
    word: &'a str,
    /// Whether the next name is the one of a column or a field: `[Price]`, `[Price = 5]`.
    field: bool,
    /// In a record that picks a row of a table: how many names were opened before.
    row: Option<usize>,
    collection: Option<&'a str>,
    lookup: Option<(&'a str, usize)>,
    result: Option<usize>,
    closing: bool,
}
impl<'a> Frame<'a> {
    fn new(goal: Goal<'a>, open: char) -> Self {
        let call = match goal {
            Goal::Param(call, _) => call,
            _ => "",
        };
        let last = match call {
            "File.Contents" => Last::File,
            "Folder.Files" | "Folder.Contents" => Last::Folder,
            _ => Last::Unknown,
        };
        Self {
            pieces: vec![],
            fresh: true,
            goal,
            around: vec![],
            step: false,
            call,
            last,
            args: 0,
            first: None,
            open,
            choices: Goal::Line,
            column: Column::Other,
            word: "",
            field: open == '[',
            row: None,
            collection: None,
            lookup: None,
            result: None,
            closing: false,
        }
    }
    fn piece(&mut self, shape: Shape<'a>) {
        match self.pieces.last_mut().filter(|_| !self.fresh) {
            Some(open) => *open = Shape::Gap,
            None => self.pieces.push(shape),
        }
        self.fresh = false;
    }
}

/// A bracket that continues the current frame.
enum Group {
    /// Nothing but a part of the text that is open.
    Plain,
    /// The same, where a comma stands for the sign `&`.
    Concat,
}

/// Literal record fields and list indices are distinct even if their
/// containers happen to have the same name.
#[derive(Hash, PartialEq, Eq)]
enum Item<'a> {
    Field(&'a str, &'a str),
    Index(&'a str, usize),
}

fn slot(id: usize) -> String {
    format!("\u{1}{id}")
}

/// The texts that some code joins, and its names.
struct Walk<'a> {
    code: &'a str,
    language: Language,
    joins: Vec<Join<'a>>,
    /// The steps of a query and what its functions get, and what it gets as a function itself.
    own: HashSet<&'a str>,
    gets: Vec<&'a str>,
    /// The names of the files and folders that it opens one after the other, and all other names.
    opened: Vec<Range<usize>>,
    named: Vec<Range<usize>>,
    changed: Vec<(Range<usize>, String)>,
    items: HashMap<Item<'a>, usize>,
    slots: usize,
}
impl<'a> Walk<'a> {
    fn new(code: &'a str, language: Language) -> Self {
        let mut walk = Self {
            code,
            language,
            joins: vec![],
            own: HashSet::new(),
            gets: vec![],
            opened: vec![],
            named: vec![],
            changed: vec![],
            items: HashMap::new(),
            slots: 0,
        };
        walk.all();
        walk
    }

    fn add_item(&mut self, name: Item<'a>) -> Goal<'a> {
        let id = self.slots;
        self.slots += 1;
        self.items.insert(name, id);
        Goal::Slot(id)
    }

    fn change(&mut self, place: Range<usize>, last: Last) -> bool {
        let text = path(&self.code[place.clone()], last);
        let changed = matches!(text, Cow::Owned(_));
        if let Cow::Owned(text) = text {
            self.changed.push((place, text));
        }
        changed
    }

    /// The text that is open is complete.
    fn finish(&mut self, frame: &mut Frame<'a>) {
        let last = match frame.column {
            Column::Before => Last::Folder,
            _ => frame.last,
        };
        if frame.column == Column::Here {
            frame.column = Column::Before;
        }
        frame.fresh = true;
        let pieces = std::mem::take(&mut frame.pieces);
        if let [Shape::Name(name) | Shape::Part(name)] = pieces[..]
            && frame.args == 0
        {
            frame.first = Some(name);
        }
        let part = last == Last::Folder && frame.last != last;
        // Only the values of a conditional can supply a folder. Leave
        // the selector, tests and matching labels independent.
        let goal = match frame.result {
            Some(id) if arm(frame.call, frame.args, frame.closing) => Goal::Slot(id),
            _ => frame.goal,
        };
        match &pieces[..] {
            [Shape::Text(at)] if goal == Goal::Name => {
                if !self.change(at.clone(), last) {
                    self.opened.push(at.clone());
                }
            }
            [Shape::Text(at)] if goal == Goal::Line && last == Last::Unknown => {
                self.change(at.clone(), last);
            }
            [Shape::Name(_)] if goal == Goal::Line && last == Last::Unknown => {}
            all if all.iter().all(|piece| matches!(piece, Shape::Gap)) => {}
            _ => self.joins.push(Join {
                pieces,
                goal,
                last,
                part,
            }),
        }
    }

    fn all(&mut self) {
        let code = self.code;
        let m = self.language == Language::M;
        let mut above = Vec::new();
        // A group belongs to the frame that opened it. A nested call
        // suspends that group until it returns. Keep these small markers
        // apart so they cost no frame, and no allocation per call.
        let mut groups: Vec<(usize, Group)> = Vec::new();
        let mut here = Frame::new(Goal::Query, '(');
        let mut at = 0;
        while let Some(c) = code[at..].chars().next() {
            let rest = &code[at..];
            let next = at + c.len_utf8();
            // Behind what a quote opens.
            let behind = |end: usize| (end + 1).min(code.len());
            let mut word = "";
            match c {
                '"' => {
                    let end = quoted(code, next, '"');
                    here.piece(Shape::Text(next..end));
                    at = behind(end);
                }
                '\'' if !m => {
                    let end = quoted(code, next, '\'');
                    self.change(next..end, Last::Unknown);
                    here.piece(Shape::Gap);
                    at = behind(end);
                }
                '#' if m && rest.starts_with("#\"") => {
                    let end = quoted(code, next + 1, '"');
                    word = &code[next + 1..end];
                    // The step behind the choice of a file is named `C:\Data\_prices xlsx`, and
                    // `C:\Data\_prices xlsx1` if there is one of that name.
                    let file = word.rsplit(['\\', '/']).next().unwrap_or_default();
                    let kind = file.rsplit(' ').next().unwrap_or_default();
                    let file = file.starts_with('_') && numbered(kind, ending) && local(word);
                    let place = next + 1..end;
                    let last = if file { Last::File } else { Last::Unknown };
                    if !self.change(place.clone(), last) && !here.field {
                        self.named.push(place);
                    }
                    here.piece(Shape::Name(word));
                    if word == "Folder Path" {
                        here.column = Column::Here;
                    }
                    at = behind(end);
                }
                '/' | '-' if comment(self.language, rest).is_some() => {
                    let end = at + comment(self.language, rest).unwrap_or_default();
                    // Its own signs belong to no path: `/* C:\Data\a.csv */`
                    let text = &code[at + 2..end];
                    let text = text.strip_suffix("*/").unwrap_or(text);
                    self.change(at + 2..at + 2 + text.len(), Last::Unknown);
                    word = here.word;
                    at = end;
                }
                '[' if !m => {
                    here.piece(Shape::Gap);
                    at += column(rest);
                }
                '&' => {
                    here.fresh = true;
                    at = next;
                }
                '(' if here.fresh => {
                    let gets = gets(rest).filter(|_| m);
                    at = match &gets {
                        Some((_, end)) => at + end,
                        None => next,
                    };
                    match gets {
                        Some((names, _)) => {
                            self.own.extend(&names);
                            if here.goal == Goal::Query && self.gets.is_empty() {
                                self.gets = names;
                            }
                        }
                        None => groups.push((above.len(), Group::Plain)),
                    }
                }
                '(' if !m && concat(here.word) => {
                    here.pieces.pop();
                    here.fresh = true;
                    groups.push((above.len(), Group::Concat));
                    at = next;
                }
                ',' | ';' if matches!(groups.last(), Some((depth, Group::Concat)) if *depth == above.len()) =>
                {
                    here.fresh = true;
                    at = next;
                }
                '(' | '[' | '{' => {
                    let goal = match c {
                        '(' => Goal::Param(here.word, 0),
                        '{' if here.goal == here.choices => here.goal,
                        _ => Goal::Line,
                    };
                    let mut inner = Frame::new(goal, c);
                    if c == '(' && choice(inner.call, m) {
                        inner.result = Some(self.slots);
                        self.slots += 1;
                    } else if m && matches!(c, '[' | '{') {
                        if here.fresh
                            && let Goal::Step(name) = here.goal
                        {
                            inner.collection = Some(name);
                            if c == '{' {
                                inner.goal = self.add_item(Item::Index(name, 0));
                            }
                        } else if !here.fresh
                            && let Some(Shape::Name(name)) = here.pieces.last()
                        {
                            inner.lookup = Some((*name, next));
                        }
                    }
                    let row = m && c == '[' && picks(&code[..at]);
                    inner.row = row.then_some(self.opened.len());
                    inner.choices = match c {
                        '[' => std::mem::take(&mut here.choices),
                        '{' => goal,
                        _ => Goal::Line,
                    };
                    above.push(std::mem::replace(&mut here, inner));
                    at = next;
                }
                ')' | ']' | '}'
                    if groups
                        .last()
                        .is_some_and(|(depth, _)| *depth == above.len()) =>
                {
                    groups.pop();
                    here.fresh = false;
                    at = next;
                }
                ')' | ']' | '}' => {
                    at = next;
                    let frame = above.pop().unwrap_or_else(|| Frame::new(Goal::Line, '('));
                    here.closing = true;
                    self.finish(&mut here);
                    let inner = std::mem::replace(&mut here, frame);
                    // `Orders{[Name="Maria"]}[Price]` opens nothing.
                    if let Some(before) = inner.row.filter(|_| !content(&code[next..])) {
                        self.opened.truncate(before);
                    }
                    let texts = inner.call.starts_with("Text.");
                    // `Text.Lower([Folder Path])`
                    let same = inner.column != Column::Other && texts;
                    if same || c == ']' && code[..next].ends_with("[Folder Path]") {
                        here.column = Column::Here;
                    }
                    let item = inner.lookup.and_then(|(owner, start)| {
                        let field = code[start..next - c.len_utf8()].trim();
                        let key = match c {
                            ']' => Item::Field(owner, field),
                            '}' => Item::Index(owner, field.parse().ok()?),
                            _ => return None,
                        };
                        self.items.get(&key).copied()
                    });
                    match (
                        here.pieces.last_mut().filter(|_| !here.fresh),
                        inner.result.or(item),
                    ) {
                        (Some(open), Some(id)) => *open = Shape::Slot(id),
                        // What a function of the file itself gives has its name.
                        (Some(Shape::Name(name)), _) if c == ')' && !name.contains('.') => {}
                        (Some(open), _) => {
                            *open = match inner.first.filter(|_| texts) {
                                Some(name) => Shape::Part(name),
                                None => Shape::Gap,
                            }
                        }
                        (None, _) => here.piece(Shape::Gap),
                    }
                }
                _ if letter(c) => {
                    let end = rest.find(|c| !letter(c) && c != '.');
                    word = &rest[..end.unwrap_or(rest.len())];
                    at += word.len();
                    let dax = self.language == Language::Dax;
                    if dax && ["VAR", "RETURN"].contains(&word.to_uppercase().as_str()) {
                        self.finish(&mut here);
                        (here.goal, here.step) = (Goal::Line, word.len() == 3);
                        word = "";
                    } else if m && KEYWORDS.contains(&word) {
                        self.finish(&mut here);
                        here.column = Column::Other;
                        Self::keyword(word, &mut here);
                        if matches!(word, "as" | "is") {
                            at += kind(&code[at..]);
                        }
                        word = "";
                    } else {
                        here.piece(Shape::Name(word));
                        if !here.field {
                            self.named.push(at - word.len()..at);
                        }
                    }
                }
                _ if c.is_whitespace() => {
                    word = here.word;
                    at = next;
                }
                _ => {
                    let named = matches!(here.pieces[..], [Shape::Name(_)]);
                    let step = here.step && named;
                    self.finish(&mut here);
                    let record = here.open != '(';
                    if c == ',' && record || c == ';' {
                        here.column = Column::Other;
                    }
                    let comma = c == ',' || c == ';';
                    here.args += usize::from(comma);
                    here.goal = match c {
                        // `LET(root, "C:\", root & A1)`
                        _ if comma && named && plain(here.call) == "LET" && here.args % 2 == 1 => {
                            self.own.insert(here.word);
                            Goal::Step(here.word)
                        }
                        // `(name) => "C:\" & name`
                        '=' if code[next..].starts_with('>') => here.goal,
                        '>' if code[..at].ends_with('=') => here.goal,
                        '=' if step => {
                            self.own.insert(here.word);
                            Goal::Step(here.word)
                        }
                        '=' if here.row.is_some() && here.word == "Name" => Goal::Name,
                        '=' if here.open == '['
                            && here.collection.is_some()
                            && !here.word.is_empty() =>
                        {
                            self.add_item(Item::Field(
                                here.collection.unwrap_or_default(),
                                here.word,
                            ))
                        }
                        ',' if here.open == '{' && here.collection.is_some() => self
                            .add_item(Item::Index(here.collection.unwrap_or_default(), here.args)),
                        '=' if !record && !here.word.is_empty() => Goal::Like(here.word),
                        '=' if matches!(here.word, "DefaultValue" | "List") => here.choices,
                        ',' if here.open == '{' => here.choices,
                        ',' if !here.call.is_empty() => Goal::Param(here.call, here.args),
                        _ => Goal::Line,
                    };
                    here.step = c == ',' && !here.around.is_empty();
                    here.field = c == ',' && !here.step && here.open == '[';
                    at = next;
                }
            }
            here.word = word;
        }
        self.finish(&mut here);
        for mut frame in above {
            self.finish(&mut frame);
        }
    }

    /// Where the text behind a word of the language goes.
    fn keyword(word: &str, here: &mut Frame<'a>) {
        if word == "meta" {
            here.choices = match here.goal {
                Goal::Query => Goal::Like(""),
                Goal::Step(name) => Goal::Like(name),
                goal => goal,
            };
        }
        here.goal = match word {
            "let" | "if" => {
                here.around.push(here.goal);
                Goal::Line
            }
            "in" | "else" => here.around.pop().unwrap_or_default(),
            "then" => here.around.last().copied().unwrap_or_default(),
            "as" | "is" | "try" | "otherwise" => here.goal,
            _ => Goal::Line,
        };
        here.step = word == "let";
    }

    /// The code with what is known about its names.
    fn done(mut self, names: &Queries, query: usize) -> Cow<'a, str> {
        if names.tree {
            self.close();
        }
        for join in std::mem::take(&mut self.joins) {
            self.mask(&join, names, query);
        }
        if self.changed.is_empty() {
            return self.code.into();
        }
        self.changed.sort_by_key(|(place, _)| place.start);
        let (mut out, mut done) = (String::with_capacity(self.code.len()), 0);
        for (place, text) in self.changed {
            out.push_str(&self.code[done..place.start]);
            out.push_str(&text);
            done = place.end;
        }
        out.push_str(&self.code[done..]);
        out.into()
    }

    /// Masks the folders that it opens by their names. Power Query names a step like its folder.
    fn close(&mut self) {
        let code = self.code;
        let mut opened = std::mem::take(&mut self.opened);
        opened.retain(|at| {
            let name = &code[at.clone()];
            !ended(name) && name.contains(char::is_alphanumeric)
        });
        let folders: HashSet<&str> = opened.iter().map(|at| &code[at.clone()]).collect();
        let steps = self.named.iter().filter(|at| {
            let name = &code[at.start..at.end];
            self.own.contains(name) && numbered(name, |name| folders.contains(name))
        });
        for at in opened.iter().chain(steps) {
            let folder = match code[..at.start].ends_with('"') {
                true => FOLDER.to_owned(),
                false => format!("#\"{FOLDER}\""),
            };
            self.changed.push((at.clone(), folder));
        }
    }

    fn mask(&mut self, join: &Join<'a>, names: &Queries, query: usize) {
        let code = self.code;
        let text = |piece: &Shape| matches!(piece, Shape::Text(_));
        if !join.pieces.iter().any(text) {
            return;
        }
        let facts = match join.goal {
            Goal::Line | Goal::Name => Facts::default(),
            Goal::Query | Goal::Like("") => names.gives(query),
            Goal::Step(name) | Goal::Like(name) => names.facts(query, name),
            Goal::Param(name, at) => names.handed(query, name, at),
            Goal::Slot(id) => names.facts(query, &slot(id)),
        };
        if let [Shape::Text(at)] = &join.pieces[..]
            && (facts.is_empty() || join.last != Last::Unknown)
        {
            return self.alone(at.clone(), join.last);
        }
        let parts: Vec<_> = join
            .pieces
            .iter()
            .map(|piece| match piece {
                Shape::Text(at) => Part::Text(code[at.clone()].into()),
                Shape::Name(name) => match names.text(query, name) {
                    Some(text) => Part::Text(text.to_string().into()),
                    None => names.facts(query, name).into(),
                },
                Shape::Part(name) => names.facts(query, name).into(),
                Shape::Slot(id) => names.facts(query, &slot(*id)).into(),
                Shape::Gap => Part::GAP,
            })
            .collect();
        let facts = facts.and(join.takes());
        let Some((stands, last)) = place(facts, &parts) else {
            return;
        };
        for (i, change) in changes(&parts, stands, last) {
            if let (Shape::Text(at), Change::Text(text)) = (&join.pieces[i], change) {
                self.changed.push((at.clone(), text));
            }
        }
    }

    /// A text of one piece. Where code takes paths only, a part of one is a path, too.
    fn alone(&mut self, at: Range<usize>, last: Last) {
        let text = &self.code[at.clone()];
        let web = behind(text, "http").is_some() && personal(text).is_none();
        if last == Last::Unknown || web || !text.contains(char::is_alphanumeric) {
            self.change(at, Last::Unknown);
        } else if local(text) {
            self.change(at, last);
        } else if last == Last::Folder {
            self.changed.push((at, FOLDER.to_owned()));
        } else if let Some(folders) = text.rfind(['\\', '/']) {
            self.changed
                .push((at.start..at.start + folders, FOLDER.to_owned()));
        }
    }
}

/// These end a text in M.
const KEYWORDS: [&str; 18] = [
    "and",
    "as",
    "each",
    "else",
    "error",
    "if",
    "in",
    "is",
    "let",
    "meta",
    "not",
    "or",
    "otherwise",
    "section",
    "shared",
    "then",
    "try",
    "type",
];

/// Whether a function of a sheet joins the texts that it gets.
fn concat(name: &str) -> bool {
    let name = plain(name);
    [
        "CONCATENATE",
        "CONCAT",
        "UPPER",
        "LOWER",
        "PROPER",
        "TRIM",
        "CLEAN",
    ]
    .iter()
    .any(|kind| name.eq_ignore_ascii_case(kind))
}

fn choice(name: &str, m: bool) -> bool {
    if m {
        return matches!(name, "Text.Upper" | "Text.Lower" | "Text.Trim");
    }
    let name = plain(name);
    ["SWITCH", "IF", "IFS", "CHOOSE", "IFERROR", "IFNA"]
        .iter()
        .any(|kind| name.eq_ignore_ascii_case(kind))
}

fn arm(name: &str, at: usize, last: bool) -> bool {
    let name = plain(name);
    if name.eq_ignore_ascii_case("SWITCH") {
        at >= 2 && (at.is_multiple_of(2) || last)
    } else if name.eq_ignore_ascii_case("IFS") {
        at % 2 == 1
    } else if name.eq_ignore_ascii_case("IFERROR") || name.eq_ignore_ascii_case("IFNA") {
        true
    } else if name.starts_with("Text.") {
        at == 0
    } else {
        at > 0
    }
}

/// Whether this holds for a name, or without the number that Power Query puts behind the name of
/// a step that is there already: `Maria2`.
fn numbered(name: &str, is: impl Fn(&str) -> bool) -> bool {
    let digits = name.bytes().rev().take(3);
    let digits = digits.take_while(u8::is_ascii_digit).count();
    (0..=digits).any(|n| is(&name[..name.len() - n]))
}

/// Whether a record behind this picks a row, but no table of the workbook: `Source{`.
fn picks(above: &str) -> bool {
    let table = above.trim_end().strip_suffix('{');
    table.is_some_and(|table| !table.trim_end().ends_with("Excel.CurrentWorkbook()"))
}
/// Whether the row that a record picks gives what it holds: `}[Content]`.
fn content(rest: &str) -> bool {
    let row = rest.trim_start().strip_prefix('}');
    let row = row.map(|row| row.trim_start_matches(|c: char| c == '?' || c.is_whitespace()));
    row.is_some_and(|row| row.starts_with("[Content]"))
}

/// The names in `(file as text, optional sheet) =>`, and where the brackets end.
fn gets(code: &str) -> Option<(Vec<&str>, usize)> {
    let end = code.bytes().take(2000).position(|b| b == b')')?;
    let more = code[end + 1..].trim_start();
    let more = match more.strip_prefix("as ") {
        Some(more) => more[kind(more)..].trim_start(),
        None => more,
    };
    let names = code[1..end].split(',').map(|name| {
        let name = name.trim_start();
        let name = name.strip_prefix("optional ").unwrap_or(name).trim_start();
        &name[..name.find(|c| !letter(c)).unwrap_or(name.len())]
    });
    more.starts_with("=>").then(|| (names.collect(), end + 1))
}
/// How long the name of a type is that stands here: `nullable text`.
fn kind(code: &str) -> usize {
    let mut rest = code.trim_start();
    rest = rest.strip_prefix("nullable ").unwrap_or(rest).trim_start();
    code.len() - rest.trim_start_matches(letter).len()
}

/// What the queries of a file say about the names in them.
#[derive(Default)]
pub(crate) struct Queries {
    /// The place of each query among all.
    places: HashMap<String, usize>,
    all: Vec<Query>,
    shared: Routes,
    /// Whether they go through the folders of a person by their names.
    tree: bool,
}
#[derive(Default)]
struct Query {
    title: String,
    /// Its steps and what its functions get. Other queries do not see them.
    own: HashSet<String>,
    gets: Vec<String>,
    /// The names that stand for one text. The one of the query itself is empty.
    texts: HashMap<String, Option<Rc<str>>>,
    routes: Routes,
}
/// Stands before the name of a query. A step can have the same one.
const QUERY: char = '\0';

impl Queries {
    fn new(queries: &[(&str, &str)], language: Language) -> Self {
        let mut names = Self::default();
        let mut walks = vec![];
        for (title, code) in queries {
            let walk = Walk::new(code, language);
            // The parts of a table of a model have the same name.
            let at = *names.places.entry(title.to_string()).or_insert_with(|| {
                names.all.push(Query::default());
                names.all.len() - 1
            });
            let query = &mut names.all[at];
            query.title = format!("{QUERY}{title}");
            query
                .own
                .extend(walk.own.iter().map(|name| name.to_string()));
            query
                .own
                .extend(walk.gets.iter().map(|name| name.to_string()));
            query.gets = walk.gets.iter().map(|name| name.to_string()).collect();
            for join in &walk.joins {
                let name = match join.goal {
                    Goal::Query => "",
                    Goal::Step(name) => name,
                    _ => continue,
                };
                let text = match &join.pieces[..] {
                    [Shape::Text(at)] => Some(code[at.clone()].into()),
                    _ => None,
                };
                let texts = query.texts.entry(name.to_owned());
                texts.and_modify(|known| *known = None).or_insert(text);
            }
            walks.push((at, walk));
        }
        let mut routes: Vec<_> = names.all.iter().map(|_| Routes::default()).collect();
        for (at, walk) in &walks {
            if !names.all[*at].gets.is_empty() {
                routes[*at].result = names.all[*at].title.clone();
            }
            for join in &walk.joins {
                names.keep(*at, walk.code, join, &mut routes[*at]);
            }
        }
        names.shared = solve(&mut routes, &names);
        for (query, routes) in names.all.iter_mut().zip(routes) {
            query.routes = routes;
        }
        names.tree = language == Language::M && tree(queries);
        names
    }

    /// Keep a joined text for `solve`.
    fn keep(&self, query: usize, code: &str, join: &Join, routes: &mut Routes) {
        let bit = |piece: &Shape| match piece {
            Shape::Text(at) => Bit::Text(code[at.clone()].to_owned()),
            Shape::Name(name) => match self.text(query, name) {
                Some(text) => Bit::Known(self.key(query, name), text),
                None => Bit::Names(vec![self.key(query, name)]),
            },
            Shape::Part(name) => Bit::Names(vec![self.key(query, name)]),
            Shape::Slot(id) => Bit::Names(vec![slot(*id)]),
            Shape::Gap => Bit::Gap,
        };
        let bits: Vec<_> = join.pieces.iter().map(bit).collect();
        let takes = join.takes();
        let to = match join.goal {
            Goal::Query => Some(Who::Name(self.all[query].title.clone())),
            Goal::Step(name) => Some(Who::Name(name.to_owned())),
            Goal::Slot(id) => Some(Who::Name(slot(id))),
            Goal::Param(name, at) => self
                .called(query, name)
                .map(|called| Who::Param(called, at)),
            Goal::Like(_) | Goal::Line | Goal::Name => None,
        };
        match &bits[..] {
            [Bit::Names(names)] => names.iter().for_each(|name| {
                routes.add(takes, name);
            }),
            [Bit::Known(name, _)] => {
                routes.add(takes, name);
            }
            [_] => {}
            _ => {
                let mut keep = |to| {
                    let bits = join.pieces.iter().map(bit).collect();
                    routes.keep(Chain { bits, to });
                };
                keep(To::Line);
                if !takes.is_empty() {
                    keep(To::Command(takes));
                }
            }
        }
        if let Some(who) = to {
            routes.keep(Chain {
                bits,
                to: To::Who(who),
            });
        }
    }

    /// The name that `Routes` have for one that stands in a query.
    fn key(&self, query: usize, name: &str) -> String {
        let own = |query: &Query| query.own.contains(name);
        match self.all.get(query).is_some_and(own) || !self.places.contains_key(name) {
            true => name.to_owned(),
            false => format!("{QUERY}{name}"),
        }
    }
    fn facts(&self, query: usize, name: &str) -> Facts {
        let Some(all) = self.all.get(query) else {
            return Facts::default();
        };
        let key = self.key(query, name);
        all.routes.of(&key).and(self.shared.of(&key))
    }
    /// What is known about the text that the query itself gives.
    fn gives(&self, query: usize) -> Facts {
        let query = self.all.get(query);
        query.map_or_else(Facts::default, |query| self.shared.of(&query.title))
    }
    /// The function that a query calls, if it is another query.
    fn called(&self, query: usize, name: &str) -> Option<usize> {
        let key = self.key(query, name);
        self.places.get(key.strip_prefix(QUERY)?).copied()
    }
    /// What is known about an argument in it.
    fn handed(&self, query: usize, name: &str, at: usize) -> Facts {
        let facts = |called: usize| {
            let query = self.all.get(called)?;
            Some(query.routes.of(query.gets.get(at)?))
        };
        let called = self.called(query, name);
        called.and_then(facts).unwrap_or_default()
    }
    /// The text of a name that stands for one.
    fn text(&self, query: usize, name: &str) -> Option<Rc<str>> {
        let own = self.all.get(query)?;
        match own.own.contains(name) {
            true => own.texts.get(name)?.clone(),
            false => self.all[*self.places.get(name)?].texts.get("")?.clone(),
        }
    }
}
impl Scopes for Queries {
    fn shared(&self, _: usize, name: &str) -> bool {
        name.starts_with(QUERY)
    }
    fn whole(&self, name: &str) -> bool {
        let query = name.strip_prefix(QUERY).and_then(|n| self.places.get(n));
        query.is_none_or(|&at| self.all[at].gets.is_empty())
    }
    fn parameter(&self, called: usize, at: usize) -> Option<String> {
        self.all.get(called)?.gets.get(at).cloned()
    }
}

/// Where a text ends that begins at `at`. Two quotes stand for one in it.
fn quoted(code: &str, at: usize, quote: char) -> usize {
    let mut end = at;
    while let Some(n) = code[end..].find(quote) {
        end += n;
        if !code[end + 1..].starts_with(quote) {
            return end;
        }
        end += 2;
    }
    code.len()
}

/// How long the comment is with which some code begins. `--1` is a number in a cell.
fn comment(language: Language, code: &str) -> Option<usize> {
    let line = code.starts_with("//") || code.starts_with("--") && language == Language::Dax;
    let end = match language {
        Language::Formula => return None,
        _ if line => code.find(['\r', '\n']),
        _ if code.starts_with("/*") => code.find("*/").map(|end| end + 2),
        _ => return None,
    };
    Some(end.unwrap_or(code.len()))
}

/// How long the name of a column is: `[[#This Row],[Price]]`. A sign `'` stands before each bracket
/// that belongs to the name.
fn column(code: &str) -> usize {
    let (mut depth, mut sign) = (0, false);
    for (at, c) in code.char_indices() {
        match c {
            _ if sign => sign = false,
            '\'' => sign = true,
            '[' => depth += 1,
            ']' if depth == 1 => return at + 1,
            ']' => depth -= 1,
            _ => {}
        }
    }
    code.len()
}

/// Whether something that the code quotes can hold a path. Most formulas divide with a slash.
fn quotes(mut code: &str) -> bool {
    if code.contains('\\') {
        return true;
    }
    while let Some(at) = memchr::memchr2(b'"', b'\'', code.as_bytes()) {
        let quote = char::from(code.as_bytes()[at]);
        let (text, more) = code[at + 1..]
            .split_once(quote)
            .unwrap_or((&code[at + 1..], ""));
        if may(text) {
            return true;
        }
        code = more;
    }
    false
}

/// A formula of a cell. It names files in texts and in references to other workbooks. Other words
/// can look like a path: `LET(\\Name, 1, …)`.
pub(crate) fn formula(code: &str) -> Cow<'_, str> {
    match quotes(code) {
        true => alone(code, Language::Formula),
        false => code.into(),
    }
}

/// A formula of a Power BI model.
pub(crate) fn dax(code: &str) -> Cow<'_, str> {
    match may(code) {
        true => alone(code, Language::Dax),
        false => code.into(),
    }
}

/// Some code that has no names but its own.
fn alone(code: &str, language: Language) -> Cow<'_, str> {
    let walk = Walk::new(code, language);
    let names = match walk.own.is_empty() && walk.slots == 0 {
        true => Queries::default(),
        false => Queries::new(&[("", code)], language),
    };
    walk.done(&names, 0)
}

/// Whether queries can go through the folders of a person by their names.
fn tree(queries: &[(&str, &str)]) -> bool {
    let calls = |name| queries.iter().any(|(_, code)| code.contains(name));
    let mut codes = queries.iter().map(|(_, code)| code);
    let mut site = || {
        let own = |code: &str, at| personal(&code[at..]).is_some();
        codes.any(|code| code.match_indices("https://").any(|(at, _)| own(code, at)))
    };
    calls("Folder.Contents") || calls("SharePoint.Contents") && site()
}

/// What all queries in M of a file say about their names. `queries` are titles and code.
pub(crate) fn queries(queries: &[(&str, &str)]) -> Queries {
    let paths = |(_, code): &(&str, &str)| may(code) || code.contains("Folder.Contents");
    match queries.iter().any(paths) {
        true => Queries::new(queries, Language::M),
        false => Queries::default(),
    }
}

/// One of these queries.
pub(crate) fn query<'a>(title: &str, code: &'a str, names: &Queries) -> Cow<'a, str> {
    let at = names.places.get(title).copied();
    if at.is_none() && !may(code) && !code.contains("Folder") {
        return code.into();
    }
    Walk::new(code, Language::M).done(names, at.unwrap_or(usize::MAX))
}

/// A command in SQL. The driver for Access writes a database without its ending, which the
/// connection tells.
pub(crate) fn statement<'a>(code: &'a str, connection: &str) -> Cow<'a, str> {
    if !may(code) {
        return code.into();
    }
    let mut named = Cow::Borrowed(code);
    for (_, file) in connection
        .split(';')
        .filter_map(|part| part.split_once('='))
    {
        let file = file.trim().trim_matches('"');
        let Some((database, _)) = file.rsplit_once('.').filter(|(_, end)| ending(end)) else {
            continue;
        };
        if !local(file) || !code.contains(database) {
            continue;
        }
        let short = path(database, Last::File);
        for (open, close) in [('`', '`'), ('"', '"'), ('\'', '\''), ('[', ']')] {
            let from = format!("{open}{database}{close}");
            if named.contains(&from) {
                named = named
                    .replace(&from, &format!("{open}{short}{close}"))
                    .into();
            }
        }
    }
    match named {
        Cow::Borrowed(code) => text(code),
        Cow::Owned(code) => text(&code).into_owned().into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formulas_name_files_without_their_folders() {
        for (from, to) in [
            (
                r#"=HYPERLINK("C:\Users\zebra\a.pdf","Open")"#,
                r#"=HYPERLINK("[folder]\a.pdf","Open")"#,
            ),
            (
                r#"HYPERLINK("C:\Users\zebra\"&B2&"\Maria Zebra\a "&C2&".pdf",B2/C2)"#,
                r#"HYPERLINK("[folder]\"&B2&"\[folder]\a "&C2&".pdf",B2/C2)"#,
            ),
            (
                r#"HYPERLINK("file:///"&A1&"\Slips\a.pdf")"#,
                r#"HYPERLINK("file:///"&A1&"\Slips\a.pdf")"#,
            ),
            (
                r"SUM('C:\Users\O''Neill\[a.xlsx]Plan 1'!$A$1:$A$9)/2",
                r"SUM('[folder]\[a.xlsx]Plan 1'!$A$1:$A$9)/2",
            ),
            (
                "'file:///C:/Users/zebra/a.ods'#$Sheet1.A1",
                "'[folder]/a.ods'#$Sheet1.A1",
            ),
            (
                r#"INDIRECT("'C:\zebra\["&A1&"]Plan'!B2")"#,
                r#"INDIRECT("'[folder]\["&A1&"]Plan'!B2")"#,
            ),
            (
                r#"T1[[#This Row],['[a'']]]&"C:\zebra\a.csv""#,
                r#"T1[[#This Row],['[a'']]]&"[folder]\a.csv""#,
            ),
            (r#""\\server\zebra\"&A1"#, r#""[folder]\"&A1"#),
        ] {
            assert_eq!(formula(from), to, "{from}");
        }
        for s in [
            r#"LET(\\Name,1,\Users\x,2,"a/b")"#,
            r#"IF(A1=0,"",B1/A1)"#,
            r"'Plan A/B'!C1/2",
            r#"TEXT(A1,"yyyy\/mm\/dd")"#,
            r#"HYPERLINK("https://example.com/users/a.pdf")"#,
            r#"HYPERLINK([1]Plan!A1&"\2026\a.pdf")"#,
        ] {
            assert_eq!(formula(s), s);
        }
    }

    #[test]
    fn formulas_of_models_keep_their_comments() {
        let from =
            "-- don't use C:\\zebra\\a.csv\nIF('T'[a] = \"C:\\zebra\\b.csv\", 1) // C:/zebra";
        let to = "-- don't use [folder]\\a.csv\nIF('T'[a] = \"[folder]\\b.csv\", 1) // [folder]";
        assert_eq!(dax(from), to);
    }

    #[test]
    fn queries_name_files_without_their_folders() {
        for (from, to) in [
            (
                r#"let Source = Csv.Document(File.Contents("C:\Users\zebra\a.csv"),[Delimiter=","]) in Source"#,
                r#"let Source = Csv.Document(File.Contents("[folder]\a.csv"),[Delimiter=","]) in Source"#,
            ),
            (
                r#"File.Contents("C:\zebra\prices")"#,
                r#"File.Contents("[folder]\prices")"#,
            ),
            (
                r#"File.Contents("zebra\a.csv")"#,
                r#"File.Contents("[folder]\a.csv")"#,
            ),
            (r#"File.Contents("a.csv")"#, r#"File.Contents("a.csv")"#),
            (
                r#"let v = "%TEMP%\zebra\", s = File.Contents(v & "a.csv") in s"#,
                r#"let v = "[folder]", s = File.Contents(v & "a.csv") in s"#,
            ),
            (
                r#"File.Contents("C:\Users\" & "maria.zebra" & "\a.csv")"#,
                r#"File.Contents("[folder]\" & "[folder]" & "\a.csv")"#,
            ),
            (
                r#"Folder.Files("C:\zebra\a.csv")"#,
                r#"Folder.Files("[folder]")"#,
            ),
            (
                r#"Folder.Contents ("zebra")"#,
                r#"Folder.Contents ("[folder]")"#,
            ),
            (
                r#"Source{[#"Folder Path"="C:\zebra.doc\",Name="a.csv"]}[Content]"#,
                r#"Source{[#"Folder Path"="[folder]",Name="a.csv"]}[Content]"#,
            ),
            (
                r#"Table.SelectRows(Source, each [Folder Path] = "zebra" and [Name] = "a.csv")"#,
                r#"Table.SelectRows(Source, each [Folder Path] = "[folder]" and [Name] = "a.csv")"#,
            ),
            (
                r#"Table.AddColumn(x, "File", each Text.Contains(Text.Lower([Folder Path]), "\zebra\"))"#,
                r#"Table.AddColumn(x, "File", each Text.Contains(Text.Lower([Folder Path]), "[folder]"))"#,
            ),
            (
                r#"Table.AddColumn(Table.SelectRows(x, each [Folder Path] <> "zebra"), "File", each 1)"#,
                r#"Table.AddColumn(Table.SelectRows(x, each [Folder Path] <> "[folder]"), "File", each 1)"#,
            ),
            (
                r#"Table.RenameColumns(#"C:\Users\zebra\_a xlsx", {{"Path", "C:\zebra"}}) // C:\zebra"#,
                r#"Table.RenameColumns(#"[folder]\_a xlsx", {{"Path", "[folder]"}}) // [folder]"#,
            ),
            (
                r#"1 /* C:\zebra\a.csv */ + /*C:/zebra/b.csv*/ 2 //C:/zebra/c.csv"#,
                r#"1 /* [folder]\a.csv */ + /*[folder]/b.csv*/ 2 //[folder]/c.csv"#,
            ),
            (
                r#"SharePoint.Files("https://zebra-my.sharepoint.com/personal/maria", [ApiVersion = 15])"#,
                r#"SharePoint.Files("[folder]", [ApiVersion = 15])"#,
            ),
            (
                r#"Odbc.Query("dsn=x", "SELECT * FROM `C:\zebra\a.accdb`.`T` WHERE a = 1")"#,
                r#"Odbc.Query("dsn=x", "SELECT * FROM `[folder]\a.accdb`.`T` WHERE a = 1")"#,
            ),
        ] {
            assert_eq!(query("", from, &Queries::default()), to, "{from}");
        }
        for s in [
            r#"Text.Split([Folder Path], "\")"#,
            r#"Text.BetweenDelimiters([Folder Path], "\", "-", 1, 0)"#,
            r#"Web.Contents("https://a.com/", [RelativePath = "/users/1/x"])"#,
            r#"each [Folder Path] & "a.csv""#,
            r#"Table.SelectRows(x, each [Folder Path] = "https://a.sharepoint.com/sites/Team/Plans/")"#,
            r#"File.Contents(Path & "\Slips\2026\a.csv")"#,
        ] {
            assert_eq!(query("", s, &Queries::default()), s);
        }
    }

    #[test]
    fn a_name_in_a_query_can_stand_for_a_folder() {
        let all = [
            (
                "Data",
                r#"let p = Base & "\Plans", q = Sheet, r = 1 in File.Contents(p & "\zebra\a.csv")"#,
            ),
            (
                "Base",
                r#"let x = "C:\Users\zebra" meta [IsParameterQuery = true] in x"#,
            ),
            ("Root folder", r#""D:\zebra" meta [Type = "Text"]"#),
            (
                "Sheet",
                r#"Excel.CurrentWorkbook(){[Name = "D:\zebra"]}[Content]"#,
            ),
            (
                "More",
                r#"let p = 1, a = File.Contents(q & "\zebra\a.csv") in File.Contents(#"Root folder" & "\zebra\a.csv")"#,
            ),
        ];
        let names = queries(&all);
        let shown = |i: usize| query(all[i].0, all[i].1, &names).into_owned();
        assert_eq!(
            shown(0),
            r#"let p = Base & "\[folder]", q = Sheet, r = 1 in File.Contents(p & "\[folder]\a.csv")"#
        );
        assert_eq!(
            shown(1),
            r#"let x = "[folder]" meta [IsParameterQuery = true] in x"#
        );
        assert_eq!(
            shown(4),
            r#"let p = 1, a = File.Contents(q & "\zebra\a.csv") in File.Contents(#"Root folder" & "\[folder]\a.csv")"#
        );
    }

    #[test]
    fn a_part_of_a_path_can_have_a_name_in_a_query() {
        // Titles, code, and what of it is shown.
        for all in [
            // The advice for files that several people read.
            &[
                (
                    "User",
                    r#""maria.zebra" meta [IsParameterQuery=true, List={"maria.zebra", "O'Neill"}, DefaultValue="maria.zebra", Type="Text"]"#,
                    r#""[folder]" meta [IsParameterQuery=true, List={"[folder]", "[folder]"}, DefaultValue="[folder]", Type="Text"]"#,
                ),
                (
                    "Name",
                    r#""sales.csv" meta [Type="Text"]"#,
                    r#""sales.csv" meta [Type="Text"]"#,
                ),
                (
                    "Data",
                    r#"Csv.Document(File.Contents("C:\Users\" & User & "\OneDrive\" & Name))"#,
                    r#"Csv.Document(File.Contents("[folder]\" & User & "\[folder]\" & Name))"#,
                ),
            ][..],
            // Steps, a choice, and a path that comes together later.
            &[
                (
                    "Data",
                    r#"let Disk = "D:\", Team = if Old then "Zebra" else "Zebra 2", Path = Disk & Team, File = Path & "\a.csv" in File.Contents(File)"#,
                    r#"let Disk = "[folder]", Team = if Old then "[folder]" else "[folder]", Path = Disk & Team, File = Path & "\a.csv" in File.Contents(File)"#,
                ),
                // Another query has steps with the same names.
                (
                    "Other",
                    r#"let Team = "Zebra", Path = "x" in Table.SelectRows(All, each [Team] = Team)"#,
                    r#"let Team = "Zebra", Path = "x" in Table.SelectRows(All, each [Team] = Team)"#,
                ),
            ],
            &[(
                "Data",
                r#"let a = "C:\Users\zebra\", b = "OneDrive - Zebra\", c = "Plans" in Folder.Files(a & b & c)"#,
                r#"let a = "[folder]", b = "[folder]", c = "[folder]" in Folder.Files(a & b & c)"#,
            )],
            // A drive on its own names nobody.
            &[(
                "Data",
                r#"let a = "D:", b = "%TEMP%", c = "\zebra\a.csv" in {a & c, b & c}"#,
                r#"let a = "D:", b = "%TEMP%", c = "\[folder]\a.csv" in {a & c, b & c}"#,
            )],
            &[(
                "Data",
                r#"let a = "%TEMP%\zebra\", b = "2026" in File.Contents(a & "zebra\plan" & b & ".csv")"#,
                r#"let a = "[folder]", b = "2026" in File.Contents(a & "[folder]\plan" & b & ".csv")"#,
            )],
            // The name of the file goes on in another piece.
            &[(
                "Data",
                r#"let a = "/home/zebra/plan.v2.", b = "D:\zebra\Costs " in {File.Contents(a & "csv"), b & "2026.txt"}"#,
                r#"let a = "[folder]/plan.v2.", b = "[folder]\Costs " in {File.Contents(a & "csv"), b & "2026.txt"}"#,
            )],
            // A function gets it.
            &[
                (
                    "Read",
                    r#"(folder as text, optional name as nullable text) as table => Csv.Document(File.Contents(folder & "\" & name))"#,
                    r#"(folder as text, optional name as nullable text) as table => Csv.Document(File.Contents(folder & "\" & name))"#,
                ),
                (
                    "Data",
                    r#"Read("\\server\zebra", "Zebra\a.csv")"#,
                    r#"Read("[folder]", "[folder]\a.csv")"#,
                ),
            ],
            &[
                (
                    "Root",
                    r#"let Root = "C:\Users\zebra" in Root"#,
                    r#"let Root = "[folder]" in Root"#,
                ),
                (
                    "Data",
                    r#"File.Contents(Text.Trim(Root) & "\Zebra\a.csv")"#,
                    r#"File.Contents(Text.Trim(Root) & "\[folder]\a.csv")"#,
                ),
                (
                    "Files",
                    r#"Table.SelectRows(Folder.Files(Root), each Text.Contains([Folder Path], Person))"#,
                    r#"Table.SelectRows(Folder.Files(Root), each Text.Contains([Folder Path], Person))"#,
                ),
                ("Person", r#""Maria Zebra""#, r#""[folder]""#),
            ],
        ] {
            let code: Vec<_> = all.iter().map(|&(title, from, _)| (title, from)).collect();
            let names = queries(&code);
            for (title, from, to) in all {
                assert_eq!(query(title, from, &names), *to);
            }
        }
    }

    #[test]
    fn a_query_opens_folders_by_their_names() {
        for all in [
            // What Power Query writes for a click on a folder, and for one on a file.
            &[
                (
                    "Data",
                    r##"let S = Folder.Contents("D:\Plans"), #"D:\Plans\_Zebra" = S{[#"Folder Path"="D:\Plans\",Name="Zebra"]}[Content], #"D:\Plans\_a csv1" = S{[#"Folder Path"="D:\Plans\",Name="a.csv"]}[Content] in #"D:\Plans\_Zebra""##,
                    r##"let S = Folder.Contents("[folder]"), #"[folder]" = S{[#"Folder Path"="[folder]",Name="[folder]"]}[Content], #"[folder]\_a csv1" = S{[#"Folder Path"="[folder]",Name="a.csv"]}[Content] in #"[folder]""##,
                ),
                // A table of the workbook has a name, too, and so has a person in a table.
                (
                    "Parts",
                    r#"Table.Distinct(Excel.CurrentWorkbook(){[Name="Zebra"]}[Content])"#,
                    r#"Table.Distinct(Excel.CurrentWorkbook(){[Name="Zebra"]}[Content])"#,
                ),
                (
                    "Price",
                    r#"Orders{[Name="Zebra"]}[Price] & Table.FromRecords({[Name="Zebra"]})"#,
                    r#"Orders{[Name="Zebra"]}[Price] & Table.FromRecords({[Name="Zebra"]})"#,
                ),
            ][..],
            &[
                ("Root", "Sheet{0}[Root]", "Sheet{0}[Root]"),
                (
                    "Data",
                    r#"let Zebra = Folder.Contents(Root){ [Name = "Zebra", Kind = 1] }?[Content]?, File = Zebra{[Name="a.csv"]}[Content] in Zebra"#,
                    r##"let #"[folder]" = Folder.Contents(Root){ [Name = "[folder]", Kind = 1] }?[Content]?, File = #"[folder]"{[Name="a.csv"]}[Content] in #"[folder]""##,
                ),
            ],
            // A column can have the name of a folder, too.
            &[(
                "Data",
                r#"let Data = Folder.Contents(Root){[Name="Data"]}[Content], A = Excel.Workbook(Data{[Name="a.xlsx"]}[Content]){[Item="A"]}[Data], B = [Data = Data, B = let Data = 1, C = Data in C] in {"Data"}"#,
                r##"let #"[folder]" = Folder.Contents(Root){[Name="[folder]"]}[Content], A = Excel.Workbook(#"[folder]"{[Name="a.xlsx"]}[Content]){[Item="A"]}[Data], B = [Data = #"[folder]", B = let #"[folder]" = 1, C = #"[folder]" in C] in {"Data"}"##,
            )],
            // On the site of a person, Power Query names each step like the folder.
            &[
                (
                    "Site",
                    r#""https://zebra-my.sharepoint.com/personal/m_zebra" meta [Type="Text"]"#,
                    r#""[folder]" meta [Type="Text"]"#,
                ),
                (
                    "Data",
                    r##"let S = SharePoint.Contents(Site), Documents1 = S{[Name="Documents"]}[Content], #"M Zebra 20262" = Documents1{[Name="M Zebra 2026"]}[Content], #"a xlsx" = #"M Zebra 20262"{[Name="a.xlsx"]}[Content] in #"a xlsx""##,
                    r##"let S = SharePoint.Contents(Site), #"[folder]" = S{[Name="[folder]"]}[Content], #"[folder]" = #"[folder]"{[Name="[folder]"]}[Content], #"a xlsx" = #"[folder]"{[Name="a.xlsx"]}[Content] in #"a xlsx""##,
                ),
            ],
            // The folders of a team are not local.
            &[(
                "Data",
                r##"let S = SharePoint.Contents("https://a.sharepoint.com/sites/Team"), #"Shared Documents" = S{[Name="Shared Documents"]}[Content] in #"Shared Documents""##,
                r##"let S = SharePoint.Contents("https://a.sharepoint.com/sites/Team"), #"Shared Documents" = S{[Name="Shared Documents"]}[Content] in #"Shared Documents""##,
            )],
        ] {
            let code: Vec<_> = all.iter().map(|&(title, from, _)| (title, from)).collect();
            let names = queries(&code);
            for (title, from, to) in all {
                assert_eq!(query(title, from, &names), *to);
            }
        }
    }

    #[test]
    fn a_nested_call_suspends_the_enclosing_concat() {
        let from =
            r#"HYPERLINK(CONCAT("C:\Users\",(IF(A1="chosen","London","Paris")),"\a.csv"),"Open")"#;
        let to = r#"HYPERLINK(CONCAT("[folder]\",(IF(A1="chosen","[folder]","[folder]")),"\a.csv"),"Open")"#;
        assert_eq!(formula(from), to);
        let plain = r#"CONCAT(("Start"),IF(B1="name","Alice","Bob"),"End")"#;
        assert_eq!(formula(plain), plain);
    }

    #[test]
    fn formulas_that_name_or_join_parts_of_a_path() {
        for (from, to) in [
            (
                r#"HYPERLINK(CONCATENATE("C:\Users\","maria.zebra","\a.csv"),"x")"#,
                r#"HYPERLINK(CONCATENATE("[folder]\","[folder]","\a.csv"),"x")"#,
            ),
            (
                r#"LET(root,"C:\Users\zebra",user,"Zebra",root&"\"&user&"\a.csv")"#,
                r#"LET(root,"[folder]",user,"[folder]",root&"\"&user&"\a.csv")"#,
            ),
            (
                r#"_xlfn.CONCAT("C:\Users\","maria.zebra","\",A2)"#,
                r#"_xlfn.CONCAT("[folder]\","[folder]","\",A2)"#,
            ),
            (
                r#"_xlfn.LET(_xlpm.a,"C:\Users\zebra",_xlpm.b,"Zebra",_xlpm.a&"\"&_xlpm.b&"\a.csv")"#,
                r#"_xlfn.LET(_xlpm.a,"[folder]",_xlpm.b,"[folder]",_xlpm.a&"\"&_xlpm.b&"\a.csv")"#,
            ),
            (
                r#"("C:\Users\"&"zebra")&"\Zebra\"&A1"#,
                r#"("[folder]\"&"[folder]")&"\[folder]\"&A1"#,
            ),
        ] {
            assert_eq!(formula(from), to, "{from}");
        }
        let from = "VAR root = \"C:\\Users\\zebra\"\nRETURN root & \"\\Zebra\\a.csv\"";
        let to = "VAR root = \"[folder]\"\nRETURN root & \"\\[folder]\\a.csv\"";
        assert_eq!(dax(from), to);
    }

    #[test]
    fn commands_name_databases_without_their_folders() {
        let connection = r"DSN=MS Access Database;DBQ=C:\zebra\Shop.mdb;DefaultDir=C:\zebra;";
        for (from, to) in [
            (
                r"SELECT a.b FROM `C:\zebra\Shop.accdb`.a a WHERE a.c = 'x/y'",
                r"SELECT a.b FROM `[folder]\Shop.accdb`.a a WHERE a.c = 'x/y'",
            ),
            (
                r"SELECT * FROM `C:\zebra\Shop`.Orders Orders, `C:\zebra\Other`.b",
                r"SELECT * FROM `[folder]\Shop`.Orders Orders, `[folder]`.b",
            ),
            (
                r"SELECT * FROM [C:\zebra\Shop].[Orders] IN 'C:\zebra\Shop.mdb'",
                r"SELECT * FROM [[folder]\Shop].[Orders] IN '[folder]\Shop.mdb'",
            ),
            (
                r"SELECT * FROM [Excel 12.0;HDR=YES;Database=C:\zebra\a.xlsx].[Plan$]",
                r"SELECT * FROM [Excel 12.0;HDR=YES;Database=[folder]\a.xlsx].[Plan$]",
            ),
        ] {
            assert_eq!(statement(from, connection), to);
        }
    }
}
