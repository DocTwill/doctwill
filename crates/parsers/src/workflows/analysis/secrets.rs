//! Passwords that a macro hands on before it uses them.
//!
//! `Worksheets("Plan").Unprotect Key()` says that `Key` gives a password, and `Key = "x7Kq"` stands
//! somewhere else. This goes back from where a password is used to where the code writes it, through
//! variables, functions, parameters, fields and lists of the whole project. The first pass finds the
//! uses. Only for a project that has one the code is read once more here, between the two passes.
use super::{
    Module, Procedure, Symbols, Syntax, Words, declaration, declared, identifier,
    lex::{Token, lines},
    number, paths, title,
    values::{asked, asks, entry, holds_one, leads, passwords, safe},
    words::list,
};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    rc::Rc,
};

/// Who says that something holds a password.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Ask(u8);
impl Ask {
    /// Nobody, but it stands beside one: a user, a server or the keys to press.
    pub const BESIDE: Self = Self(0);
    /// A command or a question uses it as one. Its texts are told nowhere.
    pub const USED: Self = Self(1);
    /// Only a name says so. Its texts are not told where they stand.
    pub const NAMED: Self = Self(2);

    /// The same about what a procedure gives to one of its callers. Others can hand over something
    /// else.
    fn given(self) -> Self {
        Self(self.always().0 << 2)
    }
    fn always(self) -> Self {
        Self((self.0 | self.0 >> 2) & 0x33)
    }
    /// The same about what it is compared with. What that is compared with again says nothing.
    fn compared(self) -> Self {
        Self((self.0 & 15) << 4)
    }
    fn used(self) -> bool {
        self.0 & 0x55 != 0
    }
    /// A command takes the value itself, not merely something compared with it.
    fn direct(self) -> bool {
        self.always().0 & Self::USED.0 != 0
    }
    /// What is new in it. `known` has all of it then.
    fn beyond(self, known: &mut Self) -> Option<Self> {
        let new = self.0 & !known.0;
        known.0 |= new;
        (new != 0).then_some(Self(new))
    }
}

/// Whether a blank stands in front of a word: `Unprotect .Key`.
fn apart(t: &Words, at: usize) -> bool {
    let end = |word: &Token| paths::at(word.raw) + word.raw.len();
    let before = at.checked_sub(1).and_then(|at| t.get(at));
    before.is_some_and(|before| paths::at(t.raw(at)) > end(before))
}

/// Whether a text is a connection or an address up to its password: `Provider=SQLOLEDB;Password=`.
/// `.PasswordChar = ` belongs to code that writes code.
fn connects(text: &str) -> bool {
    text.strip_suffix('=').is_some_and(|text| {
        let name = text.rsplit([';', '&', '?']).next().unwrap_or(text);
        !name.contains('.') && !name.ends_with(' ')
    })
}

/// What a statement uses as a password. `lists` are variables that grow by one entry after the
/// other, which it collects as well.
pub(super) fn uses<'t, 'a>(
    t: &'t Words<'a>,
    lists: &mut HashSet<String>,
    each: &mut dyn FnMut(&'t Words<'a>, Ask),
) {
    for (i, word) in t.iter().enumerate() {
        if word.key == "string literal" {
            // `cfg("gmailPw") = "…"` and `Save "App", "userPin", "…"`
            let name = word.raw.trim_matches('"');
            let between = |t: &&Token| {
                let fields = ["value", "value2", "text", "caption", "refersto"];
                fields.contains(&&*t.key) || matches!(&*t.key, ")" | "." | "=" | "<>" | "," | ":=")
            };
            let at = i + 1 + t[i + 1..].iter().take_while(between).count();
            let next = matches!(t.key(at - 1), "=" | ",") && identifier(t.raw(at));
            if (t.key(at) == "string literal" || next) && identifier(name) && entry(name) {
                match next {
                    // `cfg("gmailPw") = Key()`
                    true if t.key(at - 1) == "=" => each(&t[at..], Ask::NAMED),
                    true => (),
                    false => each(&t[at..=at], Ask::USED),
                }
            }
            // `MsgBox "Your PIN is " & code`. A name such as `i` counts something, but not where a
            // connection asks for it: `"Provider=SQLOLEDB;Password=" & x`.
            let code = &t[(i + 2).min(t.len())..];
            if matches!(t.key(i + 1), "&" | "+")
                && identifier(code.raw(0))
                && !code.key(0).starts_with("vb")
                && !lists.contains(code.key(0))
                && leads(name)
            {
                let whole = matches!(code.key(1), "." | "(");
                if connects(name) {
                    let end = Chain::of(code, 0).map_or(1, |chain| chain.end);
                    each(&code[..end], Ask::USED);
                } else if code.raw(0).len() > 2 && !whole {
                    each(&code[..1], Ask::USED);
                }
            }
        }
        if !identifier(word.raw) {
            continue;
        }
        let (key, rest) = (word.key.as_ref(), &t[i + 1..]);
        if matches!(rest.key(0), ":=" | "=") {
            // `failed = failed & ", " & sheet.Name`
            if rest.key(2) == "&" && rest.key(1) == key {
                lists.insert(key.to_owned());
            }
            let value = rest[1..].first_arg();
            // `password = k` and `If password = k Then`
            let end = value.position("then").unwrap_or(value.len());
            if matches!(key, "userid" | "pwd") || !safe(key) {
                let value = &value[..end];
                let alone = value.iter().all(|t| t.key == "." || identifier(t.raw));
                match (holds_one(word.raw), rest.key(0)) {
                    (true, ":=") => each(value, Ask::USED),
                    (true, _) => each(value, Ask::NAMED),
                    (_, ":=") => each(value, Ask::BESIDE),
                    _ if alone => each(value, Ask::BESIDE),
                    _ => (),
                }
            }
            continue;
        }
        // A call has its arguments in brackets, or it is a statement of its own.
        let first = i == 0 || matches!(t.key(i - 1), "." | "then" | "else" | "call");
        let args = match rest.key(0) {
            "(" => rest.arguments().0,
            "string literal" | "," if first => rest,
            "." if first && apart(t, i + 1) => rest,
            _ if first && identifier(rest.raw(0)) => rest,
            _ if first && number(rest.raw(0)) => rest,
            _ => continue,
        };
        let args = &args[..args.position("else").unwrap_or(args.len())];
        let from = asked(key, args);
        if from < args.len() {
            let all = list(args);
            let ones = passwords(key, all.len());
            for (at, arg) in all.into_iter().enumerate().skip(from) {
                let (value, one) = match arg.key(1) {
                    ":=" => (&arg[2..], holds_one(arg.raw(0))),
                    _ => (arg, ones.contains(&at)),
                };
                each(value, if one { Ask::USED } else { Ask::BESIDE });
            }
        }
        let question = |word: &Token| word.key == "string literal" && asks(word.raw);
        if key == "inputbox" && args.iter().any(question) {
            if t.key(1) == "=" {
                each(&t[..1], Ask::USED);
            }
            let default = args.arg("default", 2);
            if default.len() == 1 {
                each(default, Ask::USED);
            }
        }
    }
}

/// Where the code writes passwords, and which names hold one.
#[derive(Default)]
pub(super) struct Found {
    /// By the number of the module and the first line of a statement, the places of its words.
    pub places: HashMap<(usize, usize), Vec<usize>>,
    /// The texts of those that a command uses.
    pub texts: HashSet<String>,
    /// Variables of a procedure, and those that all of them see.
    pub own: Vec<(usize, String)>,
    pub shared: HashSet<String>,
}

/// A name with its members and arguments: where each name stands, and where its brackets open.
struct Chain {
    parts: Vec<(usize, Option<usize>)>,
    end: usize,
}
impl Chain {
    fn of(t: &Words, from: usize) -> Option<Self> {
        let (mut parts, mut i) = (vec![], from);
        if t.key(i) != "." {
            identifier(t.raw(i)).then(|| parts.push((i, None)))?;
            i += 1;
        }
        loop {
            match t.key(i) {
                "." | "!" if identifier(t.raw(i + 1)) => {
                    parts.push((i + 1, None));
                    i += 2;
                }
                "(" if !parts.is_empty() => {
                    parts.last_mut()?.1.get_or_insert(i);
                    i = t.after(i);
                }
                _ => break,
            }
        }
        (!parts.is_empty()).then_some(Self { parts, end: i })
    }
}

/// A part of what an expression gives, by its number in one of the lists of `Flow`.
#[derive(Clone, Copy)]
enum Bit {
    Literal(u32),
    Node(u32),
    Call(u32),
    /// An unresolved call can also be a list lookup. Keep each call's inputs separate.
    Input {
        list: u32,
        value: u32,
    },
}
/// A collection also accepts positions for named items. A dictionary only accepts keys.
#[derive(Clone, Copy, PartialEq)]
enum ListKind {
    Collection,
    Dictionary,
}
/// Something that holds a value: a variable, a parameter, a field, an entry of a list, or what a
/// function gives.
#[derive(Default)]
struct Node {
    /// The procedure that it belongs to, or all of them.
    own: Option<usize>,
    /// It holds a password, or a list with one.
    asked: Ask,
    reached: Ask,
    /// The expressions that go there, and those that it is compared with.
    from: Vec<u32>,
    beside: Vec<u32>,
    /// For a parameter: which one it is, and what the callers hand over.
    param: Option<(usize, usize)>,
    given: Vec<u32>,
    /// The list that it is an entry of, and its own entries.
    list: Option<u32>,
    entries: Vec<u32>,
    indexed: bool,
    kind: Option<ListKind>,
    /// Its name says that it holds a password.
    named: bool,
}
/// What a call gives: which of the values of a procedure, and what that gets.
struct Call {
    gives: u32,
    called: usize,
    args: Rc<Vec<(usize, u32)>>,
    asked: Ask,
}

struct Flow<'s> {
    symbols: &'s Symbols,
    entries: &'s [Procedure],
    /// Modules whose variables belong to all of them.
    modules: HashSet<String>,
    /// Procedures by their names. One of a class has an object in front of it.
    methods: HashMap<String, Vec<usize>>,
    names: HashMap<(usize, String), u32>,
    nodes: Vec<Node>,
    /// The parts of each expression, one behind the other, and where those of each begin.
    bits: Vec<Bit>,
    values: Vec<u32>,
    /// The module, the line and the word of each text and number, and whether it is a number.
    literals: Vec<(usize, usize, usize, bool)>,
    calls: Vec<Call>,
    asks: Vec<(u32, Ask)>,
    // Where the walk through the code is.
    module: usize,
    title: &'s str,
    standard: bool,
    form: bool,
    base: usize,
    /// Variables that this module declares outside of its procedures, if it is a class, a form or a
    /// sheet, so that others know them as its fields.
    fields: HashSet<String>,
    /// The procedure, its name, and what it declares and gets.
    at: Option<usize>,
    own: String,
    local: HashSet<String>,
    lists: HashSet<String>,
    chosen: Vec<Option<u32>>,
    line: usize,
    words: Vec<usize>,
    known: HashMap<(usize, usize), u32>,
}

/// An expression or something that holds one, on the way back from a password.
#[derive(Clone, Copy)]
enum Stop {
    Value(u32),
    Node(u32),
}
/// An unknown index can reach every entry of a list. For its sources we can
/// still follow assignments, but a second ambiguous choice can reach unrelated
/// callers or every use of a shared variable.
#[derive(Clone, Copy)]
enum Way {
    Known(usize),
    Entry,
    Source,
}
impl Way {
    fn next(self) -> Self {
        match self {
            Self::Known(n) => Self::Known(n + 1),
            Self::Entry | Self::Source => Self::Source,
        }
    }

    fn follows(self, ask: Ask, node: &Node) -> bool {
        match self {
            Self::Known(_) if ask.direct() => true,
            Self::Known(n) if ask.used() => n <= COMPARED_WAY,
            Self::Known(n) => n <= NAMED_WAY,
            Self::Entry => ask.used(),
            Self::Source => {
                let local = node.own.is_some() && node.param.is_none() && node.list.is_none();
                ask.direct() && (node.from.len() == 1 || local && !node.from.is_empty())
            }
        }
    }
}
type Work = VecDeque<(Stop, Ask, Way)>;

/// Bound indirect evidence. For direct uses each new bit of evidence visits a node
/// once, even if assignments or calls form a cycle.
const COMPARED_WAY: usize = 8;
const NAMED_WAY: usize = 4;
/// A project with more of them is no work of people.
const MOST: usize = 1 << 22;
/// How many procedures a method can be, and how many arguments count. VBA takes 60.
const ALIKE: usize = 16;
const PARAMETERS: usize = 64;
const DEPTH: usize = 32;
const ALL: usize = usize::MAX;

/// Functions that give the texts that they get, besides those that matter for paths.
fn passes(key: &str) -> bool {
    paths::passes(key)
        || matches!(
            key,
            "strreverse" | "format" | "join" | "val" | "clng" | "cint" | "cdbl" | "csng" | "cdec"
        )
        || joins(key)
}
/// Those of the worksheet that put all of them together.
fn joins(key: &str) -> bool {
    matches!(key, "concatenate" | "concat" | "textjoin")
}
/// Cells and sheets. What they hold is no part of the code.
pub(super) fn cells(key: &str) -> bool {
    matches!(
        key,
        "range" | "cells" | "offset" | "rows" | "columns" | "resize" | "activecell" | "selection"
    ) || matches!(
        key,
        "sheets" | "worksheets" | "workbooks" | "names" | "evaluate" | "usedrange" | "end"
    )
}
fn library(key: &str) -> bool {
    matches!(
        key,
        "vba" | "strings" | "application" | "excel" | "worksheetfunction"
    )
}
/// Whether an expression gives all of what a variable holds, and not a part of it.
fn whole(mut t: &Words) -> bool {
    while matches!(
        t.key(0),
        "trim" | "ltrim" | "rtrim" | "ucase" | "lcase" | "cstr" | "cvar" | "strconv"
    ) && t.after(1) == t.len()
    {
        t = t[1..].arguments().0.first_arg();
    }
    let chain = Chain::of(t, 0).filter(|chain| chain.end == t.len());
    chain.is_some_and(|chain| chain.parts.len() > 1 || !passes(t.key(0)))
}
fn compares(key: &str) -> bool {
    matches!(key, "=" | "<>" | "<" | ">" | "<=" | ">=" | "like" | "is")
}
fn logic(key: &str) -> bool {
    matches!(key, "and" | "or" | "xor" | "not" | "eqv" | "imp" | ",")
}

/// Go back from all uses of passwords in a project.
pub(super) fn find(modules: &[Module], symbols: &Symbols, entries: &[Procedure]) -> Found {
    let mut flow = walk(modules, symbols, entries);
    let asked = flow.solve();
    flow.found(modules, &asked)
}
/// Read the code of all modules.
fn walk<'s>(modules: &'s [Module], symbols: &'s Symbols, entries: &'s [Procedure]) -> Flow<'s> {
    let mut methods: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, p) in entries.iter().enumerate() {
        methods.entry(p.name.to_lowercase()).or_default().push(i);
    }
    // One that so many classes have says nothing.
    methods.retain(|_, all| all.len() <= ALIKE);
    let standard = modules.iter().filter(|module| module.standard);
    let mut flow = Flow {
        symbols,
        entries,
        modules: standard.map(|module| module.name.to_lowercase()).collect(),
        methods,
        names: HashMap::new(),
        nodes: vec![],
        bits: vec![],
        values: vec![0],
        literals: vec![],
        calls: vec![],
        asks: vec![],
        module: 0,
        title: "",
        standard: true,
        form: false,
        base: 0,
        fields: HashSet::new(),
        at: None,
        own: String::new(),
        local: HashSet::new(),
        lists: HashSet::new(),
        chosen: vec![],
        line: 0,
        words: vec![],
        known: HashMap::new(),
    };
    let mut next = 0;
    for (number, module) in modules.iter().enumerate() {
        let count = entries[next..]
            .iter()
            .take_while(|p| p.module == module.name);
        let own = next..next + count.count();
        next = own.end;
        flow.enter(number, module);
        lines(&module.code, |start, _, tokens| {
            flow.read(start, tokens, own.clone());
            (flow.bits.len() < MOST).then_some(())
        });
    }
    flow
}

impl<'s> Flow<'s> {
    fn enter(&mut self, number: usize, module: &'s Module) {
        (self.module, self.title) = (number, &module.name);
        (self.standard, self.form) = (module.standard, module.form);
        (self.at, self.base) = (None, 0);
        self.fields.clear();
    }

    /// One line of the code.
    fn read(&mut self, start: usize, tokens: &Words, own: std::ops::Range<usize>) {
        self.line = start;
        self.words = tokens.iter().map(|word| paths::at(word.raw)).collect();
        self.known.clear();
        if paths::deep(tokens) {
            return;
        }
        for (part, t) in tokens.split(|word| word.key == ":").enumerate() {
            if t.is_empty() || matches!(t.key(0), "#" | "attribute") {
                continue;
            }
            let (words, _) = declaration(t);
            if let Some(i) = title(words) {
                self.local.clear();
                self.lists.clear();
                self.chosen.clear();
                let entries = &self.entries[own.clone()];
                let next = entries.partition_point(|p| p.start_line < start);
                self.at = (next < entries.len()).then_some(own.start + next);
                self.head(words, i);
                continue;
            }
            if self.at.is_none() {
                self.outside(words, words.len() < t.len());
                continue;
            }
            if t.key(0) == "end" && matches!(t.key(1), "sub" | "function" | "property") {
                self.at = None;
                continue;
            }
            let t = &t[usize::from(part == 0 && number(t.raw(0)))..];
            let mut found = vec![];
            uses(t, &mut self.lists, &mut |value, ask| {
                found.push((value, ask))
            });
            for (value, ask) in found {
                if ask != Ask::BESIDE {
                    let value = self.value(value);
                    self.asks.push((value, ask));
                }
            }
            self.calls(t);
            self.statement(t);
        }
    }

    /// The first line of a procedure: what it gets, and how others call it.
    fn head(&mut self, t: &Words, i: usize) {
        let Some(at) = self.at else {
            return;
        };
        t.key(i).clone_into(&mut self.own);
        let args = t[i + 1..].arguments().0;
        for (place, arg) in list(args).into_iter().enumerate() {
            let Some((name, ..)) = declared(arg).into_iter().next() else {
                continue;
            };
            self.local.insert(name.key.to_string());
            let node = self.node(at, name.raw, &name.key);
            self.nodes[node as usize].param = (place < PARAMETERS).then_some((at, place));
            if let Some(from) = arg.position("=") {
                self.fill(node, &arg[from + 1..]);
            }
        }
        let (kind, field) = (t.key(1), format!(".{}", t.key(i)));
        let (gets, gives) = (args.last(), t.key(0) == "function" || kind == "get");
        if gives {
            let own = self.node(at, t.raw(i), t.key(i));
            let call = self.call(at, own, &[]);
            let field = self.node(ALL, t.raw(i), &field);
            self.keep(field, &[call]);
        } else if t.key(0) == "property"
            && gets.is_some()
            && let Some((name, ..)) =
                declared(list(args).last().copied().unwrap_or_default()).first()
        {
            // `c.Way = "x"` hands this value to the property.
            let value = self.node(at, name.raw, &name.key);
            let field = self.node(ALL, t.raw(i), &field);
            self.keep(value, &[Bit::Node(field)]);
        }
    }

    /// A line outside of all procedures.
    fn outside(&mut self, t: &Words, shares: bool) {
        match (t.key(0), t.key(1)) {
            ("option", "base") => self.base = usize::from(t.raw(2) == "1"),
            ("const", _) => self.constants(t, ALL),
            ("type" | "enum" | "declare" | "event" | "end", _) => (),
            (first, _) if first == "dim" || shares => {
                let names = if first == "dim" { &t[1..] } else { t };
                if !self.standard {
                    let names = declared(names).into_iter();
                    self.fields
                        .extend(names.map(|(name, ..)| name.key.to_string()));
                }
                self.kinds(names);
            }
            _ => (),
        }
    }
    /// Which variables are collections, and which ones dictionaries.
    fn kinds(&mut self, t: &Words) {
        for one in list(t) {
            let kind = &one[one.len().saturating_sub(1)..];
            let kind = match kind.key(0) {
                "collection" => ListKind::Collection,
                "dictionary" => ListKind::Dictionary,
                _ => continue,
            };
            let place = self.variable(one.raw(0), one.key(0));
            self.nodes[place as usize].kind = Some(kind);
        }
    }
    /// `Const a = "x", b As String = "y"`
    fn constants(&mut self, t: &Words, own: usize) {
        for one in list(&t[1..]) {
            let Some(at) = one.position("=").filter(|_| identifier(one.raw(0))) else {
                continue;
            };
            if own != ALL {
                self.local.insert(one.key(0).to_owned());
            }
            let node = self.node(own, one.raw(0), one.key(0));
            self.fill(node, &one[at + 1..]);
        }
    }

    fn statement(&mut self, mut t: &Words) {
        loop {
            match (t.key(0), t.key(1)) {
                ("if" | "elseif", _) => {
                    let at = t.position("then").unwrap_or(t.len());
                    self.compares(&t[1..at]);
                    t = t.get(at + 1..).unwrap_or_default();
                }
                ("else" | "call" | "let" | "set", _) => t = &t[1..],
                _ => match t.position("else") {
                    Some(at) => {
                        self.statement(&t[..at]);
                        t = &t[at + 1..];
                    }
                    None => break,
                },
            }
        }
        match (t.key(0), t.key(1)) {
            ("", _) => (),
            ("select", "case") => {
                let subject = self.value(&t[2..]);
                let subject = self.alone(subject);
                self.chosen.push(subject);
            }
            ("end", "select") => _ = self.chosen.pop(),
            ("case", _) => {
                let Some(&Some(subject)) = self.chosen.last() else {
                    return;
                };
                for one in list(&t[1..]) {
                    let one = if one.key(0) == "is" { &one[2..] } else { one };
                    let one = self.value(one);
                    self.nodes[subject as usize].beside.push(one);
                }
            }
            ("while" | "do" | "loop", _) => {
                let from = 1 + usize::from(matches!(t.key(1), "while" | "until"));
                self.compares(t.get(from..).unwrap_or_default());
            }
            ("for", "each") if t.key(3) == "in" => {
                let one = self.variable(t.raw(2), t.key(2));
                self.fill(one, &t[4..]);
            }
            ("const", _) => self.constants(t, self.at.unwrap_or(ALL)),
            ("dim" | "static" | "redim", _) => {
                let from = 1 + usize::from(t.key(1) == "preserve");
                for one in list(t.get(from..).unwrap_or_default()) {
                    if identifier(one.raw(0)) && t.key(0) != "redim" {
                        self.local.insert(one.key(0).to_owned());
                    }
                }
                self.kinds(t.get(from..).unwrap_or_default());
            }
            ("for" | "with" | "next" | "wend" | "exit" | "goto" | "on" | "resume" | "end", _) => (),
            _ => self.assigns(t),
        }
    }

    /// `x = …`, `p(1) = …`, `c.Way = …`, `d.Add "a", …`
    fn assigns(&mut self, t: &Words) {
        let Some(chain) = Chain::of(t, 0) else {
            return;
        };
        let rest = &t[chain.end..];
        if rest.key(0) == "=" {
            let value = &rest[1..];
            self.compares(value);
            let Some(place) = self.place(t, &chain.parts) else {
                return;
            };
            let made = value.raw(value.len().saturating_sub(1)).to_lowercase();
            if value.key(0) == "new" && made == "collection" {
                self.nodes[place as usize].kind = Some(ListKind::Collection);
            } else if value.key(0) == "new" && made == "dictionary"
                || value.key(0) == "createobject" && value.raw(2).ends_with("Dictionary\"")
            {
                self.nodes[place as usize].kind = Some(ListKind::Dictionary);
            }
            // The code counts these from 0, or from what `Option Base` says.
            if value.key(0) == "array" && value.key(1) == "(" && value.after(1) == value.len() {
                for (n, one) in list(value[1..].arguments().0).into_iter().enumerate() {
                    let entry = self.entry(place, &(n + self.base).to_string(), None);
                    self.fill(entry, one);
                }
                return;
            }
            return self.fill(place, value);
        }
        // What a list gets.
        let Some((&(at, open), owner @ [.., _])) = chain.parts.split_last() else {
            return;
        };
        if !matches!(t.key(at), "add" | "additem") {
            return;
        }
        let args = match open {
            Some(open) => t[open..].arguments().0,
            None => rest,
        };
        let Some(place) = self.place(t, owner) else {
            return;
        };
        let named = args.key(1) == ":=";
        let (first, second) = (args.arg("key", 0), args.arg("item", 1));
        if named || second.is_empty() || t.key(at) == "additem" {
            let one = args.arg("item", 0);
            let entry = self.entry(place, "", None);
            return self.fill(entry, one);
        }
        // A collection has the entry first and then its key, a dictionary the other way round.
        if self.nodes[place as usize].kind == Some(ListKind::Collection) {
            let entry = self.keyed(place, second);
            return self.fill(entry, first);
        }
        let entry = self.keyed(place, first);
        self.fill(entry, second);
        if self.nodes[place as usize].kind != Some(ListKind::Dictionary) {
            let entry = self.entry(place, "", None);
            self.fill(entry, first);
        }
    }

    /// What stands beside each other in a comparison goes from one side to the other.
    fn compares(&mut self, t: &Words) {
        let (mut from, mut i, mut sign) = (0, 0, None);
        while i <= t.len() {
            let key = t.key(i);
            if i == t.len() || logic(key) {
                if let Some(at) = sign.take() {
                    let sides = [&t[from..at], &t[at + 1..i]];
                    let values = sides.map(|side| self.value(side));
                    for (side, other) in [(0, values[1]), (1, values[0])] {
                        if whole(sides[side])
                            && let Some(node) = self.alone(values[side])
                        {
                            self.nodes[node as usize].beside.push(other);
                        }
                    }
                }
                from = i + 1;
            } else if compares(key) {
                sign.get_or_insert(i);
            } else if key == "(" {
                self.compares(t[i..].arguments().0);
            }
            i = t.after(i).max(i + 1);
        }
    }

    /// What the procedures of the project get in a statement.
    fn calls(&mut self, t: &Words) {
        for i in 0..t.len() {
            let before = i.checked_sub(1).map_or("", |at| t.key(at));
            let inside = match t.key(i) {
                "." => before == ")" || i > 0 && identifier(t.raw(i - 1)),
                _ => before == "." || !identifier(t.raw(i)),
            };
            // A statement of its own has its arguments without brackets.
            let first = matches!(before, "" | "then" | "else" | "call");
            let Some(chain) = (!inside).then(|| Chain::of(t, i)).flatten() else {
                continue;
            };
            for n in 0..chain.parts.len() {
                let (at, open) = chain.parts[n];
                let next = chain.parts.get(n + 1);
                // `Save .Key`
                let last = next.is_none_or(|&(next, _)| first && apart(t, next - 1));
                let args = match open {
                    // `Save (a), b`
                    Some(open) if !(last && t.key(t.after(open)) == ",") => t[open..].arguments().0,
                    _ if last && first => {
                        let rest = &t[at + 1..];
                        if matches!(rest.key(0), "=" | "" | "then") {
                            continue;
                        }
                        &rest[..rest.position("else").unwrap_or(rest.len())]
                    }
                    _ => continue,
                };
                if t.key(at) == "run" && args.key(0) == "string literal" {
                    let (called, args) = (self.runs(args.first_arg()), args);
                    let rest = args.get(args.first_arg().len() + 1..).unwrap_or_default();
                    called
                        .into_iter()
                        .for_each(|called| self.hands(called, rest, true));
                    continue;
                }
                let (all, certain) = self.called(t, &chain.parts[..=n]);
                for called in all {
                    self.hands(called, args, certain);
                }
            }
        }
    }
    fn hands(&mut self, called: usize, args: &Words, certain: bool) {
        let symbols = self.symbols;
        let given = symbols.given(called, args);
        let Some(names) = symbols.params.get(called) else {
            return;
        };
        // Another object has a method of this name, unless the last one takes all that is left.
        let most = names.len().min(PARAMETERS);
        if most == 0 || !certain && given.len() > most {
            return;
        }
        let mut all = vec![];
        for (value, at) in given {
            if let Some(at) = at {
                all.push((at.min(most - 1), self.value(value)));
            }
        }
        let all = Rc::new(all);
        for &(at, value) in all.iter() {
            let param = self.param(called, at);
            self.nodes[param as usize].given.push(value);
            // What the procedure puts there, its caller gets back.
            let gets = self.entries[called].gets.get(at);
            if gets.is_some_and(|(_, changes)| *changes)
                && let Some(node) = self.alone(value)
            {
                let call = Call {
                    gives: param,
                    called,
                    args: all.clone(),
                    asked: Ask::default(),
                };
                self.calls.push(call);
                let call = Bit::Call(self.calls.len() as u32 - 1);
                self.keep(node, &[call]);
            }
        }
    }
    /// The macro that `Application.Run "Book.xlsm!Save"` names.
    fn runs(&self, name: &Words) -> Option<usize> {
        let name = name.raw(0).trim_matches('"');
        let name = name.rsplit('!').next()?.trim_matches('\'');
        self.symbols.lookup(self.title, name)
    }

    /// The procedures of the project that a name with members can be, and whether that is certain.
    fn called(&self, t: &Words, parts: &[(usize, Option<usize>)]) -> (Vec<usize>, bool) {
        let Some((&(at, _), owner)) = parts.split_last() else {
            return (vec![], false);
        };
        let bare = owner.is_empty() && (at == 0 || t.key(at - 1) != ".");
        if bare && self.local.contains(t.key(at)) {
            return (vec![], false);
        }
        let known = match owner.last().map(|&(at, _)| t.key(at)) {
            None if !bare => None,
            None | Some("me") => self.symbols.lookup(self.title, t.raw(at)),
            Some(owner) => (self.symbols).lookup("", &format!("{owner}.{}", t.key(at))),
        };
        match known {
            Some(called) => (vec![called], true),
            None if bare => (vec![], false),
            None => {
                let all = self.methods.get(t.key(at));
                (all.cloned().unwrap_or_default(), false)
            }
        }
    }

    fn node(&mut self, own: usize, raw: &str, key: &str) -> u32 {
        if let Some(&known) = self.names.get(&(own, key.to_owned())) {
            return known;
        }
        let node = Node {
            own: (own != ALL).then_some(own),
            named: holds_one(raw),
            ..Node::default()
        };
        self.nodes.push(node);
        let new = self.nodes.len() as u32 - 1;
        self.names.insert((own, key.to_owned()), new);
        new
    }
    fn param(&mut self, called: usize, at: usize) -> u32 {
        let name = &self.symbols.params[called][at];
        let node = self.node(called, name, &name.to_lowercase());
        self.nodes[node as usize].param = Some((called, at));
        node
    }
    /// The variable that a name stands for here.
    fn variable(&mut self, raw: &str, key: &str) -> u32 {
        let own = self.local.contains(key) || self.own == key;
        if let Some(at) = self.at.filter(|_| own) {
            return self.node(at, raw, key);
        }
        let shared = self.symbols.variables.contains(key) || self.symbols.fixed.contains(key);
        let field =
            self.fields.contains(key) || !shared && (self.form || self.symbols.names.contains(key));
        match (field, self.at) {
            (true, _) => self.node(ALL, raw, &format!(".{key}")),
            (_, Some(at)) if !shared => self.node(at, raw, key),
            _ => self.node(ALL, raw, key),
        }
    }
    /// The entry of a list with this key, or any of them.
    fn entry(&mut self, list: u32, key: &str, raw: Option<&str>) -> u32 {
        let own = self.nodes[list as usize].own.unwrap_or(ALL);
        let known = self.nodes.len();
        let name = format!("{list}({})", key.to_lowercase());
        let entry = self.node(own, raw.unwrap_or_default(), &name);
        if self.nodes.len() > known {
            self.nodes[entry as usize].list = Some(list);
            self.nodes[list as usize].entries.push(entry);
        }
        entry
    }
    fn keyed(&mut self, list: u32, key: &Words) -> u32 {
        match key.key(0) {
            "string literal" if key.len() == 1 => {
                let key = key.raw(0).trim_matches('"');
                self.entry(list, key, Some(key))
            }
            _ if key.len() == 1 && number(key.raw(0)) => self.entry(list, key.raw(0), None),
            _ => self.entry(list, "", None),
        }
    }
    /// What a name with its members and arguments stands for. Nothing for cells.
    fn place(&mut self, t: &Words, mut parts: &[(usize, Option<usize>)]) -> Option<u32> {
        let name = |part: &(usize, Option<usize>)| t.key(part.0);
        if let [rest @ .., _, last] = parts
            && matches!(name(last), "value" | "value2" | "text")
            && last.1.is_none()
        {
            parts = &parts[..=rest.len()];
        }
        if parts.iter().any(|part| cells(name(part))) {
            return None;
        }
        let mut item = None;
        if let [rest @ .., _, (at, Some(open))] = parts
            && t.key(*at) == "item"
        {
            item = Some(*open);
            parts = &parts[..=rest.len()];
        }
        let (&(at, open), owner) = parts.split_last()?;
        let bare = owner.is_empty() && (at == 0 || t.key(at - 1) != ".");
        let (raw, key) = (t.raw(at), t.key(at));
        let owner = owner.last().map_or("", |&(at, _)| t.key(at));
        let place = if bare {
            self.variable(raw, key)
        } else if self.modules.contains(owner) {
            self.node(ALL, raw, key)
        } else {
            self.node(ALL, raw, &paths::member(owner, key))
        };
        Some(match item.or(open) {
            Some(open) => {
                let key = t[open..].arguments().0;
                // A collection can retrieve even a named item by its position. Inserts,
                // removals and branches make its position at the time of the read unknown.
                if self.nodes[place as usize].kind == Some(ListKind::Collection)
                    && key.key(0) != "string literal"
                {
                    self.entry(place, "", None)
                } else {
                    self.keyed(place, key)
                }
            }
            None => place,
        })
    }

    fn fill(&mut self, node: u32, value: &Words) {
        if let Some(list) = self.nodes[node as usize].list {
            self.nodes[list as usize].indexed = true;
        }
        let value = self.value(value);
        self.nodes[node as usize].from.push(value);
    }
    fn keep(&mut self, node: u32, bits: &[Bit]) {
        self.bits.extend(bits);
        let value = self.close();
        self.nodes[node as usize].from.push(value);
    }
    fn close(&mut self) -> u32 {
        self.values.push(self.bits.len() as u32);
        self.values.len() as u32 - 2
    }
    fn parts(&self, value: u32) -> &[Bit] {
        let at = value as usize;
        &self.bits[self.values[at] as usize..self.values[at + 1] as usize]
    }
    /// The one thing that an expression gives.
    fn alone(&self, value: u32) -> Option<u32> {
        match self.parts(value) {
            // A possible call's inputs describe the same operand. In a comparison or
            // a ByRef argument this can still be one entry such as list(i).
            [Bit::Node(node), rest @ ..]
                if rest.iter().all(|bit| matches!(bit, Bit::Input { .. })) =>
            {
                Some(*node)
            }
            _ => None,
        }
    }
    /// What an expression is made of.
    fn value(&mut self, t: &Words) -> u32 {
        let place = (t.first().map_or(0, |word| paths::at(word.raw)), t.len());
        if let Some(&known) = self.known.get(&place) {
            return known;
        }
        let mut bits = vec![];
        self.look(t, &mut bits, 0);
        self.bits.extend(bits);
        let value = self.close();
        self.known.insert(place, value);
        value
    }
    fn literal(&mut self, word: &Token, bits: &mut Vec<Bit>) {
        if let Ok(at) = self.words.binary_search(&paths::at(word.raw)) {
            let number = word.key != "string literal";
            self.literals.push((self.module, self.line, at, number));
            bits.push(Bit::Literal(self.literals.len() as u32 - 1));
        }
    }
    fn look(&mut self, t: &Words, bits: &mut Vec<Bit>, depth: usize) {
        // What compares things gives yes or no.
        let mut i = 0;
        while i < t.len() {
            if compares(t.key(i)) {
                return;
            }
            i = t.after(i).max(i + 1);
        }
        i = 0;
        while i < t.len() && depth < DEPTH {
            match t.key(i) {
                // One sign between two parts says nothing.
                "string literal"
                    if t.raw(i).len() < 4 && !t.raw(i).contains(char::is_alphanumeric) => {}
                "string literal" => self.literal(&t[i], bits),
                "date literal" => self.literal(&t[i], bits),
                // `&HFF`
                "&" if t.key(i + 1).starts_with(['h', 'o'])
                    && t.key(i + 1)[1..].bytes().all(|c| c.is_ascii_hexdigit())
                    && !(i > 0
                        && (identifier(t.raw(i - 1)) || t.raw(i - 1).ends_with(['"', ')']))) =>
                {
                    self.literal(&t[i], bits);
                    i += 1;
                }
                "(" => {
                    self.look(t[i..].arguments().0, bits, depth + 1);
                    i = t.after(i);
                    continue;
                }
                "true" | "false" | "nothing" | "new" | "mod" | "and" | "or" | "not" => (),
                "empty" | "null" | "to" | "is" => (),
                key if key.starts_with("vb") && !self.local.contains(key) => (),
                key if number(key) && key.len() > 2 => self.literal(&t[i], bits),
                _ => {
                    if let Some(chain) = Chain::of(t, i) {
                        self.operand(t, &chain.parts, bits, depth);
                        i = chain.end;
                        continue;
                    }
                }
            }
            i += 1;
        }
    }
    fn operand(
        &mut self,
        t: &Words,
        mut parts: &[(usize, Option<usize>)],
        bits: &mut Vec<Bit>,
        depth: usize,
    ) {
        while let [(at, None), _, ..] = parts
            && library(t.key(*at))
        {
            parts = &parts[1..];
        }
        let Some(&(at, open)) = parts.last() else {
            return;
        };
        let args = open.map(|open| t[open..].arguments().0);
        if let [_] = parts
            && let Some(args) = args
            && !self.local.contains(t.key(at))
        {
            let key = t.key(at);
            let one = match key {
                "inputbox" => args.arg("default", 2),
                "getsetting" => args.arg("default", 3),
                "chr" | "chrw" | "chrb" => {
                    let codes = args.iter().filter(|word| number(&word.key));
                    codes.for_each(|word| self.literal(word, bits));
                    return;
                }
                _ if passes(key) => {
                    let all = match joins(key) {
                        true => list(args),
                        false => paths::passed(&t[at..t.after(at + 1)]),
                    };
                    for arg in all {
                        self.look(arg, bits, depth + 1);
                    }
                    return;
                }
                _ => &[],
            };
            if !one.is_empty() {
                return self.look(one, bits, depth + 1);
            }
        }
        if t.key(at) == "run"
            && let Some(args) = args
        {
            let rest = args.get(args.first_arg().len() + 1..).unwrap_or_default();
            if let Some(called) = self.runs(args.first_arg()) {
                let gives = self.gives(called);
                bits.push(self.call(called, gives, rest));
            }
            return;
        }
        // Without arguments a method counts as a field of that name.
        let (called, certain) = self.called(t, parts);
        if !called.is_empty() && (certain || args.is_some()) {
            for called in called {
                let gives = self.gives(called);
                bits.push(self.call(called, gives, args.unwrap_or_default()));
            }
            return;
        }
        let Some(place) = self.place(t, parts) else {
            return;
        };
        bits.push(Bit::Node(place));
        // There is no body to follow for a function in another workbook. Its inputs may
        // supply the result. A list index, a prompt and a setting name do not.
        if let Some(args) = args
            && !args.is_empty()
            && !matches!(t.key(at), "item" | "inputbox" | "getsetting")
            && let Some(owner) = self.nodes[place as usize].list
        {
            for arg in list(args) {
                bits.push(Bit::Input {
                    list: owner,
                    value: self.value(arg),
                });
            }
        }
    }
    /// What a function gives has its name in it.
    fn gives(&mut self, called: usize) -> u32 {
        let name = &self.entries[called].name;
        self.node(called, name, &name.to_lowercase())
    }
    fn call(&mut self, called: usize, gives: u32, args: &Words) -> Bit {
        let symbols = self.symbols;
        let mut all = vec![];
        for (value, at) in symbols.given(called, args) {
            let most = symbols
                .params
                .get(called)
                .map_or(0, Vec::len)
                .min(PARAMETERS);
            let at = at.filter(|_| most > 0).map(|at| at.min(most - 1));
            all.extend(at.map(|at| (at, self.value(value))));
        }
        self.calls.push(Call {
            gives,
            called,
            args: Rc::new(all),
            asked: Ask::default(),
        });
        Bit::Call(self.calls.len() as u32 - 1)
    }

    /// Go back from everything that is used as a password.
    fn solve(&mut self) -> Vec<Ask> {
        let mut literals = vec![Ask::default(); self.literals.len()];
        let mut done = vec![Ask::default(); self.values.len()];
        // For each procedure, the calls whose result matters, and what it gives back of what it gets.
        let mut sites: Vec<Vec<u32>> = vec![vec![]; self.entries.len()];
        let mut back: Vec<HashSet<usize>> = vec![HashSet::new(); self.entries.len()];
        let mut work = Work::new();
        for (value, ask) in std::mem::take(&mut self.asks) {
            work.push_back((Stop::Value(value), ask, Way::Known(0)));
        }
        for (at, _) in self.nodes.iter().enumerate().filter(|(_, node)| node.named) {
            work.push_back((Stop::Node(at as u32), Ask::NAMED, Way::Known(1)));
        }
        // The shortest ways come first.
        while let Some((stop, ask, way)) = work.pop_front() {
            let value = match stop {
                Stop::Value(value) => value as usize,
                Stop::Node(node) => {
                    self.reach(node, ask, way, &mut work, &sites, &mut back);
                    continue;
                }
            };
            let Some(new) = ask.beyond(&mut done[value]) else {
                continue;
            };
            for i in self.values[value]..self.values[value + 1] {
                match self.bits[i as usize] {
                    Bit::Literal(literal) => {
                        let literal = literal as usize;
                        // `pw` can be a width, and `pin` one of a chip.
                        let number = self.literals[literal].3;
                        if new.used() || !number {
                            _ = new.beyond(&mut literals[literal]);
                        }
                    }
                    Bit::Node(node) => {
                        work.push_back((Stop::Node(node), new, way.next()));
                    }
                    Bit::Input { list, value } => {
                        let node = &self.nodes[list as usize];
                        if new.direct()
                            && node.kind.is_none()
                            && !node.indexed
                            && node.from.is_empty()
                        {
                            work.push_back((Stop::Value(value), new, way.next()));
                        }
                    }
                    Bit::Call(number) => {
                        let call = &mut self.calls[number as usize];
                        let Some(new) = new.beyond(&mut call.asked) else {
                            continue;
                        };
                        work.push_back((Stop::Node(call.gives), new.given(), way.next()));
                        sites[call.called].push(number);
                        for (at, value) in call.args.iter() {
                            if back[call.called].contains(at) {
                                work.push_back((Stop::Value(*value), new, way.next()));
                            }
                        }
                    }
                }
            }
        }
        literals
    }
    fn reach(
        &mut self,
        at: u32,
        ask: Ask,
        way: Way,
        work: &mut Work,
        sites: &[Vec<u32>],
        back: &mut [HashSet<usize>],
    ) {
        if !way.follows(ask, &self.nodes[at as usize]) {
            return;
        }
        let node = &mut self.nodes[at as usize];
        let ask = if node.own.is_none() {
            ask.always()
        } else {
            ask
        };
        let Some(new) = ask.beyond(&mut node.asked) else {
            return;
        };
        // Of an entry the others say nothing, but what stands for any of them does, unless only its
        // own name speaks of a password.
        let (mut all, mut any) = (vec![at], None);
        if let Some(list) = node.list {
            let key = (node.own.unwrap_or(ALL), format!("{list}()"));
            any = self.names.get(&key).copied().filter(|_| new.used());
            if any == Some(at) {
                // An unknown index can select any entry, including one filled from a variable.
                for &one in &self.nodes[list as usize].entries {
                    work.push_back((Stop::Node(one), new, Way::Entry));
                }
            }
            all.extend(new.used().then_some(list));
            all.extend(any.filter(|&any| any != at));
        } else {
            for &one in &node.entries {
                work.push_back((Stop::Node(one), new, way));
            }
        }
        for one in all {
            // For a comparison against an unknown slot, withhold literals in the
            // list itself without chasing unrelated variables in every entry.
            let way = if Some(one) == any { Way::Entry } else { way };
            let node = &mut self.nodes[one as usize];
            let Some(new) = new.beyond(&mut node.reached) else {
                continue;
            };
            for &value in &node.from {
                work.push_back((Stop::Value(value), new, way));
            }
            let beside = new.compared();
            if beside != Ask::default() {
                for &value in &node.beside {
                    work.push_back((Stop::Value(value), beside, way));
                }
            }
            let Some((called, place)) = node.param else {
                continue;
            };
            let always = Ask(new.0 & 0x33);
            if always != Ask::default() {
                for &value in &node.given {
                    work.push_back((Stop::Value(value), always, way));
                }
            }
            if new != always && back[called].insert(place) {
                for &site in &sites[called] {
                    let call = &self.calls[site as usize];
                    let given = call.args.iter().filter(|(at, _)| *at == place);
                    for &(_, value) in given {
                        work.push_back((Stop::Value(value), call.asked, way));
                    }
                }
            }
        }
    }

    fn found(self, modules: &[Module], literals: &[Ask]) -> Found {
        let mut found = Found::default();
        let mut used = HashSet::new();
        for (&(module, line, word, _), ask) in self.literals.iter().zip(literals) {
            if *ask == Ask::default() {
                continue;
            }
            found.places.entry((module, line)).or_default().push(word);
            if ask.used() {
                used.insert((module, line, word));
            }
        }
        for ((own, name), at) in self.names {
            let node = &self.nodes[at as usize];
            let holds = node.asked != Ask::default() || node.reached != Ask::default();
            if !holds || node.list.is_some() {
                continue;
            }
            match own {
                ALL => _ = found.shared.insert(name.trim_start_matches('.').to_owned()),
                own => found.own.push((own, name)),
            }
        }
        let told: HashSet<_> = used.iter().map(|(module, ..)| *module).collect();
        for (number, module) in modules.iter().enumerate() {
            if !told.contains(&number) {
                continue;
            }
            lines(&module.code, |start, _, tokens| {
                for &at in found.places.get(&(number, start)).into_iter().flatten() {
                    let raw = tokens.raw(at);
                    if !used.contains(&(number, start, at)) || !raw.starts_with('"') {
                        continue;
                    }
                    let text = raw[1..raw.len() - 1].replace("\"\"", "\"");
                    // A shorter one stands everywhere and says nothing, and a sentence is none.
                    if text.chars().count() > 2 && text.split_whitespace().count() < 4 {
                        found.texts.insert(text);
                    }
                }
                Some(())
            });
        }
        found
    }
}
