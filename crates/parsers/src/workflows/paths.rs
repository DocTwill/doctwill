//! Local paths that a macro puts together. The words name their files and not their folders. The
//! first pass collects the texts that the code joins and where they go. The second one writes the
//! words with what is known then about the variables in them.
use super::{
    lex::{Syntax, Token, Words, identifier},
    values::Values,
};
use crate::folders::{
    self, Change, Last,
    known::{
        Bit, Chain, Fact, Fact::*, Facts, Part, Routes, SEPARATORS, Stands, To, Who, begins,
        between, changes, place,
    },
};
use std::{borrow::Cow, collections::HashMap};

/// What the words show in place of a text or of the value of a constant, by where that stands in
/// the code.
pub(super) type Masks = HashMap<usize, String>;

/// Where a word stands. It is good for as long as its line is read.
pub(super) fn at(raw: &str) -> usize {
    raw.as_ptr() as usize
}

/// A text without its quotes.
fn unquoted(raw: &str) -> Cow<'_, str> {
    let text = raw.get(1..raw.len() - 1).unwrap_or_default();
    match text.contains('"') {
        true => text.replace("\"\"", "\"").into(),
        false => text.into(),
    }
}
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
/// Functions that give the texts that they get, or a part of them.
pub(super) fn passes(key: &str) -> bool {
    matches!(
        key,
        "trim" | "ltrim" | "rtrim" | "ucase" | "lcase" | "strconv" | "cstr" | "cvar" | "replace"
    ) || matches!(key, "left" | "right" | "mid" | "iif" | "choose" | "switch")
        || matches!(key, "array" | "split")
}
/// Those of its arguments that it can give.
pub(super) fn passed<'t, 'a>(t: &'t Words<'a>) -> Vec<&'t Words<'a>> {
    let mut all = list(t[1..].arguments().0);
    let mut at = 0;
    all.retain(|_| {
        at += 1;
        match t.key(0) {
            "array" => true,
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

/// An exact subscript can be followed without treating the contents
/// of every other entry as a folder. A cell without a named worksheet
/// stays distinct from a qualified cell on another sheet.
fn indexed(t: &Words) -> Option<String> {
    let n = t.len();
    if n < 4 || !identifier(t.raw(0)) {
        return None;
    }
    let t = if t.key(n - 2) == "." && matches!(t.key(n - 1), "value" | "value2" | "text") {
        &t[..n - 2]
    } else {
        t
    };
    let mut owner = t.key(0);
    let mut sheet = "";
    let mut at = 1;
    if matches!(owner, "sheets" | "worksheets")
        && t.key(1) == "("
        && t.key(2) == "string literal"
        && t.key(3) == ")"
        && t.key(4) == "."
    {
        sheet = t.raw(2);
        owner = t.key(5);
        at = 6;
    }
    if t.key(at) == "." && t.key(at + 1) == "item" {
        at += 2;
    }
    if t.key(at) != "(" || t.after(at) != t.len() {
        return None;
    }
    let args = t[at..].arguments().0;
    let index = if owner == "cells" && args.len() == 3 && args.key(1) == "," {
        format!(
            "{},{}",
            args.raw(0).parse::<u32>().ok()?,
            args.raw(2).parse::<u32>().ok()?
        )
    } else if args.len() == 1 {
        match args.key(0) {
            "string literal" if owner == "range" => {
                args.raw(0).replace('$', "").to_ascii_lowercase()
            }
            "string literal" => args.raw(0).to_owned(),
            _ => args.raw(0).parse::<u32>().ok()?.to_string(),
        }
    } else {
        return None;
    };
    Some(format!("\u{1}{sheet}/{owner}/{index}"))
}

/// A direct assignment to a constant subscript, or a dictionary Add
/// with a literal key. The key itself is not a value being stored.
fn binding<'t, 'a>(t: &'t Words<'a>) -> Option<(String, &'t Words<'a>)> {
    if t.key(1) == "." && t.key(2) == "add" {
        let (inner, rest) = t[3..].arguments();
        let args = if rest.is_empty() { inner } else { rest };
        if args.key(0) != "string literal" || args.key(1) != "," {
            return None;
        }
        return Some((
            format!("\u{1}/{}/{}", t.key(0), args.raw(0)),
            args[2..].first_arg(),
        ));
    }
    let at = t.position("=").filter(|&at| at >= 4)?;
    Some((indexed(&t[..at])?, &t[at + 1..]))
}

/// A list of literal sheet names may also supply folder components.
/// Only names legal on a sheet can be shown in this role.
fn sheet_names(t: &Words) -> bool {
    let valid = |name: &str| {
        !name.trim().is_empty()
            && name.chars().count() <= 31
            && !name.contains(['/', '\\', '?', '*', '[', ']', ':'])
            && !name.contains(char::is_control)
    };
    if t.key(0) != "array" || t.key(1) != "(" || t.after(1) != t.len() {
        return false;
    }
    list(t[1..].arguments().0)
        .iter()
        .all(|arg| arg.len() == 1 && arg.key(0) == "string literal" && valid(&unquoted(arg.raw(0))))
}

/// Something besides a variable that the code can fill.
struct Slot<'t> {
    owner: &'t str,
    name: &'t str,
    /// It belongs to something: `settings.Folder`, `Module1.Folder`, `.Folder`. To what does not
    /// matter, but for the members that all files and sheets have.
    member: bool,
    /// It is an entry of that: `folders(1)`, `names.Item("a")`, `list!a`.
    entry: bool,
}
impl<'t> Slot<'t> {
    fn of(t: &'t Words) -> Option<Self> {
        let mut slot = Self {
            owner: "",
            name: "",
            member: false,
            entry: false,
        };
        let mut i = 0;
        if identifier(t.raw(0)) {
            slot.name = t.key(0);
            i = 1;
        }
        while i < t.len() {
            let next = t.key(i + 1);
            match t.key(i) {
                "(" => {
                    slot.entry = true;
                    i = t.after(i);
                    continue;
                }
                "!" if !next.is_empty() => slot.entry = true,
                "." if matches!(next, "item" | "items" | "keys") => slot.entry = true,
                // What stands in the field of a form.
                "." if matches!(next, "value" | "text") => (),
                "." if identifier(t.raw(i + 1)) => {
                    slot = Self {
                        owner: slot.name,
                        name: next,
                        member: true,
                        entry: false,
                    };
                }
                _ => return None,
            }
            i += 2;
        }
        let cells = matches!(slot.name, "range" | "cells" | "offset" | "rows" | "columns");
        let whose = slot.member && usual(slot.name) && slot.owner.is_empty();
        (!slot.name.is_empty() && !cells && !whose).then_some(slot)
    }
    /// Its name among those of the variables. The one of a member has a dot before it.
    fn known(&self) -> Cow<'t, str> {
        match self.member {
            true => member(self.owner, self.name).into(),
            false => self.name.into(),
        }
    }
}
/// Members of files, folders and sheets.
fn usual(name: &str) -> bool {
    matches!(
        name,
        "name" | "path" | "fullname" | "title" | "caption" | "description" | "subject" | "address"
    )
}
pub(super) fn member(owner: &str, name: &str) -> String {
    format!("{}.{name}", if usual(name) { owner } else { "" })
}
/// The name of a variable or of a member that gets a text as a whole.
pub(super) fn filled<'t>(t: &'t Words) -> Option<Cow<'t, str>> {
    let slot = Slot::of(t).filter(|slot| !slot.entry)?;
    Some(slot.known())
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
pub(super) fn deep(t: &Words) -> bool {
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
    Name(Cow<'t, str>),
    /// A function that passes on what it gets: the variables, and whether a local path begins there.
    Passed(Vec<Cow<'t, str>>, bool),
    /// One that cuts the path in a variable at its separators.
    Cut(Vec<Cow<'t, str>>),
    Home,
    Above,
    /// The folder of the workbook.
    Own,
    Gap,
}
fn look<'t>(values: &'t Values, t: &'t Words<'_>) -> Seen<'t> {
    let t = match (t.key(0), t.key(1)) {
        ("vba" | "application", ".") => &t[2..],
        _ => t,
    };
    let args = || list(t[1..].arguments().0);
    let number = || t.raw(2).parse::<u32>().ok().filter(|_| t.len() == 4);
    let call = || {
        let end = t.after(1);
        // `Split(all, ";")(0)`
        let entry = matches!(t.key(0), "split" | "array") && t.key(end) == "(";
        t.len() > 2 && (end == t.len() || entry && t.after(end) == t.len())
    };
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
                match folders::of_system(&unquoted(name.raw(0))) {
                    true => Seen::Home,
                    false => Seen::Gap,
                }
            }
            _ => Seen::Home,
        },
        "thisworkbook" | "activeworkbook" | "activedocument" | "currentproject"
            if t.len() == 3 && t.key(2) == "path" =>
        {
            Seen::Own
        }
        _ if t.iter().any(|word| closed(&word.key)) => Seen::Above,
        _ if t.iter().any(|word| personal(&word.key)) => Seen::Home,
        key if passes(key) && call() => {
            let (mut names, mut home) = (vec![], false);
            for arg in passed(t) {
                let seen = all(values, &pieces(arg));
                for seen in seen.iter().flatten() {
                    match seen {
                        Seen::Name(name) => names.push(name.clone()),
                        Seen::Known(name, _) => names.push((*name).into()),
                        Seen::Passed(more, _) => names.extend(more.iter().cloned()),
                        _ => (),
                    }
                }
                home |= begins(&parts(values, seen));
            }
            let slash = |sign| match look(values, sign) {
                Seen::Text(sign) => sign.contains(SEPARATORS),
                Seen::Known(_, sign) => sign.contains(SEPARATORS),
                _ => false,
            };
            match key == "split" && !home && args().get(1).is_some_and(|sign| slash(sign)) {
                true => Seen::Cut(names),
                false => Seen::Passed(names, home),
            }
        }
        key if word(key) => Seen::Gap,
        key if t.len() == 1 && identifier(t.raw(0)) => match values.get(key) {
            Some(text) => Seen::Known(key, text),
            None => Seen::Name(key.into()),
        },
        _ => match indexed(t) {
            Some(name) => Seen::Name(name.into()),
            None => match Slot::of(t) {
                Some(slot) => Seen::Name(slot.known()),
                None => Seen::Gap,
            },
        },
    }
}

/// The same for all pieces of a text. Nothing stands for the separator that `BuildPath` adds.
fn all<'t>(values: &'t Values, pieces: &[&'t Words<'_>]) -> Vec<Option<Seen<'t>>> {
    let look = |piece: &&'t Words| (!piece.is_empty()).then(|| look(values, piece));
    pieces.iter().map(look).collect()
}

/// Whether all of a text is known, and that it is no local path.
pub(super) fn other(values: &Values, t: &Words) -> bool {
    let mut whole = String::new();
    let parts = parts(values, all(values, &pieces(t)));
    let known = parts.iter().all(|part| match part {
        Part::Text(text) => {
            whole.push_str(text);
            true
        }
        Part::Value(_) => false,
    });
    known && !folders::opens(&whole)
}

fn parts<'t>(values: &Values, all: Vec<Option<Seen<'t>>>) -> Vec<Part<'t>> {
    let part = |seen| match seen {
        Seen::Text(text) => Part::Text(text),
        Seen::Known(_, text) => Part::Text(text.into()),
        Seen::Name(name) => values.facts(&name).into(),
        Seen::Passed(_, true) | Seen::Home => Part::HOME,
        Seen::Passed(..) | Seen::Cut(_) | Seen::Gap => Part::GAP,
        Seen::Above => Part::ABOVE,
        Seen::Own => Part::OWN,
    };
    between(all.into_iter().map(|seen| seen.map(part)))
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
    let members = values.members();
    t.iter().enumerate().any(|(i, word)| match &*word.key {
        "string literal" => word.raw.contains(['\\', '/', ':', '~', '%']),
        _ if !word.raw.starts_with(char::is_alphabetic) => false,
        key if members && i > 0 && t.key(i - 1) == "." => {
            let owner = i.checked_sub(2).map_or("", |at| t.key(at));
            personal(key) || !values.facts(&member(owner, key)).is_empty()
        }
        key => key == "environ" || personal(key) || !values.facts(key).is_empty(),
    })
}

/// The masks for all texts of a statement.
pub(super) fn masks(values: &Values, t: &Words) -> Masks {
    let mut masks = Masks::new();
    if deep(t) {
        return masks;
    }
    if let Some((name, value)) = binding(t) {
        let facts = values.facts(&name);
        if !facts.is_empty() {
            masks.extend(given(values, value, facts));
        }
    }
    if !may(values, t) {
        return masks;
    }
    let tells = |word: &Token| {
        matches!(
            &*word.key,
            "msgbox" | "inputbox" | "raise" | "statusbar" | "popup"
        )
    };
    let stands = match t.iter().any(tells) {
        true => Stands::Told,
        false => Stands::Alone,
    };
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
        mask(values, pieces, &parts, stands, Last::Unknown, &mut masks);
    });
    commands(t, &mut |fact, t| {
        masks.extend(given(values, t, fact.into()))
    });
    // The names in the list of a loop stand where its variable does.
    if let Some((name, list)) = through(t) {
        let facts = values.facts(name);
        if !(facts.has(Sheet) && sheet_names(list)) {
            masks.extend(given(values, list, facts));
        }
    }
    masks
}
/// The variable of a loop and what it goes through.
fn through<'t, 'a>(t: &'t Words<'a>) -> Option<(&'t str, &'t Words<'a>)> {
    let each = t.key(0) == "for" && t.key(1) == "each" && t.key(3) == "in";
    each.then(|| (t.key(2), &t[4..]))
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

/// Keep the texts that a statement joins.
fn keep(values: &Values, pieces: &[&Words], to: To, routes: &mut Routes) {
    let owned = |names: Vec<Cow<str>>| names.into_iter().map(Cow::into_owned).collect();
    let bit = |seen| match seen {
        None => Bit::Slash,
        Some(Seen::Text(text)) => Bit::Text(text.into_owned()),
        Some(Seen::Known(name, text)) => Bit::Known(name.to_owned(), routes.text(text)),
        Some(Seen::Name(name)) => Bit::Names(vec![name.into_owned()]),
        Some(Seen::Passed(names, false)) if !names.is_empty() => Bit::Names(owned(names)),
        Some(Seen::Cut(names)) => Bit::Cut(owned(names)),
        Some(Seen::Passed(_, true) | Seen::Home) => Bit::Home,
        Some(Seen::Above) => Bit::Above,
        Some(Seen::Own) => Bit::Own,
        Some(Seen::Passed(..) | Seen::Gap) => Bit::Gap,
    };
    let bits = all(values, pieces).into_iter().map(bit).collect();
    routes.keep(Chain { bits, to });
}

/// Collect what a statement says about the variables in its texts.
pub(super) fn collect(values: &Values, t: &Words, routes: &mut Routes) {
    let joins = |word: &Token| matches!(&*word.key, "&" | "+" | "buildpath");
    let joins = t.iter().any(joins);
    if deep(t) {
        return;
    }
    if let Some((name, value)) = binding(t) {
        learn(values, value, Who::Name(name), routes);
    }
    for call in t.windows(4) {
        if let Some(index) = indexed(call)
            && let Some(slot) = Slot::of(call)
            && slot.entry
        {
            // A single expression can assign all entries of a list.
            // Keep its relationship to the list for that case.
            routes.keep(Chain {
                bits: vec![Bit::Names(vec![slot.known().into_owned()])],
                to: To::Who(Who::Name(index)),
            });
        }
        if matches!(call.key(0), "sheets" | "worksheets")
            && call.key(1) == "("
            && identifier(call.raw(2))
            && call.key(3) == ")"
        {
            routes.add(Sheet.into(), call.key(2));
        }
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
            routes.add(Folder.into(), &name);
        }
    };
    if joins {
        chains(t, &mut each);
    }
    commands(t, &mut |fact, t| {
        let name = match look(values, t) {
            Seen::Name(name) => name,
            Seen::Known(name, _) => name.into(),
            _ => return keep(values, &pieces(t), To::Command(fact.into()), routes),
        };
        routes.add(fact.into(), &name);
    });
    if let Some((name, list)) = through(t) {
        learn(values, list, Who::Name(name.to_owned()), routes);
    }
}

/// Collect what goes to a member of something and into a list. Of a list nothing says which entry
/// the code takes, so what it does with one is not said about the others.
pub(super) fn fills(values: &Values, t: &Words, routes: &mut Routes) {
    let adds = |at: &usize| *at > 1 && t.key(at - 1) == ".";
    let (slot, entry, texts) = if let Some(at) = t.position("=").filter(|&at| at > 1) {
        (Slot::of(&t[..at]), false, vec![&t[at + 1..]])
    } else if let Some(at) = t.position("add").filter(adds) {
        let (args, rest) = t[at + 1..].arguments();
        let args = if args.is_empty() { rest } else { args };
        (Slot::of(&t[..at - 1]), true, list(args))
    } else {
        return;
    };
    let Some(slot) = slot else {
        return;
    };
    for text in texts {
        let name = slot.known().into_owned();
        match entry || slot.entry {
            true if !deep(text) => keep(values, &pieces(text), To::Entry(name), routes),
            true => (),
            false => {
                // The property of a class can have such a name, too.
                if slot.member && usual(slot.name) {
                    let name = format!(".{}", slot.name);
                    learn(values, text, Who::Name(name), routes);
                }
                learn(values, text, Who::Name(name), routes);
            }
        }
    }
}

/// Collect what is said by the text of an expression that goes to a variable or to a parameter.
pub(super) fn learn(values: &Values, t: &Words, to: Who, routes: &mut Routes) {
    let number = |raw: &str| raw.starts_with(|c: char| c.is_ascii_digit());
    if t.len() == 1 && (word(t.key(0)) || number(t.raw(0))) || deep(t) {
        return;
    }
    keep(values, &pieces(t), To::Who(to), routes);
}

/// `files.Folder = "C:\Plans"` gives this text to the property.
pub(super) fn property(name: &str, value: &str, routes: &mut Routes) {
    if routes.learns {
        let bits = vec![Bit::Names(vec![format!(".{name}")])];
        let to = To::Who(Who::Name(value.to_owned()));
        routes.keep(Chain { bits, to });
    }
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
/// Whether a method with this name can be one of the project, whatever it belongs to. Lists, files
/// and books have the others.
pub(super) fn own(key: &str) -> bool {
    !matches!(
        key,
        "add" | "item" | "exists" | "remove" | "find" | "replace" | "copy" | "delete" | "save"
    ) && !matches!(key, "run" | "execute" | "write" | "writeline" | "writetext")
        && takes(key).is_empty()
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
        if key == "filename" && t.key(i + 1) == ":=" {
            found(File, t[i + 2..].first_arg());
        }
        let takes = takes(key);
        if takes.is_empty() && !matches!(key, "dir" | "add" | "insert") || t.key(i + 1) == ":=" {
            continue;
        }
        let args = match t.key(i + 1) {
            "(" => t[i + 1..].arguments().0,
            _ => t.get(i + 1..).unwrap_or_default(),
        };
        for &(place, fact) in takes {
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
