//! Two linear passes. Collect declarations before resolving any calls.
//! Interpret straight-line facts only. Never follow a jump or execute a call.
use super::{
    lex::{self, Syntax, Words, identifier},
    places::{Book, Context, Place, Places},
    project::Module,
    values::{self, public},
};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap, HashSet};

// A small macro can mention a long constant or a large helper many times.
// Bound both the number of records and their combined text before serializing.
const PROCEDURES: usize = 4096;
const RECORDS: usize = 32768;
const DEPTH: usize = 64;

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
}

#[derive(Serialize)]
pub(super) struct Step {
    pub line: usize,
    pub action: &'static str,
    pub text: String,
    pub condition: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<usize>,
    #[serde(skip)]
    pub binding: Option<(usize, String)>,
}

impl Procedure {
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
pub(super) struct Symbols(
    HashMap<String, Option<usize>>,
    pub bool,
    Vec<bool>,
    HashSet<String>,
);
impl Symbols {
    fn insert(&mut self, name: String, index: usize) {
        self.0
            .entry(name)
            .and_modify(|n| *n = None)
            .or_insert(Some(index));
    }
    pub fn lookup(&self, module: &str, name: &str) -> Option<usize> {
        let key = name.to_lowercase();
        if !module.is_empty()
            && !key.contains('.')
            && let Some(idx) = self.0.get(&format!("{}.{key}", module.to_lowercase()))
        {
            return *idx;
        }
        self.0.get(&key).copied().flatten()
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

/// Effects are recorded by the same operations that update the state.
#[derive(Default)]
struct Effects {
    names: HashSet<String>,
    calls: HashSet<usize>,
    globals: bool,
    active: bool,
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

pub(super) fn procedures(
    modules: &[Module],
    context: &Context,
    limit: usize,
) -> Option<(Vec<Procedure>, Symbols)> {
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
                if !matches!(t.key(0), "sub" | "function" | "property") {
                    header = false;
                    continue;
                }
                header = true;
                let i = if t.key(0) == "property" { 2 } else { 1 };
                let name = t.raw(i);
                if !identifier(name) {
                    symbols.1 = true;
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
                symbols.3.insert(proc.name.to_lowercase());
                symbols.insert(proc.id().to_lowercase(), entries.len());
                if module.standard && !private {
                    symbols.insert(t.key(i).into(), entries.len());
                }
                entries.push(proc);
            }
            Some(())
        });
        if all.is_none() {
            symbols.1 = true;
            break;
        }
    }
    trace(modules, context, &mut entries, &mut symbols, room, true);
    symbols.2 = changed_by(&entries);
    for p in &mut entries {
        p.steps = vec![];
        p.references = vec![];
        p.calls.clear();
        p.dynamic_lines.clear();
        p.triggers.clear();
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
    let mut iter = entries.iter_mut().peekable();
    for module in modules {
        let mut state = State::default();
        let mut current: Option<&mut Procedure> = None;
        let mut conditional = 0usize;
        let complete = lex::lines(&module.code, |start, end, tokens| {
            state.inline = false;
            if tokens.is_empty() {
                if let Some(p) = current.as_deref_mut() {
                    p.stopped_at.get_or_insert(start);
                }
                symbols.1 = true;
            }
            for (part, t) in tokens.split(|v| v.key == ":").enumerate() {
                if t.is_empty() {
                    continue;
                }
                if t.key(0) == "#" {
                    match t.key(1) {
                        "if" => conditional += 1,
                        "end" | "endif" => conditional = conditional.saturating_sub(1),
                        _ => (),
                    }
                    state.join();
                    state.unreachable = false;
                    continue;
                }
                let (words, _) = declaration(t);
                if matches!(words.key(0), "sub" | "function" | "property") {
                    if conditional > 0 && iter.peek().is_some_and(|p| p.start_line > start) {
                        continue;
                    }
                    if let Some(p) = current.take() {
                        state.finish(p);
                        if conditional == 0 {
                            p.incomplete = true;
                            symbols.1 = true;
                        }
                    }
                    let i = if words.key(0) == "property" { 2 } else { 1 };
                    if !identifier(words.raw(i)) {
                        continue;
                    }
                    let constants = std::mem::take(&mut state.places.values.constants);
                    effects_size = effects_size.max(state.mutations_size);
                    state = State {
                        collect,
                        mutations_size: effects_size,
                        ..State::default()
                    };
                    state.places.values.constants = constants;
                    state.places.owner = context.owners.get(&module.name.to_lowercase()).cloned();
                    current = Some(iter.next()?);
                    state.compiled = conditional > 0;
                    continue;
                }
                let Some(proc) = current.as_deref_mut() else {
                    if words.key(0) == "const" && conditional == 0 {
                        state.constant(words, true)
                    }
                    if state.places.values.constants.len() > PROCEDURES {
                        return None;
                    }
                    continue;
                };
                proc.end_line = end;
                if words.key(0) == "end" && words.key(1) == proc.kind {
                    state.finish(proc);
                    current = None;
                    continue;
                }
                if proc.stopped_at.is_some() {
                    continue;
                }
                state.compiled = conditional > 0;
                if part == 0
                    && t.len() == 1
                    && tokens.key(1) == ":"
                    && identifier(t.raw(0))
                    && !matches!(t.key(0), "next" | "else" | "do" | "loop" | "wend" | "end")
                {
                    state.forget();
                    state.jump = true;
                    state.unreachable = false;
                    continue;
                }
                if state.unreachable {
                    if !matches!(
                        t.key(0),
                        "else" | "elseif" | "end" | "case" | "loop" | "next" | "wend"
                    ) {
                        continue;
                    }
                    state.unreachable = false;
                }
                if loop_start(t) {
                    if state.open.len() >= DEPTH {
                        proc.stopped_at = Some(start);
                        symbols.1 = true;
                        continue;
                    }
                    let id = (start, part);
                    if collect {
                        if state.mutations_size < super::MAX_PART {
                            state.mutations.entry(id).or_default();
                            state.mutations_size += std::mem::size_of::<Effects>() + 64;
                        }
                    } else if let Some(effect) = proc.mutations.remove(&id) {
                        state.apply(effect, &symbols.2);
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
                let dynamic = line.proc.dynamic_lines.len();
                let refs = line.proc.references.len();
                let valid = line
                    .statement(t, part == 0 && t.len() < tokens.len())
                    .is_some();
                line.uncertain(t, previous);
                let added = &line.proc.steps[before..];
                let cost = added.iter().map(|s| s.text.len() + 128).sum::<usize>();
                let used = added.len() + line.proc.dynamic_lines.len() - dynamic;
                if !valid
                    || cost > room
                    || used > records
                    || state.places.aliases.len()
                        + state.places.values.local.len()
                        + state.local.len()
                        > PROCEDURES
                {
                    proc.steps.truncate(before);
                    proc.references.truncate(refs);
                    proc.stopped_at = Some(start);
                    symbols.1 = true;
                    if used > records || cost > room {
                        return None;
                    }
                } else {
                    records -= used;
                    room -= cost;
                }
            }
            if state.inline {
                state.join();
                state.unreachable = false;
            }
            Some(())
        });
        effects_size = effects_size.max(state.mutations_size);
        if let Some(p) = current {
            state.finish(p);
            p.incomplete = true;
            symbols.1 = true;
        }
        if complete.is_none() {
            symbols.1 = true;
            for p in iter.by_ref() {
                p.stopped_at = Some(p.start_line);
            }
            break;
        }
    }
}

#[derive(Default)]
struct State {
    places: Places,
    inline: bool,
    compiled: bool,
    unreachable: bool,
    branches: usize,
    collect: bool,
    changes_active: bool,
    open: Vec<(usize, usize)>,
    mutations: HashMap<(usize, usize), Effects>,
    mutations_size: usize,
    active_edits: usize,
    changed: HashSet<String>,
    selection_changed: bool,
    after_exit: bool,
    jump: bool,
    settings: HashMap<String, usize>,
    databases: HashSet<String>,
    outlook: HashSet<String>,
    mail: HashSet<String>,
    local: HashSet<String>,
    menu: Vec<Option<String>>,
}

enum Update<'a> {
    Variable(&'a str),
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
                if self.conditional() {
                    self.changed.insert(key.to_string());
                }
                self.places.append_rows.remove(key);
                self.places.aliases.remove(key);
                self.places.values.local.remove(key);
                self.databases.remove(key);
                self.outlook.remove(key);
                self.mail.remove(key);
            }
            Update::Globals => {
                self.places
                    .append_rows
                    .retain(|k, _| self.local.contains(k));
                self.places.aliases.retain(|k, _| self.local.contains(k));
                self.places
                    .values
                    .local
                    .retain(|k, _| self.local.contains(k));
                self.mail.retain(|k| self.local.contains(k));
                self.outlook.retain(|k| self.local.contains(k));
                self.databases.retain(|k| self.local.contains(k));
            }
            Update::All | Update::Active => {
                if matches!(what, Update::All) {
                    self.places.append_rows.clear();
                    self.places.aliases.clear();
                    self.places.values.local.clear();
                    self.databases.clear();
                    self.mail.clear();
                    self.outlook.clear();
                }
                self.active_edits += 1;
                self.changes_active = true;
                self.selection_changed |= self.conditional();
                self.places.switch(Book::Unknown);
            }
            Update::Call(_) => (),
        }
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
        }
        for name in &e.names {
            self.change(Update::Variable(name))
        }
    }
    fn bind(&mut self, key: &str, place: Place) {
        self.change(Update::Variable(key));
        self.places.aliases.insert(key.to_owned(), place);
    }
    fn assign(&mut self, key: &str, args: &Words) {
        let append = self.places.append_source(args);
        self.change(Update::Variable(key));
        if let Some(place) = append {
            self.places.append_rows.insert(key.into(), place);
        }
        self.places.values.assignment(key, args, false);
    }
    fn switch(&mut self, book: Book) {
        self.change(Update::Active);
        self.places.book = book;
    }
    fn select(&mut self, p: &Place, selection: bool) {
        self.switch(p.book.clone());
        self.places.active = p.sheet.clone();
        self.places.each = p.each;
        if selection {
            self.places.selection = Some(p.clone())
        }
    }
    fn shifted(&mut self, closed: Option<&Book>) {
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
            self.change(Update::Variable(&k))
        }
        for place in &mut self.places.with {
            if place.as_ref().is_some_and(invalid) {
                *place = None
            }
        }
        self.switch(Book::Unknown);
    }
    fn database(&mut self, key: &str) {
        self.change(Update::Variable(key));
        self.databases.insert(key.to_owned());
    }
    fn conditional(&self) -> bool {
        self.branches > 0 || !self.open.is_empty() || self.inline || self.compiled
    }
    fn condition(&self) -> &'static str {
        match (
            self.inline || self.compiled || self.branches > 0 || self.jump || self.after_exit,
            !self.open.is_empty(),
        ) {
            (true, true) => "if the condition holds during the loop",
            (true, false) => "if this branch is taken",
            (false, true) => "for each iteration",
            _ => "",
        }
    }
    fn join(&mut self) {
        let keys = std::mem::take(&mut self.changed);
        for key in keys {
            self.places.append_rows.remove(&key);
            self.places.aliases.remove(&key);
            self.places.values.local.remove(&key);
            self.databases.remove(&key);
            self.mail.remove(&key);
            self.outlook.remove(&key);
        }
        if std::mem::take(&mut self.selection_changed) {
            self.places.switch(Book::Unknown)
        }
    }
    fn constant(&mut self, t: &Words, global: bool) {
        if let Some(at) = t.position("=")
            && identifier(t.raw(1))
        {
            if global {
                self.places.values.assignment(t.key(1), &t[at + 1..], true)
            } else {
                self.assign(t.key(1), &t[at + 1..])
            }
        }
    }
    fn finish(&mut self, proc: &mut Procedure) {
        proc.changes_active = self.changes_active;
        proc.mutations = std::mem::take(&mut self.mutations);
        proc.steps.retain(|s| s.action != "restored");
        proc.unresolved = proc.dynamic_lines.len();
    }
    // A call may change the active sheet, module state and any ByRef argument.
    // Locally declared variables not passed to it remain private to this procedure.
    fn called(&mut self, index: usize, args: &Words, symbols: &Symbols) {
        self.change(Update::Call(index));
        if !self.collect && symbols.2[index] {
            self.change(Update::Active)
        }
        self.change(Update::Globals);
        for t in args {
            if identifier(t.raw) {
                self.change(Update::Variable(t.key.as_ref()))
            }
        }
    }
    fn forget(&mut self) {
        self.change(Update::All)
    }
}

struct Line<'a> {
    state: &'a mut State,
    proc: &'a mut Procedure,
    context: &'a Context,
    symbols: &'a Symbols,
    number: usize,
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
        let mut count = 0;
        let mut shift = false;
        for (i, token) in t.iter().enumerate() {
            if i > 0 && t.key(i - 1) != "." && !matches!(token.key.as_ref(), "goto" | "gosub") {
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
                "select" | "activate" | "goto" | "gosub" | "open" | "opentext" | "add" | "copy"
                | "move" | "close" | "show" | "run" | "activatenext" | "activateprevious"
                | "followhyperlink" | "unhide" => count += 1,
                _ => (),
            }
        }
        if shift {
            self.state.shifted(None)
        } else if count > self.state.active_edits - previous {
            self.state.switch(Book::Unknown)
        }
    }
    fn dynamic(&mut self) {
        self.proc.dynamic_lines.insert(self.number);
    }
    fn add(&mut self, action: &'static str, text: String) {
        self.proc.steps.push(Step {
            line: self.number,
            action,
            text,
            condition: self.state.condition(),
            target: None,
            binding: None,
        });
    }
    fn place(&mut self, action: &'static str, verb: &str, p: &Place, detail: &str) {
        self.add(action, format!("{verb} {}{detail}", p.display()));
        if p.book == Book::This
            && let Some(address) = p
                .address
                .as_deref()
                .or_else(|| p.label.as_deref()?.strip_prefix("named range "))
        {
            self.proc.references.push(
                json!({"line":self.number,"sheet":p.sheet,"address":address,"access":action}),
            );
        }
        if p.dynamic || p.book == Book::Unknown {
            self.dynamic()
        }
    }
    fn call(&mut self, name: &str, args: &Words) -> bool {
        let Some(index) = self.symbols.lookup(&self.proc.module, name) else {
            return false;
        };
        self.proc.calls.insert(name.to_owned());
        self.add("call", format!("calls {name}"));
        self.proc.steps.last_mut().unwrap().target = Some(index);
        self.state.called(index, args, self.symbols);
        true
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
        let value = self.state.places.values.text(args.arg("prompt", 0));
        if matches!(kind, "runpython" | "runfrozenpython" | "shell") {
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
        let (action, verb) = if kind == "inputbox" {
            ("input", "asks for input")
        } else {
            ("message", "shows a message")
        };
        let text = if let Some(s) = value.filter(|s| public(s)) {
            format!("{verb} “{s}”")
        } else {
            self.dynamic();
            verb.to_string()
        };
        self.add(action, text);
    }

    fn statement(&mut self, t: &Words, colon: bool) -> Option<()> {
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
            ("dim", _) if identifier(t.raw(1)) => {
                self.state.local.insert(t.key(1).into());
                return Some(());
            }
            ("static" | "redim" | "option", _) => return Some(()),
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
                let value = if t.key(1) == "workbooks" && t.key(2) == "." && t.key(3) == "open" {
                    let file = self
                        .state
                        .places
                        .values
                        .path(arguments(&t[4..]).arg("filename", 0));
                    let book = file.clone().map_or(Book::Unknown, Book::Opened);
                    self.file("open", "opens", file);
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
                if value.is_none() {
                    self.dynamic()
                }
                self.state.menu.push(self.caption(&t[1..]));
                self.state.places.with.push(value);
            }
            ("end", "with") => {
                self.state.places.with.pop()?;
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
                self.reads(&t[1..at]);
                if at + 1 < t.len() {
                    self.state.inline = true;
                    self.inline(&t[at + 1..]);
                } else if colon {
                    self.state.inline = true;
                } else if t.key(0) == "if" {
                    self.state.branches += 1;
                }
            }
            ("else", _) => {
                self.state.join();
                self.inline(&t[1..]);
            }
            ("select", "case") => {
                self.reads(&t[2..]);
                self.state.branches += 1;
            }
            ("case", _) => {
                self.state.join();
                self.reads(&t[1..]);
            }
            ("end", "if" | "select") => {
                self.state.join();
                self.state.branches = self.state.branches.saturating_sub(1);
            }
            ("for" | "do" | "while", _) => {
                self.reads(&t[1..]);
                if t.key(0) == "for" {
                    let var = t.key(if t.key(1) == "each" { 2 } else { 1 });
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
                        self.state.change(Update::Variable(var))
                    }
                }
            }
            ("next" | "loop" | "wend", _) => {
                self.state.join();
                self.state
                    .open
                    .truncate(self.state.open.len().saturating_sub(ends(t)));
            }
            ("on", "error") => (),
            ("goto" | "gosub" | "resume", _) => {
                self.state.jump = true;
                self.state.forget();
                self.dynamic()
            }
            _ => self.inline(t),
        }
        Some(())
    }

    fn inline(&mut self, t: &Words) {
        if let Some(at) = t.position("else") {
            self.action(&t[..at]);
            self.state.join();
            self.state.unreachable = false;
            self.action(&t[at + 1..]);
        } else {
            self.action(t)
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
        let is_set = t.key(0) == "set";
        if is_set {
            t = &t[1..]
        }
        if t.key(0) == "exit" {
            if matches!(t.key(1), "sub" | "function" | "property") {
                self.add("exit", "exits the procedure".into());
                self.state.after_exit = true;
                self.state.unreachable = true;
            }
            return;
        }
        if is_set && t.key(1) == "=" {
            let rhs = &t[2..];
            if rhs.len() == 4
                && rhs.key(0) == "createobject"
                && rhs.raw(2).eq_ignore_ascii_case("\"Outlook.Application\"")
            {
                self.state.change(Update::Variable(t.key(0)));
                self.state.outlook.insert(t.key(0).into());
                return;
            }
            if rhs.len() == 6
                && self.state.outlook.contains(rhs.key(0))
                && rhs.key(1) == "."
                && rhs.key(2) == "createitem"
                && matches!(rhs.key(4), "0" | "olmailitem")
            {
                self.state.change(Update::Variable(t.key(0)));
                self.state.mail.insert(t.key(0).into());
                return;
            }
        }
        if self.state.mail.contains(t.key(0))
            && t.key(1) == "."
            && matches!(t.key(2), "send" | "display")
        {
            self.add(
                "email",
                if t.key(2) == "send" {
                    "sends an email through Outlook"
                } else {
                    "displays an email through Outlook"
                }
                .into(),
            );
            return;
        }
        if self.sheet_add(t) || self.external(t) {
            return;
        }
        if t.key(1) == "="
            && identifier(t.raw(0))
            && (is_set
                || !matches!(t.key(0), "selection" | "activecell")
                    && !self.state.places.aliases.contains_key(t.key(0)))
        {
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
                    self.state.bind(key, p);
                } else if rhs.key(0) == "createobject"
                    && rhs.raw(2).eq_ignore_ascii_case("\"ADODB.Connection\"")
                    || rhs.key(0) == "new" && rhs.key(1) == "adodb" && rhs.key(3) == "connection"
                {
                    self.state.database(key);
                } else {
                    self.state.change(Update::Variable(key));
                    if rhs.key(0) != "nothing" {
                        self.dynamic()
                    }
                }
            } else {
                self.reads(rhs);
                self.state.assign(key, rhs);
                if self.proc.kind == "function" && self.proc.name.eq_ignore_ascii_case(key) {
                    if let Some(n) = self.state.places.values.number(rhs) {
                        self.add("return", format!("sets the return value to {n}"));
                    } else {
                        self.dynamic();
                    }
                }
            }
            return;
        }
        if let Some((place, n)) = self.state.places.path(t, self.context) {
            let tail = &t[n..];
            let prop = if tail.key(0) == "." { tail.key(1) } else { "" };
            let assign = if value_member(prop) { &tail[2..] } else { tail };
            if !place.is_sheet() && !place.workbook && assign.key(0) == "=" {
                let rhs = &assign[1..];
                let value = self
                    .state
                    .places
                    .values
                    .written(rhs, prop.starts_with("formula"));
                self.place(
                    "write",
                    if prop.starts_with("formula") {
                        "writes a formula or value to"
                    } else {
                        "writes to"
                    },
                    &place,
                    &value,
                );
                self.reads(rhs);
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
                    }
                }
            }
            self.dynamic();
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
            self.reads(&t[t.after(1) + 1..]);
            return;
        }
        if matches!(t.key(0), "debug" | "err") {
            return;
        }
        if t.key(1) == "." && self.symbols.3.contains(t.key(2)) && t.position("=").is_none() {
            self.state.switch(Book::Unknown)
        }
        if !matches!(t.key(0), "close" | "debug" | "doevents" | "unload") {
            self.dynamic();
        }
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
            (Some(t.key(0)), &t[2..])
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
        let sheet = if rest.key(0) == "." && rest.key(1) == "name" && rest.key(2) == "=" {
            self.state
                .places
                .values
                .text(&rest[3..])
                .filter(|s| public(s))
        } else {
            None
        };
        let name = sheet
            .as_ref()
            .map_or_else(|| "a sheet".into(), |s| format!("sheet {s}"));
        self.add("add", format!("adds {name}{detail}"));
        let place = Place {
            sheet,
            book,
            ..Place::default()
        };
        self.state.select(&place, false);
        if let Some(key) = alias {
            self.state.bind(key, place)
        }
        true
    }

    fn method(&mut self, p: &Place, method: &str, rest: &Words) -> bool {
        let args = arguments(rest);
        match method {
            "select" | "activate" => {
                self.state
                    .select(p, !p.workbook && !p.is_sheet() && method == "select");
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
            "sort" => self.place("sort", "sorts", p, ""),
            "autofilter" => {
                let field = args.arg("field", 0);
                let mut detail = String::new();
                if let Some(n) = self.state.places.values.number(field) {
                    detail = format!(" by field {n}");
                    let key = args.arg("criteria1", 1);
                    if key.len() == 1
                        && let Some(criteria) = self.state.places.aliases.get(key.key(0))
                    {
                        detail.push_str(&format!(" using {}", criteria.display()));
                    } else if let Some(value) =
                        self.state.places.values.text(key).filter(|s| public(s))
                    {
                        detail.push_str(&format!(" for “{value}”"));
                    }
                }
                if args.is_empty() {
                    self.place("toggle_filter", "toggles filter arrows for", p, "")
                } else {
                    self.place("filter", "filters", p, &detail)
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
                    self.place("paste", "pastes into", to.as_ref().unwrap_or(p), "")
                } else {
                    self.place("paste", "pastes into", p, "")
                }
            }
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
                let detail = match self.state.places.path_text(dest) {
                    Some(s) => format!(" to {s}"),
                    None => {
                        self.dynamic();
                        String::new()
                    }
                };
                self.place("output", verb, p, &detail)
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
            self.add("form", format!("opens form {}", t.raw(0)));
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
        if app.key(0) == "workbooks" && app.key(1) == "." && app.key(2) == "add" {
            self.state.switch(Book::New);
            self.add("workbook", "creates a new workbook".into());
            return true;
        }
        if app.key(0) == "workbooks"
            && app.key(1) == "."
            && matches!(app.key(2), "open" | "opentext")
        {
            let file = self
                .state
                .places
                .path_text(arguments(&app[3..]).arg("filename", 0));
            self.state
                .switch(file.clone().map_or(Book::Unknown, Book::Opened));
            self.file("open", "opens", file);
            return true;
        }
        if t.key(0) == "open"
            && let Some(at) = t.position("for")
            && at > 1
        {
            let file = self.state.places.path_text(&t[1..at]);
            match t.key(at + 1) {
                "output" => self.file("output", "opens for writing", file),
                "append" => self.file("output", "opens for appending", file),
                "input" => self.file("open", "opens for reading", file),
                _ => self.file("open", "opens", file),
            }
            return true;
        }
        if t.key(0) == "filecopy" {
            let (from, to) = (
                values.path(t[1..].arg("source", 0)),
                values.path(t[1..].arg("destination", 1)),
            );
            self.file("open", "copies", from);
            self.file("output", "writes", to);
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
                let file = self.state.places.path_text(args.arg("filename", 0));
                let book = file.clone().map_or(Book::Unknown, Book::Opened);
                self.state.switch(book.clone());
                self.file("open", "opens", file);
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
    fn file(&mut self, action: &'static str, verb: &str, filename: Option<String>) {
        if let Some(path) = filename {
            self.add(action, format!("{verb} file {path}"))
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
