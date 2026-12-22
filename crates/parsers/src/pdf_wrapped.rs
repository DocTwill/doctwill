//! Words that the end of a line divides, in the text of the pages.
//!
//! Typesetting divides a long word at the end of a line with a hyphen, and
//! the lines are joined in the text: "decompo-" and "sition" stand as
//! "decompo-sition". A hyphen at the end of a line can also belong to the
//! word, as in "long-" and "term". The document decides where it can: the
//! hyphen stays when the word, or another form of it, stands with its hyphen
//! inside a line, and when the next word joins two words that share their end,
//! as "and" in "long- and short-term". It goes when the word stands somewhere
//! in one piece. Else it stays when both parts are words that stand alone in
//! the document, and goes when a part is no word of its own, like "sition".
use super::pdf_divided::known;
use super::pdf_furniture::{Row, rows};
use super::pdf_torn::shared;
use doctwill_core::Document;
use doctwill_pdf::layout::TextSpan;
use regex::Regex;
use std::borrow::Cow;
use std::collections::{BTreeSet, HashSet};
use std::ops::Range;
use std::sync::LazyLock;

/// Words to remember from one file. Past them nothing more is learnt.
const MAX_WORDS: usize = 200_000;
/// Letters on one side of a hyphen. A longer run is no word.
const MAX_LETTERS: usize = 40;
/// A gap of this many times the size of a line parts it into pieces, so that
/// columns side by side stay apart. A space between words is about a quarter,
/// at most half in a justified line; the space between two columns is often
/// little more than one.
const GUTTER: f32 = 0.75;
/// The next line of a piece stands below it within this many times its size.
const NEXT: f32 = 3.;
/// Lines of a page that are looked at. A page with more keeps its hyphens.
const MAX_ROWS: usize = 5_000;
/// Pieces after a piece of a line among which the next line below it is
/// sought: the rest of its line and the lines below, several pieces each.
const AHEAD: usize = 64;

const HYPHENS: [char; 3] = ['-', '\u{2010}', '\u{ad}'];

/// Letters, a hyphen and letters, inside a line.
static INSIDE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"([\p{L}\p{M}]+)[-\x{2010}]([\p{L}\p{M}]+)").unwrap());
/// Letters, a hyphen, perhaps one space, and letters, in the text.
static JOINED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"([\p{L}\p{M}]+)[-\x{2010}\x{ad}] ?([\p{L}\p{M}]+)").unwrap());
/// A word of letters.
static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\p{L}\p{M}]+").unwrap());

fn letter(c: char) -> bool {
    c.is_alphabetic() || unicode_mark(c)
}

/// A combining mark, which belongs to the letter before it.
fn unicode_mark(c: char) -> bool {
    matches!(c as u32, 0x0300..=0x036F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF)
}

/// Both parts of a divided word, in lower case, when both are words.
fn parts(left: &str, right: &str) -> Option<(String, String)> {
    let fits = |part: &str| (2..=MAX_LETTERS).contains(&part.chars().count());
    (fits(left) && fits(right)).then(|| (left.to_lowercase(), right.to_lowercase()))
}

/// The letters before the hyphen that ends a line, unless they follow another
/// hyphen: "meta-analy-" is more than a divided word.
fn end(text: &str) -> Option<&str> {
    let text = text.trim_end();
    let rest = text.strip_suffix(HYPHENS)?;
    let before = rest.trim_end_matches(letter);
    let left = &rest[before.len()..];
    (!left.is_empty() && !before.ends_with(HYPHENS)).then_some(left)
}

/// The letters that begin a line, unless a hyphen follows them.
fn start(text: &str) -> Option<&str> {
    let text = text.trim_start();
    let at = text.find(|c: char| !letter(c)).unwrap_or(text.len());
    let (right, after) = text.split_at(at);
    (!right.is_empty() && !after.starts_with(HYPHENS)).then_some(right)
}

/// One part of a line: the line is parted where its runs stand far apart.
struct Piece {
    text: String,
    x0: f32,
    x1: f32,
    y: f32,
    size: f32,
}

fn pieces(row: &Row) -> Vec<Piece> {
    let mut out: Vec<Piece> = Vec::new();
    let mut edge = f32::NEG_INFINITY;
    for s in &row.spans {
        let gap = s.bbox.x - edge;
        if out.is_empty() || gap > GUTTER * row.size {
            out.push(Piece {
                text: String::new(),
                x0: s.bbox.x,
                x1: s.bbox.x,
                y: row.y,
                size: row.size,
            });
        }
        let Some(piece) = out.last_mut() else {
            continue;
        };
        let spaced = gap > 0.15 * row.size || s.text.starts_with(char::is_whitespace);
        if !piece.text.is_empty() && spaced {
            piece.text.push(' ');
        }
        piece.text.push_str(s.text.trim());
        edge = s.bbox.x + s.bbox.width;
        piece.x1 = piece.x1.max(edge);
    }
    out
}

/// The non-blank run of the text around these bytes, without the tags of a
/// table next to it. A space can take more than one byte, as a space that does
/// not break does.
fn token(text: &str, at: Range<usize>) -> &str {
    let edge = |c: char| c.is_whitespace() || matches!(c, '<' | '>');
    let start = text[..at.start]
        .char_indices()
        .rfind(|(_, c)| edge(*c))
        .map_or(0, |(i, c)| i + c.len_utf8());
    let end = text[at.end..].find(edge).map_or(text.len(), |i| at.end + i);
    &text[start..end]
}

#[derive(Default)]
pub(super) struct Wrapped {
    /// The two parts of each word that the end of a line divides.
    divided: HashSet<(String, String)>,
    /// Words with a hyphen inside a line, in lower case.
    compounds: BTreeSet<String>,
}

impl Wrapped {
    /// Remember the words of a page that the end of a line divides, and the
    /// words that have a hyphen inside a line.
    pub fn read(&mut self, spans: &[TextSpan]) {
        if self.divided.len() + self.compounds.len() > MAX_WORDS {
            return;
        }
        let rows = rows(spans);
        if rows.len() > MAX_ROWS {
            return;
        }
        // From the top of the page, as the rows stand.
        let pieces: Vec<Piece> = rows.iter().flat_map(pieces).collect();
        for p in &pieces {
            for m in INSIDE.captures_iter(&p.text) {
                if let Some((left, right)) = parts(&m[1], &m[2]) {
                    self.compounds.insert(format!("{left}-{right}"));
                }
            }
        }
        for (i, p) in pieces.iter().enumerate() {
            let Some(left) = end(&p.text) else {
                continue;
            };
            // The nearest line below that shares some of the width of this
            // one, from its first piece under this one: a wide space can part
            // that line too.
            let below = pieces[i + 1..]
                .iter()
                .take(AHEAD)
                .take_while(|q| q.y >= p.y - NEXT * p.size)
                .filter(|q| q.y < p.y - 0.3 * p.size && q.x0 < p.x1 && q.x1 > p.x0)
                .max_by(|a, b| a.y.total_cmp(&b.y).then(b.x0.total_cmp(&a.x0)));
            let Some(right) = below.and_then(|q| start(&q.text)) else {
                continue;
            };
            if right.starts_with(char::is_lowercase)
                && let Some(word) = parts(left, right)
            {
                self.divided.insert(word);
            }
        }
    }

    /// The words of a text that the end of a line divides, with the place of the
    /// hyphen, where neither this place nor another form of the word decides.
    fn open(&self, text: &str) -> Vec<(String, String, Range<usize>)> {
        let mut out = Vec::new();
        for m in JOINED.captures_iter(text) {
            let (Some(all), Some(left), Some(right)) = (m.get(0), m.get(1), m.get(2)) else {
                continue;
            };
            let Some((l, r)) = parts(left.as_str(), right.as_str()) else {
                continue;
            };
            // Only a hyphen at the end of a line, before a small letter,
            // and never inside an address.
            let place = token(text, all.range());
            let address = ["://", "www.", "@", "/"].iter().any(|s| place.contains(s));
            if address
                || text[all.end()..].starts_with(HYPHENS)
                || text[..all.start()].ends_with(HYPHENS)
                || !self.divided.contains(&(l.clone(), r.clone()))
                || known(&self.compounds, &format!("{l}-{r}"))
                || shared(&text[right.start()..])
            {
                continue;
            }
            out.push((l, r, left.end()..right.start()));
        }
        out
    }

    /// Take the hyphen out of each divided word that the document does not
    /// show to have one.
    pub fn join(self, doc: &mut Document) {
        if self.divided.is_empty() {
            return;
        }
        let mut open = Vec::new();
        for block in &doc.blocks {
            let Some(text) = doc.content.get(block.start..block.end) else {
                continue;
            };
            let found = self.open(text).into_iter();
            open.extend(
                found.map(|(l, r, at)| (l, r, block.start + at.start..block.start + at.end)),
            );
        }
        if open.is_empty() {
            return;
        }
        // Which of their parts and wholes stand alone in the text, as words
        // that are no part of a word with a hyphen.
        let mut wanted: HashSet<String> = HashSet::new();
        for (l, r, _) in &open {
            wanted.extend([l.clone(), r.clone(), format!("{l}{r}")]);
        }
        let mut alone: HashSet<String> = HashSet::new();
        let mut count = |text: &str| {
            for word in WORD.find_iter(text).map(|m| m.as_str()) {
                let lower = word.chars().flat_map(char::to_lowercase).eq(word.chars());
                let word = if lower {
                    Cow::Borrowed(word)
                } else {
                    Cow::Owned(word.to_lowercase())
                };
                if wanted.contains(word.as_ref()) && !alone.contains(word.as_ref()) {
                    alone.insert(word.into_owned());
                }
            }
        };
        let mut from = 0;
        for m in JOINED.find_iter(&doc.content) {
            count(&doc.content[from..m.start()]);
            from = m.end();
        }
        count(&doc.content[from..]);
        open.retain(|(l, r, _)| {
            alone.contains(&format!("{l}{r}")) || !(alone.contains(l) && alone.contains(r))
        });
        let (words, cuts): (HashSet<_>, Vec<_>) =
            open.into_iter().map(|(l, r, at)| ((l, r), at)).unzip();
        super::pdf_divided::cut(doc, cuts);
        // A table holds the words of its cells a second time.
        for table in &mut doc.tables {
            let cells = table.cells.iter_mut().flatten().map(|cell| &mut cell.text);
            for text in table.headers.iter_mut().chain(cells) {
                for (l, r, at) in self.open(text).into_iter().rev() {
                    if words.contains(&(l, r)) {
                        text.replace_range(at, "");
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use doctwill_core::{Builder, Format, Kind, Source, Table, TableCell};
    use doctwill_pdf::geometry::Rect;

    fn run(x: f32, y: f32, text: &str) -> TextSpan {
        TextSpan {
            text: text.into(),
            bbox: Rect {
                x,
                y,
                width: 5. * text.chars().count() as f32,
                height: 10.,
            },
            font_size: 10.,
            ..Default::default()
        }
    }

    /// Lines of size 10, twelve points apart from 700 down, in one column at
    /// 72 or in two columns at 72 and 320.
    fn page(lines: &[&str], columns: usize) -> Vec<TextSpan> {
        let rows = lines.len().div_ceil(columns);
        let mut spans = Vec::new();
        for (i, line) in lines.iter().enumerate() {
            let x = if i < rows { 72. } else { 320. };
            let y = 700. - 12. * (i % rows) as f32;
            spans.push(run(x, y, line));
        }
        spans
    }

    fn read(lines: &[&str], columns: usize, text: &str) -> String {
        joined(&page(lines, columns), text)
    }

    fn joined(spans: &[TextSpan], text: &str) -> String {
        let mut wrapped = Wrapped::default();
        wrapped.read(spans);
        let path = std::path::Path::new("a.pdf");
        let mut out = Builder::new(path, Format::Pdf, &[], Default::default()).unwrap();
        for paragraph in text.split("\n\n") {
            out.block(paragraph, Kind::Text, Source::Page { page: 1 }, None)
                .unwrap();
        }
        let mut doc = out.doc;
        wrapped.join(&mut doc);
        let blocks: Vec<&str> = doc
            .blocks
            .iter()
            .map(|b| &doc.content[b.start..b.end])
            .collect();
        assert_eq!(blocks.join("\n\n"), doc.content.trim_end());
        doc.content.trim_end().to_string()
    }

    #[test]
    fn a_word_divided_at_the_end_of_a_line_is_joined() {
        let lines = ["At the same time, decompo-", "sition gases rise."];
        let text = "At the same time, decompo-sition gases rise.";
        assert_eq!(
            read(&lines, 1, text),
            "At the same time, decomposition gases rise."
        );
        // Also when a space was put between the parts.
        let text = "At the same time, decompo- sition gases rise.";
        assert_eq!(
            read(&lines, 1, text),
            "At the same time, decomposition gases rise."
        );
    }

    #[test]
    fn a_space_that_does_not_break_comes_before_the_word() {
        let lines = ["Le\u{a0}décompo-", "sition des gaz."];
        let text = "Le\u{a0}décompo- sition des gaz.";
        assert_eq!(read(&lines, 1, text), "Le\u{a0}décomposition des gaz.");
        let lines = ["Voir\u{3000}http://example.org/décompo-", "sition ici."];
        let text = "Voir\u{3000}http://example.org/décompo-sition ici.";
        assert_eq!(read(&lines, 1, text), text);
    }

    #[test]
    fn the_word_goes_on_at_the_start_of_the_next_line() {
        // A wide space parts the next line in two pieces, and both stand
        // under the divided word.
        let spans = [
            run(72., 700., "In the long course of the decompo-"),
            run(72., 688., "sition"),
            run(130., 688., "and growth of the parts"),
        ];
        let text = "In the long course of the decompo- sition and growth of the parts";
        assert_eq!(
            joined(&spans, text),
            "In the long course of the decomposition and growth of the parts"
        );
    }

    #[test]
    fn the_hyphen_of_a_compound_stays() {
        // The document writes the word with its hyphen inside a line.
        let lines = [
            "Each long-term plan holds a long-",
            "term goal and the means.",
        ];
        let text = "Each long-term plan holds a long-term goal and the means.";
        assert_eq!(read(&lines, 1, text), text);
        // Both parts are words of their own.
        let lines = ["The term is long and the plan is long-", "term in all."];
        let text = "The term is long and the plan is long-term in all.";
        assert_eq!(read(&lines, 1, text), text);
        // A capital letter after the hyphen begins a name.
        let lines = ["The house of Saxe-", "Coburg stood."];
        let text = "The house of Saxe-Coburg stood.";
        assert_eq!(read(&lines, 1, text), text);
        // Another form of the word has its hyphen inside a line, which
        // outweighs the word in one piece.
        let lines = [
            "A web-server counts. These webservers and web-",
            "servers are new.",
        ];
        let text = "A web-server counts. These webservers and web-servers are new.";
        assert_eq!(read(&lines, 1, text), text);
        // Two words share their end.
        let lines = ["The leftand stays. Both left-", "and right-hand sides."];
        let text = "The leftand stays. Both left- and right-hand sides.";
        assert_eq!(read(&lines, 1, text), text);
    }

    #[test]
    fn the_word_in_one_piece_decides() {
        // "over" and "all" stand alone, but so does "overall".
        let lines = [
            "The overall cost is over the plan, all told, and over-",
            "all it is high.",
        ];
        let text = "The overall cost is over the plan, all told, and over-all it is high.";
        assert_eq!(
            read(&lines, 1, text),
            "The overall cost is over the plan, all told, and overall it is high."
        );
    }

    #[test]
    fn only_a_hyphen_at_the_end_of_a_line() {
        // The same letters with a hyphen inside a line are a word of their own.
        let lines = ["A well-known decompo-sition stays here", "and ends."];
        let text = "A well-known decompo-sition stays here and ends.";
        assert_eq!(read(&lines, 1, text), text);
        // A line in the other column is not the next line.
        let lines = [
            "The left column ends with decompo-",
            "Second line on the left.",
            "sition of the right column.",
            "More of the right column.",
        ];
        let text = "The left column ends with decompo-sition of the right column.";
        assert_eq!(read(&lines, 2, text), text);
        // A web address keeps its hyphens.
        let lines = ["See http://example.org/decompo-", "sition for more."];
        let text = "See http://example.org/decompo-sition for more.";
        assert_eq!(read(&lines, 1, text), text);
        // Nothing for one letter, or for the parts of a longer compound.
        let lines = ["Write an e-", "mail on the meta-analy-", "sis today."];
        let text = "Write an e-mail on the meta-analy-sis today.";
        assert_eq!(read(&lines, 1, text), text);
    }

    #[test]
    fn columns_side_by_side_divide_their_own_words() {
        let lines = [
            "In the left column a decompo-",
            "sition happens at the end.",
            "In the right column a propor-",
            "tion follows the line.",
        ];
        let text = "In the left column a decompo-sition happens at the end.\n\nIn the right column a propor-tion follows the line.";
        assert_eq!(
            read(&lines, 2, text),
            "In the left column a decomposition happens at the end.\n\nIn the right column a proportion follows the line."
        );
    }

    #[test]
    fn columns_a_little_more_than_a_space_apart() {
        // Two columns twelve points apart, in lines of size 10.
        let left = [
            "In the left column a decompo-",
            "sition happens at the end.",
        ];
        let right = ["In the right column a propor-", "tion follows the line."];
        let mut spans = Vec::new();
        for (i, (l, r)) in left.iter().zip(right).enumerate() {
            let y = 700. - 12. * i as f32;
            spans.push(run(72., y, l));
            spans.push(run(72. + 5. * 29. + 12., y, r));
        }
        let text = "In the left column a decompo-sition happens at the end.\n\nIn the right column a propor-tion follows the line.";
        assert_eq!(
            joined(&spans, text),
            "In the left column a decomposition happens at the end.\n\nIn the right column a proportion follows the line."
        );
    }

    #[test]
    fn the_words_of_a_table_are_joined_in_its_cells_too() {
        let mut wrapped = Wrapped::default();
        wrapped.read(&page(&["A decompo-", "sition of"], 1));
        let path = std::path::Path::new("a.pdf");
        let mut out = Builder::new(path, Format::Pdf, &[], Default::default()).unwrap();
        out.block(
            "| decompo-sition |",
            Kind::Table,
            Source::Page { page: 1 },
            None,
        )
        .unwrap();
        out.block(
            "<tr><td>decompo-sition</td><td>x</td></tr>",
            Kind::Table,
            Source::Page { page: 1 },
            None,
        )
        .unwrap();
        out.block(
            "A decompo-sition of",
            Kind::Text,
            Source::Page { page: 1 },
            None,
        )
        .unwrap();
        let mut doc = out.doc;
        let mut cells = vec![TableCell::single(1, 1, "a decompo-sition")];
        cells.push(TableCell::single(1, 2, "a propor-tion"));
        doc.tables.push(Table {
            source: Source::Page { page: 1 },
            start_block: 0,
            end_block: 1,
            rows: 1,
            columns: 2,
            headers: vec!["decompo-sition".into()],
            header_rows: vec![1],
            header_table: None,
            merges: Vec::new(),
            range: None,
            cells: Some(cells),
            parent_cell: None,
        });
        wrapped.join(&mut doc);
        assert!(doc.content.contains("| decomposition |"));
        assert!(doc.content.contains("<td>decomposition</td>"));
        assert!(doc.content.contains("A decomposition of"));
        assert_eq!(doc.tables[0].headers, ["decomposition"]);
        let cells: Vec<_> = doc.tables[0].cells.iter().flatten().collect();
        assert_eq!(cells[0].text, "a decomposition");
        // No line of the page ends with this one.
        assert_eq!(cells[1].text, "a propor-tion");
        let last = doc.blocks.last().unwrap();
        assert_eq!(&doc.content[last.start..last.end], "A decomposition of");
    }

    #[test]
    fn odd_runs_do_no_harm() {
        let mut wrapped = Wrapped::default();
        let mut spans = page(&["-", "- -", "ab-", "", "x"], 1);
        spans.push(TextSpan {
            text: "nan-".into(),
            bbox: Rect {
                x: f32::NAN,
                y: f32::INFINITY,
                width: 0.,
                height: 0.,
            },
            font_size: 0.,
            ..Default::default()
        });
        wrapped.read(&spans);
        wrapped.read(&[]);
        let path = std::path::Path::new("a.pdf");
        let mut doc = Builder::new(path, Format::Pdf, &[], Default::default())
            .unwrap()
            .doc;
        wrapped.join(&mut doc);
        assert!(doc.content.is_empty());
    }
}
