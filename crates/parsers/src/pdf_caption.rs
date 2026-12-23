//! Captions of tables: their number, their title and the words that say that
//! a table goes on from the page before.
use super::pdf_sheet::{Area, Cell, Frame, Line};
use doctwill_core::letters::Letter;
use regex::{Captures, Regex};
use std::sync::{LazyLock, OnceLock};

// Words for a later part. The short ones have other meanings and need brackets.
const WORDS: &str = r"cont(?:inu(?:ed?|es|ation)|[’'`´]?d)?\b|fortsetzung\b|continuaci[oó]n\b|continua[cç][aã]o\b|[續续][上前]?[頁页表]?|[接承][上下前次][頁页表]|続き";

const INSIDE: &str = r"suite\b|forts\b|segue\b";

const WHERE: &str = r"(?:\s*(?:on|onto|in|to|from|over|overleaf|next|previous)\b[^)）\]]{0,40})?";

fn pattern(text: &str) -> Regex {
    let cue = format!(
        r"(?:[（(\[]\s*(?:{WORDS}|{INSIDE})[^)）\]]{{0,40}}[)）\]]|(?:{WORDS}){WHERE}[\s.:…]*OPEN)"
    );
    let open = text.contains("CUE$");
    let cue = cue.replace("OPEN", if open { "" } else { r"(?-i:$|[A-Z(（])" });
    Regex::new(&text.replace("CUE", &cue)).unwrap()
}

/// An expression for the start of a text. Most of the work of building it goes
/// into the signs of all scripts, and nearly every text that begins with one of
/// its words is plain there: that asks the expression for ASCII alone, which is
/// built in a tenth of the time.
pub struct Start {
    /// The expression, with `HAN` where the words in Chinese stand.
    text: &'static str,
    han: &'static str,
    plain: OnceLock<Regex>,
    whole: OnceLock<Regex>,
}

impl Start {
    const fn new(text: &'static str, han: &'static str) -> Self {
        Self {
            text,
            han,
            plain: OnceLock::new(),
            whole: OnceLock::new(),
        }
    }

    fn whole(&self) -> &Regex {
        let build = || Regex::new(&self.text.replace("HAN", self.han)).unwrap();
        self.whole.get_or_init(build)
    }

    fn plain(&self) -> &Regex {
        self.plain.get_or_init(|| {
            let text = self.text.replace("HAN", "").replace('–', "");
            let text = text.replace(r"\W", r"[\x00-/:-@\[-^`{-\x7f]");
            let text = text.replace(r"\p{Lu}", "[A-Z]");
            Regex::new(&format!("(?-u){text}")).unwrap()
        })
    }

    /// What the expression finds. The part of the text before the first sign
    /// outside ASCII decides if no expression can take that sign, and if it
    /// has a letter or a digit: only the signs before the first word can be any.
    pub fn captures<'t>(&self, text: &'t str) -> Option<Captures<'t>> {
        let taken = |c: char| {
            c.is_whitespace()
                || c.is_numeric()
                || c.is_uppercase()
                || matches!(c, '–' | 'ſ' | '\u{2e80}'..='\u{9fff}')
        };
        let cut = text.bytes().position(|b| !b.is_ascii());
        let plain = &text[..cut.unwrap_or(text.len())];
        if !text[plain.len()..].starts_with(taken)
            && (cut.is_none() || plain.contains(|c: char| c.is_ascii_alphanumeric()))
        {
            let found = self.plain().captures(plain);
            // The next sign says whether a word ends there.
            let open = |found: &Captures| cut.is_some() && found[0].len() == plain.len();
            if !found.as_ref().is_some_and(open) {
                return found;
            }
        }
        self.whole().captures(text)
    }

    pub fn is_match(&self, text: &str) -> bool {
        self.captures(text).is_some()
    }
}

static LABEL: Start = Start::new(
    r"(?i)^\W{0,3}(?:(?:supplementary|supplemental|appendix|extended data)\s+)?(?:(?:table|tab\.|tabelle|tableau|tabla|tabela|quadro|cuadro)\s*([a-z]{0,2}[.-]?\s?\d+(?:[.–-]\d+)*[a-z]?|[ivxl]+)\bHAN)",
    r"|(?:[續续]\s*)?表\s*([a-z]?\d+(?:[.–-]\d+)*)",
);

static OTHER: Start = Start::new(
    r"(?i)^\W{0,3}(?:(?:supplementary|extended data)\s+)?(?:(?:figure|fig\.?|scheme|box|algorithm)\s*[a-z]?\d+\bHAN)",
    r"|[圖图]\s*[a-z]?\d",
);

/// Anything that has a number and a caption.
static NUMBERED: Start = Start::new(
    r"(?i)^\W{0,3}(?:(?:supplementary|supplemental|appendix|extended data)\s+)?(?:(?:table|tab\.|tabelle|tableau|tabla|tabela|quadro|cuadro|figure|fig\.?|figura|abbildung|abb\.|scheme|box|algorithm|chart|video|exhibit|plate)(?:\s+[a-z]{0,2}[.-]?\s?|[a-z]{0,2}[.-]?)\d+(?:[.–-]\d+)*[a-z]?\bHAN)",
    r"|(?:[續续]\s*)?[表圖图]\s*[a-z]?\d+(?:[.–-]\d+)*",
);

/// The caption goes on with "(continued)" or "continued" and a new sentence.
static AFTER: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?i)^[\s.:;–—|-]*CUE"));

/// A title that ends with "(continued)".
static ENDS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r"(?i)^(.*?)[\s.:;,–—-]*[（(\[]\s*(?:{WORDS}|{INSIDE})[^)）\]]{{0,40}}[)）\]]\W*$"
    ))
    .unwrap()
});

/// A line that only says that the table goes on.
static NOTICE: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?i)^\W*(?:(?:table|tab\.|表)\s*[\w.-]{1,8}\W+)?(?:to be\s+)?CUE$"));

/// "Continued on next page" stands below the rows, not above them.
static AHEAD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:next|following|overleaf|over)\b|[下次][頁页表]").unwrap()
});

/// "4.2 Costs" or "Chapter 3" opens a section.
pub static SECTION: Start = Start::new(
    r"^(?:\d+(?:\.\d+)+\.?\s+\p{Lu}|(?i:chapter|section|part|appendix|annex)\s+[A-Z\d]+\bHAN)",
    r"|第\s*[\d一二三四五六七八九十]+\s*[章節节]",
);

// How the words in the expressions above begin. Nearly no line of a document
// has one of them in the right place. To look for them first spares most files
// the work of building the expressions. "ſ" is another form of "s".
const TABLE: &[&str] = &[
    "tab", "quadro", "cuadro", "表", "續", "续", "supp", "appendix", "extended", "ſ",
];
const FIGURE: &[&str] = &[
    "fig",
    "scheme",
    "box",
    "algorithm",
    "圖",
    "图",
    "supp",
    "extended",
    "ſ",
];
const FURTHER: &[&str] = &["abb", "chart", "video", "exhibit", "plate"];
const CUE: &[&str] = &[
    "cont", "fort", "suite", "segue", "續", "续", "接", "承", "続", "ſ",
];

/// One of these words stands here, in small or capital letters.
fn one_of(text: &[u8], words: &[&str]) -> bool {
    let same = |word: &&str| {
        let text = text.get(..word.len());
        text.is_some_and(|text| text.eq_ignore_ascii_case(word.as_bytes()))
    };
    words.iter().any(same)
}

/// One of these words opens the text behind at most so many signs.
fn opens(text: &str, signs: usize, words: &[&str]) -> bool {
    for (at, c) in text.char_indices().take(signs.saturating_add(1)) {
        if one_of(&text.as_bytes()[at..], words) {
            return true;
        }
        if c.is_ascii_alphanumeric() || c == '_' || ('\u{4e00}'..='\u{9fff}').contains(&c) {
            break;
        }
    }
    false
}

/// The text has a word for a later part anywhere.
fn cue(text: &str) -> bool {
    (0..text.len()).any(|at| one_of(&text.as_bytes()[at..], CUE))
}

fn table(text: &str) -> Option<Captures<'_>> {
    let found = opens(text, 3, TABLE).then(|| LABEL.captures(text));
    found.flatten()
}

/// The end of "Table 2" at the start of a text.
pub fn table_label(text: &str) -> Option<usize> {
    Some(table(text)?.get(0)?.end())
}

fn after(text: &str) -> bool {
    opens(text, usize::MAX, CUE) && AFTER.is_match(text)
}

/// A title that ends with "(continued)".
pub fn ends(text: &str) -> bool {
    text.contains(['(', '（', '[']) && cue(text) && ENDS.is_match(text)
}

/// A line that only says that the table goes on.
fn only_notice(text: &str) -> bool {
    let named = || opens(text, usize::MAX, &["tab", "表", "to be"]) && cue(text);
    (opens(text, usize::MAX, CUE) || named()) && NOTICE.is_match(text)
}

/// Letters and digits without case, for comparisons. The digits of other scripts are the same numbers.
pub fn squeeze(text: &str) -> String {
    let mut key = String::with_capacity(text.len());
    let signs = text.chars().map(super::pdf_furniture::numbers::western);
    let letters = signs.filter(|c| c.is_letter_or_digit());
    letters.for_each(|c| super::pdf_evidence::lower(&mut key, c));
    key
}

pub fn letters(text: &str) -> usize {
    text.chars().filter(|c| c.is_letter()).count()
}

pub fn numeric(text: &str) -> bool {
    let digits = text.chars().filter(char::is_ascii_digit).count();
    digits > 0 && digits >= letters(text)
}

/// The line has the number of a table, figure or box.
pub fn caption(l: &Line) -> bool {
    l.cells.iter().any(|c| {
        opens(&c.text, 3, TABLE) && LABEL.is_match(&c.text)
            || opens(&c.text, 3, FIGURE) && OTHER.is_match(&c.text)
    })
}

/// "Continued on next page" and the like.
pub fn notice(l: &Line) -> bool {
    l.cells.iter().any(|c| only_notice(&c.text))
}

/// "Table 2 shows" inside a paragraph, by what follows the number.
fn spoken(rest: &str) -> bool {
    let next = rest.trim_start();
    rest.starts_with([' ', ',']) && next.starts_with(|c: char| c.is_lowercase() || c == ',')
        || rest.starts_with([')', ';', ']'])
}

/// The end of "Table 2" or "Figure 2" at the start of a caption.
pub fn label(text: &str) -> Option<usize> {
    if ![TABLE, FIGURE, FURTHER].iter().any(|w| opens(text, 3, w)) {
        return None;
    }
    let end = NUMBERED.captures(text)?[0].len();
    (!spoken(&text[end..])).then_some(end)
}

#[derive(Clone, Debug)]
pub struct Mark {
    /// Position of the caption in the lines of the frame.
    pub line: usize,
    pub cell: usize,
    pub number: String,
    pub resumed: bool,
    /// "Table 2 continued on next page" closes the rows above it.
    pub closing: bool,
    /// "Table 2 shows" inside a paragraph.
    pub spoken: bool,
}

/// Numbered table captions, and whether they say that the table goes on. A
/// page with very many is a list of tables.
pub fn captions(frame: &Frame) -> Vec<Mark> {
    let mut out = Vec::new();
    for (i, l) in frame.lines.iter().enumerate() {
        for (k, c) in l.cells.iter().enumerate() {
            let text = c.text.as_str();
            let Some(m) = table(text) else {
                continue;
            };
            let number = m.get(1).or(m.get(2)).unwrap();
            let rest = &text[number.end()..];
            let empty = !rest.contains(char::is_alphanumeric);
            let mut resumed = after(rest)
                || ends(rest)
                || text.trim_start().starts_with(['續', '续'])
                || empty && l.cells.get(k + 1).is_some_and(|n| after(&n.text));
            // The words can also close a caption of several lines.
            let mut y = l.y;
            for n in &frame.lines[i + 1..] {
                let gap = y - n.y;
                let below = n.cells.iter().find(|q| (q.x0 - c.x0).abs() < 2.5 * l.size);
                let Some(below) = below else { break };
                let far = gap > 2.4 * l.size || gap <= 0.;
                if resumed || far || table(&below.text).is_some() {
                    break;
                }
                resumed = only_notice(&below.text) || ends(&below.text);
                y = n.y;
            }
            out.push(Mark {
                line: i,
                cell: k,
                number: number
                    .as_str()
                    .chars()
                    .filter(|c| !c.is_whitespace())
                    .flat_map(char::to_lowercase)
                    .collect(),
                resumed,
                closing: only_notice(text) && AHEAD.is_match(rest),
                spoken: spoken(rest),
            });
        }
    }
    if out.len() > 40 {
        out.clear();
    }
    out
}

/// The caption and the lines of its title, which begin or stand in the middle
/// at the same place, up to the first row of the table.
pub fn title(frame: &Frame, mark: &Mark) -> Vec<String> {
    let first = &frame.lines[mark.line];
    let cell = &first.cells[mark.cell];
    let below =
        |c: &Cell| (c.x0 - cell.x0).abs() < 3. || (c.x0 + c.x1 - cell.x0 - cell.x1).abs() < 6.;
    let text: Vec<_> = first.cells[mark.cell..]
        .iter()
        .map(|c| c.text.as_str())
        .collect();
    let mut out = vec![text.join(" ")];
    let mut y = first.y;
    for l in frame.lines[mark.line + 1..].iter().take(24) {
        let gap = y - l.y;
        // A line can be drawn between "Table 1" and its title.
        let bare = out.len() == 1 && letters(&out[0]) < 10;
        let ruled = || {
            let across = |b: &&Area| b.height() <= 2.5 && b.width() >= 0.5 * first.area().width();
            let between = |b: &Area| b.y0 < y && b.y0 > l.y + 0.5 * l.size;
            !bare && frame.boxes.iter().filter(across).any(between)
        };
        if l.cells.len() >= 2
            || gap > 2.4 * first.size.max(l.size)
            || !below(&l.cells[0])
            || ruled()
        {
            break;
        }
        out.push(l.cells[0].text.clone());
        y = l.y;
    }
    out
}

/// The caption as one text.
pub fn caption_of(frame: &Frame, mark: &Mark) -> String {
    title(frame, mark).join(" ").chars().take(300).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn goes_on(text: &str) -> bool {
        let m = LABEL.captures(text).expect(text);
        let rest = &text[m.get(1).or(m.get(2)).unwrap().end()..];
        AFTER.is_match(rest) || ENDS.is_match(rest)
    }

    #[test]
    fn captions_say_that_a_table_goes_on() {
        for text in [
            "Table 3 (continued)",
            "Table 3. Continued",
            "TABLE S4 (Cont.)",
            "Table 3 cont'd. Costs by region",
            "Table 3 continued from previous page",
            "Table 3. Costs by region (Continued)",
            "Tableau 3 (suite)",
            "Tabelle 3 (Fortsetzung)",
            "Tabla 3. Continuación",
            "表 3（續）",
        ] {
            assert!(goes_on(text), "{text}");
        }
        for text in [
            "Table 3. Costs by region",
            "Table 3. Content of iron and zinc",
            "Table 3. Continued fractions in use",
            "Table 3. Suite of tests",
        ] {
            assert!(!goes_on(text), "{text}");
        }
    }

    /// The words to look for first leave out no text that an expression finds.
    /// Texts of words, numbers and signs that captions have, or nearly.
    fn draw_texts(count: usize, mut each: impl FnMut(&str)) {
        let parts = "Table|TAB.|tabelle|Tableau|Tabla|Tabela|Quadro|cuadro|Table|表|續|续|\
            Supplementary|ſupplemental|Extended Data|Appendix|Fig.|Figure|Figura|Abbildung|Abb.|\
            Scheme|Box|Algorithm|Chart|Video|Exhibit|Plate|圖|图|(|（|[|)|]|.|:|–|—|-|\u{301}|①|²|_|3|S4|\
            2.1|IV|a|continued|(continued)|Cont.|cont'd|Continuación|continuação|Fortsetzung|\
            (Forts.)|(suite)|(ſegue)|續上頁|接下頁|承前頁|続き|to be|on next page|Costs|above|of|,| | | | |\
            é|É|٣|７|K|ſ|“|\u{a0}|第|章|Chapter|Section|part|annex|12|7b";
        let parts: Vec<_> = parts.split('|').collect();
        let mut seed = 11u64;
        let mut draw = |count: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 8) as usize % count
        };
        for _ in 0..count {
            let mut text = String::new();
            for _ in 0..draw(6) + 1 {
                text.push_str(parts[draw(parts.len())]);
                text.push_str(["", " "][draw(2)]);
            }
            each(&text);
        }
    }

    #[test]
    fn plain_expressions_find_what_the_whole_ones_find() {
        let groups = |found: Option<Captures>| -> Option<Vec<_>> {
            let groups = found.as_ref()?.iter().enumerate();
            Some(groups.filter_map(|(n, g)| Some((n, g?.range()))).collect())
        };
        let mut found = [0; 4];
        draw_texts(100_000, |text| {
            for (n, start) in [&LABEL, &OTHER, &NUMBERED, &SECTION].iter().enumerate() {
                let whole = groups(start.whole().captures(text));
                assert_eq!(groups(start.captures(text)), whole, "{n} and {text:?}");
                found[n] += usize::from(whole.is_some());
            }
        });
        assert!(found.iter().all(|n| *n > 200), "{found:?}");
        // Only one of these needs the signs of all scripts.
        for (text, plain) in [
            ("Table 2. Größen", true),
            ("Table 2 — costs", true),
            ("Table 2–4", false),
        ] {
            let start = Start::new(LABEL.text, LABEL.han);
            assert!(start.is_match(text));
            assert_eq!(start.whole.get().is_none(), plain, "{text}");
        }
    }

    #[test]
    fn first_words_are_those_of_the_expressions() {
        let numbered = |text: &str| [TABLE, FIGURE, FURTHER].iter().any(|w| opens(text, 3, w));
        let mut found = [0; 6];
        draw_texts(60_000, |text| {
            let pairs = [
                (LABEL.is_match(text), table(text).is_some()),
                (OTHER.is_match(text), opens(text, 3, FIGURE)),
                (NUMBERED.is_match(text), numbered(text)),
                (AFTER.is_match(text), after(text)),
                (ENDS.is_match(text), ends(text)),
                (NOTICE.is_match(text), only_notice(text)),
            ];
            for (n, (known, quick)) in pairs.into_iter().enumerate() {
                assert!(quick || !known, "expression {n} and {text:?}");
                found[n] += usize::from(known);
            }
        });
        assert!(found.iter().all(|n| *n > 100), "{found:?}");
    }

    #[test]
    fn a_notice_stands_alone() {
        for text in [
            "(continued)",
            "Continued on next page",
            "To be continued",
            "(續上頁)",
        ] {
            assert!(NOTICE.is_match(text), "{text}");
        }
        for text in [
            "The work was continued",
            "Continued growth",
            "Contents",
            "continued use of it",
        ] {
            assert!(!NOTICE.is_match(text), "{text}");
        }
    }
}
