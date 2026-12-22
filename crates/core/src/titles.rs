//! How the titles of tables and pictures begin, in many languages: "Table 3", "Abb. 2-1", "表 1",
//! "1. Taulukko".

/// What a title numbers, as its first words say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Named {
    Table,
    Picture,
    /// A box or an exhibit can hold either.
    Either,
    /// An equation, a listing or an algorithm.
    Text,
}

// All words stand here in small letters, and each in one list only.
const TABLES: &[&str] = &[
    // English, German, French, Spanish, Portuguese, Italian
    "tab",
    "table",
    "tabelle",
    "tableau",
    "tabla",
    "cuadro",
    "tabela",
    "quadro",
    "tabella",
    // Swedish, Danish, Norwegian, Czech, Slovak, Turkish, Vietnamese
    "tabell",
    "tabulka",
    "tabuľka",
    "tablo",
    "bảng",
    // Russian, Ukrainian, Bulgarian, Greek, Arabic, Persian, Korean
    "табл",
    "таблица",
    "таблиця",
    "πίνακας",
    "جدول",
    "الجدول",
    "표",
];
const PICTURES: &[&str] = &[
    // English, German, French, Spanish, Portuguese, Italian
    "fig",
    "figs",
    "figure",
    "figures",
    "scheme",
    "chart",
    "plate",
    "video",
    "map",
    "photo",
    "image",
    "illustration",
    "diagram",
    "graph",
    "abb",
    "abbildung",
    "grafik",
    "schaubild",
    "foto",
    "bild",
    "graphique",
    "schéma",
    "figura",
    "gráfico",
    "gráfica",
    "ilustración",
    "imagen",
    "imagem",
    "ilustração",
    "grafico",
    // Dutch, Swedish, Danish, Norwegian, Polish, Czech, Slovak, Turkish, Indonesian, Vietnamese
    "figuur",
    "afbeelding",
    "grafiek",
    "figur",
    "rys",
    "rysunek",
    "wykres",
    "obr",
    "obrázek",
    "obrázok",
    "graf",
    "şekil",
    "gambar",
    "hình",
    // Russian, Ukrainian, Bulgarian, Greek, Arabic, Persian, Korean
    "рис",
    "рисунок",
    "схема",
    "диаграмма",
    "график",
    "фото",
    "фиг",
    "фигура",
    "σχήμα",
    "εικόνα",
    "διάγραμμα",
    "شكل",
    "الشكل",
    "صورة",
    "그림",
    "도표",
    "사진",
];
const EITHER: &[&str] = &["exhibit", "box", "encadré"];
const TEXTS: &[&str] = &["algorithm", "listing"];

// Languages that number them as they number a section: "1. Taulukko" is Finnish for "Table 1".
const COUNTED_TABLES: &[&str] = &[
    "taulukko",
    "taulu",
    "táblázat",
    "tabel",
    "tabula",
    "lentelė",
    "taula",
];
const COUNTED_PICTURES: &[&str] = &[
    "kuvio",
    "kuva",
    "ábra",
    "kép",
    "joonis",
    "attēls",
    "pav",
    "paveikslas",
    "irudia",
];

/// These number a line that stands by itself in the text.
const EQUATIONS: &[&str] = &[
    "equation",
    "eq",
    "formula",
    "gleichung",
    "formel",
    "équation",
    "ecuación",
    "equação",
    "equazione",
    "vergelijking",
    "уравнение",
    "формула",
];

/// What can stand before the word: "Supplementary Table S4", "Extended Data Fig. 1".
const BEFORE: &[&str] = &[
    "supplementary",
    "supplemental",
    "supporting",
    "supplement",
    "additional",
    "appendix",
    "annex",
    "extended",
    "data",
    "information",
    "online",
    "web",
    "si",
];

/// What a word numbers.
fn names(word: &str) -> Option<Named> {
    let word = word.to_lowercase();
    let has = |words: &[&str]| words.contains(&word.as_str());
    if has(TABLES) || has(COUNTED_TABLES) {
        Some(Named::Table)
    } else if has(PICTURES) || has(COUNTED_PICTURES) {
        Some(Named::Picture)
    } else if has(EITHER) {
        Some(Named::Either)
    } else {
        has(TEXTS).then_some(Named::Text)
    }
}

/// Whether a word names a table or a picture in a language that numbers them as it numbers a
/// section.
pub fn counted(word: &str) -> bool {
    let word = word.to_lowercase();
    COUNTED_TABLES.contains(&word.as_str()) || COUNTED_PICTURES.contains(&word.as_str())
}

/// Whether a line begins with the number of a picture, a table or the like: "Figure 3", "Tab. 2-1",
/// "Supplementary Table S4", "图 3".
pub fn caption(text: &str) -> bool {
    captioned(text).is_some()
}

/// Whether a line has the number of a picture or a table and nothing else, so that the words of the
/// caption stand below it.
pub fn caption_number(text: &str) -> bool {
    captioned(text).is_some_and(|words| !words.contains(char::is_alphanumeric))
}

/// The words behind the number of a picture, a table or the like. None without such a number.
fn captioned(text: &str) -> Option<&str> {
    let mut rest = text.trim_start_matches(|c: char| !c.is_alphanumeric());
    for _ in 0..3 {
        if let Some(behind) = rest.strip_prefix(['表', '图', '圖', '図']) {
            let number = behind.trim_start();
            let words = number.trim_start_matches(|c: char| c.is_numeric() || "-–.".contains(c));
            return number.starts_with(char::is_numeric).then_some(words);
        }
        let end = rest
            .find(|c: char| !c.is_alphabetic())
            .unwrap_or(rest.len());
        let (word, behind) = rest.split_at(end);
        if word.is_empty() {
            return None;
        }
        let behind = behind.trim_start_matches(|c: char| c == '.' || c.is_whitespace());
        if names(word).is_some() {
            // "3", "S4", "ES-1" and "IV", but no word
            let (number, words) = behind
                .split_once(char::is_whitespace)
                .unwrap_or((behind, ""));
            let number = number.trim_end_matches(|c: char| !c.is_alphanumeric());
            let counts = number.chars().take(4).any(char::is_numeric)
                || !number.is_empty() && number.bytes().all(|b| b"IVX".contains(&b));
            return counts.then_some(words);
        }
        rest = behind;
    }
    None
}

/// Signs within the number of a table: "2-1", "3.4", "5‑4".
const JOINS: [char; 6] = ['.', '-', '\u{2011}', '–', '\u{2212}', '/'];
/// The full stops of the scripts that have one of their own. There it is nothing but the end of a
/// sentence.
const STOPS: [char; 7] = ['。', '．', '｡', '।', '॥', '۔', '։'];

/// Whether a paragraph below a title is short enough to belong to it: the second line of the title,
/// or the unit of the values.
pub fn is_line(text: &str) -> bool {
    const SIGNS: usize = 200;
    text.chars().nth(SIGNS).is_none() && !text.starts_with("- ")
}

/// What a paragraph numbers that is the title of a table, a picture or the like, and the words of the
/// title. None for a sentence such as "Table 2 shows the costs", and none for an entry in a list of
/// tables, which ends with the number of a page. The marks of Markdown can stand around it.
pub fn title(text: &str) -> Option<(Named, &str)> {
    let text = text.trim();
    let start = text.trim_start_matches(['*', '_', ' ']);
    // Who sets a whole line in bold or italics writes a title, also where it begins in small letters.
    let marks = &text[..text.len() - start.len()].trim_end();
    let whole = !marks.is_empty()
        && start.strip_suffix(marks).is_some_and(|inside| {
            !inside.contains(marks) && !inside.trim_end().ends_with(['.', ':', ';', '?', '!'])
        });
    let (start, close) = match start.chars().next()? {
        '(' => (&start[1..], ")"),
        '[' => (&start[1..], "]"),
        '<' => (&start[1..], ">"),
        '〈' => (&start['〈'.len_utf8()..], "〉"),
        '【' => (&start['【'.len_utf8()..], "】"),
        _ => (start, ""),
    };
    let (named, rest) = label(start)?;
    let rest = rest.trim_start_matches('*');
    let rest = match close {
        "" => rest,
        close => rest.trim_start().strip_prefix(close).unwrap_or(rest),
    };
    let words = rest.trim_start();
    let mut signs = words.chars();
    let (next, second) = (signs.next(), signs.next());
    // "Table 2 shows", "Table 2, which", "Table 2)". Chinese and Japanese need no space, and
    // "Table 2Costs" lacks one.
    let glued = rest.len() == words.len()
        && next.is_some_and(char::is_alphanumeric)
        && next.is_some_and(|c| c < '\u{2e80}')
        && !(next.is_some_and(char::is_uppercase) && second.is_some_and(char::is_lowercase));
    let spoken = rest.starts_with([',', ';', ')', ']', '?', '%', '’', '\''])
        || glued
        || words.len() < rest.len() && !whole && next.is_some_and(|c| c.is_lowercase() || c == ',');
    // "Boats ........ 12", "Boats\t12"
    let page = words.trim_end();
    let before = page.trim_end_matches(|c: char| c.is_ascii_digit());
    let bare = before.trim_end_matches(['.', '…', '·', ' ']);
    let dots = before[bare.len()..].chars().map(|c| match c {
        '…' => 3,
        ' ' => 0,
        _ => 1,
    });
    let listed = before.len() < page.len() && (before.ends_with('\t') || dots.sum::<usize>() > 3);
    (!spoken && !listed && !words.ends_with(STOPS)).then_some((named, words))
}

/// What the first words number, and what stands behind the number.
fn label(text: &str) -> Option<(Named, &str)> {
    // "1. Taulukko", "2 pav."
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    if (1..=3).contains(&digits) {
        let rest = text[digits..].trim_start_matches(['.', '-', '\u{2011}', ' ', '\u{a0}']);
        let (word, rest) = word(rest);
        return (rest.len() + word.len() + digits < text.len() && counted(word))
            .then(|| Some((names(word)?, rest.strip_prefix('.').unwrap_or(rest))))?;
    }
    let mut text = text;
    let mut before = false;
    for _ in 0..4 {
        let chinese = text.trim_start_matches(['附', '續', '续', '補', '补']);
        if let Some(rest) = chinese.strip_prefix(['表', '图', '圖', '図']) {
            let named = match chinese.starts_with('表') {
                true => Named::Table,
                false => Named::Picture,
            };
            return Some((named, number(rest)?));
        }
        let (word, rest) = word(text);
        if let Some(named) = names(word) {
            return Some((named, number(rest)?));
        }
        if EQUATIONS.contains(&word.to_lowercase().as_str()) {
            return Some((Named::Text, number(rest)?));
        }
        // "Appendix A Table 3"
        let letter = before && word.len() == 1;
        before = BEFORE.contains(&word.to_lowercase().as_str());
        if !before && !letter {
            return None;
        }
        text = rest.trim_start_matches(['.', '-', ' ', '\u{a0}']);
    }
    None
}

/// The word at the start of a text, and the rest.
fn word(text: &str) -> (&str, &str) {
    let end = text.find(|c: char| !c.is_alphabetic());
    text.split_at(end.unwrap_or(text.len()))
}

/// What stands behind a number: "3", "2-1", "S4", "ES-1", "A.2", "1a", "IV", "一", or a letter that a sign
/// follows as in "Table A:". None without one.
fn number(text: &str) -> Option<&str> {
    let text = text.trim_start_matches(|c: char| c == '.' || c.is_whitespace());
    let digits = |text: &str| -> usize {
        let digits = text.chars().take_while(|c| c.is_numeric());
        digits.map(char::len_utf8).sum()
    };
    let (letters, _) = word(text);
    let mut at = if letters.len() <= 3 { letters.len() } else { 0 };
    if at > 0 && text[at..].starts_with(JOINS) {
        let sign = text[at..].chars().next().map_or(0, char::len_utf8);
        at += if digits(&text[at + sign..]) > 0 {
            sign
        } else {
            0
        };
    }
    let count = digits(&text[at..]);
    if count == 0 {
        let rest = &text[letters.len()..];
        let roman = !letters.is_empty() && letters.bytes().all(|b| b"IVXL".contains(&b));
        let sign = rest.is_empty() || rest.starts_with(['.', ':', ')', '–', '—', '*']);
        let letter = letters.len() == 1 && letters.starts_with(|c: char| c.is_ascii_uppercase());
        let chinese = text.trim_start_matches(|c| "一二三四五六七八九十".contains(c));
        return match chinese.len() < text.len() {
            true => Some(chinese),
            false => (roman || letter && sign).then_some(rest),
        };
    }
    at += count;
    while text[at..].starts_with(JOINS) {
        let sign = text[at..].chars().next().map_or(0, char::len_utf8);
        let more = digits(&text[at + sign..]);
        if more == 0 {
            break;
        }
        at += sign + more;
    }
    // "1a", "3B"
    let mut rest = text[at..].chars();
    let letter = rest.next().is_some_and(|c| c.is_ascii_alphabetic());
    if letter && !rest.next().is_some_and(char::is_alphanumeric) {
        at += 1;
    }
    Some(&text[at..])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn numbers(text: &str) -> Option<Named> {
        title(text).map(|title| title.0)
    }

    #[test]
    fn a_word_stands_in_one_list() {
        let lists = [
            TABLES,
            PICTURES,
            EITHER,
            TEXTS,
            COUNTED_TABLES,
            COUNTED_PICTURES,
            EQUATIONS,
        ];
        let words: HashSet<_> = lists.iter().copied().flatten().collect();
        assert_eq!(
            words.len(),
            lists.iter().map(|list| list.len()).sum::<usize>()
        );
        assert!(words.iter().all(|word| **word == word.to_lowercase()));
    }

    #[test]
    fn captions_begin_with_a_word_and_a_number() {
        for text in [
            "Figure 3. Boats",
            "FIG 2−3−19",
            "Tab. 2-1",
            "Supplementary Table S4: Boats",
            "Table IV",
            "Extended Data Fig. 1",
            "Abb. 4: Boote",
            "Рис. 5. Лодки",
            "图 3 船",
            "表1",
            "図 2-1 船",
            "그림 2",
            "표 1",
            "شكل 1",
            "Table ES-1",
            "Box 2",
        ] {
            assert!(caption(text), "{text}");
            assert!(title(text).is_some(), "{text}");
        }
        for text in [
            "Table of contents",
            "Figures and tables",
            "Chapter 4",
            "Box office",
            "Table manners 3",
            "3 Table 4",
            "Plate Tectonics",
            "表現",
            "Imaging of Class I Objects",
            "Map in Hand",
            "",
        ] {
            assert!(!caption(text), "{text}");
            assert_eq!(title(text), None, "{text}");
        }
        for text in [
            "Table 1.",
            "Taulu 1.",
            "FIGURE 3:",
            "Table IV",
            "表 1",
            "图2-1.",
            "Supplementary Table S4",
        ] {
            assert!(caption_number(text), "{text}");
        }
        for text in [
            "Table 1. Boats",
            "表1船",
            "Figure 3 Boats",
            "Chapter 4",
            "4.1",
            "",
        ] {
            assert!(!caption_number(text), "{text}");
        }
    }

    #[test]
    fn a_title_says_what_it_numbers() {
        for text in [
            "Table 1: Boats in the north",
            "TABLE 1. BOATS IN THE NORTH",
            "**Table 1.** Boats",
            "Table 1 Boats in the north",
            "Table S1: Boats",
            "Supplementary table 4: Boats",
            "Appendix A Table 3: Boats",
            "Table 5\u{2011}4.  Boats",
            "Table A: Boats",
            "Table 2",
            "Table 2 (continued)",
            "Tablo 1. Tekneler",
            "Tabela 1: Barcos",
            "Tableau 1. Bateaux",
            "Tab. 3 – Boote",
            "1. Taulukko: Veneet",
            "2. táblázat. Hajók",
            "表一：船",
            "附表3 船的数量",
            "[표 1] 배",
            "Table 1a. Boats",
            "Table 1Boats in the north",
            "**Table 4.3  boats in the north, 2024**",
            "***Table 4 boats***",
            "Table 1. Boats. 2012",
            "Table 1. Boats … 2012",
        ] {
            assert_eq!(numbers(text), Some(Named::Table), "{text}");
        }
        for text in [
            "Figure 2: Boats",
            "Abb. 4: Boote",
            "3 pav. Laivai",
            "圖 2 船",
        ] {
            assert_eq!(numbers(text), Some(Named::Picture), "{text}");
        }
        assert_eq!(numbers("Exhibit 4 – Boats"), Some(Named::Either));
        assert_eq!(numbers("Equation 1: Boats"), Some(Named::Text));
        assert_eq!(title("**Table 2.**").map(|t| t.1), Some(".**"));
    }

    #[test]
    fn a_sentence_about_a_table_is_no_title() {
        for text in [
            "Table 1 shows that the north has grown.",
            "**Table 1** shows that the north has grown.",
            "Table 1, which stands above, shows it.",
            "Table 1) and more",
            "Table 1’s numbers",
            "Tabelle 1 zeigt den Norden.",
            "Tableau 1 montre le nord.",
            "Figures 1 and 2 show boats.",
            "1. táblázat mutatja a hajókat.",
            "See Table 2.",
            "In Table 2 the boats are counted.",
            "表1顯示船的數量增加了。",
            "Table A shows the boats.",
            "Table 1: Boats\t12",
            "Table 1: Boats …… 12",
            "Table 1. Boats ........ 12",
            "Table 12px wide",
            "**Table 1 shows that the north has grown.**",
            "**Table 1** shows that the north **has grown**",
            "Table 1shows boats",
        ] {
            assert_eq!(title(text), None, "{text}");
        }
    }
}
