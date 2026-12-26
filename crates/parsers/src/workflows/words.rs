//! The expressions of a macro in words: what it tests, how far it counts and what it writes.
//!
//! A part without words of its own stands as the code writes it, `rs.Fields(“state”)`, which claims
//! nothing about it. Nothing is calculated. Texts pass the same filter as everywhere else. One text
//! or name that has to stay private leaves the whole expression untold, and then the step says no
//! more than that there is a condition or a write.
use super::{
    analysis::Symbols,
    lex::{Syntax, Token, Words, identifier, numeral},
    paths::{self, Masks},
    places::{Context, Held, Place, Places},
    values::{GAP, HOME, OWN, asked, clean, plain, private, public, safe, safe_formula, shows},
};
use crate::folders::{
    self, Last,
    known::{self, Facts},
};
use regex::Regex;
use std::{borrow::Cow, collections::HashSet, sync::LazyLock};

/// Bytes of one expression. A longer one explains nothing. Formulas of cells have the same bound.
const LONG: usize = 700;
/// Bytes of one text in it.
const QUOTE: usize = 400;
/// Brackets and arguments inside of each other.
const DEPTH: usize = 24;

/// What `Intersect` gives. It is nearly always compared with nothing, which has better words.
const SHARED: &str = "the cells of ";
const AND: &str = " that are also in ";

/// How loosely the parts of an expression hold together.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Level {
    /// A name, a number or something between brackets.
    Atom,
    Power,
    Product,
    Sum,
    Join,
    /// Words with a place or a number behind them, such as `x rounded to 2 decimals`.
    Where,
    Test,
    And,
    Or,
    Choice,
}

#[derive(Clone, Debug)]
struct Said {
    text: String,
    level: Level,
    /// The opposite, for something that is true or false.
    not: Option<String>,
    /// It can only be true or false, but it is no comparison.
    flag: bool,
    /// The value of a cell as it stands there, which can be empty.
    plain: bool,
}

fn said(text: impl Into<String>, level: Level) -> Option<Said> {
    let text = text.into();
    (text.len() <= LONG).then_some(Said {
        text,
        level,
        not: None,
        flag: false,
        plain: false,
    })
}
fn atom(text: impl Into<String>) -> Option<Said> {
    said(text, Level::Atom)
}
fn test(text: String, not: String) -> Option<Said> {
    let mut said = said(text, Level::Test)?;
    said.not = Some(not);
    Some(said)
}

impl Said {
    /// The text, between brackets where it is looser than the place allows.
    fn within(self, most: Level) -> String {
        let said = self.value();
        match said.level > most {
            true => format!("({})", said.text),
            false => said.text,
        }
    }
    /// What is true or false, as something that a cell can hold.
    fn value(self) -> Said {
        match self.not {
            Some(_) => Said {
                text: format!("whether {}", self.text),
                level: Level::Choice,
                not: None,
                flag: true,
                plain: false,
            },
            None => self,
        }
    }
    /// The words behind `if`. A number counts as true unless it is 0.
    fn condition(self) -> Said {
        if self.not.is_some() {
            return self;
        }
        let flag = self.flag;
        let x = self.within(Level::Where);
        let (text, not) = match flag {
            true => (format!("{x} is true"), format!("{x} is not true")),
            false => (
                format!("{x} is true or not 0"),
                format!("{x} is false or 0"),
            ),
        };
        Said {
            text,
            level: Level::Test,
            not: Some(not),
            flag,
            plain: false,
        }
    }
    /// `Not` turns every bit of a number, so that only a comparison or a flag has an opposite.
    fn opposite(self) -> Option<Said> {
        if self.not.is_none() && !self.flag {
            return None;
        }
        let said = self.condition();
        test(said.not?, said.text)
    }
}

/// How strongly VBA binds an operator, and whether it stands between two values.
fn strength(key: &str) -> Option<u8> {
    Some(match key {
        "xor" => 3,
        "or" => 4,
        "and" => 5,
        "=" | "<>" | "<" | ">" | "<=" | ">=" | "like" | "is" => 7,
        "&" => 8,
        "+" | "-" => 9,
        "mod" => 10,
        "\\" => 11,
        "*" | "/" => 12,
        "^" => 14,
        _ => return None,
    })
}
const NOT: u8 = 6;
const SIGN: u8 = 13;

/// Names that the language or Excel gives to a value.
fn constant(key: &str) -> Option<&'static str> {
    Some(match key {
        "true" => "true",
        "false" => "false",
        "empty" => "an empty value",
        "null" => "Null",
        "nothing" => "nothing",
        "vbnullstring" => "empty text",
        "vbcrlf" | "vbnewline" | "vbcr" | "vblf" => "a line break",
        "vbtab" => "a tab",
        "date" => "today's date",
        "now" => "the date and time now",
        "time" => "the time now",
        "timer" => "the seconds since midnight",
        "vbsunday" => "Sunday",
        "vbmonday" => "Monday",
        "vbtuesday" => "Tuesday",
        "vbwednesday" => "Wednesday",
        "vbthursday" => "Thursday",
        "vbfriday" => "Friday",
        "vbsaturday" => "Saturday",
        "vbyes" => "Yes",
        "vbno" => "No",
        "vbok" => "OK",
        "vbcancel" => "Cancel",
        _ => return None,
    })
}

/// Something without words of its own: its names as the code writes them, the cells or the sheet that
/// it belongs to, and the variables in all that.
#[derive(Clone, Default)]
pub(super) struct Thing {
    names: String,
    of: Option<String>,
    uses: Vec<String>,
    /// What kind of a thing of another program it is.
    pub kind: Option<Held>,
}
impl Thing {
    pub fn words(&self) -> String {
        match &self.of {
            Some(of) if self.names.is_empty() => of.clone(),
            Some(of) => format!("{} of {of}", self.names),
            None => self.names.clone(),
        }
    }
    /// What an expression asks it for. To show a dialog gives the answer of the user.
    fn gives(&self) -> String {
        match &self.of {
            Some(of) if of.starts_with(DIALOG) && self.names.eq_ignore_ascii_case("show") => {
                format!("the answer to {of}")
            }
            _ => self.words(),
        }
    }
    /// The words without the last member: `pt.PivotCache` for `pt.PivotCache.Refresh`.
    pub fn without(&self, last: &str) -> Option<String> {
        let end = self.names.len().checked_sub(last.len())?;
        if !self.names.get(end..)?.eq_ignore_ascii_case(last) {
            return None;
        }
        match (self.names[..end].strip_suffix('.'), &self.of) {
            (Some(names), Some(of)) => Some(format!("{names} of {of}")),
            (Some(names), None) => Some(names.to_owned()),
            (None, of) => of.clone().filter(|_| end == 0),
        }
    }
    /// Many arguments say little where the thing is named again and again.
    pub fn shorten(&mut self) {
        if self.names.len() <= 60 {
            return;
        }
        let (mut depth, mut quoted) = (0, false);
        self.names.retain(|c| {
            quoted = quoted && c != '”' || c == '“';
            let inside = quoted || c == '”';
            depth += i32::from(c == '(' && !inside);
            let outside = depth == 0;
            depth -= i32::from(c == ')' && !inside);
            outside
        });
    }
}

pub(super) struct Teller<'a> {
    pub places: &'a Places,
    pub context: &'a Context,
    pub symbols: &'a Symbols,
    pub module: &'a str,
    /// The variables that the words name, in lower case.
    pub used: HashSet<String>,
    /// One of the other names that stand there as in the code has to stay private.
    kept: bool,
    /// Only the capitals of a variable say that it may hold a password: `gmailPw`, `passCount`.
    doubt: bool,
    /// Something has to stay untold, so that no other words are tried around it.
    lost: bool,
    /// All texts in quotes, one behind the other. The code may have cut a word into pieces. Where
    /// something else stands between them, there is a gap.
    quotes: String,
    /// The same as the words show them, for a path.
    told: String,
    /// What they show in place of the texts of a path, besides what holds for the whole line.
    pub masks: Masks,
    texts: usize,
    /// What the texts are parts of.
    pub built: Built,
    /// How often the words name something that people type.
    typed: usize,
    /// The condition shows nothing but names, so that it may name a password.
    bare: bool,
}

type Told = Option<Said>;

impl<'a> Teller<'a> {
    pub fn new(
        places: &'a Places,
        context: &'a Context,
        symbols: &'a Symbols,
        module: &'a str,
    ) -> Self {
        Self {
            places,
            context,
            symbols,
            module,
            used: HashSet::new(),
            kept: false,
            doubt: false,
            lost: false,
            quotes: String::new(),
            told: String::new(),
            masks: Masks::new(),
            texts: 0,
            built: Built::Words,
            typed: 0,
            bare: false,
        }
    }
    /// A name stands in the words as in the code.
    fn names(&mut self, name: &str) {
        let values = &self.places.values;
        self.kept = self.kept || values.private(name) || values.secret(&name.to_lowercase());
    }
    /// So does a variable.
    fn uses(&mut self, raw: &str, key: &str) {
        self.doubt = self.doubt || self.places.values.private(raw);
        self.used.insert(key.to_owned());
    }
    /// Whether the words may be shown as a whole. One name or text that has to stay private hides
    /// everything beside it, because what stands there can be the secret.
    pub fn open(&self, text: &str) -> bool {
        let values = &self.places.values;
        let hidden = |name: &String| {
            name != super::analysis::ACTIVE && (values.private(name) || values.secret(name))
        };
        self.built.shows(&self.quotes, &self.told, self.texts < 2)
            && (self.bare || !self.kept && !self.used.iter().any(hidden))
            && !(self.doubt && shows(text))
    }

    /// An expression as a value.
    pub fn say(&mut self, t: &Words) -> Option<String> {
        Some(self.all(t, 0)?.value().text)
    }
    /// The same where more words follow directly.
    pub fn part(&mut self, t: &Words) -> Option<String> {
        Some(self.all(t, 0)?.within(Level::Where))
    }
    /// An expression as a condition, for the word `if`.
    pub fn test(&mut self, t: &Words) -> Option<String> {
        self.bare = self.only_names(t);
        self.tested(t)
    }
    fn tested(&mut self, t: &Words) -> Option<String> {
        Some(self.all(t, 0)?.condition().text)
    }
    /// Whether a condition only asks if something private is there or compares it with another
    /// name: `apiKey = ""`, `Len(pw) = 0`, `typed <> password`. Beside it stands no text, no number
    /// and no constant, which could say what the password is.
    fn only_names(&self, t: &Words) -> bool {
        let values = &self.places.values;
        let ends = |at: usize| matches!(t.key(at), "" | ")" | "and" | "or");
        let field = |at: usize| t.key(at) == "." && matches!(t.key(at + 1), "value" | "text");
        let shows = |word: &Token| match &*word.key {
            "string literal" => word.raw != "\"\"",
            "date literal" | "bracket" => true,
            key if identifier(word.raw) => values.constants.contains_key(key),
            key => key != "0" && key.starts_with(|c: char| c.is_ascii_digit()),
        };
        // A name with what belongs to it, and where it ends.
        let name = |at: usize| {
            let form = usize::from(t.key(at) == "me" && t.key(at + 1) == ".") * 2;
            let end = at + form + 1;
            identifier(t.raw(end - 1)).then_some(end + if field(end) { 2 } else { 0 })
        };
        let alone = |at: usize| {
            let (mut start, mut end) = (at, at + 1 + if field(at + 1) { 2 } else { 0 });
            if start > 1 && t.key(start - 1) == "." && t.key(start - 2) == "me" {
                start -= 2;
            }
            let mut long = false;
            while start > 1 && t.key(start - 1) == "(" && t.key(end) == ")" {
                match t.key(start - 2) {
                    "trim" if !long => {}
                    "len" if !long => long = true,
                    "isempty" | "isnull" if !long => return true,
                    _ => return false,
                }
                (start, end) = (start - 2, end + 1);
            }
            let before = start == 0 || matches!(t.key(start - 1), "(" | "and" | "or" | "not");
            let same = matches!(t.key(end), "=" | "<>");
            if long {
                return (same || t.key(end) == ">") && t.key(end + 1) == "0" && ends(end + 2);
            }
            let nothing = t.raw(end + 1) == "\"\"" || t.key(end + 1) == "vbnullstring";
            let other = |at: usize| t.key(at) != "(" && name(at).is_some_and(ends);
            before && same && (nothing && ends(end + 2) || other(end + 1))
                || before && t.key(end) == "is" && t.key(end + 1) == "nothing" && ends(end + 2)
                || same_before(t, start) && ends(end)
        };
        let private = |at: usize| {
            identifier(t.raw(at))
                && (values.private(t.raw(at)) && !super::values::predicate(t.raw(at))
                    || values.secret(t.key(at)))
        };
        !t.iter().any(shows) && (0..t.len()).filter(|&at| private(at)).all(alone)
    }
    /// What `Select Case` compares with its entries.
    pub fn subject(&mut self, t: &Words) -> Option<String> {
        let subject = self.all(t, 0)?.within(Level::Where);
        (self.typed == 0 || !self.places.login).then_some(subject)
    }
    /// What the subject has to be for the entries of one `Case`.
    pub fn cases(&mut self, x: &str, t: &Words) -> Option<String> {
        let mut names = x.split(|c: char| !c.is_alphanumeric() && c != '_');
        self.doubt = self.doubt || names.any(|name| self.places.values.private(name));
        let (mut values, mut tests) = (vec![], vec![]);
        for entry in list(t) {
            // `Select Case True` takes the first condition that holds.
            if x == "true" {
                tests.push(self.tested(entry)?);
            } else if entry.key(0) == "is" {
                let right = self.all(&entry[2..], 0)?;
                tests.push(compare(entry.key(1), x, right)?.text);
            } else if let Some(at) = entry.position("to") {
                let (a, b) = (self.all(&entry[..at], 0)?, self.all(&entry[at + 1..], 0)?);
                let (a, b) = (a.within(Level::Join), b.within(Level::Join));
                tests.push(format!("{x} is from {a} to {b}"));
            } else {
                let right = self.all(entry, 0)?;
                values.push(match right.text.as_str() {
                    "empty text" => "empty".into(),
                    _ => right.within(Level::Join),
                });
            }
        }
        if let Some(last) = values.pop() {
            let words = match values.is_empty() {
                true => last,
                false => format!("{} or {last}", values.join(", ")),
            };
            tests.insert(0, format!("{x} is {words}"));
        }
        (!tests.is_empty()).then(|| tests.join(" or "))
    }

    fn all(&mut self, t: &Words, depth: usize) -> Told {
        let left = self.places.work.get().checked_sub(t.len())?;
        self.places.work.set(left);
        self.gap();
        let told = self.expression(t, 0, depth);
        self.gap();
        let (said, n) = told?;
        (n == t.len() && n > 0).then_some(said)
    }

    fn gap(&mut self) {
        for texts in [&mut self.quotes, &mut self.told] {
            if !texts.ends_with(GAP) {
                texts.push(GAP);
            }
        }
    }
    /// The text goes to a variable or to a parameter of which this is known.
    pub fn goes_to(&mut self, facts: Facts, t: &Words) {
        if !facts.is_empty() {
            self.masks = paths::given(&self.places.values, t, facts);
        }
    }
    /// What the words show in place of a text or of the value of a constant.
    fn masked(&self, raw: &str) -> Option<&str> {
        let at = paths::at(raw);
        let mask = self.masks.get(&at).or_else(|| self.places.masks.get(&at));
        mask.map(String::as_str)
    }

    fn expression(&mut self, t: &Words, least: u8, depth: usize) -> Option<(Said, usize)> {
        if depth > DEPTH {
            return None;
        }
        let before = self.typed;
        let (mut left, mut i) = self.operand(t, depth)?;
        while let Some(strong) = strength(t.key(i)).filter(|&s| s >= least) {
            let between = self.typed;
            let (mut right, n) = self.expression(&t[i + 1..], strong + 1, depth + 1)?;
            // Of a long text its beginning says what it is.
            if t.key(i) == "&" && left.text.len() + right.text.len() + 8 > LONG {
                if !left.text.ends_with(MORE) {
                    left.text.push_str(MORE);
                }
                i += 1 + n;
                continue;
            }
            // What people type where a macro speaks of a password is compared with one.
            if self.places.login && matches!(t.key(i), "=" | "<>" | "like") {
                let typed = [
                    (between > before, &mut right),
                    (self.typed > between, &mut left),
                ];
                for (typed, other) in typed {
                    let digits = other.text.bytes().all(|c| c.is_ascii_digit());
                    if typed && (other.text.contains('“') || digits && other.text.len() > 2) {
                        *other = atom("a text that is not shown")?;
                    }
                }
            }
            left = pair(t.key(i), left, right)?;
            i += 1 + n;
        }
        Some((left, i))
    }

    fn operand(&mut self, t: &Words, depth: usize) -> Option<(Said, usize)> {
        // A password that the macro hands on.
        if self.places.values.hides(t.raw(0)) {
            let number = |at: usize| numeral(t.raw(at));
            let n = match t.key(1) {
                "." if number(0) && number(2) => 3,
                _ => 1 + usize::from(t.key(0) == "&"),
            };
            self.gap();
            return Some((atom("a value that is not shown")?, n));
        }
        if t.key(0) == "string literal" {
            let text = self.built.quoted(t.raw(0))?;
            if self.places.values.kept.tells(&text) {
                return None;
            }
            self.quotes.push_str(&text);
            self.texts += 1;
            let text = match self.masked(t.raw(0)) {
                // Without the marks of a page a text is not the one that the mask is for.
                Some(_) if text.len() + 2 != t.raw(0).len() && self.built == Built::Words => {
                    folders::text(&text).into_owned()
                }
                Some(mask) => mask.to_owned(),
                None => text,
            };
            if self.built.last().is_some() {
                self.told.push_str(&text);
            }
            return Some((atom(shown(&text))?, 1));
        }
        self.gap();
        let mut found = self.other(t, depth);
        // One of several things that a call gives: `Split(line, ";")(2)`.
        while let Some((said, n)) = &found
            && t.key(*n) == "("
            && t.key(*n - 1) == ")"
        {
            let entry = self.entry(said, t[*n..].arguments().0, depth);
            found = entry.map(|entry| (entry, t.after(*n)));
        }
        self.gap();
        if found.as_ref().is_some_and(|(_, n)| self.folder(&t[..*n])) {
            self.quotes.push(OWN);
        }
        found
    }
    /// Whether an operand is the folder of the workbook, or one that Windows names.
    fn folder(&self, t: &Words) -> bool {
        matches!(t.key(0), "environ" | "curdir")
            || t.len() == 3 && t.key(0) == "activeworkbook" && t.key(2) == "path"
            || t.len() < 4
                && (self.places.values.expression(t, true))
                    .is_some_and(|value| value.starts_with(HOME))
    }
    /// What people answer in a dialog for files, with the kinds of files, the title and the name
    /// that they see there. `at` is where these three stand in the call.
    fn dialog(&mut self, text: &str, join: &str, t: &Words, at: [usize; 3], depth: usize) -> Told {
        let mut text = text.to_owned();
        // `Text (*.txt), *.txt, All files (*.*), *.*` has a pattern behind each kind. Only a text
        // that stands there is looked at: a constant can hold what has to stay private.
        let kinds = t.arg("filefilter", at[0]);
        let typed = (kinds.iter()).all(|word| matches!(&*word.key, "string literal" | "&"));
        let kinds = typed.then(|| self.places.values.text(kinds)).flatten();
        let kinds = kinds.filter(|kinds| public(kinds));
        let parts: Vec<_> = (kinds.iter()).flat_map(|kinds| kinds.split(',')).collect();
        let kinds: Vec<_> = (parts.chunks(2))
            .filter(|kind| !kind.iter().any(|part| part.contains("*.*")))
            .map(|kind| kind[0].trim())
            .filter(|kind| !kind.is_empty())
            .take(KINDS)
            .map(|kind| format!("“{kind}”"))
            .collect();
        if !kinds.is_empty() {
            text = format!("{text} {join} {}", kinds.join(" or "));
        }
        if let Some(title) = self.aside(t.arg("title", at[1]), depth) {
            text = format!("{text} in the dialog {title}");
        }
        if let Some(name) = self.aside(t.arg("initialfilename", at[2]), depth) {
            text = format!("{text} (by default {name})");
        }
        said(text, Level::Where)
    }
    /// Words that may be missing. Where there are none for `t` or where they show something
    /// private, the sentence goes on without them.
    fn aside(&mut self, t: &Words, depth: usize) -> Option<String> {
        let mut own = Teller::new(self.places, self.context, self.symbols, self.module);
        let said = own.all(t, depth + 1)?.within(Level::Join);
        (own.open(&said) && !own.lost).then_some(())?;
        self.gap();
        self.quotes.push_str(&own.quotes);
        self.gap();
        self.texts += own.texts;
        self.typed += own.typed;
        self.used.extend(own.used);
        self.doubt = self.doubt || own.doubt;
        Some(said)
    }
    /// One entry of a list that an expression gives. The code counts the parts of a text from 0.
    fn entry(&mut self, list: &Said, at: &Words, depth: usize) -> Told {
        (at.position(",").is_none() && !at.is_empty()).then_some(())?;
        let which = self.all(at, depth + 1)?.within(Level::Where);
        let text = &list.text;
        let mut entry = match (which.parse::<usize>(), text.strip_prefix(PARTS)) {
            (Ok(n), Some(rest)) => said(format!("part {}{rest}", n + 1), Level::Where)?,
            (_, Some(_)) => said(format!("entry {which} (from 0) of {text}"), Level::Where)?,
            _ if text.ends_with(')') && list.level == Level::Atom => {
                atom(format!("{text}({which})"))?
            }
            _ => said(format!("entry {which} of {text}"), Level::Where)?,
        };
        entry.flag = true;
        Some(entry)
    }
    /// An operand that is no text in quotes.
    fn other(&mut self, t: &Words, depth: usize) -> Option<(Said, usize)> {
        // `Now()` is the same as `Now`.
        if matches!(t.key(0), "now" | "date" | "time" | "timer")
            && t.key(1) == "("
            && t.key(2) == ")"
        {
            return Some((atom(constant(t.key(0))?)?, 3));
        }
        let digits = |at: usize| numeral(t.raw(at));
        match t.key(0) {
            "" => None,
            "+" => {
                let (x, n) = self.expression(&t[1..], SIGN, depth + 1)?;
                Some((x, n + 1))
            }
            "-" => {
                let (x, n) = self.expression(&t[1..], SIGN, depth + 1)?;
                let text = format!("−{}", x.within(Level::Power));
                Some((said(text, Level::Product)?, n + 1))
            }
            "not" => {
                let (x, n) = self.expression(&t[1..], NOT + 1, depth + 1)?;
                let plain = x.text.clone();
                let opposite = x.opposite();
                // The bits of a number are not its truth. Say what the code says.
                let said = match opposite {
                    Some(said) => said,
                    None => test(format!("not {plain}"), format!("not (not {plain})"))?,
                };
                Some((said, n + 1))
            }
            "(" => {
                let (inner, _) = t.arguments();
                Some((self.all(inner, depth + 1)?, t.after(0)))
            }
            "date literal" => Some((atom(t.raw(0).trim_matches('#'))?, 1)),
            // A number with a fraction falls into three words, or into two without a leading zero.
            "." if digits(1) => Some((atom(format!("0.{}", t.raw(1)))?, 2)),
            _ if digits(0) && t.key(1) == "." && digits(2) => {
                Some((atom(format!("{}.{}", t.raw(0), t.raw(2)))?, 3))
            }
            _ if digits(0) => Some((atom(t.raw(0))?, 1)),
            // `&HFF` is a number of the base 16.
            "&" if t.key(1).starts_with(['h', 'o'])
                && t.key(1)[1..].bytes().all(|c| c.is_ascii_hexdigit()) =>
            {
                Some((atom(format!("&{}", t.raw(1)))?, 2))
            }
            // The functions of the language, also under the name of their library.
            "vba" if t.key(1) == "." && identifier(t.raw(2)) => {
                let (said, n) = self.operand(&t[2..], depth + 1)?;
                Some((said, n + 2))
            }
            "typeof" => {
                let at = t.position("is")?;
                let what = self.all(&t[1..at], depth + 1)?.within(Level::Where);
                let mut end = at + 1;
                while t.key(end + 1) == "." {
                    end += 2;
                }
                let kind = Some(t.raw(end)).filter(|kind| identifier(kind))?;
                Some((
                    test(
                        format!("{what} is a {kind}"),
                        format!("{what} is no {kind}"),
                    )?,
                    end + 1,
                ))
            }
            _ => match self.named(t, depth) {
                None if !self.lost => {
                    let written = self.written(t, depth);
                    self.lost |= written.is_none();
                    written
                }
                named => named,
            },
        }
    }

    /// What a statement is about where that has no words of its own, and how far its names reach.
    pub fn thing(&mut self, t: &Words, depth: usize) -> Option<(Thing, usize)> {
        let place = self.places.path(t, self.context);
        let place = place.filter(|(place, _)| !place.workbook && !place.vague);
        let (mut thing, from) = if let Some((place, n)) = place {
            place.facet.is_none().then_some(())?;
            let active = place.somewhere();
            self.used.extend(place.uses.iter().cloned());
            self.used
                .extend(active.then(|| super::analysis::ACTIVE.to_owned()));
            let of = Some(place.words());
            (
                Thing {
                    of,
                    ..Thing::default()
                },
                n,
            )
        } else if t.key(0) == "." {
            (self.places.things.last()?.clone()?, 0)
        } else if let Some((dialog, n)) = picker(t) {
            let of = Some(format!("{DIALOG}{dialog}"));
            (
                Thing {
                    of,
                    ..Thing::default()
                },
                n,
            )
        } else {
            identifier(t.raw(0)).then_some(())?;
            self.names(t.raw(0));
            // Words for where the cells were would mislead after they have moved.
            if t.key(1) != "(" && !self.places.moved.contains(t.key(0)) {
                self.used.insert(t.key(0).to_owned());
            }
            let names = t.raw(0).to_owned();
            (
                Thing {
                    names,
                    ..Thing::default()
                },
                1,
            )
        };
        self.used.extend(thing.uses.iter().cloned());
        let (names, end) = self.members(thing.names, t, from, depth)?;
        if end > from {
            thing.kind = thing.kind.map(|_| Held::Foreign);
        }
        thing.names = names;
        thing.uses = self.used.iter().cloned().collect();
        (!thing.names.is_empty() || picker(t).is_some()).then_some((thing, end))
    }

    /// A part without words of its own, as the code writes it. What it gives is not claimed.
    fn written(&mut self, t: &Words, depth: usize) -> Option<(Said, usize)> {
        if t.key(0) == "." || picker(t).is_some() {
            let (thing, end) = self.thing(t, depth)?;
            let mut said = said(thing.gives(), Level::Where)?;
            said.flag = true;
            return Some((said, end));
        }
        let new = usize::from(t.key(0) == "new");
        identifier(t.raw(new)).then_some(())?;
        self.names(t.raw(new));
        if new == 0 && t.key(1) != "(" {
            self.used.insert(t.key(0).to_owned());
        }
        let (text, end) = self.members(t.raw(new).to_owned(), t, new + 1, depth)?;
        let mut said = match new {
            0 => atom(text)?,
            _ => said(format!("a new {text}"), Level::Where)?,
        };
        // Code that compares nothing asks for something that is true or false.
        said.flag = end > new + 1;
        Some((said, end))
    }

    /// Goes on with the members and arguments that stand behind `text`, from `i` on.
    fn members(
        &mut self,
        mut text: String,
        t: &Words,
        mut i: usize,
        depth: usize,
    ) -> Option<(String, usize)> {
        loop {
            match t.key(i) {
                "(" => {
                    let given = self.given(t.key(i - 1), t[i..].arguments().0, depth)?;
                    text = format!("{text}({given})");
                    i = t.after(i);
                }
                "." if identifier(t.raw(i + 1)) => {
                    let last = !matches!(t.key(i + 2), "." | "(");
                    self.typed += usize::from(last && matches!(t.key(i + 1), "value" | "text"));
                    // Its value is what everything else is asked for.
                    if !(last && t.key(i + 1) == "value" && !text.is_empty()) {
                        self.names(t.raw(i + 1));
                        text.push_str(if text.is_empty() { "" } else { "." });
                        text.push_str(t.raw(i + 1));
                    }
                    i += 2;
                }
                // A field of a database by its name.
                "!" if identifier(t.raw(i + 1)) || t.key(i + 1) == "bracket" => {
                    let name = t.raw(i + 1).trim_matches(['[', ']']);
                    public(name).then_some(())?;
                    self.names(name);
                    text = format!("{text}!{}", t.raw(i + 1));
                    i += 2;
                }
                _ => return Some((text, i)),
            }
            (text.len() <= LONG).then_some(())?;
        }
    }

    /// The arguments of a call that has no words, in their order and with the names that they have.
    fn given(&mut self, call: &str, t: &Words, depth: usize) -> Option<String> {
        let from = asked(call, t);
        let mut all = vec![];
        for (at, arg) in list(t).into_iter().enumerate() {
            let (name, value) = match arg.key(1) {
                ":=" => (format!("{} = ", arg.raw(0)), &arg[2..]),
                _ => (String::new(), arg),
            };
            let hidden = at >= from || !name.is_empty() && private(arg.raw(0));
            all.push(match value.key(0) {
                "" => name,
                "true" | "false" => name + value.raw(0),
                _ if hidden => format!("{name}a value that is not shown"),
                _ => name + &self.all(value, depth + 1)?.value().text,
            });
        }
        Some(all.join(", "))
    }

    fn named(&mut self, t: &Words, depth: usize) -> Option<(Said, usize)> {
        // Functions of the worksheet, also behind a `With` that names them.
        let mut at = 0;
        if t.key(0) == "." && self.places.functions.last() == Some(&true) {
            at = 1;
        } else {
            if t.key(0) == "application" && t.key(1) == "." {
                at = 2;
            }
            if t.key(at) == "worksheetfunction" && t.key(at + 1) == "." {
                at += 2;
            }
        }
        if at == 2 && t.key(0) == "application" {
            if let Some((place, n)) = self.places.path(t, self.context) {
                return self.cell(&place, t, n, depth);
            }
            let inner = t[3..].arguments().0;
            let end = if t.key(3) == "(" { t.after(3) } else { 3 };
            // What Excel does beside the functions of the worksheet.
            let said = match t.key(2) {
                "intersect" => self.function("Intersect", &list(inner), depth)?,
                "inputbox" => {
                    self.typed += 1;
                    let question = self.all(inner.arg("prompt", 0), depth + 1)?;
                    let question = question.within(Level::Join);
                    let start = inner.arg("default", 2);
                    let start = match start.is_empty() {
                        true => String::new(),
                        false => {
                            let start = self.all(start, depth + 1)?.within(Level::Join);
                            format!(" (by default {start})")
                        }
                    };
                    said(format!("the answer to {question}{start}"), Level::Where)?
                }
                "getopenfilename" => {
                    let text = "the file that the user picks";
                    self.dialog(text, "from", inner, [0, 2, usize::MAX], depth)?
                }
                "getsaveasfilename" => {
                    let text = "the file name that the user gives";
                    self.dialog(text, "for", inner, [1, 3, 0], depth)?
                }
                "union"
                | "run"
                | "evaluate"
                | "caller"
                | "wait"
                | "filedialog"
                | "convertformula"
                | "international"
                | "getcustomlistcontents"
                | "getcustomlistnum"
                | "executeexcel4macro"
                | "centimeterstopoints"
                | "inchestopoints"
                | "registeredfunctions"
                | "fileconverters"
                | "addcustomlist" => return None,
                name => self
                    .worksheet(name, &list(inner), depth)
                    .filter(|_| t.key(3) == "(")?,
            };
            return Some((said, end));
        }
        if at > 0 {
            if t.key(at + 1) != "(" {
                return None;
            }
            let args = list(t[at + 1..].arguments().0);
            return Some((self.worksheet(t.key(at), &args, depth)?, t.after(at + 1)));
        }
        let key = t.key(0);
        if t.key(1) == "." && t.key(3) != "(" && t.key(3) != "." {
            let name = format!("{key}.{}", t.key(2));
            if self.places.qualified.contains(&name) {
                self.uses(t.raw(2), &name);
                return Some((atom(format!("{}.{}", t.raw(0), t.raw(2)))?, 3));
            }
        }
        let declared = self.places.holds(key);
        if t.key(1) == "!" {
            return None;
        }
        self.typed += usize::from(self.places.typed.contains(key));
        // `x Is Nothing` asks about the variable, not about the cell that it holds.
        if t.key(1) == "is" && identifier(t.raw(0)) && constant(key).is_none() {
            self.uses(t.raw(0), key);
            return Some((atom(t.raw(0))?, 1));
        }
        if let Some((place, n)) = self.places.path(t, self.context) {
            return self.cell(&place, t, n, depth);
        }
        if !identifier(t.raw(0)) {
            return None;
        }
        // What stands in a field of the form, which people fill in.
        if let Some((name, at)) = self.places.control(t)
            && !matches!(t.key(at + 2), "." | "(")
        {
            let said = match t.key(at + 1) {
                "value" | "text" => Some(atom(&*name)?),
                "caption" => said(format!("the caption of {name}"), Level::Where),
                "listindex" => said(
                    format!("the index of the chosen entry of {name}"),
                    Level::Where,
                ),
                "listcount" => said(format!("the number of entries of {name}"), Level::Where),
                _ => None,
            };
            if let Some(said) = said {
                self.typed += usize::from(matches!(t.key(at + 1), "value" | "text"));
                self.uses(&name, &name.to_lowercase());
                return Some((said, at + 2));
            }
        }
        if t.key(1) == "(" {
            let (inner, args) = (t.after(1), list(t[1..].arguments().0));
            // Such a call stands as the code writes it.
            let named = |arg: &&Words| arg.is_empty() || arg.key(1) == ":=";
            let password = asked(key, t[1..].arguments().0) < args.len();
            let mut end = inner;
            while t.key(end) == "(" {
                end = t.after(end);
            }
            if t.key(end) == "." || args.iter().any(named) || password {
                return None;
            }
            if declared.is_none() && self.symbols.lookup(self.module, key).is_none() {
                self.typed += usize::from(key == "inputbox");
                return Some((self.function(t.raw(0), &args, depth)?, inner));
            }
            let called = declared.map_or_else(|| self.symbols.lookup(self.module, key), |_| None);
            let parts = args.iter().enumerate().map(|(at, arg)| {
                match called.is_some_and(|called| self.symbols.asks(called, at)) {
                    true => Some("a value that is not shown".to_owned()),
                    false => Some(self.all(arg, depth + 1)?.value().text),
                }
            });
            let parts = parts.collect::<Option<Vec<_>>>()?.join(", ");
            self.uses(t.raw(0), key);
            let text = match declared {
                Some(Held::List) => format!("the entry of {} for {parts}", t.raw(0)),
                _ => format!("{}({parts})", t.raw(0)),
            };
            let level = match declared {
                Some(Held::List) => Level::Where,
                _ => Level::Atom,
            };
            return Some((said(text, level)?, inner));
        }
        if key == "err" && t.key(1) == "." {
            match t.key(2) {
                "number" => return Some((said("the number of the error", Level::Where)?, 3)),
                "description" => return Some((atom("the error message")?, 3)),
                _ => {}
            }
        }
        if t.key(1) == "." {
            return self.member(t, declared?, depth);
        }
        if let Some(held) = declared {
            self.uses(t.raw(0), key);
            let mut said = atom(t.raw(0))?;
            said.flag = held == Held::Flag;
            return Some((said, 1));
        }
        if let Some(word) = constant(key) {
            let mut said = atom(word)?;
            said.flag = matches!(key, "true" | "false");
            return Some((said, 1));
        }
        if key == "err" && t.key(1) != "." {
            return Some((said("the number of the error", Level::Where)?, 1));
        }
        if matches!(key, "error" | "error$") && t.key(1) != "." && t.key(1) != "(" {
            return Some((atom("the error message")?, 1));
        }
        // A constant shows its value, because its name alone does not say it.
        if let Some(value) = self.places.values.constants.get(key)
            && public(value)
            && !private(t.raw(0))
            && !self.places.values.silent(key)
            && let Some(value) = self.visible(t.raw(0), value)
        {
            let number = value.bytes().all(|c| c.is_ascii_digit() || c == b'.');
            let value = match number {
                true => value.into_owned(),
                false => format!("“{value}”"),
            };
            return Some((atom(format!("{} ({value})", t.raw(0)))?, 1));
        }
        // A function without arguments. Any other name belongs to something that is not read here.
        self.symbols.lookup(self.module, key)?;
        Some((
            said(format!("the result of {}", t.raw(0)), Level::Where)?,
            1,
        ))
    }

    /// The value of a constant as the words show it. One that stands among the folders of a path has
    /// none.
    fn visible<'v>(&self, raw: &str, value: &'v str) -> Option<Cow<'v, str>> {
        match self.masked(raw) {
            Some(mask) => known::names(mask).then(|| mask.to_owned().into()),
            None => Some(folders::text(value)),
        }
    }

    /// Something that a variable gives which holds a cell, a sheet or a list.
    fn member(&mut self, t: &Words, held: Held, depth: usize) -> Option<(Said, usize)> {
        let (name, what) = (t.raw(0), t.key(2));
        if held != Held::List {
            return None;
        }
        self.uses(name, t.key(0));
        let args = list(t[3..].arguments().0);
        let end = if t.key(3) == "(" { t.after(3) } else { 3 };
        let said = match (what, &args[..]) {
            ("count", []) => said(format!("the number of entries of {name}"), Level::Where)?,
            ("keys", []) => said(format!("the keys of {name}"), Level::Where)?,
            ("items", []) => said(format!("the entries of {name}"), Level::Where)?,
            ("exists", [key]) => {
                let key = self.all(key, depth + 1)?.within(Level::Join);
                test(
                    format!("{name} has an entry for {key}"),
                    format!("{name} has no entry for {key}"),
                )?
            }
            ("item", [key]) => {
                let key = self.all(key, depth + 1)?.within(Level::Join);
                said(format!("the entry of {name} for {key}"), Level::Where)?
            }
            _ => return None,
        };
        Some((said, end))
    }

    /// Whether an expression is the value of cells, as they stand there.
    fn plain(&self, t: &Words) -> bool {
        self.places.path(t, self.context).is_some_and(|(place, n)| {
            let tail = &t[n..];
            let value = matches!((tail.key(0), tail.key(1)), (".", "value" | "value2"));
            !place.is_sheet()
                && !place.workbook
                && place.facet.is_none()
                && (tail.is_empty() || tail.len() == 2 && value)
        })
    }

    /// A property of cells or of a sheet that has no words of its own: `MergeCells of Data!A1`.
    fn part_of(&mut self, what: &str, t: &Words, n: usize, depth: usize) -> Option<(Said, usize)> {
        let (text, end) = self.members(String::new(), t, n, depth)?;
        (!text.is_empty()).then_some(())?;
        let mut said = said(format!("{text} of {what}"), Level::Where)?;
        said.flag = true;
        Some((said, end))
    }

    /// What stands in cells, or where they are.
    fn cell(&mut self, place: &Place, t: &Words, n: usize, depth: usize) -> Option<(Said, usize)> {
        if place.workbook || place.vague {
            return None;
        }
        if let Some(facet) = &place.facet {
            let mut cells = place.clone();
            cells.facet = None;
            let where_ = cells.words();
            let text = match (facet.as_str(), t.key(n + 1)) {
                ("interior", "color") => format!("the fill colour of {where_}"),
                ("interior", "colorindex") => format!("the number of the fill colour of {where_}"),
                ("font", "color") => format!("the colour of the text in {where_}"),
                ("font", "colorindex") => {
                    format!("the number of the colour of the text in {where_}")
                }
                _ => return None,
            };
            self.used.extend(place.uses.iter().cloned());
            return (t.key(n) == ".").then(|| Some((said(text, Level::Where)?, n + 2)))?;
        }
        self.used.extend(place.uses.iter().cloned());
        self.used.extend(
            place
                .somewhere()
                .then(|| super::analysis::ACTIVE.to_owned()),
        );
        let where_ = place.words();
        let dot = |at: usize, word: &str| t.key(n + at) == "." && t.key(n + at + 1) == word;
        if place.is_sheet() {
            if dot(0, "name") {
                return Some((said(format!("the name of {where_}"), Level::Where)?, n + 2));
            }
            return self.part_of(&where_, t, n, depth);
        }
        // `column C, row r` is more than one word, which a name for it makes whole again.
        let level = match place.address.is_none() && where_.contains(", ") {
            true => Level::Where,
            false => Level::Atom,
        };
        if dot(0, "value") || dot(0, "value2") {
            let mut said = said(where_, level)?;
            said.plain = true;
            return Some((said, n + 2));
        }
        if dot(0, "text") {
            let text = format!("the text shown in {where_}");
            return Some((said(text, Level::Where)?, n + 2));
        }
        if dot(0, "row") {
            let text = match place.last_row() {
                Some(text) => text,
                None => format!("the row of {where_}"),
            };
            return Some((said(text, Level::Where)?, n + 2));
        }
        if dot(0, "column") {
            let text = match place.last_column() {
                Some(text) => text,
                None => format!("the number of the column of {where_}"),
            };
            return Some((said(text, Level::Where)?, n + 2));
        }
        if dot(0, "hidden") {
            let many = ["the columns ", "the rows ", "the cells "];
            let is = match many.iter().any(|start| where_.starts_with(start)) {
                true => "are",
                false => "is",
            };
            let (yes, no) = (
                format!("{where_} {is} hidden"),
                format!("{where_} {is} not hidden"),
            );
            let hidden = test(yes, no);
            return Some((hidden?, n + 2));
        }
        if dot(0, "address") {
            // Its arguments only say how the address is written.
            let end = if t.key(n + 2) == "(" {
                t.after(n + 2)
            } else {
                n + 2
            };
            let text = format!("the address of {where_}");
            return Some((said(text, Level::Where)?, end));
        }
        for (word, what) in [("rows", "rows"), ("columns", "columns"), ("cells", "cells")] {
            if dot(0, word) && dot(2, "count") {
                let text = format!("the number of {what} of {where_}");
                return Some((said(text, Level::Where)?, n + 4));
            }
        }
        if dot(0, "count") || dot(0, "countlarge") {
            let text = format!("the number of cells of {where_}");
            return Some((said(text, Level::Where)?, n + 2));
        }
        if t.key(n) == "." {
            return self.part_of(&where_, t, n, depth);
        }
        (t.key(n) != "(").then_some(())?;
        let mut said = said(where_, level)?;
        said.plain = true;
        Some((said, n))
    }

    fn parts(&mut self, args: &[&Words], depth: usize, most: Level) -> Option<Vec<String>> {
        args.iter()
            .map(|arg| Some(self.all(arg, depth + 1)?.within(most)))
            .collect()
    }

    /// Functions of the language. One that has no words here stands as the code writes it.
    fn function(&mut self, own: &str, args: &[&Words], depth: usize) -> Told {
        let name = &own.to_lowercase()[..];
        if name == "intersect"
            && let [a, b] = args
        {
            let (a, b) = (self.all(a, depth + 1)?, self.all(b, depth + 1)?);
            return said(format!("{SHARED}{}{AND}{}", a.text, b.text), Level::Where);
        }
        if name == "iif"
            && let [condition, yes, no] = args
        {
            let condition = self.all(condition, depth + 1)?.condition().text;
            let (yes, no) = (self.all(yes, depth + 1)?, self.all(no, depth + 1)?);
            let (yes, no) = (yes.within(Level::Where), no.within(Level::Where));
            return said(
                format!("{yes} if {condition}, otherwise {no}"),
                Level::Choice,
            );
        }
        // A mask of numbers or dates can have signs that a text of people would not show.
        let signs = |c: char| "yYmMdDhHnNsS0#.,:/- %".contains(c);
        if name == "format"
            && let [x, mask] = args
            && mask.len() == 1
            && let Some(mask) = mask.raw(0).strip_prefix('"')
            && let Some(mask) = mask.strip_suffix('"')
            && !mask.is_empty()
            && mask.chars().all(signs)
        {
            let x = self.all(x, depth + 1)?.within(Level::Join);
            return said(format!("{x} in the form {mask}"), Level::Where);
        }
        if let "dateadd" | "datediff" = name {
            return self.calendar(name, args, depth);
        }
        let raw: Vec<_> = args.iter().map(|arg| arg.raw(0)).collect();
        // Words stand behind the value or before it, so that a sign in it needs brackets. A test
        // reads like a comparison.
        let most = match name {
            "isempty" | "isnumeric" | "isdate" | "iserror" | "isnull" => Level::Where,
            _ => Level::Atom,
        };
        let all: Option<Vec<_>> = args.iter().map(|arg| self.all(arg, depth + 1)).collect();
        let all = all?;
        let p: Vec<_> = all.iter().map(|one| one.clone().within(most)).collect();
        let p: Vec<_> = p.iter().map(String::as_str).collect();
        let text = match (name, &p[..]) {
            ("isempty", [x]) => return test(format!("{x} is empty"), format!("{x} is not empty")),
            ("isnumeric", [x]) => {
                // A text of digits is one as well, and so is an empty cell.
                return match self.plain(args[0]) {
                    true => test(
                        format!("{x} reads as a number (or is empty)"),
                        format!("{x} neither reads as a number nor is empty"),
                    ),
                    false => test(
                        format!("{x} reads as a number"),
                        format!("{x} does not read as a number"),
                    ),
                };
            }
            ("isdate", [x]) => {
                return test(format!("{x} is a date"), format!("{x} is not a date"));
            }
            ("iserror", [x]) => {
                return test(format!("{x} is an error"), format!("{x} is not an error"));
            }
            ("isnull", [x]) => return test(format!("{x} is Null"), format!("{x} is not Null")),
            ("abs", [x]) => format!("absolute value of {x}"),
            ("sqr", [x]) => format!("square root of {x}"),
            ("int", [x]) => format!("{x} rounded down"),
            ("fix", [x]) => format!("{x} without its decimals"),
            ("cdbl" | "csng" | "ccur" | "cdec", [x]) => format!("{x} as a number"),
            ("cint" | "clng", [x]) => {
                format!("{x} as a whole number (a half goes to the even one)")
            }
            ("cstr", [x]) => format!("{x} as text"),
            ("cdate" | "datevalue", [x]) => format!("{x} as a date"),
            ("val", [x]) => format!("the number at the start of {x}"),
            ("len", [x]) => format!("length of {x}"),
            ("trim", [x]) => format!("{x} without spaces at its ends"),
            ("ltrim", [x]) => format!("{x} without spaces at its start"),
            ("rtrim", [x]) => format!("{x} without spaces at its end"),
            ("ucase", [x]) => format!("{x} in capitals"),
            ("lcase", [x]) => format!("{x} in small letters"),
            ("year" | "month" | "day" | "hour" | "minute" | "second", [x]) => {
                format!("{name} of {x}")
            }
            ("weekday", [x]) => format!("weekday of {x} (Sunday is 1)"),
            ("weekday", [x, "Monday" | "2"]) => format!("weekday of {x} (Monday is 1)"),
            ("round", [x]) | ("round", [x, "0"]) => {
                format!("{x} rounded to a whole number (a half goes to the even one)")
            }
            ("round", [x, n]) => {
                format!("{x} rounded to {n} decimals (a half goes to the even digit)")
            }
            ("left", [x, "1"]) => format!("first character of {x}"),
            ("right", [x, "1"]) => format!("last character of {x}"),
            ("left", [x, n]) => format!("first {n} characters of {x}"),
            ("right", [x, n]) => format!("last {n} characters of {x}"),
            ("mid", [x, at]) => format!("{x} from character {at} on"),
            ("mid", [x, at, n]) => format!("{n} characters of {x} from character {at} on"),
            ("instr", [x, what]) => format!("the place of {what} in {x}"),
            ("instr", [_, x, what]) if raw[0] == "1" => format!("the place of {what} in {x}"),
            ("replace", [x, old, new]) => format!("{x} with {new} in place of {old}"),
            ("inputbox", [question, _, start, ..])
                if *start != "empty text" && !start.is_empty() =>
            {
                format!("the answer to {question} (by default {start})")
            }
            ("msgbox" | "inputbox", [question, ..]) => format!("the answer to {question}"),
            ("split", [x]) => format!("{PARTS} of {x} between spaces"),
            ("split", [x, sign, ..])
                if args
                    .get(2)
                    .is_none_or(|n| n.key(0) == "-" && n.raw(1) == "1") =>
            {
                format!("{PARTS} of {x} between {sign}")
            }
            ("join", [x, sign]) => format!("the parts of {x} joined with {sign}"),
            ("dateserial", [y, m, d]) => format!("the date with year {y}, month {m} and day {d}"),
            ("timeserial", [h, m, s]) => {
                format!("the time {h} hours, {m} minutes and {s} seconds after midnight")
            }
            ("ubound", [x] | [x, "1"]) => format!("the last index of {x}"),
            ("ubound", [x, n]) => format!("the last index of {x} in dimension {n}"),
            ("lbound", [x]) => format!("the first index of {x}"),
            ("array", [_, ..]) => format!("the list {}", p.join(", ")),
            _ => {
                self.names(own);
                // An array without a declaration looks the same.
                self.used.insert(name.to_owned());
                let all: Vec<_> = all.into_iter().map(|one| one.value().text).collect();
                let mut said = atom(format!("{own}({})", all.join(", ")))?;
                said.flag = true;
                return Some(said);
            }
        };
        said(text, Level::Where)
    }

    /// `DateAdd` and `DateDiff` count in a unit that stands in quotes.
    fn calendar(&mut self, name: &str, args: &[&Words], depth: usize) -> Told {
        let [unit, a, b] = args else { return None };
        let units = match unit.raw(0).trim_matches('"').to_ascii_lowercase().as_str() {
            "d" | "y" => "days",
            "w" if name == "dateadd" => "days",
            "ww" if name == "dateadd" => "weeks",
            "m" => "months",
            "q" => "quarters",
            "yyyy" => "years",
            "h" => "hours",
            "n" => "minutes",
            "s" => "seconds",
            _ => return None,
        };
        (unit.len() == 1).then_some(())?;
        let (a, b) = (self.all(a, depth + 1)?, self.all(b, depth + 1)?);
        let (a, b) = (a.within(Level::Product), b.within(Level::Join));
        let text = match (name, units) {
            ("dateadd", _) if a == "1" => format!("{b} plus 1 {}", &units[..units.len() - 1]),
            ("dateadd", _) => format!("{b} plus {a} {units}"),
            (_, "days") => format!("the days from {a} to {b}"),
            // It counts the borders that lie between, not whole units.
            _ => format!(
                "the number of times that a new {} begins from {a} to {b}",
                &units[..units.len() - 1]
            ),
        };
        said(text, Level::Where)
    }

    /// Functions of the worksheet that a macro calls. The others keep their name.
    fn worksheet(&mut self, name: &str, args: &[&Words], depth: usize) -> Told {
        let p = self.parts(args, depth, Level::Atom)?;
        let p: Vec<_> = p.iter().map(String::as_str).collect();
        let decimals = |n: &str| match n {
            "0" => "a whole number".to_owned(),
            n => format!("{n} decimals"),
        };
        let text = match (name, &p[..]) {
            ("round", [x, n]) => {
                format!("{x} rounded to {} (a half goes away from 0)", decimals(n))
            }
            ("roundup", [x, n]) => format!("{x} rounded up to {}", decimals(n)),
            ("rounddown", [x, n]) => format!("{x} rounded down to {}", decimals(n)),
            ("max", [_, ..]) => format!("largest of {}", p.join(", ")),
            ("min", [_, ..]) => format!("smallest of {}", p.join(", ")),
            ("sum", [_, ..]) => format!("sum of {}", p.join(", ")),
            ("average", [_, ..]) => format!("average of {}", p.join(", ")),
            ("counta", [_, ..]) => format!("number of filled cells in {}", p.join(", ")),
            ("count", [_, ..]) => format!("number of numbers in {}", p.join(", ")),
            ("countif", [area, what]) => format!("number of cells in {area} that fit {what}"),
            ("sumif", [area, what, sum]) => format!("sum of {sum} where {area} fits {what}"),
            ("match", [what, area, "0"]) => format!("the place of {what} in {area}"),
            ("vlookup", [what, area, n, "false" | "0"]) => {
                format!("column {n} of {area} in the row whose first cell is {what}")
            }
            (_, [_, ..]) if name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') => {
                return atom(format!("{}({})", name.to_ascii_uppercase(), p.join(", ")));
            }
            _ => return None,
        };
        said(text, Level::Where)
    }
}

/// Whether what starts at `at` is compared with a name in front of it.
fn same_before(t: &Words, at: usize) -> bool {
    let mut start = at.wrapping_sub(2);
    if at < 2 || !matches!(t.key(at - 1), "=" | "<>") {
        return false;
    }
    while start > 1 && t.key(start - 1) == "." {
        start -= 2;
    }
    identifier(t.raw(start))
        && (start == 0 || matches!(t.key(start - 1), "(" | "and" | "or" | "not"))
}

/// The arguments of a call. A named one has no place in a list, so that it leaves the call untold.
pub(super) fn list<'t, 'a>(mut t: &'t Words<'a>) -> Vec<&'t Words<'a>> {
    let mut all = vec![];
    while !t.is_empty() {
        let first = t.first_arg();
        all.push(first);
        t = t.get(first.len() + 1..).unwrap_or_default();
    }
    all
}

/// What `Split` gives.
const PARTS: &str = "the parts";
/// The dialogs of Office for files, in front of what they are for.
const DIALOG: &str = "the dialog for ";
/// `Application.FileDialog(msoFileDialogFolderPicker)`: what the dialog is for, and how far that
/// reaches.
fn picker(t: &Words) -> Option<(&'static str, usize)> {
    let at = usize::from(t.key(0) == "application" && t.key(1) == ".") * 2;
    (t.key(at) == "filedialog" && t.key(at + 1) == "(").then_some(())?;
    let kind = t[at + 1..].arguments().0;
    let dialog = match (kind.key(0), kind.len()) {
        ("msofiledialogopen" | "1", 1) => "opening files",
        ("msofiledialogsaveas" | "2", 1) => "saving a file",
        ("msofiledialogfilepicker" | "3", 1) => "picking files",
        ("msofiledialogfolderpicker" | "4", 1) => "picking a folder",
        _ => return None,
    };
    Some((dialog, t.after(at + 1)))
}
/// Kinds of files to name that a dialog offers.
const KINDS: usize = 3;
/// Stands where the words leave out the rest of a long text.
const MORE: &str = " & …";

/// What an expression builds. The words screen the texts in it by that.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Built {
    Words,
    /// The name of a file, as the steps about files tell it.
    File,
    /// The name of a folder.
    Folder,
    /// One of both.
    Either,
    /// A formula of the worksheet.
    Formula,
    /// What a search looks for, with the signs of a regular expression.
    Pattern,
}
impl Built {
    /// For a path, what its last name is.
    pub fn last(self) -> Option<Last> {
        match self {
            Self::File => Some(Last::File),
            Self::Folder => Some(Last::Folder),
            Self::Either => Some(Last::Unknown),
            _ => None,
        }
    }
    /// Whether all texts of an expression may be shown, one behind the other. `quoted` has looked
    /// for secrets in each of them, which is enough for a single one.
    fn shows(self, quotes: &str, told: &str, single: bool) -> bool {
        let clean = |quotes: &str| single || clean(quotes);
        match self {
            _ if quotes.chars().all(|c| matches!(c, GAP | OWN)) => true,
            Self::Words => plain(quotes) && clean(quotes),
            Self::File | Self::Folder | Self::Either => {
                let setting = [';', '=', '\n', '\r'];
                // An address, or a server that the words would name.
                let away = told.contains("\\\\") || told.contains("//");
                clean(quotes) && !quotes.contains(setting) && !away
            }
            Self::Pattern => clean(quotes),
            // Any number stands for what the code fills in.
            Self::Formula => safe_formula(&quotes.trim_matches(GAP).replace(GAP, "1")),
        }
    }
    /// What stands in quotes. `shows` looks at it together with the texts beside it.
    fn quoted(self, raw: &str) -> Option<String> {
        let mut text = raw.get(1..raw.len() - 1)?.replace("\"\"", "\"");
        if self == Self::Words && text.contains('<') && TAG.is_match(&text) {
            let bare = untagged(&text);
            if bare != "\n" && !bare.is_empty() || !public(&text) {
                text = bare;
            }
        }
        // A long text without a space is data, which nobody reads.
        let data = text.len() > QUOTE && text.is_ascii() && !text.contains(char::is_whitespace);
        (!data && safe(&text)).then_some(text)
    }
}
/// A text as the words show it.
fn shown(text: &str) -> String {
    match text {
        "" => "empty text".into(),
        "\n" => "a line break".into(),
        _ if text.chars().all(char::is_whitespace) => match text.chars().count() {
            1 => "a space".into(),
            n => format!("{n} spaces"),
        },
        _ if text.len() > QUOTE => {
            let cut = text
                .char_indices()
                .map(|(at, _)| at)
                .take_while(|&at| at < QUOTE);
            format!("“{}…”", &text[..cut.last().unwrap_or(0)])
        }
        _ => format!("“{text}”"),
    }
}
/// Marks of a page or a mail in HTML. Their words are what people read.
static TAG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)</?(p|br|div|tr|td|th|li|ul|ol|h[1-6]|hr|table|thead|tbody|b|i|u|em|strong|span|a|font|html|body|head|center|small|img)(\s[^<>]*)?/?>",
    )
    .unwrap()
});
fn untagged(text: &str) -> String {
    let bare = TAG.replace_all(text, |found: &regex::Captures<'_>| {
        let inner = ["b", "i", "u", "em", "strong", "span", "a", "font", "small"];
        let inner = inner.iter().any(|tag| found[1].eq_ignore_ascii_case(tag));
        if inner { "" } else { " " }
    });
    let words: Vec<_> = bare.split_whitespace().collect();
    match words.is_empty() {
        true if bare.contains(' ') => "\n".into(),
        _ => words.join(" "),
    }
}
fn compare(op: &str, left: &str, right: Said) -> Told {
    let empty = right.text == "empty text";
    let right = right.within(Level::Where);
    let words = |yes: &str, no: &str| {
        test(
            format!("{left} {yes} {right}"),
            format!("{left} {no} {right}"),
        )
    };
    match op {
        "=" if empty => test(format!("{left} is empty"), format!("{left} is not empty")),
        "<>" if empty => test(format!("{left} is not empty"), format!("{left} is empty")),
        "=" => words("is", "is not"),
        "<>" => words("is not", "is"),
        "<" => words("is less than", "is at least"),
        ">" => words("is more than", "is at most"),
        "<=" => words("is at most", "is more than"),
        ">=" => words("is at least", "is less than"),
        "like" => words("fits the pattern", "does not fit the pattern"),
        _ => None,
    }
}

fn pair(op: &str, left: Said, right: Said) -> Told {
    if let "and" | "or" = op {
        let (level, word) = match op {
            "and" => (Level::And, " and "),
            _ => (Level::Or, " or "),
        };
        // With a number it picks bits. Two conditions would say something else.
        let number = |x: &Said| {
            let digits = x.text.strip_prefix("&").unwrap_or(&x.text);
            x.level == Level::Atom
                && digits.chars().all(|c| c.is_ascii_alphanumeric())
                && (digits.len() < x.text.len() || digits.starts_with(|c: char| c.is_ascii_digit()))
        };
        if number(&left) || number(&right) {
            let word = if op == "and" { "And" } else { "Or" };
            let (left, right) = (left.within(Level::Atom), right.within(Level::Atom));
            return said(format!("{left} {word} {right}"), Level::Join);
        }
        let both = [left, right].map(|one| {
            let one = one.condition();
            match one.level > level || (one.level == Level::And && level == Level::Or) {
                true => format!("({})", one.text),
                false => one.text,
            }
        });
        let text = both.join(word);
        let mut whole = said(text.clone(), level)?;
        whole.not = Some(format!("not ({text})"));
        return Some(whole);
    }
    if op == "is" {
        let (left, right) = (left.text, right.text);
        if right == "nothing"
            && let Some((a, b)) = left.strip_prefix(SHARED).and_then(|s| s.split_once(AND))
        {
            return test(
                format!("no cell of {a} is in {b}"),
                format!("a cell of {a} is in {b}"),
            );
        }
        return test(
            format!("{left} is {right}"),
            format!("{left} is not {right}"),
        );
    }
    if strength(op) == Some(7) {
        // `x.Hidden = True` asks no more than `x.Hidden`.
        if let ("=" | "<>", "true" | "false") = (op, right.text.as_str())
            && left.not.is_some()
        {
            return match (op == "=") == (right.text == "true") {
                true => Some(left),
                false => left.opposite(),
            };
        }
        // The place of a text in another one is 0 where it does not stand in it.
        if let Some(rest) = left.text.strip_prefix("the place of ")
            && let Some((what, inside)) = rest.split_once(" in ")
            && !inside.contains(" in ")
            && right.text == "0"
            && matches!(op, ">" | "<>" | "=")
        {
            let yes = format!("{inside} contains {what}");
            let no = format!("{inside} does not contain {what}");
            return if op == "=" {
                test(no, yes)
            } else {
                test(yes, no)
            };
        }
        let cells = (left.plain || right.plain) && op != "like";
        let zero = right.text == "0";
        let left = left.within(Level::Where);
        // An empty cell is equal to 0.
        if cells && zero && matches!(op, "=" | "<>") {
            let (yes, no) = (
                format!("{left} is 0 (or empty)"),
                format!("{left} is not 0 (nor empty)"),
            );
            return match op {
                "=" => test(yes, no),
                _ => test(no, yes),
            };
        }
        return compare(op, &left, right);
    }
    let (mark, level, beside) = match op {
        "^" => (" ^ ", Level::Power, Level::Atom),
        "*" => (" × ", Level::Product, Level::Product),
        "/" => (" ÷ ", Level::Product, Level::Power),
        "+" => (" + ", Level::Sum, Level::Product),
        "-" => (" − ", Level::Sum, Level::Product),
        "&" => (" & ", Level::Join, Level::Sum),
        "\\" | "mod" => {
            let (a, b) = (left.within(Level::Atom), right.within(Level::Atom));
            let text = match op {
                "mod" => format!("remainder of {a} ÷ {b}"),
                _ => format!("{a} ÷ {b} without decimals"),
            };
            return said(text, Level::Where);
        }
        _ => return None,
    };
    let own = if op == "^" { Level::Atom } else { level };
    let text = format!("{}{mark}{}", left.within(own), right.within(beside));
    said(text, level)
}
