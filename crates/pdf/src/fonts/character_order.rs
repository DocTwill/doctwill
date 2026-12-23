// Added by DocTwill to pdf_oxide 0.3.78.
//! The orders in which the makers of fonts put the characters.

/// The place of the letters in the order of Windows: behind three glyphs for no
/// character stand the blank, `!` and all others up to `~`.
pub(super) const WINDOWS: i32 = 29;

/// The place in the order of Adobe, where one glyph stands before the blank.
pub(super) const ADOBE: i32 = 31;

/// The characters behind `~` in the order of the Macintosh, which is the first
/// part of the order of TrueType fonts too. The Apple stands at 0xF0.
const MACINTOSH: &str = concat!(
    "ÄÅÇÉÑÖÜáàâäãåçéèêëíìîïñóòôöõúùûü†°¢£§•¶ß®©™´¨≠ÆØ∞±≤≥¥µ∂∑∏π∫ªºΩæø",
    "¿¡¬√ƒ≈∆«»…\u{a0}ÀÃÕŒœ–—“”‘’÷◊ÿŸ⁄€‹›ﬁﬂ‡·‚„‰ÂÊÁËÈÍÎÏÌÓÔ\u{f8ff}ÒÚÛÙıˆ˜¯˘˙˚¸˝˛ˇ",
);

/// The rest of the order of TrueType fonts, and what follows in the common fonts
/// of Windows. U+FFFD stands for characters that no text needs.
const TRUETYPE: &str = "ŁłŠšŽž¦ÐðÝýÞþ−×¹²³½¼¾₣ĞğİŞşĆćČčđ";

const LATIN: &str = "¯·ĂăĄąĎďĐĘęĚěĹĺĽľĿŀŃńŇňŐőŔŕŘřŚśŢţŤťŮůŰűŹźŻżΓΘΦαδεστφ‗‼ⁿ₧";

const BOXES: &str = concat!(
    "←↑→↓↔↕↨∟∩≡⌂⌐⌠⌡─│┌┐└┘├┤┬┴┼═║╒╓╔╕╖╗╘╙╚╛╜╝╞╟╠╡╢╣╤╥╦╧╨╩╪╫╬▀▄█▌▐░▒▓■▬▲►▼◄○◘◙",
    "☺☻☼♀♂♠♣♥♦♪♫",
);

const OTHERS: &str = concat!(
    "Ĳĳŉ′″℅ℓ□▪▫●◦ĀāĈĉĊċĒēĔĕĖėĜĝĠġĢģĤĥĦħĨĩĪīĬĭĮįĴĵĶķĸĻļŅņŊŋŌōŎŏŖŗŜŝŦŧŨũŪūŬŭŲųŴŵŶŷſ",
    "ǺǻǼǽǾǿ·ẀẁẂẃẄẅỲỳ‛‾₤℮⅛⅜⅝⅞\u{fffd}\u{fffd}΄΅ΆΈΉΊΌΎΏΐΑΒΔΕΖΗΙΚΛΜΝΞΟΠΡΣΤΥΧΨΩΪΫάέήίΰ",
    "βγζηθικλμνξορςυχψωϊϋόύώЁЂЃЄЅІЇЈЉЊЋЌЎЏАБВГДЕЖЗИЙКЛМНОПРСТУФХЦЧШЩЪЫЬЭЮЯ",
    "абвгдежзийклмнопрстуфхцчшщъыьэюяёђѓєѕіїјљњћќўџҐґ―№",
);

/// The characters behind `~` in the order of Adobe (Technical Note 5176,
/// appendix A), from the inverted exclamation mark on.
const ADOBE_ORDER: &str = concat!(
    "¡¢£⁄¥ƒ§¤'“«‹›ﬁﬂ–†‡·¶•‚„”»…‰¿`´ˆ˜¯˘˙¨˚¸˝˛ˇ—ÆªŁØŒºæıłøœß¹¬µ™Ð½±Þ¼÷¦°þ¾²®−ð×³©",
    "ÁÂÄÀÅÃÇÉÊËÈÍÎÏÌÑÓÔÖÒÕŠÚÛÜÙÝŸŽáâäàåãçéêëèíîïìñóôöòõšúûüùýÿž",
);

/// The codes from 128 to 159 of Windows for Western and for Central Europe. Then
/// follow Latin-1, and the second one in full.
const WESTERN: &str = "€\u{fffd}‚ƒ„…†‡ˆ‰Š‹Œ\u{fffd}Ž\u{fffd}\u{fffd}‘’“”•–—˜™š›œ\u{fffd}žŸ";

const CENTRAL: &str = concat!(
    "€\u{fffd}‚\u{fffd}„…†‡\u{fffd}‰Š‹ŚŤŽŹ\u{fffd}‘’“”•–—\u{fffd}™š›śťžź",
    "\u{a0}ˇ˘Ł¤Ą¦§¨©Ş«¬\u{ad}®Ż°±˛ł´µ¶·¸ąş»Ľ˝ľżŔÁÂĂÄĹĆÇČÉĘËĚÍÎĎĐŃŇÓÔŐÖ×ŘŮÚŰÜÝŢß",
    "ŕáâăäĺćçčéęëěíîďđńňóôőö÷řůúűüýţ˙",
);

/// An order of the characters behind `~`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Order {
    /// The codes of Windows for Western Europe, and of Unicode.
    Western,
    Central,
    Macintosh,
    Adobe,
    /// The order of Unicode, which has nothing between `~` and U+00A0.
    Unicode,
    /// The one of TrueType fonts. Many leave out the no-break space, the Apple
    /// and the characters to draw boxes.
    TrueType {
        blank: bool,
        apple: bool,
        boxes: bool,
    },
}

impl Order {
    pub const ARIAL: Self = Self::TrueType {
        blank: false,
        apple: false,
        boxes: true,
    };
    pub const VERDANA: Self = Self::TrueType {
        blank: false,
        apple: false,
        boxes: false,
    };
    const PALATINO: Self = Self::TrueType {
        blank: true,
        apple: true,
        boxes: true,
    };
    const GARAMOND: Self = Self::TrueType {
        blank: true,
        apple: false,
        boxes: true,
    };

    /// The orders that can follow the letters behind a shift.
    pub fn behind(shift: i32) -> &'static [Self] {
        match shift {
            0 => &[Self::Western, Self::Macintosh, Self::Central],
            WINDOWS => &[
                Self::ARIAL,
                Self::VERDANA,
                Self::PALATINO,
                Self::GARAMOND,
                Self::Unicode,
            ],
            ADOBE => &[Self::Adobe, Self::Unicode],
            _ => &[Self::Unicode],
        }
    }

    /// The order of the fonts that come with Windows and Office, by their name.
    pub fn of_family(name: &str) -> Option<Self> {
        const FAMILIES: [(&str, Order); 18] = [
            ("arial", Order::ARIAL),
            ("timesnewroman", Order::ARIAL),
            ("couriernew", Order::ARIAL),
            ("verdana", Order::VERDANA),
            ("tahoma", Order::VERDANA),
            ("georgia", Order::VERDANA),
            ("microsoftsansserif", Order::VERDANA),
            ("bookantiqua", Order::PALATINO),
            ("bookmanoldstyle", Order::PALATINO),
            ("centurygothic", Order::PALATINO),
            ("centuryschoolbook", Order::PALATINO),
            ("impact", Order::PALATINO),
            ("arialblack", Order::PALATINO),
            ("trebuchetms", Order::PALATINO),
            ("garamond", Order::GARAMOND),
            ("franklingothic", Order::GARAMOND),
            ("comicsansms", Order::GARAMOND),
            ("arialunicodems", Order::Unicode),
        ];
        family_of(name, &FAMILIES)
    }

    /// The character for the number of a glyph behind a shift.
    pub fn character(self, number: u32, shift: i32) -> Option<char> {
        let of = |order: &str, first: u32| {
            order
                .chars()
                .nth(usize::try_from(number.checked_sub(first)?).ok()?)
        };
        let c = match self {
            Self::Western if number >= 160 => char::from_u32(number),
            Self::Western => of(WESTERN, 128),
            Self::Central => of(CENTRAL, 128),
            Self::Macintosh => of(MACINTOSH, 128),
            Self::Adobe => of(ADOBE_ORDER, 96),
            Self::Unicode => {
                let code = i64::from(number) + i64::from(shift) + 33;
                let c = char::from_u32(u32::try_from(code).ok()?);
                c.filter(|c| *c < '\u{180}')
            }
            Self::TrueType {
                blank,
                apple,
                boxes,
            } => {
                const BLANK: u32 = 0x4a;
                const APPLE: u32 = 0x70;
                let mut place = number.checked_sub(98)?;
                place += u32::from(!blank && place >= BLANK);
                place += u32::from(!apple && place >= APPLE);
                let is_common = !blank && !apple;
                let boxes = if boxes { BOXES } else { "" };
                let rest = [LATIN, boxes, OTHERS].map(|part| if is_common { part } else { "" });
                let mut all = [MACINTOSH, TRUETYPE]
                    .into_iter()
                    .chain(rest)
                    .flat_map(str::chars);
                all.nth(usize::try_from(place).ok()?)
            }
        }?;
        let is_none = c <= '\u{a0}' || matches!(c, '\u{ad}' | '\u{fffd}' | '\u{f8ff}');
        (!is_none || c == '\'' || c == '`').then_some(c)
    }
}

/// The letters, figures and signs from `!` to `~` behind a shift.
pub(super) fn ascii(number: u32, shift: i32) -> Option<char> {
    let code = u32::try_from(i64::from(number) + i64::from(shift)).ok()?;
    char::from_u32(code).filter(char::is_ascii_graphic)
}

/// What is known of the family of a font, by its name without the words for a style.
pub(super) fn family_of<T: Copy>(name: &str, families: &[(&str, T)]) -> Option<T> {
    const STYLES: [&str; 9] = [
        "ps", "mt", "regular", "bold", "italic", "book", "medium", "demi", "heavy",
    ];
    let name = name.rsplit('+').next()?.replace("#20", "");
    let name: String = name
        .chars()
        .filter(|c| !matches!(c, ' ' | '-' | ','))
        .collect();
    let name = name.to_ascii_lowercase();
    // A composite font can have the name of its encoding too (ISO 32000-1,
    // 9.7.6.2).
    let name = name.strip_suffix("identityh").unwrap_or(&name);
    let mut name = name.strip_suffix("identityv").unwrap_or(name);
    loop {
        if let Some((_, known)) = families.iter().find(|(family, _)| *family == name) {
            return Some(*known);
        }
        name = STYLES.iter().find_map(|style| name.strip_suffix(style))?;
    }
}
