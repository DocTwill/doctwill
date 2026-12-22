//! Local paths that a macro puts together. The words name their files and not their folders.
//!
//! `Environ("USERPROFILE") & "\Desktop\" & person & "\" & name & ".xlsx"` is one path, and only all
//! of its pieces together say which of them are folders. Its beginning, its folders and all of it
//! can also come from variables, functions and other procedures, and what the code does with a path
//! says whether it names a file or a folder. The first pass collects the texts that the code joins
//! and where they go. Once it is over, `solve` knows what a variable holds, and then where it stands
//! in a path. The second pass writes the words with that.
use super::{
    lex::{Syntax, Token, Words, identifier},
    values::{HOME, Values},
};
use crate::folders::{self, Change, FOLDER, Last, Piece, Value};
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    rc::Rc,
};

/// What the words show in place of a text or of the value of a constant, by where that stands in
/// the code.
pub(super) type Masks = HashMap<usize, String>;

/// Where a word stands. It is good for as long as its line is read.
pub(super) fn at(raw: &str) -> usize {
    raw.as_ptr() as usize
}

/// What is known about the text of a variable, or about the one that a function gives.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Fact {
    /// It is a local path, or the beginning of one.
    Home = 1,
    /// It ends with a separator.
    Closed = 2,
    /// It has folders of its own, wherever it stands.
    Parted = 4,
    /// It ends like the name of a file.
    Named = 8,
    /// It stands among the folders of a path, or is a part of their names.
    Among = 16,
    /// It is all that follows the beginning of one: a name, or folders above it, too.
    Rest = 32,
    /// It is a part of the last name.
    Ends = 64,
    /// It names a folder as a whole, or a file.
    Folder = 128,
    File = 256,
}
use Fact::{Among, Closed, Ends, File, Folder, Home, Named, Parted, Rest};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Facts(u16);
impl Facts {
    /// What the code does with a text, and not what it is.
    const USE: Self = Self(!(Home as u16 | Closed as u16 | Parted as u16 | Named as u16));
    const WHOLE: Self = Self(Folder as u16 | File as u16);

    pub fn has(self, fact: Fact) -> bool {
        self.0 & fact as u16 != 0
    }
    pub fn is_empty(self) -> bool {
        self.0 == 0
    }
    fn add(&mut self, fact: Fact) {
        self.0 |= fact as u16;
    }
    pub fn and(self, more: Self) -> Self {
        Self(self.0 | more.0)
    }
    /// Those of both.
    pub fn of(self, some: Self) -> Self {
        Self(self.0 & some.0)
    }
    fn without(self, some: Self) -> Self {
        Self(self.0 & !some.0)
    }
}
impl From<Fact> for Facts {
    fn from(fact: Fact) -> Self {
        Self(fact as u16)
    }
}

/// A variable or a function by its name in lower case, or a parameter of another procedure.
#[derive(Clone)]
pub(super) enum Who {
    Name(String),
    Param(usize, usize),
}

/// What the variables of a procedure have to do with local paths.
#[derive(Default)]
pub(super) struct Routes {
    facts: HashMap<String, Facts>,
    /// What the first pass leaves for `solve`, and the texts of its variables.
    chains: Vec<Chain>,
    texts: HashSet<Rc<str>>,
    pub learns: bool,
    /// The name of a function that gets something. What one caller does with its text says nothing
    /// about the one that others get.
    pub result: String,
}
impl Routes {
    pub fn of(&self, name: &str) -> Facts {
        match self.facts.is_empty() {
            true => Facts::default(),
            false => self.facts.get(name).copied().unwrap_or_default(),
        }
    }
    /// Whether that is new.
    fn add(&mut self, facts: Facts, name: &str) -> bool {
        if facts.is_empty() {
            return false;
        }
        let Some(known) = self.facts.get_mut(name) else {
            self.facts.insert(name.to_owned(), facts);
            return true;
        };
        let before = *known;
        *known = before.and(facts);
        *known != before
    }
    /// Move all of it from another place here.
    pub fn take(&mut self, more: &mut Self) {
        for (name, facts) in more.facts.drain() {
            self.add(facts, &name);
        }
        self.chains.append(&mut more.chains);
    }
    /// The code uses the text of a constant again and again.
    fn text(&mut self, text: &str) -> Rc<str> {
        if let Some(known) = self.texts.get(text) {
            return known.clone();
        }
        let text: Rc<str> = text.into();
        self.texts.insert(text.clone());
        text
    }
}

/// Texts that the code joins, and where all of them together go.
struct Chain {
    bits: Vec<Bit>,
    to: To,
}
enum To {
    /// Nowhere that is known.
    Line,
    Who(Who),
    /// To a command, which says what it names.
    Command(Fact),
}
/// One of these texts.
enum Bit {
    Text(String),
    /// A variable or a constant, and the text that it holds here.
    Known(String, Rc<str>),
    /// One of these variables and functions gives it, whole or in part.
    Names(Vec<String>),
    Home,
    Above,
    Gap,
}

/// A piece of a joined text, as the path sees it.
enum Part<'t> {
    Text(Cow<'t, str>),
    Value(Value),
}
impl From<Facts> for Part<'_> {
    fn from(facts: Facts) -> Self {
        Self::Value(Value {
            home: facts.has(Home),
            parted: facts.has(Parted),
            closed: facts.has(Closed),
            named: facts.has(Named),
        })
    }
}
impl Part<'_> {
    const GAP: Self = Self::Value(Value::GAP);
    /// A folder of the person, and the same with the separator behind it.
    const HOME: Self = Self::Value(Value::HOME);
    const ABOVE: Self = Self::Value(Value {
        closed: true,
        ..Value::HOME
    });

    /// Whether it has folders of its own.
    fn parted(&self) -> bool {
        match self {
            Self::Text(text) => text.contains(SEPARATORS),
            Self::Value(value) => value.parted,
        }
    }
    fn piece(&self) -> Piece<'_> {
        match self {
            Self::Text(text) => Piece::Text(text),
            Self::Value(value) => Piece::Value(*value),
        }
    }
}

/// A text without its quotes.
fn unquoted(raw: &str) -> Cow<'_, str> {
    let text = raw.get(1..raw.len() - 1).unwrap_or_default();
    match text.contains('"') {
        true => text.replace("\"\"", "\"").into(),
        false => text.into(),
    }
}
const SEPARATORS: [char; 2] = ['\\', '/'];
/// Folders that belong to the person who runs the macro, by the names of Excel and of Windows.
fn personal(key: &str) -> bool {
    matches!(
        key,
        "curdir" | "specialfolders" | "getspecialfolder" | "expandenvironmentstrings"
    ) || matches!(key, "defaultfilepath" | "startuppath" | "altstartuppath")
        || closed(key)
}
/// Those that Excel gives with a separator behind them.
fn closed(key: &str) -> bool {
    matches!(key, "userlibrarypath" | "templatespath")
}
/// Functions that give the text that they get, or a part of it.
fn passes(key: &str) -> bool {
    matches!(
        key,
        "trim" | "ltrim" | "rtrim" | "ucase" | "lcase" | "strconv" | "cstr" | "cvar" | "replace"
    ) || matches!(key, "left" | "right" | "mid" | "iif" | "choose" | "switch")
}
/// Those of its arguments that it can give.
fn passed<'t, 'a>(t: &'t Words<'a>) -> Vec<&'t Words<'a>> {
    let mut all = list(t[1..].arguments().0);
    let mut at = 0;
    all.retain(|_| {
        at += 1;
        match t.key(0) {
            "iif" | "choose" => at > 1,
            "switch" => at % 2 == 0,
            _ => at == 1,
        }
    });
    all
}
/// Words that no variable has as its name.
fn word(key: &str) -> bool {
    matches!(
        key,
        "true" | "false" | "nothing" | "empty" | "null" | "vbnullstring" | "new" | "not"
    )
}

/// The arguments of a call, without their names.
fn list<'t, 'a>(mut t: &'t Words<'a>) -> Vec<&'t Words<'a>> {
    let mut all = vec![];
    while !t.is_empty() {
        let first = t.first_arg();
        all.push(if first.key(1) == ":=" {
            &first[2..]
        } else {
            first
        });
        t = t.get(first.len() + 1..).unwrap_or_default();
    }
    all
}

/// Where the value ends that begins at `from`: a text, a name with its members and arguments, or
/// something between brackets.
fn value(t: &Words, from: usize) -> usize {
    let mut end = t.after(from).max(from + 1);
    loop {
        end = match t.key(end) {
            "." | "!" if end + 1 < t.len() => end + 2,
            "(" if identifier(t.raw(end - 1)) || t.key(end - 1) == ")" => t.after(end),
            _ => return end,
        }
    }
}

/// Whether brackets stand in so many others that nothing is told about them.
fn deep(t: &Words) -> bool {
    let mut open = 0;
    t.iter().any(|word| {
        match &*word.key {
            "(" => open += 1,
            ")" => open -= 1,
            _ => (),
        }
        open > DEPTH
    })
}
const DEPTH: usize = 32;

/// Go through the texts that the code joins, also between brackets: the pieces of each one.
fn chains<'t, 'a>(t: &'t Words<'a>, each: &mut dyn FnMut(&[&'t Words<'a>])) {
    let mut pieces = vec![];
    let mut i = 0;
    while i < t.len() {
        let end = value(t, i);
        let from = pieces.len();
        add(&t[i..end], &mut pieces);
        for piece in &pieces[from..] {
            within(piece, each);
        }
        i = end;
        if matches!(t.key(i), "&" | "+") && i + 1 < t.len() {
            i += 1;
            continue;
        }
        each(&pieces);
        pieces.clear();
    }
}
/// The same between the brackets of a piece.
fn within<'t, 'a>(piece: &'t Words<'a>, each: &mut dyn FnMut(&[&'t Words<'a>])) {
    if !piece.is_empty() && value(piece, 0) < piece.len() {
        return chains(piece, each);
    }
    let mut i = 0;
    while i < piece.len() {
        if piece.key(i) == "(" {
            chains(piece[i..].arguments().0, each);
        }
        i = piece.after(i).max(i + 1);
    }
}
/// `("C:\" & a) & b` has three pieces, and so has `fso.BuildPath(a, b)`: nothing stands for the
/// separator.
fn add<'t, 'a>(piece: &'t Words<'a>, pieces: &mut Vec<&'t Words<'a>>) {
    if piece.len() < 3 {
        pieces.push(piece);
        return;
    }
    let method = piece.position("buildpath").unwrap_or(piece.len());
    if piece.key(method + 1) == "(" && piece.after(method + 1) == piece.len() {
        let args = piece[method + 1..].arguments().0;
        let above = args.first_arg();
        let name = args.get(above.len() + 1..).unwrap_or_default();
        if !above.is_empty() && !name.is_empty() {
            split(above, pieces);
            pieces.push(&[]);
            return split(name, pieces);
        }
    }
    let inner = piece.arguments().0;
    match inner.is_empty() || piece.after(0) != piece.len() {
        true => pieces.push(piece),
        false => split(inner, pieces),
    }
}
/// All pieces of an expression, or the expression as one of them where it is no joined text.
fn split<'t, 'a>(t: &'t Words<'a>, pieces: &mut Vec<&'t Words<'a>>) {
    let (mut i, from) = (0, pieces.len());
    loop {
        let end = value(t, i);
        add(&t[i..end], pieces);
        match t.key(end) {
            "&" | "+" if end + 1 < t.len() => i = end + 1,
            "" => return,
            _ => break,
        }
    }
    pieces.truncate(from);
    pieces.push(t);
}
fn pieces<'t, 'a>(t: &'t Words<'a>) -> Vec<&'t Words<'a>> {
    let mut pieces = vec![];
    if !t.is_empty() {
        split(t, &mut pieces);
    }
    pieces
}

/// One piece as the code has it.
enum Seen<'t> {
    Text(Cow<'t, str>),
    Known(&'t str, &'t str),
    Name(&'t str),
    /// A function that passes on what it gets: the variables, and whether a local path begins there.
    Passed(Vec<&'t str>, bool),
    Home,
    Above,
    Gap,
}
fn look<'t>(values: &'t Values, t: &'t Words<'_>) -> Seen<'t> {
    let t = match (t.key(0), t.key(1)) {
        ("vba" | "application", ".") => &t[2..],
        _ => t,
    };
    let args = || list(t[1..].arguments().0);
    let number = || t.raw(2).parse::<u32>().ok().filter(|_| t.len() == 4);
    let call = || t.len() > 2 && t.after(1) == t.len();
    match t.key(0) {
        "string literal" if t.len() == 1 => Seen::Text(unquoted(t.raw(0))),
        "vbcrlf" | "vbnewline" | "vbcr" | "vblf" | "vbtab" => Seen::Text("\n".into()),
        "pathseparator" => Seen::Text("\\".into()),
        "chr" | "chrw" => match number().and_then(char::from_u32) {
            Some(c) => Seen::Text(c.to_string().into()),
            None => Seen::Gap,
        },
        "environ" => match &args()[..] {
            [name] if name.len() == 1 && name.key(0) == "string literal" => {
                match folders::of_person(&unquoted(name.raw(0))) {
                    true => Seen::Home,
                    false => Seen::Gap,
                }
            }
            _ => Seen::Home,
        },
        _ if t.iter().any(|word| closed(&word.key)) => Seen::Above,
        _ if t.iter().any(|word| personal(&word.key)) => Seen::Home,
        key if passes(key) && call() => {
            let (mut names, mut home) = (vec![], false);
            for arg in passed(t) {
                let seen = all(values, &pieces(arg));
                for seen in seen.iter().flatten() {
                    match seen {
                        Seen::Name(name) | Seen::Known(name, _) => names.push(*name),
                        Seen::Passed(more, _) => names.extend(more),
                        _ => (),
                    }
                }
                home |= begins(&parts(values, seen));
            }
            Seen::Passed(names, home)
        }
        key if !identifier(t.raw(0)) || word(key) => Seen::Gap,
        key if t.len() == 1 => match values.get(key) {
            Some(text) => Seen::Known(key, text),
            None => Seen::Name(key),
        },
        key if call() => Seen::Name(key),
        _ => Seen::Gap,
    }
}

/// The same for all pieces of a text. Nothing stands for the separator that `BuildPath` adds.
fn all<'t>(values: &'t Values, pieces: &[&'t Words<'_>]) -> Vec<Option<Seen<'t>>> {
    let look = |piece: &&'t Words| (!piece.is_empty()).then(|| look(values, piece));
    pieces.iter().map(look).collect()
}

fn parts<'t>(values: &Values, all: Vec<Option<Seen<'t>>>) -> Vec<Part<'t>> {
    let part = |seen| match seen {
        Seen::Text(text) => Part::Text(text),
        Seen::Known(_, text) => Part::Text(text.into()),
        Seen::Name(name) => values.facts(name).into(),
        Seen::Passed(_, true) | Seen::Home => Part::HOME,
        Seen::Passed(..) | Seen::Gap => Part::GAP,
        Seen::Above => Part::ABOVE,
    };
    between(all.into_iter().map(|seen| seen.map(part)))
}
/// What `BuildPath` puts between two names is the separator that stands before them.
fn between<'t>(parts: impl Iterator<Item = Option<Part<'t>>>) -> Vec<Part<'t>> {
    let mut slash = "\\";
    let each = parts.map(|part| {
        let Some(part) = part else {
            return Part::Text(slash.into());
        };
        if let Part::Text(text) = &part
            && let Some(at) = text.rfind(SEPARATORS)
        {
            slash = if text[at..].starts_with('/') {
                "/"
            } else {
                "\\"
            };
        }
        part
    });
    each.collect()
}

/// Whether a local path begins where these texts do.
fn begins(parts: &[Part]) -> bool {
    let mut begins = String::new();
    for part in parts {
        match part {
            Part::Value(value) if value.home && begins.is_empty() => return true,
            Part::Text(text) => begins.push_str(text),
            _ => break,
        }
    }
    folders::opens(&begins) && !begins.starts_with(HOME)
}
/// Whether they end like the name of a file.
fn ends(parts: &[Part]) -> bool {
    let mut end = String::new();
    for part in parts.iter().rev() {
        match part {
            Part::Text(text) => end.insert_str(0, text),
            Part::Value(value) if end.is_empty() => return value.named,
            _ => break,
        }
    }
    folders::ended(&end)
}

/// Whether a text still names something besides folders.
pub(super) fn names(mask: &str) -> bool {
    mask.replace(FOLDER, "").contains(char::is_alphanumeric)
}

/// Where a text stands in a path.
#[derive(Clone, Copy, PartialEq)]
enum Stands {
    /// The path is all of it, or somewhere in it.
    Alone,
    /// Between folders.
    Among,
    /// Behind them.
    Ends,
}

/// What becomes of joined texts that stand there.
fn changes(parts: &[Part], stands: Stands, last: Last) -> Vec<(usize, Change)> {
    let mut all = Vec::with_capacity(parts.len() + 4);
    if stands != Stands::Alone {
        all.push(Piece::Value(Value::HOME));
        // The separator before it, if it does not begin with one.
        let has = |sign: char| {
            let has = |part: &Part| matches!(part, Part::Text(text) if text.contains(sign));
            parts.iter().any(has)
        };
        if !matches!(parts, [Part::Text(text), ..] if text.starts_with(SEPARATORS)) {
            let slash = has('/') && !has('\\');
            all.push(Piece::Text(if slash { "/" } else { "\\" }));
        }
    }
    let ahead = all.len();
    all.extend(parts.iter().map(Part::piece));
    if stands == Stands::Among {
        all.extend([Piece::Text("\\"), Piece::Value(Value::GAP)]);
    }
    let mut changes = folders::joined(&all, last);
    changes.retain_mut(|(i, _)| {
        let own = *i >= ahead && *i < ahead + parts.len();
        *i = i.wrapping_sub(ahead);
        own
    });
    changes
}

/// How to look at a text of which this is known. An ending on its own stays as it is.
fn place(facts: Facts, parts: &[Part]) -> Option<(Stands, Last)> {
    let last = match (facts.has(Folder), facts.has(File)) {
        // The name of a file is one, whatever else happens to its variable.
        (true, false) if !ends(parts) => Last::Folder,
        (false, true) => Last::File,
        _ => Last::Unknown,
    };
    let file = facts.has(Ends) || facts.has(Rest) || facts.has(File);
    // What has folders of its own only stands among others where nothing speaks of a file.
    let among = facts.has(Among) && !(file && parts.iter().any(Part::parted));
    let stands = if begins(parts) {
        Stands::Alone
    } else if among && !file {
        Stands::Among
    } else if let [Part::Text(text)] = parts
        && folders::is_ending(text)
    {
        return None;
    } else if among {
        // Where all of a text is known, its end says what it is.
        return Some(
            match parts.iter().all(|part| matches!(part, Part::Text(_))) {
                true => (Stands::Ends, Last::Unknown),
                false => (Stands::Among, Last::Unknown),
            },
        );
    } else if facts.has(Ends) {
        return Some((Stands::Ends, Last::File));
    } else if facts.has(Rest) {
        Stands::Ends
    } else {
        Stands::Alone
    };
    Some((stands, last))
}

/// Mask the texts of these pieces.
fn mask(
    values: &Values,
    pieces: &[&Words],
    parts: &[Part],
    stands: Stands,
    last: Last,
    masks: &mut Masks,
) {
    for (i, change) in changes(parts, stands, last) {
        let last = match change {
            Change::Text(text) => {
                masks.insert(at(pieces[i].raw(0)), text);
                continue;
            }
            Change::Ends => Last::File,
            Change::Rest => last,
            Change::Among => Last::Unknown,
        };
        // The texts that a function passes on: `Left("C:\Users", 5)`.
        let piece = pieces[i];
        if passes(piece.key(0)) && piece.after(1) == piece.len() {
            for arg in passed(piece) {
                let pieces = self::pieces(arg);
                let parts = self::parts(values, all(values, &pieces));
                if !begins(&parts) {
                    mask(values, &pieces, &parts, Stands::Ends, last, masks);
                }
            }
        }
    }
}

/// Whether a local path can begin in a statement: in a text, in a variable or in a folder of Excel.
fn may(values: &Values, t: &Words) -> bool {
    t.iter().any(|word| match &*word.key {
        "string literal" => word.raw.contains(['\\', '/', ':', '~', '%']),
        _ if !word.raw.starts_with(char::is_alphabetic) => false,
        key => key == "environ" || personal(key) || !values.facts(key).is_empty(),
    })
}

/// The masks for all texts of a statement.
pub(super) fn masks(values: &Values, t: &Words) -> Masks {
    let mut masks = Masks::new();
    if !may(values, t) || deep(t) {
        return masks;
    }
    chains(t, &mut |pieces| {
        let literal = |piece: &&Words| piece.key(0) == "string literal";
        let known = |piece: &&Words| piece.len() == 1 && values.get(piece.key(0)).is_some();
        let calls = |piece: &&Words| passes(piece.key(0));
        if !pieces
            .iter()
            .any(|piece| literal(piece) || known(piece) || calls(piece))
        {
            return;
        }
        let parts = parts(values, all(values, pieces));
        let stands = Stands::Alone;
        mask(values, pieces, &parts, stands, Last::Unknown, &mut masks);
    });
    commands(t, &mut |fact, t| {
        masks.extend(given(values, t, fact.into()))
    });
    masks
}

/// The masks for an expression that is a path as a whole.
pub(super) fn path(values: &Values, t: &Words, last: Last) -> Masks {
    let facts = match last {
        Last::File => File.into(),
        Last::Folder => Folder.into(),
        Last::Unknown => Facts::default(),
    };
    given(values, t, facts)
}

/// The masks for a text that goes to a variable, to a parameter or to a command of which this is
/// known.
pub(super) fn given(values: &Values, t: &Words, facts: Facts) -> Masks {
    let mut masks = Masks::new();
    let pieces = pieces(t);
    let parts = parts(values, all(values, &pieces));
    // What stands for the whole line does not hold for this path.
    for (piece, part) in pieces.iter().zip(&parts) {
        if let Part::Text(text) = part
            && !piece.is_empty()
        {
            masks.insert(at(piece.raw(0)), text.to_string());
        }
    }
    if let Some((stands, last)) = place(facts, &parts) {
        mask(values, &pieces, &parts, stands, last, &mut masks);
    }
    masks
}

/// Keep the texts that a statement joins for `solve`.
fn keep(values: &Values, pieces: &[&Words], to: To, routes: &mut Routes) {
    let owned = |names: Vec<&str>| names.into_iter().map(str::to_owned).collect();
    let bit = |seen| match seen {
        // The separator that `BuildPath` adds is found again later.
        None => Bit::Text(String::new()),
        Some(Seen::Text(text)) => Bit::Text(text.into_owned()),
        Some(Seen::Known(name, text)) => Bit::Known(name.to_owned(), routes.text(text)),
        Some(Seen::Name(name)) => Bit::Names(vec![name.to_owned()]),
        Some(Seen::Passed(names, false)) if !names.is_empty() => Bit::Names(owned(names)),
        Some(Seen::Passed(_, true) | Seen::Home) => Bit::Home,
        Some(Seen::Above) => Bit::Above,
        Some(Seen::Passed(..) | Seen::Gap) => Bit::Gap,
    };
    let bits: Vec<_> = all(values, pieces).into_iter().map(bit).collect();
    let chain = Chain { bits, to };
    match &chain.to {
        // A text without a variable says all at once.
        To::Who(Who::Name(name)) if !chain.names() => {
            let facts = chain.text(&|_| Facts::default());
            routes.add(facts, name);
        }
        To::Line | To::Command(_) if !chain.names() => (),
        _ => routes.chains.push(chain),
    }
}

/// Collect what a statement says about the variables in its texts.
pub(super) fn collect(values: &Values, t: &Words, routes: &mut Routes) {
    let joins = |word: &Token| matches!(&*word.key, "&" | "+" | "buildpath");
    let joins = t.iter().any(joins);
    if deep(t) {
        return;
    }
    let mut each = |pieces: &[&Words]| {
        // `"Hello " & name` is no path. One begins with a variable or has a separator.
        let mut begun = false;
        for piece in pieces {
            let text = piece.len() == 1 && piece.key(0) == "string literal";
            let sign = |raw: &str| raw.contains(SEPARATORS) || raw.contains([':', '%', '~']);
            let name = !piece.is_empty() && !text;
            if name && begun {
                return keep(values, pieces, To::Line, routes);
            }
            begun |= name || piece.is_empty() || sign(piece.raw(0));
        }
        // `folder & "\a.xlsx"`
        if let [name, text, ..] = pieces
            && let Seen::Name(name) = look(values, name)
            && let Seen::Text(text) = look(values, text)
            && text.starts_with(SEPARATORS)
        {
            routes.add(Folder.into(), name);
        }
    };
    if joins {
        chains(t, &mut each);
    }
    commands(t, &mut |fact, t| match look(values, t) {
        Seen::Name(name) | Seen::Known(name, _) => {
            routes.add(fact.into(), name);
        }
        _ => keep(values, &pieces(t), To::Command(fact), routes),
    });
}

/// Collect what is said by the text of an expression that goes to a variable or to a parameter.
pub(super) fn learn(values: &Values, t: &Words, to: Who, routes: &mut Routes) {
    let number = |raw: &str| raw.starts_with(|c: char| c.is_ascii_digit());
    if t.len() == 1 && (word(t.key(0)) || number(t.raw(0))) || deep(t) {
        return;
    }
    keep(values, &pieces(t), To::Who(to), routes);
}

/// Which arguments of a command are the paths of files and of folders.
fn takes(key: &str) -> &'static [(usize, Fact)] {
    match key {
        "kill" | "open" | "opentext" | "openxml" | "opendatabase" | "saveas" | "saveas2" => {
            &[(0, File)]
        }
        "savecopyas" | "deletefile" | "fileexists" | "getfile" | "opentextfile" => &[(0, File)],
        "createtextfile" | "loadfromfile" | "savetofile" | "loadpicture" => &[(0, File)],
        "filelen" | "filedatetime" | "setattr" | "addpicture" | "copyfile" => &[(0, File)],
        "movefile" => &[(0, File)],
        "filecopy" => &[(0, File), (1, File)],
        "exportasfixedformat" | "savepicture" => &[(1, File)],
        "mkdir" | "rmdir" | "chdir" | "folderexists" | "getfolder" => &[(0, Folder)],
        "createfolder" | "deletefolder" | "copyfolder" | "movefolder" => &[(0, Folder)],
        _ => &[],
    }
}
/// The paths that the commands of a statement get.
fn commands<'t, 'a>(t: &'t Words<'a>, found: &mut dyn FnMut(Fact, &'t Words<'a>)) {
    let mut found = |fact: Fact, t: &'t Words<'a>| {
        let end = t.position("for").unwrap_or(t.len());
        let (inner, rest) = t.arguments();
        found(fact, if rest.is_empty() { inner } else { &t[..end] });
    };
    for (i, word) in t.iter().enumerate() {
        let key = &*word.key;
        if t.key(i + 1) == ":=" {
            if key == "filename" {
                found(File, t[i + 2..].first_arg());
            }
            continue;
        }
        let args = match t.key(i + 1) {
            "(" => t[i + 1..].arguments().0,
            _ => t.get(i + 1..).unwrap_or_default(),
        };
        for &(place, fact) in takes(key) {
            if let Some(arg) = list(args).get(place).filter(|arg| !arg.is_empty()) {
                found(fact, arg);
            }
        }
        let owner = || i.checked_sub(2).map_or("", |at| t.key(at));
        if args.is_empty() {
        } else if key == "dir" && args.position("vbdirectory").is_some() {
            found(Folder, args.first_arg());
        } else if key == "add" && owner() == "attachments"
            || key == "insert" && owner() == "pictures"
        {
            found(File, args.first_arg());
        }
    }
}

impl Chain {
    /// Whether something in it has a name.
    fn names(&self) -> bool {
        let named = |bit| matches!(bit, &Bit::Names(_) | &Bit::Known(..));
        self.bits.iter().any(named)
    }
    fn parts(&self, of: &dyn Fn(&str) -> Facts) -> Vec<Part<'_>> {
        let part = |bit| match bit {
            &Bit::Text(ref text) if text.is_empty() && self.bits.len() > 1 => None,
            Bit::Text(text) => Some(Part::Text(text.into())),
            Bit::Known(_, text) => Some(Part::Text((&**text).into())),
            Bit::Names(names) => {
                let all = names.iter().fold(Facts::default(), |all, n| all.and(of(n)));
                Some(all.into())
            }
            Bit::Home => Some(Part::HOME),
            Bit::Above => Some(Part::ABOVE),
            Bit::Gap => Some(Part::GAP),
        };
        between(self.bits.iter().map(part))
    }

    /// What its text is, by what is known about its variables.
    fn text(&self, of: &dyn Fn(&str) -> Facts) -> Facts {
        let (parts, mut facts) = (self.parts(of), Facts::default());
        if begins(&parts) {
            facts.add(Home);
        }
        if parts.iter().any(Part::parted) {
            facts.add(Parted);
        }
        let closed = match self.bits.last() {
            Some(Bit::Text(text)) => text.ends_with(SEPARATORS),
            Some(Bit::Known(_, text)) => text.ends_with(SEPARATORS),
            Some(Bit::Names(names)) => names.iter().any(|name| of(name).has(Closed)),
            last => matches!(last, Some(Bit::Above)),
        };
        if closed {
            facts.add(Closed);
        }
        if ends(&parts) {
            facts.add(Named);
        }
        facts
    }
    /// What follows for its variables, by what is known about all of it.
    fn uses(&self, all: Facts, of: &dyn Fn(&str) -> Facts) -> Vec<(Fact, &str)> {
        let (parts, mut found) = (self.parts(of), vec![]);
        let mut each = |stands: Stands, last: Last, turn: &dyn Fn(Fact) -> Option<Fact>| {
            for (i, change) in changes(&parts, stands, last) {
                let fact = match &change {
                    Change::Text(text) if !text.contains(FOLDER) => continue,
                    Change::Text(text) if names(text) => Ends,
                    Change::Text(_) | Change::Among => Among,
                    Change::Rest => Rest,
                    Change::Ends => Ends,
                };
                let Some(fact) = turn(fact) else {
                    continue;
                };
                match &self.bits[i] {
                    Bit::Names(names) => found.extend(names.iter().map(|name| (fact, &**name))),
                    Bit::Known(name, text) if !folders::local(text) => found.push((fact, name)),
                    _ => (),
                }
            }
        };
        if let To::Line = self.to {
            each(Stands::Alone, Last::Unknown, &Some);
            for (i, bits) in self.bits.windows(2).enumerate() {
                if let ([Bit::Names(names), _], Part::Text(text)) = (bits, &parts[i + 1])
                    && text.starts_with(SEPARATORS)
                {
                    found.extend(names.iter().map(|name| (Folder, &**name)));
                }
            }
            return found;
        }
        // What names a folder as a whole has another one behind its last separator, and a file its
        // name.
        if begins(&parts)
            || self.bits.len() == 1 && all.of(Facts::USE.without(Facts::WHOLE)).is_empty()
        {
            if all.has(Folder) && !ends(&parts) {
                each(Stands::Alone, Last::Folder, &|fact| {
                    (fact == Among).then_some(Among)
                });
            }
            if all.has(File) {
                each(Stands::Alone, Last::Unknown, &|fact| {
                    (fact == Rest).then_some(Ends)
                });
            }
        } else if let Some((stands, last)) = place(all.without(Facts::WHOLE), &parts)
            && stands != Stands::Alone
        {
            each(stands, last, &Some);
        }
        // Another name for the same text.
        if let [Bit::Names(names)] = &self.bits[..] {
            for fact in [Among, Rest, Ends, Folder, File] {
                if all.has(fact) {
                    found.extend(names.iter().map(|name| (fact, &**name)));
                }
            }
        }
        found
    }
}

/// Who sees which names. `solve` asks it.
pub(super) trait Scopes {
    /// Whether a name of the procedure `at` belongs to all of them.
    fn shared(&self, at: usize, name: &str) -> bool;
    /// Whether what one of them does with the text of a function says something about it. Where the
    /// function gets something, others can get other texts.
    fn whole(&self, name: &str) -> bool;
    fn parameter(&self, called: usize, at: usize) -> Option<String>;
}

/// Draw all conclusions from what the first pass has collected in each procedure. What all of them
/// see is the same for all of them.
pub(super) fn solve(routes: &mut [Routes], scopes: &impl Scopes) -> Routes {
    let mut all = Routes::default();
    for (at, routes) in routes.iter().enumerate() {
        for (name, &facts) in &routes.facts {
            if scopes.shared(at, name) {
                share(&mut all, name, facts, scopes);
            }
        }
    }
    let chains: Vec<_> = routes
        .iter_mut()
        .map(|routes| std::mem::take(&mut routes.chains))
        .collect();
    let of = |routes: &[Routes], all: &Routes, at: usize, who: &Who| match who {
        Who::Name(name) => routes[at].of(name).and(all.of(name)),
        Who::Param(called, place) => {
            let name = scopes.parameter(*called, *place);
            let of = |routes: &Routes| name.map(|name| routes.of(&name));
            routes.get(*called).and_then(of).unwrap_or_default()
        }
    };
    // First what the texts are. Each round goes one step further.
    for _ in 0..ROUNDS {
        let mut more = false;
        for (at, chains) in chains.iter().enumerate() {
            for chain in chains {
                let To::Who(who) = &chain.to else {
                    continue;
                };
                let known = |name: &str| routes[at].of(name).and(all.of(name));
                let facts = chain.text(&known);
                more |= tell(routes, &mut all, at, who, facts, scopes);
            }
        }
        if !more {
            break;
        }
    }
    // Then where they stand.
    let mut done: Vec<Vec<Facts>> = chains
        .iter()
        .map(|c| vec![Facts::default(); c.len()])
        .collect();
    for round in 0..ROUNDS {
        let mut more = false;
        for (at, chains) in chains.iter().enumerate() {
            for (i, chain) in chains.iter().enumerate() {
                let facts = match &chain.to {
                    To::Who(Who::Name(name)) if *name == routes[at].result => continue,
                    To::Who(who) => of(routes, &all, at, who).of(Facts::USE),
                    To::Command(fact) => (*fact).into(),
                    To::Line => Facts::default(),
                };
                let once = round == 0 && !matches!(chain.to, To::Who(_));
                if !once && facts.without(done[at][i]).is_empty() {
                    continue;
                }
                done[at][i] = facts;
                let known = |name: &str| routes[at].of(name).and(all.of(name));
                for (fact, name) in chain.uses(facts, &known) {
                    let who = Who::Name(name.to_owned());
                    more |= tell(routes, &mut all, at, &who, fact.into(), scopes);
                }
            }
        }
        if !more {
            break;
        }
    }
    all
}
const ROUNDS: usize = 32;

fn share(all: &mut Routes, name: &str, facts: Facts, scopes: &impl Scopes) -> bool {
    let facts = match facts.of(Facts::USE).is_empty() || scopes.whole(name) {
        true => facts,
        false => facts.without(Facts::USE),
    };
    all.add(facts, name)
}
/// Add what is known now, and whether it is new.
fn tell(
    routes: &mut [Routes],
    all: &mut Routes,
    at: usize,
    who: &Who,
    facts: Facts,
    scopes: &impl Scopes,
) -> bool {
    if facts.is_empty() {
        return false;
    }
    match who {
        Who::Name(name) => {
            let shared = scopes.shared(at, name) && share(all, name, facts, scopes);
            routes[at].add(facts, name) || shared
        }
        Who::Param(called, place) => {
            let name = scopes.parameter(*called, *place);
            let routes = routes.get_mut(*called);
            routes
                .zip(name)
                .is_some_and(|(r, name)| r.add(facts, &name))
        }
    }
}
