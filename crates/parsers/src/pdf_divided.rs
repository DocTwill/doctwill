//! Words of captions that the end of a line divides.
//!
//! The hyphen of "concomi-" at the end of a line can belong to the word or
//! only divide it. The file decides: the hyphen goes if the word also stands
//! somewhere in one piece, and never inside a line with a hyphen.
use super::pdf_sheet::Sheet;
use doctwill_core::Document;
use std::{
    collections::{BTreeSet, HashSet},
    ops::{Bound, Range},
};

/// Words to remember from one file. Past them nothing is joined.
const MAX_WORDS: usize = 200_000;
/// Letters on one side of a hyphen.
const MAX_LETTERS: usize = 40;

pub const HYPHENS: [char; 3] = ['-', '\u{2010}', '\u{ad}'];

/// The word that begins here.
fn first(text: &str) -> &str {
    let end = text.find(|c: char| !c.is_alphabetic());
    &text[..end.unwrap_or(text.len())]
}

/// The word that ends here.
fn last(text: &str) -> &str {
    let rest = text.trim_end_matches(char::is_alphabetic);
    &text[rest.len()..]
}

/// Both parts of a word as they stand inside a line.
fn compound(left: &str, right: &str) -> Option<String> {
    let short = |part: &str| (1..=MAX_LETTERS).contains(&part.chars().count());
    (short(left) && short(right)).then(|| format!("{left}-{right}").to_lowercase())
}

/// A hyphen at the end of a line in the text of a block, with the space and
/// the marks behind it.
struct Place {
    block: usize,
    at: Range<usize>,
    word: String,
}

impl Place {
    /// The block still shows the divided word at this place. A later step can
    /// have written another text, and then nothing may be cut out of it.
    fn shown(&self, doc: &Document) -> Option<()> {
        let block = doc.blocks.get(self.block)?;
        let text = doc.content.get(block.start..block.end)?;
        let gap = text.get(self.at.clone())?;
        let word = compound(last(&text[..self.at.start]), first(&text[self.at.end..]))?;
        (gap.starts_with(HYPHENS) && word == self.word).then_some(())
    }
}

#[derive(Default)]
pub struct Divided {
    /// Words with a hyphen inside a line.
    compounds: BTreeSet<String>,
    places: Vec<Place>,
}

impl Divided {
    /// A graphic inserted before a caption moves the whole block.
    pub fn reindex(&mut self, first: usize, indices: &[usize]) {
        for place in self
            .places
            .iter_mut()
            .rev()
            .take_while(|p| p.block >= first)
        {
            place.block = indices[place.block - first];
        }
    }

    /// Remember the words of a page that have a hyphen inside a line.
    pub fn read(&mut self, sheet: &Sheet) {
        let lines = sheet.frames.iter().flat_map(|f| &f.lines);
        for cell in lines.flat_map(|l| &l.cells) {
            for (at, hyphen) in cell.text.match_indices(HYPHENS) {
                let (left, right) = (&cell.text[..at], &cell.text[at + hyphen.len()..]);
                if self.compounds.len() <= MAX_WORDS {
                    self.compounds.extend(compound(last(left), first(right)));
                }
            }
        }
    }

    /// A line of a caption ends in this gap between two letters of a block.
    pub fn note(&mut self, block: usize, text: &str, at: Range<usize>) {
        let Some(gap) = text[at.clone()].strip_prefix(HYPHENS) else {
            return;
        };
        // Nothing but a space, or the marks of one style that ends and begins.
        let mut marks = gap.split_whitespace();
        let plain = match (marks.next(), marks.next(), marks.next()) {
            (None, ..) => true,
            (Some(a), Some(b), None) => a == b && a.bytes().all(|c| c == b'*'),
            _ => false,
        };
        let (before, after) = (&text[..at.start], &text[at.end..]);
        let (left, right) = (last(before), first(after));
        // "meta-analy-" is more than a divided word, and so is "up-to-date".
        let part = before[..before.len() - left.len()].ends_with(HYPHENS)
            || after[right.len()..].starts_with(HYPHENS);
        let long = |word: &str| word.chars().nth(1).is_some();
        if plain && !part && long(left) && long(right) && right.starts_with(char::is_lowercase) {
            let word = compound(left, right).filter(|_| self.places.len() <= MAX_WORDS);
            self.places
                .extend(word.map(|word| Place { block, at, word }));
        }
    }

    fn known(&self, word: &str) -> bool {
        known(&self.compounds, word)
    }

    /// Put the words together that the file also writes in one piece.
    pub fn join(mut self, doc: &mut Document) {
        let mut places = std::mem::take(&mut self.places);
        places.retain(|p| !self.known(&p.word) && p.shown(doc).is_some());
        if places.is_empty() || places.len().max(self.compounds.len()) > MAX_WORDS {
            return;
        }
        let whole = |p: &Place| p.word.replace('-', "");
        let wanted: HashSet<String> = places.iter().map(whole).collect();
        let words = doc.content.split(|c: char| !c.is_alphabetic());
        let words = words.filter(|w| w.len() >= 4).map(str::to_lowercase);
        let found: HashSet<String> = words.filter(|w| wanted.contains(w)).collect();
        places.retain(|p| found.contains(&whole(p)));
        let cuts: Vec<Range<usize>> = places
            .iter()
            .map(|p| {
                let start = doc.blocks[p.block].start;
                start + p.at.start..start + p.at.end
            })
            .collect();
        cut(doc, cuts);
    }
}

/// The word has its hyphen inside a line too, or a form of it like
/// "web-server" for "web-servers". Words and compounds are in lower case.
pub(super) fn known(compounds: &BTreeSet<String>, word: &str) -> bool {
    let from = (Bound::Included(word), Bound::Unbounded);
    let longer = compounds.range::<str, _>(from).next();
    let right = word.find('-').map_or(0, |i| i + 1);
    let mut ends = word[right..].char_indices().skip(3);
    longer.is_some_and(|w| w.starts_with(word))
        || ends.any(|(i, _)| compounds.contains(&word[..right + i]))
}

/// Take these ranges of bytes out of the text, and move the blocks with it.
pub(super) fn cut(doc: &mut Document, cuts: Vec<Range<usize>>) {
    replace(doc, cuts.into_iter().map(|cut| (cut, "")).collect());
}

/// Write other words for these ranges of bytes of the text, and move the blocks with
/// it. None of them crosses the edge of a block. If two of them overlap, the text stays as
/// it is: without one of the two, a part of a word that moves could be lost.
pub(super) fn replace(doc: &mut Document, mut edits: Vec<(Range<usize>, &str)>) {
    if edits.is_empty() {
        return;
    }
    edits.sort_by_key(|(at, _)| at.start);
    edits.dedup();
    if edits.windows(2).any(|two| two[1].0.start < two[0].0.end) {
        return;
    }
    let text = std::mem::take(&mut doc.content);
    let (mut from, mut moved) = (0, vec![0]);
    for (at, new) in &edits {
        doc.content.push_str(&text[from..at.start]);
        doc.content.push_str(new);
        from = at.end;
        moved.push(doc.content.len() as isize - from as isize);
    }
    doc.content.push_str(&text[from..]);
    for block in &mut doc.blocks {
        for edge in [&mut block.start, &mut block.end] {
            let by = moved[edits.partition_point(|(at, _)| at.start < *edge)];
            *edge = edge.saturating_add_signed(by);
        }
    }
}

const SOFT: char = '\u{ad}';

fn two_letters(mut text: impl Iterator<Item = char>) -> bool {
    let mut letter = || text.next().is_some_and(char::is_alphabetic);
    letter() && letter()
}

/// The soft hyphens inside a word: two letters on each side, the next one small.
fn in_words(text: &str) -> Vec<Range<usize>> {
    let all = text.match_indices(SOFT);
    all.map(|(at, _)| at..at + SOFT.len_utf8())
        .filter(|at| {
            let (before, after) = (&text[..at.start], &text[at.end..]);
            after.starts_with(char::is_lowercase)
                && two_letters(after.chars())
                && two_letters(before.chars().rev())
        })
        .collect()
}

/// A soft hyphen that joins no word was printed, so it is a hyphen: at the end of a
/// line whose next line is not the rest of the word, and inside "603\u{ad}862". Where
/// the soft ones `divide` words, one inside a word is taken out.
pub(super) fn print_soft_hyphens(doc: &mut Document, divide: bool) {
    if divide {
        let places = in_words(&doc.content);
        cut(doc, places);
    }
    let places: Vec<usize> = doc.content.match_indices(SOFT).map(|(at, _)| at).collect();
    if !places.is_empty() {
        doc.content = doc.content.replace(SOFT, "-");
    }
    // Each place before an edge is one byte shorter now.
    for block in doc.blocks.iter_mut().filter(|_| !places.is_empty()) {
        for edge in [&mut block.start, &mut block.end] {
            *edge -= places.partition_point(|at| at < edge) * (SOFT.len_utf8() - 1);
        }
    }
    for table in &mut doc.tables {
        let cells = table.cells.iter_mut().flatten().map(|cell| &mut cell.text);
        let texts = table.headers.iter_mut().chain(cells);
        for text in texts.filter(|text| text.contains(SOFT)) {
            for at in in_words(text).into_iter().rev().filter(|_| divide) {
                text.replace_range(at, "");
            }
            *text = text.replace(SOFT, "-");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use doctwill_core::{Builder, Format, Kind, Source};

    fn divided(inside: &[&str]) -> Divided {
        Divided {
            compounds: inside.iter().map(|w| (*w).to_owned()).collect(),
            places: Vec::new(),
        }
    }

    #[test]
    fn words_beside_a_hyphen() {
        assert_eq!(last("with concomi"), "concomi");
        assert_eq!(first("tant, then"), "tant");
        assert_eq!((last("COVID 19"), first(" x")), ("", ""));
        assert_eq!(compound("Web", "servers").as_deref(), Some("web-servers"));
        assert_eq!(compound("", "servers"), None);
        assert_eq!(compound(&"a".repeat(41), "servers"), None);
    }

    #[test]
    fn ranges_that_overlap_change_nothing() {
        let read = |edits: Vec<(Range<usize>, &str)>| {
            let path = std::path::Path::new("a.pdf");
            let mut out = Builder::new(path, Format::Pdf, &[], Default::default()).unwrap();
            let page = Source::Page { page: 1 };
            out.block("mation infor-", Kind::Text, page, None).unwrap();
            replace(&mut out.doc, edits);
            let block = &out.doc.blocks[0];
            out.doc.content[block.start..block.end].to_string()
        };
        // The blank between the two words belongs to one of them.
        assert_eq!(read(vec![(0..7, ""), (6..13, "")]), "mation infor-");
        assert_eq!(read(vec![(6..13, ""), (0..0, "infor")]), "information");
    }

    #[test]
    fn a_hyphen_inside_a_line_belongs_to_the_word() {
        let words = divided(&["web-server", "ground-glass", "co-op"]);
        for word in ["web-server", "web-servers", "ground-gla"] {
            assert!(words.known(word), "{word}");
        }
        for word in ["web-sites", "concomi-tant", "co-operation", "ground-less"] {
            assert!(!words.known(word), "{word}");
        }
    }

    #[test]
    fn only_a_divided_word_is_noted() {
        for (text, count) in [
            ("with concomi-tant changes", 1),
            ("with concomi- tant changes", 1),
            ("with **concomi-** **tant** changes", 1),
            ("with **concomi-** *tant* changes", 0),
            ("with concomi. tant changes", 0),
            ("a meta-analy-tic view", 0),
            ("the X-ray", 0),
            ("the Curie-Weiss law", 0),
        ] {
            let mut words = divided(&[]);
            let from = text.rfind(['-', '.']).unwrap();
            let to = from + text[from..].find(char::is_alphabetic).unwrap();
            words.note(0, text, from..to);
            assert_eq!(words.places.len(), count, "{text}");
        }
    }

    #[test]
    fn a_place_in_a_text_that_was_not_used_cuts_nothing() {
        let noted = "The increas-ing share (0.5-0.95)";
        let from = noted.find('-').unwrap();
        for (shown, wanted) in [
            (noted, "The increasing share (0.5-0.95)"),
            // Another repair moved the line, or gave the block another text.
            (
                "Share of 0.95 of increas-ing",
                "Share of 0.95 of increas-ing",
            ),
            ("The increase (0.95)", "The increase (0.95)"),
            ("Anteil öööööööööö", "Anteil öööööööööö"),
            ("Short", "Short"),
        ] {
            let path = std::path::Path::new("a.pdf");
            let mut out = Builder::new(path, Format::Pdf, &[], Default::default()).unwrap();
            for text in [shown, "An increasing share"] {
                out.block(text, Kind::Text, Source::Page { page: 1 }, None)
                    .unwrap();
            }
            let mut words = divided(&[]);
            words.note(0, noted, from..from + 1);
            assert_eq!(words.places.len(), 1);
            words.join(&mut out.doc);
            let block = &out.doc.blocks[0];
            assert_eq!(&out.doc.content[block.start..block.end], wanted);
        }
    }
}
