//! Two linear passes. Collect declarations before resolving any calls.
//! Interpret straight-line facts only. Never follow a jump or execute a call.
mod looks;
mod secrets;
mod tell;
mod things;

use super::{
    lex::{self, Syntax, Words, identifier},
    paths,
    places::{Book, CELL, Context, Held, Outer, Place, Places},
    project::Module,
    values::{self, Kept, Values, public},
    words::{self, Built, Teller},
};
use crate::folders::{
    self, Last,
    known::{self, Fact, Facts, Routes, Who},
};
use secrets::Ask;
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    rc::Rc,
};
use tell::grows;

// A small macro can mention a long constant or a large helper many times.
// Bound both the number of records and their combined text before serializing.
const PROCEDURES: usize = 4096;
const RECORDS: usize = 32768;
const DEPTH: usize = 64;
/// Tokens that may be put into words in one project, each time that they are read.
const WORK: usize = 4 << 20;

#[derive(Default, Serialize)]
pub(super) struct Procedure {
    pub module: String,
    pub name: String,
    pub kind: String,
    start_line: usize,
    end_line: usize,
    calls: BTreeSet<String>,
    references: Vec<Value>,
    unresolved: usize,
    pub dynamic_lines: BTreeSet<usize>,
    pub steps: Vec<Step>,
    pub triggers: Vec<String>,
    pub callers: BTreeSet<String>,
    pub summary: String,
    pub description: String,
    pub entry: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stopped_at: Option<usize>,
    #[serde(skip)]
    pub incomplete: bool,
    #[serde(skip)]
    pub standard: bool,
    #[serde(skip)]
    pub empty: bool,
    #[serde(skip)]
    changes_active: bool,
    #[serde(skip)]
    mutations: HashMap<(usize, usize), Effects>,
    /// The code, where it was asked for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// What it gets from its caller, and which of that it changes there.
    #[serde(skip)]
    pub gets: Vec<(String, bool)>,
    /// Variables of the module that its steps name.
    #[serde(skip)]
    pub shares: Vec<(String, String)>,
    /// The sheets with a control that starts it.
    #[serde(skip)]
    pub sheets: Vec<String>,
    /// Its module compares texts without regard to capitals.
    #[serde(skip)]
    pub same_case: bool,
    /// Lines of which the steps do not tell all.
    #[serde(skip)]
    pub untold: BTreeSet<usize>,
    /// The least value of its counters.
    #[serde(skip)]
    floors: HashMap<String, u32>,
    /// Variables that one statement alone sets, and the lines that it jumps to.
    #[serde(skip)]
    once: HashSet<String>,
    #[serde(skip)]
    targets: HashSet<String>,
    /// How often it changes variables that it does not declare, and to which certain place.
    #[serde(skip)]
    outside: Vec<(String, Counted, Option<Place>)>,
    /// How often it changes its own variables and what it gets.
    #[serde(skip)]
    own: Vec<(String, Counted)>,
    #[serde(skip)]
    got: Vec<Counted>,
    /// How often it can make another sheet the active one, and whether that is one time only.
    #[serde(skip)]
    moves: usize,
    #[serde(skip)]
    still: bool,
    /// Variables that hold a password, texts that are one, variables that get what people type, and
    /// whether a text of the procedure speaks of a password.
    #[serde(skip)]
    secrets: HashSet<String>,
    #[serde(skip)]
    kept: Vec<String>,
    #[serde(skip)]
    typed: HashSet<String>,
    #[serde(skip)]
    login: bool,
    /// Whether it uses anything as a password, and the variables that get one from somewhere else.
    #[serde(skip)]
    asks: bool,
    #[serde(skip)]
    veiled: HashSet<String>,
    /// What its variables have to do with local paths.
    #[serde(skip)]
    routes: Routes,
}

#[derive(Serialize)]
pub(super) struct Step {
    pub line: usize,
    pub action: &'static str,
    pub text: String,
    /// All conditions and loops around it, the nearest one first.
    pub condition: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<usize>,
    #[serde(skip)]
    pub binding: Option<(usize, String)>,
    /// How many conditions and loops with a line of their own stand around it.
    #[serde(skip)]
    pub depth: usize,
    /// The condition on the same line.
    #[serde(skip)]
    pub lead: String,
    /// The words of another step on this line say this already.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub covered: bool,
    /// Its words name cells of whatever sheet is active.
    #[serde(skip)]
    pub active: bool,
    /// Its value or condition has no words, which only counts where the step is told.
    #[serde(skip)]
    pub open: bool,
    /// The variables that its words name, and the one that it changes.
    #[serde(skip)]
    pub uses: Vec<String>,
    #[serde(skip)]
    pub sets: Option<String>,
}

impl Step {
    /// A jump, a previous early return or conditional compilation can
    /// guard a statement even at top level with no inline condition.
    pub fn guarded(&self) -> bool {
        self.depth != 0 || !self.lead.is_empty() || !self.condition.is_empty()
    }

    /// A condition or a loop with steps inside of it.
    pub fn opens(&self) -> bool {
        matches!(self.action, "if" | "loop")
    }
}

impl Procedure {
    /// A write step can name a range, a variable address or a cell already written.
    /// Count cells only when every write is unconditional and has a distinct single
    /// address. Otherwise the short description counts instructions instead.
    pub fn written_cells(&self) -> Option<usize> {
        if self.incomplete || self.stopped_at.is_some() {
            return None;
        }
        let mut count = 0;
        for step in self.steps.iter().filter(|s| s.action == "write") {
            if step.guarded() || self.dynamic_lines.contains(&step.line) {
                return None;
            }
            count += 1;
        }
        if count < 2 {
            return None;
        }
        let mut cells = HashSet::new();
        let mut positions = HashSet::new();
        let mut active = HashSet::new();
        for place in self.references.iter().filter(|r| r["access"] == "write") {
            let address = place["address"].as_str()?;
            if !super::ADDRESS.is_match(address) || address.contains(':') {
                return None;
            }
            let at = crate::spreadsheet::position(address)?;
            // A write to the active sheet can be the same as a qualified one.
            let sheet = place["sheet"].as_str().map(str::to_lowercase);
            if active.contains(&at) || sheet.is_none() && positions.contains(&at) {
                return None;
            }
            if sheet.is_none() {
                active.insert(at);
            }
            positions.insert(at);
            if !cells.insert((sheet, at)) {
                return None;
            }
        }
        (cells.len() == count).then_some(count)
    }

    /// Its first and its last line in the module, counted from one.
    pub fn lines(&self) -> (usize, usize) {
        (self.start_line, self.end_line)
    }
    pub fn id(&self) -> String {
        format!("{}.{}", self.module, self.name)
    }
    pub fn cite(&self) -> String {
        format!(
            "{} (lines {}–{})",
            self.id(),
            self.start_line,
            self.end_line
        )
    }
}

#[derive(Default)]
pub(super) struct Symbols {
    functions: HashMap<String, Option<usize>>,
    /// Not all code could be read.
    pub incomplete: bool,
    /// For each procedure, whether it can make another sheet or cell the active one.
    moves: Vec<bool>,
    /// The names of all procedures.
    names: HashSet<String>,
    /// Constants that standard modules share with the others.
    constants: HashMap<String, String>,
    /// The names of what each procedure gets, and whether it can change it for its caller.
    params: Vec<Vec<String>>,
    changes: Vec<Vec<bool>>,
    /// All variables that modules declare outside of their procedures.
    variables: HashSet<String>,
    /// Those of them that one statement in the whole project sets to a sheet or to cells that are
    /// certain. Without that statement they hold nothing, and their use is an error.
    certain: Rc<HashMap<String, Place>>,
    /// Variables that standard modules share with the others.
    public: Outer,
    /// Public variables of every module, as `module.variable`.
    qualified: Rc<HashSet<String>>,
    /// The constants that modules declare outside of their procedures.
    fixed: HashSet<String>,
    /// The members of their records.
    members: HashSet<String>,
    /// Procedures and those of their parameters that they use as a password.
    asked: HashSet<(usize, usize)>,
    /// What the constants of the modules have to do with local paths.
    routes: Routes,
    /// What is known about the text of a parameter as a path.
    handed: HashMap<(usize, usize), Facts>,
    /// What all procedures use as passwords and in their paths.
    kept: Rc<Kept>,
    /// Texts and numbers that become a password somewhere else: the places of the words in a line,
    /// by the number of its module and its own.
    veils: HashMap<(usize, usize), Vec<usize>>,
}
impl Symbols {
    /// What a procedure does with the text that it gets there, as far as that is a path.
    pub fn handed(&self, called: usize, at: usize) -> Facts {
        self.handed.get(&(called, at)).copied().unwrap_or_default()
    }
    /// What a procedure gets in a call, and for which of its parameters.
    pub fn given<'t, 'a>(
        &self,
        called: usize,
        mut args: &'t Words<'a>,
    ) -> Vec<(&'t Words<'a>, Option<usize>)> {
        let (names, mut all) = (self.params.get(called), vec![]);
        while !args.is_empty() {
            let first = args.first_arg();
            let own = |name: &String| name.eq_ignore_ascii_case(first.raw(0));
            all.push(match first.key(1) {
                ":=" => (&first[2..], names.and_then(|all| all.iter().position(own))),
                _ => (first, Some(all.len())),
            });
            args = args.get(first.len() + 1..).unwrap_or_default();
        }
        all
    }
    /// Whether a call can hand over a path. In another one of the same procedure the beginning of a
    /// path can stand where this one has a word.
    pub fn local(&self, values: &Values, called: usize, args: &Words) -> bool {
        let home = |at| self.handed(called, at).has(Fact::Home);
        let given = self.given(called, args);
        let mut begins = given
            .iter()
            .filter(|(_, at)| at.is_some_and(home))
            .peekable();
        begins.peek().is_none() || begins.any(|(value, _)| !paths::other(values, value))
    }
    /// Whether a procedure gets a password there, by its name or by what it is used for.
    pub fn asks(&self, called: usize, at: usize) -> bool {
        let name = self.params.get(called).and_then(|all| all.get(at));
        name.is_some_and(|name| values::private(name)) || self.asked.contains(&(called, at))
    }
    fn insert(&mut self, name: String, index: usize) {
        self.functions
            .entry(name)
            .and_modify(|n| *n = None)
            .or_insert(Some(index));
    }
    pub fn lookup(&self, module: &str, name: &str) -> Option<usize> {
        let key = name.to_lowercase();
        if !module.is_empty()
            && !key.contains('.')
            && let Some(idx) = self
                .functions
                .get(&format!("{}.{key}", module.to_lowercase()))
        {
            return *idx;
        }
        self.functions.get(&key).copied().flatten()
    }
}

fn declaration<'a>(mut t: &'a Words) -> (&'a Words<'a>, bool) {
    let mut private = false;
    while matches!(t.key(0), "public" | "private" | "friend" | "static") {
        private |= matches!(t.key(0), "private" | "friend");
        t = &t[1..];
    }
    (t, private)
}

/// Where the name stands in the first line of a procedure. A variable can be called `Property`.
fn title(t: &Words) -> Option<usize> {
    match (t.key(0), t.key(1)) {
        ("sub" | "function", _) => Some(1),
        ("property", "get" | "let" | "set") if identifier(t.raw(2)) => Some(2),
        _ => None,
    }
}

/// What a type can hold, read from `As`.
fn kind(t: &Words) -> Held {
    let Some(at) = t.position("as") else {
        return Held::Value;
    };
    let t = &t[at + 1..];
    let t = if t.key(0) == "new" { &t[1..] } else { t };
    let t = match (t.key(0), t.key(1)) {
        ("excel" | "scripting" | "vba", ".") => &t[2..],
        ("outlook", ".") if t.key(2) == "application" => return Held::Outlook,
        ("outlook", ".") if t.key(2) == "mailitem" => return Held::Mail,
        _ => t,
    };
    match t.key(0) {
        "word" | "powerpoint" | "access" | "adodb" | "dao" | "msxml2" | "mshtml" | "winhttp"
            if t.key(1) == "." =>
        {
            Held::Foreign
        }
        "worksheet" => Held::Sheet,
        "range" => Held::Cells,
        "dictionary" | "collection" => Held::List,
        "boolean" => Held::Flag,
        _ => Held::Value,
    }
}
/// The names in `a As Long, ByVal b As Range`: where each one stands, what it can hold, and whether
/// it is a copy of what the caller has.
fn declared<'t, 'a>(mut t: &'t Words<'a>) -> Vec<(&'t lex::Token<'a>, Held, bool)> {
    let mut all = vec![];
    while !t.is_empty() {
        let first = t.first_arg();
        let mut name = first;
        let mut copy = false;
        while matches!(
            name.key(0),
            "byval" | "byref" | "optional" | "paramarray" | "withevents"
        ) {
            copy |= name.key(0) == "byval";
            name = &name[1..];
        }
        if identifier(name.raw(0)) {
            // The elements of an array have the type, not the array.
            let held = match name.key(1) {
                "(" => Held::Value,
                _ => kind(name),
            };
            all.push((&name[0], held, copy));
        }
        t = t.get(first.len() + 1..).unwrap_or_default();
    }
    all
}

/// Effects are recorded by the same operations that update the state.
#[derive(Default)]
struct Effects {
    names: HashSet<String>,
    calls: HashSet<usize>,
    globals: bool,
    active: bool,
    /// Only the selection on the active sheet.
    selection: bool,
    all: bool,
}
fn loop_start(t: &Words) -> bool {
    matches!(t.key(0), "for" | "while" | "do")
}
fn ends(t: &Words) -> usize {
    match t.key(0) {
        "next" => 1 + t.iter().filter(|w| w.key == ",").count(),
        "wend" | "loop" => 1,
        _ => 0,
    }
}
/// Propagate a possible change of selection backwards over resolved call edges.
/// Each procedure enters the work list at most once, even in a cycle.
fn changed_by(entries: &[Procedure]) -> Vec<bool> {
    let mut changed = vec![false; entries.len()];
    let mut incoming = vec![Vec::new(); entries.len()];
    let mut work = vec![];
    for (i, p) in entries.iter().enumerate() {
        if p.changes_active || p.stopped_at.is_some() || p.incomplete {
            changed[i] = true;
            work.push(i)
        }
        for target in p.steps.iter().filter_map(|s| s.target) {
            incoming[target].push(i)
        }
    }
    while let Some(i) = work.pop() {
        for &j in &incoming[i] {
            if !std::mem::replace(&mut changed[j], true) {
                work.push(j)
            }
        }
    }
    changed
}

/// Changes of a variable: those of the procedure itself, and calls that may change it.
#[derive(Clone, Default)]
struct Counted {
    direct: usize,
    passed: Vec<(usize, Option<usize>)>,
}
impl Counted {
    fn new(tally: &Tally) -> Self {
        Self {
            direct: tally.changes - tally.passed.len(),
            passed: tally.passed.clone(),
        }
    }
    /// All changes, once it is known what the called procedures do with what they get.
    fn total(&self, changes: &[Vec<bool>]) -> usize {
        let changed = |(proc, at): &&(usize, Option<usize>)| {
            let at = at.and_then(|at| changes.get(*proc)?.get(at).copied());
            at != Some(false)
        };
        self.direct + self.passed.iter().filter(changed).count()
    }
}

/// For each procedure and each of its parameters, whether the caller's variable can be another one
/// afterwards. It can also hand the parameter on, so that changes go back along the calls.
fn passed_on(entries: &[Procedure]) -> Vec<Vec<bool>> {
    let mut changes = Vec::with_capacity(entries.len());
    let mut incoming: HashMap<(usize, usize), Vec<(usize, usize)>> = HashMap::new();
    let mut work = vec![];
    for (i, p) in entries.iter().enumerate() {
        let unread = p.stopped_at.is_some() || p.incomplete;
        let mut all = Vec::with_capacity(p.got.len());
        for (at, counted) in p.got.iter().enumerate() {
            let sure = unread || counted.direct > 0 || counted.passed.iter().any(|c| c.1.is_none());
            for &(proc, to) in &counted.passed {
                incoming
                    .entry((proc, to.unwrap_or(0)))
                    .or_default()
                    .push((i, at));
            }
            if sure {
                work.push((i, at));
            }
            all.push(sure);
        }
        changes.push(all);
    }
    // A call with more arguments than the procedure has names for leaves nothing certain.
    for (&(proc, at), from) in &incoming {
        if changes.get(proc).is_none_or(|all| at >= all.len()) {
            work.extend(from);
        }
    }
    let mut done = HashSet::new();
    while let Some((i, at)) = work.pop() {
        if !done.insert((i, at)) {
            continue;
        }
        changes[i][at] = true;
        work.extend(incoming.get(&(i, at)).into_iter().flatten());
    }
    changes
}

/// What a procedure uses as a password is one for its callers too, and what one procedure uses so
/// that way is one for all that see it.
fn passwords(modules: &[Module], entries: &mut [Procedure], symbols: &mut Symbols) {
    // Follow arguments back to their callers once, regardless of declaration order or cycles.
    let mut incoming: HashMap<_, Vec<_>> = HashMap::new();
    let mut work = vec![];
    for (i, p) in entries.iter().enumerate() {
        for (at, ((name, _), counted)) in p.gets.iter().zip(&p.got).enumerate() {
            if p.secrets.contains(&name.to_lowercase()) {
                work.push((i, at));
            }
            for &(called, to) in &counted.passed {
                if let Some(to) = to {
                    incoming.entry((called, to)).or_default().push((i, at));
                }
            }
        }
    }
    for &(called, at) in incoming.keys() {
        if symbols.asks(called, at) {
            work.push((called, at));
        }
    }
    while let Some(param) = work.pop() {
        if symbols.asked.insert(param) {
            work.extend(incoming.get(&param).into_iter().flatten());
        }
    }
    for p in entries.iter_mut() {
        let own = p.own.iter().map(|(name, counted)| (name, counted));
        let outside = p.outside.iter().map(|(name, counted, _)| (name, counted));
        for (name, counted) in own.chain(outside) {
            let given = |&(called, at): &(usize, Option<usize>)| {
                at.is_some_and(|at| symbols.asks(called, at))
            };
            if counted.passed.iter().any(given) {
                p.secrets.insert(name.clone());
            }
        }
    }
    let known = |name: &&String| symbols.variables.contains(*name) || symbols.fixed.contains(*name);
    let names = entries.iter().flat_map(|p| p.secrets.iter());
    let names = names.filter(known).cloned().collect();
    let texts = entries.iter_mut().flat_map(|p| p.kept.drain(..));
    let mut texts: HashSet<_> = texts.collect();
    let mut veiled = HashSet::new();
    let named = |name: &String| values::holds_one(name);
    if entries.iter().any(|p| p.asks) || symbols.params.iter().flatten().any(named) {
        let found = secrets::find(modules, symbols, entries);
        texts.extend(found.texts);
        for (at, name) in found.own {
            entries[at].veiled.insert(name);
        }
        (symbols.veils, veiled) = (found.places, found.shared);
    }
    let routes = routes(entries, symbols);
    let mut kept = Kept::new(names, texts, routes);
    kept.veiled = veiled;
    symbols.kept = Rc::new(kept);
}

/// Which names the procedures of a project share, for what they say about local paths.
struct Shared<'a> {
    entries: &'a [Procedure],
    symbols: &'a Symbols,
    /// Procedures that get something.
    gets: HashSet<String>,
}
impl known::Scopes for Shared<'_> {
    fn shared(&self, at: usize, name: &str) -> bool {
        // What a function gives has its name.
        let known = [
            &self.symbols.variables,
            &self.symbols.fixed,
            &self.symbols.names,
        ];
        let has = |p: &Procedure| {
            let gets = |(own, _): &(String, bool)| own.to_lowercase() == name;
            p.own.iter().any(|(own, _)| own == name) || p.gets.iter().any(gets)
        };
        known.iter().any(|all| all.contains(name)) && !self.entries.get(at).is_some_and(has)
    }
    fn whole(&self, name: &str) -> bool {
        !self.gets.contains(name)
    }
    fn parameter(&self, called: usize, at: usize) -> Option<String> {
        Some(self.symbols.params.get(called)?.get(at)?.to_lowercase())
    }
    fn member(&self, name: &str) -> bool {
        self.symbols.members.contains(name)
    }
}

/// Draw all conclusions about local paths.
fn routes(entries: &mut [Procedure], symbols: &mut Symbols) -> Routes {
    let mut routes: Vec<_> = entries
        .iter_mut()
        .map(|p| std::mem::take(&mut p.routes))
        .chain([std::mem::take(&mut symbols.routes)])
        .collect();
    let gets = entries.iter().filter(|p| !p.gets.is_empty());
    let shared = Shared {
        entries,
        symbols,
        gets: gets.map(|p| p.name.to_lowercase()).collect(),
    };
    let all = known::solve(&mut routes, &shared);
    for (i, (p, routes)) in entries.iter_mut().zip(routes).enumerate() {
        for (at, name) in symbols.params.get(i).into_iter().flatten().enumerate() {
            let facts = routes.of(&name.to_lowercase());
            if !facts.is_empty() {
                symbols.handed.insert((i, at), facts);
            }
        }
        p.routes = routes;
    }
    all
}

/// The declaration pass alone gives the count for a reader that
/// does not need the descriptions. It resolves alternative signatures once.
pub(super) fn count(modules: &[Module], limit: usize) -> Option<usize> {
    let (entries, symbols, _) = signatures(modules, limit)?;
    (!symbols.incomplete).then_some(entries.len())
}

fn signatures(modules: &[Module], limit: usize) -> Option<(Vec<Procedure>, Symbols, usize)> {
    let mut entries: Vec<Procedure> = Vec::new();
    let mut symbols = Symbols::default();
    let mut room = limit.min(super::MAX_PART);
    for module in modules {
        let mut hidden = false;
        let mut alternate = false;
        let mut header = false;
        let all = lex::lines(&module.code, |line, _, tokens| {
            for t in tokens.split(|v| v.key == ":") {
                if t.key(0) == "#" {
                    alternate = header && matches!(t.key(1), "else" | "elseif");
                    continue;
                }
                if t.key(0) == "option" && t.key(1) == "private" {
                    hidden = true
                }
                let (t, private) = declaration(t);
                let Some(i) = title(t) else {
                    header = false;
                    continue;
                };
                header = true;
                let name = t.raw(i);
                if !identifier(name) {
                    symbols.incomplete = true;
                    continue;
                }
                if std::mem::take(&mut alternate)
                    && let Some(p) = entries.last_mut()
                    && p.kind == t.key(0)
                    && p.name.to_lowercase() == t.key(i)
                {
                    // Alternative signatures share one body. Keep the last
                    // physical header as its source, with a single symbol.
                    p.start_line = line;
                    p.entry &= t[i + 1..].arguments().0.is_empty();
                    continue;
                }
                if entries.len() >= PROCEDURES {
                    return None;
                }
                room = room.checked_sub(name.len() + module.name.len() + 256)?;
                let args = t[i + 1..].arguments().0;
                let proc = Procedure {
                    module: module.name.clone(),
                    name: name.to_owned(),
                    kind: t.key(0).into(),
                    start_line: line,
                    end_line: line,
                    standard: module.standard,
                    empty: true,
                    entry: module.standard
                        && !private
                        && !hidden
                        && t.key(0) == "sub"
                        && args.is_empty(),
                    ..Procedure::default()
                };
                let names = declared(args);
                let names = names.iter().map(|(name, ..)| name.raw.to_owned());
                symbols.params.push(names.collect());
                symbols.names.insert(proc.name.to_lowercase());
                symbols.insert(proc.id().to_lowercase(), entries.len());
                if module.standard && !private {
                    symbols.insert(t.key(i).into(), entries.len());
                }
                entries.push(proc);
            }
            Some(())
        });
        if all.is_none() {
            symbols.incomplete = true;
            break;
        }
    }
    Some((entries, symbols, room))
}

pub(super) fn procedures(
    modules: &[Module],
    context: &Context,
    limit: usize,
) -> Option<(Vec<Procedure>, Symbols)> {
    let (mut entries, mut symbols, room) = signatures(modules, limit)?;
    trace(modules, context, &mut entries, &mut symbols, room, true);
    passwords(modules, &mut entries, &mut symbols);
    symbols.moves = changed_by(&entries);
    symbols.changes = passed_on(&entries);
    for p in &mut entries {
        let single = |(_, changes): &(String, Counted)| changes.total(&symbols.changes) == 1;
        p.once = p
            .own
            .drain(..)
            .filter(single)
            .map(|(name, _)| name)
            .collect();
    }
    if !symbols.incomplete {
        let mut all: HashMap<String, (usize, Option<Place>)> = HashMap::new();
        for (name, changes, place) in entries.iter_mut().flat_map(|p| p.outside.drain(..)) {
            let entry = all.entry(name).or_default();
            entry.0 += changes.total(&symbols.changes);
            entry.1 = entry.1.take().or(place);
        }
        let sure = all.into_iter().filter_map(|(name, (changes, place))| {
            let place = place.filter(|_| changes == 1 && symbols.variables.contains(&name))?;
            Some((name, place))
        });
        let sure: HashMap<_, _> = sure.collect();
        // Each procedure starts with all of them.
        if sure.len() <= SURE {
            symbols.certain = Rc::new(sure);
        }
    }
    for p in &mut entries {
        let moved = |step: &Step| step.target.is_some_and(|i| symbols.moves[i]);
        p.still = p.moves == 1 && !p.steps.iter().any(moved);
        p.steps = vec![];
        p.references = vec![];
        p.calls.clear();
        p.dynamic_lines.clear();
        p.triggers.clear();
        p.untold.clear();
        p.gets.clear();
        p.shares.clear();
        p.empty = true;
        p.stopped_at = None;
        p.incomplete = false;
    }
    trace(modules, context, &mut entries, &mut symbols, room, false);
    Some((entries, symbols))
}

fn trace(
    modules: &[Module],
    context: &Context,
    entries: &mut [Procedure],
    symbols: &mut Symbols,
    mut room: usize,
    collect: bool,
) {
    let mut records = RECORDS;
    // Shared across all statements and all modules. Never multiply the loop
    // budget by the number of procedures in the project.
    let mut effects_size = 0usize;
    // Complete only when the first pass is over.
    let known = (!collect && symbols.variables.len() < PROCEDURES)
        .then(|| Rc::new(symbols.variables.clone()));
    let mut work = WORK;
    let mut qualified = HashSet::new();
    let mut iter = entries.iter_mut().peekable();
    for (place, module) in modules.iter().enumerate() {
        let mut state = State::default();
        state.places.work.set(work);
        if !collect {
            state.places.values.constants = symbols.constants.clone();
            state.places.values.kept = symbols.kept.clone();
        }
        let mut current: Option<&mut Procedure> = None;
        let mut conditional = 0usize;
        // What the module declares outside of its procedures.
        let mut shared = match collect {
            true => Outer::new(),
            false => symbols.public.clone(),
        };
        let mut outer = Rc::new(Outer::new());
        let mut fields = false;
        let mut same_case = false;
        let complete = lex::lines(&module.code, |start, end, tokens| {
            state.inline = false;
            state.nested = false;
            state.lead.clear();
            state.places.masks.clear();
            let veils = &mut state.places.values.veils;
            veils.clear();
            if let Some(all) = symbols.veils.get(&(place, start)) {
                let all = all.iter().filter_map(|&at| tokens.get(at));
                veils.extend(all.map(|word| paths::at(word.raw)));
            }
            if tokens.is_empty() {
                if let Some(p) = current.as_deref_mut() {
                    p.stopped_at.get_or_insert(start);
                }
                symbols.incomplete = true;
            }
            for (part, t) in tokens.split(|v| v.key == ":").enumerate() {
                if t.is_empty() {
                    continue;
                }
                if t.key(0) == "#" {
                    match t.key(1) {
                        "if" => {
                            conditional += 1;
                            state.enter();
                        }
                        "end" | "endif" => {
                            conditional = conditional.saturating_sub(1);
                            state.leave();
                        }
                        _ => state.join(),
                    }
                    state.unreachable &= state.skipped > 0;
                    continue;
                }
                let (words, _) = declaration(t);
                if let Some(i) = title(words) {
                    if conditional > 0 && iter.peek().is_some_and(|p| p.start_line > start) {
                        continue;
                    }
                    if let Some(p) = current.take() {
                        state.finish(p);
                        if conditional == 0 {
                            p.incomplete = true;
                            symbols.incomplete = true;
                        }
                    }
                    if !identifier(words.raw(i)) {
                        continue;
                    }
                    let constants = std::mem::take(&mut state.places.values.constants);
                    let unknown = std::mem::take(&mut state.places.values.unknown);
                    let kept = std::mem::take(&mut state.places.values.kept);
                    let veils = std::mem::take(&mut state.places.values.veils);
                    let left = state.places.work.get();
                    effects_size = effects_size.max(state.mutations_size);
                    state = State {
                        collect,
                        mutations_size: effects_size,
                        ..State::default()
                    };
                    state.places.work.set(left);
                    state.places.values.constants = constants;
                    state.places.values.unknown = unknown;
                    state.places.values.kept = kept;
                    state.places.values.veils = veils;
                    state.places.owner = context.owners.get(&module.name.to_lowercase()).cloned();
                    state.places.form = module.form;
                    if !shared.is_empty() {
                        outer = Rc::new(std::mem::take(&mut shared));
                    }
                    state.places.outer = outer.clone();
                    state.places.qualified = symbols.qualified.clone();
                    let proc = iter.next()?;
                    proc.same_case = same_case;
                    state.shared = known.clone();
                    for (name, held, copy) in declared(words[i + 1..].arguments().0) {
                        state.params.insert(name.key.to_string());
                        state.places.held.insert(name.key.to_string(), held);
                        proc.gets.push((name.raw.to_owned(), !copy));
                    }
                    state.places.floors = std::mem::take(&mut proc.floors);
                    state.once = std::mem::take(&mut proc.once);
                    state.targets = std::mem::take(&mut proc.targets);
                    state.still = proc.still;
                    if !collect {
                        state.project = symbols.certain.clone();
                        for (name, place) in symbols.certain.iter() {
                            if !state.params.contains(name) {
                                state.places.aliases.insert(name.clone(), place.clone());
                            }
                        }
                    }
                    state.places.values.secrets = std::mem::take(&mut proc.secrets);
                    state.places.values.veiled = std::mem::take(&mut proc.veiled);
                    state.places.values.routes = std::mem::take(&mut proc.routes);
                    state.places.values.routes.learns = collect;
                    if !state.params.is_empty() {
                        state.places.values.routes.result = words.key(i).to_owned();
                    }
                    if words.key(0) == "property"
                        && words.key(1) != "get"
                        && let Some((value, _)) = proc.gets.last()
                    {
                        let routes = &mut state.places.values.routes;
                        paths::property(words.key(i), &value.to_lowercase(), routes);
                    }
                    state.places.login = proc.login;
                    state.places.typed = std::mem::take(&mut proc.typed);
                    current = Some(proc);
                    state.compiled = conditional > 0;
                    (0..conditional).for_each(|_| state.enter());
                    continue;
                }
                let Some(proc) = current.as_deref_mut() else {
                    if words.key(0) == "option" && words.key(1) == "compare" {
                        same_case = words.key(2) == "text";
                    }
                    if words.key(0) == "const" && conditional == 0 {
                        state.places.values.routes.learns = collect;
                        state.constant(words, true);
                        symbols.routes.take(&mut state.places.values.routes);
                        if collect && symbols.fixed.len() < PROCEDURES {
                            symbols.fixed.insert(words.key(1).into());
                        }
                        if collect
                            && module.standard
                            && t.key(0) == "public"
                            && let Some(value) = state.places.values.constants.get(words.key(1))
                            && symbols.constants.len() < PROCEDURES
                        {
                            symbols.constants.insert(words.key(1).into(), value.clone());
                        }
                    }
                    // `Type` lists fields, which look like variables.
                    match (words.key(0), words.key(1)) {
                        ("type", _) => fields = true,
                        ("end", "type") => fields = false,
                        (name, "as" | "(") if fields => {
                            if collect && symbols.members.len() < PROCEDURES {
                                symbols.members.insert(name.to_owned());
                            }
                        }
                        ("const" | "enum" | "declare" | "event", _) => (),
                        (first, _) if !fields && (first == "dim" || words.len() < t.len()) => {
                            let names = if first == "dim" { &words[1..] } else { words };
                            for (name, held, _) in declared(names) {
                                let value = (held, name.raw.to_owned());
                                if collect && symbols.variables.len() < PROCEDURES {
                                    symbols.variables.insert(name.key.to_string());
                                    let public = matches!(t.key(0), "public" | "global");
                                    if public {
                                        let module = module.name.to_lowercase();
                                        qualified.insert(format!("{module}.{}", name.key));
                                    }
                                    if public && module.standard && symbols.public.len() < PUBLIC {
                                        symbols.public.insert(name.key.to_string(), value.clone());
                                    }
                                }
                                shared.insert(name.key.to_string(), value);
                            }
                        }
                        _ => (),
                    }
                    if shared.len() > PROCEDURES {
                        return None;
                    }
                    if state.places.values.constants.len() > PROCEDURES {
                        return None;
                    }
                    continue;
                };
                proc.end_line = end;
                // Code can have a number before each statement, or one alone on a line. It matters
                // only where a jump goes to it.
                let whole = t.len();
                let numbered = part == 0 && number(t.raw(0));
                let (place, t) = t.split_at(usize::from(numbered));
                // Excel takes the end of a function for that of a property too.
                if t.key(0) == "end" && matches!(t.key(1), "sub" | "function" | "property") {
                    state.finish(proc);
                    current = None;
                    continue;
                }
                if proc.stopped_at.is_some() {
                    continue;
                }
                state.compiled = conditional > 0;
                let label = part == 0
                    && t.len() == 1
                    && tokens.key(whole) == ":"
                    && identifier(t.raw(0))
                    && !matches!(t.key(0), "next" | "else" | "do" | "loop" | "wend" | "end");
                let numbered = numbered && state.targets.contains(place.key(0));
                // Nobody can tell what holds at a mark inside of a block that begins out of reach.
                if state.skipped > 0 && (label || numbered) {
                    proc.stopped_at = Some(start);
                    symbols.incomplete = true;
                    continue;
                }
                if numbered {
                    state.arrives();
                    let depth = state.depth();
                    let text = format!("{}:", place.raw(0));
                    proc.steps.push(Step::flow(start, text, depth));
                }
                if t.is_empty() {
                    continue;
                }
                if label {
                    state.arrives();
                    let depth = state.depth();
                    let text = format!("{}:", t.raw(0));
                    proc.steps.push(Step::flow(start, text, depth));
                    continue;
                }
                if state.unreachable {
                    let behind = state.behind(t, part == 0 && whole < tokens.len());
                    if behind.is_none() {
                        proc.stopped_at = Some(start);
                        symbols.incomplete = true;
                    }
                    if behind != Some(false) {
                        continue;
                    }
                    state.unreachable = false;
                }
                if loop_start(t) {
                    if state.open.len() >= DEPTH {
                        proc.stopped_at = Some(start);
                        symbols.incomplete = true;
                        continue;
                    }
                    let id = (start, part);
                    if collect {
                        if state.mutations_size < super::MAX_PART {
                            state.mutations.entry(id).or_default();
                            state.mutations_size += std::mem::size_of::<Effects>() + 64;
                        }
                    } else if let Some(effect) = proc.mutations.remove(&id) {
                        state.apply(effect, &symbols.moves);
                    } else {
                        state.forget()
                    }
                    state.open.push(id);
                }
                let previous = state.active_edits;
                let mut line = Line {
                    state: &mut state,
                    proc,
                    context,
                    symbols,
                    number: start,
                };
                let before = line.proc.steps.len();
                let open = line.proc.untold.contains(&start);
                let dynamic = line.proc.dynamic_lines.len();
                let refs = line.proc.references.len();
                let valid = line
                    .statement(t, part == 0 && whole < tokens.len())
                    .is_some();
                line.uncertain(t, previous);
                // A line whose value or condition nothing needs is not open.
                let added = &mut line.proc.steps[before..];
                let only = |s: &Step| s.sets.is_some() || s.opens() || s.action == "read";
                if !open
                    && line.proc.untold.contains(&start)
                    && added.iter().all(only)
                    && let Some(step) = added.iter_mut().find(|s| s.action != "read")
                {
                    step.open = true;
                    line.proc.untold.remove(&start);
                }
                let added = &line.proc.steps[before..];
                let cost = added
                    .iter()
                    .map(|s| s.text.len() + s.condition.len() + 128)
                    .sum::<usize>();
                let used = added.len() + line.proc.dynamic_lines.len() - dynamic;
                if !valid
                    || cost > room
                    || used > records
                    || state.places.aliases.len()
                        + state.places.values.local.len()
                        + state.places.held.len()
                        + state.local.len()
                        > PROCEDURES
                {
                    proc.steps.truncate(before);
                    proc.references.truncate(refs);
                    proc.stopped_at = Some(start);
                    symbols.incomplete = true;
                    if used > records || cost > room {
                        return None;
                    }
                } else {
                    records -= used;
                    room -= cost;
                }
            }
            if state.inline {
                state.leave();
                state.unreachable = false;
            }
            Some(())
        });
        work = state.places.work.get();
        effects_size = effects_size.max(state.mutations_size);
        if let Some(p) = current {
            state.finish(p);
            p.incomplete = true;
            symbols.incomplete = true;
        }
        if complete.is_none() {
            symbols.incomplete = true;
            for p in iter.by_ref() {
                p.stopped_at = Some(p.start_line);
            }
            break;
        }
    }
    if collect {
        symbols.qualified = Rc::new(qualified);
    }
}

/// A condition or a loop that is open, with a line of its own.
struct Block {
    /// None where the words are not known.
    text: Option<String>,
    looped: bool,
    /// For `Select Case`, what is compared. Its entries stand in a block inside of this one.
    subject: Option<Option<String>>,
}
/// What changed in a branch or in the body of a loop.
#[derive(Default)]
struct Level {
    names: HashSet<String>,
    /// The active sheet, or only the selection on it.
    selection: bool,
    moved: bool,
}
/// How often a variable changes, how often to a number that is known, and the least of these.
#[derive(Default)]
struct Tally {
    changes: usize,
    known: usize,
    least: Option<u32>,
    /// Those changes that a called procedure may make: which one, and by which of its parameters.
    passed: Vec<(usize, Option<usize>)>,
}

#[derive(Default)]
struct State {
    places: Places,
    blocks: Vec<Block>,
    /// The condition of an `If` on one line, and the variables that it names.
    lead: String,
    leads: Vec<String>,
    /// The variables that the value of `Select Case` names.
    chosen: Vec<String>,
    /// Orders to sort by, under the name of their sheet or table, and the one that a `With` names.
    sorts: HashMap<String, looks::Ordering>,
    sorts_with: Vec<Option<String>>,
    /// Variables that grow by one entry after the other. Only the first pass collects them.
    lists: HashSet<String>,
    /// The words of this statement tell what it reads and calls.
    quiet: bool,
    tally: HashMap<String, Tally>,
    inline: bool,
    /// That one holds another `If`, so that a later `Else` on the line can belong to either.
    nested: bool,
    compiled: bool,
    unreachable: bool,
    /// The blocks that begin in code that nothing reaches.
    skipped: usize,
    branches: usize,
    collect: bool,
    changes_active: bool,
    open: Vec<(usize, usize)>,
    mutations: HashMap<(usize, usize), Effects>,
    mutations_size: usize,
    active_edits: usize,
    /// What changed since each open branch and loop began, the innermost one last.
    levels: Vec<Level>,
    /// Names that some module declares outside of its procedures. Any other name that a procedure
    /// uses without declaring it belongs to that procedure alone.
    shared: Option<Rc<HashSet<String>>>,
    /// What the procedure gets. It can be a variable that other procedures know as well.
    params: HashSet<String>,
    /// All variables that the procedure changes.
    changes: HashSet<String>,
    /// Variables of this procedure alone that only one statement sets. A sheet or a cell that it
    /// puts there is the only one that they can hold, whichever way the macro takes.
    once: HashSet<String>,
    /// Names and numbers of lines to which the procedure jumps.
    targets: HashSet<String>,
    /// What is certain about variables of modules.
    project: Rc<HashMap<String, Place>>,
    /// Certain places that the procedure gives to variables which it does not declare.
    given: HashMap<String, Place>,
    /// How often another sheet can become active. The one that a single statement makes active is
    /// it behind every label, where each way to there goes through that statement.
    moves: usize,
    still: bool,
    home: Option<(Book, Option<String>, bool)>,
    /// An error can jump from any statement.
    handles: bool,
    after_exit: bool,
    jump: bool,
    settings: HashMap<String, usize>,
    databases: HashSet<String>,
    /// Variables that hold something of another program.
    foreign: HashMap<String, Held>,
    local: HashSet<String>,
    menu: Vec<Option<String>>,
}

enum Update<'a> {
    Variable(&'a str),
    /// Other cells on the sheet that is active already.
    Selection,
    /// Another sheet or workbook, with a selection of its own.
    Active,
    Globals,
    All,
    Call(usize),
}

impl State {
    /// The only entry point for mutating tracked facts. The first pass records
    /// changes in every enclosing loop. Both passes forget changes at joins.
    fn change(&mut self, what: Update) {
        if self.collect {
            if let Update::Variable(key) = what {
                self.tally.entry(key.to_owned()).or_default().changes += 1;
            }
            for id in &self.open {
                let Some(e) = self.mutations.get_mut(id) else {
                    continue;
                };
                if e.all {
                    continue;
                }
                if self.mutations_size >= super::MAX_PART {
                    e.all = true;
                    continue;
                }
                match what {
                    Update::Variable(key) => {
                        if e.names.insert(key.to_owned()) {
                            self.mutations_size += key.len() + 64
                        }
                    }
                    Update::Selection => e.selection = true,
                    Update::Active => e.active = true,
                    Update::Globals => e.globals = true,
                    Update::All => e.all = true,
                    Update::Call(i) => {
                        if e.calls.insert(i) {
                            self.mutations_size += 32
                        }
                    }
                }
            }
        }
        match what {
            Update::Variable(key) => {
                self.changes.insert(key.to_owned());
                if let Some(level) = self.levels.last_mut() {
                    level.names.insert(key.to_string());
                }
                self.places.append_rows.remove(key);
                self.places.aliases.remove(key);
                self.places.values.local.remove(key);
                self.databases.remove(key);
                self.foreign.remove(key);
                self.places.moved.remove(key);
                // A cell in row `r` is another one than `Cells(r, 1)` as soon as `r` changes.
                let uses = |p: &Place| p.uses.iter().any(|name| name == key);
                for alias in self.places.users.remove(key).unwrap_or_default() {
                    if self.places.aliases.get(&alias).is_some_and(uses) {
                        self.places.aliases.remove(&alias);
                    }
                }
                for place in &mut self.places.with {
                    if place.as_ref().is_some_and(uses) {
                        *place = None
                    }
                }
                if self.places.selection.as_ref().is_some_and(uses) {
                    self.places.selection = None
                }
            }
            Update::Globals => {
                let shared = self.shared.take();
                let own = |k: &String| {
                    let free = shared.as_ref().is_some_and(|all| !all.contains(k));
                    self.local.contains(k) || free && !self.params.contains(k)
                };
                self.places.append_rows.retain(|k, _| own(k));
                let project = &self.project;
                let kept =
                    |k: &String, p: &mut Place| own(k) || project.contains_key(k) && p.certain();
                self.places.aliases.retain(kept);
                self.places.values.local.retain(|k, _| own(k));
                self.foreign.retain(|k, _| own(k));
                self.databases.retain(own);
                self.shared = shared;
            }
            Update::Selection => {
                self.active_edits += 1;
                self.changes_active = true;
                if let Some(level) = self.levels.last_mut() {
                    level.moved = true;
                }
                self.places.selection = None;
            }
            Update::All | Update::Active => {
                self.moves += 1;
                if matches!(what, Update::All) {
                    self.places.append_rows.clear();
                    let mut aliases = std::mem::take(&mut self.places.aliases);
                    aliases.retain(|key, place| self.sure(key, place));
                    self.places.aliases = aliases;
                    self.places.values.local.clear();
                    self.databases.clear();
                    self.foreign.clear();
                }
                self.active_edits += 1;
                self.changes_active = true;
                if let Some(level) = self.levels.last_mut() {
                    level.selection = true;
                }
                self.places.switch(Book::Unknown);
            }
            Update::Call(_) => (),
        }
    }
    /// Whether a variable holds this place wherever it holds anything.
    fn sure(&self, key: &String, place: &Place) -> bool {
        let shared = || {
            self.project.contains_key(key)
                && !self.local.contains(key)
                && !self.params.contains(key)
        };
        place.certain() && (self.once.contains(key) || shared())
    }
    /// A label, where more than one way ends.
    fn arrives(&mut self) {
        let moves = self.moves;
        self.forget();
        self.moves = moves;
        self.jump = true;
        self.unreachable = false;
        if let Some((book, sheet, each)) = self.home.clone() {
            self.places.book = book;
            self.places.active = sheet;
            self.places.each = each;
        }
    }
    /// Whether a statement behind an exit or a jump is out of reach too. A block that begins there
    /// ends there as well. Nothing if the statement ends a block that begins there and one around it.
    fn behind(&mut self, t: &Words, colon: bool) -> Option<bool> {
        let ends = match (t.key(0), t.key(1)) {
            ("with" | "for" | "do" | "while", _) | ("select", "case") => {
                self.skipped += 1;
                return Some(true);
            }
            ("if", _) => {
                let block = t.position("then").is_some_and(|at| at + 1 == t.len());
                self.skipped += usize::from(block && !colon);
                return Some(true);
            }
            ("else" | "elseif" | "case", _) => return Some(self.skipped > 0),
            ("end", "if" | "select" | "with") => 1,
            _ => ends(t),
        };
        if ends > 0 && self.skipped == 0 {
            return Some(false);
        }
        self.skipped = self.skipped.checked_sub(ends)?;
        Some(true)
    }
    fn apply(&mut self, e: Effects, changes: &[bool]) {
        if e.all {
            self.forget();
            return;
        }
        if e.globals {
            self.change(Update::Globals)
        }
        if e.active || e.calls.iter().any(|i| changes[*i]) {
            self.change(Update::Active)
        } else if e.selection {
            self.change(Update::Selection)
        }
        for name in &e.names {
            self.change(Update::Variable(name))
        }
    }
    fn bind(&mut self, key: &str, place: Place) {
        self.change(Update::Variable(key));
        if self.collect && place.certain() {
            self.given.insert(key.to_owned(), place.clone());
        }
        for name in place.uses.iter().filter(|name| *name != key) {
            let users = self.places.users.entry(name.clone()).or_default();
            if users.last().is_none_or(|last| last != key) {
                users.push(key.to_owned());
            }
        }
        self.places.aliases.insert(key.to_owned(), place);
    }
    /// A change of a counter to a number, or by one that cannot make it less.
    fn counts(&mut self, key: &str, number: Option<i32>) {
        if self.collect {
            let tally = self.tally.entry(key.to_owned()).or_default();
            tally.known += 1;
            if let Some(n) = number {
                let n = u32::try_from(n).unwrap_or(0);
                tally.least = Some(tally.least.map_or(n, |least| least.min(n)));
            }
        }
    }
    fn assign(&mut self, word: &lex::Token, args: &Words, context: &Context) {
        let key = word.key.as_ref();
        let append = self.places.append_source(args, context);
        if let Some(n) = self.places.values.number(args).filter(|_| args.len() < 3) {
            self.counts(key, Some(n));
        } else if args.len() == 3
            && args.key(0) == key
            && args.key(1) == "+"
            && args.raw(2).bytes().all(|c| c.is_ascii_digit())
        {
            self.counts(key, None);
        }
        if self.places.holds(key).is_none() {
            self.places.held.insert(key.to_owned(), Held::Value);
        }
        self.change(Update::Variable(key));
        if let Some(place) = append {
            self.places.append_rows.insert(key.into(), place);
        }
        self.places.values.assignment(word, args, false);
    }
    fn switch(&mut self, book: Book) {
        self.change(Update::Active);
        self.places.book = book;
    }
    fn select(&mut self, p: &Place, selection: bool) {
        // Cells without a sheet, and those of the active sheet, leave that sheet active.
        let same = p.sheet == self.places.active && p.each == self.places.each;
        let cells = !p.is_sheet() && !p.workbook && !p.loose && p.holder.is_none();
        if cells && same && p.book == self.places.book {
            self.change(Update::Selection);
            self.places.selection = selection.then(|| p.clone());
            return;
        }
        self.switch(if p.loose {
            Book::Unknown
        } else {
            p.book.clone()
        });
        self.places.active = p.sheet.clone();
        self.places.each = p.each;
        let straight = self.levels.is_empty() && !self.jump && !self.handles && !self.inline;
        if self.still && straight && !p.loose && p.holder.is_none() {
            self.home = Some((p.book.clone(), p.sheet.clone(), p.each));
        }
        if selection {
            self.places.selection = Some(p.clone())
        }
    }
    fn shifted(&mut self, closed: Option<&Book>) {
        self.expires(closed);
        self.switch(Book::Unknown);
    }
    /// Places that a closed workbook or cells that moved take away.
    fn expires(&mut self, closed: Option<&Book>) {
        let invalid = |p: &Place| match closed {
            Some(Book::This) => p.book == Book::This,
            Some(_) => p.book != Book::This,
            None => !p.workbook && !p.is_sheet(),
        };
        let keys: Vec<_> = self
            .places
            .aliases
            .iter()
            .filter(|(_, v)| invalid(v))
            .map(|(k, _)| k.clone())
            .collect();
        for k in keys {
            self.change(Update::Variable(&k));
            self.places.moved.insert(k);
        }
        for place in &mut self.places.with {
            if place.as_ref().is_some_and(invalid) {
                *place = None
            }
        }
    }
    fn database(&mut self, key: &str) {
        self.change(Update::Variable(key));
        self.databases.insert(key.to_owned());
    }
    fn conditional(&self) -> bool {
        self.branches > 0 || !self.open.is_empty() || self.inline || self.compiled
    }
    /// All that has to hold for a step, the nearest condition first.
    fn condition(&self) -> String {
        let mut all = vec![];
        if !self.lead.is_empty() {
            all.push(self.lead.as_str());
        } else if self.inline {
            all.push(UNKNOWN);
        }
        for block in self.blocks.iter().rev().filter(|b| b.subject.is_none()) {
            all.push(match &block.text {
                Some(text) => text,
                None if block.looped => "for each iteration",
                None => UNKNOWN,
            });
        }
        // Words for many levels explain nothing more, and each step repeats them.
        let mut length = 0;
        let count = all.len();
        all.retain(|text| {
            length += text.len() + 2;
            length <= CONDITIONS
        });
        if all.len() < count {
            all.push("inside of more conditions");
        }
        if self.compiled || all.is_empty() && (self.jump || self.after_exit) {
            all.push("if this branch is taken");
        }
        all.join(", ")
    }
    fn depth(&self) -> usize {
        self.blocks.iter().filter(|b| b.subject.is_none()).count()
    }
    /// A branch or the body of a loop begins. What is known before it stays true in it.
    fn enter(&mut self) {
        self.levels.push(Level::default());
    }
    /// The next branch begins, or the code behind all of them. Nothing that one branch changed is
    /// known there.
    fn join(&mut self) {
        let Some(level) = self.levels.pop() else {
            return;
        };
        for key in &level.names {
            self.places.append_rows.remove(key);
            let kept = |p: &Place| self.sure(key, p);
            if !self.places.aliases.get(key).is_some_and(kept) {
                self.places.aliases.remove(key);
            }
            self.places.values.local.remove(key);
            self.databases.remove(key);
            self.foreign.remove(key);
        }
        if level.selection {
            self.places.switch(Book::Unknown)
        } else if level.moved {
            self.places.selection = None
        }
        self.levels.push(level);
    }
    /// A branch or a loop ends. For the one around it, its changes are changes as well.
    fn leave(&mut self) {
        self.join();
        if let Some(level) = self.levels.pop()
            && let Some(outer) = self.levels.last_mut()
        {
            outer.names.extend(level.names);
            outer.selection |= level.selection;
            outer.moved |= level.moved;
        }
    }
    /// A constant of a procedure hides one of the module only there. Keep one whose value has no
    /// words apart, because its name alone would not say it.
    fn constant(&mut self, t: &Words, global: bool) {
        if let Some(at) = t.position("=")
            && identifier(t.raw(1))
        {
            if global {
                self.places.values.assignment(&t[1], &t[at + 1..], true);
            } else {
                self.places.values.assignment(&t[1], &t[at + 1..], false);
            }
            if self.places.values.text(&t[1..2]).is_none() {
                self.places.values.unknown.insert(t.key(1).into());
            }
        }
    }
    fn finish(&mut self, proc: &mut Procedure) {
        proc.changes_active = self.changes_active;
        for (name, changes) in &mut proc.gets {
            *changes &= self.changes.contains(&name.to_lowercase());
        }
        if self.collect {
            proc.secrets = std::mem::take(&mut self.places.values.secrets);
            proc.routes = std::mem::take(&mut self.places.values.routes);
            let safe = |key: &String| !self.places.outer.contains_key(key);
            let free = |key: &String| {
                let shared = self.shared.as_ref().is_none_or(|all| all.contains(key));
                safe(key) && !self.params.contains(key) && (self.local.contains(key) || !shared)
            };
            let own = self.tally.iter().filter(|(key, _)| free(key));
            proc.own = own
                .map(|(key, tally)| (key.clone(), Counted::new(tally)))
                .collect();
            let got = |(name, changes): &(String, bool)| {
                let tally = self.tally.get(&name.to_lowercase()).filter(|_| *changes);
                tally.map(Counted::new).unwrap_or_default()
            };
            proc.got = proc.gets.iter().map(got).collect();
            let inner = |key: &String| self.local.contains(key) || self.params.contains(key);
            let mut given = std::mem::take(&mut self.given);
            proc.outside = self
                .tally
                .iter()
                .filter(|(key, tally)| tally.changes > 0 && !inner(key))
                .map(|(key, tally)| (key.clone(), Counted::new(tally), given.remove(key)))
                .collect();
            proc.moves = self.moves;
            proc.targets = std::mem::take(&mut self.targets);
            proc.floors = std::mem::take(&mut self.tally)
                .into_iter()
                .filter(|(key, tally)| tally.changes == tally.known && safe(key))
                .filter_map(|(key, tally)| Some((key, tally.least?)))
                .collect();
        }
        let own = |name: &String| {
            self.local.contains(name)
                || proc.gets.iter().any(|(got, _)| got.to_lowercase() == *name)
        };
        // Where a sheet is certain, the steps name it and not the variable.
        let mut shares: Vec<_> = proc
            .steps
            .iter()
            .flat_map(|step| step.uses.iter().chain(&step.sets))
            .filter(|name| !own(name) && !self.project.contains_key(*name))
            .filter_map(|name| Some((name.clone(), self.places.outer.get(name)?.1.clone())))
            .collect();
        shares.sort();
        shares.dedup();
        proc.shares = shares;
        proc.mutations = std::mem::take(&mut self.mutations);
        proc.steps.retain(|s| s.action != "restored");
        proc.unresolved = proc.dynamic_lines.len();
    }
    // A call may change the active sheet, module state and any ByRef argument.
    // Locally declared variables not passed to it remain private to this procedure.
    fn called(&mut self, index: usize, args: &Words, symbols: &Symbols) {
        self.change(Update::Call(index));
        if !self.collect && symbols.moves[index] {
            self.change(Update::Active)
        }
        self.change(Update::Globals);
        // Only a variable on its own, or an entry of one, can be changed there. An expression
        // such as `sheet.Cells(1, 2).Value` hands over a copy.
        for (value, at) in symbols.given(index, arguments(args)) {
            // What the first pass has shown to stay the same there.
            if self.collect
                && let Some(at) = at
            {
                let values = &mut self.places.values;
                values.learn(|values, routes| {
                    paths::learn(values, value, Who::Param(index, at), routes);
                });
            }
            let changes = |at: usize| symbols.changes.get(index)?.get(at).copied();
            let kept = at.and_then(changes) == Some(false);
            let whole = value.len() == 1 || value.after(1) == value.len();
            if !kept && identifier(value.raw(0)) && whole {
                self.change(Update::Variable(value.key(0)));
                if self.collect {
                    let tally = self.tally.entry(value.key(0).to_owned()).or_default();
                    tally.passed.push((index, at));
                }
            }
        }
    }
    fn forget(&mut self) {
        self.change(Update::All)
    }
}

/// A condition that has no words.
const UNKNOWN: &str = "if the condition holds";
/// Stands among the variables of a step whose cells are on the active sheet. No variable has this
/// name.
pub(super) const ACTIVE: &str = "the active sheet";
/// Variables of modules whose place is known in every procedure. Real projects have a few.
const SURE: usize = 128;
/// Variables that every module knows.
const PUBLIC: usize = 512;
/// Bytes of all conditions around one step.
const CONDITIONS: usize = 400;

impl Step {
    /// A label, or a jump that no condition holds back.
    fn flow(line: usize, text: String, depth: usize) -> Self {
        Self::new(line, "flow", text, depth)
    }
    fn new(line: usize, action: &'static str, text: String, depth: usize) -> Self {
        Self {
            line,
            action,
            text,
            condition: String::new(),
            target: None,
            binding: None,
            depth,
            lead: String::new(),
            covered: false,
            active: false,
            open: false,
            uses: vec![],
            sets: None,
        }
    }
}

struct Line<'a> {
    state: &'a mut State,
    proc: &'a mut Procedure,
    context: &'a Context,
    symbols: &'a Symbols,
    number: usize,
}

fn number(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|c| c.is_ascii_digit())
}

fn value_member(k: &str) -> bool {
    matches!(
        k,
        "value"
            | "value2"
            | "formula"
            | "formular1c1"
            | "formula2"
            | "formulalocal"
            | "formular1c1local"
    )
}

impl Line<'_> {
    /// When an expression is not fully understood, Excel object methods can
    /// still change the active document, including inside arguments or With.
    /// This list can only discard knowledge, never manufacture a step.
    fn uncertain(&mut self, t: &Words, previous: usize) {
        if t.key(0) == "on" && t.key(1) == "error" {
            return;
        }
        // A connection to a database opens no workbook.
        let own = |step: &Step| step.line == self.number && step.action == "database";
        if self.proc.steps.last().is_some_and(own) {
            return;
        }
        // `Add` and `Remove` of a list touch no workbook.
        if t.key(1) == "." && self.state.places.holds(t.key(0)) == Some(Held::List) {
            return;
        }
        let mut count = 0;
        let mut shift = false;
        for (i, token) in t.iter().enumerate() {
            // What another program opens, adds or closes is nothing of Excel.
            if i > 0 && t.key(i - 1) == "." && self.outside(t, i) {
                continue;
            }
            // `GoTo` is a jump, `Application.Goto` selects cells.
            let jump = token.key == "goto" && (i == 0 || t.key(i - 1) != ".");
            if jump || i > 0 && t.key(i - 1) != "." && token.key != "gosub" {
                continue;
            }
            match token.key.as_ref() {
                "cut" | "delete" | "insert" => {
                    shift = true;
                    count += 1
                }
                "select" if i == 0 && t.key(1) == "case" => (),
                "visible"
                    if t.key(i + 1) == "="
                        && !matches!(t.key(i + 2), "true" | "xlsheetvisible") =>
                {
                    count += 1
                }
                "open" | "close" if i == 0 => (),
                // Parts of a sheet that get one more. Only a new sheet, book or chart sheet becomes
                // the active one.
                "add"
                    if i > 1
                        && matches!(
                            t.key(i - 2),
                            "sortfields"
                                | "names"
                                | "formatconditions"
                                | "validation"
                                | "hyperlinks"
                                | "comments"
                                | "listrows"
                                | "listobjects"
                        ) => {}
                "select" | "activate" | "goto" | "gosub" | "open" | "opentext" | "add" | "copy"
                | "move" | "close" | "show" | "run" | "activatenext" | "activateprevious"
                | "followhyperlink" | "unhide" => count += 1,
                _ => (),
            }
        }
        if shift {
            // Cells that move are no reason for another sheet to become the active one.
            let cells = count == 1
                && self
                    .state
                    .places
                    .path(t, self.context)
                    .is_some_and(|(place, n)| {
                        !place.is_sheet()
                            && !place.workbook
                            && t.key(n) == "."
                            && matches!(t.key(n + 1), "cut" | "delete" | "insert")
                    });
            if cells {
                self.state.expires(None);
                if self.state.places.selection.is_some() {
                    self.state.change(Update::Selection);
                }
            } else {
                self.state.shifted(None);
            }
        } else if count > self.state.active_edits - previous {
            self.state.switch(Book::Unknown);
            // What this line selects is not known. Later words for the active cell need to say so.
            self.state.change(Update::Variable(CELL));
            self.tell("activate", "can select other cells".into(), vec![]);
            self.proc.steps.last_mut().unwrap().sets = Some(CELL.to_owned());
        }
    }
    fn dynamic(&mut self) {
        self.proc.dynamic_lines.insert(self.number);
        if !self.state.quiet {
            self.proc.untold.insert(self.number);
        }
    }
    fn add(&mut self, action: &'static str, text: String) {
        self.tell(action, text, vec![]);
    }
    fn tell(&mut self, action: &'static str, text: String, mut uses: Vec<String>) {
        if self.state.collect {
            let step = Step::new(self.number, action, String::new(), 0);
            self.proc.steps.push(step);
            return;
        }
        if !self.state.lead.is_empty() {
            uses.extend(self.state.leads.iter().cloned());
        }
        let mark = uses.iter().position(|name| name == ACTIVE);
        let active = mark.is_some();
        uses.retain(|name| name != ACTIVE);
        self.proc.steps.push(Step {
            condition: self.state.condition(),
            lead: self.state.lead.clone(),
            active,
            uses,
            ..Step::new(self.number, action, text, self.state.depth())
        });
    }
    /// A variable, a list or a constant gets a value. Steps that nothing else names are left out.
    fn sets(&mut self, word: &lex::Token, text: String, uses: Vec<String>) {
        self.sets_value(word, text, uses, false);
    }

    fn sets_value(&mut self, word: &lex::Token, text: String, uses: Vec<String>, boolean: bool) {
        let (name, key) = (word.raw, word.key.as_ref());
        let known = &self.state.places.values;
        let flag = boolean && values::predicate(name);
        let hidden = !flag && values::private(key)
            || known.secret(key)
            || known.private(name) && values::shows(&text);
        let (text, uses) = match hidden {
            true => {
                self.proc.untold.insert(self.number);
                (format!("sets {name} to a value that is not shown"), vec![])
            }
            false => (text, uses),
        };
        self.tell("set", text, uses);
        self.proc.steps.last_mut().unwrap().sets = Some(key.to_owned());
    }
    fn place(&mut self, action: &'static str, verb: &str, p: &Place, detail: &str) {
        self.placed(action, verb, p, detail, vec![]);
    }
    fn placed(
        &mut self,
        action: &'static str,
        verb: &str,
        p: &Place,
        detail: &str,
        mut uses: Vec<String>,
    ) {
        if self.state.collect {
            return self.add(action, String::new());
        }
        uses.extend(p.uses.iter().cloned());
        uses.extend(p.somewhere().then(|| ACTIVE.to_owned()));
        self.tell(action, format!("{verb} {}{detail}", p.words()), uses);
        if p.book == Book::This
            && p.holder.is_none()
            && let Some(address) = p
                .address
                .as_deref()
                .filter(|address| !address.contains('['))
                .or_else(|| {
                    let name = p.label.as_deref()?.strip_prefix("named range ")?;
                    Some(name.split_once(" (").map_or(name, |(name, _)| name))
                })
        {
            self.proc.references.push(
                json!({"line":self.number,"sheet":p.sheet,"address":address,"access":action}),
            );
        }
        if p.dynamic || p.book == Book::Unknown {
            self.proc.dynamic_lines.insert(self.number);
        }
        if p.vague && !self.state.quiet {
            self.proc.untold.insert(self.number);
        }
    }
    fn call(&mut self, name: &str, args: &Words) -> bool {
        let Some(index) = self.symbols.lookup(&self.proc.module, name) else {
            return false;
        };
        self.proc.calls.insert(name.to_owned());
        let told = self.arguments(args, index, values::private(name));
        if told.is_none() && !self.state.quiet {
            self.proc.untold.insert(self.number);
        }
        let (args_said, uses) = told.unwrap_or_default();
        self.tell("call", format!("calls {name}{args_said}"), uses);
        self.proc.steps.last_mut().unwrap().target = Some(index);
        self.state.called(index, args, self.symbols);
        true
    }
    /// The texts that go to procedures of the project within a statement, by what these do with them.
    fn hands(&mut self, t: &Words) {
        let (symbols, collect) = (self.symbols, self.state.collect);
        // The first pass knows the calls that belong to nothing from elsewhere.
        let none = match collect {
            true => t.position(".").is_none(),
            false => symbols.handed.is_empty(),
        };
        if none || paths::deep(t) {
            return;
        }
        let mut alone = true;
        for i in 0..t.len() {
            alone = alone && (t.key(i) == "." || identifier(t.raw(i)));
            let member = i > 0 && t.key(i - 1) == ".";
            let open = t.key(i + 1) == "(";
            // `store.Save "Slips", 7`
            let calls = open || alone && member && !matches!(t.key(i + 1), "" | "." | "=");
            if !calls || collect && !member || !symbols.names.contains(t.key(i)) {
                continue;
            }
            let name = t.raw(i);
            let called = match member {
                false => symbols.lookup(&self.proc.module, name),
                true => (i > 1)
                    .then(|| symbols.lookup("", &format!("{}.{name}", t.raw(i - 2))))
                    .flatten()
                    .or_else(|| paths::own(t.key(i)).then(|| symbols.lookup("", name))?),
            };
            let Some(called) = called else {
                continue;
            };
            let args = match open {
                true => t[i + 1..].arguments().0,
                false => &t[i + 1..],
            };
            let places = &mut self.state.places;
            if !collect && !symbols.local(&places.values, called, args) {
                continue;
            }
            for (value, at) in symbols.given(called, args) {
                let Some(at) = at.filter(|_| !value.is_empty()) else {
                    continue;
                };
                if collect {
                    let learn = |values: &Values, routes: &mut Routes| {
                        paths::learn(values, value, Who::Param(called, at), routes);
                    };
                    places.values.learn(learn);
                } else if let facts = symbols.handed(called, at)
                    && !facts.is_empty()
                {
                    places
                        .masks
                        .extend(paths::given(&places.values, value, facts));
                }
            }
        }
    }
    fn reads(&mut self, t: &Words) {
        let mut i = 0;
        while i < t.len() {
            let part = &t[i..];
            if i > 0
                && (t.key(i - 1) == "."
                    || part.key(0) == "." && (identifier(t.raw(i - 1)) || t.key(i - 1) == ")"))
            {
                i += 1;
                continue;
            }
            if matches!(part.key(0), "msgbox" | "inputbox" | "shell") && part.key(1) == "(" {
                self.prompt(part.key(0), part[1..].arguments().0);
            } else if let Some((p, n)) = self.state.places.path(part, self.context)
                && n > 0
            {
                if !p.is_sheet()
                    && !p.workbook
                    && (part.key(n) != "."
                        || value_member(part.key(n + 1))
                        || part.key(n + 1) == "text")
                {
                    self.place("read", "reads", &p, "");
                }
                i += n;
                continue;
            } else if matches!(
                part.key(0),
                "cells" | "range" | "bracket" | "sheets" | "worksheets" | "workbooks"
            ) {
                self.dynamic();
            } else if part.key(1) == "(" && part.key(0) != self.proc.name.to_lowercase() {
                self.call(part.raw(0), part[1..].arguments().0);
            }
            i += 1;
        }
    }
    fn prompt(&mut self, kind: &str, args: &Words) {
        if matches!(kind, "runpython" | "runfrozenpython" | "shell") {
            let value = self.state.places.values.text(args.arg("prompt", 0));
            let text = values::program(kind, value);
            if matches!(
                text.as_str(),
                "runs Python through RunPython"
                    | "starts a program"
                    | "starts a program through RunFrozenPython"
            ) {
                self.dynamic()
            }
            self.add("run", text);
            return;
        }
        let (action, verb) = match kind {
            "inputbox" => ("input", "asks for input"),
            "raise" => ("message", "raises the error"),
            _ => ("message", "shows a message"),
        };
        let question = match kind {
            "raise" => args.arg("description", 2),
            _ => args.arg("prompt", 0),
        };
        if kind == "raise" && (question.is_empty() || question.key(0) == "err") {
            // An error that the macro has caught goes on to the macro that called it.
            let caught = question.key(0) == "err" || args.arg("number", 0).key(0) == "err";
            let text = if caught {
                "passes the error on"
            } else {
                "raises an error"
            };
            return self.add(action, text.into());
        }
        // What stands in the box before anybody types.
        let (mut start, mut more) = (String::new(), vec![]);
        let default = args.arg("default", 2);
        if kind == "inputbox" && !default.is_empty() && default.raw(0) != "\"\"" {
            if let Some((text, uses)) = self.words(|teller| teller.part(default)) {
                (start, more) = (format!(" with {text} as the default"), uses);
            } else {
                self.proc.untold.insert(self.number);
            }
        }
        let value = self.state.places.values.text(question);
        if let Some(s) = value.filter(|s| public(s)) {
            self.tell(action, format!("{verb} “{s}”{start}"), more);
        } else if let Some((text, uses)) = self.say(question) {
            self.proc.dynamic_lines.insert(self.number);
            more.extend(uses);
            self.tell(action, format!("{verb} {text}{start}"), more);
        } else {
            self.dynamic();
            self.add(action, verb.replace("the error", "an error"));
        }
    }

    /// Remember the variables and the texts that go where something asks for a password, and what
    /// people answer when the macro asks them for one.
    fn hides(&mut self, t: &Words) {
        let mut found = vec![];
        let lists = &mut self.state.lists;
        secrets::uses(t, lists, &mut |value, ask| found.push((value, ask)));
        self.proc.asks |= found.iter().any(|(_, ask)| *ask != Ask::BESIDE);
        // Not what is counted or cut beside such a name.
        let alone = |t: &Words| t.iter().all(|t| t.key == "." || identifier(t.raw));
        for (value, ask) in found {
            if ask != Ask::NAMED || alone(value) {
                self.keeps(value);
            }
        }
        let mut texts = t.iter().filter(|word| word.key == "string literal");
        self.proc.login = self.proc.login || texts.any(|word| values::asks(word.raw));
        // `name = Trim(TextBox1.Text)`
        let typed = |at: usize| {
            identifier(t.raw(at))
                && t.key(at + 1) == "."
                && matches!(t.key(at + 2), "value" | "text")
        };
        if t.key(1) == "=" && identifier(t.raw(0)) && (2..t.len()).any(typed) {
            self.proc.typed.insert(t.key(0).to_owned());
        }
    }
    /// The variables and texts of something that is a password.
    fn keeps(&mut self, t: &Words) {
        let mut next = 0;
        while let Some(word) = t.get(next) {
            let at = next;
            next += 1;
            // The name of a cell or the key of an entry is none.
            if word.key == "(" && at > 0 {
                // What a procedure of the project gets passes on or does not. `secrets` knows.
                let own = |name: &str| secrets::cells(name) || self.symbols.names.contains(name);
                let name = t.key(at - 1);
                if name == "item" || own(name) || self.state.places.holds(name).is_some() {
                    next = t.after(at);
                }
                continue;
            }
            if word.key == "string literal" {
                let text = word.raw[1..word.raw.len() - 1].replace("\"\"", "\"");
                // A shorter one stands everywhere and says nothing.
                if text.chars().count() > 2 {
                    self.proc.kept.push(text);
                }
                continue;
            }
            // A variable, one of another module, or a field in which people type.
            let value = |at: usize| t.key(at) == "." && matches!(t.key(at + 1), "value" | "text");
            let whole = !matches!(t.key(at + 1), "." | "(") || value(at + 1);
            let part = at > 0 && value(at - 1);
            if !identifier(word.raw)
                || !whole
                || part
                || matches!(word.key.as_ref(), "true" | "false")
            {
                continue;
            }
            let secrets = &mut self.state.places.values.secrets;
            secrets.insert(word.key.to_string());
            if at > 1 && t.key(at - 1) == "." {
                secrets.insert(format!("{}.{}", t.key(at - 2), word.key));
            }
        }
    }

    fn statement(&mut self, t: &Words, colon: bool) -> Option<()> {
        if self.state.collect {
            self.hides(t);
        }
        let places = &mut self.state.places;
        if self.state.collect {
            places
                .values
                .learn(|values, routes| paths::collect(values, t, routes));
        } else {
            places.masks.extend(paths::masks(&places.values, t));
        }
        self.hands(t);
        match (t.key(0), t.key(1)) {
            ("attribute", _) => {
                if t.key(1) == self.proc.name.to_lowercase()
                    && t.key(3) == "vb_procdata"
                    && t.key(5) == "vb_invoke_func"
                    && let Some(key) = t
                        .raw(7)
                        .strip_prefix('"')
                        .and_then(|s| s.split_once("\\n"))
                        .map(|p| p.0)
                    && key.len() == 1
                    && key.starts_with(|c: char| c.is_ascii_alphabetic())
                {
                    let shift = if key.starts_with(|c: char| c.is_ascii_uppercase()) {
                        "Shift+"
                    } else {
                        ""
                    };
                    self.proc
                        .triggers
                        .push(format!("shortcut Ctrl+{shift}{}", key.to_ascii_uppercase()));
                }
                return Some(());
            }
            ("dim" | "static", _) if identifier(t.raw(1)) => {
                for (name, held, _) in declared(&t[1..]) {
                    if t.key(0) == "dim" {
                        self.state.local.insert(name.key.to_string());
                    }
                    self.state.places.aliases.remove(name.key.as_ref());
                    self.state.places.held.insert(name.key.to_string(), held);
                }
                return Some(());
            }
            ("redim", _) => {
                self.sized(t);
                return Some(());
            }
            ("static" | "option", _) => return Some(()),
            ("const", _) => {
                self.state.constant(t, false);
                return Some(());
            }
            _ => (),
        }
        self.proc.empty = false;
        match (t.key(0), t.key(1)) {
            ("with", _) => {
                if self.state.places.with.len() >= DEPTH {
                    return None;
                }
                let functions = matches!(
                    (t.len(), t.key(1), t.key(3)),
                    (2, "worksheetfunction", _) | (4, "application", "worksheetfunction")
                );
                self.state.places.functions.push(functions);
                let sorted = self.sorted(&t[1..]).filter(|(_, n)| *n == t.len() - 1);
                let sorted = sorted.map(|(key, _)| key);
                let known = functions || sorted.is_some();
                self.state.sorts_with.push(sorted);
                let value = if t.key(1) == "workbooks" && t.key(2) == "." && t.key(3) == "open" {
                    let name = arguments(&t[4..]).arg("filename", 0);
                    let file = self.state.places.values.path(name);
                    let book = file.clone().map_or(Book::Unknown, Book::Opened);
                    self.file("open", "opens", file, name);
                    self.state.switch(book.clone());
                    Some(Place {
                        workbook: true,
                        book,
                        ..Place::default()
                    })
                } else {
                    self.state
                        .places
                        .path(&t[1..], self.context)
                        .filter(|(_, n)| *n == t.len() - 1)
                        .map(|(p, _)| p)
                };
                let thing = match &value {
                    Some(place) if !place.workbook => None,
                    _ if functions => None,
                    _ => self.names(&t[1..]),
                };
                if value.is_none() && thing.is_none() && !known {
                    self.dynamic()
                }
                self.state.places.things.push(thing);
                self.state.menu.push(self.caption(&t[1..]));
                self.state.places.with.push(value);
            }
            ("end", "with") => {
                self.state.places.with.pop()?;
                self.state.places.functions.pop();
                self.state.places.things.pop();
                self.state.sorts_with.pop();
                self.state.menu.pop()?;
            }
            ("if" | "elseif", _) => {
                let Some(at) = t.position("then") else {
                    self.dynamic();
                    self.state.jump = true;
                    return Some(());
                };
                if t.key(0) == "elseif" {
                    self.state.join();
                }
                let told = self.words(|teller| teller.test(&t[1..at]));
                self.covers(told.is_some(), &t[1..at]);
                let told = told.map(|(text, uses)| (format!("if {text}"), uses));
                if at + 1 < t.len() || colon {
                    if !self.state.inline {
                        self.state.enter();
                    }
                    self.state.inline = true;
                    if let Some((text, uses)) = told {
                        self.state.lead = text;
                        self.state.leads = uses;
                    } else {
                        self.state.lead = UNKNOWN.into();
                        self.proc.untold.insert(self.number);
                    }
                    self.inline(&t[at + 1..]);
                } else if t.key(0) == "if" {
                    self.state.branches += 1;
                    self.state.enter();
                    self.opens(false, told);
                } else {
                    self.turns(told);
                }
            }
            ("else", _) => {
                self.state.join();
                if self.state.nested {
                    self.lead(None);
                } else if self.state.inline {
                    self.state.lead = "otherwise".into();
                } else {
                    self.state.blocks.pop();
                    self.opens(false, Some(("otherwise".into(), vec![])));
                }
                self.inline(&t[1..]);
            }
            ("select", "case") => {
                let told = self.words(|teller| teller.subject(&t[2..]));
                self.covers(told.is_some(), &t[2..]);
                self.state.branches += 1;
                self.state.enter();
                let (text, uses) = told.map_or((None, vec![]), |(text, uses)| (Some(text), uses));
                self.state.chosen = uses;
                self.state.blocks.push(Block {
                    text: None,
                    looped: false,
                    subject: Some(text),
                });
            }
            ("case", _) => {
                self.state.join();
                let mut later = false;
                if self
                    .state
                    .blocks
                    .last()
                    .is_some_and(|b| b.subject.is_none() && !b.looped)
                {
                    self.state.blocks.pop();
                    later = true;
                }
                let subject = self
                    .state
                    .blocks
                    .last()
                    .and_then(|b| b.subject.clone())
                    .flatten();
                let mut told = match (&subject, t.key(1)) {
                    (_, "else") => Some(("otherwise".to_owned(), vec![])),
                    (Some(subject), _) => self
                        .words(|teller| teller.cases(subject, &t[1..]))
                        .map(|(text, uses)| (format!("if {text}"), uses)),
                    _ => None,
                };
                if let Some((text, uses)) = &mut told {
                    uses.extend(self.state.chosen.iter().cloned());
                    if later && text != "otherwise" {
                        *text = format!("otherwise, {text}");
                    }
                }
                self.covers(told.is_some(), &t[1..]);
                self.opens(false, told);
            }
            ("end", "") => {
                self.add("exit", "stops all running macros".into());
            }
            ("end", "if" | "select") => {
                self.state.leave();
                self.state.branches = self.state.branches.saturating_sub(1);
                if t.key(1) == "select"
                    && self
                        .state
                        .blocks
                        .last()
                        .is_some_and(|b| b.subject.is_none() && !b.looped)
                {
                    self.state.blocks.pop();
                }
                self.state.blocks.pop();
            }
            ("for" | "do" | "while", _) => {
                let told = self.repeats(t);
                self.covers(told.is_some(), &t[1..]);
                if t.key(0) == "for" {
                    let var = t.key(if t.key(1) == "each" { 2 } else { 1 });
                    if self.state.places.holds(var).is_none() {
                        self.state.places.held.insert(var.into(), Held::Value);
                    }
                    if t.len() == 7
                        && t.key(1) == "each"
                        && t.key(3) == "in"
                        && t.key(4) == "thisworkbook"
                        && t.key(5) == "."
                        && t.key(6) == "worksheets"
                    {
                        self.state.bind(
                            var,
                            Place {
                                each: true,
                                ..Place::default()
                            },
                        )
                    } else {
                        if let Some(least) = self.least(t) {
                            self.state.counts(var, Some(least));
                        }
                        self.state.change(Update::Variable(var))
                    }
                }
                self.state.enter();
                self.opens(true, told);
            }
            ("next" | "loop" | "wend", _) => {
                (0..ends(t)).for_each(|_| self.state.leave());
                if t.key(0) == "loop" && t.len() > 1 {
                    let told = self.words(|teller| teller.test(&t[2..]));
                    self.covers(told.is_some(), &t[2..]);
                    if let Some((text, uses)) = told {
                        let word = if t.key(1) == "until" {
                            "until"
                        } else {
                            "as long as"
                        };
                        self.tell("flow", format!("repeats {word} {text}"), uses);
                    } else {
                        self.proc.untold.insert(self.number);
                    }
                }
                for _ in 0..ends(t) {
                    // A branch that is still open here belongs to damaged code.
                    while self.state.blocks.last().is_some_and(|b| !b.looped) {
                        self.state.blocks.pop();
                    }
                    self.state.blocks.pop();
                }
                self.state
                    .open
                    .truncate(self.state.open.len().saturating_sub(ends(t)));
            }
            ("on", "error") => {
                let text = match (t.key(2), t.key(3)) {
                    ("resume", "next") => {
                        "from here on, goes on with the next statement after an error".into()
                    }
                    ("goto", "0") => "from here on, stops at an error".into(),
                    ("goto", _) if identifier(t.raw(3)) || number(t.raw(3)) => {
                        self.state.handles = true;
                        self.state.targets.insert(t.key(3).to_owned());
                        format!("from here on, goes to {} after an error", t.raw(3))
                    }
                    _ => return Some(()),
                };
                self.add("flow", text);
            }
            _ => self.inline(t),
        }
        Some(())
    }

    /// What a jump leaves behind is known at no label. The statement behind it needs a label.
    fn jumps(&mut self, t: &Words) {
        self.state.jump = true;
        match t.key(0) {
            "gosub" => self.state.forget(),
            _ => self.state.unreachable = true,
        }
        if self.state.collect && t.len() > 1 {
            self.state.targets.insert(t.key(1).to_owned());
        }
        self.proc.dynamic_lines.insert(self.number);
        let text = match (t.key(0), t.key(1)) {
            ("resume", "next") => "goes on after the statement with the error".into(),
            ("resume", "" | "0") => "tries the statement with the error again".into(),
            ("goto" | "resume", _) if identifier(t.raw(1)) || number(t.raw(1)) => {
                format!("goes on at {}", t.raw(1))
            }
            _ => return self.dynamic(),
        };
        self.add("flow", text);
    }

    /// A statement, or what follows `Then` and `Else` on the line of an `If`.
    fn inline(&mut self, mut t: &Words) {
        if t.key(0) != "if"
            && let Some(at) = t.position("else")
        {
            self.action(&t[..at]);
            self.turn((!self.state.nested).then(|| "otherwise".into()));
            t = &t[at + 1..];
        }
        match t.key(0) {
            "if" => self.nested(t),
            _ => self.action(t),
        }
    }
    /// The other branch of an `If` on one line.
    fn turn(&mut self, lead: Option<String>) {
        self.state.join();
        self.state.unreachable = false;
        self.lead(lead);
    }
    fn lead(&mut self, text: Option<String>) {
        if text.is_none() {
            self.proc.untold.insert(self.number);
        }
        self.state.lead = text.unwrap_or_else(|| UNKNOWN.into());
    }
    /// `If a Then If b Then x Else y Else z`, where an `Else` belongs to the nearest `If` before it
    /// that has none yet.
    fn nested(&mut self, mut t: &Words) {
        if !self.state.inline {
            self.state.enter();
            self.state.inline = true;
        }
        self.state.nested = true;
        let lead = std::mem::take(&mut self.state.lead);
        let mut lead = (lead != UNKNOWN).then_some(lead);
        // What holds behind the `Else` of each `If`, as long as that has words.
        let mut others = vec![Some("otherwise".to_owned())];
        loop {
            while t.key(0) == "if"
                && let Some(at) = t.position("then")
            {
                let told = self.words(|teller| teller.test(&t[1..at]));
                self.covers(told.is_some(), &t[1..at]);
                let both = lead.zip(told).map(|(lead, (text, uses))| {
                    self.state.leads.extend(uses);
                    match lead.as_str() {
                        "" => (format!("if {text}"), "otherwise".to_owned()),
                        _ => {
                            let and = if lead == "otherwise" { "" } else { "and " };
                            let other = format!("{lead}, but not if {text}");
                            (format!("{lead}, {and}if {text}"), other)
                        }
                    }
                });
                let (then, other) = both.unzip();
                others.push(other);
                lead = then;
                t = &t[at + 1..];
            }
            self.lead(lead);
            let end = t.position("else").unwrap_or(t.len());
            self.action(&t[..end]);
            if end == t.len() {
                return;
            }
            t = &t[end + 1..];
            lead = others.pop().flatten();
            self.turn(lead.clone());
        }
    }

    /// `ReDim` and `Erase`. How big an array is says nothing about what the macro does.
    fn sized(&mut self, t: &Words) {
        let from = if t.key(1) == "preserve" { 2 } else { 1 };
        for (name, held, _) in declared(t.get(from..).unwrap_or_default()) {
            if t.key(0) == "redim" {
                self.state.places.held.insert(name.key.to_string(), held);
            }
        }
    }
    fn action(&mut self, mut t: &Words) {
        if t.is_empty() {
            return;
        }
        if matches!(t.key(0), "call" | "let") {
            t = &t[1..]
        }
        if t.is_empty() {
            return;
        }
        if matches!(t.key(0), "goto" | "gosub" | "resume") && t.len() < 3 {
            return self.jumps(t);
        }
        // `If x Then 100` jumps to the line with this number.
        if t.len() == 1 && number(t.raw(0)) && self.state.inline {
            self.state.targets.insert(t.key(0).to_owned());
            self.state.unreachable = true;
            self.proc.dynamic_lines.insert(self.number);
            return self.add("flow", format!("goes on at {}", t.raw(0)));
        }
        if matches!(t.key(0), "redim" | "erase") {
            return self.sized(t);
        }
        let is_set = t.key(0) == "set";
        let mut outside = None;
        if is_set {
            t = &t[1..];
            // `Set Module1.sheet = ...` changes a variable of that module.
            if let Some(at) = t.position("=").filter(|&at| at > 1 && t.key(at - 2) == ".") {
                self.state.change(Update::Variable(t.key(at - 1)));
                self.state.change(Update::Variable(t.key(at - 1)));
            }
        }
        if self.state.collect {
            let values = &mut self.state.places.values;
            values.learn(|values, routes| paths::fills(values, t, routes));
        }
        if t.key(0) == "exit" {
            if matches!(t.key(1), "sub" | "function" | "property") {
                self.add("exit", "exits the procedure".into());
                self.state.after_exit = true;
                self.state.unreachable = true;
            } else if matches!(t.key(1), "for" | "do") {
                self.add("flow", "leaves the loop".into());
            }
            return;
        }
        if self.list(t, is_set) {
            return;
        }
        if is_set && t.key(1) == "=" {
            let kind = self.foreign(&t[2..]);
            if let Some(kind @ (Held::Outlook | Held::Mail)) = kind {
                self.state.change(Update::Variable(t.key(0)));
                self.state.foreign.insert(t.key(0).into(), kind);
                return;
            }
            outside = kind;
        }
        if self.mail(t) || self.deeds(t) {
            return;
        }
        if outside.is_some() {
            self.assigned(t, is_set);
            self.state.foreign.insert(t.key(0).into(), Held::Foreign);
            return;
        }
        if self.sheet_add(t) || self.external(t) {
            return;
        }
        if self.assigned(t, is_set) {
            return;
        }
        if !is_set
            && t.key(1) == "."
            && t.key(3) == "="
            && identifier(t.raw(0))
            && identifier(t.raw(2))
        {
            let qualified = format!("{}.{}", t.key(0), t.key(2));
            if self.state.places.qualified.contains(&qualified) {
                let display = format!("{}.{}", t.raw(0), t.raw(2));
                let rhs = &t[4..];
                let hidden = values::private(t.key(2)) || self.state.places.values.secret(t.key(2));
                let (text, uses, known) = if hidden {
                    self.proc.untold.insert(self.number);
                    (
                        format!("sets {display} to a value that is not shown"),
                        vec![],
                        false,
                    )
                } else {
                    let told = self.gains(&display, &t[..3], rhs).filter(|(text, _)| {
                        !(self.state.places.values.private(t.raw(2)) && values::shows(text))
                    });
                    self.covers(told.is_some(), rhs);
                    match told {
                        Some((text, uses)) => (text, uses, true),
                        None => (
                            format!("sets {display} to a value that has no words here"),
                            vec![],
                            false,
                        ),
                    }
                };
                self.tell("set", text, uses);
                if !known {
                    self.proc.untold.insert(self.number);
                }
                return;
            }
        }
        if self.sorting(t) {
            return;
        }
        if let Some((place, n)) = self.state.places.path(t, self.context) {
            let tail = &t[n..];
            if self.format(&place, tail) {
                return;
            }
            if place.facet.is_some() {
                self.dynamic();
                return;
            }
            let prop = if tail.key(0) == "." { tail.key(1) } else { "" };
            let assign = if value_member(prop) { &tail[2..] } else { tail };
            if !place.is_sheet() && !place.workbook && assign.key(0) == "=" {
                let rhs = &assign[1..];
                if prop.starts_with("formula") {
                    let value = self.state.places.values.written(rhs, true);
                    let formula = |t: &Words| {
                        t.key(0) == "string literal" && t.raw(0).starts_with("\"=") && t.len() > 1
                    };
                    // A formula that the code puts together from pieces.
                    if value.is_empty() && formula(rhs) {
                        let told = self.built(Built::Formula, rhs);
                        self.covers(told.is_some(), rhs);
                        if let Some((text, uses)) = told {
                            let verb = format!("writes the formula {text} to");
                            self.placed("write", &verb, &place, "", uses);
                            return;
                        }
                    } else {
                        self.reads(rhs);
                    }
                    if value.is_empty() {
                        self.proc.untold.insert(self.number);
                    }
                    self.place("write", "writes a formula or value to", &place, &value);
                    return;
                }
                // A value that is known here says more than the name of its variable.
                let known = self
                    .state
                    .places
                    .values
                    .shown(rhs)
                    // A later use can make this value a folder. The expression
                    // reader below knows the mask for the exact cell write.
                    .filter(|_| {
                        !rhs.iter().any(|token| {
                            self.state
                                .places
                                .masks
                                .get(&paths::at(token.raw))
                                .is_some_and(|shown| shown.contains(crate::folders::FOLDER))
                        })
                    })
                    .map(|text| (text, vec![]));
                let same = &t[..t.len() - assign.len()];
                let told = match grows(same, rhs) {
                    Some((sign, more)) => self
                        .words(|teller| teller.part(more))
                        .map(|(text, uses)| (sign, text, uses)),
                    None => None,
                };
                let (verb, uses) = if let Some((text, uses)) = known {
                    (Some(format!("writes {text} to")), uses)
                } else if let Some((sign, text, uses)) = told {
                    (
                        Some(match sign {
                            "+" => format!("adds {text} to"),
                            "-" => format!("takes {text} from"),
                            _ => format!("puts {text} behind"),
                        }),
                        uses,
                    )
                } else if let Some((text, uses)) = self.say(rhs) {
                    (Some(format!("writes {text} to")), uses)
                } else {
                    (None, vec![])
                };
                let known = verb.is_some();
                let verb = verb.unwrap_or_else(|| "writes to".into());
                self.placed("write", &verb, &place, "", uses);
                if !known {
                    self.proc.untold.insert(self.number);
                }
                self.covers(known, rhs);
                return;
            }
            if tail.key(0) == "." && tail.len() >= 2 {
                if self.method(&place, prop, &tail[2..]) {
                    return;
                }
                if place.is_sheet()
                    && place.book == Book::This
                    && let Some(sheet) = &place.sheet
                {
                    if let Some(module) = self.context.sheet_modules.get(&sheet.to_lowercase()) {
                        if self.call(&format!("{module}.{}", tail.raw(1)), &tail[2..]) {
                            return;
                        }
                    } else if tail.len() == 2
                        && identifier(tail.raw(1))
                        && self.symbols.lookup(sheet, tail.raw(1)).is_some()
                    {
                        // The code names a sheet method, but there is no visible
                        // owner. Do not invent a link to the similarly named module.
                        self.add("call", format!("calls {} on sheet {sheet}", tail.raw(1)));
                        self.state.forget();
                        self.dynamic();
                        return;
                    }
                }
            }
            if !self.thing(t) {
                self.dynamic();
            }
            return;
        }
        if matches!(
            t.key(0),
            "msgbox" | "inputbox" | "runpython" | "runfrozenpython" | "shell"
        ) {
            self.prompt(t.key(0), arguments(&t[1..]));
            return;
        }
        if t.key(1) == "."
            && identifier(t.raw(0))
            && identifier(t.raw(2))
            && self.call(&format!("{}.{}", t.raw(0), t.raw(2)), &t[3..])
        {
            return;
        }
        if identifier(t.raw(0)) && t.key(1) != "." && self.call(t.raw(0), &t[1..]) {
            return;
        }
        if t.key(1) == "(" && t.key(t.after(1)) == "=" && !matches!(t.key(0), "cells" | "range") {
            let at = t.after(1);
            // An indexed target can be declared in a module that was not read.
            // A space before the parentheses can instead start the arguments
            // of a call. A built-in whose words change the name is not a target.
            let external = self.state.places.holds(t.key(0)).is_none();
            let indexed = || {
                let mut args = t[1..].arguments().0;
                loop {
                    let index = args.first_arg();
                    if index.is_empty() || index.key(1) == ":=" {
                        return false;
                    }
                    if index.len() == args.len() {
                        return true;
                    }
                    args = &args[index.len() + 1..];
                }
            };
            let name = self
                .words(|teller| teller.part(&t[..at]))
                .filter(|(name, _)| {
                    !external
                        || (identifier(t.raw(0))
                            && t[0].indexed
                            && indexed()
                            && name
                                .strip_prefix(t.raw(0))
                                .is_some_and(|s| s.starts_with('(')))
                });
            let told = name.and_then(|(name, mut uses)| {
                let (text, more) = self.gains(&name, &t[..at], &t[at + 1..])?;
                uses.extend(more);
                Some((text, uses))
            });
            self.covers(told.is_some(), &t[at + 1..]);
            self.state.change(Update::Variable(t.key(0)));
            match told {
                Some((text, uses)) => {
                    self.sets(&t[0], text, uses);
                    if external {
                        // Preserve an outward change even when no later step of
                        // this procedure reads the value. The usual suppression
                        // of private literals has already taken place in sets.
                        self.proc.steps.last_mut().unwrap().sets = None;
                    }
                }
                None if self.state.places.holds(t.key(0)).is_some() => {
                    let text = format!("changes {} in a way that has no words here", t.raw(0));
                    self.sets(&t[0], text, vec![]);
                    self.proc.untold.insert(self.number);
                }
                None if !self.state.collect => self.dynamic(),
                None => (),
            }
            return;
        }
        if t.key(0) == "err" && t.key(1) == "." && t.key(2) == "raise" {
            return self.prompt("raise", arguments(&t[3..]));
        }
        if matches!(t.key(0), "debug" | "err") || self.control(t) {
            return;
        }
        if t.key(1) == "." && self.symbols.names.contains(t.key(2)) && t.position("=").is_none() {
            self.state.switch(Book::Unknown)
        }
        if !matches!(t.key(0), "close" | "debug" | "doevents" | "unload") && !self.thing(t) {
            self.dynamic();
        }
    }

    /// `x = ...` and `Set x = ...`.
    fn assigned(&mut self, t: &Words, is_set: bool) -> bool {
        let other = matches!(t.key(0), "selection" | "activecell")
            || self.state.places.aliases.contains_key(t.key(0));
        if t.key(1) != "=" || !identifier(t.raw(0)) || other && !is_set {
            return false;
        }
        let key = t.key(0);
        let rhs = &t[2..];
        if is_set {
            let place = self
                .state
                .places
                .path(rhs, self.context)
                .filter(|(_, n)| *n == rhs.len())
                .map(|(place, _)| place);

            if let Some(p) = place {
                let told = !p.vague;
                let text = format!("sets {} to {}", t.raw(0), p.words());
                let uses = p.uses.clone();
                self.state.bind(key, p);
                self.sets(&t[0], text, uses);
                if !told {
                    self.proc.untold.insert(self.number);
                }
            } else if let Some((text, uses, column)) = self.found(rhs) {
                self.state.change(Update::Variable(key));
                if self.state.places.holds(key).is_none() {
                    self.state.places.held.insert(key.into(), Held::Cells);
                }
                if let Some(place) = column.and_then(|place| place.one_of(t.raw(0))) {
                    self.state.places.aliases.insert(key.into(), place);
                }
                self.proc.dynamic_lines.insert(self.number);
                self.sets(&t[0], format!("sets {} to {text}", t.raw(0)), uses);
            } else if rhs.key(0) == "createobject"
                && rhs.raw(2).eq_ignore_ascii_case("\"ADODB.Connection\"")
                || rhs.key(0) == "new" && rhs.key(1) == "adodb" && rhs.key(3) == "connection"
            {
                self.state.database(key);
            } else if rhs.len() == 4
                && rhs.key(0) == "createobject"
                && rhs.key(1) == "("
                && rhs.key(3) == ")"
                && let Some(prog) = self
                    .state
                    .places
                    .values
                    .text(&rhs[2..3])
                    .filter(|s| public(s) && !s.trim().is_empty())
            {
                self.state.change(Update::Variable(key));
                self.add("object", format!("creates a {prog} object in {}", t.raw(0)));
            } else {
                self.state.change(Update::Variable(key));
                // A variable that holds nothing names no other place.
                if self.state.collect && rhs.len() == 1 && rhs.key(0) == "nothing" {
                    let tally = self.state.tally.entry(key.to_owned()).or_default();
                    tally.changes -= 1;
                }
                let (what, uses) = match rhs.key(0) {
                    "nothing" => ("nothing".to_owned(), vec![]),
                    _ => self.say(rhs).unwrap_or_else(|| {
                        self.dynamic();
                        ("something that has no words here".to_owned(), vec![])
                    }),
                };
                self.sets(&t[0], format!("sets {} to {what}", t.raw(0)), uses);
            }
        } else {
            let result = self.proc.kind == "function" && self.proc.name.eq_ignore_ascii_case(key);
            let told = self.gains(t.raw(0), &t[..1], rhs);
            self.covers(told.is_some(), rhs);
            self.state.assign(&t[0], rhs, self.context);
            // What a function gives whose name speaks of a password can be one.
            let told = told.filter(|(text, _)| {
                !(result && self.state.places.values.private(t.raw(0)) && values::shows(text))
            });
            let known = told.is_some();
            let (text, uses) = told.unwrap_or_else(|| {
                (
                    format!("sets {} to a value that has no words here", t.raw(0)),
                    vec![],
                )
            });
            if result {
                let name = format!(" {}", t.raw(0));
                let text = text.replacen(&name, " the return value", 1);
                self.tell("return", text, uses);
                if !known {
                    self.dynamic();
                }
            } else {
                let boolean = rhs.len() == 1 && matches!(rhs.key(0), "true" | "false");
                self.sets_value(&t[0], text, uses, boolean);
                if !known {
                    self.proc.untold.insert(self.number);
                }
            }
        }
        true
    }

    fn relative_sheet(&self, args: &Words) -> String {
        for (key, index) in [("before", 0), ("after", 1)] {
            let arg = args.arg(key, index);
            if let Some((p, n)) = self.state.places.path(arg, self.context)
                && n == arg.len()
                && p.is_sheet()
            {
                return format!(" {key} {}", p.display());
            }
        }
        String::new()
    }
    fn sheet_add(&mut self, t: &Words) -> bool {
        let (alias, expr) = if t.key(1) == "=" {
            (Some((t.key(0), t.raw(0))), &t[2..])
        } else {
            (None, t)
        };
        let (book, expr) = match (expr.key(0), expr.key(1)) {
            ("thisworkbook", ".") => (Book::This, &expr[2..]),
            ("activeworkbook", ".") => (self.state.places.book.clone(), &expr[2..]),
            _ => (self.state.places.book.clone(), expr),
        };
        if !matches!(expr.key(0), "sheets" | "worksheets")
            || expr.key(1) != "."
            || expr.key(2) != "add"
        {
            return false;
        }
        let (args, rest) = expr[3..].arguments();
        let detail = self.relative_sheet(if expr.key(3) == "(" { args } else { rest });
        let named = rest.key(0) == "." && rest.key(1) == "name" && rest.key(2) == "=";
        let given = if named { &rest[3..] } else { &rest[..0] };
        let sheet = self.state.places.values.text(given);
        let sheet = sheet.filter(|s| named && public(s));
        let (name, uses) = match &sheet {
            Some(sheet) => (format!("sheet {sheet}"), vec![]),
            None => match self.words(|teller| teller.part(given)).filter(|_| named) {
                Some((text, uses)) => (format!("a sheet named {text}"), uses),
                None => ("a sheet".into(), vec![]),
            },
        };
        if named && sheet.is_none() {
            self.covers(name != "a sheet", given);
            self.proc.dynamic_lines.insert(self.number);
        }
        self.tell("add", format!("adds {name}{detail}"), uses);
        let mut place = Place {
            sheet,
            book,
            ..Place::default()
        };
        self.state.select(&place, false);
        if let Some((key, name)) = alias {
            if place.sheet.is_none() {
                place.holder = Some(format!("in {name}"));
                place.uses.push(key.to_owned());
            }
            self.state.bind(key, place)
        }
        true
    }

    /// Other cells become the selection. That changes nothing in them, but later steps can go on
    /// from there.
    fn picks(&mut self, p: &Place, selection: bool) {
        let text = match selection {
            true => format!("selects {}", p.words()),
            false => format!("makes {} the active cell", p.words()),
        };
        let mut uses = p.uses.clone();
        uses.extend(p.somewhere().then(|| ACTIVE.to_owned()));
        if p.vague {
            self.proc.untold.insert(self.number);
        }
        self.state.change(Update::Variable(CELL));
        self.tell("activate", text, uses);
        self.proc.steps.last_mut().unwrap().sets = Some(CELL.to_owned());
    }

    fn method(&mut self, p: &Place, method: &str, rest: &Words) -> bool {
        let args = arguments(rest);
        match method {
            "select" | "activate" => {
                let cells = !p.workbook && !p.is_sheet();
                if cells {
                    self.picks(p, method == "select");
                }
                self.state.select(p, cells && method == "select");
                if p.is_sheet() {
                    self.place("activate", "switches to", p, "");
                }
            }
            "close" if p.workbook => {
                self.place("close", "closes", p, "");
                self.state.shifted(Some(&p.book));
            }
            "name" if p.is_sheet() && rest.key(0) == "=" => {
                let name = self
                    .state
                    .places
                    .values
                    .text(&rest[1..])
                    .filter(|s| public(s));
                let active = p.sheet.is_none()
                    || p.sheet == self.state.places.active && p.book == self.state.places.book;
                if let Some(name) = &name {
                    self.place("rename", "renames", p, &format!(" to {name}"))
                } else if let Some((text, uses)) = self.words(|teller| teller.part(&rest[1..])) {
                    self.covers(true, &rest[1..]);
                    self.proc.dynamic_lines.insert(self.number);
                    self.placed("rename", "renames", p, &format!(" to {text}"), uses)
                } else {
                    self.dynamic()
                }
                self.state.shifted(Some(&p.book));
                if active {
                    self.state.select(
                        &Place {
                            sheet: name,
                            book: p.book.clone(),
                            ..Place::default()
                        },
                        false,
                    )
                }
            }
            "move" | "copy" if p.is_sheet() => {
                self.place(
                    if method == "copy" { "copy" } else { "move" },
                    if method == "copy" { "copies" } else { "moves" },
                    p,
                    &self.relative_sheet(args),
                );
                if method == "move" {
                    self.state.shifted(Some(&p.book))
                }
                if args.is_empty() {
                    self.state.switch(Book::New);
                    self.add("workbook", "creates a new workbook from that sheet".into());
                } else {
                    self.state.switch(Book::Unknown)
                }
            }
            "visible" | "hidden"
                if rest.len() == 2
                    && rest.key(0) == "="
                    && matches!(
                        rest.key(1),
                        "true" | "false" | "xlsheetvisible" | "xlsheethidden" | "xlsheetveryhidden"
                    ) =>
            {
                let shown =
                    (method == "visible") == matches!(rest.key(1), "true" | "xlsheetvisible");
                if shown {
                    self.place("show", "shows", p, "")
                } else {
                    self.place("hide", "hides", p, "")
                }
            }
            "clearcontents" => self.place("clear", "clears the contents of", p, ""),
            "clear" => self.place("clear", "clears", p, ""),
            "clearformats" => self.place("format", "clears formatting from", p, ""),
            "delete" => self.place("delete", "deletes", p, ""),
            "insert" if !p.is_sheet() && !p.workbook => {
                self.place("insert", "inserts cells at", p, "")
            }
            "sort" if rest.key(0) != "." => {
                let told = self.order(args);
                if told.is_none() {
                    self.proc.untold.insert(self.number);
                }
                let (detail, uses) = told.unwrap_or_default();
                self.placed("sort", "sorts", p, &detail, uses)
            }
            "autofilter" => {
                if args.is_empty() {
                    self.place("toggle_filter", "toggles filter arrows for", p, "")
                } else {
                    let (detail, uses) = match self.filter(p, args) {
                        Ok(told) => told,
                        Err(field) => {
                            self.proc.untold.insert(self.number);
                            (field, vec![])
                        }
                    };
                    self.placed("filter", "filters", p, &detail, uses)
                }
            }
            "showalldata" => self.place("filter", "removes filters on", p, ""),
            "copy" | "cut" => {
                // A range copy changes the clipboard, not the active workbook.
                if method == "copy" {
                    self.state.active_edits += 1
                }
                let dest = args.arg("destination", 0);
                self.place(
                    "copy",
                    if method == "copy" { "copies" } else { "cuts" },
                    p,
                    "",
                );
                if !args.is_empty() && !p.is_sheet() {
                    if let Some((to, n)) = self.state.places.path(dest, self.context)
                        && n == dest.len()
                    {
                        self.place("write", "places the result at", &to, "")
                    } else {
                        self.dynamic()
                    }
                }
            }
            "paste" | "pastespecial" => {
                let verb = if method == "pastespecial" {
                    match args.arg("paste", 0).key(0) {
                        "xlpastevalues" => "pastes values into",
                        "xlpasteformulas" => "pastes formulas into",
                        "xlpasteformats" => "pastes formats into",
                        "xlpastevaluesandnumberformats" => "pastes values and number formats into",
                        "xlpasteformulasandnumberformats" => {
                            "pastes formulas and number formats into"
                        }
                        "xlpastecomments" | "xlpastecommentsandthreadednotes" => {
                            "pastes notes into"
                        }
                        _ => "pastes into",
                    }
                } else {
                    "pastes into"
                };
                if p.is_sheet() {
                    let dest = args.arg("destination", 0);
                    let to = if args.is_empty() {
                        self.state
                            .places
                            .selection
                            .clone()
                            .filter(|s| s.sheet == p.sheet && s.book == p.book)
                    } else if method == "paste" {
                        self.state
                            .places
                            .path(dest, self.context)
                            .filter(|(_, n)| *n == dest.len())
                            .map(|(s, _)| s)
                    } else {
                        None
                    };
                    if to.is_none() {
                        self.dynamic()
                    }
                    self.place("paste", verb, to.as_ref().unwrap_or(p), "")
                } else {
                    self.place("paste", verb, p, "")
                }
            }
            "autofill" => {
                let dest = args.arg("destination", 0);
                let to = self
                    .state
                    .places
                    .path(dest, self.context)
                    .filter(|(_, n)| *n == dest.len())
                    .map(|(s, _)| s);
                match to {
                    Some(to) => self.place("write", "fills", &to, &format!(" from {}", p.words())),
                    None => {
                        self.dynamic();
                        self.place("write", "fills from", p, "")
                    }
                }
            }
            "calculate" => self.place("calculate", "recalculates", p, ""),
            "protect" => self.place("protect", "protects", p, ""),
            "unprotect" => self.place("unprotect", "removes protection from", p, ""),
            "printout" => self.place("print", "prints", p, ""),
            "printpreview" => self.place("preview", "previews printing", p, ""),
            "refresh" | "refreshall" | "refreshtable" => self.place("refresh", "refreshes", p, ""),
            "save" => self.place("save", "saves", p, ""),
            "saveas" | "savecopyas" | "exportasfixedformat" => {
                let dest = args.arg("filename", usize::from(method == "exportasfixedformat"));
                let verb = if method == "exportasfixedformat" {
                    "exports"
                } else {
                    "saves"
                };
                let format_arg = if method == "exportasfixedformat" {
                    args.arg("type", 0)
                } else {
                    args.arg("fileformat", 1)
                };
                let fmt = match format_arg.key(0) {
                    "xlcsv" | "xlcsvutf8" | "xlcsvwindows" | "xlcsvmsdos" | "xlcsvmac" => " as CSV",
                    "xltypepdf" | "0" if method == "exportasfixedformat" => " as PDF",
                    "xltypexps" => " as XPS",
                    "xlopenxmlworkbook" | "xlworkbookdefault" => " as XLSX",
                    "xlopenxmlworkbookmacroenabled" => " as XLSM",
                    "xlexcel8" | "xlnormal" => " as XLS",
                    "xltextwindows" | "xlunicodetext" | "xltextmsdos" => " as text",
                    _ => "",
                };
                let (detail, uses) = match self.state.places.path_text(dest) {
                    Some(s) => {
                        let file = folders::path(&s, Last::File);
                        (format!(" to {file}{fmt}"), vec![])
                    }
                    None => {
                        let told = self.built(Built::File, dest);
                        self.covers(told.is_some(), dest);
                        match told {
                            Some((text, uses)) => {
                                self.proc.dynamic_lines.insert(self.number);
                                (format!(" to {text}{fmt}"), uses)
                            }
                            None => {
                                self.dynamic();
                                (fmt.to_owned(), vec![])
                            }
                        }
                    }
                };
                self.placed("output", verb, p, &detail, uses)
            }
            "outline" if rest.key(1) == "showlevels" => {
                let n = self
                    .state
                    .places
                    .values
                    .number(rest[2..].arg("rowlevels", 0));
                let detail = n.map(|n| format!(" to row level {n}")).unwrap_or_default();
                self.place("outline", "changes the outline of", p, &detail)
            }
            _ => return false,
        }
        true
    }

    fn caption(&self, t: &Words) -> Option<String> {
        let at = t.iter().position(|v| v.key == "controls")?;
        if t.key(at + 1) != "(" {
            return None;
        }
        self.state
            .places
            .values
            .text(t[at + 1..].arguments().0)
            .filter(|s| public(s))
    }

    fn binding(&mut self, t: &Words) -> bool {
        let values = &self.state.places.values;
        let (trigger, target) = if let Some(at) = t.position("onaction")
            && at > 0
            && t.key(at - 1) == "."
            && t.key(at + 1) == "="
        {
            let label = self
                .caption(t)
                .or_else(|| self.state.menu.last().cloned().flatten());
            let Some(label) = label else { return false };
            (format!("menu control “{label}”"), values.text(&t[at + 2..]))
        } else if t.key(0) == "application" && t.key(1) == "." && t.key(2) == "onkey" {
            let args = arguments(&t[3..]);
            let Some(key) = values.text(args.arg("key", 0)).filter(|s| public(s)) else {
                return false;
            };
            (
                format!("shortcut {key}"),
                values.text(args.arg("procedure", 1)),
            )
        } else {
            return false;
        };
        let Some(name) = target.filter(|s| public(s)) else {
            return false;
        };
        let Some(index) = self.symbols.lookup("", &name) else {
            return false;
        };
        self.add("bind", format!("assigns {trigger} to {name}"));
        self.proc.steps.last_mut().unwrap().binding = Some((index, trigger));
        true
    }

    fn external(&mut self, t: &Words) -> bool {
        if t.key(1) == "." && t.key(2) == "show" && self.context.forms.contains(t.key(0)) {
            let label = match self.context.form_titles.get(t.key(0)) {
                Some(title) if !title.eq_ignore_ascii_case(t.raw(0)) => {
                    format!("“{title}” ({})", t.raw(0))
                }
                _ => t.raw(0).to_owned(),
            };
            self.add("form", format!("opens form {label}"));
            self.state.forget();
            return true;
        }
        if self.binding(t) {
            return true;
        }
        let values = &self.state.places.values;
        let app = if t.key(0) == "application" && t.key(1) == "." {
            &t[2..]
        } else {
            t
        };
        if app.len() == 1
            && matches!(
                app.key(0),
                "calculate" | "calculatefull" | "calculatefullrebuild"
            )
        {
            self.add("calculate", "recalculates open workbooks".into());
            return true;
        }
        if t.key(0) == "application" && t.key(1) == "." && t.key(2) == "quit" {
            self.add("quit", "closes Excel".into());
            return true;
        }
        if app.key(0) == "addins" && app.key(1) == "(" {
            let (inner, rest) = app[1..].arguments();
            if rest.key(0) == "."
                && rest.key(1) == "installed"
                && rest.key(2) == "="
                && matches!(rest.key(3), "true" | "false")
                && let Some(name) = values
                    .text(inner)
                    .filter(|s| public(s) && !s.trim().is_empty())
            {
                let verb = if rest.key(3) == "true" {
                    "enables"
                } else {
                    "disables"
                };
                self.add("setting", format!("{verb} add-in “{name}”"));
                return true;
            }
        }
        if app.key(0) == "workbooks" && app.key(1) == "." && app.key(2) == "add" {
            self.state.switch(Book::New);
            self.add("workbook", "creates a new workbook".into());
            return true;
        }
        if app.key(0) == "workbooks"
            && app.key(1) == "."
            && matches!(app.key(2), "open" | "opentext")
        {
            let name = arguments(&app[3..]).arg("filename", 0);
            let file = self.state.places.path_text(name);
            let book = file.clone().map_or(Book::Unknown, Book::Opened);
            self.file("open", "opens", file, name);
            self.state.switch(book);
            return true;
        }
        if t.key(0) == "open"
            && let Some(at) = t.position("for")
            && at > 1
        {
            let file = self.state.places.path_text(&t[1..at]);
            let (action, verb) = match t.key(at + 1) {
                "output" => ("output", "opens for writing"),
                "append" => ("output", "opens for appending"),
                "input" => ("open", "opens for reading"),
                _ => ("open", "opens"),
            };
            self.file(action, verb, file, &t[1..at]);
            return true;
        }
        // A guarded CreateObject may not dominate Open. An explicit connection
        // string with a driver and a database file still identifies the operation.
        if t.key(1) == "."
            && t.key(2) == "open"
            && let Some(text) =
                values.expression(arguments(&t[3..]).arg("connectionstring", 0), true)
            && text
                .split(';')
                .any(|s| s.trim().to_ascii_lowercase().starts_with("driver="))
            && let Some(file) = values::database_file(&text)
        {
            let file = folders::path(file, Last::File);
            self.add("database", format!("opens database file {file}"));
            return true;
        }
        if t.key(1) == "." && self.state.databases.contains(t.key(0)) {
            match t.key(2) {
                "open" => {
                    let expr = arguments(&t[3..]).arg("connectionstring", 0);
                    let text = values.expression(expr, true);
                    let file = text.as_deref().and_then(values::database_file);
                    if let Some(file) = file {
                        let file = folders::path(file, Last::File);
                        self.add("database", format!("opens database file {file}"))
                    } else {
                        self.dynamic();
                        self.add("database", "opens a database connection".into())
                    }
                    return true;
                }
                "execute" => {
                    self.add("database", "executes a database command".into());
                    return true;
                }
                "close" => {
                    self.add("database", "closes a database connection".into());
                    return true;
                }
                _ => (),
            }
        }
        // What only moves the picture on the screen or ends a copy changes nothing in the workbook.
        if t.key(0) == "activewindow"
            && t.key(1) == "."
            && matches!(
                t.key(2),
                "scrollrow" | "scrollcolumn" | "smallscroll" | "largescroll" | "zoom"
            )
            || t.key(0) == "application"
                && t.key(1) == "."
                && matches!(t.key(2), "cutcopymode" | "statusbar" | "cursor")
            || t.key(0) == "doevents"
        {
            return true;
        }
        // `Controls("Print").Enabled = False` of a menu or toolbar.
        if let Some(at) = t.len().checked_sub(4)
            && t.key(at) == "."
            && matches!(t.key(at + 1), "enabled" | "visible")
            && t.key(at + 2) == "="
            && matches!(t.key(at + 3), "true" | "false")
            && let Some(label) = self.caption(&t[..at])
        {
            let verb = match (t.key(at + 1), t.key(at + 3)) {
                ("enabled", "true") => "enables",
                ("enabled", _) => "disables",
                (_, "true") => "shows",
                _ => "hides",
            };
            self.add(
                "menu",
                format!("{verb} the control “{label}” of a menu or toolbar"),
            );
            return true;
        }
        if t.key(0) == "application" && t.key(1) == "." && t.key(3) == "=" {
            let key = t.key(2);
            let value = t.key(4);
            let setting = match (key, value) {
                ("calculation", "xlcalculationmanual") => "sets calculation to manual",
                ("enableevents", "false") => "disables events",
                ("displayalerts", "false") => "disables alerts",
                ("screenupdating", "false") => "disables screen updates",
                ("calculation", "xlcalculationautomatic")
                | ("displayalerts" | "enableevents" | "screenupdating", "true") => {
                    if !self.state.conditional()
                        && let Some(index) = self.state.settings.remove(key)
                    {
                        self.proc.steps[index].action = "restored"
                    }
                    return true;
                }
                // A value that the macro kept before it changed the setting.
                ("calculation" | "displayalerts" | "enableevents" | "screenupdating", _)
                    if t.len() == 5 && self.state.places.holds(value).is_some() =>
                {
                    return true;
                }
                _ => return false,
            };
            self.state
                .settings
                .insert(key.into(), self.proc.steps.len());
            self.add("setting", setting.into());
            return true;
        }
        if app.key(0) == "run" {
            let name = values
                .text(arguments(&app[1..]).arg("macro", 0))
                .filter(|s| public(s));
            if !name.is_some_and(|s| self.call(&s, &app[1..])) {
                self.dynamic();
                self.state.forget()
            }
            return true;
        }
        if t.key(1) == "=" {
            let rhs = &t[2..];
            let rhs = if rhs.key(0) == "application" && rhs.key(1) == "." {
                &rhs[2..]
            } else {
                rhs
            };
            if rhs.key(0) == "workbooks" && rhs.key(1) == "." && rhs.key(2) == "add" {
                self.state.switch(Book::New);
                self.state.bind(
                    t.key(0),
                    Place {
                        book: Book::New,
                        workbook: true,
                        ..Place::default()
                    },
                );
                self.add("workbook", "creates a new workbook".into());
                return true;
            }
            if rhs.key(0) == "commandbars" && rhs.key(1) == "." && rhs.key(2) == "add" {
                let title = values
                    .text(arguments(&rhs[3..]).arg("name", 0))
                    .filter(|s| public(s));
                self.add(
                    "toolbar",
                    title.map_or_else(
                        || "adds a toolbar".into(),
                        |s| format!("adds toolbar “{s}”"),
                    ),
                );
                return true;
            }
            if rhs.key(0) == "workbooks" && rhs.key(1) == "." && rhs.key(2) == "open" {
                let (args, tail) = rhs[3..].arguments();
                let name = args.arg("filename", 0);
                let file = self.state.places.path_text(name);
                let book = file.clone().map_or(Book::Unknown, Book::Opened);
                self.file("open", "opens", file, name);
                self.state.switch(book.clone());
                if !tail.is_empty() {
                    self.state.change(Update::Variable(t.key(0)));
                    self.dynamic();
                    return true;
                }
                self.state.bind(
                    t.key(0),
                    Place {
                        book,
                        workbook: true,
                        ..Place::default()
                    },
                );
                return true;
            }
        }
        if t.key(0) == "."
            && t.key(1) == "caption"
            && t.key(2) == "="
            && let Some(caption) = values
                .text(&t[3..])
                .filter(|v| !v.trim().is_empty() && public(v))
        {
            if let Some(current) = self.state.menu.last_mut() {
                *current = Some(caption.clone());
            }
            self.add("menu", format!("sets the caption to “{caption}”"));
            return true;
        }
        false
    }
    /// A step about a file, whose name nothing here may give as a whole.
    fn file(&mut self, action: &'static str, verb: &str, path: Option<String>, name: &Words) {
        if let Some(path) = path {
            let file = folders::path(&path, Last::File);
            return self.add(action, format!("{verb} file {file}"));
        }
        let told = self.built(Built::File, name);
        self.covers(told.is_some(), name);
        if let Some((text, uses)) = told {
            self.proc.dynamic_lines.insert(self.number);
            self.tell(action, format!("{verb} the file {text}"), uses)
        } else {
            self.dynamic();
            self.add(action, format!("{verb} a file"))
        }
    }
}

fn arguments<'a>(t: &'a Words) -> &'a Words<'a> {
    if t.key(0) == "(" && t.after(0) == t.len() {
        t.arguments().0
    } else {
        t
    }
}
