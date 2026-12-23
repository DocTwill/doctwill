//! Only export strings in a recognized role. Fold the entire expression before
//! checking it. In particular a missing operand never exposes a quoted fragment.
use super::{
    lex::{Syntax, Words},
    paths,
};
use crate::folders::{
    self, Last,
    known::{self, Facts, Routes, Who},
};
use regex::Regex;
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    sync::LazyLock,
};

const TEXT: usize = 1024;
/// Names of one project that are kept with their judgement.
const NAMES: usize = 1 << 14;
pub(super) const HOME: &str = "[workbook folder]";
/// What means a password, a key or a token wherever it stands, in languages other than English. The
/// Korean for a number of equipment ends like the short word for a password, `비번`.
macro_rules! words {
    ($gap:literal) => {
        concat!(
            r"密", $gap, r"[碼码钥鑰]|秘[钥鑰]|金鑰|口令|通行[碼码]|授[权權][碼码]|令牌|",
            r"パスワード|ﾊﾟｽﾜｰﾄﾞ|パスコード|暗証|合言葉|暗号(キー|ｷｰ)|(api|アクセス|認証|秘密)", $gap, r"(キー|ｷｰ)|トークン|ﾄｰｸﾝ|",
            r"비밀", $gap, r"(번호|키)|비번([^호]|$)|패스워드|암호|(api|인증)", $gap, r"키|토큰|",
            r"kennwort|passwort|wachtwoord|l[öo]senord|adgangskode|kodeord|salasana|mot", $gap, r"de", $gap, r"passe|",
            r"contrase[ñn][ay]|kata", $gap, r"sandi|jelsz[óo]|lozink|m[aâậ]\x{323}?t", $gap, r"kh[aâẩ]\x{309}?u|",
            r"парол|סיסמ|كلمة", $gap, r"(ال)?(مرور|سر)|รหัสผ่าน|κωδικ(ός|ό|ού)", $gap, r"πρόσβασης"
        )
    };
}
/// The same for words that other words can hold: `Closes if ready` has one of them without its blanks,
/// `hasLocation` another. They stand alone, or in a name such as `yeniSifre`.
macro_rules! alone {
    () => {
        concat!(
            r"(?:\b|_)(?i:[şs][iİ]fre|passord)|(?:\b|_)(?i:(?:has[łl]|hesl|gesl)(?:o|a|u|em|om)|parol(?:a|ă|ei))(?:\b|[_\d])|",
            r"(?:\b|_)(?i:parola)\p{Lu}|",
            r"\p{Ll}(?:[ŞS]ifre|(?:Has[łl]o|Heslo|Geslo|Parola|Passord)(?:\b|[_\d]))"
        )
    };
}
static ALONE: LazyLock<Regex> = LazyLock::new(|| Regex::new(alone!()).unwrap());
/// What `SECRET` finds of them.
static DOUBT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?i:[şs][iİ]fre|passord|has[łl][oaue]|hesl[oaue]|gesl[oaue]|parol[aăe])$")
        .unwrap()
});
static SECRET: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)pass(word|wd|phrase|code|key)|pwd|secret|token|bearer|privatekey|apikey|consumerkey|accesskey|accesscode|",
        r"authorization|connectionstring|clientid|credential|uid=|userid=|username=|user=|usr=|login=|logon=|pass=|psw=|",
        r"pw=|signature=|server=|host=|provider=|driver=|catalog=|database=|datasource=|dsn=|key=|auth=|://|@|senha|",
        r"[şs][iİ]fre|passord|has[łl][oaue]|hesl[oaue]|gesl[oaue]|parol[aăe]|",
        words!("")
    ))
    .unwrap()
});

/// Words for a password in what a macro tells or asks people.
static ASKS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i:pass[ _-]?(word|wd|phrase|code|key)|access[ _-]?code|\b(pwd|pin|clave|log[ -]?[io]n|senha)\b|credential|",
        words!(r"\s*"),
        ")|",
        alone!()
    ))
    .unwrap()
});

/// Whether a text speaks of a secret. `compact` is the text without blanks and some signs, which a macro
/// can put between the parts of a word.
fn speaks(text: &str, compact: &str) -> bool {
    let mut doubt = false;
    for word in SECRET.find_iter(compact) {
        doubt = DOUBT.is_match(word.as_str());
        if !doubt {
            return true;
        }
    }
    doubt && ALONE.is_match(text)
}

fn digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit())
}

/// Whether a text speaks of a password.
pub(super) fn asks(text: &str) -> bool {
    ASKS.is_match(text)
}

/// From which argument on a call can take a user, a key or a password. Only its name is known, so
/// that all objects with such a method count together: `Open` belongs to a workbook, to a document,
/// to a connection and to a request to the web.
pub(super) fn asked(call: &str, args: &Words) -> usize {
    match call {
        "protect" | "unprotect" | "unprotectsharing" | "connect" | "setcredentials"
        | "sendkeys" => 0,
        "protectsharing" | "createworkspace" | "opendsobject" | "opencurrentdatabase" => 1,
        "saveas" | "saveas2" | "opendatabase" | "mapnetworkdrive" | "connectserver" => 2,
        // Behind its text a connection takes a user and a password. In that place the others take
        // something that is true or false, or a constant of Office such as `adOpenStatic`.
        "open" => {
            let third = args.arg("", 2);
            let raw = third.raw(0);
            let office = ["ad", "db", "xl", "vb", "wd", "mso"].iter().any(|kind| {
                let rest = raw.strip_prefix(kind);
                rest.is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_uppercase()))
            });
            let name = super::lex::identifier(raw)
                && !matches!(third.key(0), "true" | "false" | "nothing");
            match third.key(0) == "string literal" || name && !office {
                true => 1,
                false => 3,
            }
        }
        _ if ["crypt", "login", "logon", "signin"]
            .iter()
            .any(|part| call.contains(part)) =>
        {
            0
        }
        _ => usize::MAX,
    }
}

/// What a whole project uses as passwords, and in its paths.
#[derive(Default)]
pub(super) struct Kept {
    /// Variables and constants that modules declare outside of their procedures.
    pub names: HashSet<String>,
    pub texts: HashSet<String>,
    /// The same variables, and functions.
    pub routes: Routes,
    /// Names that were judged before. The code uses them again and again.
    judged: RefCell<HashMap<String, bool>>,
}

impl Kept {
    pub fn new(names: HashSet<String>, texts: HashSet<String>, routes: Routes) -> Self {
        Self {
            names,
            texts,
            routes,
            judged: RefCell::default(),
        }
    }
}

/// Whether something in `t` speaks of a secret, which can then stand beside it.
pub(super) fn guarded(t: &Words, values: &Values) -> bool {
    let mut quotes = String::new();
    for word in t.iter() {
        if word.key == "string literal" {
            quotes.push(' ');
            quotes.push_str(&word.raw[1..word.raw.len() - 1]);
        } else if super::lex::identifier(word.raw)
            && (private(word.raw) || values.secret(&word.key))
        {
            return true;
        }
    }
    let gaps = |c: &char| !c.is_whitespace() && !matches!(c, '_' | '-' | '"' | '\'');
    !quotes.is_empty() && speaks(&quotes, &quotes.chars().filter(gaps).collect::<String>())
}
/// Stands in joined texts for what the code puts between two of them.
pub(super) const GAP: char = '\u{E000}';
/// Stands in them for the folder of the workbook, or for one that Windows names.
pub(super) const OWN: char = '\u{E001}';

pub(super) fn safe(s: &str) -> bool {
    s.len() <= TEXT && clean(s)
}
/// Whether nothing in a text, or in several joined ones, looks like a secret.
pub(super) fn clean(s: &str) -> bool {
    let odd = |c: char| c == char::REPLACEMENT_CHARACTER || c.is_control() && !c.is_whitespace();
    // The sign alone is the format of a text, or it parts an address that the code puts together.
    let signs = |s: &str| {
        let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
        (s.match_indices('@'))
            .any(|(at, _)| word(s[..at].chars().next_back()) || word(s[at + 1..].chars().next()))
    };
    let alone = s.contains('@') && !signs(s);
    let compact: String = s
        .chars()
        .filter(|&c| !(alone && c == '@'))
        .filter(|c| !c.is_whitespace() && !matches!(c, '_' | '-' | '"' | '\'' | &GAP | &OWN))
        .collect();
    // A key or a token has no backslash, but a long path has some.
    let mut words = s.split(|c: char| c.is_whitespace() || matches!(c, GAP | OWN | '\\'));
    !s.contains(odd)
        && !speaks(s, &compact)
        && !words.any(|word| {
            word.len() >= 32 && word.is_ascii() && word.bytes().any(|b| b.is_ascii_digit())
        })
}

/// A variable or a parameter whose name says that it holds something that nobody should read. Short
/// names count only as a whole word: `pw`, `strPin`.
pub(crate) fn private(name: &str) -> bool {
    if !safe(name) {
        return true;
    }
    let mut words = vec![String::new()];
    let mut small = false;
    for c in name.chars() {
        if matches!(c, '_' | '.') || c.is_ascii_digit() || c.is_uppercase() && small {
            words.push(String::new());
        }
        small = c.is_lowercase();
        match c {
            // Its small form has a dot of its own.
            'İ' => words.last_mut().unwrap().push('i'),
            _ if c.is_alphabetic() => words.last_mut().unwrap().extend(c.to_lowercase()),
            _ => (),
        }
    }
    // Names come here in small letters too, so that `strpin` has to fall apart without them.
    let short = |word: &str| {
        matches!(
            word,
            "pw" | "pass" | "psw" | "pswd" | "pin" | "kw" | "mdp" | "clave" | "login"
        ) || ["sifre", "şifre", "passord", "parola"]
            .iter()
            .any(|kind| word.starts_with(kind) || word.ends_with(kind))
            || ["haslo", "hasło", "heslo", "geslo"]
                .iter()
                .any(|kind| word.ends_with(kind))
    };
    let kinds = [
        "str", "txt", "my", "user", "usr", "new", "old", "db", "sql", "admin",
    ];
    words.iter().any(|word| {
        let rest = |kind: &str| word.strip_prefix(kind).is_some_and(short);
        short(word) || kinds.iter().any(|kind| rest(kind))
    })
}

pub(super) fn public(s: &str) -> bool {
    safe(s) && plain(s)
}
/// Whether a text holds no path, address or setting. The signs of those also have other uses: a
/// date or a choice such as `yes/no`, a sign on its own, an equals sign between words, and the
/// backslash in front of a file's name where the code names the folder.
pub(super) fn plain(s: &str) -> bool {
    if ["\\\\", "//", HOME].iter().any(|sign| s.contains(sign))
        || s.contains('=') && s.contains(';')
    {
        return false;
    }
    let mut parts = s.split(GAP).peekable();
    while let Some(part) = parts.next() {
        let below = part.strip_prefix(OWN);
        let part = below.unwrap_or(part);
        if let Some(at) = part.find('\\').filter(|_| !below.is_some_and(folders)) {
            // `\report.xlsx`, or `\report ` with a date and `.xlsx` behind it.
            let name = &part[at + 1..];
            // `\b` is a sign in the code of a pattern or of JSON.
            let whole = name.len() == 1 || file_name(name) || parts.clone().any(file_name);
            let more = name.contains(['\\', '/', ':']);
            if !part[..at].trim().is_empty() || more || !name.trim().is_empty() && !whole {
                return false;
            }
        }
        let alone = part.split_whitespace().count() < 2;
        if !part.split_whitespace().all(|word| choice(word, alone)) {
            return false;
        }
        let mut signs = part.match_indices('=');
        let edge = |c: Option<char>| c.is_none_or(|c| c.is_whitespace() || "=<>'\"".contains(c));
        if !signs.all(|(at, _)| {
            edge(part[..at].chars().next_back()) || edge(part[at + 1..].chars().next())
        }) {
            return false;
        }
    }
    true
}
/// Whether a text only names folders, as in `ThisWorkbook.Path & "\Invoices\2026\"`. That tells
/// neither a drive nor a server nor a person.
fn folders(s: &str) -> bool {
    let own = |name: &str| {
        !["users", "home", "documents and settings"]
            .iter()
            .any(|all| name.trim().eq_ignore_ascii_case(all))
    };
    s.starts_with('\\') && !s.contains(['/', ':', '|', '<', '>']) && s.split('\\').all(own)
}
/// Whether a text ends like the name of a file: `.xlsx`, `*.*`.
fn file_name(s: &str) -> bool {
    let Some((_, kind)) = s.trim_end().rsplit_once('.') else {
        return false;
    };
    let kind = kind.trim_end_matches('*');
    kind.len() <= 5 && kind.bytes().all(|c| c.is_ascii_alphanumeric())
}
/// Whether the slashes of a word part the numbers of a date or a few short words, as in `dd/mm/yyyy`,
/// `n/a` or `yes/no`. Alone, longer words can be folders.
fn choice(word: &str, alone: bool) -> bool {
    // The end of a tag of HTML or XML is no part of a path either.
    let ends =
        |(at, _): (usize, &str)| word[..at].ends_with('<') || word[at + 1..].starts_with('>');
    if word.match_indices('/').all(ends) || kind_of_data(word) {
        return true;
    }
    let bare = word.trim_matches(|c: char| c.is_ascii_punctuation() && c != '/' && c != '.');
    let parts: Vec<_> = bare.trim_end_matches('.').split('/').collect();
    let date = parts
        .iter()
        .all(|part| part.bytes().all(|c| c.is_ascii_digit()));
    let most = if alone { 4 } else { 12 };
    let short = |part: &&str| {
        !part.is_empty() && part.chars().count() <= most && part.chars().all(char::is_alphanumeric)
    };
    parts.len() <= 3 && (date || parts.iter().all(short))
}

/// `application/json`: what kind of data something is.
fn kind_of_data(word: &str) -> bool {
    let kinds = [
        "application",
        "text",
        "image",
        "audio",
        "video",
        "font",
        "multipart",
    ];
    word.split_once('/').is_some_and(|(kind, name)| {
        kinds.contains(&kind)
            && name.starts_with(|c: char| c.is_ascii_lowercase() || c == '*')
            && name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b".+-*".contains(&c))
            && !file_name(name)
    })
}

/// Whether a formula string written by a macro is local and safe to include in prose.
/// Permits Excel operators, R1C1 relative integer offsets (`RC[1]`, `R[-1]C[2]`), and short
/// public string literals, while blocking external workbook refs (`[other.xlsx]`), hyperlinks,
/// web/RTD calls, file paths, secrets, and long opaque tokens.
pub(super) fn safe_formula(s: &str) -> bool {
    if !s.starts_with('=')
        || s.len() > 240
        || s.contains(char::REPLACEMENT_CHARACTER)
        || s.contains(['\\', '\n', '\r'])
        || s.contains("://")
        || s.contains("//")
        || s.chars().any(|c| c.is_control() && !c.is_whitespace())
    {
        return false;
    }
    let compact: String = s
        .chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '_' | '-' | '"' | '\''))
        .collect();
    if speaks(s, &compact) {
        return false;
    }
    let lower = s.to_ascii_lowercase();
    for blocked in ["hyperlink(", "webservice(", "rtd(", "call(", "register.id("] {
        if lower.contains(blocked) {
            return false;
        }
    }
    if s.split(|c: char| !c.is_alphanumeric())
        .any(|word| word.len() >= 32 && word.is_ascii() && word.bytes().any(|b| b.is_ascii_digit()))
    {
        return false;
    }
    let mut chars = s[1..].chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                let mut lit = String::new();
                let mut closed = false;
                for ch in chars.by_ref() {
                    if ch == '"' {
                        closed = true;
                        break;
                    }
                    lit.push(ch);
                }
                if !closed || lit.len() > 32 || !public(&lit) {
                    return false;
                }
            }
            '[' => {
                // Allow only signed R1C1 relative integer offsets (`[1]`, `[-2]`), never `[book.xlsx]`.
                let mut inner = String::new();
                let mut closed = false;
                for ch in chars.by_ref() {
                    if ch == ']' {
                        closed = true;
                        break;
                    }
                    inner.push(ch);
                }
                let digits_part = inner.strip_prefix('-').unwrap_or(&inner);
                if !closed
                    || digits_part.is_empty()
                    || digits_part.len() > 6
                    || !digits(digits_part)
                {
                    return false;
                }
            }
            ']' => return false,
            _ if c.is_alphanumeric() || "=(),:+-*/.^%<>& $!_'".contains(c) => {}
            _ => return false,
        }
    }
    true
}

#[derive(Default)]
pub(super) struct Values {
    pub local: HashMap<String, String>,
    pub constants: HashMap<String, String>,
    /// Constants whose value has no words here.
    pub unknown: HashSet<String>,
    /// Variables of this procedure whose value is a password, by what the macro does with them.
    pub secrets: HashSet<String>,
    /// What its variables have to do with local paths.
    pub routes: Routes,
    /// The same for all procedures.
    pub kept: std::rc::Rc<Kept>,
}

impl Values {
    /// The same as `private`, for a name of the code.
    pub fn private(&self, name: &str) -> bool {
        let mut judged = self.kept.judged.borrow_mut();
        if let Some(&known) = judged.get(name) {
            return known;
        }
        let found = private(name);
        if judged.len() < NAMES {
            judged.insert(name.to_owned(), found);
        }
        found
    }
    pub fn number(&self, t: &Words) -> Option<i32> {
        let (sign, rest) = match t.key(0) {
            "-" => (-1, &t[1..]),
            "+" => (1, &t[1..]),
            _ => (1, t),
        };
        if rest.len() != 1 {
            return None;
        }
        self.get(rest.key(0))
            .unwrap_or(rest.raw(0))
            .parse::<i32>()
            .ok()?
            .checked_mul(sign)
    }
    /// Whether a variable or a constant, in lower case, is used as a password.
    pub fn secret(&self, name: &str) -> bool {
        self.secrets.contains(name) || self.kept.names.contains(name)
    }
    /// What a variable, or the text that a function gives, has to do with local paths.
    pub fn facts(&self, name: &str) -> Facts {
        known::facts(&self.routes, &self.kept.routes, name)
    }
    /// Whether something is known about a member of something.
    pub fn members(&self) -> bool {
        self.routes.members || self.kept.routes.members
    }
    /// The first pass collects what a statement says about local paths.
    pub fn learn(&mut self, learn: impl FnOnce(&Self, &mut Routes)) {
        if self.routes.learns {
            let mut routes = std::mem::take(&mut self.routes);
            learn(self, &mut routes);
            self.routes = routes;
        }
    }
    pub fn get(&self, k: &str) -> Option<&str> {
        if self.secret(k) {
            return None;
        }
        self.local
            .get(k)
            .or_else(|| self.constants.get(k))
            .map(String::as_str)
    }
    /// A plain value or a safe local Excel formula (including comparisons, R1C1 offsets and short
    /// public literals). External workbook links, hyperlinks, web/RTD calls, paths and secrets stay out.
    pub fn written(&self, t: &Words, formula: bool) -> String {
        let Some(s) = self.text(t) else {
            return String::new();
        };
        if s.starts_with('=') && formula && safe_formula(&s) {
            return format!(" with formula {}", folders::formula(&s));
        }
        if !public(&s) || !s.contains(|c: char| !c.is_control()) {
            return String::new();
        }
        format!(" with value “{s}”")
    }
    /// A value that is known without running the macro, as a reader sees it.
    pub fn shown(&self, t: &Words) -> Option<String> {
        let text = self.text(t).filter(|s| public(s))?;
        let number = text.bytes().all(|c| c.is_ascii_digit() || c == b'.');
        Some(match text.trim() {
            "" => return None,
            _ if number => text,
            _ => format!("“{text}”"),
        })
    }
    pub fn text(&self, t: &Words) -> Option<String> {
        self.expression(t, false)
    }
    pub fn path(&self, t: &Words) -> Option<String> {
        let text = self.expression(t, true)?;
        (safe(&text) && !text.contains([';', '=', '\n', '\r'])).then_some(text)
    }
    pub fn expression(&self, mut t: &Words, file: bool) -> Option<String> {
        let mut value = String::new();
        loop {
            let n = match (t.key(0), t.key(1), t.key(2)) {
                ("string literal", _, _) => {
                    let raw = t.raw(0);
                    let text = raw[1..raw.len() - 1].replace("\"\"", "\"");
                    if self.kept.texts.contains(&text) {
                        return None;
                    }
                    value.push_str(&text);
                    1
                }
                ("thisworkbook", ".", "path") if file => {
                    value.push_str(HOME);
                    3
                }
                ("application", ".", "pathseparator") if file => {
                    value.push('/');
                    3
                }
                ("format", "(", "now" | "date") if file => {
                    let (args, _) = t[1..].arguments();
                    let mask = args.arg("", 1);
                    let now = args.first_arg();
                    let alone = now.len() == 1 || now.len() == 3 && now.key(1) == "(";
                    if !alone || mask.len() != 1 {
                        return None;
                    }
                    let mask = mask.raw(0).strip_prefix('"')?.trim_end_matches('"');
                    if !mask.chars().all(|c| "yYdDmMhHnNsS _:-".contains(c)) {
                        return None;
                    }
                    value.push_str(&format!("[{mask}]"));
                    t.after(1)
                }
                ("vbcrlf" | "vbnewline" | "vbcr" | "vblf" | "vbtab", _, _) => {
                    value.push(' ');
                    1
                }
                // The sign of a fraction is a word of its own.
                (k, ".", d) if digits(k) && digits(d) => {
                    value.push_str(&format!("{k}.{d}"));
                    3
                }
                (k, _, _) if digits(k) => {
                    value.push_str(k);
                    1
                }
                (k, _, _) if !k.is_empty() && safe(k) => {
                    value.push_str(self.get(k)?);
                    1
                }
                _ => return None,
            };
            if value.len() > TEXT {
                return None;
            }
            t = &t[n..];
            if t.is_empty() {
                return Some(value);
            }
            if t.key(0) != "&" {
                return None;
            }
            t = &t[1..];
        }
    }
    pub fn assignment(&mut self, name: &str, t: &Words, constant: bool) {
        self.local.remove(name);
        if private(name) {
            return;
        }
        self.learn(|values, routes| {
            paths::learn(values, t, Who::Name(name.to_owned()), routes);
        });
        if let Some(value) = self.expression(t, true).filter(|s| safe(s)) {
            if constant {
                self.constants.insert(name.to_string(), value);
            } else {
                self.local.insert(name.to_string(), value);
            }
        }
    }
}

/// A database file can be a useful citation. Only the value of the file
/// parameter may leave the connection string, never a server or credentials.
pub(super) fn database_file(s: &str) -> Option<&str> {
    for part in s.split(';') {
        let Some((key, path)) = part.split_once('=') else {
            continue;
        };
        let path = path.trim();
        if matches!(
            key.trim().to_ascii_lowercase().as_str(),
            "database" | "dbq" | "data source"
        ) && matches!(
            path.rsplit('.').next()?.to_ascii_lowercase().as_str(),
            "db" | "sqlite" | "sqlite3" | "mdb" | "accdb"
        ) && !path.contains('=')
            && safe(path)
        {
            return Some(path);
        }
    }
    None
}

pub(super) fn program(name: &str, arg: Option<String>) -> String {
    static PYTHON: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"^\s*import\s+([\pL_]\w*(?:\.[\pL_]\w*)*)\s*;\s*([\pL_]\w*(?:\.[\pL_]\w*)*)\.([\pL_]\w*)\(\s*\)\s*$"
    ).unwrap()
    });
    let arg = arg.as_deref().unwrap_or("");
    match name {
        "runpython" => {
            if let Some(m) = PYTHON.captures(arg)
                && m[1] == m[2]
                && safe(arg)
            {
                return format!(
                    "runs Python function {}.{}() through RunPython",
                    &m[1], &m[3]
                );
            }
            "runs Python through RunPython".into()
        }
        _ => {
            let via = if name == "runfrozenpython" {
                " through RunFrozenPython"
            } else {
                ""
            };
            if !arg.is_empty() && safe(arg) && !arg.contains([';', '=', '|', '&', '\n', '\r']) {
                let file = if let Some(quoted) = arg.strip_prefix('"') {
                    quoted.split('"').next().unwrap_or_default()
                } else {
                    arg.split_whitespace().next().unwrap_or_default()
                };
                if !file.is_empty()
                    && (file.to_ascii_lowercase().ends_with(".exe") || super::lex::identifier(file))
                {
                    let file = folders::path(file, Last::File);
                    return format!("starts program {file}{via}");
                }
            }
            format!("starts a program{via}")
        }
    }
}
