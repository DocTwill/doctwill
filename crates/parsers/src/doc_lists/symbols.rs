//! Characters that Word inserted from a symbol font, such as μ, ≤, → or ✓. Word 97 and later
//! store each as an opening parenthesis whose run names the font and the character (sprmCSymbol,
//! [MS-DOC] §2.6.1), and the shared reader shows the parenthesis. Most of these texts take one
//! byte for a character, which has no room for the sign. So a control character stands in for it
//! in the stream, and the sign takes its place in the finished document. The sign of a symbol font
//! that nobody has listed is left out, and a notice names the font.
//!
//! A text can also stand in such a font as it is, with letters for its signs: `=` is an apostrophe in
//! the typographic font of WordPerfect, and `F` is the µ of `5 µg` in its font for mathematics.
//!
//! Who has no `≤` to type underlines a `<`, and so for `≥`.
use super::{
    records::{Piece, Props, Runs, Text, pages, part, properties, take, word},
    texts,
};
use crate::symbol_fonts::{Font, exists, is_limit, unlisted};
use office_oxide::DocumentIR;
use std::collections::BTreeSet;

/// Control characters that mean nothing in Word and that the shared reader hands on.
const FREE: [u8; 13] = [
    0x06, 0x0f, 0x10, 0x11, 0x12, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x1b, 0x1c, 0x1d,
];
/// For a code that its font draws nothing for, or that no character stands for.
const UNKNOWN: char = char::REPLACEMENT_CHARACTER;

/// An optional hyphen, which the shared reader does not show.
const NOTHING: u8 = 0x1f;

#[derive(Default)]
pub(super) struct Symbols {
    /// The signs in the stream, each with the control character that stands in for it.
    signs: Vec<(char, char)>,
    /// The fonts whose signs are left out.
    pub unknown: BTreeSet<String>,
}

/// A font of the file.
pub(super) struct Face {
    name: String,
    /// It has the character set of symbols.
    symbols: bool,
    /// The signs that stand in it, if they are listed.
    listed: Option<Font>,
    /// Word draws these signs for letters too.
    draws: bool,
}

/// The controls among `FREE` that the text does not hold.
pub(super) fn free(doc: &[u8], text: &Text) -> Option<Vec<u8>> {
    let mut used = [false; 32];
    for piece in &text.pieces {
        let bytes = piece.len.checked_mul(piece.width)?;
        for unit in doc.get(piece.at..)?.get(..bytes)?.chunks(piece.width) {
            if unit[0] < 32 && unit[1..].iter().all(|&byte| byte == 0) {
                used[usize::from(unit[0])] = true;
            }
        }
    }
    let free = FREE.into_iter().filter(|&c| !used[usize::from(c)]);
    Some(free.collect())
}

impl Symbols {
    /// Take the inserted characters of all stories out of the stream, after the hidden text went.
    /// `None` when there are none, or when the file cannot be read.
    pub fn mark(doc: &mut [u8], table: &[u8]) -> Option<Self> {
        let index = part(doc, table, 0xfa)?;
        let fonts = fonts(part(doc, table, 0x112)?);
        let listed = |font: u16| fonts.get(usize::from(font))?.listed;
        // Few files have such a run, and the search for its property is quick.
        let inserted = memchr::memmem::Finder::new(&[0x09, 0x6a]);
        let chosen = memchr::memmem::Finder::new(&[0x4f, 0x4a]);
        let named = |page: Option<&[u8]>| {
            let page = page.unwrap_or_default();
            let signs = |at| word(page, at + 2).and_then(listed).is_some();
            inserted.find(page).is_some() || chosen.find_iter(page).any(signs)
        };
        let underlined = memchr::memmem::Finder::new(&[0x3e, 0x2a]);
        let under = |page: Option<&[u8]>| underlined.find(page.unwrap_or_default()).is_some();
        let all = || pages(doc, index).take(doc.len() / 512);
        let named = all().any(named);
        let text = match named || all().any(under) {
            true => Text::read(doc, table)?,
            false => return None,
        };
        if !named && angles(doc, &text).next().is_none() {
            return None;
        }
        let mut runs = Runs::read(doc, index, &[], false, properties)?.0;
        let mut letters = limits(doc, &text, &runs);
        runs.retain(|(_, _, run)| run.symbol.is_some() || run.font.and_then(listed).is_some());
        let mut free = free(doc, &text)?;
        let mut symbols = Self::default();
        let mut places = Vec::new();
        for piece in &text.pieces {
            let (base, width) = (piece.at, piece.width);
            let end = base + piece.len * width;
            let first = runs.partition_point(|run| run.1 as usize <= base);
            for &(from, to, run) in &runs[first..] {
                if from as usize >= end {
                    break;
                }
                let from = (from as usize).saturating_sub(base).next_multiple_of(width);
                let units = (base + from..end.min(to as usize)).step_by(width);
                let Some((font, code)) = run.symbol else {
                    let font = run.font?;
                    let shown = |at| Some((at, width, drawn(&fonts, font, unit(doc, at, width)?)?));
                    letters.extend(units.filter_map(shown));
                    continue;
                };
                let sign = sign(&fonts, font, code);
                for at in units {
                    if doc.get(at..at + width) == Some(&[b'(', 0][..width]) {
                        places.push((at, width, sign));
                        if let (None, Some(face)) = (sign, fonts.get(usize::from(font))) {
                            symbols.unknown.insert(face.name.clone());
                        }
                    }
                }
            }
        }
        if places.is_empty() && letters.is_empty() {
            return None;
        }
        // This one stands in for all signs that the others leave no room for.
        let rest = free.pop()?;
        for (at, width, sign) in places {
            let unit = match sign.map(|sign| (sign, u16::try_from(u32::from(sign)))) {
                None => NOTHING.into(),
                Some((_, Ok(unit))) if width == 2 => unit,
                Some((sign, _)) => symbols.stand_in(sign, &mut free, rest).into(),
            };
            doc[at..at + width].copy_from_slice(&unit.to_le_bytes()[..width]);
        }
        for (at, width, sign) in letters {
            // A text with one byte for a character has some of these signs itself.
            let mut own = [0; 4];
            let (own, _, missing) = encoding_rs::WINDOWS_1252.encode(sign.encode_utf8(&mut own));
            let unit = match (u16::try_from(u32::from(sign)), &*own) {
                (Ok(unit), _) if width == 2 => unit,
                (_, &[byte]) if width == 1 && !missing => byte.into(),
                _ if free.is_empty() && !symbols.has(sign) => continue,
                _ => symbols.stand_in(sign, &mut free, rest).into(),
            };
            doc[at..at + width].copy_from_slice(&unit.to_le_bytes()[..width]);
        }
        Some(symbols)
    }

    fn has(&self, sign: char) -> bool {
        self.signs.iter().any(|(_, known)| *known == sign)
    }

    fn stand_in(&mut self, sign: char, free: &mut Vec<u8>, rest: u8) -> u8 {
        if let Some((stand, _)) = self.signs.iter().find(|(_, known)| *known == sign) {
            return *stand as u8;
        }
        match free.pop() {
            Some(stand) => {
                self.signs.push((stand.into(), sign));
                stand
            }
            None if sign == UNKNOWN => {
                self.signs.push((rest.into(), sign));
                rest
            }
            None => self.stand_in(UNKNOWN, free, rest),
        }
    }

    /// Put the signs into the finished document.
    pub fn show(&self, ir: &mut DocumentIR) {
        if self.signs.is_empty() {
            return;
        }
        let sign = |c| self.signs.iter().find(|(stand, _)| *stand == c);
        texts(ir, &mut |text| {
            if text.contains(|c| sign(c).is_some()) {
                let shown = text.chars().map(|c| sign(c).map_or(c, |(_, sign)| *sign));
                *text = shown.collect();
            }
        });
    }
}

/// A character of the text, which takes one byte or two.
fn unit(doc: &[u8], at: usize, width: usize) -> Option<u16> {
    match width {
        1 => doc.get(at).copied().map(u16::from),
        _ => word(doc, at),
    }
}

/// Where `<` and `>` stand in the stream, each with the piece of text that holds it.
fn angles<'a>(doc: &'a [u8], text: &'a Text) -> impl Iterator<Item = (usize, &'a Piece)> {
    text.pieces.iter().flat_map(move |piece| {
        let bytes = piece.at..piece.at + piece.len * piece.width;
        let bytes = doc.get(bytes).unwrap_or_default();
        memchr::memchr2_iter(b'<', b'>', bytes)
            .filter(move |at| {
                piece.width == 1 || at.is_multiple_of(2) && bytes.get(at + 1) == Some(&0)
            })
            .map(move |at| (piece.at + at, piece))
    })
}

/// The signs for each `<` and `>` that is underlined by itself, with their places and widths. Where the
/// words beside it are underlined too, or where it is a link, it means what it says.
fn limits(doc: &[u8], text: &Text, runs: &[(u32, u32, Props)]) -> Vec<(usize, usize, char)> {
    let underlined = |at: usize| {
        let run = runs.partition_point(|run| run.1 as usize <= at);
        let run = runs.get(run).filter(|run| run.0 as usize <= at);
        run.is_some_and(|run| run.2.underlined)
    };
    // Whether the line has ended here. It can go on below the blanks beside the sign.
    let ended = |at: usize, width: usize| match unit(doc, at, width) {
        // The marks of a field, such as a link.
        Some(0x13..=0x15) => Some(false),
        _ if !underlined(at) => Some(true),
        Some(0x20 | 0xa0) => None,
        _ => Some(false),
    };
    let alone = |(at, piece): &(usize, &Piece)| {
        let (width, end) = (piece.width, piece.at + piece.len * piece.width);
        let before = || (piece.at..*at).step_by(width).rev();
        let behind = || (at + width..end).step_by(width);
        let text = |at| char::from_u32(unit(doc, at, width)?.into());
        underlined(*at)
            && before().find_map(|at| ended(at, width)).unwrap_or(true)
            && behind().find_map(|at| ended(at, width)).unwrap_or(true)
            && is_limit(
                doc[*at].into(),
                before().map_while(text),
                behind().map_while(text),
            )
    };
    let sign = |at| match doc[at] {
        b'<' => '≤',
        _ => '≥',
    };
    let limits = angles(doc, text).filter(alone);
    limits
        .map(|(at, piece)| (at, piece.width, sign(at)))
        .collect()
}

/// The font table ([MS-DOC] §2.9.286). In each entry the fourth byte tells the character set, and
/// 39 bytes come before the name.
pub(super) fn fonts(mut table: &[u8]) -> Vec<Face> {
    let mut faces = Vec::new();
    let count = take(&mut table, 4).and_then(|head| word(head, 0));
    for _ in 0..count.unwrap_or(0) {
        let font = take(&mut table, 1).and_then(|size| take(&mut table, size[0].into()));
        let Some(font) = font else {
            break;
        };
        let name = font.get(39..).unwrap_or_default().as_chunks::<2>().0;
        let name: Vec<_> = (name.iter().map(|&unit| u16::from_le_bytes(unit)))
            .take_while(|&unit| unit != 0)
            .collect();
        let name = String::from_utf16_lossy(&name);
        let symbols = font.get(3) == Some(&2);
        faces.push(Face {
            symbols,
            listed: Font::named(&name),
            draws: symbols || exists(&name),
            name,
        });
    }
    faces
}

/// What a character of a text in a listed symbol font shows, if the shared reader takes it for a
/// letter or for a code that nobody can read.
fn drawn(fonts: &[Face], font: u16, unit: u16) -> Option<char> {
    let face = fonts.get(usize::from(font))?;
    face.listed?;
    let code = match unit {
        // A space without a break is one in every font.
        0x21..=0x7e | 0xa1..=0xff => face.draws,
        _ => matches!(unit, 0xf021..=0xf0ff),
    };
    let sign = code.then(|| sign(fonts, font, 0xf000 | unit))??;
    (sign != UNKNOWN && u32::from(sign) != u32::from(unit)).then_some(sign)
}

/// The character that the font with this number draws for a code. As in a DOCX file, a font of
/// letters keeps the letter of the code, and nothing is known of the signs of other symbol fonts.
pub(super) fn sign(fonts: &[Face], font: u16, code: u16) -> Option<char> {
    // A control character would be a mark of the text, such as the end of a cell.
    let plain = |code: u16| char::from_u32(code.into()).filter(|c| !c.is_control());
    let byte = match code {
        0xf000..=0xf0ff => code as u8,
        _ => return Some(plain(code).unwrap_or(UNKNOWN)),
    };
    let face = fonts.get(usize::from(font));
    let name = face.map_or("", |face| face.name.as_str());
    let name = name.replace(char::is_whitespace, "").to_lowercase();
    let signs = match name.as_str() {
        "symbol" => &SYMBOL,
        "wingdings" => &WINGDINGS,
        "wingdings2" => &WINGDINGS_2,
        "wingdings3" => &WINGDINGS_3,
        "webdings" => &WEBDINGS,
        _ => {
            if let Some(listed) = face.and_then(|face| face.listed) {
                return listed.sign(byte.into()).or_else(|| unlisted(byte, false));
            }
            let letters = face.is_some_and(|face| !face.symbols);
            return unlisted(byte, letters).or(letters.then_some(UNKNOWN));
        }
    };
    let at = usize::from(byte).checked_sub(32);
    let sign = at.and_then(|at| signs[at / 32].chars().nth(at % 32));
    Some(sign.unwrap_or(UNKNOWN))
}

/// The characters of a font from code 0x20 on, 32 in a row.
type Signs = [&'static str; 7];

// Symbol by the names of its glyphs in the Adobe Glyph List. The others by the list of the
// Unicode Consortium at the end of UTC document L2/12-368.
#[rustfmt::skip]
const SYMBOL: Signs = [
    " !∀#∃%&∋()∗+,−./0123456789:;<=>?",
    "≅ΑΒΧΔΕΦΓΗΙϑΚΛΜΝΟΠΘΡΣΤΥςΩΞΨΖ[∴]⊥_",
    "�αβχδεφγηιϕκλμνοπθρστυϖωξψζ{|}∼�",
    "��������������������������������",
    "€ϒ′≤⁄∞ƒ♣♦♥♠↔←↑→↓°±″≥×∝∂•÷≠≡≈…⏐⎯↵",
    "ℵℑℜ℘⊗⊕∅∩∪⊃⊇⊄⊂⊆∈∉∠∇®©™∏√⋅¬∧∨⇔⇐⇑⇒⇓",
    "◊〈®©™∑⎛⎜⎝⎡⎢⎣⎧⎨⎩⎪�〉∫⌠⎮⌡⎞⎟⎠⎤⎥⎦⎫⎬⎭�",
];
#[rustfmt::skip]
const WINGDINGS: Signs = [
    " 🖉✂✁👓🕭🕮🕯🕿✆🖂🖃📪📫📬📭🗀🗁🗎🗏🗐🗄⏳🖮🖰🖲🖳🖴🖫🖬✇✍",
    "🖎✌🖏👍👎☜☞☝🖗🖐☺😐☹💣🕱🏳🏱✈☼🌢❄🕆✞🕈✠✡☪☯🕉☸♈♉",
    "♊♋♌♍♎♏♐♑♒♓🙰🙵⚫🔾◼🞏🞐❑❒🞟⧫◆❖🞙⌧⮹⌘🏵🏶🙶🙷�",
    "🄋➀➁➂➃➄➅➆➇➈➉🄌➊➋➌➍➎➏➐➑➒➓🙢🙠🙡🙣🙞🙜🙝🙟∙•",
    "⬝⭘🞆🞈🞊🞋🔿▪🞎🟁🟅★🟋🟏🟓🟑⯐⌖⯎⯏⯑✪✰🕐🕑🕒🕓🕔🕕🕖🕗🕘",
    "🕙🕚🕛⮰⮱⮲⮳⮴⮵⮶⮷🙪🙫🙕🙔🙗🙖🙐🙑🙒🙓⌫⌦⮘⮚⮙⮛⮈⮊⮉⮋🡨",
    "🡪🡩🡫🡬🡭🡯🡮🡸🡺🡹🡻🡼🡽🡿🡾⇦⇨⇧⇩⬄⇳⬁⬀⬃⬂🢬🢭🗶✓🗷🗹�",
];
#[rustfmt::skip]
const WINGDINGS_2: Signs = [
    " 🖊🖋🖌🖍✄✀🕾🕽🗅🗆🗇🗈🗉🗊🗋🗌🗍📋🗑🗔🖵🖶🖷🖸🖭🖯🖱🖒🖓🖘🖙",
    "🖚🖛👈👉🖜🖝🖞🖟🖠🖡👆👇🖢🖣🖑🗴🗸🗵☑⮽☒⮾⮿🛇⦸🙱🙴🙲🙳‽🙹🙺",
    "🙻🙦🙤🙥🙧🙚🙘🙙🙛⓪①②③④⑤⑥⑦⑧⑨⑩⓿❶❷❸❹❺❻❼❽❾❿�",
    "☉🌕☽☾⸿✝🕇🕜🕝🕞🕟🕠🕡🕢🕣🕤🕥🕦🕧🙨🙩⋅🞄⦁●○🞅🞇🞉⊙⦿🞌",
    "🞍◾■□🞑🞒🞓🞔▣🞕🞖🞗🞘⬩⬥◇🞚◈🞛🞜🞝🞞⬪⬧◊🞠◖◗⯊⯋⯀⯁",
    "⬟⯂⬣⬢⯃⯄🞡🞢🞣🞤🞥🞦🞧🞨🞩🞪🞫🞬🞭🞮🞯🞰🞱🞲🞳🞴🞵🞶🞷🞸🞹🞺",
    "🞻🞼🞽🞾🞿🟀🟂🟄🟆🟉🟊✶🟌🟎🟐🟒✹🟃🟇✯🟍🟔⯌⯍※⁂������",
];
#[rustfmt::skip]
const WINGDINGS_3: Signs = [
    " ⭠⭢⭡⭣⭦⭧⭩⭨⭰⭲⭱⭳⭶⭸⭻⭽⭤⭥⭪⭬⭫⭭⭍⮠⮡⮢⮣⮤⮥⮦⮧",
    "⮐⮑⮒⮓⮀⮃⭾⭿⮄⮆⮅⮇⮏⮍⮎⮌⭮⭯⎋⌤⌃⌥␣⍽⇪⮸🢠🢡🢢🢣🢤🢥",
    "🢦🢧🢨🢩🢪🢫🡐🡒🡑🡓🡔🡕🡗🡖🡘🡙▲▼△▽◀▶◁▷◣◢◤◥🞀🞂🞁�",
    "🞃⯅⯆⯇⯈⮜⮞⮝⮟🠐🠒🠑🠓🠔🠖🠕🠗🠘🠚🠙🠛🠜🠞🠝🠟🠀🠂🠁🠃🠄🠆🠅",
    "🠇🠈🠊🠉🠋🠠🠢🠤🠦🠨🠪🠬🢜🢝🢞🢟🠮🠰🠲🠴🠶🠸🠺🠹🠻🢘🢚🢙🢛🠼🠾🠽",
    "🠿🡀🡂🡁🡃🡄🡆🡅🡇⮨⮩⮪⮫⮬⮭⮮⮯🡠🡢🡡🡣🡤🡥🡧🡦🡰🡲🡱🡳🡴🡵🡷",
    "🡶🢀🢂🢁🢃🢄🢅🢇🢆🢐🢒🢑🢓🢔🢖🢕🢗���������������",
];
#[rustfmt::skip]
const WEBDINGS: Signs = [
    " 🕷🕸🕲🕶🏆🎖🖇🗨🗩🗰🗱🌶🎗🙾🙼🗕🗖🗗⏴⏵⏶⏷⏪⏩⏮⏭⏸⏹⏺🗚🗳",
    "🛠🏗🏘🏙🏚🏜🏭🏛🏠🏖🏝🛣🔍🏔👁👂🏞🏕🛤🏟🛳🕬🕫🕨🔈🎔🎕🗬🙽🗭🗪🗫",
    "⮔✔🚲⬜🛡📦🛱⬛🚑🛈🛩🛰🟈🕴⬤🛥🚔🗘🗙❓🛲🚇🚍⛳⦸⊖🚭🗮⏐🗯🗲�",
    "🚹🚺🛉🛊🚼👽🏋⛷🏂🏌🏊🏄🏍🏎🚘🗠🛢💰🏷💳👪🗡🗢🗣✯🖄🖅🖃🖆🖹🖺🖻",
    "🕵🕰🖽🖾📋🗒🗓🕮📚🗞🗟🗃🗂🖼🎭🎜🎘🎙🎧💿🎞📷🎟🎬📽📹📾📻🎚🎛📺💻",
    "🖥🖦🖧🕹🎮🕻🕼📟🖁🖀🖨🖩🖿🖪🗜🔒🔓🗝📥📤🕳🌣🌤🌥🌦☁🌨🌧🌩🌪🌬🌫",
    "🌜🌡🛋🛏🍽🍸🛎🛍Ⓟ♿🛆🖈🎓🗤🗥🗦🗧🛪🐿🐦🐟🐕🐈🙬🙮🙭🙯🗺🌍🌏🌎🕊",
];
