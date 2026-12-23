// Added by DocTwill to pdf_oxide 0.3.78.
//! Fonts whose glyphs stand in an order of their own.
//!
//! The newer fonts of Windows and Office have the letters by the alphabet, each before the
//! same with an accent: A À Á Â … B C. No shift leads from a number to a character there.
//! But the numbers are the same in every file, for a program that puts a font into a file
//! keeps the places of its glyphs. The lists here are what files tell that have a table of
//! letters for these fonts, Calibri in 969 public files and Cambria in 96: more than one had to
//! tell it, and hardly any another one.
//!
//! A list has the number of a glyph, a colon and the characters from there on.
use super::character_order::family_of;
use std::collections::HashMap;

/// Calibri, in all its versions and weights.
const CALIBRI: &str = concat!(
    "4:AÀÁÂÃÄĀ 12:Å 14:ĄÆ 17:BCĆ 21:Č 23:ÇDĎĐ 28:E 30:ÉÊĚ 37:ĘFG 41:Ğ 44:H 47:I 49:ÍÎ 55:İ",
    " 58:J 60:K 62:L 64:Ľ 66:Ł 68:MN 71:ŇÑ 75:O 77:Ó 79:ÕÖ 83:ŐØ 86:ŒP 89:QRŔŘ 94:SŚ",
    " 97:ŠŞȘTŤȚ 104:U 106:Ú 109:ÜŪ 112:ŮŰ 115:VW 121:XY 124:Ý 127:ZŹŽŻa 144:bc 151:d 155:e",
    " 165:fg 171:h 174:i 185:j 187:k 189:l 195:mn 202:o 214:p 217:r 221:s 227:t 231:u 242:vw",
    " 254:z 258:aàáâãäāăå 268:ąæ 271:bcć 275:č 277:ç 282:dďđ 286:eèéêěëē 294:ėęf\u{e000} 299:ﬀ\u{e001} 302:ﬁ 304:\u{e002}",
    " 312:ﬃ 322:\u{e003} 325:\u{e004} 327:ﬂ 331:ﬄ\u{e005} 335:\u{e006}g 338:ğ 346:h 349:iìíî 354:ïī 357:įı 361:j 364:k 367:lĺľ 371:ł",
    " 373:mnńňñ 381:oòóôõöō 389:őø 392:œp 395:qrŕř 400:sś 403:šşș 408:ß 410:tťț 414:\u{e007}\u{e008} 417:\u{e009} 425:\u{e00a}\u{e00b}\u{e00c} 437:uùúûũüū",
    " 445:ůűųvw 452:ŵ 454:xy 457:ý 460:zźžżªº 493:` 498:´ 503:ˆ 508:ˇ 535:˚ 560:ΑΆΒΓΔΕΈΖΗ",
    " 570:ΘΙΊΪΚΛΜΝΞΟ 581:ΠΡΣΤΥΎΫΦΧΨΩΏ 626:αάβ 630:γδεέ 635:ηήθ 639:ιίϊΐκλμνξ 649:οόπρσςτυύϋ",
    " 660:φ 662:χψωώ΄ 676:АБВГ 682:ДЕ 685:ЁЖЗИЙ 694:К 696:Л 698:МН 701:О 703:ПРС 707:ТУ",
    " 711:ФХЦ 715:ЧШЩЪЫЬЭ 723:ЮЯ 780:аб 783:вг 788:д 790:е 792:ёжзий 798:ії 801:к 803:л",
    " 805:мн 808:о 810:п 812:рс 815:т 817:у 820:фхц 824:чшщъыьэєюя 842:!¡ 845:?¿ 853:,;:.…‘’",
    " 862:“” 866:‚„‹› 872:«» 876:/ 878:| 880:\\ 882:--––— 888:― 890:_•··()[]{} 910:*† 913:§",
    " 916:^~'\"& 923:@ 926:© 928:®™ 931:° 934:€ 936:$ 938:¢ 940:£ 950:№# 1004:0123456789⁰¹²³",
    " 1031:₂₃ 1064:⁄ 1066:½ 1068:¼ 1081:%‰ 1085:+− 1089:=≠≈<>±≤≥ 1103:√ 1105:Ωµ 1110:←→",
    " 1113:↓↗ 1116:↘ 1146:Ậ 1152:Ẹ 1155:Ế 1162:Ọ 1169:ƠỚ 1177:ƯỨ 1186:ạảấầẩẫậắ 1197:ặẹ",
    " 1200:ẽếềểễệỉịọ 1210:ốồ 1213:ỗộơớờở 1220:ợụủưứừửữự 1296:Ţţ 1301:ţ 1491:Ɓ 1494:Ɔ 1496:Ɖ",
    " 1499:Ǝ 1702:ǔ 1726:ȋ 1804:ṉ 2089:ɓɔ 2092:ɖ 2097:ɛ 2386:ʻ 2394:˃ 2398:ˊ 2670:ϕ 2896:ό",
    " 3381:‒ 3423:│ 3508:□▪ 3511:●◦❶❷❸❹❺",
);

/// Cambria.
const CAMBRIA: &str = concat!(
    "4:ABCDEFGHIJKLMNOPQRSTUVWXYZ 32:Â 34:Ä 36:Ă 44:Č 46:Ç 50:É 59:Ğ 66:Î 71:İ 88:ÕÖ 101:ŠŞȘ",
    " 111:Ü 126:Ž 131:abcdefghijklmnopqrstuvwxyzàáâ 161:ä 164:å 171:č 173:ç 176:èéêě 186:ğ",
    " 192:íî 205:ľ 210:ň 215:óôõö 222:ø 230:šşș 236:ț 239:úû 242:ü 253:ý 257:ž 428:& 475:¸",
    " 481:,;:.…- 488:! 491:? 494:‘’ 498:“” 503:„ 508:«» 512:/|– 516:— 520:•· 523:() 527:[]",
    " 535:* 540:ΑΒΓΔΕ 546:ΗΘΙΚΛΜΝ 554:ΟΠΡΣΤΥΦΧ 563:Ω 565:Έ 573:αβ 576:γδεζηθ",
    " 583:ικλμνξοπρσςτυφ 598:χψωάέήίϊ 607:όύ 611:ώ 655:АБВГДЕЖЗИЙКЛМНОПРСТУФХЦЧШЩЪ 684:ЭЮЯ",
    " 690:Є 694:ІЇ 707:абвгдежзийклмнопрстуфхцчшщъыьэюя 742:є 745:ёії 820:_'\"@ 825:© 827:™",
    " 832:€ 836:$ 850:№# 882:0123456789 894:² 936:% 938:+ 940:± 945:= 948:<> 951:≥ 953:°",
    " 959:Δ 976:f 1372:→",
);

/// The versions of Cambria whose figures stand four places later.
const OTHER_CAMBRIA: &str = concat!(
    "4:ABCDEFGHIJKLMNOPQRSTUVWXYZ 46:Ç 59:Ğ 71:İ 89:Ö 102:Ş 111:Ü",
    " 131:abcdefghijklmnopqrstuvwxyz 159:â 173:ç 176:èé 186:ğ 199:ı 218:ö 231:ş 242:ü 428:&",
    " 481:,;:.…- 488:! 491:? 494:‘’ 498:“” 508:«» 512:/ 514:– 523:() 527:[] 535:* 542:ΓΔΕ",
    " 551:Μ 554:ΟΠ 557:ΣΤΥ 573:αβ 578:ε 583:ικλµ 589:οπ 592:σ 594:τυ 598:χ 601:άέ 607:ό",
    " 655:АБВГДЕЖЗИ 665:КЛМНОПРСТУФХЦЧШ 684:ЭЮЯ 690:Є 694:І",
    " 707:абвгдежзийклмнопрстуфхцчшщъыьэюя 742:є 745:ёії 825:'\" 854:№ 886:0123456789 942:+−",
    " 949:=",
);

/// What the characters for private use in a list stand for, from U+E000 on: Calibri has a
/// glyph for these letters together, and Unicode has none.
const LIGATURES: [&str; 13] = [
    "fb", "fh", "fí", "fj", "fk", "ft", "fft", "tf", "ti", "tí", "tt", "ttf", "tti",
];

/// The letters that a character of a list stands for, if it is no letter itself.
pub(super) fn letters(c: char) -> Option<&'static str> {
    let place = u32::from(c).checked_sub(0xe000)?;
    LIGATURES.get(place as usize).copied()
}

/// The lists for a font by its name. There are two where versions of a font differ.
pub(super) fn lists_for(name: &str) -> &'static [&'static str] {
    const FAMILIES: [(&str, &[&str]); 3] = [
        ("calibri", &[CALIBRI]),
        ("calibrilight", &[CALIBRI]),
        ("cambria", &[CAMBRIA, OTHER_CAMBRIA]),
    ];
    family_of(name, &FAMILIES).unwrap_or_default()
}

/// The characters of a list by the numbers of their glyphs.
pub(super) fn characters(list: &str) -> HashMap<u32, char> {
    let runs = list
        .split(' ')
        .filter_map(|run| run.split_once(':'))
        .filter_map(|(first, run)| Some((first.parse::<u32>().ok()?, run)));
    runs.flat_map(|(first, run)| (first..).zip(run.chars()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_has_each_number_and_each_letter_once() {
        for list in [CALIBRI, CAMBRIA, OTHER_CAMBRIA] {
            let written: usize = list
                .split(' ')
                .map(|run| run.split_once(':').unwrap().1.chars().count())
                .sum();
            let characters = characters(list);
            assert_eq!(characters.len(), written);
            assert!(characters
                .values()
                .all(|c| !c.is_whitespace() && !c.is_control()));
        }
        assert_eq!(characters(CALIBRI)[&1004], '0');
        assert_eq!(characters(CALIBRI)[&855], ':');
        for (number, told) in [
            (297, "fb"),
            (332, "ft"),
            (335, "fft"),
            (415, "ti"),
            (427, "tti"),
        ] {
            assert_eq!(letters(characters(CALIBRI)[&number]), Some(told));
        }
        assert_eq!(characters(CALIBRI)[&336], 'g');
        assert_eq!(letters('g'), None);
    }

    #[test]
    fn a_family_is_known_by_its_name() {
        for name in [
            "ABCDEF+Calibri",
            "Calibri,Bold",
            "Calibri-BoldItalic",
            "Calibri-Light",
            "BCDFEE+Calibri-Bold-Identity-H",
        ] {
            assert_eq!(lists_for(name), [CALIBRI], "{name}");
        }
        assert!(lists_for("CalibriAccents").is_empty());
        assert!(lists_for("CambriaMath").is_empty());
    }
}
