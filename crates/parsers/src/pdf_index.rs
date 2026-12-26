//! The index of a book that looks like a table: its pages stand in a field of their own, or its words
//! stand far apart. The entries keep an order, and some of them have several pages. No table has both.

/// Entries that make an index, and fewer of them on a page that has the name of one.
const ENTRIES: usize = 12;
const LEAST: usize = 5;
/// One entry in so many has several pages, and two at least.
const SEVERAL: usize = 20;
/// One entry in so many can stand before the one above it, or have other numbers than pages.
const FALLS: usize = 8;
/// So many entries for one with several pages where the words of an entry stand in more than one field.
const TYPED: usize = 5;
/// Numbers of pages that are read in one field.
const PAGES: usize = 64;

/// The first page of "14–16", "62n" or "17f.".
fn page(word: &str) -> Option<u32> {
    let word = word.trim_end_matches('.').trim_end_matches(['n', 'f']);
    let digits =
        |part: &str| (1..=4).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit());
    let (first, last) = word.split_once(['-', '–']).unwrap_or((word, "1"));
    (digits(first) && digits(last)).then(|| first.parse().ok())?
}

/// The numbers of pages that a text ends with, and where they begin. A comma and a blank stand between
/// two of them, which no amount has: "99,9".
fn pages(text: &str) -> (usize, Vec<u32>) {
    let sign = |c: char| c == '*' || c.is_whitespace();
    let (mut at, mut found) = (text.len(), Vec::new());
    while found.len() < PAGES {
        let before = &text[..at];
        let rest = before.trim_end_matches(sign);
        let list = rest.trim_end_matches([',', ';']);
        if !found.is_empty() && (list.len() == rest.len() || rest.len() == before.len()) {
            break;
        }
        let rest = list.trim_end_matches(sign);
        let from = rest.char_indices().rfind(|(_, c)| sign(*c));
        let from = from.map_or(0, |(i, c)| i + c.len_utf8());
        let Some(page) = page(&rest[from..]) else {
            break;
        };
        found.push(page);
        at = from;
    }
    found.reverse();
    (at, found)
}

/// Whether a field has nothing but the numbers of pages.
fn bare(text: &str) -> bool {
    let (at, found) = pages(text);
    let sign = |c: char| c == '*' || c.is_whitespace();
    !found.is_empty() && text[..at].trim_matches(sign).is_empty()
}

/// Whether a list goes on in the next field.
fn open(text: &str) -> bool {
    let end = |c: char| c == '*' || c.is_whitespace();
    text.trim_end_matches(end).ends_with([',', ';'])
}

/// What a row of an index is.
#[derive(Debug, PartialEq)]
pub(super) enum Kind {
    /// So many fields are the words of an entry, and these are its pages. `apart` tells whether they
    /// stand in fields of their own.
    Entry {
        words: usize,
        apart: bool,
        pages: Vec<u32>,
    },
    /// More pages of the entry above.
    More,
    Other,
}

pub(super) fn kind(row: &[&str]) -> Kind {
    let list = |fields: &[&str]| fields.iter().rev().skip(1).all(|text| open(text));
    let words = match row.iter().rposition(|text| !bare(text)) {
        Some(at) => at + 1,
        None if list(row) => return Kind::More,
        // "18 | 44" is the page of a chapter.
        None => 1,
    };
    let (own, behind) = row.split_at(words);
    let last = own[words - 1];
    // Several fields with a number each are the values of a table, and so is a figure behind the words.
    let word = |text: &&str| text.contains(char::is_alphabetic);
    if !list(behind) || !own[1..].iter().all(word) {
        return Kind::Other;
    }
    let mut found: Vec<u32> = behind.iter().flat_map(|text| pages(text).1).collect();
    // "10:16, 33" are words if the pages stand in a field of their own.
    if found.is_empty() || open(last) {
        let mut more = pages(last).1;
        more.append(&mut found);
        found = more;
    }
    if found.is_empty() {
        return Kind::Other;
    }
    Kind::Entry {
        words,
        apart: words < row.len() && !open(last),
        pages: found,
    }
}

/// The place of an entry in the order of an index: by letters, or by the chapter and verse of a book.
#[derive(PartialEq, PartialOrd)]
enum Key {
    Numbers([u32; 3]),
    Letters([char; 4]),
}

fn key(text: &str) -> Option<Key> {
    let text = text.trim_start_matches(|c: char| !c.is_alphanumeric());
    if text.starts_with(|c: char| c.is_ascii_digit()) {
        let mut out = [0; 3];
        let parts = text.split(|c: char| !c.is_ascii_digit());
        out.iter_mut()
            .zip(parts)
            .for_each(|(to, part)| *to = part.parse().unwrap_or(0));
        return Some(Key::Numbers(out));
    }
    let mut out = ['\0'; 4];
    let mut letters = text.chars().filter(|c| c.is_alphabetic()).peekable();
    letters.peek()?;
    let small = letters.map(|c| c.to_lowercase().next().unwrap_or(c));
    out.iter_mut().zip(small).for_each(|(to, c)| *to = c);
    Some(Key::Letters(out))
}

/// Whether rows are the entries of an index: by themselves, or only on a page that has the name of one.
/// `holds` tells whether a number can be that of a page.
pub(super) fn shown(rows: &[Vec<&str>], holds: impl Fn(u32) -> bool) -> Option<bool> {
    let (mut entries, mut others, mut several, mut odd) = (0, 0, 0, 0);
    // Entries with words in more than one field.
    let mut wide = 0;
    let (mut rises, mut falls) = (0, 0);
    let mut last: Option<Key> = None;
    for row in rows {
        let pages = match kind(row) {
            Kind::Entry { pages, words, .. } => {
                wide += usize::from(words > 1);
                pages
            }
            Kind::More => continue,
            // The name of a part, below which the order begins anew.
            Kind::Other => {
                others += 1;
                last = None;
                continue;
            }
        };
        entries += 1;
        several += usize::from(pages.len() > 1);
        let rising = pages.windows(2).all(|pair| pair[0] <= pair[1]);
        odd += usize::from(!rising || !pages.last().is_some_and(|&page| holds(page)));
        let own = key(row[0]);
        if let (Some(a), Some(b)) = (&last, &own)
            && std::mem::discriminant(a) == std::mem::discriminant(b)
        {
            rises += usize::from(a < b);
            falls += usize::from(b < a);
        }
        last = own;
    }
    let shown = entries >= LEAST
        && others <= entries
        // A table has a text in two columns as well. The words of a typed index stand far apart.
        && (wide * FALLS <= entries || several * TYPED >= entries)
        && odd * FALLS <= entries
        && rises >= LEAST
        && falls * FALLS <= rises + falls;
    shown.then_some(entries >= ENTRIES && several > 1 && several * SEVERAL >= entries)
}

/// The first half of an entry has no page. A short word in lower
/// case at its end and a continuation in lower case on the next
/// line distinguish it from a section name above separate entries.
pub(super) fn wrapped(title: &str, next: &str) -> bool {
    let word = title.split_whitespace().next_back().unwrap_or_default();
    next.starts_with(char::is_lowercase)
        && title.split_whitespace().nth(2).is_some()
        && word.chars().count() <= 3
        && word.chars().all(char::is_lowercase)
}

/// The lines of an index that the first view shows as a table, a field for each column. The pages of a
/// typed one stand right behind the words, and so in any column: a blank is before them.
pub(super) fn lines(table: &[Vec<String>]) -> Vec<String> {
    let mut columns: Vec<usize> = Vec::new();
    let mut rows: Vec<(Vec<&str>, Kind)> = Vec::with_capacity(table.len());
    for row in table {
        let full = |(_, text): &(usize, &String)| !text.is_empty();
        let fields = row.iter().enumerate().filter(full);
        let (at, texts): (Vec<usize>, Vec<&str>) = fields.map(|(i, t)| (i, t.as_str())).unzip();
        if texts.is_empty() {
            continue;
        }
        let kind = kind(&texts);
        if let Kind::Entry {
            words, apart: true, ..
        } = kind
        {
            columns.push(at[words]);
        }
        rows.push((texts, kind));
    }
    columns.sort_unstable();
    let runs = columns.chunk_by(|a, b| a == b).map(<[usize]>::len);
    let gap = match runs.max().is_some_and(|most| most * 4 >= columns.len() * 3) {
        true => "\t",
        false => " ",
    };
    let mut out: Vec<String> = Vec::with_capacity(rows.len());
    let mut previous = false;
    for (row, kind) in rows {
        let unnumbered = row.len() == 1 && matches!(kind, Kind::Other);
        match (kind, out.last_mut()) {
            (
                Kind::Entry {
                    words, apart: true, ..
                },
                _,
            ) => {
                let line = [row[..words].join(" "), row[words..].join(" ")].join(gap);
                if previous && let Some(last) = out.last_mut().filter(|s| wrapped(s, &line)) {
                    last.push(' ');
                    last.push_str(&line);
                } else {
                    out.push(line);
                }
            }
            (Kind::More, Some(last)) => {
                last.push(' ');
                last.push_str(&row.join(" "));
            }
            _ => out.push(row.join(" ")),
        }
        previous = unnumbered;
    }
    out
}

/// Whether a line names an index.
pub(super) fn name(line: &str) -> bool {
    let key = super::clean_key(line);
    let names = [
        "index",
        "subjectindex",
        "generalindex",
        "authorindex",
        "nameindex",
        "indexofnames",
        "register",
        "sachregister",
        "namenregister",
        "namensregister",
        "personenregister",
        "ortsregister",
        "stichwortregister",
        "sachverzeichnis",
        "stichwortverzeichnis",
        "indexalphabétique",
        "indexgénéral",
        "indexdesnoms",
        "índicealfabético",
        "índiceanalítico",
        "índiceonomástico",
        "índiceremissivo",
        "indicealfabetico",
        "indiceanalitico",
        "indicedeinomi",
        "trefwoordenregister",
        "zakenregister",
        "personregister",
        "sakregister",
        "stikordsregister",
        "stikkordregister",
        "hakemisto",
        "indeks",
        "skorowidz",
        "rejstřík",
        "tárgymutató",
        "névmutató",
        "указатель",
        "предметныйуказатель",
        "именнойуказатель",
        "алфавитныйуказатель",
        "показчик",
        "ευρετήριο",
        "dizin",
        "索引",
        "색인",
        "찾아보기",
    ];
    names.contains(&key.as_str()) || line.len() < 80 && key.starts_with("indexof")
}

#[cfg(test)]
mod tests {
    use super::{Kind, kind, lines, shown};

    fn rows<'a>(texts: &[&'a str]) -> Vec<Vec<&'a str>> {
        texts
            .iter()
            .map(|text| text.split(" | ").collect())
            .collect()
    }

    #[test]
    fn the_pages_of_an_entry_stand_at_the_end_of_its_row() {
        let kind = |row: &str| kind(&row.split(" | ").collect::<Vec<_>>());
        for (row, words, apart, pages) in [
            ("10:16, 33 | 10", 1, true, vec![10]),
            ("18 | 44", 1, true, vec![44]),
            ("Baker, John | 12–14, 31n", 1, true, vec![12, 31]),
            (
                "fransk 155, 187, | 245, | 323",
                1,
                false,
                vec![155, 187, 245, 323],
            ),
            ("Bygholm | Len 78, | 84", 2, false, vec![78, 84]),
            ("Merl øse | Herred | 70", 2, true, vec![70]),
            ("dams, 14, 31", 1, false, vec![14, 31]),
            ("**Mill** | 6, **9**, 27", 1, true, vec![6, 9, 27]),
        ] {
            let want = Kind::Entry {
                words,
                apart,
                pages,
            };
            assert_eq!(kind(row), want, "{row}");
        }
        for row in ["35, 45", "150, 153, | 177n, 276, | 277"] {
            assert_eq!(kind(row), Kind::More, "{row}");
        }
        // The values of a table are no pages.
        for row in [
            "Genesis",
            "Weight | 3.5 kg",
            "In the year | 12,500",
            "a | b",
            "7 | 1 | 2",
            "Malta | 99,9",
        ] {
            assert_eq!(kind(row), Kind::Other, "{row}");
        }
    }

    const PLACES: [&str; 16] = [
        "Genesis",
        "1:1 | 29",
        "1:2-5 | 30",
        "3:5 | 20, 31",
        "18 | 44",
        "18:3 | 9",
        "Exodus",
        "3:6 | 57",
        "12:12 | 26",
        "19:5 | 20",
        "20:3 | 15",
        "20:19 | 6, 8",
        "34:9 | 9",
        "34:23 | 10",
        "Joshua",
        "3:11, 13 | 10",
    ];

    #[test]
    fn an_index_keeps_its_order_and_has_several_pages_for_some_entries() {
        let holds = |page: u32| page < 60;
        assert_eq!(shown(&rows(&PLACES), holds), Some(true));
        assert_eq!(shown(&rows(&PLACES), |page| page < 20), None);
        // Without entries of several pages only the name of the page tells.
        let single: Vec<&str> = PLACES
            .iter()
            .filter(|row| !row.contains("20, 31"))
            .copied()
            .collect();
        assert_eq!(shown(&rows(&single), holds), Some(false));
        // A table has more columns than the words and their pages, or figures among them.
        for more in ["wood", "41 116 22"] {
            let table: Vec<String> = (PLACES.iter())
                .map(|row| row.replace(" | ", &format!(" | {more} | ")))
                .collect();
            let table: Vec<&str> = table.iter().map(String::as_str).collect();
            assert_eq!(shown(&rows(&table), holds), None, "{more}");
        }
        // Prices are in no order of their goods.
        let prices = [
            "Mill | 3, 5",
            "Bread | 4",
            "Oven | 9",
            "Flour | 7, 8",
            "Wheel | 2",
            "Barn | 1",
            "Gate | 5",
            "Door | 6",
            "Roof | 8",
            "Window | 9",
            "Axe | 1",
            "Hammer | 3",
            "Nail | 2",
        ];
        assert_eq!(shown(&rows(&prices), holds), None);
    }

    #[test]
    fn its_entries_are_lines() {
        let table = |rows: &[&str]| -> Vec<Vec<String>> {
            let row = |row: &&str| row.split('|').map(|text| text.trim().to_owned()).collect();
            rows.iter().map(row).collect()
        };
        let own = [
            "Bysted | 12",
            "Dams | 13, 14,",
            "35, 45 | ",
            "E | ",
            "Eskebjerg | 7",
        ];
        let want = ["Bysted\t12", "Dams\t13, 14, 35, 45", "E", "Eskebjerg\t7"];
        assert_eq!(lines(&table(&own)), want);
        // A typewriter has set the words so far apart that they look like fields.
        let typed = [
            "Bygholm | Len 78, | 84",
            "Bysted | 12 | ",
            "Nibe | Herred | 12",
            "Oven | 9 | ",
        ];
        let want = [
            "Bygholm Len 78, 84",
            "Bysted 12",
            "Nibe Herred 12",
            "Oven 9",
        ];
        assert_eq!(lines(&table(&typed)), want);
    }
}
