//! Local paths that a macro puts together. The words name their files and not their folders.
//!
//! `Environ("USERPROFILE") & "\Desktop\" & person & "\" & name & ".xlsx"` is one path, and only all
//! of its pieces together say which of them are folders. A variable can hold the beginning of a path
//! or some of its folders, so that the first pass collects both for the second one.
use super::{
    lex::{Syntax, Words, identifier},
    values::{HOME, Values},
};
use crate::folders::{self, FOLDER, Last, Piece};
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
};

/// What the words show in place of a text or of the value of a constant, by where that stands in
/// the code.
pub(super) type Masks = HashMap<usize, String>;

/// Where a word stands. It is good for as long as its line is read.
pub(super) fn at(raw: &str) -> usize {
    raw.as_ptr() as usize
}

/// What variables have to do with local paths, by their names in lower case.
#[derive(Default)]
pub(super) struct Routes {
    /// They can hold a path, or the beginning of one.
    pub homes: HashSet<String>,
    /// Their text can stand among the folders of one.
    pub folders: HashSet<String>,
    /// What follows where one more variable can hold a path. The first pass does not yet know what
    /// a procedure gets and what others leave in the variables of modules.
    pub links: Vec<(String, Link)>,
    pub learns: bool,
}
pub(super) enum Link {
    /// This variable can hold one, too.
    Home(String),
    /// This parameter of another procedure gets one.
    Hand(usize, usize),
    /// This variable stands among its folders.
    Among(String),
}
impl Routes {
    /// Note what follows from what an expression begins with. The second pass knows what the first
    /// one has learned.
    pub fn follow(&mut self, when: When, link: Link) {
        match (when, link) {
            (None, _) => (),
            (Some(on), Link::Home(name)) if on.is_empty() => {
                self.homes.insert(name);
            }
            (Some(on), Link::Among(name)) if on.is_empty() => {
                self.folders.insert(name);
            }
            (Some(on), link) if self.learns => self.links.push((on, link)),
            _ => (),
        }
    }
}
/// The variable that has to hold a local path so that something follows. Its name is empty where
/// that is certain, and there is none where nothing follows.
pub(super) type When = Option<String>;

/// What an expression begins with.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Lead<'t> {
    Local,
    /// A variable or a function of which nothing is known.
    Name(&'t str),
    Other,
}
impl Lead<'_> {
    pub fn when(self) -> When {
        match self {
            Self::Local => Some(String::new()),
            Self::Name(name) => Some(name.to_owned()),
            Self::Other => None,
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
fn separated(s: &str) -> bool {
    s.contains(['\\', '/', ':', '%', '~'])
}
/// Folders that belong to the person who runs the macro, by the names of Excel and of Windows.
fn personal(key: &str) -> bool {
    matches!(
        key,
        "curdir" | "specialfolders" | "getspecialfolder" | "expandenvironmentstrings"
    ) || matches!(
        key,
        "defaultfilepath" | "userlibrarypath" | "startuppath" | "altstartuppath" | "templatespath"
    )
}
/// Functions that give the text that they get, or a part of it.
fn passes(key: &str) -> bool {
    matches!(
        key,
        "trim" | "ltrim" | "rtrim" | "ucase" | "lcase" | "strconv" | "cstr" | "cvar" | "replace"
    ) || matches!(key, "left" | "right" | "mid" | "iif" | "choose" | "switch")
}

/// Whether a statement can hold a local path or a piece of one.
fn may(values: &Values, t: &Words) -> bool {
    let joins = || t.iter().any(|word| matches!(&*word.key, "&" | "+"));
    let held = |key: &str| values.home(key) || values.get(key).is_some_and(separated);
    t.iter().any(|word| match &*word.key {
        "string literal" => separated(word.raw),
        key => key == "environ" || personal(key),
    }) || joins() && t.iter().any(|word| identifier(word.raw) && held(&word.key))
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

/// Go through the texts that the code joins, also between brackets: the pieces of each one.
fn chains<'t, 'a>(t: &'t Words<'a>, each: &mut impl FnMut(&[&'t Words<'a>])) {
    let mut pieces = vec![];
    let mut i = 0;
    while i < t.len() {
        let end = value(t, i);
        let piece = &t[i..end];
        let mut inner = 0;
        while inner < piece.len() {
            if piece.key(inner) == "(" {
                chains(piece[inner..].arguments().0, each);
            }
            inner = piece.after(inner).max(inner + 1);
        }
        add(piece, &mut pieces);
        i = end;
        if matches!(t.key(i), "&" | "+") && i + 1 < t.len() {
            i += 1;
            continue;
        }
        each(&pieces);
        pieces.clear();
    }
}
/// `("C:\" & a) & b` has three pieces.
fn add<'t, 'a>(piece: &'t Words<'a>, pieces: &mut Vec<&'t Words<'a>>) {
    let inner = piece.arguments().0;
    if inner.is_empty() || piece.after(0) != piece.len() {
        pieces.push(piece);
        return;
    }
    let mut i = 0;
    let from = pieces.len();
    loop {
        let end = value(inner, i);
        add(&inner[i..end], pieces);
        match inner.key(end) {
            "&" | "+" if end + 1 < inner.len() => i = end + 1,
            "" => return,
            _ => break,
        }
    }
    pieces.truncate(from);
    pieces.push(piece);
}

enum Part<'t> {
    Text(Cow<'t, str>),
    Gap,
    Home,
}

/// What one piece gives.
fn part<'t>(values: &'t Values, t: &'t Words<'_>) -> Part<'t> {
    let t = match (t.key(0), t.key(1)) {
        ("vba" | "application", ".") => &t[2..],
        _ => t,
    };
    let args = || list(t[1..].arguments().0);
    let number = || t.raw(2).parse::<u32>().ok().filter(|_| t.len() == 4);
    match t.key(0) {
        "string literal" if t.len() == 1 => Part::Text(unquoted(t.raw(0))),
        "vbcrlf" | "vbnewline" | "vbcr" | "vblf" | "vbtab" => Part::Text("\n".into()),
        "pathseparator" => Part::Text("\\".into()),
        "chr" | "chrw" => match number().and_then(char::from_u32) {
            Some(c) => Part::Text(c.to_string().into()),
            None => Part::Gap,
        },
        "environ" => match &args()[..] {
            [name] if name.len() == 1 && name.key(0) == "string literal" => {
                match folders::of_person(&unquoted(name.raw(0))) {
                    true => Part::Home,
                    false => Part::Gap,
                }
            }
            _ => Part::Home,
        },
        _ if t.iter().any(|word| personal(&word.key)) => Part::Home,
        key if t.len() == 1 && values.get(key).is_some() => {
            Part::Text(values.get(key).unwrap_or_default().into())
        }
        // A variable, or a function of the project.
        key if values.home(key) && (t.len() == 1 || t.len() > 2 && t.after(1) == t.len()) => {
            Part::Home
        }
        key if passes(key) && t.after(1) == t.len() => {
            let skip = usize::from(matches!(key, "iif" | "choose" | "switch"));
            let mut args = args().into_iter().skip(skip);
            match args.any(|arg| leads(values, arg) == Lead::Local) {
                true => Part::Home,
                false => Part::Gap,
            }
        }
        _ => Part::Gap,
    }
}
fn parts<'t>(values: &'t Values, pieces: &[&'t Words<'_>]) -> Vec<Part<'t>> {
    pieces.iter().map(|piece| part(values, piece)).collect()
}
fn joined(parts: &[Part<'_>], last: Last) -> Vec<(usize, String)> {
    let pieces: Vec<_> = (parts.iter())
        .map(|part| match part {
            Part::Text(text) => Piece::Text(text),
            Part::Gap => Piece::Gap,
            Part::Home => Piece::Home,
        })
        .collect();
    folders::joined(&pieces, last)
}

/// The pieces of an expression that is one text as a whole.
fn pieces<'t, 'a>(t: &'t Words<'a>) -> Option<Vec<&'t Words<'a>>> {
    let (mut pieces, mut i) = (vec![], 0);
    while i < t.len() {
        let end = value(t, i);
        add(&t[i..end], &mut pieces);
        matches!(t.key(end), "" | "&" | "+").then_some(())?;
        i = end + 1;
    }
    Some(pieces)
}

/// Whether an expression gives a local path, or the beginning of one.
pub(super) fn leads<'t>(values: &'t Values, t: &'t Words<'_>) -> Lead<'t> {
    let known = || may(values, t) || t.iter().any(|word| values.home(&word.key));
    match pieces(t).filter(|_| known()) {
        Some(pieces) => lead(&pieces, &parts(values, &pieces)),
        None => Lead::Other,
    }
}
fn lead<'t>(pieces: &[&'t Words<'_>], parts: &[Part<'_>]) -> Lead<'t> {
    let mut begins = String::new();
    for (piece, part) in pieces.iter().zip(parts) {
        match part {
            Part::Home if begins.is_empty() => return Lead::Local,
            Part::Text(text) => begins.push_str(text),
            Part::Gap if begins.is_empty() => return named(piece),
            _ => break,
        }
    }
    match folders::local(&begins) && !begins.starts_with(HOME) {
        true => Lead::Local,
        false => Lead::Other,
    }
}
/// The variable or the function whose text an expression gives.
fn named<'t>(t: &'t Words<'_>) -> Lead<'t> {
    let call = t.key(1) == "(" && t.after(1) == t.len();
    match call && passes(t.key(0)) {
        true => list(t[1..].arguments().0)
            .first()
            .map_or(Lead::Other, |t| named(t)),
        false if identifier(t.raw(0)) && (call || t.len() == 1) => Lead::Name(t.key(0)),
        false => Lead::Other,
    }
}

/// What stands among folders: its texts, and the names of its variables.
fn within<'t>(t: &'t Words<'_>, texts: &mut Vec<&'t str>, names: &mut Vec<&'t str>) {
    if t.len() == 1 {
        match t.key(0) {
            "string literal" => texts.push(t.raw(0)),
            key if identifier(t.raw(0)) => names.push(key),
            _ => (),
        }
    } else if t.key(1) == "(" && t.after(1) == t.len() {
        if identifier(t.raw(0)) && !passes(t.key(0)) {
            names.push(t.key(0));
        } else if passes(t.key(0)) {
            let skip = usize::from(matches!(t.key(0), "iif" | "choose" | "switch"));
            for arg in list(t[1..].arguments().0).into_iter().skip(skip) {
                within(arg, texts, names);
            }
        }
    }
}

/// A text that stands among folders. The separators at its ends stay.
pub(super) fn hidden(text: &str) -> String {
    let parts = |c| matches!(c, '\\' | '/' | ':');
    let inner = text.trim_matches(parts);
    if !inner.contains(char::is_alphanumeric) {
        return text.to_owned();
    }
    let ahead = text.len() - text.trim_start_matches(parts).len();
    let (ahead, behind) = (&text[..ahead], &text[ahead + inner.len()..]);
    format!("{ahead}{FOLDER}{behind}")
}

/// Whether a text still names something besides folders.
pub(super) fn names(mask: &str) -> bool {
    mask.replace(FOLDER, "").contains(char::is_alphanumeric)
}

/// The masks for a text that the code joins. `among` gets the variables that hold folders of it.
fn cover(
    pieces: &[&Words<'_>],
    parts: &[Part<'_>],
    last: Last,
    masks: &mut Masks,
    among: &mut impl FnMut(&str),
) {
    for (i, text) in joined(parts, last) {
        let piece = pieces[i];
        match &parts[i] {
            Part::Text(before) => {
                let gone = text.contains(FOLDER) && !folders::local(before);
                if gone && identifier(piece.raw(0)) {
                    among(piece.key(0));
                }
                masks.insert(at(piece.raw(0)), text);
            }
            Part::Gap => {
                let (mut texts, mut names) = (vec![], vec![]);
                within(piece, &mut texts, &mut names);
                names.into_iter().for_each(&mut *among);
                for raw in texts {
                    masks.insert(at(raw), hidden(&unquoted(raw)));
                }
            }
            Part::Home => (),
        }
    }
}

/// The masks for all texts of a statement. `among` gets the variables that hold folders, and the
/// one that has to hold a path for that.
pub(super) fn masks(values: &Values, t: &Words, among: &mut impl FnMut(Lead<'_>, &str)) -> Masks {
    let mut masks = Masks::new();
    if !may(values, t) {
        return masks;
    }
    chains(t, &mut |pieces| {
        if pieces.len() == 1 && pieces[0].len() > 1 {
            return;
        }
        let mut parts = parts(values, pieces);
        let known = &mut |name: &str| among(Lead::Local, name);
        cover(pieces, &parts, Last::Unknown, &mut masks, known);
        if values.routes.learns
            && pieces.len() > 1
            && let first @ Lead::Name(_) = lead(pieces, &parts)
        {
            parts[0] = Part::Home;
            let maybe = &mut |name: &str| among(first, name);
            cover(pieces, &parts, Last::Unknown, &mut Masks::new(), maybe);
        }
    });
    masks
}

/// The masks for an expression that is a path as a whole.
pub(super) fn path(values: &Values, t: &Words, last: Last) -> Masks {
    let mut masks = Masks::new();
    if let Some(pieces) = pieces(t).filter(|_| may(values, t)) {
        let parts = parts(values, &pieces);
        cover(&pieces, &parts, last, &mut masks, &mut |_| ());
    }
    masks
}
