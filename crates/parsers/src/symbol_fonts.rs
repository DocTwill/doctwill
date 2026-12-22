//! The signs that the symbol fonts of Office draw in place of letters.
//!
//! Symbol, the Wingdings fonts and Webdings hold signs at the codes of letters. A deck keeps such a
//! sign as its code in the private use area (U+F020 to U+F0FF), which shows nothing outside the font, or
//! as the letter with that code: `DM/M` where the slide shows `ΔM/M`.
//!
//! The signs are those of Adobe's `Symbol` encoding and, for the other fonts, of the sources that the
//! Unicode Consortium names (UTC L2/12-368). Where these name an arrow or a check mark that few fonts
//! have, the plain one stands here: `→` for U+1F86A.
use office_oxide::ir::{Element, InlineContent, List};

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

/// A symbol font by its place in `FONTS`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Font(u8);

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
    pub(crate) fn named(name: &str) -> Option<Self> {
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

    pub(crate) fn name(self) -> &'static str {
        FONTS[usize::from(self.0)].0
    }

    fn sign(self, code: u32) -> Option<char> {
        let place = (code as usize).checked_sub(0x20)?;
        let rows = &FONTS[usize::from(self.0)].1;
        let sign = rows.get(place / 32)?.chars().nth(place % 32)?;
        (sign != char::REPLACEMENT_CHARACTER).then_some(sign)
    }
}

/// Whether this is the code of a sign.
pub(crate) fn is_code(c: char) -> bool {
    matches!(c, '\u{f020}'..='\u{f0ff}')
}

/// The text as the slide shows it: codes in the font for signs and letters in the font for letters,
/// if these are symbol fonts. A code or letter without a sign stays as it is.
pub(crate) fn drawn(text: &str, letters: Option<Font>, signs: Option<Font>) -> String {
    let draw = |c: char| match u32::from(c) {
        code @ 0xF020..=0xF0FF => signs.or(letters)?.sign(code - 0xF000),
        // A space without a break is one in every font.
        code @ (0x21..=0x7E | 0xA1..=0xFF) => letters?.sign(code),
        _ => None,
    };
    text.chars().map(|c| draw(c).unwrap_or(c)).collect()
}

/// The mark of a font name that is none: what follows is shown in place of the text.
const SHOWS: char = '\u{FDD0}';

/// A font name with which `draw` shows other words in place of the text.
pub(crate) fn showing(words: &str) -> String {
    format!("{SHOWS}{words}")
}

/// What a text in the font of this name shows in place of its characters, if it is one of these.
pub(crate) fn shown(text: &str, name: &str) -> Option<String> {
    let words = name.strip_prefix(SHOWS).map(str::to_owned);
    words.or_else(|| Font::named(name).map(|font| drawn(text, Some(font), None)))
}

/// Draw the signs of every text that names a symbol font, and what fields show.
pub(crate) fn draw(elements: &mut [Element]) {
    for element in elements {
        match element {
            Element::Heading(heading) => draw_text(&mut heading.content),
            Element::Paragraph(paragraph) => draw_text(&mut paragraph.content),
            Element::List(list) => draw_list(list),
            Element::Table(table) => {
                for cell in table.rows.iter_mut().flat_map(|row| &mut row.cells) {
                    draw(&mut cell.content);
                }
            }
            _ => {}
        }
    }
}

fn draw_list(list: &mut List) {
    for item in &mut list.items {
        draw(&mut item.content);
        if let Some(nested) = &mut item.nested {
            draw_list(nested);
        }
    }
}

fn draw_text(content: &mut [InlineContent]) {
    for item in content {
        let InlineContent::Text(span) = item else {
            continue;
        };
        let name = span.font_name.as_deref();
        if let Some(text) = name.and_then(|name| shown(&span.text, name)) {
            span.text = text;
        }
    }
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
    fn codes_are_drawn_in_the_font_for_symbols_and_letters_in_their_own() {
        let (symbol, wingdings) = (Font::named("Symbol"), Font::named("Wingdings"));
        assert_eq!(drawn("m \u{f0e0} à", None, wingdings), "m → à");
        assert_eq!(
            drawn("m \u{f0e0} m\u{a0}–", symbol, wingdings),
            "μ → μ\u{a0}–"
        );
        assert_eq!(drawn("\u{f0b3} 2", symbol, None), "≥ 2");
        assert_eq!(drawn("\u{f0b3} 2", None, None), "\u{f0b3} 2");
    }
}
