//! What the names in some code have to do with local paths.
//!
//! `Environ("USERPROFILE") & "\Desktop\" & person & "\" & name & ".xlsx"` is one path, and only all
//! of its pieces together say which of them are folders. Its beginning, its folders and all of it
//! can also come from variables, functions and other procedures or queries, and what the code does
//! with a path says whether it names a file or a folder. Who reads the code collects the texts that
//! it joins and where they go. Then `solve` finds out first what each name holds, and after that
//! where it stands in a path.
use super::{
    Change, FOLDER, Last, Piece, Value, behind, document, ended, is_ending, joined, local, opens,
    root,
};
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    rc::Rc,
};

/// What is known about the text of a variable, or about the one that a function gives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fact {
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
    /// It begins with the folder of the workbook.
    Own = 512,
    /// A macro uses this variable as a worksheet selector.
    Sheet = 1024,
}
use Fact::{Among, Closed, Ends, File, Folder, Home, Named, Own, Parted, Rest};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Facts(u16);
impl Facts {
    /// What the code does with a text, and not what it is.
    const USE: Self = Self(Among as u16 | Rest as u16 | Ends as u16 | Folder as u16 | File as u16);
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

/// A variable or a function by its name, or a parameter of another procedure.
#[derive(Clone)]
pub(crate) enum Who {
    Name(String),
    Param(usize, usize),
}

/// What the variables of a procedure have to do with local paths.
#[derive(Default)]
pub(crate) struct Routes {
    facts: HashMap<String, Facts>,
    /// The marks of their names.
    marks: u64,
    /// What the first pass leaves for `solve`, and the texts of its variables.
    chains: Vec<Chain>,
    texts: HashSet<Rc<str>>,
    pub learns: bool,
    /// Whether something is known about a member of something, `settings.Folder`. Its name has a dot
    /// before it, `.folder`, and one that all files have is known by its owner, `settings.path`.
    pub members: bool,
    /// The name of a function that gets something. What one caller does with its text says nothing
    /// about the one that others get.
    pub result: String,
}
/// One of 64 bits, by the first letter of a name and its length. Of most names nothing is known, and
/// this tells nearly all of them.
fn mark(name: &str) -> u64 {
    let first = name.bytes().next().unwrap_or_default();
    1 << ((usize::from(first) * 8 + name.len()) % 64)
}
impl Routes {
    pub fn of(&self, name: &str) -> Facts {
        match self.marks & mark(name) {
            0 => Facts::default(),
            _ => self.facts.get(name).copied().unwrap_or_default(),
        }
    }
    /// Whether that is new.
    pub fn add(&mut self, facts: Facts, name: &str) -> bool {
        if facts.is_empty() {
            return false;
        }
        let Some(known) = self.facts.get_mut(name) else {
            self.members |= name.contains('.');
            self.marks |= mark(name);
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
    /// Keep the texts that some code joins for `solve`.
    pub fn keep(&mut self, chain: Chain) {
        match &chain.to {
            // A text without a name says all at once.
            To::Who(Who::Name(name)) | To::Entry(name) if !chain.names() => {
                let facts = chain.text(&|_| Facts::default());
                self.add(facts, name);
            }
            To::Line | To::Command(_) if !chain.names() => (),
            _ => self.chains.push(chain),
        }
    }
    /// The code uses the text of a constant again and again.
    pub fn text(&mut self, text: &str) -> Rc<str> {
        if let Some(known) = self.texts.get(text) {
            return known.clone();
        }
        let text: Rc<str> = text.into();
        self.texts.insert(text.clone());
        text
    }
}

/// Texts that the code joins, and where all of them together go.
pub(crate) struct Chain {
    pub bits: Vec<Bit>,
    pub to: To,
}
pub(crate) enum To {
    /// Nowhere that is known.
    Line,
    Who(Who),
    /// Into a list.
    Entry(String),
    /// To a command, which says what it names.
    Command(Facts),
}
/// One of these texts.
pub(crate) enum Bit {
    Text(String),
    /// A variable or a constant, and the text that it holds here.
    Known(String, Rc<str>),
    /// One of these variables and functions gives it, whole or in part.
    Names(Vec<String>),
    /// One of the names in the path that one of them gives.
    Cut(Vec<String>),
    Home,
    Above,
    /// The folder of the workbook.
    Own,
    Gap,
    /// The separator that a function puts between two names.
    Slash,
}

/// A piece of a joined text, as the path sees it.
pub(crate) enum Part<'t> {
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
            own: facts.has(Own) && !facts.has(Home),
        })
    }
}
impl Part<'_> {
    pub const GAP: Self = Self::Value(Value::GAP);
    /// A folder of the person, and the same with the separator behind it.
    pub const HOME: Self = Self::Value(Value::HOME);
    pub const OWN: Self = Self::Value(Value::OWN);
    pub const ABOVE: Self = Self::Value(Value {
        closed: true,
        ..Value::HOME
    });

    /// Whether it has folders of its own.
    fn parted(&self) -> bool {
        match self {
            Self::Text(text) => text.contains(SEPARATORS) && !web(text),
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

pub(crate) const SEPARATORS: [char; 2] = ['\\', '/'];
/// An address of the web is no part of a path.
fn web(text: &str) -> bool {
    let web = |web: &&str| behind(text, web).is_some();
    ["http://", "https://"].iter().any(web) && !opens(text)
}

/// What a function puts between two names is the separator that stands before them.
pub(crate) fn between<'t>(parts: impl Iterator<Item = Option<Part<'t>>>) -> Vec<Part<'t>> {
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
pub(crate) fn begins(parts: &[Part]) -> bool {
    let mut begins = String::new();
    for part in parts {
        match part {
            Part::Value(value) if value.home && begins.is_empty() => return true,
            Part::Text(text) => begins.push_str(text),
            _ => break,
        }
    }
    opens(&begins)
}
/// Whether they end like the name of a file.
fn ends(parts: &[Part]) -> bool {
    match parts.last() {
        Some(Part::Value(value)) => value.named,
        _ => ended(&end(parts)),
    }
}
/// The text behind the last value of joined ones.
fn end(parts: &[Part]) -> String {
    let texts = parts.iter().rev().map_while(|part| match part {
        Part::Text(text) => Some(&**text),
        Part::Value(_) => None,
    });
    let mut texts: Vec<_> = texts.collect();
    texts.reverse();
    texts.concat()
}

/// Whether a text says something besides folders.
pub(crate) fn names(mask: &str) -> bool {
    !mask.contains(FOLDER) || mask.replace(FOLDER, "").contains(char::is_alphanumeric)
}

/// Where a text stands in a path.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Stands {
    /// The path is all of it, or somewhere in it.
    Alone,
    /// The same in a text that people read.
    Told,
    /// Between folders.
    Among,
    /// Behind them.
    Ends,
}

/// What becomes of joined texts that stand there.
pub(crate) fn changes(parts: &[Part], stands: Stands, last: Last) -> Vec<(usize, Change)> {
    let mut all = Vec::with_capacity(parts.len() + 4);
    if matches!(stands, Stands::Among | Stands::Ends) {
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
    let mut changes = joined(&all, stands, last);
    changes.retain_mut(|(i, _)| {
        let own = *i >= ahead && *i < ahead + parts.len();
        *i = i.wrapping_sub(ahead);
        own
    });
    changes
}

/// How to look at a text of which this is known. An ending on its own stays as it is, and so does
/// a drive.
pub(crate) fn place(facts: Facts, parts: &[Part]) -> Option<(Stands, Last)> {
    if matches!(parts, [Part::Text(text)] if root(text)) {
        return None;
    }
    // What begins with the folder of the workbook stands behind no other, and some signs are in no
    // name at all.
    let own = matches!(parts, [Part::Value(value), ..] if value.own);
    let no_name =
        |part: &Part| matches!(part, Part::Text(text) if text.contains(['<', '>', '|', '"']));
    if own || !begins(parts) && parts.iter().any(no_name) {
        return Some((Stands::Alone, Last::Unknown));
    }
    // The name of a file is one, whatever else happens to its variable. Between folders only that
    // of a document is, since `maria.old` can be one of them.
    let named = facts.has(Among) && document(&end(parts));
    let last = match (facts.has(Folder), facts.has(File)) {
        (true, false) if !ends(parts) => Last::Folder,
        (false, true) => Last::File,
        _ => Last::Unknown,
    };
    let file = named || facts.has(Ends) || facts.has(Rest) || facts.has(File);
    // What has folders of its own only stands among others where nothing speaks of a file.
    let among = facts.has(Among) && !(file && parts.iter().any(Part::parted));
    // `OneDrive - Firm\` can begin a path, and can stand in one.
    let stands = if begins(parts) && !(among && changes(parts, Stands::Alone, last).is_empty()) {
        Stands::Alone
    } else if among && !file {
        Stands::Among
    } else if let [Part::Text(text)] = parts
        && is_ending(text)
    {
        return None;
    } else if among {
        // Where all of a text is known, its end says what it is.
        let known = named || parts.iter().all(|part| matches!(part, Part::Text(_)));
        let stands = if known { Stands::Ends } else { Stands::Among };
        return Some((stands, Last::Unknown));
    } else if facts.has(Ends) {
        return Some((Stands::Ends, Last::File));
    } else if facts.has(Rest) {
        Stands::Ends
    } else {
        Stands::Alone
    };
    Some((stands, last))
}

impl Chain {
    /// Whether something in it has a name.
    fn names(&self) -> bool {
        let named = |bit| matches!(bit, &Bit::Names(_) | &Bit::Cut(_) | &Bit::Known(..));
        self.bits.iter().any(named)
    }
    fn parts(&self, of: &dyn Fn(&str) -> Facts) -> Vec<Part<'_>> {
        let any = |names: &[String]| {
            let all = names.iter().map(|name| of(name));
            all.fold(Facts::default(), Facts::and)
        };
        let part = |bit| match bit {
            &Bit::Slash => None,
            Bit::Text(text) => Some(Part::Text(text.into())),
            Bit::Known(_, text) => Some(Part::Text((&**text).into())),
            Bit::Names(names) => Some(any(names).into()),
            // The first of them can be the drive.
            Bit::Cut(names) => Some(any(names).of(Home.into()).into()),
            Bit::Home => Some(Part::HOME),
            Bit::Above => Some(Part::ABOVE),
            Bit::Own => Some(Part::OWN),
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
        if matches!(parts[..], [Part::Value(value), ..] if value.own) {
            facts.add(Own);
        }
        if parts.iter().any(Part::parted) {
            facts.add(Parted);
        }
        let closed = match self.bits.last() {
            Some(Bit::Text(text)) => text.ends_with(SEPARATORS) && !web(text),
            Some(Bit::Known(_, text)) => text.ends_with(SEPARATORS) && !web(text),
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
                    Bit::Known(name, text) if !local(text) => found.push((fact, name)),
                    // The name of the file goes on behind it.
                    Bit::Known(name, _)
                        if fact == Ends
                            && parts[i + 1..]
                                .iter()
                                .all(|part| matches!(part, Part::Text(_))) =>
                    {
                        found.push((File, name));
                    }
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

/// Who sees which names. `solve` asks it. A procedure can also be a query.
pub(crate) trait Scopes {
    /// Whether a name of the procedure `at` belongs to all of them.
    fn shared(&self, at: usize, name: &str) -> bool;
    /// Whether what one of them does with the text of a function says something about it. Where the
    /// function gets something, others can get other texts.
    fn whole(&self, name: &str) -> bool;
    fn parameter(&self, called: usize, at: usize) -> Option<String>;
    /// Whether the records of the code have a member with this name.
    fn member(&self, _name: &str) -> bool {
        false
    }
}

/// What is known about a name in a procedure. `Files.Folder` can be the variable `Folder` of a
/// module.
pub(crate) fn facts(own: &Routes, all: &Routes, name: &str) -> Facts {
    let facts = own.of(name).and(all.of(name));
    match name.strip_prefix('.') {
        Some(member) => facts.and(all.of(member)),
        None => facts,
    }
}

/// Draw all conclusions from what the first pass has collected in each procedure. What all of them
/// see is the same for all of them.
pub(crate) fn solve(routes: &mut [Routes], scopes: &impl Scopes) -> Routes {
    let mut all = Routes::default();
    for (at, routes) in routes.iter().enumerate() {
        for (name, &facts) in &routes.facts {
            share(&mut all, at, name, facts, scopes);
        }
    }
    let chains: Vec<_> = routes
        .iter_mut()
        .map(|routes| std::mem::take(&mut routes.chains))
        .collect();
    let of = |routes: &[Routes], all: &Routes, at: usize, who: &Who| match who {
        Who::Name(name) => facts(&routes[at], all, name),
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
                let entry;
                let who = match &chain.to {
                    To::Who(who) => who,
                    To::Entry(name) => {
                        entry = Who::Name(name.clone());
                        &entry
                    }
                    To::Line | To::Command(_) => continue,
                };
                let facts = chain.text(&|name| facts(&routes[at], &all, name));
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
                let use_ = match &chain.to {
                    To::Who(Who::Name(name)) if *name == routes[at].result => continue,
                    To::Entry(_) => continue,
                    To::Who(who) => of(routes, &all, at, who).of(Facts::USE),
                    To::Command(facts) => *facts,
                    To::Line => Facts::default(),
                };
                let once = round == 0 && !matches!(chain.to, To::Who(_));
                if !once && use_.without(done[at][i]).is_empty() {
                    continue;
                }
                done[at][i] = use_;
                let known = |name: &str| facts(&routes[at], &all, name);
                for (fact, name) in chain.uses(use_, &known) {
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

/// Add what all procedures see, and whether it is new.
fn share(all: &mut Routes, at: usize, name: &str, facts: Facts, scopes: &impl Scopes) -> bool {
    let (name, whole) = match name.strip_prefix('.') {
        Some(member) if scopes.shared(usize::MAX, member) => (member, scopes.whole(member)),
        // Sheets, files and the fields of a form have members too, and those of Excel have other
        // texts than the one that is told here.
        Some(member) => (name, scopes.member(member)),
        None if scopes.shared(at, name) => (name, scopes.whole(name)),
        None => return false,
    };
    let facts = match whole {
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
            let shared = share(all, at, name, facts, scopes);
            !name.starts_with('.') && routes[at].add(facts, name) || shared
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
