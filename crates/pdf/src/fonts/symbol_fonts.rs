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

/// A symbol font by its place in `FONTS`, or [`Font::DINGBATS`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Font(u8);

static FONTS: [(&str, [&str; 7]); 5] = [
    ("Symbol", SYMBOL),
    ("Wingdings", WINGDINGS),
    ("Wingdings 2", WINGDINGS_2),
    ("Wingdings 3", WINGDINGS_3),
    ("Webdings", WEBDINGS),
];

impl Font {
    /// The symbol font of this name. The names of other fonts begin with `Symbol` too, such as
    /// `Symbola`, whose letters are letters.
    pub fn named(name: &str) -> Option<Self> {
        // This runs for each run of text.
        if !matches!(name.bytes().next()?, b'S' | b's' | b'W' | b'w' | b' ') {
            return None;
        }
        // Text pasted from a browser names a list of fonts: `Symbol,Sans-Serif`.
        let first = name.split(',').next()?.split_whitespace();
        Some(Self(
            match first.collect::<String>().to_lowercase().as_str() {
                "symbol" | "symbolmt" | "symbolps" | "symbolpropbt" => 0,
                "wingdings" => 1,
                "wingdings2" => 2,
                "wingdings3" => 3,
                "webdings" => 4,
                _ => return None,
            },
        ))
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

/// Whether this is the code of a sign.
pub fn is_code(c: char) -> bool {
    matches!(c, '\u{f020}'..='\u{f0ff}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_font_has_a_sign_or_a_gap_for_each_code() {
        for name in [
            "Symbol",
            "Wingdings",
            "WINGDINGS 2",
            "wingdings3",
            "Webdings",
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
        for name in [
            "Arial",
            "Segoe UI Symbol",
            "Symbola",
            "Wingdings 4",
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
