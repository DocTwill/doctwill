//! Recover text on complex pages where layout analysis discarded painted labels.
//! This path has no dependency on a CLI, the evaluation corpus or a Python parser.
use super::{
    pdf::{links, paint},
    pdf_held::{Prepared, prepare},
    pdf_second::Reader,
};
use doctwill_core::letters::Letter;
use doctwill_pdf::{
    PdfDocument, QuickMap, QuickSet, layout::TextSpan, optional_content::compute_default_off_ocgs,
};
// Only choose complete text views. Never guess at a digit or join values
// in unrelated cells to make a longer number.
#[derive(Default)]
pub struct NumberShape {
    pub digits: usize,
    pub isolated: usize,
    runs: usize,
    histogram: [usize; 10],
}
impl NumberShape {
    pub fn of(s: &str) -> Self {
        let mut shape = Self::default();
        for n in s
            .split(|c: char| !c.is_ascii_digit())
            .filter(|v| !v.is_empty())
        {
            shape.digits += n.len();
            shape.isolated += usize::from(n.len() == 1);
            shape.runs += 1;
            for b in n.bytes() {
                shape.histogram[(b - b'0') as usize] += 1;
            }
        }
        shape
    }
    pub fn fragmented_against(&self, other: &Self) -> bool {
        self.histogram == other.histogram
            && self.isolated >= other.isolated + 5
            && self.runs * 100 >= other.runs * 110
            && self.isolated * 3 >= other.isolated * 4
    }
}

/// Letters of Hebrew, Arabic and related scripts. The position of the glyphs
/// alone gives their words backwards.
pub fn right_to_left(c: char) -> bool {
    matches!(c, '\u{0590}'..='\u{08ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{fefc}')
}

// Matching letters alone would accept a page that fused its words, so
// preserve distinct words in scripts that use spaces as well.
pub fn keeps_words(original: &str, alternate: &str) -> bool {
    // A word painted from right to left has the same letters backwards.
    let turned = |s: &str| {
        s.split(|c: char| !right_to_left(c))
            .filter(|w| w.chars().nth(1).is_some())
            .map(str::to_owned)
            .collect::<QuickSet<_>>()
    };
    let (before, after) = (turned(original), turned(alternate));
    if before.intersection(&after).count() * 10 < before.len() * 9 {
        return false;
    }
    let word_set = |s: &str| {
        s.split(|c: char| !c.is_ascii_alphabetic())
            .filter(|w| w.len() >= 3)
            .map(str::to_ascii_lowercase)
            .collect::<QuickSet<_>>()
    };
    let before = word_set(original);
    if before.len() < 10 {
        return true;
    }
    let after = word_set(alternate);
    before.intersection(&after).count() * 10 >= before.len() * 9
}

fn numeric_recovery(md: &str, candidate: &str) -> bool {
    let before = NumberShape::of(md);
    let after = NumberShape::of(candidate);
    let fragmented = before.fragmented_against(&after);
    let added = after.digits > before.digits + 14 && after.digits * 10 > before.digits * 11;
    if (!fragmented && !added) || !keeps_words(md, candidate) {
        return false;
    }
    let mut letters = HashMap::new();
    for c in md.chars().filter(|c| c.is_letter()) {
        *letters.entry(c).or_insert(0usize) += 1;
    }
    let total: usize = letters.values().sum();
    if total < 40 {
        return false;
    }
    for c in candidate.chars() {
        if let Some(remaining) = letters.get_mut(&c) {
            *remaining = remaining.saturating_sub(1);
        }
    }
    let missing = letters.values().sum::<usize>();
    missing * 100 <= total * 2 && !candidate.contains('\u{fffd}') && candidate.len() < md.len() * 3
}

use doctwill_core::quietly;
use regex::Regex;
use std::{
    collections::{HashMap, HashSet},
    sync::LazyLock,
};

/// What speaks for a second reading of a page.
pub struct Doubt {
    /// The page has many numbers.
    numeric: bool,
    /// It has much ink for its text, or shows it in many fragments.
    complex: bool,
    fragmented: bool,
}

impl Doubt {
    /// None if the first reading of the page is taken as it is.
    pub fn of(spans: &[TextSpan], md: &str, stream: &[u8]) -> Option<Self> {
        let long = stream.len() >= 30_000;
        let chinese = md.chars().any(|c| matches!(c, '一'..='鿿'));
        if !long && !chinese {
            return None;
        }
        let numbers = NumberShape::of(md);
        let numeric = chinese && numbers.digits >= 28 && numbers.isolated >= 10
            || long && numbers.digits >= 80 && numbers.runs >= 20;
        if !numeric && !long {
            return None;
        }
        let ops = memchr::memchr_iter(b'T', stream)
            .filter(|at| matches!(stream.get(at + 1), Some(b'j' | b'J')))
            .count();
        let fragmented = ops > spans.len() * 4;
        let complex = ops >= 60 && (fragmented || stream.len() >= md.len() * 55);
        if !numeric && !complex {
            return None;
        }
        // Most of these pages have lost nothing. Then the file is not loaded
        // and the page not read again for an answer that nobody can take. As
        // each operator shows a letter or more, a page with more than two for
        // each letter that was read may still have lost most of them.
        let letters = md.chars().filter(|c| c.is_letter_or_digit()).count();
        (ops > letters * 2 || !whole(spans, md)).then_some(Self {
            numeric,
            complex,
            fragmented,
        })
    }
}

#[derive(Default)]
pub struct Secondary {
    source: Option<Option<Reader>>,
    /// Whether the document has layers that are hidden.
    hidden: Option<bool>,
    /// Whether the second reader would hold too much of the file to read it.
    pub large: bool,
}

/// How much more often each character of one kind stands in one text than in
/// another.
fn surplus(a: &str, b: &str, kind: impl Fn(&char) -> bool) -> QuickMap<char, isize> {
    let mut left = QuickMap::default();
    for c in a.chars().filter(&kind) {
        *left.entry(c).or_insert(0) += 1;
    }
    for c in b.chars().filter(&kind) {
        *left.entry(c).or_insert(0) -= 1;
    }
    left
}

/// Whether two texts have the same characters of one kind equally often.
fn same_characters(a: &str, b: &str, kind: impl Fn(&char) -> bool) -> bool {
    surplus(a, b, kind).values().all(|count| *count == 0)
}

/// Whether a text has every letter and digit of another. It may have more, and in
/// another order. A reading that lacks some takes a font for another alphabet or
/// drops letters.
fn has_letters_of(text: &str, primary: &str) -> bool {
    let spelled = |s: &str| {
        let mut s = s.to_owned();
        super::pdf_ligatures::expand(&mut s);
        s
    };
    let lacking = surplus(&spelled(primary), &spelled(text), |c| {
        c.is_letter_or_digit()
    });
    lacking.values().all(|count| *count <= 0)
}

fn vocabulary(text: &str) -> HashSet<String> {
    // Compare the same letters when one reader returns a presentation
    // ligature and the other expands the glyph name. A neighbouring page
    // number or chart label can touch a word in one layout only, so count
    // runs of digits separately here. The actual text and values stay intact.
    let mut words = HashSet::new();
    for token in text.split(|c: char| !c.is_alphanumeric()) {
        let mut rest = token;
        while let Some(first) = rest.chars().next() {
            let ends = |c: char| c.is_numeric() != first.is_numeric() || paint::cjk(c);
            let next = (rest.char_indices().skip(1)).find(|&(_, c)| paint::cjk(first) || ends(c));
            let n = next.map_or(rest.len(), |(at, _)| at);
            let mut key = rest[..n].to_lowercase();
            super::pdf_ligatures::expand(&mut key);
            words.insert(key);
            rest = &rest[n..];
        }
    }
    words
}

/// Write a letter in lower case. Those of ASCII, which are most of them, need no table.
pub(super) fn lower(out: &mut String, c: char) {
    match c.is_ascii() {
        true => out.push(c.to_ascii_lowercase()),
        false => out.extend(c.to_lowercase()),
    }
}

/// The words of a text in small letters. An ideograph is one by itself, as no blank parts it from
/// the next one, and a reader can take the room between two of them for a blank.
fn words(text: &str) -> Vec<String> {
    let mut words: Vec<String> = vec![];
    let mut open = false;
    for c in text.chars() {
        let alone = paint::cjk(c);
        if !c.is_letter_or_digit() {
            open = false;
            continue;
        }
        if !open || alone {
            words.push(String::new());
        }
        if let Some(word) = words.last_mut() {
            lower(word, c);
        }
        open = !alone;
    }
    words
}

/// The words of a text with the letters of their ligatures.
fn tokens(text: &str) -> Vec<String> {
    let mut words = words(text);
    words.iter_mut().for_each(super::pdf_ligatures::expand);
    words
}

/// Each word of a line, and each two words that stand next to each other.
fn neighbours(line: &[String]) -> impl Iterator<Item = (&str, &str)> {
    let words = line.iter().map(|word| (word.as_str(), ""));
    words.chain(line.windows(2).map(|pair| (&*pair[0], &*pair[1])))
}

/// What a reading of a page lacks of its printed lines, and what it has beside them.
struct Faults {
    /// Words of the lines, and words that no longer stand beside the same next one.
    lost: usize,
    /// Words that the lines do not have. They are torn, joined, said twice or hidden.
    foreign: usize,
}

impl Faults {
    /// None if the lines are not known or have no words.
    fn of(spans: &[TextSpan], reading: &str) -> Option<Self> {
        let lines = paint::pieces(spans)?;
        let lines: Vec<_> = lines.iter().map(|line| tokens(&line.text())).collect();
        let words = tokens(reading);
        // What the reading has and no line has claimed yet.
        let mut left = QuickMap::<_, usize>::default();
        for key in neighbours(&words) {
            *left.entry(key).or_default() += 1;
        }
        let (mut lost, mut foreign) = (0, words.len());
        for key in lines.iter().flat_map(|line| neighbours(line)) {
            match left.get_mut(&key) {
                Some(n @ 1..) => {
                    *n -= 1;
                    foreign -= usize::from(key.1.is_empty());
                }
                _ => lost += 1,
            }
        }
        let known = lines.iter().any(|line| !line.is_empty());
        known.then_some(Self { lost, foreign })
    }
}

/// The words of a reading as the page shows them, without the marks of tables in HTML and without
/// the addresses of links.
fn plain(reading: &str) -> String {
    TAGS.replace_all(&links::shown(reading), " ").into_owned()
}

/// What a page loses with its first reading beside the words: each heading, each link and each row
/// of a table, as much as a word. A single word that is torn or moved, with the pairs on both sides
/// of it, is never worth the paragraphs of a page.
fn price(first: &str) -> usize {
    let marked = |line: &&str| line.trim_start().starts_with(['#', '|']);
    let lines = first.lines().filter(marked).count();
    4 + lines + first.matches("<tr").count() + first.matches("](").count()
}

/// Whether a reading has lost so little of the printed lines that no other one is [better]: it could
/// only have more letters, and those are said twice or hidden.
fn whole(spans: &[TextSpan], reading: &str) -> bool {
    let faults = Faults::of(spans, &plain(reading));
    faults.is_some_and(|faults| faults.lost <= price(reading))
}

/// Whether a second reading of a page is better than the first one.
///
/// The second reader knows no columns, headings, tables or shadows. It has to earn its place: either
/// the first reading has lost most letters of the page, or the second one keeps more words of the
/// printed lines, each beside the same next one, than the first one is worth beside its words, and
/// has no more words that the lines do not have.
fn better(spans: &[TextSpan], first: &str, second: &str) -> bool {
    let price = price(first);
    let first = &plain(first);
    let count = |s: &str| s.chars().filter(|c| c.is_letter_or_digit()).count();
    if count(first) * 2 < count(second) {
        return true;
    }
    let faults = |reading: &str| Faults::of(spans, reading);
    faults(first)
        .zip(faults(second))
        .is_some_and(|(first, second)| {
            second.lost + price < first.lost && second.foreign <= first.foreign
        })
}

/// The marks of a table in HTML.
static TAGS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"</?(?:table|t[rdh]|br)\b[^<>]*>").unwrap());

fn credible(primary: &str, extra: &str, fragmented: bool) -> bool {
    if extra.contains('\u{fffd}')
        || extra.chars().any(|c| c.is_control() && !c.is_whitespace())
        || !has_letters_of(extra, primary)
    {
        return false;
    }
    let words = |s: &str| words(s).into_iter().collect::<HashSet<_>>();
    let before = words(primary);
    let after = words(extra);
    let shared = before.intersection(&after).count();
    // Reject disjoint readings, repeated text, and changes which discard
    // more distinct labels than they recover.
    let richer = |primary: usize, alternate: usize, shared: usize| {
        let added = alternate - shared;
        let lost = primary - shared;
        shared >= 4 && shared * 2 >= primary && added >= 5 && added > lost * 2
    };
    // Fragmented glyph placement can create many false short "words".
    // A second rendering is useful if both agree on most vocabulary, the
    // letters survive and the number of isolated fragments falls.
    let fragments = |words: &HashSet<String>| {
        words
            .iter()
            .filter(|w| w.len() <= 2 && w.bytes().all(|b| b.is_ascii_alphabetic()))
            .count()
    };
    let count = |s: &str| s.chars().filter(|c| c.is_letter_or_digit()).count();
    // Shattering intact words or numbers into short fragments/isolated digits
    // inflates the distinct-token count (`added > lost * 2`) without recovering
    // any new characters (`count(extra) <= count(primary)`). Reject `richer`
    // when no extra alphanumeric content was recovered and fragmentation grew.
    let not_shattered = count(extra) > count(primary)
        || (fragments(&after) <= fragments(&before)
            && NumberShape::of(extra).isolated <= NumberShape::of(primary).isolated);
    let coherent = fragmented
        && shared >= 40
        && shared * 100 >= before.len() * 85
        && shared * 100 >= after.len() * 85
        && count(extra) * 100 >= count(primary) * 96
        && fragments(&before) >= fragments(&after) + 4;
    if (not_shattered && richer(before.len(), after.len(), shared)) || coherent {
        return true;
    }
    // Retry on letter runs only when a presentation ligature explains
    // an apparent loss. Never loosen the comparison for unrelated text.
    let equivalent = |a: &HashSet<String>, b: &HashSet<String>| {
        a.difference(b).any(|w| {
            if !w.contains(|c| matches!(c, '\u{fb00}'..='\u{fb06}')) {
                return false;
            }
            let mut spelling = w.clone();
            super::pdf_ligatures::expand(&mut spelling);
            b.contains(&spelling)
        })
    };
    if !equivalent(&before, &after) && !equivalent(&after, &before) {
        return false;
    }
    let before = vocabulary(primary);
    let after = vocabulary(extra);
    let shared = before.intersection(&after).count();
    not_shattered && richer(before.len(), after.len(), shared)
}

impl Secondary {
    /// The text of a page from the second reader, if it passes the test.
    fn read_page(
        &mut self,
        pdf: &PdfDocument,
        index: usize,
        stream: &[u8],
        passes: impl Fn(&str) -> bool,
    ) -> Option<String> {
        // Do not surface hidden optional content or invisible text.
        if memchr::memmem::find(stream, b"3 Tr").is_some()
            || *self
                .hidden
                .get_or_insert_with(|| !compute_default_off_ocgs(pdf).is_empty())
        {
            return None;
        }
        // The secondary parser can reject an unsupported font or content
        // operator. Its failure must leave the primary result intact. It is
        // not given a file whose object streams it would hold in too much
        // memory, or unpack again and again to read lengths, and it reads a
        // file by the main reader's table of objects.
        let bytes = &pdf.source_bytes;
        let large = &mut self.large;
        let source = self
            .source
            .get_or_insert_with(|| match quietly(|| prepare(bytes)) {
                Ok(Some(Prepared::Read(doc))) => quietly(|| Reader::of(*doc)).ok().flatten(),
                Ok(Some(Prepared::Large)) => {
                    *large = true;
                    None
                }
                _ => None,
            });
        let source = source.as_mut()?;
        let (text, whole) = source.read(index).filter(|(text, _)| passes(text))?;
        if whole {
            return Some(text);
        }
        // What replaces a page is the reading of the parser itself.
        source.whole(index).filter(|text| passes(text))
    }

    // The layout engine can put an entire line in one span and then
    // append its digits at the end. The embedded glyph stream sometimes
    // still has them in reading order. Demand the same digits, strong
    // agreement on letters, and a net restoration of whole values.
    pub fn interleaved(
        &mut self,
        pdf: &PdfDocument,
        index: usize,
        spans: &[TextSpan],
        md: &str,
        stream: &[u8],
    ) -> Option<String> {
        if md.len() > 24_000
            || md.contains("](")
            || !md.bytes().any(|b| b.is_ascii_digit())
            || !md.chars().any(|c| matches!(c, '一'..='鿿'))
        {
            return None;
        }
        // If a converter emits the same cells as a table AND prose,
        // it can duplicate hundreds of digits. Accept the stream order only
        // if every source digit is present once and it restores identifiers.
        let source = spans.iter().map(|s| s.text.as_str()).collect::<String>();
        let original = NumberShape::of(&source);
        let current = NumberShape::of(md);
        let duplicated = md.contains("|---")
            && original.digits >= 80
            && current.digits > original.digits + original.digits / 5;
        if md.contains('|') && !duplicated {
            return None;
        }
        let overlap = spans.windows(2).any(|pair| {
            let (a, b) = (&pair[0], &pair[1]);
            let em = a.font_size.min(b.font_size);
            (a.bbox.y - b.bbox.y).abs() < 0.18 * em
                && (a.text.bytes().any(|c| c.is_ascii_digit())
                    || b.text.bytes().any(|c| c.is_ascii_digit()))
                && a.bbox.x + a.bbox.width > b.bbox.x + 0.18 * em
                && b.bbox.x + b.bbox.width > a.bbox.x + 0.18 * em
        });
        static BROKEN: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(
            r"(?:[0-9]+\.[0-9]\s*年|[0-9]{4,}\.[0-9]\s+[0-9]|[0-9]\s*年\s*月|月\s*日|[0-9]\s+[0-9]{6,}|[0-9]\s*[,，]\s*[$€¥£]|約[0-9]+\.[0-9]+\s*\n)"
        ).unwrap()
        });
        if !duplicated && !overlap && !BROKEN.is_match(md) {
            return None;
        }
        let passes = |raw: &str| {
            let candidate = raw.trim();
            if candidate.len() > md.len() * 2
                || candidate.contains('\u{fffd}')
                || candidate
                    .chars()
                    .any(|c| c.is_control() && !c.is_whitespace())
                || !candidate.contains('\n')
                || !keeps_words(md, candidate)
            {
                return false;
            }
            let before = super::pdf_numbers::Values::in_text(md);
            let after = super::pdf_numbers::Values::in_text(candidate);
            if after.missing(md) == 0 || (!duplicated && before.missing(candidate) > 0) {
                return false;
            }
            // Each digit must be present identically often on the original
            // page. Never accept extra digits from repeated or hidden layers.
            let digits = original.histogram;
            if digits != NumberShape::of(candidate).histogram
                || !duplicated && digits != current.histogram
            {
                return false;
            }
            if pdf.unmapped_glyphs(index).0 == 0 {
                same_characters(&source, candidate, |c| c.is_alphabetic())
            } else {
                same_characters(&source, candidate, |c| !c.is_whitespace())
            }
        };
        let raw = self.read_page(pdf, index, stream, passes)?;
        Some(raw.trim().to_owned())
    }

    // A second parser may agree with a date or amount tied to a baseline
    // even when the converters disagree on column order. Do not admit a
    // new page rendering unless it contains exactly the same source glyphs
    // (except whitespace), preserves every prior value and resolves a loss.
    pub fn reconcile(
        &mut self,
        pdf: &PdfDocument,
        index: usize,
        spans: &[TextSpan],
        md: &str,
        values: &super::pdf_numbers::Values,
    ) -> Option<String> {
        if md.len() > 24_000 || pdf.is_encrypted() || md.contains("|---") || md.contains("](") {
            return None;
        }
        let missing = values.missing(md);
        if missing == 0 {
            return None;
        }
        let stream = pdf.cached_page_content(index).ok()?;
        let passes = |candidate: &str| {
            let source = spans.iter().map(|s| s.text.as_str()).collect::<String>();
            !candidate
                .chars()
                .any(|c| c == '\u{fffd}' || c.is_control() && !c.is_whitespace())
                && values.missing(candidate) < missing
                && super::pdf_numbers::Values::in_text(md).missing(candidate) == 0
                && keeps_words(md, candidate)
                && same_characters(&source, candidate, |c| !c.is_whitespace())
        };
        let candidate = self.read_page(pdf, index, &stream, passes)?;
        Some(candidate.trim().to_owned())
    }

    pub fn recover(
        &mut self,
        pdf: &PdfDocument,
        index: usize,
        spans: &[TextSpan],
        md: &str,
        stream: &[u8],
        doubt: &Doubt,
    ) -> Option<String> {
        let surface = spans
            .iter()
            .map(|s| s.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        // A second reader may improve ordering on a page with an unreadable
        // run, but it must never put the unsupported glyph numbers back.
        let unmapped = pdf.unmapped_glyphs(index).0 != 0;
        let passes = |candidate: &str| {
            (doubt.complex && credible(&surface, candidate, doubt.fragmented)
                || doubt.numeric && numeric_recovery(md, candidate))
                && (!unmapped || same_characters(&surface, candidate, |c| !c.is_whitespace()))
                && better(spans, md, candidate)
        };
        let candidate = self.read_page(pdf, index, stream, passes)?;
        Some(candidate.trim().to_string())
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn words_painted_from_right_to_left_must_keep_their_direction() {
        let words = "שלום עולם חברה 93";
        let turned: String = words.chars().rev().collect();
        assert!(super::keeps_words(words, "93 חברה עולם שלום %"));
        assert!(!super::keeps_words(words, &turned));
        assert!(!super::keeps_words("مبلغ", "غلبم"));
        // A sign of Chinese text stands between the blocks of Arabic forms.
        assert!(!super::right_to_left('︰') && super::right_to_left('ﻼ'));
    }

    #[test]
    fn labels_are_independent_of_ligature_spelling_and_digit_spacing() {
        assert_eq!(
            super::vocabulary("7oﬃces σχήμα56"),
            super::vocabulary("7 offices σχήμα 56")
        );
        assert_ne!(super::vocabulary("ﬁle"), super::vocabulary("fle"));
    }

    #[test]
    fn reject_fused_words_even_if_the_same_letters_survive() {
        let words =
            "projected operating expenses have increased during the second half of this year";
        assert!(!super::keeps_words(words, &words.replace(' ', "")));
        assert!(super::keeps_words(words, &words.replace(' ', "\n")));
    }

    #[test]
    fn recovery_requires_added_labels_and_agreement() {
        let credible = |a: &str, b: &str| super::credible(a, b, false);
        let original = "Appendix corporate forecast page six";
        assert!(!credible(original, &original.repeat(50)));
        assert!(!credible(
            original,
            "entirely different labels not on this chart 123 456 789"
        ));
        assert!(credible(
            original,
            "Appendix corporate forecast page six 2022 2023 2024 imports corn oil"
        ));
    }

    #[test]
    fn a_second_reading_must_keep_more_of_the_printed_lines() {
        use crate::pdf::paint::tests::run;
        // Two columns of text, whose lines are painted across the page.
        let lines = [
            ("Bees need a dry box", "Mice come in the cold"),
            ("and enough honey", "through a wide door"),
            ("The lid is tight", "Look at it in spring"),
        ];
        let spans: Vec<_> = lines
            .iter()
            .zip(0..)
            .flat_map(|(&(left, right), n)| {
                let y = 700. - 12. * n as f32;
                [
                    run(left, 50., y, 5., 2 * n),
                    run(right, 300., y, 5., 2 * n + 1),
                ]
            })
            .collect();
        let better = |first: &str, second: &str| super::better(&spans, first, second);
        let column = |left: bool| {
            lines
                .map(|line| if left { line.0 } else { line.1 })
                .join(" ")
        };
        let down = format!("{}\n\n{}", column(true), column(false));
        let across = lines
            .map(|line| format!("{} {}", line.0, line.1))
            .join("\n");
        // The gap between the columns says nothing about the order.
        assert!(!better(&down, &across) && !better(&across, &down));
        // Words that are torn, joined or said twice, and words that the lines do not have.
        let torn = down.replace("enough", "en ough").replace("wide", "wi de");
        assert!(better(&torn, &across));
        assert!(!better(&down, &across.replace("dry box", "drybox")));
        assert!(!better(
            &torn,
            &across.replace("tight", "tight with five more hidden words")
        ));
        assert!(!better(&down, &format!("{across}\n{across}")));
        // A table in HTML has the same words.
        let table = format!("<table>\n<tr><td colspan=\"2\">{down}</td></tr>\n</table>");
        assert!(!better(&table, &across));
        // A heading, a link and a row of a table are worth a word each, and an address is no word
        // of the page.
        let marked = [
            format!("## {torn}"),
            torn.replace("tight", "[tight](https://example.org/hives/lid?in=spring)"),
            format!("| {} |", torn.replace("\n\n", " ")),
            format!("<table>\n<tr><td>{torn}</td></tr>\n</table>"),
        ];
        for (marks, reading) in marked.iter().enumerate() {
            assert!(better(reading, &across), "{reading}");
            assert!(!better(&format!("# A\n\n{reading}"), &across), "{marks}");
        }
        assert!(better(
            &format!("# A\n\n{}", marked[0].replace("dry", "d ry")),
            &across
        ));
        assert!(!better(
            &marked[1],
            &across.replace("tight", "tight with five more hidden words")
        ));
        // Nobody asks for another reading of a page that has lost next to nothing.
        let whole = |text: &str| super::whole(&spans, text);
        assert!(whole(&down) && whole(&across) && whole(&table));
        assert!(!whole(&torn) && !whole(&column(true)));
        assert!(whole(&down.replace("enough", "en ough")));
        assert!(whole(&down.replace("Look at it", "Look it at")));
        assert!(!whole(&marked[0]) && whole(&format!("# A\n\n{}", marked[0])));
        // What is left of a page whose reading failed.
        assert!(better("Bees need honey", &across));
        // A page without lines of its own, as one written from right to left.
        let hebrew = [run("שלום עולם", 50., 700., 5., 0)];
        assert!(!super::better(&hebrew, "םולש שלום עולם", "שלום עולם"));
        assert!(!super::whole(&hebrew, "שלום עולם"));
        // One of which only a sign was read.
        assert!(!super::whole(&[run("•", 50., 700., 5., 0)], "•"));
    }

    #[test]
    fn another_reading_has_every_letter_of_the_first() {
        let credible = |a: &str, b: &str| super::credible(a, b, false);
        let page = "Annual report of the harbour office for the fiscal year 2021";
        let more = format!("{page} Imports of grain and coal by month");
        assert!(credible(page, &more));
        assert!(credible(&page.replace("ffi", "ﬃ"), &more));
        // A font read by another alphabet, and an initial that is lost.
        assert!(!credible(page, &more.replace('r', "3")));
        assert!(!credible(page, &more.replace("Annual", "nnual")));
    }

    #[test]
    fn blanks_between_ideographs_are_no_other_words() {
        let first = "联用方法用于检测校园河水中的目标物，以探究其实际应用性能";
        let second: String = first.chars().flat_map(|c| [c, ' ']).collect();
        assert!(!super::credible(first, &second, false));
        let more = format!("{second} 说明该方法的准确度与精密度足以满足分析");
        assert!(super::credible(first, &more, false));
    }

    #[test]
    fn richer_rejects_shattered_words_and_digits_with_no_new_content() {
        let primary = "Policy schedule motor vehicle cover note Liability Only (Private Car) UIN :IRDAN152RP0006V02201819";
        let shattered = "Policy schedule motor vehicle cover note Li abi l i ty Onl y ( Pri vate Car) UIN :IRDAN1 5 2 RP0 0 0 6 V0 2 2 0 1 8 1 9";
        assert!(!super::credible(primary, shattered, true));
        // Shattering only words into short fragments without recovering new text must also fail.
        let primary_words =
            "Policy schedule motor vehicle cover note Liability Only Private Driver";
        let shattered_words =
            "Policy schedule motor vehicle cover note Li abi l i ty Onl y Pri vate Driv er";
        assert!(!super::credible(primary_words, shattered_words, true));
    }
}
