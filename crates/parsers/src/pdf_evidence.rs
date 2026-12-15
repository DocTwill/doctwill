//! Recover text on complex pages where layout analysis discarded painted labels.
//! This path has no dependency on a CLI, the evaluation corpus or a Python parser.
use pdf_extract::{Document, PlainTextOutput};
use pdf_oxide::{PdfDocument, layout::TextSpan, optional_content::compute_default_off_ocgs};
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

// Matching letters alone would accept a page that fused its words, so
// preserve distinct words in scripts that use spaces as well.
pub fn keeps_words(original: &str, alternate: &str) -> bool {
    let word_set = |s: &str| {
        s.split(|c: char| !c.is_ascii_alphabetic())
            .filter(|w| w.len() >= 3)
            .map(str::to_ascii_lowercase)
            .collect::<HashSet<_>>()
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
    let mut letters = std::collections::HashMap::new();
    for c in md.chars().filter(|c| c.is_alphabetic()) {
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

use std::{
    collections::HashSet,
    panic::{AssertUnwindSafe, catch_unwind},
};

#[derive(Default)]
pub struct Secondary {
    source: Option<Option<Document>>,
}

fn vocabulary(text: &str) -> HashSet<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

fn credible(primary: &str, extra: &str, fragmented: bool) -> bool {
    if extra.contains('\u{fffd}') || extra.chars().any(|c| c.is_control() && !c.is_whitespace()) {
        return false;
    }
    let before = vocabulary(primary);
    let after = vocabulary(extra);
    let shared = before.intersection(&after).count();
    let added = after.len() - shared;
    let lost = before.len() - shared;
    // Reject disjoint readings, repeated text, and changes which discard
    // more distinct labels than they recover.
    let richer = shared >= 4 && shared * 2 >= before.len() && added >= 5 && added > lost * 2;
    // Fragmented glyph placement can create many false short "words".
    // A second rendering is useful if both agree on most vocabulary, the
    // letters survive and the number of isolated fragments falls.
    let fragments = |words: &HashSet<String>| {
        words
            .iter()
            .filter(|w| w.len() <= 2 && w.bytes().all(|b| b.is_ascii_alphabetic()))
            .count()
    };
    let count = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).count();
    let coherent = fragmented
        && shared >= 40
        && shared * 100 >= before.len() * 85
        && shared * 100 >= after.len() * 85
        && count(extra) * 100 >= count(primary) * 96
        && fragments(&before) >= fragments(&after) + 4;
    richer || coherent
}

impl Secondary {
    fn read_page(&mut self, pdf: &PdfDocument, index: usize, stream: &[u8]) -> Option<String> {
        // Do not surface hidden optional content or invisible text.
        if stream.windows(4).any(|b| b == b"3 Tr") || !compute_default_off_ocgs(pdf).is_empty() {
            return None;
        }
        // The secondary parser can reject an unsupported font or content
        // operator. Its failure must leave the primary result intact.
        let candidate = catch_unwind(AssertUnwindSafe(|| {
            let source = self
                .source
                .get_or_insert_with(|| Document::load_mem(&pdf.source_bytes).ok())
                .as_ref()?;
            if source.is_encrypted() {
                return None;
            }
            let mut output = String::new();
            pdf_extract::output_doc_page(
                source,
                &mut PlainTextOutput::new(&mut output),
                index as u32 + 1,
            )
            .ok()?;
            Some(output)
        }))
        .ok()??;
        (candidate.len() <= 512_000).then_some(candidate)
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
        static BROKEN: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
            regex::Regex::new(
            r"(?:[0-9]+\.[0-9]\s*年|[0-9]{4,}\.[0-9]\s+[0-9]|[0-9]\s*年\s*月|月\s*日|[0-9]\s+[0-9]{6,}|[0-9]\s*[,，]\s*[$€¥£]|約[0-9]+\.[0-9]+\s*\n)"
        ).unwrap()
        });
        if !duplicated && !overlap && !BROKEN.is_match(md) {
            return None;
        }
        let raw = self.read_page(pdf, index, stream)?;
        let candidate = raw.trim();
        if candidate.len() > md.len() * 2
            || candidate.contains('\u{fffd}')
            || candidate
                .chars()
                .any(|c| c.is_control() && !c.is_whitespace())
            || !candidate.contains('\n')
            || !keeps_words(md, candidate)
        {
            return None;
        }
        let before = super::pdf_numbers::Values::in_text(md);
        let after = super::pdf_numbers::Values::in_text(candidate);
        if after.missing(md) == 0 || (!duplicated && before.missing(candidate) > 0) {
            return None;
        }
        // Each digit must be present identically often on the original
        // page. Never accept extra digits from repeated or hidden layers.
        let digits = original.histogram;
        if digits != NumberShape::of(candidate).histogram
            || !duplicated && digits != current.histogram
        {
            return None;
        }
        let mut letters = std::collections::HashMap::new();
        for c in source.chars().filter(|c| c.is_alphabetic()) {
            *letters.entry(c).or_insert(0u32) += 1;
        }
        for c in candidate.chars().filter(|c| c.is_alphabetic()) {
            let n = letters.get_mut(&c)?;
            *n = n.checked_sub(1)?;
        }
        if letters.values().any(|&v| v != 0) {
            return None;
        }
        Some(candidate.to_owned())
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
        let stream = pdf.get_page_content_data(index).ok()?;
        let candidate = self.read_page(pdf, index, &stream)?;
        if candidate
            .chars()
            .any(|c| c == '\u{fffd}' || c.is_control() && !c.is_whitespace())
            || values.missing(&candidate) >= missing
            || super::pdf_numbers::Values::in_text(md).missing(&candidate) > 0
            || !keeps_words(md, &candidate)
        {
            return None;
        }
        let mut visible: std::collections::HashMap<char, isize> = std::collections::HashMap::new();
        for c in spans
            .iter()
            .flat_map(|s| s.text.chars())
            .filter(|c| !c.is_whitespace())
        {
            *visible.entry(c).or_default() += 1;
        }
        for c in candidate.chars().filter(|c| !c.is_whitespace()) {
            *visible.get_mut(&c)? -= 1;
        }
        visible
            .values()
            .all(|v| *v == 0)
            .then(|| candidate.trim().to_owned())
    }

    pub fn recover(
        &mut self,
        pdf: &PdfDocument,
        index: usize,
        spans: &[TextSpan],
        md: &str,
        stream: &[u8],
    ) -> Option<String> {
        if pdf.is_encrypted() || md.is_empty() || md.len() > 24_000 {
            return None;
        }
        let numbers = NumberShape::of(md);
        let numeric = (numbers.digits >= 28
            && numbers.isolated >= 10
            && md.chars().any(|c| matches!(c, '一'..='鿿')))
            || (numbers.digits >= 80 && numbers.runs >= 20 && stream.len() >= 30_000);
        if !numeric && stream.len() < 30_000 {
            return None;
        }
        let ops = stream
            .windows(2)
            .filter(|v| matches!(*v, b"Tj" | b"TJ"))
            .count();
        let fragmented = ops > spans.len() * 4;
        let complex = ops >= 60 && (fragmented || stream.len() >= md.len() * 55);
        if !numeric && !complex {
            return None;
        }
        let candidate = self.read_page(pdf, index, stream)?;
        let surface = spans
            .iter()
            .map(|s| s.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        if !(complex && credible(&surface, &candidate, fragmented)
            || numeric && numeric_recovery(md, &candidate))
        {
            return None;
        }
        Some(candidate.trim().to_string())
    }
}

#[cfg(test)]
mod tests {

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
}
