//! How the titles of tables and pictures begin, in many languages: "Table 3", "Abb. 2-1", "表 1",
//! "1. Taulukko".
use std::{collections::HashMap, sync::LazyLock};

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

// All words stand here in small letters, and each in one list only, by the first language that has it.
const TABLES: &[&str] = &[
    // English, German, French, Spanish, Portuguese, Italian, Galician
    "tab",
    "table",
    "tabelle",
    "tableau",
    "tabla",
    "cuadro",
    "tabela",
    "quadro",
    "tabella",
    "táboa",
    // Swedish and Norwegian, Icelandic, Welsh and as a short form
    "tabell",
    "tafla",
    "tabl",
    // Czech, Slovak, Croatian and Polish, Slovenian, Romanian
    "tabulka",
    "tabuľka",
    "tablica",
    "preglednica",
    "razpredelnica",
    "tabelul",
    // Turkish, Azerbaijani, Vietnamese, Malay
    "tablo",
    "çizelge",
    "cədvəl",
    "bảng",
    "jadual",
    // Russian and Bulgarian, Ukrainian, Belarusian, Serbian and Macedonian, Greek
    "табл",
    "таблица",
    "таблиця",
    "табліца",
    "табела",
    "πίνακας",
    "πινακας",
    // Arabic and Persian, Hebrew, Hindi, Bengali, Korean, Thai
    "جدول",
    "الجدول",
    "טבלה",
    "לוח",
    "सारणी",
    "तालिका",
    "সারণি",
    "표",
    "ตาราง",
    "ตารางที",
];
const PICTURES: &[&str] = &[
    // English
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
    "photograph",
    "picture",
    "image",
    "illustration",
    "diagram",
    "graph",
    // German
    "abb",
    "abbildung",
    "grafik",
    "schaubild",
    "darstellung",
    "diagramm",
    "schema",
    "karte",
    "skizze",
    "foto",
    "bild",
    // French
    "graphique",
    "schéma",
    "diagramme",
    "carte",
    "planche",
    // Spanish, Portuguese, Italian, Catalan
    "figura",
    "gráfico",
    "gráfica",
    "ilustración",
    "imagen",
    "esquema",
    "diagrama",
    "mapa",
    "lámina",
    "fotografía",
    "imagem",
    "ilustração",
    "fotografia",
    "grafico",
    "immagine",
    "mappa",
    "gràfic",
    "imatge",
    // Dutch, Swedish, Danish, Norwegian, Icelandic, Welsh
    "figuur",
    "afbeelding",
    "grafiek",
    "kaart",
    "figur",
    "karta",
    "billede",
    "bilde",
    "mynd",
    "ffigur",
    // Polish, Czech, Slovak
    "rys",
    "rysunek",
    "ryc",
    "rycina",
    "wykres",
    "schemat",
    "ilustracja",
    "fot",
    "zdjęcie",
    "obr",
    "obrázek",
    "obrázok",
    "graf",
    // Croatian, Bosnian, Serbian and Slovenian, Romanian, Hungarian
    "slika",
    "grafikon",
    "shema",
    "crtež",
    "grafic",
    "graficul",
    "imaginea",
    "harta",
    "térkép",
    // Finnish, Estonian, Latvian, Lithuanian
    "kaavio",
    "kartta",
    "skeem",
    "graafik",
    "pilt",
    "diagramma",
    "grafiks",
    "shēma",
    "grafikas",
    // Turkish, Azerbaijani, Indonesian and Malay, Vietnamese
    "şekil",
    "şema",
    "resim",
    "fotoğraf",
    "harita",
    "şəkil",
    "qrafik",
    "sxem",
    "gambar",
    "bagan",
    "peta",
    "rajah",
    "hình",
    // Russian and Bulgarian
    "рис",
    "рисунок",
    "схема",
    "диаграмма",
    "график",
    "фото",
    "иллюстрация",
    "карта",
    "чертеж",
    "фиг",
    "фигура",
    "графика",
    "диаграма",
    "снимка",
    // Ukrainian, Belarusian, Serbian and Macedonian
    "мал",
    "малюнок",
    "графік",
    "діаграма",
    "малюнак",
    "рысунак",
    "рыс",
    "слика",
    "графикон",
    "шема",
    // Greek, whose capitals have no accents
    "σχήμα",
    "σχημα",
    "σχ",
    "εικόνα",
    "εικονα",
    "εικ",
    "διάγραμμα",
    "διαγραμμα",
    "γράφημα",
    "γραφημα",
    "χάρτης",
    "χαρτης",
    // Arabic, Persian, Hebrew, Korean
    "شكل",
    "الشكل",
    "صورة",
    "رسم",
    "مخطط",
    "خريطة",
    "شکل",
    "نمودار",
    "تصویر",
    "איור",
    "תרשים",
    "תמונה",
    "גרף",
    "그림",
    "도표",
    "사진",
    "รูป",
    "รูปที",
    "ภาพ",
    "ภาพที",
    "แผนภูมิ",
    "แผนภูมิที",
];
const EITHER: &[&str] = &[
    // English, German, French, Spanish, Italian, Croatian, Vietnamese
    "exhibit",
    "box",
    "übersicht",
    "encadré",
    "recuadro",
    "riquadro",
    "tavola",
    "prikaz",
    "biểu",
];
const TEXTS: &[&str] = &["algorithm", "listing"];

// Languages that number them as they number a section: "1. Taulukko" is Finnish for "Table 1".
const COUNTED_TABLES: &[&str] = &[
    // Finnish, Hungarian, Estonian, Latvian, Lithuanian, Basque and Catalan
    "taulukko",
    "taulu",
    "táblázat",
    "tabel",
    "tabula",
    "lentelė",
    "taula",
    // Uzbek in both scripts, Kazakh
    "jadval",
    "жадвал",
    "кесте",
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
    // Uzbek in both scripts, Kazakh, Kyrgyz
    "rasm",
    "расм",
    "сурет",
    "сүрөт",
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

/// What can stand between the word and its number: "Table No. 1", "Obrázek č. 3", "جدول رقم 2".
const SIGNS: &[&str] = &[
    "no",
    "nr",
    "nro",
    "núm",
    "num",
    "č",
    "čís",
    "br",
    "št",
    "бр",
    "αρ",
    "số",
    "رقم",
    "شماره",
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

static NAMES: LazyLock<HashMap<&str, Named>> = LazyLock::new(|| {
    let lists = [
        (TABLES, Named::Table),
        (COUNTED_TABLES, Named::Table),
        (PICTURES, Named::Picture),
        (COUNTED_PICTURES, Named::Picture),
        (EITHER, Named::Either),
        (TEXTS, Named::Text),
    ];
    let words = |(words, named): (&'static [&str], _)| words.iter().map(move |word| (*word, named));
    lists.into_iter().flat_map(words).collect()
});

/// What a word numbers.
fn names(word: &str) -> Option<Named> {
    // The capital of the Turkish i leaves a dot of its own.
    let word = word.to_lowercase().replace('\u{307}', "");
    NAMES.get(word.as_str()).copied()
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

/// The unnumbered caption of a Markdown table. A colon needs a space and a title
/// after it. Four leading spaces or a tab instead make an indented code block.
pub fn table_caption(line: &str) -> bool {
    if line.starts_with("    ") || line.trim_start_matches(' ').starts_with('\t') {
        return false;
    }
    let Some((label, words)) = line.trim_start().split_once(':') else {
        return false;
    };
    (label.is_empty() || label.eq_ignore_ascii_case("table"))
        && words.starts_with(char::is_whitespace)
        && words.contains(char::is_alphanumeric)
        && !words.contains("<!--")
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
        let behind = behind.trim_start_matches(|c: char| DOTS.contains(&c) || c.is_whitespace());
        if names(word).is_some() {
            let behind = signed(behind);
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

/// What can stand between the word and its number and is no letter: a full stop, and the sign for the
/// tone at the end of the Thai word for "Table No."
const DOTS: [char; 2] = ['.', '\u{e48}'];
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

/// Whether such a paragraph is a sentence of the running text. The unit of the values is shorter, and a
/// second line of a title hardly ever ends like this.
pub fn is_sentence(text: &str) -> bool {
    const SIGNS: usize = 60;
    let end = text.trim_end_matches([')', '"', '”', '’', '»', '*', '_', ' ', '\u{a0}']);
    text.chars().nth(SIGNS).is_some() && (end.ends_with(['.', '!', '?']) || end.ends_with(STOPS))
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
        || words.len() < rest.len() && !whole && next.is_some_and(|c| c.is_lowercase() || c == ',')
        || sentence(rest, words);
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

/// Whether the words behind a number go on as a sentence where no small letter shows it.
fn sentence(rest: &str, words: &str) -> bool {
    let begins = words.chars().next();
    let blank = words.len() < rest.len();
    // Korean writes a particle next to its number: "표 2은 …".
    let particle = !blank && begins.is_some_and(|c| ('가'..='힣').contains(&c));
    // A verb of two signs in the past: "表2列出了…".
    let past = words.chars().nth(2) == Some('了');
    // "Table 2 (see the annex) has …", and what ends with a full stop in a script without capitals.
    let ends = words.trim_end_matches(['*', '_', ' ']).ends_with('.');
    let inside = words
        .strip_prefix(OPEN)
        .and_then(|text| text.split_once(CLOSE));
    let small = inside.is_some_and(|(_, text)| text.trim_start().starts_with(char::is_lowercase));
    let plain = |c: char| c.is_alphabetic() && !c.is_lowercase() && !c.is_uppercase();
    particle || past || ends && (small || blank && begins.is_some_and(plain))
}

/// What the first words of a title or a sentence number, and what stands behind the number.
pub fn numbered(text: &str) -> Option<(Named, &str)> {
    label(text.trim_start_matches(['*', '_', ' ']))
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

/// What begins at the number, behind a sign such as "No.", "N°", "n.º" or "№". Without a sign, or
/// where no number follows it, the text as it is.
fn signed(text: &str) -> &str {
    let (sign, rest) = word(text);
    let short = sign.trim_end_matches('º');
    // "Table N 1" and "Table N1" have a number that begins with a letter.
    let marked = short.len() < sign.len() || rest.starts_with(['.', '°', 'º']);
    let rest = match text.strip_prefix('№') {
        Some(rest) => rest,
        None if short.eq_ignore_ascii_case("n") && marked => rest,
        None if SIGNS.contains(&short.to_lowercase().as_str()) => rest,
        None => return text,
    };
    let rest = rest.trim_start_matches(|c: char| ".:°º".contains(c) || c.is_whitespace());
    match rest.trim_start_matches(OPEN).starts_with(char::is_numeric) {
        true => rest,
        false => text,
    }
}

const OPEN: [char; 2] = ['(', '（'];
const CLOSE: [char; 2] = [')', '）'];

/// What stands behind the number of a table: "3", "No. 3", "(3)". None without one.
fn number(text: &str) -> Option<&str> {
    let text = text.trim_start_matches(|c: char| DOTS.contains(&c) || c.is_whitespace());
    let text = signed(text);
    let Some((inside, rest)) = text.strip_prefix(OPEN).and_then(|t| t.split_once(CLOSE)) else {
        return plain_number(text);
    };
    // "Table (2019)" says from which year it is.
    let year = inside.len() == 4 && inside.bytes().all(|b| b.is_ascii_digit());
    (!year && plain_number(inside)?.is_empty()).then_some(rest)
}

/// What stands behind a number: "3", "2-1", "S4", "ES-1", "A.2", "1a", "IV", "一", or a letter that a sign
/// follows as in "Table A:". None without one.
fn plain_number(text: &str) -> Option<&str> {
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

/// A rectangular table of words can have column names that are
/// indistinguishable from data. Preserve the whole first row as data.
/// A later passage can repeat it as an explicitly uncertain cue.
#[doc(hidden)]
pub fn possible_columns<I, R, T>(rows: I) -> Option<String>
where
    I: IntoIterator<Item = R>,
    R: IntoIterator<Item = T>,
    T: AsRef<str>,
{
    let mut rows = rows.into_iter();
    let mut labels = Vec::new();
    for value in rows.next()? {
        let name = value.as_ref().trim();
        if labels.len() == 8
            || !word_cell(name)
            || name.split_whitespace().count() > 4
            || labels
                .iter()
                .any(|other: &String| other.eq_ignore_ascii_case(name))
        {
            return None;
        }
        labels.push(name.to_owned());
    }
    if labels.len() < 2
        || labels
            .iter()
            .filter(|name| field_word(name))
            .take(2)
            .count()
            < 2
    {
        return None;
    }
    for _ in 0..2 {
        let mut count = 0;
        for value in rows.next()? {
            let word = value.as_ref().trim();
            if !word_cell(word) {
                return None;
            }
            // A label that recurs in the data is weak evidence. A
            // column of field names is more likely a form.
            let first = labels.get(count)?;
            if word.eq_ignore_ascii_case(first) || field_word(first) && field_word(word) {
                return None;
            }
            count += 1;
        }
        if count != labels.len() {
            return None;
        }
    }
    Some(format!("Row 1 (possible header) · {}", labels.join(" | ")))
}

/// Common field roles. Additional structural evidence distinguishes
/// potential column names from a series of unfilled form fields.
fn field_word(name: &str) -> bool {
    matches!(
        name.to_lowercase().as_str(),
        "name"
            | "first name"
            | "last name"
            | "surname"
            | "full name"
            | "person"
            | "member"
            | "address"
            | "home address"
            | "office"
            | "job"
            | "profession"
            | "position"
            | "group"
            | "role"
            | "team"
            | "organization"
            | "department"
            | "code"
            | "title"
            | "type"
            | "category"
            | "description"
            | "status"
            | "country"
            | "region"
            | "city"
            | "town"
            | "village"
            | "residence"
            | "workplace"
            | "location"
            | "district"
            | "province"
            | "language"
            | "contact"
            | "email"
            | "nom"
            | "prénom"
            | "adresse"
            | "ville"
            | "pays"
            | "nombre"
            | "apellido"
            | "ciudad"
            | "país"
            | "nome"
            | "cidade"
            | "ort"
            | "stadt"
            | "land"
            | "vorname"
            | "nachname"
            | "姓名"
            | "職稱"
            | "職業"
            | "名稱"
            | "名称"
            | "地區"
            | "地区"
            | "地址"
            | "城市"
            | "部門"
            | "部门"
            | "氏名"
            | "名前"
            | "住所"
            | "성명"
            | "이름"
            | "주소"
    )
}

/// A repeated marker or a two-cell numbered caption above actual
/// column names. Distinct boolean choices can be real alternatives.
#[doc(hidden)]
pub fn form_line<'a>(mut cells: impl Iterator<Item = &'a str>) -> bool {
    let (Some(first), Some(second)) = (cells.next(), cells.next()) else {
        return false;
    };
    let (first, second) = (first.trim(), second.trim());
    if matches!(first, "*" | "☐" | "□")
        || first.eq_ignore_ascii_case("false")
        || first.eq_ignore_ascii_case("true")
    {
        return first.eq_ignore_ascii_case(second)
            && cells.all(|cell| first.eq_ignore_ascii_case(cell.trim()));
    }
    let Some(number) = first.strip_suffix(['.', ')']) else {
        return false;
    };
    (1..=3).contains(&number.len())
        && number.bytes().all(|c| c.is_ascii_digit())
        && cells.next().is_none()
        && second
            .split_whitespace()
            .filter(|word| word.contains(char::is_alphabetic))
            .nth(1)
            .is_some()
}

/// A series of blank fields. Individual labels can stand for a title,
/// so only a set of several distinct ones in the same column counts.
#[doc(hidden)]
pub fn blank_fields<'a>(mut names: impl Iterator<Item = &'a str>) -> bool {
    let Some(first) = names.next() else {
        return false;
    };
    let mut personal = false;
    let mut distinct = false;
    for name in std::iter::once(first).chain(names) {
        let label = name.trim_end_matches([':', '：', ' ']);
        if label.len() > 72 || !field_word(label) {
            return false;
        }
        distinct |= !name.eq_ignore_ascii_case(first);
        personal |= label != name
            || matches!(
                label.to_lowercase().as_str(),
                "name"
                    | "first name"
                    | "last name"
                    | "surname"
                    | "full name"
                    | "address"
                    | "home address"
                    | "contact"
                    | "email"
                    | "nom"
                    | "prénom"
                    | "adresse"
                    | "nombre"
                    | "apellido"
                    | "nome"
                    | "vorname"
                    | "nachname"
                    | "姓名"
                    | "地址"
                    | "氏名"
                    | "名前"
                    | "住所"
                    | "성명"
                    | "이름"
                    | "주소"
            );
    }
    distinct && personal
}

fn word_cell(text: &str) -> bool {
    text.len() <= 72
        && text.contains(char::is_alphabetic)
        && text
            .chars()
            .all(|c| c.is_alphabetic() || " -'’".contains(c))
}

/// Independent evidence that an otherwise unlabeled row continues the
/// same series. Amounts and totals alone are not such evidence. Accept a
/// sequence of years or an explicitly numbered sequence such as Q1, Q2.
#[doc(hidden)]
pub fn series_step(first: &str, next: &str, steps: usize, forward: Option<bool>) -> Option<bool> {
    fn key(value: &str) -> Option<(&str, usize)> {
        let value = value.trim();
        if value.len() > 48 {
            return None;
        }
        let stem = value.trim_end_matches(|c: char| c.is_ascii_digit());
        let number = value[stem.len()..].parse().ok()?;
        let regular = match stem {
            "" => crate::Shown::of(value) == crate::Shown::Year,
            prefix => prefix.contains(char::is_alphabetic) && !prefix.contains(char::is_numeric),
        };
        regular.then_some((stem, number))
    }
    let (a, first) = key(first)?;
    let (b, next) = key(next)?;
    let up = next > first;
    (steps > 0 && a == b && first.abs_diff(next) == steps && forward.is_none_or(|way| up == way))
        .then_some(up)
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
    fn titles_are_known_in_many_languages() {
        for text in [
            "Tablica 1.: Brodovi",
            "Preglednica 2: Ladje",
            "Tabelul 3. Bărci",
            "ÇİZELGE 1. Tekneler",
            "Cədvəl 1. Qayıqlar",
            "1-jadval. Qayiqlar",
            "Jadval 2",
            "2-кесте. Қайықтар",
            "Табела 1. Бродови",
            "ΠΙΝΑΚΑΣ 1. Βάρκες",
            "Tabel 5.",
            "Tafla 1. Bátar",
            "Jadual 4: Bot",
            "טבלה 1: סירות",
            "तालिका 1: नाव",
            "ตารางที่ 1 เรือ",
            "ตาราง 2.1: เรือ",
        ] {
            assert_eq!(numbers(text), Some(Named::Table), "{text}");
            assert!(caption(text) || counted(word(&text[2..]).0), "{text}");
        }
        for text in [
            "**Slika 3** Luka",
            "Grafikon 1.: Brodovi",
            "Мал. 2. Човни",
            "Малюнок 1 – Човни",
            "ŞEKİL 1. Liman",
            "Şəkil 1. Liman",
            "2-rasm. Bandargoh",
            "ΕΙΚΟΝΑ 2: Λιμάνι",
            "Ryc. 4. Port",
            "شکل 1: بندر",
            "รูปที่ ๓ ท่าเรือ",
            "Picture 2: The harbour",
        ] {
            assert_eq!(numbers(text), Some(Named::Picture), "{text}");
        }
        assert_eq!(numbers("Übersicht 3: Boote"), Some(Named::Either));
        for text in [
            "Slika prikazuje 3 broda",
            "Tablica 3 prikazuje brodove.",
            "1. Slika grada",
            "3. Tablica brodova",
            "1. Графік прийому громадян",
            "Карта 2012 года",
        ] {
            assert_eq!(title(text), None, "{text}");
        }
    }

    #[test]
    fn a_sign_or_brackets_can_stand_at_the_number() {
        for text in [
            "Table No. 1: Boats",
            "Table no 1",
            "TABLA N° 1. Barcos",
            "Tabela nº 2 – Barcos",
            "Tabela n.º 2 – Barcos",
            "Tabella n. 3: Barche",
            "Таблица № 1. Лодки",
            "**Tabulka č. 4:** Lodě",
            "Tabela br. 5. Brodovi",
            "Tableau N° 3 : Bateaux",
            "Table N1: Boats",
            "جدول رقم (1) القوارب",
        ] {
            assert_eq!(numbers(text), Some(Named::Table), "{text}");
            assert!(caption(text), "{text}");
        }
        for text in [
            "Table (2): Boats",
            "Table (2-1) Boats",
            "Table (IV)",
            "表（3）船",
        ] {
            assert_eq!(numbers(text), Some(Named::Table), "{text}");
        }
        assert_eq!(title("Table No. 7 Boats").map(|t| t.1), Some("Boats"));
        for text in [
            "Figure no longer shows 3 boats",
            "Table No. seven",
            "Table (2019)",
            "Table (see 3)",
            "Table (1) shows boats.",
            "Table (1",
            "Map (of 3 boats)",
        ] {
            assert_eq!(title(text), None, "{text}");
        }
        assert_eq!(title(&format!("Table {}", "(".repeat(200_000))), None);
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
            "Table 2 (see the annex) has the boats of each month.",
            "**Table 2** (see the annex) has the boats of each month.",
            "표 2은 배의 수를 보여준다.",
            "표 2의 배",
            "表2列出了每个月的船数",
            "表 2 列出了每个月的船数",
            "جدول 2 يبين عدد القوارب في كل شهر.",
            "جدول 2 تعداد قایق‌ها را نشان می‌دهد.",
            "טבלה 2 מציגה את מספר הסירות.",
        ] {
            assert_eq!(title(text), None, "{text}");
        }
        // These are titles all the same.
        for text in [
            "Table 2 (continued) boats of each month",
            "Table 2 (thousands). Boats of each month.",
            "Table 2 (1,000 boats) Boats of each month.",
            "표 2 배의 수",
            "표 2. 배의 수.",
            "表2船的数量",
            "جدول 2 عدد القوارب في كل شهر",
            "جدول 2: عدد القوارب في كل شهر.",
            "טבלה 2. מספר הסירות.",
        ] {
            assert_eq!(numbers(text), Some(Named::Table), "{text}");
        }
    }
}
