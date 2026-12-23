//! Modified by DocTwill: which words in typewriter letters are a program.
//!
//! A letter, a bill or a whole book can be set in typewriter letters, and a font with letters of many
//! widths can claim to have a single one. What tells a program from such a text are its signs: a
//! sentence has hardly any brackets, "=", "_" or "#".

use super::paragraphs::{Place, Turn};
use crate::layout::TextSpan;
use crate::pipeline::OrderedTextSpan;
use std::collections::HashSet;

/// A program has one of its signs in so many letters, or more of them.
const RICH: usize = 20;
/// The letters that a line of a program has at most.
const LINE: usize = 80;

/// What the words of a text look like, without the addresses, which have signs of their own.
#[derive(Clone, Copy, Debug, Default)]
struct Words {
    letters: usize,
    /// The signs of a program among them. A row of one sign is a line.
    signs: usize,
    /// Whether one of them is made of letters.
    any: bool,
}

/// Whether a word is the address of a page or a person.
fn address(word: &str) -> bool {
    let start = word.trim_start_matches(['"', '\'', '(', '<', '[']);
    let scheme = start.split_once("://").map(|(scheme, _)| scheme);
    let person = word.split_once('@').is_some_and(|(name, host)| {
        name.ends_with(char::is_alphanumeric) && host.starts_with(char::is_alphanumeric)
    });
    person
        || start.starts_with("www.")
        || scheme.is_some_and(|scheme| scheme.chars().all(char::is_alphabetic))
}

/// Whether a word is the number of a note or of a source in square brackets, as in "[12],".
fn note(word: &str) -> bool {
    let number = word.trim_end_matches(|c: char| c != ']' && c.is_ascii_punctuation());
    let number = number.strip_prefix('[').and_then(|n| n.strip_suffix(']'));
    number.is_some_and(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()))
}

impl Words {
    fn add(&mut self, text: &str) {
        let words = text.split_whitespace();
        for word in words.filter(|word| !address(word) && !note(word)) {
            let (mut letters, mut alphabetic) = (0, 0);
            let mut before = ' ';
            let mut chars = word.chars().peekable();
            while let Some(c) = chars.next() {
                let sign = match c {
                    '(' => before.is_alphabetic(),
                    // Somebody speaks in a text. A program has its quotation marks beside other signs.
                    '"' => {
                        "=:([{".contains(before)
                            || chars.peek().is_some_and(|&next| "=:)]}".contains(next))
                    }
                    _ => "{}[]<>=_\\|^~;*&#$+%".contains(c),
                };
                self.signs += usize::from(sign && c != before);
                alphabetic += usize::from(c.is_alphabetic());
                letters += 1;
                before = c;
            }
            // An option of a command, as in "ls -l" and "git push --force".
            let option = word.trim_start_matches('-');
            let option = option.len() < word.len() && option.starts_with(char::is_alphabetic);
            self.signs += usize::from(option);
            self.any |= alphabetic > 1 && 2 * alphabetic > letters;
            self.letters += letters;
        }
    }

    fn join(&mut self, more: Self) {
        self.letters += more.letters;
        self.signs += more.signs;
        self.any |= more.any;
    }

    fn program(&self) -> bool {
        self.any && self.signs > 1 && self.signs * RICH >= self.letters
    }
}

/// Some runs in typewriter letters, up to a wide space or a text in other letters.
struct Stretch {
    from: usize,
    to: usize,
    words: Words,
    /// No text in other letters stands between the stretch before it and this one.
    follows: bool,
    /// A tag of the file calls a part of it a program.
    tagged: bool,
}

/// The programs of a page.
#[derive(Default)]
pub(super) struct Programs {
    /// For each run whether it belongs to a program or to a command.
    own: Vec<bool>,
    /// Where the lines of the program begin that a run belongs to.
    edges: Vec<Edge>,
}

#[derive(Clone, Copy, Default)]
struct Edge {
    left: f32,
    /// How wide its letters are, and whether each of them is.
    wide: f32,
    even: bool,
}

/// The most blanks before a line, or between two words of it.
const BLANKS: f32 = 200.;

impl Programs {
    pub(super) fn of(spans: &[&OrderedTextSpan], places: &[Option<Place>]) -> Self {
        let own = programs(spans, places);
        let edges = edges(spans, &own);
        Self { own, edges }
    }

    pub(super) fn has(&self, run: usize) -> bool {
        self.own.get(run).is_some_and(|own| *own)
    }

    /// How many letters of the program have room before a run.
    pub(super) fn indent(&self, spans: &[&OrderedTextSpan], run: usize) -> usize {
        let edge = self.edges.get(run).filter(|_| self.has(run));
        edge.map_or(0, |edge| {
            let blanks = (begins(&spans[run].span, edge.wide) - edge.left) / edge.wide;
            blanks.round().clamp(0., BLANKS) as usize
        })
    }

    /// The same for a run behind another one on its line. None if the letters are not as wide as each
    /// other, since their number does not tell their place then.
    pub(super) fn column(&self, spans: &[&OrderedTextSpan], run: usize) -> Option<usize> {
        let edge = self.edges.get(run).filter(|edge| edge.even);
        edge.map(|_| self.indent(spans, run))
    }
}

/// Where the first letter of a run stands. Blanks can stand before it.
fn begins(span: &TextSpan, wide: f32) -> f32 {
    let blanks = span.text.chars().take_while(|c| c.is_whitespace()).count();
    if blanks == 0 {
        return span.bbox.x;
    }
    let place = span.char_x_offsets.get(blanks).copied();
    place.unwrap_or(span.bbox.x + blanks as f32 * wide)
}

/// Where the lines of the program begin that each run belongs to. A program ends where another text or
/// the next column begins.
fn edges(spans: &[&OrderedTextSpan], own: &[bool]) -> Vec<Edge> {
    let mut edges = vec![Edge::default(); own.len()];
    let mut from = 0;
    while from < own.len() {
        if !own[from] {
            from += 1;
            continue;
        }
        let (mut to, mut last) = (from, spans[from].span.bbox.y);
        while to < own.len() {
            let span = &spans[to].span;
            let blank = span.text.trim().is_empty();
            if !own[to] && !blank || span.bbox.y > last + 0.5 * span.font_size {
                break;
            }
            last = if blank { last } else { span.bbox.y };
            to += 1;
        }
        let runs = || spans[from..to].iter().map(|s| &s.span);
        let runs = || runs().filter(|s| !s.text.trim().is_empty());
        let letters: usize = runs().map(|s| s.text.chars().count()).sum();
        let wide = runs().map(|s| s.bbox.width).sum::<f32>() / letters.max(1) as f32;
        let wide = wide.max(0.1);
        // Each run has the same width for a letter, whatever its size and its blanks are.
        let same = |s: &TextSpan| {
            let own = s.bbox.width / s.text.chars().count() as f32;
            (own - wide).abs() < 0.05 * wide && s.typewritten()
        };
        let edge = Edge {
            left: runs().map(|s| begins(s, wide)).fold(f32::MAX, f32::min),
            wide,
            even: runs().all(same),
        };
        edges[from..to].fill(edge);
        from = to.max(from + 1);
    }
    edges
}

/// The runs in typewriter letters that belong to a program, or to a command.
fn programs(spans: &[&OrderedTextSpan], places: &[Option<Place>]) -> Vec<bool> {
    let mut stretches: Vec<Stretch> = Vec::new();
    let mut follows = false;
    for (i, s) in spans.iter().enumerate() {
        if !s.span.is_monospace {
            follows &= s.span.text.trim().is_empty();
            continue;
        }
        let far = places[i].is_some_and(|place| place.turn == Turn::Far);
        if !follows || far {
            stretches.push(Stretch {
                from: i,
                to: i,
                words: Words::default(),
                follows,
                tagged: false,
            });
        }
        if let Some(stretch) = stretches.last_mut() {
            stretch.to = i + 1;
            stretch.words.add(&s.span.text);
            stretch.tagged |= s.preformatted;
        }
        follows = true;
    }
    if stretches.is_empty() {
        return Vec::new();
    }
    let mut page = Words::default();
    stretches.iter().for_each(|s| page.join(s.words));
    let page = page.program();
    let mut known: Vec<bool> = (stretches.iter())
        .map(|s| page || s.tagged || s.words.program())
        .collect();
    // Beside text in other letters, a page has its commands and listings in the letters of its programs.
    // They can be without signs, as "mill start" is, but not without words, as the measures of a drawing.
    let letters = |typed: bool| -> usize {
        let own = spans.iter().filter(|s| s.span.is_monospace == typed);
        own.map(|s| s.span.text.trim().len()).sum()
    };
    if known.contains(&true) && 3 * letters(false) >= letters(true) {
        let font = |s: &Stretch| spans[s.from].span.font_name.as_str();
        let own = stretches.iter().zip(&known).filter(|(_, known)| **known);
        let own: HashSet<&str> = own.map(|(s, _)| font(s)).collect();
        for (stretch, known) in stretches.iter().zip(&mut known) {
            *known |= stretch.words.any && own.contains(font(stretch));
        }
    }
    let mut out = vec![false; spans.len()];
    for (n, stretch) in stretches.iter().enumerate() {
        // A line without signs between two others of a program.
        let between = || {
            let next = stretches.get(n + 1);
            let next = next.is_some_and(|next| next.follows && known[n + 1]);
            stretch.follows && known[n - 1] && next && stretch.words.letters <= LINE
        };
        if known[n] || between() {
            out[stretch.from..stretch.to].fill(true);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_is_rich_in_signs() {
        let program = |text: &str| {
            let mut words = Words::default();
            words.add(text);
            words.program()
        };
        assert!(program("for (i = 0; i < n; i++) { sum += a[i]; }"));
        assert!(program("curl -v -u miller:wheel https://example.org/mill"));
        assert!(program("MILL_URL=https://example.org/mill"));
        assert!(program("{\"name\": \"The Lower Mill\", \"wheels\": 2}"));
        assert!(!program(
            "\"The ice broke in the night,\" she said. \"It was loud (and near); nobody is hurt.\" \
             He asked: \"Where is the miller?\""
        ));
        // Lines, addresses and a sum are no signs of a program.
        assert!(!program(
            "Flour ........ 12 ________ the_lower_mill@example.org"
        ));
        assert!(!program(
            "(https://example.org/mill?wheel=1&corn=2#top) www.example.org/a_b_c"
        ));
        assert!(!program("10 < 12 + 4"));
        assert!(!program(
            "[118] Ibidem, p. 12. [119] Ibidem. See also [4], [7]."
        ));
        assert!(program("wheel[0] = corn[1]; wheel[1] = corn[2];"));
    }
}
