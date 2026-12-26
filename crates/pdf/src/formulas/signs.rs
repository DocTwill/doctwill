//! What a glyph of a mathematical font is called in LaTeX.
use std::collections::HashMap;
use std::sync::OnceLock;

/// What a sign does in a formula. It tells where another one may follow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Class {
    Letter,
    Digit,
    Ordinary,
    /// A sign that has limits, such as a sum.
    Large,
    Binary,
    Relation,
    Open,
    Close,
    Punctuation,
    Accent,
    Root,
    /// A sign that has no command.
    Unknown,
}

/// The shape of the letters of a font.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Alphabet {
    /// The slanted letters of formulas.
    Italic,
    BoldItalic,
    /// Upright letters, as in names of functions and in the text around.
    Roman,
    Bold,
    /// The slanted letters of a text.
    TextItalic,
    TextBoldItalic,
    /// The same on a page whose formulas have slanted letters of their own.
    Word,
    Sans,
    Mono,
    Calligraphic,
    Script,
    Fraktur,
    Blackboard,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Sign {
    pub latex: String,
    pub class: Class,
    pub alphabet: Alphabet,
}

/// What the table says of a glyph: its class, its LaTeX, and its alphabet
/// if it is a letter of another one than the rest of its font. `None` for a
/// sign without a command.
type Meaning = Option<(Class, &'static str, Option<Alphabet>)>;

/// The signs of one font.
pub(super) struct Family {
    /// The alphabet of the letters that are named by themselves.
    pub alphabet: Alphabet,
    /// The font that has the signs which are not told here.
    back: &'static str,
    names: HashMap<&'static str, Meaning>,
}

struct Tables {
    families: HashMap<&'static str, Family>,
    /// What a name means in the first font that has it.
    all: HashMap<&'static str, Meaning>,
}

fn alphabet(letter: char) -> Option<Alphabet> {
    use Alphabet::*;
    Some(match letter {
        'i' => Italic,
        'I' => BoldItalic,
        'r' => Roman,
        'b' => Bold,
        't' => TextItalic,
        's' => Sans,
        'm' => Mono,
        'c' => Calligraphic,
        'S' => Script,
        'f' => Fraktur,
        'k' => Blackboard,
        _ => return None,
    })
}

fn tables() -> &'static Tables {
    static TABLES: OnceLock<Tables> = OnceLock::new();
    TABLES.get_or_init(|| {
        let mut out = Tables {
            families: HashMap::new(),
            all: HashMap::new(),
        };
        let mut family = "";
        for line in include_str!("signs.txt").lines() {
            let mut parts = line.splitn(3, ' ');
            let (Some(name), Some(class), Some(latex)) = (parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            if let Some(name) = name.strip_prefix('[') {
                family = name;
                let family = Family {
                    alphabet: class
                        .chars()
                        .next()
                        .and_then(alphabet)
                        .unwrap_or(Alphabet::Italic),
                    back: latex.trim_end_matches(']'),
                    names: HashMap::new(),
                };
                out.families.insert(name, family);
                continue;
            }
            let mut own = None;
            let class = match class {
                "O" => Class::Large,
                "b" => Class::Binary,
                "r" => Class::Relation,
                "(" => Class::Open,
                ")" => Class::Close,
                "p" => Class::Punctuation,
                "a" => Class::Accent,
                "v" => Class::Root,
                "o" => Class::Ordinary,
                "?" => Class::Unknown,
                letter if letter.starts_with('l') => {
                    own = letter.chars().nth(1).and_then(alphabet);
                    Class::Letter
                }
                _ => continue,
            };
            let meaning = (class != Class::Unknown).then_some((class, latex, own));
            let Some(family) = out.families.get_mut(family) else {
                continue;
            };
            family.names.insert(name, meaning);
            if family.back == "-" && meaning.is_some() {
                out.all.entry(name).or_insert(meaning);
            }
        }
        out
    })
}

/// The font of formulas with this name: a word of small letters. The font of
/// the text of TeX and the characters of Unicode are in the table for others.
pub(super) fn family(name: &str) -> Option<(&'static str, &'static Family)> {
    let families = &tables().families;
    // Fonts whose glyphs have the names of other ones.
    let name = match name {
        "mtmi" | "rmtmi" | "kpmitalic" => "cmmi",
        "mtsy" | "kpmsy" => "cmsy",
        "mtex" | "kpmex" => "cmex",
        "rntxmi" => "newtxmi",
        _ => name,
    };
    let known = |name: &str| {
        let found = families
            .get_key_value(name)
            .filter(|_| !matches!(name, "cmr" | "unicode"));
        found.map(|(name, family)| (*name, family))
    };
    known(name)
        .or_else(|| {
            let styles = ["regular", "italic", "oblique", "bold", "medium", "book"];
            styles
                .iter()
                .find_map(|style| known(name.strip_suffix(style)?))
        })
        .or_else(|| {
            // The MathDesign fonts have one set of names for each kind of text.
            let kind = name.strip_prefix("mathdesign")?;
            let kinds = [
                "mathitalic",
                "mathdesignsymbola",
                "mathdesignsymbolb",
                "symbol",
                "extension",
            ];
            let kind = kinds.iter().find(|end| kind.ends_with(*end))?;
            known(match *kind {
                "mathitalic" => "mathdesignchregularmathitalic",
                "mathdesignsymbola" => "mathdesignchregularmathdesignsymbola",
                "mathdesignsymbolb" => "mathdesignchregularmathdesignsymbolb",
                "symbol" => "mathdesignchregularsymbol",
                _ => "mathdesignchregularextension",
            })
        })
}

/// What the table says of a name in this font alone. Some fonts call their
/// signs by the names of letters: "p" is a bracket in those of mathabx.
pub(super) fn own(font: &str, name: &str) -> Option<Meaning> {
    tables().families.get(font)?.names.get(name).copied()
}

/// These Type 1 faces give the names of letters to mathematical signs.
/// Keep ordinary text fonts on their usual path, without loading the table.
pub(crate) fn mathabx(base: &str) -> Option<&'static str> {
    let start = base.rsplit('+').next()?.get(..3)?;
    if !start.eq_ignore_ascii_case("tex") {
        return None;
    }
    super::face::family_of(base).filter(|set| matches!(*set, "texmatha" | "texmathb" | "texmathx"))
}

/// Share the face-specific names and the spellings of the formula reader.
/// A sign with no single Unicode equivalent still belongs to that reader.
pub(crate) fn plain_sign(set: &str, name: &str) -> Option<char> {
    let (class, latex, _) = own(set, name)??;
    if matches!(class, Class::Accent | Class::Letter) {
        return None;
    }
    let mut chars = latex.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        return Some(c);
    }
    match latex {
        "\\{" => return Some('{'),
        "\\}" => return Some('}'),
        "\\|" => return Some('‖'),
        "[\\![" => return Some('⟦'),
        "]\\!]" => return Some('⟧'),
        "\\lgroup" => return Some('⟮'),
        "\\rgroup" => return Some('⟯'),
        _ => (),
    }
    static SIGNS: OnceLock<HashMap<&str, char>> = OnceLock::new();
    let signs = SIGNS.get_or_init(|| {
        let mut out = HashMap::new();
        for (&hex, &entry) in &tables().families["unicode"].names {
            let Some((_, sign, _)) = entry else { continue };
            let Some(c) = u32::from_str_radix(hex, 16).ok().and_then(char::from_u32) else {
                continue;
            };
            // A command can also name a punctuation mark. Prefer its
            // mathematical operator regardless of the hash table order.
            let rank = |c: char| (matches!(c, '\u{2200}'..='\u{22ff}'), std::cmp::Reverse(c));
            out.entry(sign)
                .and_modify(|old| {
                    if rank(c) > rank(*old) {
                        *old = c
                    }
                })
                .or_insert(c);
        }
        out
    });
    signs.get(latex).copied()
}

/// What a glyph is by its name in one of the fonts of the table.
pub(super) fn named(font: &str, name: &str) -> Option<Meaning> {
    let tables = tables();
    let family = tables.families.get(font)?;
    let own = family.names.get(name);
    let back = || tables.families.get(family.back)?.names.get(name);
    own.or_else(back).or_else(|| tables.all.get(name)).copied()
}

const DIGITS: [&str; 10] = [
    "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine",
];

/// The digit that a name stands for.
pub(super) fn digit(name: &str) -> Option<usize> {
    DIGITS.iter().position(|digit| *digit == name)
}

/// The character that a name such as "uni2264" or "u1D465.st" stands for.
pub(super) fn numbered(name: &str) -> Option<char> {
    let name = name.split('.').next()?;
    let digits = name
        .strip_prefix("uni")
        .or_else(|| name.strip_prefix('u'))?;
    let number = (4..=6)
        .contains(&digits.len())
        .then(|| u32::from_str_radix(digits, 16).ok())?;
    char::from_u32(number?)
}

/// The sign of a character.
pub(super) fn character(c: char) -> Option<(Class, String)> {
    let class = match c {
        '0'..='9' => Class::Digit,
        '=' | '<' | '>' | ':' => Class::Relation,
        '+' | '*' => Class::Binary,
        '(' | '[' => Class::Open,
        ')' | ']' => Class::Close,
        ',' | ';' | '.' => Class::Punctuation,
        '/' | '|' | '!' | '?' | '@' | '\'' | '"' | '`' => Class::Ordinary,
        '-' | '\u{2010}' | '\u{2011}' => Class::Ordinary,
        '\u{2212}' => return Some((Class::Binary, "-".into())),
        '{' => return Some((Class::Open, "\\{".into())),
        '}' => return Some((Class::Close, "\\}".into())),
        '%' | '&' | '#' | '$' | '_' => return Some((Class::Ordinary, format!("\\{c}"))),
        '\\' => return Some((Class::Ordinary, "\\backslash".into())),
        '~' => return Some((Class::Ordinary, "\\sim".into())),
        '^' => return Some((Class::Ordinary, "\\wedge".into())),
        _ => {
            if let Some(Some((class, latex, _))) = named("unicode", &format!("{:04X}", c as u32)) {
                return Some((class, latex.to_owned()));
            }
            if !c.is_alphabetic() {
                return None;
            }
            Class::Letter
        }
    };
    Some((class, c.to_string()))
}

/// The Greek letters as the mathematical alphabets have them, from the
/// capitals on. An empty one looks like a Latin letter.
pub(super) const GREEK: [&str; 58] = [
    "A",
    "B",
    "\\Gamma",
    "\\Delta",
    "E",
    "Z",
    "H",
    "\\Theta",
    "I",
    "K",
    "\\Lambda",
    "M",
    "N",
    "\\Xi",
    "O",
    "\\Pi",
    "P",
    "\\Theta",
    "\\Sigma",
    "T",
    "\\Upsilon",
    "\\Phi",
    "X",
    "\\Psi",
    "\\Omega",
    "\\nabla",
    "\\alpha",
    "\\beta",
    "\\gamma",
    "\\delta",
    "\\varepsilon",
    "\\zeta",
    "\\eta",
    "\\theta",
    "\\iota",
    "\\kappa",
    "\\lambda",
    "\\mu",
    "\\nu",
    "\\xi",
    "o",
    "\\pi",
    "\\rho",
    "\\varsigma",
    "\\sigma",
    "\\tau",
    "\\upsilon",
    "\\varphi",
    "\\chi",
    "\\psi",
    "\\omega",
    "\\partial",
    "\\epsilon",
    "\\vartheta",
    "\\varkappa",
    "\\phi",
    "\\varrho",
    "\\varpi",
];

/// The command for a letter of a Greek text that stands in a formula alone.
pub(super) fn greek(letter: &str) -> Option<&'static str> {
    let code = u32::from(
        letter
            .chars()
            .next()
            .filter(|c| c.len_utf8() == letter.len())?,
    );
    let at = |first: u32, from: usize| {
        let at = code.checked_sub(first).filter(|at| *at < 25)?;
        GREEK.get(from + at as usize).copied()
    };
    at(0x391, 0).or_else(|| at(0x3b1, 26))
}

/// A letter or a digit of the mathematical alphabets of Unicode.
pub(super) fn mathematical(c: char) -> Option<Sign> {
    use Alphabet::*;
    const LETTERS: [Alphabet; 13] = [
        Bold, Italic, BoldItalic, Script, Script, Fraktur, Blackboard, Fraktur, Sans, Sans, Sans,
        Sans, Mono,
    ];
    const OTHERS: [Alphabet; 5] = [Bold, Italic, BoldItalic, BoldItalic, BoldItalic];
    const DIGITS: [Alphabet; 5] = [Bold, Blackboard, Sans, Sans, Mono];
    let sign = |latex: String, class, alphabet| {
        Some(Sign {
            latex,
            class,
            alphabet,
        })
    };
    let letter = |at: usize, alphabet| {
        let first = if at < 26 { b'A' } else { b'a' - 26 };
        let letter = char::from(first + at as u8);
        sign(letter.to_string(), Class::Letter, alphabet)
    };
    let code = c as usize;
    match code {
        0x1D400..=0x1D6A3 => {
            let at = code - 0x1D400;
            letter(at % 52, LETTERS[at / 52])
        }
        0x1D6A4 => sign("\\imath".into(), Class::Ordinary, Italic),
        0x1D6A5 => sign("\\jmath".into(), Class::Ordinary, Italic),
        0x1D6A8..=0x1D7C9 => {
            let at = code - 0x1D6A8;
            let latex = GREEK[at % 58];
            let class = match latex.starts_with('\\') {
                true => Class::Ordinary,
                false => Class::Letter,
            };
            sign(latex.into(), class, OTHERS[at / 58])
        }
        0x1D7CE..=0x1D7FF => {
            let at = code - 0x1D7CE;
            sign((at % 10).to_string(), Class::Digit, DIGITS[at / 10])
        }
        _ => {
            const OLDER: [(char, char, Alphabet); 24] = [
                ('ℎ', 'h', Italic),
                ('ℬ', 'B', Script),
                ('ℰ', 'E', Script),
                ('ℱ', 'F', Script),
                ('ℋ', 'H', Script),
                ('ℐ', 'I', Script),
                ('ℒ', 'L', Script),
                ('ℳ', 'M', Script),
                ('ℛ', 'R', Script),
                ('ℯ', 'e', Script),
                ('ℊ', 'g', Script),
                ('ℴ', 'o', Script),
                ('ℭ', 'C', Fraktur),
                ('ℌ', 'H', Fraktur),
                ('ℑ', 'I', Fraktur),
                ('ℜ', 'R', Fraktur),
                ('ℨ', 'Z', Fraktur),
                ('ℂ', 'C', Blackboard),
                ('ℍ', 'H', Blackboard),
                ('ℕ', 'N', Blackboard),
                ('ℙ', 'P', Blackboard),
                ('ℚ', 'Q', Blackboard),
                ('ℝ', 'R', Blackboard),
                ('ℤ', 'Z', Blackboard),
            ];
            let (_, letter, alphabet) = OLDER.iter().find(|(older, ..)| *older == c)?;
            sign(letter.to_string(), Class::Letter, *alphabet)
        }
    }
}

/// Names of functions that LaTeX has a command for.
pub(super) const FUNCTIONS: [&str; 34] = [
    "arccos", "arcsin", "arctan", "arg", "cos", "cosh", "cot", "coth", "csc", "deg", "det", "dim",
    "exp", "gcd", "hom", "inf", "ker", "lg", "lim", "liminf", "limsup", "ln", "log", "max", "min",
    "mod", "sec", "sin", "sinh", "sup", "tan", "tanh", "Pr", "injlim",
];

#[cfg(test)]
mod tests {
    use super::*;

    fn sign(font: &str, name: &str) -> Option<(Class, &'static str)> {
        named(font, name)
            .flatten()
            .map(|(class, latex, _)| (class, latex))
    }

    #[test]
    fn the_same_name_means_what_its_font_says() {
        assert_eq!(sign("cmsy", "similar"), Some((Class::Relation, "\\sim")));
        assert_eq!(
            sign("msbm", "similar"),
            Some((Class::Relation, "\\thicksim"))
        );
        assert_eq!(
            sign("cmsy", "emptyset"),
            Some((Class::Ordinary, "\\emptyset"))
        );
        assert_eq!(
            sign("msbm", "emptyset"),
            Some((Class::Ordinary, "\\varnothing"))
        );
        assert_eq!(
            sign("cmmi", "epsilon1"),
            Some((Class::Ordinary, "\\epsilon"))
        );
        assert_eq!(
            sign("cmmi", "epsilon"),
            Some((Class::Ordinary, "\\varepsilon"))
        );
        assert_eq!(
            sign("cmex", "summationdisplay"),
            Some((Class::Large, "\\sum"))
        );
        assert_eq!(sign("txsys", "lessequal"), Some((Class::Relation, "\\leq")));
        assert_eq!(sign("cmsy", "nothing"), None);
        assert_eq!(own("texmatha", "p").flatten().map(|own| own.1), Some("("));
        assert_eq!(own("cmmi", "p"), None);
        assert_eq!(family("mtsy").map(|(name, _)| name), Some("cmsy"));
        assert_eq!(family("cmr").map(|(name, _)| name), None);
    }

    #[test]
    fn a_number_in_a_name_is_a_character() {
        assert_eq!(numbered("uni2264"), Some('≤'));
        assert_eq!(numbered("u1D465.st"), Some('𝑥'));
        assert_eq!(numbered("union"), None);
        assert_eq!(character('≤'), Some((Class::Relation, "\\leq".into())));
        // In a text it may be a letter of a word.
        assert_eq!(character('α'), Some((Class::Letter, "α".into())));
        let all = ["α", "ω", "Γ", "Ω", "ς", "Α", "a", "αβ", "", "é", "΅"].map(greek);
        let known = [
            "\\alpha",
            "\\omega",
            "\\Gamma",
            "\\Omega",
            "\\varsigma",
            "A",
        ]
        .map(Some);
        assert_eq!(all[..6], known);
        assert_eq!(all[6..], [None; 5]);
        assert_eq!(character('é'), Some((Class::Letter, "é".into())));
    }
}
