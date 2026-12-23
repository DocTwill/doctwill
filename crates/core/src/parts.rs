//! How the parts of a text are named and numbered, in many languages: "Chapter 4", "Annex II",
//! "5. cikk", "Приложение № 3", "第三章".
use std::{collections::HashSet, sync::LazyLock};

/// The name and the number of a part, at the start of a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part<'a> {
    pub name: &'a str,
    /// Empty for an annex that has none.
    pub number: &'a str,
    /// The words behind them.
    pub title: &'a str,
}

// All words stand here in small letters, those of one language in a line.

/// Names of the parts of laws, contracts and reports.
const PARTS: &str = "
    annex appendix article attachment chapter clause part schedule section subpart subsection title
    abschnitt anhang anlage artikel kapitel paragraph teil titel unterabschnitt
    annexe appendice chapitre partie titre
    anexo apéndice articulo artículo capitulo capítulo cláusula parte seccion sección subsección titulo título
    apêndice artigo secção seção subsecção
    allegato articolo capitolo capo sezione titolo
    capítol secció títol
    aanhangsel afdeling bijlage deel hoofdstuk paragraaf
    avsnitt bilaga
    afsnit artikkel bilag kapittel underafdeling vedlegg
    grein kafli viðauki
    artikla liite luku osa osasto
    jagu jaotis peatükk
    daļa iedaļa nodaļa pants pielikums sadaļa
    dalis priedas skirsnis skyrius straipsnis
    aneks artykuł część dział rozdział załącznik
    článek část díl hlava kapitola oddíl příloha
    článok časť oddiel príloha
    člen oddelek poglavje priloga
    član članak glava odeljak odjeljak poglavlje prilog
    anexa anexă articolul capitolul secțiunea secţiunea titlul
    cikk cím fejezet függelék melléklet rész szakasz
    anness artikolu kapitolu taqsima titolu
    airteagal caibidil cuid iarscríbhinn
    kreu neni shtojca
    artikulua eranskina kapitulua
    глава приложение раздел статья часть
    дял член
    додаток розділ стаття частина
    артыкул дадатак раздзел частка
    део одељак поглавље прилог члан
    бап бөлім қосымша тарау
    άρθρο αρθρο ενότητα ενοτητα κεφάλαιο κεφαλαιο μέρος μεροσ παράρτημα παραρτημα τίτλος τιτλοσ τμήμα τμημα
    bölüm kısım madde
    bölmə əlavə fəsil maddə
    ilova modda
    bagian lampiran pasal
    chương điều mục
    الباب الفصل القسم المادة الملحق مادة ملحق
    پیوست فصل ماده
    נספח סעיף פרק
    अध्याय अनुच्छेद धारा परिशिष्ट भाग
    ภาคผนวก มาตรา ส่วนที่ หมวด
    დანართი თავი მუხლი
    գլուխ հավելված հոդված
";
/// Names of parts that name other things as well.
const OTHERS: &str = "
    book division exhibit lesson module phase step unit volume
    buch lektion modul
    leçon livre unité
    lección libro módulo unidad
    lição livro unidade
    lezione modulo unità
    boek les
    avdelning del ek bab
";
/// Short forms, with a full stop behind them.
const SHORT: &str = "art cap chap kap sec sect čl гл ст чл";
/// Names that can follow their number, in languages that write them so: "5. cikk".
const COUNTED: &str = "
    abschnitt anhang anlage kapitel teil unterabschnitt
    afsnit
    artikla liite luku osa osasto
    jagu jaotis peatükk
    daļa iedaļa nodaļa pants pielikums sadaļa
    dalis priedas skirsnis skyrius straipsnis
    člen oddelek poglavje priloga
    cikk cím fejezet függelék melléklet rész szakasz
    artikulua eranskina kapitulua
    бап бөлім қосымша тарау
    bölüm kısım
    ilova modda
";
/// Those of which a text can have a single one, so that it needs no number.
const ANNEXES: &str = "
    ANNEX ANNEXES APPENDICES APPENDIX ANHANG ANLAGE ANNEXE ANEXO ANEXOS ALLEGATO ALLEGATI BIJLAGE BILAGA BILAG
    VEDLEGG VIÐAUKI LIITE PIELIKUMS PRIEDAS ZAŁĄCZNIK PŘÍLOHA PRÍLOHA PRILOGA PRILOG ANEXA ANEXĂ MELLÉKLET ANNESS
    IARSCRÍBHINN SHTOJCA ERANSKINA ПРИЛОЖЕНИЕ ДОДАТОК ДАДАТАК ПРИЛОГ ΠΑΡΑΡΤΗΜΑ LAMPIRAN
    附件 附录 附錄 別紙 付録 부록 별첨
";
/// Signs and short words between a name and its number.
const SIGNS: [&str; 9] = ["nr", "no", "n", "n°", "nº", "č", "br", "št", "бр"];
/// Numbers that are written as words.
const WORDS: &str = "
    one two three four five six seven eight nine ten
    premier première unique único única unico
    primero primera segundo segunda tercero tercera cuarto cuarta quinto quinta sexto sexta
    primeiro primeira terceiro terceira quarto quarta primo prima secondo seconda terzo terza
";
/// What a number has at its end: "1er", "Article 5 bis".
const ENDINGS: [&str; 10] = [
    "er",
    "re",
    "ère",
    "º",
    "ª",
    "°",
    "bis",
    "ter",
    "quater",
    "quinquies",
];
/// Chinese and Japanese units of a text, "第三章".
const UNITS: &str = "章节節条條编編篇卷讲講课課部款项項";
const ANNEXED: [&str; 8] = [
    "附件", "附录", "附錄", "別紙", "別添", "付録", "부록", "별지",
];
const OPENING: [char; 9] = ['(', '[', '<', '"', '“', '„', '«', '‘', '\''];
/// Signs between a number and the words behind it.
const CLOSING: [char; 17] = [
    ' ', '\u{a0}', '.', ':', ')', ']', '>', '-', '–', '—', '"', '”', '“', '»', '’', '\'', '΄',
];

static LISTS: LazyLock<[HashSet<&str>; 6]> = LazyLock::new(|| {
    [PARTS, OTHERS, SHORT, COUNTED, ANNEXES, WORDS].map(|list| list.split_whitespace().collect())
});

/// Whether a word names a part of a text, as "Chapter" does.
pub fn names(word: &str) -> bool {
    let word = small(word);
    LISTS[..2].iter().any(|list| list.contains(word.as_str()))
}

/// Whether a name can name something else as well: "Unit 19" is an address, "Volume 4" a journal.
pub fn vague(name: &str) -> bool {
    let name = small(name);
    LISTS[1].contains(name.as_str()) && !LISTS[0].contains(name.as_str())
}

/// Whether a letter is a small one. Those of Georgian are all of one kind, which Unicode counts as small.
pub fn small_letter(c: char) -> bool {
    c.is_lowercase() && !('\u{10d0}'..='\u{10ff}').contains(&c)
}

/// The part of a text that a line begins with. None for words that refer to one: "Article 5(2)".
pub fn part(text: &str) -> Option<Part<'_>> {
    let text = text.trim().trim_start_matches(OPENING);
    let bare = text.trim_end_matches(CLOSING);
    if LISTS[4].contains(bare) {
        let (name, rest) = text.split_at(bare.len());
        return Some(Part {
            name,
            number: &rest[..0],
            title: &rest[rest.len()..],
        });
    }
    asian(text)
        .or_else(|| named(text))
        .or_else(|| counted(text))
}

/// A word in small letters.
fn small(word: &str) -> String {
    // The capital of the Turkish i leaves a dot of its own, and the last sigma of a word has its own form.
    let word = word.to_lowercase();
    word.replace('\u{307}', "").replace('ς', "σ")
}

/// The letters at the start of a text, and the rest.
fn word(text: &str) -> (&str, &str) {
    let end = text.find(|c: char| !c.is_alphabetic() && !is_mark(c));
    text.split_at(end.unwrap_or(text.len()))
}

/// Whether a sign belongs to the letter before it, as in Hindi and Thai.
fn is_mark(c: char) -> bool {
    matches!(c, '\u{93c}' | '\u{94d}' | '\u{e47}'..='\u{e4e}' | '\u{300}'..='\u{36f}')
}

/// "Chapter 4: The harbour", "Annex II", "Приложение № 3", "§ 5".
fn named(text: &str) -> Option<Part<'_>> {
    let (name, rest) = match text.strip_prefix('§') {
        Some(rest) => text.split_at(text.len() - rest.trim_start_matches('§').len()),
        None => word(text),
    };
    let short = || rest.starts_with('.') && LISTS[2].contains(small(name).as_str());
    // "section 6" refers to a part.
    if name.is_empty()
        || name.starts_with(small_letter)
        || !(name.starts_with('§') || names(name) || short())
    {
        return None;
    }
    let mut rest = rest.trim_start_matches([' ', '\u{a0}', '.', ':', '-', '–', '—', '№']);
    let (sign, behind) = word(rest);
    if SIGNS.contains(&small(sign).as_str()) {
        let behind = behind.trim_start_matches(['.', '°', ' ', '\u{a0}']);
        rest = if numeral(behind).is_some() {
            behind
        } else {
            rest
        };
    }
    let (number, title) = numeral(rest)?;
    // "Art. 1407" is a thing that a shop sells, but "SEC. 1201" is no such thing.
    let long = number.len() > 3 && number.bytes().all(|b| b.is_ascii_digit());
    (!long || small(name) != "art").then_some(Part {
        name,
        number,
        title,
    })
}

/// "5. cikk", "I DAĻA", "1-modda", "5 §".
fn counted(text: &str) -> Option<Part<'_>> {
    let end = text.find(|c: char| !c.is_ascii_alphanumeric())?;
    let (number, rest) = text.split_at(end);
    let digits = number.bytes().take_while(u8::is_ascii_digit).count();
    let small_letter = |rest: &str| rest.len() < 2 && rest.bytes().all(|b| b.is_ascii_lowercase());
    if !((1..=3).contains(&digits) && small_letter(&number[digits..]) || roman(number)) {
        return None;
    }
    let rest = rest.trim_start_matches(['.', ')', '-', '–', ' ', '\u{a0}']);
    // "3 a §"
    let mut signs = rest.chars();
    let letter = signs.next().is_some_and(|c| c.is_ascii_lowercase()) && signs.next() == Some(' ');
    let rest = if letter { &rest[2..] } else { rest };
    let (name, title) = match rest.strip_prefix('§') {
        Some(_) => rest.split_at('§'.len_utf8()),
        None => word(rest),
    };
    let known = name == "§" || LISTS[3].contains(small(name).as_str());
    let ends = title.is_empty() || title.starts_with(CLOSING);
    (known && ends).then(|| Part {
        name,
        number,
        title: title.trim_matches(CLOSING),
    })
}

/// "第三章 总则", "附件1", "제3조".
fn asian(text: &str) -> Option<Part<'_>> {
    let digit = |c: char| c.is_numeric() || "一二三四五六七八九十百千〇零兩两".contains(c);
    let split = |text: &'_ str| -> usize { text.find(|c| !digit(c)).unwrap_or(text.len()) };
    if let Some(rest) = text.strip_prefix(['第', '제']) {
        let rest = rest.trim_start();
        let (number, rest) = rest.split_at(split(rest));
        let rest = rest.trim_start();
        let unit = rest.chars().next().filter(|c| UNITS.contains(*c))?;
        let (name, title) = rest.split_at(unit.len_utf8());
        let title = title
            .strip_prefix('分')
            .filter(|_| unit == '部')
            .unwrap_or(title);
        let title = title.trim_matches(|c| CLOSING.contains(&c) || "：、\u{3000}".contains(c));
        return (!number.is_empty()).then_some(Part {
            name,
            number,
            title,
        });
    }
    let (name, rest) = ANNEXED.iter().find_map(|name| {
        let rest = text.strip_prefix(name)?;
        Some((&text[..name.len()], rest))
    })?;
    let rest = rest.trim_start().trim_start_matches('第');
    let (mut number, mut rest) = rest.split_at(split(rest));
    if number.is_empty() {
        let letter = rest.bytes().take_while(u8::is_ascii_uppercase).count();
        (number, rest) = rest.split_at(if letter == 1 { 1 } else { 0 });
    }
    let title = rest.trim_start_matches(['号', '號', '호']);
    let title = title.trim_matches(|c| CLOSING.contains(&c) || "：、\u{3000}".contains(c));
    (!number.is_empty()).then_some(Part {
        name,
        number,
        title,
    })
}

/// The number that a text begins with, "5", "5.1", "24a", "1er", "IV", "A" or "premier", and the words
/// behind it.
fn numeral(text: &str) -> Option<(&str, &str)> {
    let text = text.trim_start_matches(OPENING);
    let digits = |text: &str| text.bytes().take_while(u8::is_ascii_digit).count();
    let mut end = digits(text);
    if end > 0 {
        // Four digits can count the articles of a code of law, or name a year.
        if end > 4 || end == 4 && (text.starts_with("19") || text.starts_with("20")) {
            return None;
        }
        for _ in 0..2 {
            let Some(rest) = text[end..].strip_prefix(['.', '-', '–']) else {
                break;
            };
            match digits(rest) {
                n @ 1..=3 => end = text.len() - rest.len() + n,
                _ => break,
            }
        }
        // "24a", "1er", "9.o"
        let tail = text[end..].strip_prefix('.').unwrap_or(&text[end..]);
        let (letters, _) = word(tail);
        let letters = if tail.starts_with('°') {
            "°"
        } else {
            letters
        };
        let one = letters.chars().count() == 1 && !letters.starts_with(char::is_uppercase);
        if one || ENDINGS.contains(&letters) {
            end = text.len() - tail.len() + letters.len();
        }
    } else {
        let (letters, rest) = word(text);
        let mut signs = letters.chars();
        let single = signs.next().is_some_and(|c| !c.is_lowercase()) && signs.next().is_none();
        let known = || {
            let bare = letters.trim_end_matches(|c: char| c.is_ascii_lowercase());
            roman(bare) && letters.len() - bare.len() < 2
                || LISTS[5].contains(small(letters).as_str())
        };
        end = match single || known() {
            true => letters.len(),
            // The digits of other scripts
            false if letters.is_empty() => {
                rest.find(|c: char| !c.is_numeric()).unwrap_or(rest.len())
            }
            false => 0,
        };
    }
    let (number, rest) = text.split_at(end);
    let ends = rest.is_empty() || rest.starts_with(CLOSING);
    let mut title = rest.trim_matches(CLOSING);
    // "Article 5 bis", "Artikel 5 a"
    let (ending, behind) = word(title);
    let letter = ending.len() == 1 && ending.bytes().all(|b| b.is_ascii_lowercase());
    if ENDINGS.contains(&ending) || letter && behind.is_empty() {
        title = behind.trim_matches(CLOSING);
    }
    (!number.is_empty() && ends).then_some((number, title))
}

/// Whether a word is a Roman number below 400, in capitals.
fn roman(word: &str) -> bool {
    let mut rest = word;
    for (one, five, ten) in [('C', 'D', 'M'), ('X', 'L', 'C'), ('I', 'V', 'X')] {
        let less = rest
            .strip_prefix(one)
            .and_then(|rest| rest.strip_prefix([five, ten]));
        rest = less.unwrap_or_else(|| {
            let mut more = rest.strip_prefix(five).unwrap_or(rest);
            for _ in 0..3 {
                more = more.strip_prefix(one).unwrap_or(more);
            }
            more
        });
    }
    !word.is_empty() && rest.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_and_the_number_of_a_part_are_told_from_other_words() {
        let parts = [
            ("Chapter 4: The harbour", "Chapter", "4", "The harbour"),
            ("ARTICLE IV", "ARTICLE", "IV", ""),
            ("Annex A", "Annex", "A", ""),
            ("Article 5 bis", "Article", "5", ""),
            ("„Artikel 24a", "Artikel", "24a", ""),
            ("«Άρθρο 24δ»", "Άρθρο", "24δ", ""),
            ("Article premier", "Article", "premier", ""),
            ("Artigo 9.o", "Artigo", "9.o", ""),
            ("Článek 3.", "Článek", "3", ""),
            ("Приложение № 3", "Приложение", "3", ""),
            ("Anexo N° 2 - Formulario", "Anexo", "2", "Formulario"),
            ("EK-1", "EK", "1", ""),
            ("Art. 12", "Art", "12", ""),
            ("Artículo 1412", "Artículo", "1412", ""),
            ("§ 5", "§", "5", ""),
            ("§ 12a Geltungsbereich", "§", "12a", "Geltungsbereich"),
            ("5. cikk", "cikk", "5", ""),
            ("1 straipsnis", "straipsnis", "1", ""),
            ("I SADAĻA", "SADAĻA", "I", ""),
            ("2. NODAĻA", "NODAĻA", "2", ""),
            ("1-modda", "modda", "1", ""),
            ("3 a §", "§", "3", ""),
            ("第三章 总则", "章", "三", "总则"),
            ("第12条", "条", "12", ""),
            ("第二部分", "部", "二", ""),
            ("附件1", "附件", "1", ""),
            ("附录A", "附录", "A", ""),
            ("المادة (5)", "المادة", "5", ""),
            ("अध्याय 3", "अध्याय", "3", ""),
            ("მუხლი 5", "მუხლი", "5", ""),
            ("ANNEX", "ANNEX", "", ""),
            ("PŘÍLOHA", "PŘÍLOHA", "", ""),
        ];
        for (text, name, number, title) in parts {
            let part = part(text).map(|part| (part.name, part.number, part.title));
            assert_eq!(part, Some((name, number, title)), "{text}");
        }
        let words = [
            "Article 5(2) of the Treaty",
            "Article 5, paragraph 2",
            "section 6",
            "art. 5",
            "Section CIVIL",
            "Part time",
            "Chapter and verse",
            "Annex",
            "3 parts",
            "5 chapters",
            "Schedule 2024",
            "Art. 1407",
            "1. Taulukko",
            "Artists 5",
            "Table 3",
            "第三",
            "",
            "§",
        ];
        for text in words {
            assert_eq!(part(text), None, "{text}");
        }
        assert!(names("Chapter") && names("KAPITEL") && !names("Table"));
        assert!(vague("Unit") && !vague("Article"));
    }
}
