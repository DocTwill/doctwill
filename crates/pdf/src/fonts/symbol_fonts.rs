// Added by DocTwill to pdf_oxide 0.3.78.
//! The signs that the symbol fonts of Office draw in place of letters.
//!
//! Symbol, the Wingdings fonts and Webdings hold signs at the codes of letters. A file names such a
//! sign by its code in the private use area (U+F020 to U+F0FF), which shows nothing outside the font,
//! or by the letter with that code: `DM/M` where the page shows `ΔM/M`.
//!
//! The signs are those of Adobe's `Symbol` encoding and, for the other fonts, of the sources that the
//! Unicode Consortium names (UTC L2/12-368). Where these name an arrow or a check mark that few fonts
//! have, the plain one stands here: `→` for U+1F86A.
//!
//! WordPerfect brought fonts of its own, and the letters that stand for their signs live on in Word files:
//! `NHTSA=s`, `ALTVs@`, `5 Fg`. Their signs follow each other as in the character sets 4 and 6 of its manual.

const GAPS: &str = "\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}";
/// The signs from 0x20 to 0xFF, 32 to a row. U+FFFD stands where a font has none.
const SYMBOL: [&str; 7] = [
    " !∀#∃%&∋()∗+,−./0123456789:;<=>?",
    "≅ΑΒΧΔΕΦΓΗΙϑΚΛΜΝΟΠΘΡΣΤΥςΩΞΨΖ[∴]⊥_",
    "‾αβχδεφγηιϕκλμνοπθρστυϖωξψζ{|}∼\u{fffd}",
    GAPS,
    "€ϒ′≤⁄∞ƒ♣♦♥♠↔←↑→↓°±″≥×∝∂•÷≠≡≈…⏐⎯↵",
    "ℵℑℜ℘⊗⊕∅∩∪⊃⊇⊄⊂⊆∈∉∠∇®©™∏√⋅¬∧∨⇔⇐⇑⇒⇓",
    "◊〈®©™∑⎛⎜⎝⎡⎢⎣⎧⎨⎩⎪\u{fffd}〉∫⌠⎮⌡⎞⎟⎠⎤⎥⎦⎫⎬⎭\u{fffd}",
];
const WINGDINGS: [&str; 7] = [
    " 🖉✂✁👓🕭🕮🕯☎✆✉🖃📪📫📬📭🗀🗁🗎🗏🗐🗄⏳🖮🖰🖲🖳🖴🖫🖬✇✍",
    "🖎✌🖏👍👎☜☞☝🖗🖐☺😐☹💣🕱🏳🏱✈☼🌢❄🕆✞🕈✠✡☪☯🕉☸♈♉",
    "♊♋♌♍♎♏♐♑♒♓🙰🙵●🔾■□🞐❑❒🞟⧫◆❖🞙⌧⮹⌘🏵🏶🙶🙷\u{fffd}",
    "🄋➀➁➂➃➄➅➆➇➈➉🄌➊➋➌➍➎➏➐➑➒➓🙢🙠🙡🙣🙞🙜🙝🙟∙•",
    "⬝⭘🞆🞈🞊🞋🔿▪◻🟁🟅★🟋🟏🟓🟑⯐⌖⯎⯏⯑✪✰🕐🕑🕒🕓🕔🕕🕖🕗🕘",
    "🕙🕚🕛⮰⮱⮲⮳⮴⮵⮶⮷🙪🙫🙕🙔🙗🙖🙐🙑🙒🙓⌫⌦⮘➢⮙⮛⮈⮊⮉⮋←",
    "→↑↓↖↗↙↘←➔↑↓↖↗↙↘⇦⇨⇧⇩⬄⇳⬁⬀⬃⬂🢬🢭✗✓☒☑\u{fffd}",
];
const WINGDINGS_2: [&str; 7] = [
    " 🖊🖋🖌🖍✄✀🕾🕽🗅🗆🗇🗈🗉🗊🗋🗌🗍📋🗑🗔🖵🖶🖷🖸🖭🖯🖱🖒🖓🖘🖙",
    "🖚🖛👈👉🖜🖝🖞🖟🖠🖡👆👇🖢🖣🖑✗✓☒☑⮽☒⮾⮿🛇⦸🙱🙴🙲🙳‽🙹🙺",
    "🙻🙦🙤🙥🙧🙚🙘🙙🙛⓪①②③④⑤⑥⑦⑧⑨⑩⓿❶❷❸❹❺❻❼❽❾❿\u{fffd}",
    "☉🌕☽☾⸿✝🕇🕜🕝🕞🕟🕠🕡🕢🕣🕤🕥🕦🕧🙨🙩⋅🞄⦁●○🞅🞇🞉⊙⦿🞌",
    "🞍◾■□🞑🞒🞓🞔▣🞕🞖🞗🞘⬩⬥◇🞚◈🞛🞜🞝🞞⬪⬧◊🞠◖◗⯊⯋⯀⯁",
    "⬟⯂⬣⬢⯃⯄🞡🞢🞣🞤🞥🞦🞧🞨🞩🞪🞫🞬🞭🞮🞯🞰🞱🞲🞳🞴🞵🞶🞷🞸🞹🞺",
    "🞻🞼🞽🞾🞿🟀🟂🟄🟆🟉🟊✶🟌🟎🟐🟒✹🟃🟇✯🟍🟔⯌⯍※⁂\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}",
];
const WINGDINGS_3: [&str; 7] = [
    " ←→↑↓↖↗↙↘⭰⭲⭱⭳⭶⭸⭻⭽↔↕⭪⭬⭫⭭⭍⮠⮡⮢⮣⮤⮥⮦⮧",
    "⮐⮑⮒⮓⮀⮃⭾⭿⮄⮆⮅⮇⮏⮍⮎⮌⭮⭯⎋⌤⌃⌥␣⍽⇪⮸←→←→←→",
    "←→←→←→←→↑↓↖↗↙↘↔↕▲▼△▽◀▶◁▷◣◢◤◥🞀🞂🞁\u{fffd}",
    "🞃⯅⯆⯇⯈⮜⮞⮝⮟←→↑↓←→↑↓←→↑↓←→↑↓←→↑↓←→↑",
    "↓←→↑↓←→←→←→←🢜🢝🢞🢟→←→←→←→↑↓←→↑↓←→↑",
    "↓←→↑↓←→↑↓⮨⮩⮪⮫⮬⮭⮮⮯←→↑↓↖↗↙↘←→↑↓↖↗↙",
    "↘←→↑↓↖↗↙↘←→↑↓←→↑↓\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}",
];
const WEBDINGS: [&str; 7] = [
    " 🕷🕸🕲🕶🏆🎖🖇🗨🗩🗰🗱🌶🎗🙾🙼🗕🗖🗗⏴⏵⏶⏷⏪⏩⏮⏭⏸⏹⏺🗚🗳",
    "🛠🏗🏘🏙🏚🏜🏭🏛🏠🏖🏝🛣🔍🏔👁👂🏞🏕🛤🏟🛳🕬🕫🕨🔈🎔🎕🗬🙽🗭🗪🗫",
    "⮔✔🚲⬜🛡📦🛱⬛🚑🛈🛩🛰🟈🕴⬤🛥🚔🗘🗙❓🛲🚇🚍⛳⦸⊖🚭🗮⏐🗯🗲\u{fffd}",
    "🚹🚺🛉🛊🚼👽🏋⛷🏂🏌🏊🏄🏍🏎🚘🗠🛢💰🏷💳👪🗡🗢🗣✯🖄🖅🖃🖆🖹🖺🖻",
    "🕵🕰🖽🖾📋🗒🗓🕮📚🗞🗟🗃🗂🖼🎭🎜🎘🎙🎧💿🎞📷🎟🎬📽📹📾📻🎚🎛📺💻",
    "🖥🖦🖧🕹🎮🕻🕼📟🖁🖀🖨🖩🖿🖪🗜🔒🔓🗝📥📤🕳🌣🌤🌥🌦☁🌨🌧🌩🌪🌬🌫",
    "🌜🌡🛋🛏🍽🍸🛎🛍Ⓟ♿🛆🖈🎓🗤🗥🗦🗧🛪🐿🐦🐟🐕🐈🙬🙮🙭🙯🗺🌍🌏🌎🕊",
];

const WP_TYPOGRAPHIC: [&str; 7] = [
    " ●○■•*¶§¡¿«»£¥₧ƒªº½¼¢²ⁿ®©¤¾³‛’‘‟",
    "”“–—‹›○□†‡™℠℞●◦■▪□▫‒ﬀﬃﬄﬁﬂ…$₣₢₠₤‚",
    "„⅓⅔⅛⅜⅝⅞ⓂⓅ€℅℆‰№—¹␉␌␍␊␤␋♼₩₦₨\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}",
    GAPS,
    GAPS,
    GAPS,
    GAPS,
];
const WP_MATH: [&str; 7] = [
    " −±≤≥∝/∕∖÷∣⟨⟩∼≈≡∈∩∥∑∞¬→←↑↓↔↕▸◂▴▾",
    "⋅·∘∙Å°µ‾×∫∏∓∇∂′″→ℯℓℏℑℜ℘⇄⇆⇒⇐⇑⇓⇔⇕↗",
    "↘↖↙∪⊂⊃⊆⊇∍∅⌈⌉⌊⌋≪≫∠⊗⊕⊖⨸⊙∧∨⊻⊤⊥⌒⊢⊣□\u{fffd}",
    GAPS,
    GAPS,
    GAPS,
    GAPS,
];

/// A symbol font by its place in `FONTS`, or [`Font::DINGBATS`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Font(u8);

static FONTS: [(&str, [&str; 7]); 7] = [
    ("Symbol", SYMBOL),
    ("Wingdings", WINGDINGS),
    ("Wingdings 2", WINGDINGS_2),
    ("Wingdings 3", WINGDINGS_3),
    ("Webdings", WEBDINGS),
    ("WP TypographicSymbols", WP_TYPOGRAPHIC),
    ("WP MathA", WP_MATH),
];
/// The names of these fonts in small letters and without blanks.
const NAMES: [(&str, Font); 14] = [
    ("symbol", Font(0)),
    ("symbolmt", Font(0)),
    ("symbolps", Font(0)),
    ("symbolpropbt", Font(0)),
    ("wingdings", Font(1)),
    ("wingdings2", Font(2)),
    ("wingdings3", Font(3)),
    ("webdings", Font(4)),
    ("wptypographicsymbols", Font(5)),
    ("wpmatha", Font(6)),
    ("zapfdingbats", Font::DINGBATS),
    ("itczapfdingbats", Font::DINGBATS),
    ("zapfdingbatsitc", Font::DINGBATS),
    ("monotypesorts", Font::DINGBATS),
];

/// Glyphs whose codes follow each other: the place of the first one, and how much higher its code
/// is. 0 stands where the codes are not known.
type Run = (u16, i16);

/// The places of the glyphs in these fonts, for a program with so many places. A file that holds a few
/// glyphs of a font leaves the others empty, so that the number says that no glyph has moved. 900 fonts
/// in public files tell the codes of their glyphs too, and agree.
const PLACES: [(Font, u16, &[Run]); 7] = [
    (Font(0), 192, &[(3, 29), (98, 63)]),
    (Font(1), 226, &WINGDINGS_PLACES),
    (Font(2), 220, &[(3, 29), (98, 30)]),
    (Font(3), 211, &[(3, 29), (98, 30)]),
    (Font(4), 227, &[(3, 29), (98, 30)]),
    (
        Font::DINGBATS,
        205,
        &[(3, 29), (98, 0), (112, 49), (191, 0)],
    ),
    (
        Font::DINGBATS,
        208,
        &[(3, 29), (98, 0), (112, 49), (191, 0)],
    ),
];
#[rustfmt::skip]
const WINGDINGS_PLACES: [Run; 26] = [
    (3, 29), (56, 195), (60, 25), (83, 42), (85, 38), (87, 63), (95, 25), (98, 30), (120, 38),
    (122, -14), (123, 38), (129, -20), (130, 30), (131, 36), (132, -22), (133, 35), (134, -23),
    (136, -22), (137, -24), (138, -19), (139, -22), (140, -25), (142, 27), (153, -35), (154, 26),
    (225, 30),
];

impl Font {
    /// The symbol font of this name. The names of other fonts begin with `Symbol` too, such as
    /// `Symbola`, whose letters are letters.
    pub fn named(name: &str) -> Option<Self> {
        // This runs for each run of text.
        if !b"SWZIM swzim".contains(name.as_bytes().first()?) {
            return None;
        }
        // Text pasted from a browser names a list of fonts: `Symbol,Sans-Serif`.
        let first = name.split(',').next()?;
        let same = |known: &str| {
            let letters = first.chars().filter(|c| !c.is_whitespace());
            letters.map(|c| c.to_ascii_lowercase()).eq(known.chars())
        };
        NAMES
            .iter()
            .find(|(known, _)| same(known))
            .map(|name| name.1)
    }

    /// The font that every reader of PDF files has for signs, and which Monotype sells as Sorts.
    const DINGBATS: Self = Self(FONTS.len() as u8);

    /// The symbol font of this name in a PDF file. The six letters of a subset stand before it, and
    /// the style or a number of the program that made the file behind it: `ABCDEF+Wingdings-Regular`.
    pub fn in_pdf(name: &str) -> Option<Self> {
        let family = match name.split_once('+') {
            Some((subset, rest)) if subset.len() == 6 => rest,
            _ => name,
        };
        let family = family.split(['-', '+', ',']).next()?;
        let dingbats = ["ZapfDingbats", "ITCZapfDingbats", "MonotypeSorts"];
        if dingbats.iter().any(|name| family.starts_with(name)) {
            return Some(Self::DINGBATS);
        }
        Self::named(family)
    }

    pub fn name(self) -> &'static str {
        FONTS
            .get(usize::from(self.0))
            .map_or("ZapfDingbats", |font| font.0)
    }

    /// Whether it has no letters at all. Symbol has those of Greek, digits and brackets.
    pub fn signs_only(self) -> bool {
        self.0 != 0
    }

    /// The sign of a glyph by its place in a program that has so many of them.
    pub fn sign_at(self, place: u16, places: u16) -> Option<char> {
        let is_font = |(font, count, _): &&(Self, u16, _)| (*font, *count) == (self, places);
        let runs = PLACES.iter().find(is_font)?.2;
        let (_, shift) = runs.iter().rfind(|(first, _)| *first <= place)?;
        let known = place < places && *shift != 0;
        self.sign(u32::from(place.checked_add_signed(*shift)?))
            .filter(|_| known)
    }

    pub fn sign(self, code: u32) -> Option<char> {
        if self == Self::DINGBATS {
            return super::font_dict::zapf_dingbats_encoding_lookup(u8::try_from(code).ok()?);
        }
        let place = (code as usize).checked_sub(0x20)?;
        let rows = &FONTS[usize::from(self.0)].1;
        let sign = rows.get(place / 32)?.chars().nth(place % 32)?;
        (sign != char::REPLACEMENT_CHARACTER).then_some(sign)
    }
}

/// The names of signs in the registry of IBM (code page 437, positions 01 to 1F and 7F). The fonts of
/// its books name their glyphs so.
const REGISTERED: [(&str, char); 32] = [
    ("SS000000", '☺'),
    ("SS010000", '☻'),
    ("SS020000", '♥'),
    ("SS030000", '♦'),
    ("SS040000", '♣'),
    ("SS050000", '♠'),
    ("SM570000", '•'),
    ("SM570001", '◘'),
    ("SM750000", '○'),
    ("SM750002", '◙'),
    ("SM280000", '♂'),
    ("SM290000", '♀'),
    ("SM930000", '♪'),
    ("SM910000", '♫'),
    ("SM690000", '☼'),
    ("SM590000", '►'),
    ("SM630000", '◄'),
    ("SM760000", '↕'),
    ("SP330000", '‼'),
    ("SM250000", '¶'),
    ("SM240000", '§'),
    ("SM700000", '▬'),
    ("SM770000", '↨'),
    ("SM320000", '↑'),
    ("SM330000", '↓'),
    ("SM310000", '→'),
    ("SM300000", '←'),
    ("SA420000", '∟'),
    ("SM780000", '↔'),
    ("SM600000", '▲'),
    ("SV040000", '▼'),
    ("SM790000", '⌂'),
];

/// The sign with this name in the registry of IBM.
pub fn registered(name: &str) -> Option<char> {
    let known = name.len() == 8 && name.starts_with('S');
    let mut names = REGISTERED.iter().filter(|_| known);
    names.find(|sign| sign.0 == name).map(|sign| sign.1)
}

/// The mark of a right at a code of Adobe's own list. Symbol has each of them with and without serifs,
/// and the list keeps the two apart. Fonts of pictures have other glyphs at these codes.
pub fn right(c: char) -> Option<char> {
    match c {
        '\u{f6d9}' | '\u{f8e9}' => Some('©'),
        '\u{f6da}' | '\u{f8e8}' => Some('®'),
        '\u{f6db}' | '\u{f8ea}' => Some('™'),
        _ => None,
    }
}

/// Whether this is the code of a sign.
pub fn is_code(c: char) -> bool {
    matches!(c, '\u{f020}'..='\u{f0ff}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signs_have_their_names_of_the_registry() {
        assert_eq!(registered("SM590000"), Some('►'));
        assert_eq!(registered("SM570000"), Some('•'));
        for name in ["SM59", "SV610000", "LA010000", "S"] {
            assert_eq!(registered(name), None);
        }
        // Each sign stands once.
        let signs = |at: usize| REGISTERED[..at].iter().map(|sign| sign.1);
        assert!((0..REGISTERED.len()).all(|at| signs(at).all(|c| c != REGISTERED[at].1)));
    }

    #[test]
    fn a_font_has_a_sign_or_a_gap_for_each_code() {
        for name in [
            "Symbol",
            "Wingdings",
            "WINGDINGS 2",
            "wingdings3",
            "Webdings",
            "WP TypographicSymbols",
            "WP MathA",
        ] {
            let font = Font::named(name).unwrap();
            let (known, rows) = &FONTS[usize::from(font.0)];
            assert!(rows.iter().all(|row| row.chars().count() == 32), "{name}");
            assert_eq!((font.name(), Font::named(known)), (*known, Some(font)));
            assert_eq!(font.sign(0x20), Some(' '), "{name}");
            assert_eq!((font.sign(0x1F), font.sign(0x100)), (None, None));
        }
        let sign = |name, code| Font::named(name).unwrap().sign(code);
        assert_eq!(sign("SymbolMT", 0x61), Some('α'));
        assert_eq!(sign("Wingdings,Sans-Serif", 0xE0), Some('→'));
        assert_eq!(sign("Symbol", 0xB3), Some('≥'));
        assert_eq!(sign("Symbol", 0xAE), Some('→'));
        assert_eq!(sign("Symbol", 0x90), None);
        assert_eq!(sign("Wingdings", 0xE0), Some('→'));
        assert_eq!(sign("Wingdings", 0xFC), Some('✓'));
        assert_eq!(sign("Wingdings 2", 0x50), Some('✓'));
        assert_eq!(sign("Wingdings 3", 0x7D), Some('🞂'));
        assert_eq!(sign("Webdings", 0x61), Some('✔'));
        let quoted =
            ['A', '@', '=', 'B', 'C', '\''].map(|c| sign("WP TypographicSymbols", c.into()));
        assert_eq!(quoted, ['“', '”', '’', '–', '—', '§'].map(Some));
        let compared = ['F', '#', '$', '"', 'E'].map(|c| sign("WP MathA", c.into()));
        assert_eq!(compared, ['µ', '≤', '≥', '±', '°'].map(Some));
        for name in ["Monotype Sorts", "ITC Zapf Dingbats", "ZapfDingbats"] {
            assert_eq!(
                (sign(name, 0x72), sign(name, 0x34)),
                (Some('❒'), Some('✔')),
                "{name}"
            );
        }
        for name in [
            "Arial",
            "Segoe UI Symbol",
            "Symbola",
            "Wingdings 4",
            "WP MathB",
            "MS Mincho",
            ",",
            "",
        ] {
            assert!(Font::named(name).is_none(), "{name}");
        }
    }

    #[test]
    fn a_pdf_adds_to_the_name_of_a_font() {
        for name in [
            "Symbol",
            "SymbolMT",
            "ABCDEF+Symbol,BoldItalic",
            "ABCDEF+SymbolMT-Identity-H",
        ] {
            assert_eq!(Font::in_pdf(name), Font::named("Symbol"), "{name}");
        }
        for name in [
            "Wingdings-Regular",
            "ABCDEF+Wingdings 2",
            "Wingdings2+FPEF",
            "ABCDEF+Webdings",
            "ZapfDingbatsITC-Regular",
            "ABCDEF+MonotypeSorts",
        ] {
            assert!(Font::in_pdf(name).unwrap().signs_only(), "{name}");
        }
        for name in ["ABCDEF+Symbola", "ABCDEF+Arial-Symbol", "ABCDEF+", "+", ""] {
            assert_eq!(Font::in_pdf(name), None, "{name}");
        }
        let dingbats = Font::in_pdf("ZapfDingbats").unwrap();
        assert_eq!(
            (dingbats.name(), dingbats.sign(0x6E)),
            ("ZapfDingbats", Some('■'))
        );
    }
}
