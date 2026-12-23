//! The code pages of the Macintosh, which its files name by numbers of their own.
//!
//! Those of East Asia are the pages that Windows and the web use too, but for a few signs. The `codepage`
//! crate knows only the pages for Western Europe and for Cyrillic letters.
use encoding_rs::{BIG5, EUC_KR, Encoding, GBK, MACINTOSH, SHIFT_JIS};

/// The letters from 0x80 on for Greek and for Central Europe.
const GREEK: &str = "Ä¹²É³ÖÜ΅àâä΄¨çéèêë£™îï•½‰ôö¦€ùûü†ΓΔΘΛΞΠß®©ΣΪ§≠°·Α±≤≥¥ΒΕΖΗΙΚΜΦΫΨΩάΝ¬ΟΡ≈Τ«»…\u{a0}Υ\
    ΧΆΈœ–―“”‘’÷ΉΊΌΎέήίόΏύαβψδεφγηιξκλμνοπώρστθωςχυζϊϋΐΰ\u{ad}";
const CENTRAL: &str = "ÄĀāÉĄÖÜáąČäčĆćéŹźĎíďĒēĖóėôöõúĚěü†°Ę£§•¶ß®©™ę¨≠ģĮįĪ≤≥īĶ∂∑łĻļĽľĹĺŅņŃ¬√ńŇ∆«»…\u{a0}ň\
    ŐÕőŌ–—“”‘’÷◊ōŔŕŘ‹›řŖŗŠ‚„šŚśÁŤťÍŽžŪÓÔūŮÚůŰűŲųÝýķŻŁżĢˇ";
/// Where the pages for Icelandic and for Turkish differ from the one of Western Europe.
const ICELANDIC: [(u8, char); 6] = [
    (0xa0, 'Ý'),
    (0xdc, 'Ð'),
    (0xdd, 'ð'),
    (0xde, 'Þ'),
    (0xdf, 'þ'),
    (0xe0, 'ý'),
];
const TURKISH: [(u8, char); 6] = [
    (0xda, 'Ğ'),
    (0xdb, 'ğ'),
    (0xdc, 'İ'),
    (0xdd, 'ı'),
    (0xde, 'Ş'),
    (0xdf, 'ş'),
];

/// The encoding of a page of East Asia, whose letters have two bytes.
pub(super) fn wide(page: u16) -> Option<&'static Encoding> {
    Some(match page {
        10001 => SHIFT_JIS,
        10002 => BIG5,
        10003 => EUC_KR,
        10008 => GBK,
        _ => return None,
    })
}

/// The letters of these bytes in one of the pages for Greek, Central Europe, Icelandic and Turkish.
pub(super) fn letters(page: u16, bytes: &[u8]) -> Option<String> {
    let of = |all: &str| {
        let all: Vec<_> = all.chars().collect();
        let letter = |&byte: &u8| match byte.checked_sub(0x80) {
            None => byte.into(),
            Some(at) => all[usize::from(at)],
        };
        bytes.iter().map(letter).collect()
    };
    let western = |others: &[(u8, char)]| {
        let letter = |&byte: &u8| {
            let other = others.iter().find(|other| other.0 == byte);
            other.map_or_else(
                || {
                    MACINTOSH
                        .decode_without_bom_handling(&[byte])
                        .0
                        .into_owned()
                },
                |other| other.1.into(),
            )
        };
        bytes.iter().map(letter).collect()
    };
    Some(match page {
        10006 => of(GREEK),
        10029 => of(CENTRAL),
        10079 => western(&ICELANDIC),
        10081 => western(&TURKISH),
        _ => return None,
    })
}

/// The text of these bytes, and whether some of them are no letters in this page.
pub(super) fn decode(page: u16, bytes: &[u8]) -> Option<(String, bool)> {
    if let Some(encoding) = wide(page) {
        let (text, bad) = encoding.decode_without_bom_handling(bytes);
        return Some((text.into_owned(), bad));
    }
    letters(page, bytes).map(|text| (text, false))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_page_has_the_letters_of_its_language() {
        for (page, bytes, text) in [
            (10001, &b"\x82\xa8\x93\xc7"[..], "お読"),
            (10002, b"\xa4\xa4\xa4\xe5", "中文"),
            (10003, b"\xc7\xd1\xb1\xdb", "한글"),
            (10008, b"\xd6\xd0\xce\xc4", "中文"),
            (10006, b"\xa1\xe8\xde\xf7\xe1", "Γηόςα"),
            (10029, b"\x8c\xe4 \xb8", "Ćš ł"),
            (10079, b"\xdf\xdd\xe0 \x8a", "þðý ä"),
            (10081, b"\xdc\xdf\xdb \x9a", "İşğ ö"),
        ] {
            let read = decode(page, bytes);
            assert_eq!(read, Some((text.to_owned(), false)), "{page}");
        }
        assert_eq!(decode(10001, b"\x82"), Some(("\u{fffd}".to_owned(), true)));
        assert_eq!(decode(10021, b"a"), None);
        for all in [GREEK, CENTRAL] {
            assert_eq!(all.chars().count(), 128);
        }
    }
}
