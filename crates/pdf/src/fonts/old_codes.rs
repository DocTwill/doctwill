//! Fonts that are older than the Unicode letters of their script.
//!
//! They hold their letters at the codes of Latin letters and signs, and a file that uses them says these
//! codes: `fgUnh` for `हिन्दी`, `evsjv‡\`k` for `বাংলাদেশ`, `{to` for `што`, `biujetis` for `ბიუჯეტის`,
//! `Ñ³Ù³ñ` for `համար`.
//!
//! The codes are those of the typewriter keys (Kruti Dev, Bijoy, the Georgian fonts), of the Yugoslav
//! 7-bit code (JUS I.B1.003) and of the Armenian 8-bit code (ARMSCII-8). Each one below was compared with
//! the glyph on a page, or stands alike in two published tables. What is in doubt is not here, and a word
//! that holds such a code stays as it is.
use std::{collections::HashMap, sync::LazyLock};

/// The hook of an "r" that is drawn above the end of its syllable and spoken before it.
pub(crate) const HOOK: char = '\u{e000}';

/// The code, and right behind it the letters that its glyph shows.
const KRUTI_DEV: &str =
    "!! \"ष् #रु %ः &- 'श् (; )द्ध *’ +़ ,ए -. .ण् /ध् :रू ;य <ढ =त्र >झ ?घ् @/ A। Bठ Cब् Dक् Eम् Fथ् \
     Gळ Hभ् Iप् Jश्र Kज्ञ Lस् Mड Nछ Oव् Pच् Qफ Rत् Sै Tज् Uन् Vट Wॅ Xग् Yल् Z\u{e000} [ख् \\? ], ^‘ _ऋ `ृ \
     aं bइ cब dक eम fि gह hी iप jर kा lस mउ nद oव pच qु rत sे tज uन vअ wू xग yल z्र {क्ष् |द्य }द्व ~् \
     ƒ१ „२ …३ †४ ‡५ ˆ६ ‰७ Š८ ‹९ å० ‚ॉ –दृ —कृ ™न्न् ¡ँ ¥ञ ª्र «त्र् ®ैं ±\u{e000}ं ³ङ ¶फ् ·ऽ ¸य् ºह् ¼( ½) \
     ¾= ¿{ À} Áप्र Ãई Äघ Åऊ Æर्ि Çिं Èीं Éर्िं Êी\u{e000} Ëध् Ìद्द Íट्ट Îट्ठ Ïड्ड Ñकृ Òभ Ó्य Ôड्ढ Öझ् Øक्र Ùत्त् \
     Üश् Ýफ्र Þ“ ß” àह्न áह्य âहृ ãह्म äक्त æद्र çप्र éन्न êट्ट ëट्ठ ìड्ड íद्द î्य ïड्ढ ñ॰ ôक्क ÷झ् •ऽ Œ॰";
/// Codes of Kruti Dev at which Walkman Chanakya has another glyph, or perhaps has.
const NOT_IN_WALKMAN: &str = "!\"()-/\\_¥®±¶·¸¼½ÆÇÈÉÊËÌÍÔÜÝî÷•Œ";
const WALKMAN: &str = "=त्र् Q\u{e001} èध्";
/// Those that no page with AARitu has shown yet, and the codes at which this font has another glyph.
const NOT_IN_RITU: &str = "GW‚–—™¶º¾ÀÃÄÆÇÈÉËÌÑÒÓÔÖÝïñ÷•";
const RITU: &str =
    "(( )) _; ¥िं §ठ्ठ ¬ॐ ²र्िं ´ञ् ¼द्ध ½ऋ ¿ॠ £र्ि °ीं Áङ्क Âङ्ग Êह्न Íह्ल Îह्र Ïकृ Úद्भ ß“ àह्व åद्ग èध् \
     òस्र ùद्म ý[ þ] Þ” Œ० µ— μ—";
const BIJOY: &str = "0০ 1১ 2২ 3৩ 4৪ 5৫ 6৬ 7৭ 8৮ 9৯ Aঅ Bই Cঈ Dউ Eঊ Fঋ Gএ Hঐ Iও Jঔ Kক Lখ Mগ Nঘ Oঙ Pচ Qছ Rজ Sঝ Tঞ \
     Uট Vঠ Wড Xঢ Yণ Zত _থ `দ aধ bন cপ dফ eব fভ gম hয iর jল kশ lষ mস nহ o\u{9dc} p\u{9dd} q\u{9df} rৎ sং tঃ uঁ \
     vা wি xী yু zু ~ূ |। &্ ^্ব ‚ূ ƒূ „ৃ …ৃ †ে ‡ে ˆৈ ‰ৈ ‣ৈ Šৗ ․ৗ ‹্ক Œ্ক্র ‘্তু ’্থ “ু ”চ্ –ু —্ত ˜দ্ ™দ্ \
     šন্ ›ন্ œ্ন Ÿ্ব ¡্ব ¢্ভ £্ভ্র ¤ম্ ¥্ম ¦্ব §্ম ¨্য ©\u{e000} ª্র «্র ¬্ল ®ষ্ ¯স্ °ক্ক ±ক্ট ²ক্ষ্ণ ³ক্ত ´ক্ম \
     µক্র μক্র ¶ক্ষ ·ক্স ¸গু ¹জ্ঞ ºগ্দ »গ্ধ ¼ঙ্ক ½ঙ্গ ¾জ্জ ¿্ত্র Àজ্ঝ Áজ্ঞ Âঞ্চ Ãঞ্ছ Äঞ্জ Åঞ্ঝ Æট্ট Çড্ড Èণ্ট \
     Éণ্ঠ Êণ্ড Ëত্ত Ìত্থ Í্ত Îত্র Ïদ্দ Ð– Ñ– Ò“ Ó” Ô‘ Õ’ Ö্র ×দ্ধ Øদ্ব Ùদ্ম Úন্ঠ Ûন্ড Üন্ধ Ýন্স Þপ্ট ßপ্ত \
     àপ্প áপ্স âব্জ ãব্দ äব্ধ åভ্র æু çম্ফ éল্ক êল্গ ëল্ট ìল্ড íল্প îল্ফ ïশু ðশ্চ ñশ্ছ òষ্ণ óষ্ট ôষ্ঠ õষ্ফ \
     öস্খ ÷স্ট ø্ল ùস্ফ ú্প ûহু üহৃ ýহ্ন þহ্ম ÿক্ষ";
const CYRILLIC: &str =
    "AА BБ VВ GГ DД EЕ @Ж ZЗ IИ JЈ KК LЛ QЉ MМ NН WЊ OО PП RР SС TТ ]Ћ UУ FФ HХ CЦ ^Ч XЏ [Ш \\Ђ \
     aа bб vв gг dд eе `ж zз iи jј kк lл qљ mм nн wњ oо pп rр sс tт }ћ uу fф hх cц ~ч xџ {ш |ђ";
const GEORGIAN: &str =
    "aა bბ gგ dდ eე vვ zზ Tთ iი kკ lლ mმ nნ oო pპ Jჟ rრ sს tტ uუ fფ qქ Rღ yყ Sშ Cჩ cც Zძ wწ Wჭ xხ \
     jჯ hჰ #№ $§ `„ ~“ _–";
/// ARMSCII-8, but for "և", which the fonts have at the code of the dash.
const ARMENIAN: &str =
    "£։ ¤) ¥( ¦» §« ¨և ©. ª՝ «, ¬- \u{ad}֊ ®… ¯՜ °՛ ±՞ ²Ա ³ա ´Բ µբ ¶Գ ·գ ¸Դ ¹դ ºԵ »ե ¼Զ ½զ ¾Է ¿է ÀԸ \
     Áը ÂԹ Ãթ ÄԺ Åժ ÆԻ Çի ÈԼ Éլ ÊԽ Ëխ ÌԾ Íծ ÎԿ Ïկ ÐՀ Ñհ ÒՁ Óձ ÔՂ Õղ ÖՃ ×ճ ØՄ Ùմ ÚՅ Ûյ ÜՆ Ýն ÞՇ ßշ àՈ \
     áո âՉ ãչ äՊ åպ æՋ çջ èՌ éռ êՍ ëս ìՎ íվ îՏ ïտ ðՐ ñր òՑ óց ôՒ õւ öՓ ÷փ øՔ ùք úՕ ûօ üՖ ýֆ μբ þ՚";

/// In Walkman Chanakya the right half of "क", "फ", "ऊ" and "रू": what stands before it changes with it.
pub(crate) const TAIL: char = '\u{e001}';

/// How the names of other such fonts begin, without signs and blanks. Their codes are not known here.
const OTHERS: [&str; 48] = [
    // Hindi, Marathi, Nepali
    "krutidev",
    "devlys",
    "shreedev",
    "akrutidev",
    "apsdv",
    "brhdevanagari",
    "chanakya",
    "walkmanchanakya",
    "dvtt",
    "dvbtt",
    "dvbwtt",
    "shusha",
    "preeti",
    "kantipur",
    // Gujarati, Punjabi
    "shreeguj",
    "gjtt",
    "lmgarun",
    "harikrishna",
    "shreepun",
    "pntt",
    "anmollipi",
    "gurbanilipi",
    "satluj",
    "asees",
    // Bengali, Assamese, Oriya
    "shreeban",
    "bntt",
    "astt",
    "shreeori",
    "ortt",
    // Tamil, Telugu, Kannada, Malayalam
    "shreetam",
    "tmtt",
    "bamini",
    "vanavil",
    "shreetel",
    "tltt",
    "shreekan",
    "kntt",
    "brhkannada",
    "nudi",
    "shreemal",
    "mltt",
    "mlbtt",
    // Vietnamese
    "vntime",
    "vnarial",
    "vnitimes",
    "vnihelve",
    // Greek and Hebrew
    "spionic",
    "sptiberian",
];

type Table = HashMap<char, &'static str>;

fn table(text: &'static str) -> Table {
    let entry = |part: &'static str| {
        let code = part.chars().next()?;
        Some((code, &part[code.len_utf8()..]))
    };
    text.split_ascii_whitespace().filter_map(entry).collect()
}

/// The codes of Kruti Dev without some of them, and with others.
fn like_kruti_dev(without: &str, with: &'static str) -> Table {
    let mut like = table(KRUTI_DEV);
    like.retain(|code, _| !without.contains(*code));
    like.extend(table(with));
    like
}

static TABLES: LazyLock<[Table; Code::COUNT]> = LazyLock::new(|| {
    [
        table(KRUTI_DEV),
        like_kruti_dev(NOT_IN_WALKMAN, WALKMAN),
        like_kruti_dev(NOT_IN_RITU, RITU),
        table(BIJOY),
        table(CYRILLIC),
        table(GEORGIAN),
        table(ARMENIAN),
    ]
});

/// The code of an old font.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Code {
    KrutiDev,
    Walkman,
    Ritu,
    Bijoy,
    Cyrillic,
    Georgian,
    Armenian,
}

/// The name of a font in a PDF without the mark of a subset.
pub(crate) fn family(name: &str) -> &str {
    match name.split_once('+') {
        Some((subset, rest)) if subset.len() == 6 => rest,
        _ => name,
    }
}

/// Whether a name is one of a font that is older than Unicode and whose codes are not known here.
pub(crate) fn is_other(name: &str) -> bool {
    let mut plain = family(name).to_ascii_lowercase();
    plain.retain(|c| c.is_ascii_alphanumeric());
    OTHERS.iter().any(|begin| plain.starts_with(begin)) && Code::in_pdf(name).is_none()
}

impl Code {
    pub(crate) const COUNT: usize = Self::Armenian as usize + 1;

    /// The code that the name of a font in a PDF stands for.
    pub(crate) fn in_pdf(name: &str) -> Option<Self> {
        let family = family(name).split([',', '-']).next()?;
        let mut plain: String = family.chars().filter(char::is_ascii_alphanumeric).collect();
        for style in ["Italic", "Bold", "Regular"] {
            plain.truncate(plain.strip_suffix(style).map_or(plain.len(), str::len));
        }
        let lower = plain.to_ascii_lowercase();
        if let Some(number) = lower.strip_prefix("krutidev") {
            // The fonts with higher numbers may have other codes.
            let known = number
                .parse::<u16>()
                .is_ok_and(|number| (10..200).contains(&number));
            return known.then_some(Self::KrutiDev);
        }
        if lower.starts_with("walkmanchanakya90") {
            return Some(Self::Walkman);
        }
        if lower == "aaritu" {
            return Some(Self::Ritu);
        }
        // "SutonnyOMJ" has the letters of Unicode.
        if plain.ends_with("MJ") && !plain.ends_with("OMJ") {
            return Some(Self::Bijoy);
        }
        // "CirTimes", "CirHelvetica", but not "Circular".
        let mut letters = plain.strip_prefix("Cir").unwrap_or_default().chars();
        if letters.next().is_some_and(|c| c.is_ascii_uppercase()) {
            return Some(Self::Cyrillic);
        }
        // Fonts with the letters of Unicode have other names: "Arian AMU", "Noto Sans Armenian".
        if lower.starts_with("arialarmenian") || lower.starts_with("timesarmenian") {
            return Some(Self::Armenian);
        }
        let georgian = ["nusx", "mtavr"];
        let maker = lower.starts_with("lit") || lower.starts_with("acad");
        (maker && georgian.iter().any(|part| lower.contains(part))).then_some(Self::Georgian)
    }

    /// The letters of the glyph at a code, or the character itself if the font has the same sign for it.
    /// None, if the glyph is not known.
    pub(crate) fn letters(self, code: char) -> Option<Letters> {
        if let Some(letters) = TABLES[self as usize].get(&code) {
            return Some(Letters::Other(letters));
        }
        let same = match self {
            Self::KrutiDev | Self::Walkman | Self::Ritu => code.is_ascii_digit(),
            Self::Bijoy => code.is_ascii() && !code.is_ascii_alphabetic(),
            Self::Cyrillic | Self::Georgian => !code.is_alphabetic(),
            Self::Armenian => code.is_ascii() || code > '\u{ff}' && !code.is_alphabetic(),
        };
        same.then_some(Letters::Same)
    }

    /// Whether the signs of a syllable are drawn in another order than they are written.
    pub(crate) fn has_signs(self) -> bool {
        !matches!(self, Self::Cyrillic | Self::Georgian | Self::Armenian)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Letters {
    Same,
    Other(&'static str),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_stands_once_in_its_table() {
        for (text, count) in [
            (KRUTI_DEV, 157),
            (RITU, 32),
            (BIJOY, 187),
            (CYRILLIC, 60),
            (GEORGIAN, 38),
            (ARMENIAN, 93),
        ] {
            assert_eq!(text.split_ascii_whitespace().count(), count);
            assert_eq!(table(text).len(), count);
            assert!(table(text).values().all(|letters| !letters.is_empty()));
        }
    }

    #[test]
    fn the_name_of_a_font_tells_its_code() {
        for (name, code) in [
            ("ABCDEF+KrutiDev010", Some(Code::KrutiDev)),
            ("ABCDEF+Kruti Dev 021,Bold", Some(Code::KrutiDev)),
            ("Kruti_Dev_100-Italic", Some(Code::KrutiDev)),
            ("KrutiDev", None),
            ("KrutiDev714", None),
            ("WalkmanChanakya901Bold", Some(Code::Walkman)),
            ("Chanakya", None),
            ("ACEIDL+AARitu-Normal", Some(Code::Ritu)),
            ("AARitu-BoldItalic", Some(Code::Ritu)),
            ("Ritu", None),
            ("BCDEEE+SutonnyMJ", Some(Code::Bijoy)),
            ("SutonnyMJ-Bold", Some(Code::Bijoy)),
            ("SutonnyMJ,BoldItalic", Some(Code::Bijoy)),
            ("TonnyBanglaMJ", Some(Code::Bijoy)),
            ("SutonnyOMJ", None),
            ("CirTimes_New_Roman-BoldItalic", Some(Code::Cyrillic)),
            ("CircularStd-Book", None),
            ("Cir", None),
            ("LitNusx", Some(Code::Georgian)),
            ("AcadMtavr-Bold", Some(Code::Georgian)),
            ("BCDEEE+Arial Armenian,Bold", Some(Code::Armenian)),
            ("TimesArmenianPSMT", Some(Code::Armenian)),
            ("NotoSansArmenian-Regular", None),
            ("Times New Roman", None),
            ("", None),
        ] {
            assert_eq!(Code::in_pdf(name), code, "{name}");
        }
    }

    #[test]
    fn a_font_without_a_table_is_known_by_its_name() {
        for name in [
            "ABCDEF+SHREE-DEV-0714-Bold",
            "Kruti Dev 714",
            ".VnTimeH",
            "ML-TTKarthika",
        ] {
            assert!(is_other(name), "{name}");
        }
        for name in ["ABCDEF+KrutiDev010", "Verdana", "Shree", ""] {
            assert!(!is_other(name), "{name}");
        }
    }
}
