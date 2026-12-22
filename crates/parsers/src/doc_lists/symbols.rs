//! Characters that Word inserted from a symbol font, such as μ, ≤, → or ✓. Word 97 and later
//! store each as an opening parenthesis whose run names the font and the character (sprmCSymbol,
//! [MS-DOC] §2.6.1), and the shared reader shows the parenthesis. Most of these texts take one
//! byte for a character, which has no room for the sign. So a control character stands in for it
//! in the stream, and the sign takes its place in the finished document.
use super::records::{Runs, part, pieces, take, word};
use office_oxide::{
    DocumentIR,
    ir::{Element, InlineContent, List},
};

/// Control characters that mean nothing in Word and that the shared reader hands on.
const FREE: [u8; 13] = [
    0x06, 0x0f, 0x10, 0x11, 0x12, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x1b, 0x1c, 0x1d,
];
/// For a code that its font draws nothing for, or that no character stands for.
const UNKNOWN: char = char::REPLACEMENT_CHARACTER;

/// The signs in the stream, each with the control character that stands in for it.
#[derive(Default)]
pub(super) struct Symbols(Vec<(char, char)>);

impl Symbols {
    /// Take the inserted characters of all stories out of the stream, after the hidden text went.
    /// `None` when there are none, or when the file cannot be read.
    pub fn mark(doc: &mut [u8], table: &[u8]) -> Option<Self> {
        // Few files have such a run, and the search for its property is quick.
        memchr::memmem::find(doc, &[0x09, 0x6a])?;
        let fonts = fonts(part(doc, table, 0x112)?);
        let mut runs = Runs::read(doc, part(doc, table, 0xfa)?, &[], false)?.0;
        runs.retain(|(_, _, run)| run.symbol.is_some());
        let (mut places, mut used) = (Vec::new(), [false; 32]);
        for (base, count, width) in pieces(doc, table)? {
            let end = base.checked_add(count.checked_mul(width)?)?;
            let text = doc.get(base..end)?;
            for unit in text.chunks_exact(width) {
                if unit[0] < 32 && unit[1..].iter().all(|&b| b == 0) {
                    used[usize::from(unit[0])] = true;
                }
            }
            let first = runs.partition_point(|run| run.1 as usize <= base);
            for &(from, to, run) in &runs[first..] {
                if from as usize >= end {
                    break;
                }
                let sign = run.symbol.map(|(font, code)| {
                    let font = fonts.get(usize::from(font));
                    sign(font.map_or("", String::as_str), code)
                })?;
                let from = (from as usize).saturating_sub(base).next_multiple_of(width);
                let to = (to as usize).min(end) - base;
                for at in (from..to).step_by(width) {
                    if text.get(at..at + width) == Some(&[b'(', 0][..width]) {
                        places.push((base + at, width, sign));
                    }
                }
            }
        }
        if places.is_empty() {
            return None;
        }
        let mut free: Vec<_> = (FREE.into_iter())
            .filter(|&c| !used[usize::from(c)])
            .collect();
        // This one stands in for all signs that the others leave no room for.
        let rest = free.pop()?;
        let mut symbols = Self::default();
        for (at, width, sign) in places {
            let unit = match u16::try_from(u32::from(sign)) {
                Ok(unit) if width == 2 => unit,
                _ => symbols.stand_in(sign, &mut free, rest).into(),
            };
            doc[at..at + width].copy_from_slice(&unit.to_le_bytes()[..width]);
        }
        Some(symbols)
    }

    fn stand_in(&mut self, sign: char, free: &mut Vec<u8>, rest: u8) -> u8 {
        if let Some((stand, _)) = self.0.iter().find(|(_, known)| *known == sign) {
            return *stand as u8;
        }
        match free.pop() {
            Some(stand) => {
                self.0.push((stand.into(), sign));
                stand
            }
            None if sign == UNKNOWN => {
                self.0.push((rest.into(), sign));
                rest
            }
            None => self.stand_in(UNKNOWN, free, rest),
        }
    }

    /// Put the signs into the finished document.
    pub fn show(&self, ir: &mut DocumentIR) {
        if self.0.is_empty() {
            return;
        }
        let sign = |c| self.0.iter().find(|(stand, _)| *stand == c);
        texts(ir, &mut |text| {
            if text.contains(|c| sign(c).is_some()) {
                let shown = text.chars().map(|c| sign(c).map_or(c, |(_, sign)| *sign));
                *text = shown.collect();
            }
        });
    }
}

/// Call `f` with each text of a Word document.
fn texts(ir: &mut DocumentIR, f: &mut impl FnMut(&mut String)) {
    ir.metadata.title.iter_mut().for_each(&mut *f);
    for section in &mut ir.sections {
        section.title.iter_mut().for_each(&mut *f);
        blocks(&mut section.elements, f);
        let margins = [
            &mut section.header,
            &mut section.footer,
            &mut section.first_page_header,
            &mut section.first_page_footer,
            &mut section.even_page_header,
            &mut section.even_page_footer,
        ];
        for margin in margins.into_iter().flatten() {
            blocks(&mut margin.content, f);
        }
    }
}

fn blocks(elements: &mut [Element], f: &mut impl FnMut(&mut String)) {
    for element in elements {
        match element {
            Element::Heading(heading) => spans(&mut heading.content, f),
            Element::Paragraph(paragraph) => spans(&mut paragraph.content, f),
            Element::Table(table) => {
                for cell in table.rows.iter_mut().flat_map(|row| &mut row.cells) {
                    blocks(&mut cell.content, f);
                }
            }
            Element::List(list) => items(list, f),
            Element::TextBox(frame) => blocks(&mut frame.content, f),
            Element::Footnote(note) | Element::Endnote(note) => blocks(&mut note.content, f),
            Element::CodeBlock(code) => f(&mut code.content),
            _ => {}
        }
    }
}

fn items(list: &mut List, f: &mut impl FnMut(&mut String)) {
    for item in &mut list.items {
        blocks(&mut item.content, f);
        if let Some(nested) = &mut item.nested {
            items(nested, f);
        }
    }
}

fn spans(content: &mut [InlineContent], f: &mut impl FnMut(&mut String)) {
    for item in content {
        if let InlineContent::Text(span) = item {
            f(&mut span.text);
        }
    }
}

/// The names in the font table ([MS-DOC] §2.9.286): 39 bytes of each entry come before its name.
fn fonts(mut table: &[u8]) -> Vec<String> {
    let mut names = Vec::new();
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
        names.push(String::from_utf16_lossy(&name));
    }
    names
}

/// The character that `font` draws for a code. As in a DOCX file, a font without a table here
/// keeps the code, except for the two signs that galleries take from any symbol font.
fn sign(font: &str, code: u16) -> char {
    // A control character would be a mark of the text, such as the end of a cell.
    let plain = |code: u16| char::from_u32(code.into()).filter(|c| !c.is_control());
    let byte = match code {
        0xf000..=0xf0ff => code as u8,
        _ => return plain(code).unwrap_or(UNKNOWN),
    };
    let name = font.replace(char::is_whitespace, "").to_lowercase();
    let signs = match name.as_str() {
        "symbol" => &SYMBOL,
        "wingdings" => &WINGDINGS,
        "wingdings2" => &WINGDINGS_2,
        "wingdings3" => &WINGDINGS_3,
        "webdings" => &WEBDINGS,
        _ => {
            return match byte {
                0xa7 | 0xb7 => '•',
                0xd8 => '►',
                _ => plain(byte.into()).unwrap_or(UNKNOWN),
            };
        }
    };
    let at = usize::from(byte).checked_sub(32);
    at.and_then(|at| signs[at / 32].chars().nth(at % 32))
        .unwrap_or(UNKNOWN)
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
