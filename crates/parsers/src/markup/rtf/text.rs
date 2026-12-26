//! Characters and runs of RTF text: code pages, symbol fonts, field
//! instructions and the marks of a run.
use crate::mac_pages;
use doctwill_core::{
    emphasis::{self, Part},
    marks,
    scripts::{self, Script},
};
use std::borrow::Cow;

/// The Symbol font has signs where other fonts have letters, from 0x20 to
/// 0x7E and from 0xA0 to 0xFE.
const SYMBOL: [&str; 2] = [
    " !∀#∃%&∋()∗+,−./0123456789:;<=>?≅ΑΒΧΔΕΦΓΗΙϑΚΛΜΝΟΠΘΡΣΤΥςΩΞΨΖ[∴]⊥_‾αβχδεφγηιϕκλμνοπθρστυϖωξψζ{|}∼",
    "€ϒ′≤⁄∞ƒ♣♦♥♠↔←↑→↓°±″≥×∝∂•÷≠≡≈…⏐⎯↵ℵℑℜ℘⊗⊕∅∩∪⊃⊇⊄⊂⊆∈∉∠∇®©™∏√⋅¬∧∨⇔⇐⇑⇒⇓◊〈®©™∑⎛⎜⎝⎡⎢⎣⎧⎨⎩⎪\u{f8ff}〉∫⌠⎮⌡⎞⎟⎠⎤⎥⎦⎫⎬⎭",
];
/// Common signs of the Wingdings font, which lists use for bullets.
const WINGDINGS: [(u8, char); 23] = [
    (0x20, ' '),
    (0x28, '☎'),
    (0x2a, '✉'),
    (0x46, '☞'),
    (0x4a, '☺'),
    (0x6c, '●'),
    (0x6e, '■'),
    (0x6f, '□'),
    (0x71, '❑'),
    (0x72, '❒'),
    (0x75, '◆'),
    (0x76, '❖'),
    (0x9f, '•'),
    (0xa7, '▪'),
    (0xa8, '◻'),
    (0xd8, '➢'),
    (0xdf, '←'),
    (0xe0, '→'),
    (0xe8, '➔'),
    (0xfb, '✗'),
    (0xfc, '✓'),
    (0xfd, '☒'),
    (0xfe, '☑'),
];

/// A font that draws signs instead of letters.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Signs {
    Symbol,
    Wingdings,
}

#[derive(Default)]
pub(super) struct Font {
    pub(super) page: Option<u16>,
    /// Without spaces around it.
    pub(super) name: String,
}

impl Font {
    pub(super) fn signs(&self) -> Option<Signs> {
        // This runs for each run of text, and a name can be long.
        let start = self.name.get(.."symbol".len());
        if start.is_some_and(|start| start.eq_ignore_ascii_case("symbol")) {
            Some(Signs::Symbol)
        } else if self.name.eq_ignore_ascii_case("wingdings") {
            Some(Signs::Wingdings)
        } else {
            None
        }
    }
}

/// The sign that a byte draws in a symbol font, or U+FFFD if not known.
pub(super) fn sign(font: Signs, byte: u8) -> char {
    let known = match font {
        Signs::Symbol => match byte {
            0x20..=0x7e => SYMBOL[0].chars().nth(usize::from(byte - 0x20)),
            0xa0..=0xfe => SYMBOL[1].chars().nth(usize::from(byte - 0xa0)),
            _ => None,
        },
        Signs::Wingdings => WINGDINGS.iter().find(|(b, _)| *b == byte).map(|(_, c)| *c),
    };
    known.unwrap_or(char::REPLACEMENT_CHARACTER)
}

/// The code page of a character set in the font table. The default set and
/// the symbol set have none of their own.
pub(super) fn charset(value: i32) -> Option<u16> {
    Some(match value {
        0 => 1252,
        // The Macintosh numbers its own sets.
        77 => 10000,
        78 => 10001,
        79 => 10003,
        80 => 10008,
        81 => 10002,
        83 => 10005,
        84 => 10004,
        85 => 10006,
        86 => 10081,
        87 => 10021,
        88 => 10029,
        89 => 10007,
        128 => 932,
        129 => 949,
        130 => 1361,
        134 => 936,
        136 => 950,
        161 => 1253,
        162 => 1254,
        163 => 1258,
        177 => 1255,
        178 => 1256,
        186 => 1257,
        204 => 1251,
        222 => 874,
        238 => 1250,
        254 => 437,
        255 => 850,
        _ => return None,
    })
}

/// Johab (Windows 1361) stores the three components of a Korean
/// syllable in five bits each. Empty components denote the compatibility
/// letters. Symbols and Hanja share the KS X 1001 rows with EUC-KR.
fn johab_pair(a: u8, b: u8) -> Option<char> {
    if (0x84..=0xd3).contains(&a) {
        let unit = u32::from(u16::from_be_bytes([a, b]));
        let first = (unit >> 10) & 31;
        let middle = (unit >> 5) & 31;
        let last = match unit & 31 {
            n @ 1..=17 => n - 1,
            n @ 19..=29 => n - 2,
            _ => return None,
        };
        if middle == 2 {
            return match (first, last) {
                (1, 0) => Some('\u{3000}'),
                (1, n) => "ㄱㄲㄳㄴㄵㄶㄷㄹㄺㄻㄼㄽㄾㄿㅀㅁㅂㅄㅅㅆㅇㅈㅊㅋㅌㅍㅎ"
                    .chars()
                    .nth(n as usize - 1),
                (n, 0) => "ㄱㄲㄴㄷㄸㄹㅁㅂㅃㅅㅆㅇㅈㅉㅊㅋㅌㅍㅎ"
                    .chars()
                    .nth(n as usize - 2),
                _ => None,
            };
        }
        let vowel = match middle {
            3..=7 => middle - 3,
            10..=15 => middle - 5,
            18..=23 => middle - 7,
            26..=29 => middle - 9,
            _ => return None,
        };
        return if first == 1 {
            (last == 0)
                .then(|| char::from_u32(0x314f + vowel))
                .flatten()
        } else {
            char::from_u32(0xac00 + ((first - 2) * 21 + vowel) * 28 + last)
        };
    }
    let row = match a {
        0xd9..=0xde => 0xa1 + 2 * (a - 0xd9),
        0xe0..=0xf9 => 0xca + 2 * (a - 0xe0),
        _ => return None,
    };
    let pair = match b {
        0x31..=0x7e => [row, b + 0x70],
        0x91..=0xa0 => [row, b + 0x5e],
        0xa1..=0xd3 if a == 0xda => return None,
        0xa1..=0xfe => [row + 1, b],
        _ => return None,
    };
    let text = encoding_rs::EUC_KR.decode_without_bom_handling_and_without_replacement(&pair)?;
    text.chars().next()
}

fn johab(mut bytes: &[u8]) -> (String, bool) {
    let mut text = String::with_capacity(bytes.len());
    let mut bad = false;
    while let Some((&first, rest)) = bytes.split_first() {
        bytes = rest;
        if first.is_ascii() {
            text.push(char::from(first));
        } else if let Some((&second, rest)) = rest.split_first()
            && let Some(ch) = johab_pair(first, second)
        {
            text.push(ch);
            bytes = rest;
        } else {
            text.push(char::REPLACEMENT_CHARACTER);
            bad = true;
        }
    }
    (text, bad)
}

/// Bytes of a code page as text. A page that is not known keeps ASCII and
/// marks every other byte; the second value says what went wrong.
pub(super) fn decode(page: u16, raw: &[u8]) -> (String, Option<String>) {
    if page == 1361 {
        let (text, bad) = johab(raw);
        return (
            text,
            bad.then(|| format!("Some bytes are not valid in code page {page}")),
        );
    }
    if let Some(encoding) = codepage::to_encoding_no_replacement(page) {
        let (text, bad) = encoding.decode_without_bom_handling(raw);
        let problem = bad.then(|| format!("Some bytes are not valid in code page {page}"));
        return (text.into_owned(), problem);
    }
    if let Some((text, bad)) = mac_pages::decode(page, raw) {
        let problem = bad.then(|| format!("Some bytes are not valid in code page {page}"));
        return (text, problem);
    }
    if let Some(table) = oem_cp::code_table::DECODING_TABLE_CP_MAP.get(&page) {
        return (table.decode_string_lossy(raw), None);
    }
    let text = raw
        .iter()
        .map(|&b| {
            if b.is_ascii() {
                char::from(b)
            } else {
                char::REPLACEMENT_CHARACTER
            }
        })
        .collect();
    (text, Some(format!("Code page {page} is not supported")))
}

/// The words of a field instruction. Quotes keep spaces inside of a word,
/// where two backslashes stand for one.
pub(super) fn words(text: &str) -> Vec<String> {
    let mut words = vec![];
    let mut word = String::new();
    let (mut quoted, mut any) = (false, false);
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if quoted && chars.peek() == Some(&'\\') => {
                chars.next();
                word.push(c);
            }
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if c.is_whitespace() && !quoted => {
                if std::mem::take(&mut any) {
                    words.push(std::mem::take(&mut word));
                }
            }
            c => {
                word.push(c);
                any = true;
            }
        }
    }
    if any {
        words.push(word);
    }
    words
}

/// Where a HYPERLINK field leads, unless it only names a place in the
/// document itself, which means nothing outside of it.
pub(super) fn target(instruction: &str) -> Option<String> {
    let mut words = words(instruction).into_iter();
    if !words.next()?.eq_ignore_ascii_case("HYPERLINK") {
        return None;
    }
    let (mut url, mut place) = (None, None);
    while let Some(word) = words.next() {
        match word.as_str() {
            "\\l" => place = words.next(),
            "\\o" | "\\t" | "\\m" => {
                words.next();
            }
            switch if switch.starts_with('\\') => {}
            _ if url.is_none() => url = Some(word),
            _ => {}
        }
    }
    let url = url.filter(|url| !url.trim().is_empty())?;
    Some(match place {
        Some(place) if !url.contains('#') => format!("{url}#{place}"),
        _ => url,
    })
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct Look {
    pub(super) bold: bool,
    pub(super) italic: bool,
    pub(super) strike: bool,
    pub(super) hidden: bool,
    pub(super) deleted: bool,
    pub(super) script: Option<Script>,
    /// How far the text is moved up, if no word says that it is raised or lowered ([`settle`])
    pub(super) moved: Option<Script>,
    /// The number of the link the text belongs to.
    pub(super) link: Option<usize>,
}

impl Look {
    fn weight(self) -> (bool, bool, bool) {
        (self.bold, self.italic, self.strike)
    }
}

pub(super) struct Run {
    pub(super) text: String,
    pub(super) look: Look,
}

impl Run {
    fn scripted(&self) -> Cow<'_, str> {
        match self.look.script {
            Some(script) if !self.text.trim().is_empty() => script.mark(&self.text).into(),
            _ => self.text.as_str().into(),
        }
    }
}

/// Settle which texts of a paragraph are raised or lowered, of those that are only moved off their line.
/// Other programs than Word write exponents so, and any of them moves a text to its place on a form.
pub(super) fn settle(runs: &mut Vec<Run>) {
    if runs.iter().all(|run| run.look.moved.is_none()) {
        return;
    }
    let mut at = 0;
    while let Some(first) = runs.get(at) {
        let moved = first.look.moved;
        let rest = runs[at..].iter().take_while(|run| run.look.moved == moved);
        let end = at + rest.count();
        if moved.is_some() {
            let text: String = runs[at..end].iter().map(|run| run.text.as_str()).collect();
            let before = runs[..at]
                .last()
                .and_then(|run| run.text.chars().next_back());
            let after = runs.get(end).and_then(|run| run.text.chars().next());
            let script = moved.filter(|_| scripts::attached(&text, before, after));
            for run in &mut runs[at..end] {
                (run.look.script, run.look.moved) = (script, None);
            }
        }
        at = end;
    }
    // A text that stays on its line is no run of its own.
    let mut one = Vec::<Run>::with_capacity(runs.len());
    for run in runs.drain(..) {
        match one.last_mut() {
            Some(last) if last.look == run.look => last.text += &run.text,
            _ => one.push(run),
        }
    }
    *runs = one;
}

/// The text of runs without emphasis, as a cell or heading holds it. Raised and lowered text has the
/// marks of [`scripts`](doctwill_core::scripts), here and in [`prose`].
pub(super) fn words_of(runs: &[Run]) -> String {
    let text: String = runs.iter().map(Run::scripted).collect();
    lines(&text)
}

/// Lines without spaces at their edges and without empty lines, so that no
/// line reads as code.
fn lines(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.split('\n').map(str::trim).filter(|l| !l.is_empty()) {
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(line);
    }
    out
}

/// The text of runs with its marks: emphasis, raised and lowered text, struck text and links. None if
/// the text is longer than `room`.
pub(super) fn prose(runs: &[Run], links: &[String], room: usize) -> Option<String> {
    marked(runs, links, room, true)
}

/// The text of a heading or of a cell with links, which needs no emphasis.
pub(super) fn titled(runs: &[Run], links: &[String], room: usize) -> Option<String> {
    marked(runs, links, room, false)
}

fn marked(runs: &[Run], links: &[String], room: usize, emphasis: bool) -> Option<String> {
    let mut parts = Vec::with_capacity(runs.len());
    let (mut at, mut size) = (0, 0);
    // Programs cut a link in pieces, also in the middle of a word.
    let address = |run: &Run| run.look.link.and_then(|link| links.get(link));
    let same = |one: &Run, two: &Run| {
        one.look.link == two.look.link || address(one).is_some() && address(one) == address(two)
    };
    for group in runs.chunk_by(same) {
        let from = parts.len();
        for (i, run) in group.iter().enumerate() {
            size += run.text.len();
            let inner = parts.len();
            let look = match emphasis {
                true => shown(runs, at + i),
                false => emphasis::Look::default(),
            };
            parts.push(Part::Words(run.text.as_str().into(), look));
            // Raised and lowered text keeps its signs, so that x² does not read x2.
            if let Some([open, close]) = run.look.script.map(Script::tags) {
                emphasis::wrap(&mut parts, inner, open, close);
            }
        }
        at += group.len();
        if let Some(target) = group[0].look.link.and_then(|link| links.get(link)) {
            let label: String = group.iter().map(|run| run.text.as_str()).collect();
            if leads(label.trim(), target) {
                size += target.len();
                if size > room {
                    return None;
                }
                emphasis::wrap(
                    &mut parts,
                    from,
                    "[",
                    format!("]({})", marks::address(target)),
                );
            }
        }
        if size > room {
            return None;
        }
    }
    Some(lines(&emphasis::join(parts))).filter(|text| text.len() <= room)
}

/// How a run looks, unless its marks would split a word.
fn shown(runs: &[Run], at: usize) -> emphasis::Look {
    let run = &runs[at];
    let look = run.look;
    // Raised or lowered text next to a run keeps its own signs.
    let next = |other: Option<&Run>, sign: fn(&str) -> Option<char>| {
        let other = other.filter(|other| {
            other.look.script == look.script && other.look.weight() != look.weight()
        });
        let sign = other.and_then(|other| sign(&other.text));
        sign.is_some_and(char::is_alphanumeric)
    };
    let before = next(at.checked_sub(1).map(|at| &runs[at]), |text| {
        text.chars().next_back()
    });
    let after = next(runs.get(at + 1), |text| text.chars().next());
    if before && run.text.starts_with(char::is_alphanumeric)
        || after && run.text.ends_with(char::is_alphanumeric)
    {
        return emphasis::Look::default();
    }
    emphasis::Look {
        bold: look.bold,
        italic: look.italic,
        strike: look.strike,
    }
}

/// Whether a target says more than the text that leads to it.
fn leads(shown: &str, target: &str) -> bool {
    let bare = target.strip_prefix("mailto:").unwrap_or(target);
    !shown.is_empty() && shown != target && shown != bare && !shown.contains('\n')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symbol_tables_cover_their_ranges() {
        assert_eq!(SYMBOL[0].chars().count(), 0x7f - 0x20);
        assert_eq!(SYMBOL[1].chars().count(), 0xff - 0xa0);
        assert_eq!(sign(Signs::Symbol, b'a'), 'α');
        assert_eq!(sign(Signs::Symbol, 0xb7), '•');
        assert_eq!(sign(Signs::Symbol, 0x10), char::REPLACEMENT_CHARACTER);
        assert_eq!(sign(Signs::Wingdings, 0xfc), '✓');
    }

    #[test]
    fn links_never_outgrow_the_room_for_text() {
        let links = ["http://a.org/".to_owned() + &"x".repeat(1_000)];
        let run = |link, text: &str| Run {
            text: text.to_owned(),
            look: Look {
                link,
                ..Look::default()
            },
        };
        let runs: Vec<Run> = (0..100)
            .flat_map(|_| [run(Some(0), "a"), run(None, " b ")])
            .collect();
        assert_eq!(prose(&runs, &links, 50_000), None);
        assert!(prose(&runs, &links, 200_000).is_some_and(|text| text.len() > 100_000));
        assert_eq!(prose(&runs[1..2], &links, 3).as_deref(), Some("b"));
    }

    #[test]
    fn hyperlinks_name_outside_targets() {
        assert_eq!(
            target(r#" HYPERLINK "http://a.org/x y" \o "tip" "#).as_deref(),
            Some("http://a.org/x y")
        );
        assert_eq!(
            target(r#"HYPERLINK "a.doc" \l "part""#).as_deref(),
            Some("a.doc#part")
        );
        assert_eq!(target(r#"HYPERLINK \l "_Toc1""#), None);
        assert_eq!(
            target(r#"HYPERLINK "..\\a\\b c.doc""#).as_deref(),
            Some(r"..\a\b c.doc")
        );
        assert_eq!(target(r#"PAGEREF _Toc1 \h"#), None);
    }
}
