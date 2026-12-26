//! Only export strings in a recognized role. Fold the entire expression before
//! checking it. In particular a missing operand never exposes a quoted fragment.
use super::{
    lex::{Syntax, Token, Words},
    paths,
};
use crate::folders::{
    self, Last,
    known::{self, Facts, Routes, Who},
};
use regex::Regex;
use std::{
    cell::{OnceCell, RefCell},
    collections::{HashMap, HashSet},
    sync::LazyLock,
};

const TEXT: usize = 1024;
/// Names of one project that are kept with their judgement.
const NAMES: usize = 1 << 14;
/// Passwords of one project that are looked for in longer texts.
const MARKS: usize = 64;
pub(super) const HOME: &str = "[workbook folder]";
/// Words for a password without the blanks between them.
macro_rules! passwords {
    ($($more:literal)?) => {
        concat!(
            "(?i-u)", $($more,)?
            r"pass(word|wd|phrase|code|key)|pwd|kennwort|passwort|wachtwoord|adgangskode|kodeord|salasana|motdepasse|",
            r"contrasen[ay]|senha|katasandi|matkhau|jelszo|lozink|sifre|passord|losenord|haslo|hasla|hasle|heslo|hesla|",
            r"hesle|heslu|geslo|gesla|geslu|parola|parole"
        )
    };
}
static PASSWORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(passwords!()).unwrap());
/// Those, and the ones for a key or a token.
static SECRET: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(passwords!(
        r"secret|token|bearer|privatekey|apikey|consumerkey|accesskey|accesscode|authorization|connectionstring|clientid|credential|uid=|userid=|username=|user=|usr=|login=|logon=|pass=|psw=|pw=|signature=|server=|host=|provider=|driver=|catalog=|database=|datasource=|dsn=|key=|auth=|://|@|"
    ))
    .unwrap()
});
/// The same in other letters. The Korean for a number of equipment ends like the short word for a
/// password, `비번`. A code page can hold the marks of a letter as signs of their own.
static FOREIGN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"密[碼码钥鑰]|秘[钥鑰]|金鑰|口令|通行[碼码]|授[权權][碼码]|令牌|",
        r"パスワード|ﾊﾟｽﾜｰﾄﾞ|パスコード|暗証|合言葉|暗号(キー|ｷｰ)|((?i:api)|アクセス|認証|秘密)(キー|ｷｰ)|トークン|ﾄｰｸﾝ|",
        r"비밀(번호|키)|비번([^호]|$)|패스워드|암호|((?i:api)|인증)키|토큰|",
        r"(?i:contraseñ[ay]|jelszó|lösenord|m[aâậ]\x{323}?tkh[aâẩ]\x{309}?u|ş[iİ]\x{307}?fre|s(İ|i\x{307})fre|hasł[oaue]|parolă|",
        r"парол|סיסמ|كلمة(ال)?(مرور|سر)|รหัสผ่าน|κωδικ(ός|ό|ού)πρόσβασης)"
    ))
    .unwrap()
});
/// What only may be such a word, since others hold it: `Closes if ready` does without its blanks,
/// `hasLocation` with one more letter.
static DOUBT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i-u)sifre|passord|losenord|hasl(o|a|u|e)|hesl(o|a|u|e)|gesl(o|a|u|e)|parol(a|e)")
        .unwrap()
});
/// It is one where it stands alone, or in a name such as `yeniSifre`.
static ALONE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?:\b|_)(?i:sifre|passord|losenord)|(?:\b|_)(?i:(?:hasl|hesl|gesl)(?:o|a|u|em|om)|parol(?:a|ei))(?:\b|[_\d])|",
        r"(?:\b|_)(?i:parola)\p{Lu}|\p{Ll}(?:Sifre|(?:Haslo|Heslo|Geslo|Parola|Passord|Losenord)(?:\b|[_\d]))"
    ))
    .unwrap()
});
/// Words for a password in what a macro tells or asks people.
static ASKS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i-u:pass[ _-]?(word|wd|phrase|code|key)|access[ _-]?code|credential|kennwort|passwort|wachtwoord|adgangskode|",
        r"kodeord|salasana|mot +de +passe|contrasen[ay]|kata +sandi|mat +khau|jelszo|lozink)|",
        r"\b(?i:pwd|pin|clave|log[ -]?[io]n|senha)\b"
    ))
    .unwrap()
});

/// A text without its blanks and the signs that a macro can put between the parts of a word.
fn compact(text: &str) -> String {
    let part = |c: &char| c.is_whitespace() || matches!(c, '_' | '-' | '"' | '\'' | &GAP | &OWN);
    text.chars().filter(|c| !part(c)).collect()
}

/// Whether a text speaks of a secret, in its `compact` form.
fn speaks(text: &str, compact: &str) -> bool {
    speaks_of(&SECRET, text, compact)
}

fn speaks_of(words: &Regex, text: &str, compact: &str) -> bool {
    if foreign(compact) {
        return true;
    }
    let mut doubt = false;
    for word in words.find_iter(compact) {
        doubt = DOUBT.is_match(word.as_str());
        if !doubt {
            return true;
        }
    }
    doubt && ALONE.is_match(text)
}

pub(super) fn foreign(compact: &str) -> bool {
    !compact.is_ascii() && FOREIGN.is_match(compact)
}

fn digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit())
}

/// Whether a text speaks of a password.
pub(super) fn asks(text: &str) -> bool {
    ASKS.is_match(text)
        || DOUBT.is_match(text) && ALONE.is_match(text)
        || !text.is_ascii() && foreign(&text.split_whitespace().collect::<String>())
        || names(text).any(|(name, _)| entry(name))
}

/// Whether a longer text can name a password. It is a quick look, which finds too many.
pub(crate) fn mentions(text: &str) -> bool {
    hints(text) || speaks(text, &compact(text))
}

/// Whether a text can hold one of the short words for a password: `pw`, `pin`, `haslo`.
fn hints(text: &str) -> bool {
    let bytes = text.as_bytes();
    (0..bytes.len()).any(|at| {
        let is = |words: &[&str]| {
            words.iter().any(|word| {
                let found = bytes.get(at..at + word.len());
                found.is_some_and(|found| found.eq_ignore_ascii_case(word.as_bytes()))
            })
        };
        match bytes[at] | 0x20 {
            b'p' => is(&["pw", "pin", "psw", "pass", "parol"]),
            b'm' => is(&["mdp"]),
            b'c' => is(&["clave"]),
            b'l' => is(&["login"]),
            b's' => is(&["slo", "sło", "sŁo"]),
            b'i' => is(&["ifre"]),
            b'e' => is(&["enord"]),
            _ => false,
        }
    })
}

/// Whether a sign belongs to a word of a text or to a name of the code.
fn part(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The words of a text that can be the name of a password, each with what stands behind it.
fn names(text: &str) -> impl Iterator<Item = (&str, &str)> {
    let mut rest = if hints(text) { text } else { "" };
    std::iter::from_fn(move || {
        let word = rest.trim_start_matches(|c| !part(c));
        let (word, after) = word.split_at(word.find(|c| !part(c)).unwrap_or(word.len()));
        rest = after;
        (!word.is_empty()).then_some((word, after))
    })
    .filter(|(word, _)| hints(word))
}

/// Whether a text tells the password that it names: `PIN: 1234`, `The gmailPw is x7Kq`. The longer
/// words, such as `password`, hide a text on their own.
fn tells(text: &str) -> bool {
    // A name alone comes here again and again.
    if !text.contains([' ', ':', '=', '-', '\t', '\n', '\r', GAP]) {
        return false;
    }
    let digit = |s: &str| s.contains(|c: char| c.is_ascii_digit());
    let long = |s: &str, least: usize| s.chars().nth(least - 1).is_some();
    let words = || text.split(|c| !part(c));
    if text.starts_with('=') {
        // A formula compares it: `=IF(userPw="x7Kq",1,2)`
        let number = |word: &str| word.len() > 3 && digits(word);
        let mut quoted = text.split('"').skip(1).step_by(2);
        return names(text).any(|(name, _)| entry(name))
            && (words().any(number) || quoted.any(|value| long(value, 3)));
    }
    // `The PIN 1234 is wrong`, but not a name such as `Pin12`.
    let numbered = OnceCell::new();
    let numbered = || {
        *numbered.get_or_init(|| {
            let mut previous: &str = "";
            words().filter(|word| !word.is_empty()).any(|word| {
                // A nearby page, room or year does not supply the PIN.
                // Every other number is still checked, in either order.
                let labeled = digits(word)
                    && ["page", "room", "year"]
                        .iter()
                        .any(|kind| previous.eq_ignore_ascii_case(kind));
                previous = word;
                !labeled && long(word, 4) && digit(word) && !hints(word)
            })
        })
    };
    let odd = OnceCell::new();
    let odd = || *odd.get_or_init(|| words().any(|word| odd_case(word) && !hints(word)));
    names(text).any(|(name, rest)| {
        let letters = name.trim_end_matches(|c: char| c.is_ascii_digit());
        let is = |word: &str| letters.eq_ignore_ascii_case(word);
        let (value, link) = behind(rest);
        if !entry(name) {
            // `Pass: 12` counts, and `Login: maria` names a user.
            let mixed = is("clave") || value.contains(char::is_alphabetic);
            let alone = is("pass") || is("login") || is("clave");
            return alone && link == Link::Sign && long(value, 4) && digit(value) && mixed;
        }
        // The pins of a chip have short numbers, and `PIN: wrong` says how it went.
        let named = !is("pin") && (odd() || long(value, 3) && link != Link::Blank);
        numbered() || named || long(value, 4) && (digit(value) || odd_case(value))
    })
}

/// Words between the name of a password and its value. From `STATES` on they say what it is.
const LINKS: [&str; 10] = [
    "code", "number", "nr", "no", "is", "ist", "lautet", "est", "es", "jest",
];
const STATES: usize = 4;

/// Whether a password follows where a text ends: `Your PIN is `, `Kennwort: `.
pub(super) fn leads(text: &str) -> bool {
    let quote = |c: char| c.is_whitespace() || "\"'“„([".contains(c);
    let (mut rest, mut said) = (text.trim_end_matches(quote), false);
    for _ in 0..3 {
        let short = rest.trim_end_matches(|c: char| c.is_whitespace() || matches!(c, ':' | '='));
        said |= short.len() < rest.trim_end().len();
        let word = &short[short.trim_end_matches(part).len()..];
        let is = |other: &&str| word.eq_ignore_ascii_case(other);
        let Some(link) = LINKS.iter().position(&is) else {
            return said && !["login", "clave"].iter().any(is) && asks(word);
        };
        said |= link >= STATES;
        rest = &short[..short.len() - word.len()];
    }
    false
}

/// How a value stands behind its name.
#[derive(Clone, Copy, PartialEq)]
enum Link {
    /// `PIN: x`, `PIN = x`
    Sign,
    /// `The PIN is x`
    Word,
    Blank,
}

/// What can be the value of a name in a text, and how it stands there.
fn behind(rest: &str) -> (&str, Link) {
    // No password is longer, and a text can hold many names.
    let end = rest.char_indices().nth(96).map_or(rest.len(), |(at, _)| at);
    let blank = |c: char| c.is_whitespace() || "\"'“”‘’„«»()[]{}<>.,".contains(c);
    let mut link = Link::Blank;
    let mut rest = rest[..end].trim_start_matches(blank);
    for _ in 0..3 {
        let word = &rest[..rest.find(|c| !part(c)).unwrap_or(rest.len())];
        let Some(at) = LINKS.iter().position(|w| word.eq_ignore_ascii_case(w)) else {
            break;
        };
        if at >= STATES {
            link = Link::Word;
        }
        rest = rest[word.len()..].trim_start_matches(blank);
    }
    if rest.starts_with([':', '=']) {
        link = Link::Sign;
    }
    let rest = rest.trim_start_matches(|c| blank(c) || ":=-–→".contains(c));
    let ends = |c: char| c.is_whitespace() || "\"“”„«»()[]{}<>,;".contains(c) || c == GAP;
    let value = &rest[..rest.find(ends).unwrap_or(rest.len())];
    let value = value.trim_end_matches(['.', '!', '?', ':', '\'', '’']);
    (value, link)
}

/// Whether a word has a capital behind a small letter, or small letters behind two capitals, which
/// the words of a sentence do not have.
fn odd_case(word: &str) -> bool {
    let signs: Vec<_> = word.chars().take(64).collect();
    signs
        .windows(2)
        .any(|two| two[0].is_lowercase() && two[1].is_uppercase())
        || (signs.windows(3))
            .any(|w| w[0].is_uppercase() && w[1].is_uppercase() && w[2].is_lowercase())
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
        _ if signs_in(call) => 0,
        _ => usize::MAX,
    }
}

/// Whether a call opens something with a password or a key, by its name. `LogInfo`, `AssignInstance`
/// and `CryptoPrice` do not.
fn signs_in(call: &str) -> bool {
    let has = |part: &str, others: &[&str]| {
        let mut rest = call;
        while let Some(at) = rest.find(part) {
            let end = at + part.len();
            let other =
                |other: &&str| rest[end..].starts_with(*other) || rest[..at].ends_with(*other);
            if !others.iter().any(other) {
                return true;
            }
            rest = &rest[end..];
        }
        false
    };
    has("crypt", &["ocom", "ocu", "oco", "opr", "oas"])
        || has("login", &["f", "it", "put", "sert"])
        || has("signin", &["as", "de"])
        || call.contains("logon")
}

/// Which arguments of a call are the password itself. `asked` also has what stands beside one, such
/// as a user or a server.
pub(super) fn passwords(call: &str, args: usize) -> &'static [usize] {
    match call {
        // The others say what stays open.
        "protect" | "unprotect" | "unprotectsharing" => &[0, 2],
        "protectsharing" => &[1, 2, 5],
        "saveas" | "saveas2" => &[2, 3, 5],
        // A connection, a request to the web, a workbook and a document of Word.
        "open" => &[2, 4, 5, 7, 8],
        // That of Windows has a request, a target and a scheme before the user.
        "setcredentials" if args > 3 => &[4],
        "setcredentials" => &[1],
        "opencurrentdatabase" | "createworkspace" | "opendsobject" => &[2],
        "opendatabase" | "connectserver" => &[3],
        "mapnetworkdrive" => &[4],
        "connect" | "sendkeys" => &[],
        // `Login(user, password)`, `Decrypt(text, key)`. Those of Windows begin with `Crypt`.
        _ if call.starts_with("crypt") => &[],
        _ if args < 2 => &[0],
        _ => &[1, 2],
    }
}

/// Whether a name says that all that it holds is a password or a key. A token or a connection can
/// be anything else, and so can what is said about a password: `passwordPrompt`.
pub(super) fn holds_one(name: &str) -> bool {
    let small = compact(name).to_lowercase();
    let key = |kind: &&str| small.contains(kind);
    let about = |kind: &&str| small.ends_with(kind);
    let keys = [
        "apikey",
        "accesskey",
        "privatekey",
        "consumerkey",
        "secretkey",
        "clientsecret",
    ];
    name.len() < 256
        && (password(name, false) || keys.iter().any(key))
        && !["change", "check", "reset", "verify", "validate", "show"]
            .iter()
            .any(|verb| small.starts_with(verb))
        && ![
            "title",
            "label",
            "caption",
            "prompt",
            "hint",
            "message",
            "msg",
            "text",
            "ok",
            "valid",
            "length",
            "len",
            "count",
            "form",
            "dialog",
            "char",
            "required",
            "protected",
            "error",
            "attempts",
            "tries",
            "policy",
            "column",
            "col",
            "row",
            "cell",
            "sheet",
            "range",
            "problem",
            "characters",
            "chars",
            "strength",
            "button",
            "btn",
            "url",
            "path",
            "file",
        ]
        .iter()
        .any(about)
}

/// What a whole project uses as passwords, and in its paths.
#[derive(Default)]
pub(super) struct Kept {
    /// Variables and constants that modules declare outside of their procedures.
    pub names: HashSet<String>,
    pub texts: HashSet<String>,
    /// Those of the texts that look like nothing else, so that a longer text can tell them.
    marks: Vec<String>,
    /// Variables that hold a password which comes from somewhere else. Their values are not told.
    pub veiled: HashSet<String>,
    /// The same variables, and functions.
    pub routes: Routes,
    /// Names that were judged before. The code uses them again and again.
    judged: RefCell<HashMap<String, bool>>,
}

impl Kept {
    pub fn new(names: HashSet<String>, texts: HashSet<String>, routes: Routes) -> Self {
        let mark = |text: &&String| {
            let letters = text.chars().any(char::is_alphabetic);
            let digits = text.chars().any(|c| c.is_ascii_digit());
            text.chars().nth(3).is_some() && (letters && digits || odd_case(text))
        };
        Self {
            marks: texts.iter().filter(mark).take(MARKS).cloned().collect(),
            names,
            texts,
            routes,
            ..Self::default()
        }
    }
    /// Whether a text is a password of the project, or tells one beside other words.
    pub fn tells(&self, text: &str) -> bool {
        let tells = |mark: &String| {
            text.match_indices(mark.as_str()).any(|(at, _)| {
                !text[..at].ends_with(part) && !text[at + mark.len()..].starts_with(part)
            })
        };
        self.texts.contains(text) || self.marks.iter().any(tells)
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
    let compact = match alone {
        true => compact(&s.replace('@', "")),
        false => compact(s),
    };
    // A key or a token has no backslash, but a long path has some.
    let mut words = s.split(|c: char| c.is_whitespace() || matches!(c, GAP | OWN | '\\'));
    !s.contains(odd)
        && !speaks(s, &compact)
        && !tells(s)
        && !words.any(|word| {
            word.len() >= 32
                && word.is_ascii()
                && word.bytes().any(|b| b.is_ascii_digit())
                && !descriptive_file(word)
        })
}

/// A document ending and a readable stem distinguish a file name from
/// an opaque key. A string of hex digits still looks like a key with
/// any extension. Secret uses and local folders are filtered separately.
fn descriptive_file(word: &str) -> bool {
    let Some((stem, _)) = word.rsplit_once('.') else {
        return false;
    };
    folders::document(word)
        && stem
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-_()".contains(&b))
        && stem
            .bytes()
            .any(|b| b.is_ascii_alphabetic() && !b.is_ascii_hexdigit())
        && stem.as_bytes().windows(4).any(|part| {
            part.iter().all(u8::is_ascii_lowercase) || part.iter().all(u8::is_ascii_uppercase)
        })
}

/// A camel-case test such as hasLo is distinct from an unbroken
/// password name. This only applies to flags and bare conditions.
pub(super) fn predicate(name: &str) -> bool {
    name.strip_prefix("has").is_some_and(|word| {
        matches!(word.as_bytes(), [b'A'..=b'Z', b'a'..=b'z']) && !holds(word, true)
    })
}

/// A variable or a parameter whose name says that it holds something that nobody should read. Short
/// names count only as a whole word: `pw`, `strPin`.
pub(crate) fn private(name: &str) -> bool {
    !safe(name) || holds(name, true)
}

/// Whether a name of any length says that it holds a password. A long one with a number in it is no
/// key. With `also` a key or a token counts too, and so do the short words that mean something else in
/// most tables: how a test went, a user, a code or a week.
pub(crate) fn password(name: &str, also: bool) -> bool {
    let words = if also { &SECRET } else { &PASSWORD };
    speaks_of(words, name, &compact(name)) || holds(name, also)
}

fn holds(name: &str, also: bool) -> bool {
    let mut words = vec![String::new()];
    let (mut small, mut large) = (false, false);
    let mut chars = name.chars().peekable();
    while let Some(c) = chars.next() {
        // `userPin` has two words, and so has `SAPPin`.
        let last = large && chars.peek().is_some_and(|c| c.is_lowercase());
        if matches!(c, '_' | '.') || c.is_ascii_digit() || c.is_uppercase() && (small || last) {
            words.push(String::new());
        }
        (small, large) = (c.is_lowercase(), c.is_uppercase());
        match c {
            // Its small form has a dot of its own.
            'İ' => words.last_mut().unwrap().push('i'),
            _ if c.is_alphabetic() => words.last_mut().unwrap().extend(c.to_lowercase()),
            _ => (),
        }
    }
    // Names come here in small letters too, so that `strpin` has to fall apart without them.
    let short = |word: &str| {
        matches!(word, "pw" | "psw" | "pswd" | "pin" | "mdp")
            || also && matches!(word, "pass" | "kw" | "clave" | "login")
            || ["sifre", "şifre", "passord", "losenord", "parola"]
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
    if speaks(s, &compact) || tells(s) {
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

/// Whether an entry of a list, a field or a setting that has this name holds a password: `gmailPw`.
/// What others have can as well be a user, a key, or that a test went well. A name such as `Token`
/// is not told itself, and neither is the statement around it.
pub(super) fn entry(name: &str) -> bool {
    let mut rest = name.to_owned();
    for word in [
        "login", "Login", "LOGIN", "clave", "Clave", "CLAVE", "kw", "Kw", "KW",
    ] {
        rest = rest.replace(word, "_");
    }
    let small = rest.to_ascii_lowercase();
    let passes = small.contains("pass") && (small.len() < 6 || !small.ends_with("pass"));
    safe(name) && private(&rest) && !passes
}

/// Whether words show a text or a longer number of the code, which can be a password.
pub(super) fn shows(text: &str) -> bool {
    let long = |quote: &str| {
        quote
            .split('”')
            .next()
            .unwrap_or_default()
            .chars()
            .nth(2)
            .is_some()
    };
    let number = |word: &str| word.len() > 2 && word.bytes().all(|c| c.is_ascii_digit());
    text.split('“').skip(1).any(long) || text.split([' ', ',', '(', ')']).any(number)
}

#[derive(Default)]
pub(super) struct Values {
    pub local: HashMap<String, String>,
    pub constants: HashMap<String, String>,
    /// Constants whose value has no words here.
    pub unknown: HashSet<String>,
    /// Variables of this procedure whose value is a password, by what the macro does with them.
    pub secrets: HashSet<String>,
    /// Those that hold one which comes from somewhere else, and the texts and numbers of this line
    /// that are one, by where they stand.
    pub veiled: HashSet<String>,
    pub veils: HashSet<usize>,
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
        if rest.len() != 1 || self.hides(rest.raw(0)) {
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
    /// Whether a text or a number of this line is a password.
    pub fn hides(&self, raw: &str) -> bool {
        !self.veils.is_empty() && self.veils.contains(&paths::at(raw))
    }
    /// Whether the value of a variable or a constant, in lower case, stays untold.
    pub fn silent(&self, name: &str) -> bool {
        self.secret(name) || self.veiled.contains(name) || self.kept.veiled.contains(name)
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
        if self.silent(k) {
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
            if self.hides(t.raw(0)) {
                return None;
            }
            let n = match (t.key(0), t.key(1), t.key(2)) {
                ("string literal", _, _) => {
                    let raw = t.raw(0);
                    let text = raw[1..raw.len() - 1].replace("\"\"", "\"");
                    if self.kept.tells(&text) {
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
    pub fn assignment(&mut self, word: &Token, t: &Words, constant: bool) {
        let name = word.key.as_ref();
        self.local.remove(name);
        if private(name) {
            return;
        }
        self.learn(|values, routes| {
            paths::learn(values, t, Who::Name(name.to_owned()), routes);
        });
        let value = self.expression(t, true).filter(|s| safe(s));
        // `gmailPw` holds one, which its small form does not say, and `passCount` a small number.
        let shown = |s: &String| s.chars().nth(2).is_none() || !self.private(word.raw);
        if let Some(value) = value.filter(shown) {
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
