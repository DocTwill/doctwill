//! Characters and runs of RTF text: code pages, symbol fonts, field
//! instructions and the marks of a run.
use doctwill_core::scripts::Script;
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
        77 => 10000,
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

/// Bytes of a code page as text. A page that is not known keeps ASCII and
/// marks every other byte; the second value says what went wrong.
pub(super) fn decode(page: u16, raw: &[u8]) -> (String, Option<String>) {
    if let Some(encoding) = codepage::to_encoding_no_replacement(page) {
        let (text, bad) = encoding.decode_without_bom_handling(raw);
        let problem = bad.then(|| format!("Some bytes are not valid in code page {page}"));
        return (text.into_owned(), problem);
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

/// The text of runs as Markdown: emphasis, raised and lowered text, struck
/// text and links. Marks never take the spaces at the edges of a run. None if
/// the text is longer than `room`.
pub(super) fn prose(runs: &[Run], links: &[String], room: usize) -> Option<String> {
    let mut out = String::new();
    let mut at = 0;
    while at < runs.len() {
        let link = runs[at].look.link;
        let end = at
            + runs[at..]
                .iter()
                .take_while(|run| run.look.link == link)
                .count();
        let mut label = String::new();
        let mut i = at;
        for group in runs[at..end].chunk_by(|one, two| one.look.weight() == two.look.weight()) {
            let whole = combined(group);
            let count = if whole.is_some() { group.len() } else { 1 };
            for part in group.chunks(count) {
                // Raised or lowered text next to a run keeps its own signs.
                let near = |other: &Run, run: &Run| other.look.script == run.look.script;
                let before = i.checked_sub(1).map(|i| &runs[i]);
                let before = before.filter(|other| near(other, &part[0]));
                i += count;
                let after = runs.get(i).filter(|other| near(other, &part[count - 1]));
                let before = before.and_then(|r| r.text.chars().last());
                let after = after.and_then(|r| r.text.chars().next());
                let run = whole.as_ref().unwrap_or(&part[0]);
                marked(&mut label, run, before, after);
            }
        }
        match link.and_then(|link| links.get(link)) {
            Some(target) if !label.trim().is_empty() => linked(&mut out, &label, target),
            _ => out.push_str(&label),
        }
        if out.len() > room {
            return None;
        }
        at = end;
    }
    Some(lines(&out))
}

/// Runs that are bold or italic alike as one, with the signs of the raised and lowered letters in it.
fn combined(group: &[Run]) -> Option<Run> {
    let look = group[0].look;
    let lines = || group.iter().any(|run| run.text.contains('\n'));
    if group.len() < 2 || look.weight() == (false, false, false) || lines() {
        return None;
    }
    let mut whole = String::new();
    for run in group {
        let look = Look {
            script: run.look.script,
            ..Look::default()
        };
        let text = run.text.clone();
        marked(&mut whole, &Run { text, look }, None, None);
    }
    let script = None;
    Some(Run {
        text: whole,
        look: Look { script, ..look },
    })
}

/// Append a run with its marks, unless they would split a word: `before`
/// and `after` are the signs next to the run.
fn marked(out: &mut String, run: &Run, before: Option<char>, after: Option<char>) {
    let look = run.look;
    let text = run.text.as_str();
    let core = text.trim();
    if core.is_empty() || !core.chars().any(char::is_alphanumeric) || core.contains('\n') {
        out.push_str(&run.scripted());
        return;
    }
    // Raised and lowered text keeps its signs, so that x² does not read x2.
    let [open, close] = look.script.map_or([""; 2], Script::marks);
    let joined = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    let inside = joined(before) && text.starts_with(char::is_alphanumeric)
        || joined(after) && text.ends_with(char::is_alphanumeric);
    let emphasis = match (look.bold, look.italic) {
        _ if inside => "",
        (true, true) => "***",
        (true, false) => "**",
        (false, true) => "*",
        (false, false) => "",
    };
    let strike = if look.strike && !inside { "~~" } else { "" };
    let start = text.len() - text.trim_start().len();
    out.push_str(&text[..start]);
    for sign in [strike, emphasis, open] {
        out.push_str(sign);
    }
    out.push_str(core);
    for sign in [close, emphasis, strike] {
        out.push_str(sign);
    }
    out.push_str(&text[start + core.len()..]);
}

/// A label with its target, or only the label when it shows the target.
fn linked(out: &mut String, label: &str, target: &str) {
    let shown = label.trim();
    let bare = target.strip_prefix("mailto:").unwrap_or(target);
    if shown == target || shown == bare || shown.contains('\n') {
        out.push_str(label);
        return;
    }
    let start = label.len() - label.trim_start().len();
    out.push_str(&label[..start]);
    out.push('[');
    for c in shown.chars() {
        if matches!(c, '[' | ']') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push_str("](");
    for c in target.chars() {
        match c {
            ' ' => out.push_str("%20"),
            '(' => out.push_str("%28"),
            ')' => out.push_str("%29"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out.push(')');
    out.push_str(&label[start + shown.len()..]);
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
