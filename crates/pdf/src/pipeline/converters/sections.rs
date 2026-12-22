//! The number before the title of a section: "2.", "3", "2.1", "2.1.", "II." or "A.1".
//!
//! A line that begins with a digit is often a value ("4.2 days"), and a full stop inside a line
//! often ends a sentence. Neither is so for the number of a section, so a heading is judged by the
//! words behind its number.
use super::{baseline_distance, lists};
use crate::layout::TextSpan;
use crate::pipeline::OrderedTextSpan;
use std::collections::HashSet;

/// The full stops of the scripts that have one of their own.
const STOPS: [char; 9] = ['.', '。', '．', '｡', '।', '॥', '۔', '።', '។'];
/// What else no title ends with.
const PAUSES: [char; 9] = [',', ';', '，', '；', '、', '،', '؛', '–', '—'];
const COLONS: [char; 2] = [':', '：'];
/// The units that Chinese and Japanese count with, and what goes on with one: "7 月" is July, "3 年間"
/// are three years, but "2 分析" is the title of an analysis.
const UNITS: &str = "年月日時时分秒週周人名回件個个円元歳岁階層层度点枚冊本台組组題题";
const SPANS: &str = "間间前後后以目末初頃中号年";

/// A larger number without a full stop is that of a house or counts what is named behind it:
/// "100 Domain Drive". Hardly a document has as many chapters.
const CHAPTERS: usize = 99;

/// The number at the start of a line, and what stands behind it.
struct Number<'a> {
    /// How many numbers it has: "2.1.3" has three.
    parts: usize,
    /// Whether a full stop closes it, as in "2." and "II.-".
    closed: bool,
    title: &'a str,
}

fn number(text: &str) -> Option<Number<'_>> {
    let digits = |text: &str| text.bytes().take_while(u8::is_ascii_digit).count();
    let first = text.chars().next()?;
    let mut at = match first {
        '0'..='9' => digits(text),
        'I' | 'V' | 'X' => text.bytes().take_while(|b| b"IVX".contains(b)).count(),
        'A'..='Z' => 1,
        _ => return None,
    };
    if at > 5 || first.is_ascii_digit() && at > 3 {
        return None;
    }
    // "0.7" and "000" are values.
    if first == '0' && (at == 3 || text[at..].starts_with('.') && digits(&text[at + 1..]) > 0) {
        return None;
    }
    let mut parts = 1;
    while let Some(rest) = text[at..].strip_prefix('.') {
        let n = digits(rest);
        if !(1..=3).contains(&n) {
            break;
        }
        at += 1 + n;
        parts += 1;
    }
    let rest = &text[at..];
    let behind = rest.strip_prefix(['.', '．', '、']);
    // "I", "IV" and "A" alone are words, or the initial of a name.
    let roman = first.is_ascii_digit() || behind.is_some() && b"IVX".contains(&(first as u8));
    if parts == 1 && !roman {
        return None;
    }
    let after = behind.unwrap_or(rest);
    let dashed = behind.and_then(|text| text.strip_prefix(['-', '–', '—']));
    // Chinese, Japanese and Korean titles need no space behind the full stop. Without one, "12月"
    // is a month and "3年" are three years.
    let joined = behind.is_some() && after.starts_with(|c: char| c >= '\u{2e80}');
    let apart = after.is_empty() || after.starts_with(char::is_whitespace);
    (apart || joined || dashed.is_some()).then(|| Number {
        parts,
        closed: behind.is_some(),
        title: dashed.unwrap_or(after).trim_start(),
    })
}

/// Whether a text is set in capitals.
fn capitals(text: &str) -> bool {
    !text.contains(char::is_lowercase) && text.chars().filter(|c| c.is_uppercase()).count() > 3
}

/// The title behind the number of a section: "Method" in "2.1 Method" and in "II. Method".
///
/// None without a number, and where the words behind it say that it numbers no section. A title
/// goes on with a capital or in a script that has none, a quantity with its unit ("4.2 days"). A
/// day goes on with its month and year ("12 March 2021"), a verse with the short name of its book
/// ("1 Sam. 16"), and in some languages a caption with its word ("1. Taulukko"). A step or a clause
/// ends as a sentence does ("1. Open the lid."), unless it is set in capitals.
pub fn numbered_title(text: &str) -> Option<&str> {
    let number = number(text.trim())?;
    let (title, bare) = (number.title, !number.closed);
    let first = title.trim_start_matches(['"', '\'', '“', '‘', '«', '„', '(', '[', '¿', '¡']);
    let opens = first
        .chars()
        .next()
        .is_some_and(|c| c.is_alphabetic() && !c.is_lowercase());
    let stops = title.ends_with(STOPS) && !(title.ends_with('.') && capitals(title));
    // In these scripts a full stop is nothing but the end of a sentence.
    let sentence = title.contains(|c| c != '.' && STOPS.contains(&c));
    let mut words = title.split_whitespace();
    let (month, year) = (words.next()?, words.next().unwrap_or(""));
    let year = year.trim_end_matches([',', '.', ';', ':']);
    let digits = !year.is_empty() && year.bytes().all(|b| b.is_ascii_digit());
    let date = digits && (year.len() == 4 || month.chars().count() == 1);
    let short = bare && month.ends_with('.');
    let many = bare && count(text).is_some_and(|n| n > CHAPTERS);
    // Behind the word for a table stands nothing, or a sign.
    let label = month.trim_end_matches(['.', ':']);
    let ends = year.is_empty() || label.len() < month.len();
    let caption = ends && COUNTED.contains(&label.to_lowercase().as_str());
    let value = number.parts == 1 && (date || short || many) || bare && counted(title) || caption;
    (opens && !stops && !title.ends_with(PAUSES) && !sentence && !value).then_some(title)
}

/// Whether a text ends as a sentence does or as the words before a list do, or has the full stop of
/// a script in which that is nothing but the end of a sentence.
pub(super) fn stops(text: &str) -> bool {
    let close = |c: char| c.is_whitespace() || "\"'”’»)]」』）".contains(c);
    let end = text.trim_end_matches(close);
    end.ends_with(COLONS) || end.ends_with('.') || text.contains(&STOPS[1..])
}

/// Whether a text begins with a Chinese or Japanese unit, so that the number before it counts.
fn counted(text: &str) -> bool {
    let mut letters = text.chars();
    let unit = letters.next().is_some_and(|c| UNITS.contains(c));
    let word = |c: char| ('\u{4e00}'..='\u{9fff}').contains(&c) && !SPANS.contains(c);
    unit && !letters.next().is_some_and(word)
}

/// How many numbers the number of a title has: two in "2.1 Method". None for "15 Litres", which can
/// also be the end of a title that the line above begins.
pub fn depth(text: &str) -> Option<usize> {
    numbered_title(text)?;
    let number = number(text.trim())?;
    (number.closed || number.parts > 1).then_some(number.parts)
}

/// What a number of one part counts: 4 in "4." and in "IV.".
fn count(text: &str) -> Option<usize> {
    let text = text.trim();
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0 {
        return text[..digits].parse().ok();
    }
    let value = |b: &u8| match b {
        b'I' => Some(1),
        b'V' => Some(5),
        b'X' => Some(10),
        _ => None,
    };
    let values: Vec<usize> = text.as_bytes().iter().map_while(value).collect();
    // A letter before a larger one is taken from it.
    let add = |(sum, most): (usize, usize), v: usize| match v < most {
        true => (sum.saturating_sub(v), most),
        false => (sum + v, v),
    };
    (!values.is_empty()).then(|| values.into_iter().rev().fold((0, 0), add).0)
}

/// Whether a run is the number of a section and nothing else, as where a tab or a wide space
/// parts it from its title.
pub(super) fn is_number(text: &str) -> bool {
    number(text.trim()).is_some_and(|number| number.title.is_empty())
}

/// Where the title stands beside a run that holds only its number, in type of the same size, and
/// the words of both.
pub(super) fn beside(spans: &[&OrderedTextSpan], at: usize) -> Option<(usize, String)> {
    let number = &spans[at].span;
    if !is_number(&number.text) {
        return None;
    }
    let mut after = (at + 1..spans.len()).take(4);
    let next = after.find(|&next| !spans[next].span.text.trim().is_empty())?;
    let title = &spans[next].span;
    let alike = (title.font_size - number.font_size).abs() < 0.1 * title.font_size;
    let level = baseline_distance(number, title) < 0.5 * number.font_size.max(1.);
    let line = || format!("{} {}", number.text.trim(), title.text.trim());
    (alike && level).then(|| (next, line()))
}

/// Whether a run begins the numbered title of a section and cannot go on with a title above it.
pub(super) fn opens(spans: &[&OrderedTextSpan], at: usize) -> bool {
    depth(&spans[at].span.text).is_some()
        || beside(spans, at).is_some_and(|(_, line)| depth(&line).is_some())
}

/// Finds the numbered lines that are the items of a list, in type that would make a heading of each.
/// A section has text in other type below its title. Between two items of one list there is none.
/// An item whose type is odd, as in the text layer of a scan, stands under the item before it.
#[derive(Default)]
pub struct Items {
    last: Option<Item>,
    /// The last line with a number of one part.
    above: Option<Item>,
    found: HashSet<usize>,
}

/// How a line looks: its size and weight, where it begins, and whether it is in the type of the text.
#[derive(Clone, Copy)]
pub struct Look {
    pub size: f32,
    pub bold: bool,
    pub x: f32,
    pub plain: bool,
}

#[derive(Clone, Copy)]
struct Item {
    at: usize,
    look: Look,
    parts: usize,
    count: Option<usize>,
}

impl Items {
    /// The next line of the page.
    pub fn line(&mut self, at: usize, look: Look, text: &str) {
        let Look { size, bold, .. } = look;
        let alike =
            |item: &Item| item.look.bold == bold && (item.look.size - size).abs() < 0.05 * size;
        self.last = self.last.take().filter(alike);
        let Some(Number { parts, .. }) = number(text.trim()) else {
            return;
        };
        let count = count(text).filter(|_| parts == 1);
        let item = Item {
            at,
            look,
            parts,
            count,
        };
        if let Some(last) = self.last.as_ref().filter(|last| last.parts == parts) {
            self.found.extend([last.at, at]);
        }
        self.last = Some(item);
        if let Some(count) = count {
            let next = |above: &Item| {
                above.count.is_some_and(|n| n + 1 == count)
                    && above.look.plain != look.plain
                    && (above.look.x - look.x).abs() < 0.5 * size
            };
            if let Some(above) = self.above.filter(next) {
                self.found.extend([above.at, at]);
            }
            self.above = Some(item);
        }
    }

    /// A table or a picture stands between two lines.
    pub fn end(&mut self) {
        self.last = None;
    }

    /// Whether the line is an item.
    pub fn contains(&self, at: usize) -> bool {
        self.found.contains(&at)
    }

    /// The runs of the items of a page with text of the size `body`.
    pub(super) fn of(spans: &[&OrderedTextSpan], body: f32) -> Self {
        let mut out = Self::default();
        let mut last: Option<&TextSpan> = None;
        // The first run of the line, and the other runs of all lines with it.
        let (mut first, mut rest) = (0, Vec::new());
        for (at, span) in spans.iter().map(|s| &s.span).enumerate() {
            if span.text.trim().is_empty() {
                continue;
            }
            let opens = |last| baseline_distance(last, span) >= 0.5 * span.font_size.max(1.);
            if last.is_none_or(opens) {
                let look = Look {
                    size: span.font_size,
                    bold: span.font_weight.is_bold(),
                    x: span.bbox.x,
                    plain: span.font_size < 1.05 * body,
                };
                out.line(at, look, &span.text);
                first = at;
            } else if last.is_some_and(|last| {
                span.bbox.x - last.bbox.x - last.bbox.width < 4. * span.font_size.max(1.)
            }) {
                rest.push((first, at));
            }
            last = Some(span);
        }
        for (first, at) in rest {
            if out.found.contains(&first) {
                out.found.insert(at);
            }
        }
        out
    }
}

/// Whether a line in the type of a title begins a paragraph in that type which ends as a sentence
/// does: a step that is set large.
pub(super) fn sentence(spans: &[&OrderedTextSpan], at: usize) -> bool {
    /// Runs of a paragraph that are looked at. No title has as many.
    const RUNS: usize = 60;
    let first = &spans[at].span;
    let em = first.font_size.max(1.);
    let (mut last, mut small) = (first, first.text.contains(char::is_lowercase));
    for (next, run) in spans
        .iter()
        .map(|s| &s.span)
        .enumerate()
        .skip(at + 1)
        .take(RUNS)
    {
        if run.text.trim().is_empty() {
            continue;
        }
        let drop = baseline_distance(last, run);
        if drop >= 0.5 * em {
            let alike = run.font_weight.is_bold() == first.font_weight.is_bold()
                && (run.font_size - em).abs() < 0.05 * em;
            let ends = !alike || drop > 1.6 * em || number(run.text.trim()).is_some();
            if ends || lists::early(spans, next) {
                break;
            }
        }
        small |= run.text.contains(char::is_lowercase);
        last = run;
    }
    let text = last.text.trim_end();
    small && (text.ends_with(PAUSES) || text.ends_with(STOPS))
}

/// The words and the level of a numbered title in bold type of the size of the text, such as
/// "4.1 Method of Work". It has a line of its own and other type below it: in a bold paragraph a
/// number is that of a clause. Its level is below those that a size gives.
pub(super) fn bold(spans: &[&OrderedTextSpan], at: usize) -> Option<(String, u8)> {
    let first = &spans[at].span;
    if !first.font_weight.is_bold() {
        return None;
    }
    let Number { parts, .. } = number(first.text.trim()).filter(|n| n.parts > 1)?;
    let em = first.font_size.max(1.);
    let opens = lists::above(spans, at).is_none_or(|above| above >= 0.5 * em);
    if !opens || !lists::bold(spans, at) {
        return None;
    }
    // Below "Table 1." stand the words of its caption.
    let mut above = spans[..at].iter().rev().map(|s| s.span.text.trim());
    if above
        .find(|text| !text.is_empty())
        .is_some_and(caption_number)
    {
        return None;
    }
    let mut line = String::new();
    let mut last: Option<&TextSpan> = None;
    let runs = spans[at..].iter().map(|s| &s.span);
    for run in runs.filter(|run| !run.text.trim().is_empty()) {
        if baseline_distance(first, run) >= 0.5 * em {
            let alike = run.font_weight.is_bold() && (run.font_size - em).abs() < 0.05 * em;
            if alike && number(run.text.trim()).is_none_or(|n| n.parts == parts) {
                return None;
            }
            break;
        }
        if let Some(last) = last {
            let gap = run.bbox.x - last.bbox.x - last.bbox.width;
            // The fields of a table stand apart, and so does a number from its title.
            if gap > 2. * em && !is_number(&line) {
                return None;
            }
            if gap > 0.1 * em {
                line.push(' ');
            }
        }
        line.push_str(&run.text);
        last = Some(run);
    }
    // In type of this size a colon ends the first words of a clause.
    numbered_title(&line).filter(|title| !title.ends_with(COLONS))?;
    Some((line, (3 + parts).min(6) as u8))
}

/// Lines of one kind that a title has at the most.
const TITLE_LINES: usize = 3;

/// The words that number pictures, tables and the like, in small letters.
const CAPTIONS: &[&str] = &[
    // English, German, French, Spanish, Portuguese, Italian
    "fig",
    "figs",
    "figure",
    "figures",
    "tab",
    "table",
    "scheme",
    "chart",
    "exhibit",
    "plate",
    "box",
    "algorithm",
    "listing",
    "video",
    "map",
    "photo",
    "image",
    "illustration",
    "diagram",
    "graph",
    "abb",
    "abbildung",
    "tabelle",
    "grafik",
    "schaubild",
    "foto",
    "bild",
    "tableau",
    "graphique",
    "schéma",
    "encadré",
    "figura",
    "tabla",
    "cuadro",
    "gráfico",
    "gráfica",
    "ilustración",
    "imagen",
    "tabela",
    "quadro",
    "imagem",
    "ilustração",
    "tabella",
    "grafico",
    // Dutch, Swedish, Danish, Norwegian, Polish, Czech, Slovak, Turkish, Indonesian, Vietnamese
    "figuur",
    "afbeelding",
    "grafiek",
    "figur",
    "tabell",
    "rys",
    "rysunek",
    "wykres",
    "obr",
    "obrázek",
    "obrázok",
    "tabulka",
    "tabuľka",
    "graf",
    "şekil",
    "tablo",
    "gambar",
    "hình",
    "bảng",
    // Russian, Ukrainian, Bulgarian, Greek, Arabic, Persian, Korean
    "рис",
    "рисунок",
    "табл",
    "таблица",
    "таблиця",
    "схема",
    "диаграмма",
    "график",
    "фото",
    "фиг",
    "фигура",
    "σχήμα",
    "πίνακας",
    "εικόνα",
    "διάγραμμα",
    "شكل",
    "الشكل",
    "جدول",
    "الجدول",
    "صورة",
    "그림",
    "표",
    "도표",
    "사진",
];

/// The same in languages that number them as they number a section: "1. Taulukko" is Finnish for
/// "Table 1". A word stands in one of the two lists.
const COUNTED: &[&str] = &[
    "taulukko",
    "taulu",
    "kuvio",
    "kuva",
    "táblázat",
    "ábra",
    "kép",
    "tabel",
    "joonis",
    "tabula",
    "attēls",
    "lentelė",
    "pav",
    "paveikslas",
    "taula",
    "irudia",
];

/// Whether a word names a picture, a table or the like.
fn named(word: &str) -> bool {
    let word = word.to_lowercase();
    CAPTIONS.contains(&word.as_str()) || COUNTED.contains(&word.as_str())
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
        if named(word) {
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

/// A printed line of one column, in the order in which the page is read.
struct Line {
    /// Its first run, and one behind its last.
    from: usize,
    to: usize,
    left: f32,
    right: f32,
    y: f32,
    em: f32,
    bold: bool,
    /// In a type of one width for all letters, as code is.
    code: bool,
    rtl: bool,
}

/// The lines of a page. A line ends where the column does.
fn lines(spans: &[&OrderedTextSpan]) -> Vec<Line> {
    let mut lines: Vec<Line> = Vec::new();
    for (at, span) in spans.iter().map(|s| &s.span).enumerate() {
        if span.text.trim().is_empty() || span.rotation_degrees != 0. {
            continue;
        }
        let em = span.font_size.max(1.);
        let (left, right) = (span.bbox.x, span.bbox.x + span.bbox.width);
        // Digits and signs beside bold words are often in the type of the text.
        let words = span.text.contains(char::is_alphabetic);
        let bold = span.font_weight.is_bold();
        let level = |line: &Line| (line.y - span.bbox.y).abs() < 0.5 * em.max(line.em);
        let near = |line: &Line| left < line.right + 3. * em && right > line.left - 3. * em;
        match lines.last_mut().filter(|line| level(line) && near(line)) {
            Some(line) => {
                line.to = at + 1;
                (line.left, line.right) = (line.left.min(left), line.right.max(right));
                line.em = line.em.max(em);
                line.bold &= bold || !words;
                line.code &= span.is_monospace;
                line.rtl |= crate::text::bidi::looks_rtl(&span.text);
            }
            None => lines.push(Line {
                from: at,
                to: at + 1,
                left,
                right,
                y: span.bbox.y,
                em,
                bold: bold || !words,
                code: span.is_monospace,
                rtl: crate::text::bidi::looks_rtl(&span.text),
            }),
        }
    }
    lines
}

/// The runs that begin a paragraph because a title in bold type stands on a line of its own above
/// them, and the first runs of such titles.
///
/// The words behind a title that are printed on its line belong to its paragraph. Where they begin
/// on the next line although the first of them had room on this one, the writer has ended the line.
/// The number of a caption can stand on a line of its own, and so do the commands in a listing.
pub(super) fn own_lines(spans: &[&OrderedTextSpan]) -> HashSet<usize> {
    let mut out = HashSet::new();
    let heavy = |s: &&OrderedTextSpan| s.span.font_weight.is_bold();
    if !spans.iter().any(heavy) {
        return out;
    }
    let lines = lines(spans);
    let below = |a: &Line, b: &Line| {
        let drop = a.y - b.y;
        let shared = a.right.min(b.right) - a.left.max(b.left);
        drop > 0.5 * b.em && drop < 2.5 * a.em.max(b.em) && shared > 0.
    };
    let alike = |a: &Line, b: &Line| a.bold == b.bold && (a.em - b.em).abs() < 0.05 * a.em;
    let words = |line: &Line| {
        let mut runs = spans[line.from..line.to].iter();
        runs.any(|s| s.span.text.contains(char::is_alphabetic))
    };
    let mut at = 0;
    while at < lines.len() {
        let first = at;
        at += 1;
        while at < lines.len()
            && below(&lines[at - 1], &lines[at])
            && alike(&lines[at - 1], &lines[at])
        {
            at += 1;
        }
        // The lines from `first` to `at` are in one type.
        let title = &lines[first..at];
        // The words below the first ones of an item are in the item.
        let mark = &spans[title[0].from].span.text;
        let item = super::is_bullet_span(mark) || super::starts_with_bullet(mark);
        if !title[0].bold || title.len() > TITLE_LINES || item || !title.iter().any(words) {
            continue;
        }
        let Some(text) = lines
            .get(at)
            .filter(|text| below(&title[title.len() - 1], text))
        else {
            continue;
        };
        let small = |c: char| c.is_lowercase();
        if title[0].code && text.code || spans[text.from].span.text.trim_start().starts_with(small)
        {
            continue;
        }
        if ended(&title[title.len() - 1], &lines[at..], spans)
            && !caption(&words_of(&title[0], spans))
        {
            out.insert(text.from);
            // The paragraph above a title ends as a sentence does, or before the end of its line.
            let above = first
                .checked_sub(1)
                .map(|n| &lines[n])
                .filter(|above| below(above, &title[0]));
            if above.is_some_and(|above| {
                let last = spans[above.to - 1].span.text.trim_end();
                last.ends_with(STOPS)
                    || last.ends_with(['!', '?', ':', '…'])
                    || ended(above, title, spans)
            }) {
                out.insert(title[0].from);
            }
        }
    }
    out
}

/// The first words of a line.
fn words_of(line: &Line, spans: &[&OrderedTextSpan]) -> String {
    let mut text = String::new();
    for span in &spans[line.from..line.to] {
        text.push_str(&span.span.text);
        text.push(' ');
        if text.len() > 80 {
            break;
        }
    }
    text
}

/// Whether a line ends although the first word of the lines below it has room on it.
fn ended(line: &Line, below: &[Line], spans: &[&OrderedTextSpan]) -> bool {
    let next = &below[0];
    let first = &spans[next.from].span;
    let text = first.text.trim_start();
    let word = text
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .chars()
        .count();
    let word = if text.starts_with(|c: char| c >= '\u{2e80}') {
        1
    } else {
        word
    };
    let count = first.text.chars().count().max(1);
    let word = first.bbox.width * word as f32 / count as f32;
    // The longest of the next lines shows how far the column goes.
    let column = below
        .iter()
        .take(TITLE_LINES)
        .filter(|b| b.left < next.right && b.right > next.left);
    let room = if line.rtl {
        line.left - column.map(|b| b.left).fold(f32::MAX, f32::min)
    } else {
        column.map(|b| b.right).fold(f32::MIN, f32::max) - line.right
    };
    room > word + 0.5 * line.em
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_for_a_table_stands_in_one_list() {
        let words: HashSet<_> = CAPTIONS.iter().chain(COUNTED).collect();
        assert_eq!(words.len(), CAPTIONS.len() + COUNTED.len());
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
    fn a_title_stands_behind_the_number_of_its_section() {
        for (line, title) in [
            ("3 Algorithm", "Algorithm"),
            ("1. Taulukko ja kuva", "Taulukko ja kuva"),
            ("2. General Profile of Firms", "General Profile of Firms"),
            ("3 Results of the Survey", "Results of the Survey"),
            ("2.1 Method of Work", "Method of Work"),
            ("2.2. Method of Work", "Method of Work"),
            ("10.12.3 Störungen", "Störungen"),
            ("II. Legal Background", "Legal Background"),
            ("A.1 Scope", "Scope"),
            ("A.1. Scope", "Scope"),
            ("4. “Smart” Cities", "“Smart” Cities"),
            ("5. ¿Qué es?", "¿Qué es?"),
            ("1.概要", "概要"),
            ("1 概要", "概要"),
            ("7. Article 12 of the Treaty", "Article 12 of the Treaty"),
            ("08. Maintain", "Maintain"),
            ("4. Zutaten:", "Zutaten:"),
            ("2 分析方法", "分析方法"),
            ("3 日程", "日程"),
            ("48 Life Members", "Life Members"),
            ("II.-FORMAS DE PAGO.", "FORMAS DE PAGO."),
            ("1.- Objeto", "Objeto"),
            ("5. St. Mary Church", "St. Mary Church"),
        ] {
            assert_eq!(numbered_title(line), Some(title), "{line}");
        }
    }

    #[test]
    fn a_number_of_one_part_counts() {
        let counts = ["4. Method", "IV. Method", "XIX.", "08", "Method"].map(count);
        assert_eq!(counts, [Some(4), Some(4), Some(19), Some(8), None]);
        assert_eq!(["2. Method", "2.1 Method"].map(depth), [Some(1), Some(2)]);
        assert_eq!(["15 Litres", "2.1 days"].map(depth), [None; 2]);
    }

    #[test]
    fn an_item_of_odd_type_stands_under_the_item_before_it() {
        let look = |size, x| Look {
            size,
            bold: false,
            x,
            plain: size < 11.,
        };
        let mut items = Items::default();
        items.line(0, look(10., 72.), "7. The first note");
        items.line(1, look(10., 90.), "and its second line");
        items.line(2, look(14., 72.), "8. See the first one");
        items.line(3, look(10., 72.), "9. The last note");
        // The next number at another place goes on from none of them.
        items.line(4, look(14., 40.), "10. Outlook");
        assert!([0, 2, 3].map(|at| items.contains(at)) == [true; 3]);
        assert!(!items.contains(4));
    }

    #[test]
    fn values_dates_steps_and_names_have_no_section_number() {
        for line in [
            "4.2 days",
            "15 million people",
            "2021 Annual Report",
            "12 March 2021",
            "23 June —",
            "12. März 2021, Köln",
            "12月31日",
            "12 月 31 日",
            "3年",
            "7 月から再開します",
            "3 年間",
            "3. 再開します。先着順",
            "000 ਤੇ ਫੋਨ ਕਰੋ।",
            "0.7 ISO",
            "100 Domain Drive",
            "92 週年校慶",
            "25 題，佔 50 分",
            "1.- La imputación de pagos.",
            "1 Sam. 16: 14 - end",
            "1. Open the lid.",
            "1.1 The Supplier shall deliver the goods;",
            "1. Taulukko",
            "2 Kuva: Laivat satamassa",
            "J. Smith",
            "I Have a Dream",
            "A Small Step",
            "192.168.1.1",
            "3.",
            "+15% QoQ",
            "$1.2M Total",
        ] {
            assert_eq!(numbered_title(line), None, "{line}");
        }
    }
}
