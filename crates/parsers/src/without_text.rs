//! Say what a page, slide or file without text shows, and what would help.
//!
//! An empty result can be a blank page, a scan or a deck of pictures. OCR is
//! the caller's choice and has a price, so the reader names the pages that
//! have something to read and the ones that are blank.
use doctwill_core::Builder;
use doctwill_pdf::{PdfDocument, annotation_types::AnnotationSubtype};
use std::collections::BTreeMap;

/// What is shown where no text was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Shows {
    /// Proven blank.
    Nothing,
    Pictures,
    Shapes,
    PicturesAndShapes,
    Notes,
    /// No picture, but nothing proves that the place is blank.
    NoPicture,
    Unknown,
}

/// The page or slide numbers found for each kind.
#[derive(Default)]
pub(crate) struct WithoutText {
    kinds: BTreeMap<Shows, Vec<usize>>,
    /// Those with a text that they do not show, and whether they may show
    /// something else.
    unseen: BTreeMap<bool, Vec<usize>>,
}

impl WithoutText {
    pub(crate) fn add(&mut self, number: usize, shows: Shows) {
        self.kinds.entry(shows).or_default().push(number);
    }

    /// Like `add`, where all text was left out because nobody sees it.
    pub(crate) fn add_unseen(&mut self, number: usize, shows: Shows) {
        let more = shows != Shows::Nothing;
        self.unseen.entry(more).or_default().push(number);
    }

    /// The numbers counted as one kind.
    pub(crate) fn of(&self, shows: Shows) -> &[usize] {
        self.kinds.get(&shows).map_or(&[], Vec::as_slice)
    }

    /// Count these numbers as another kind.
    pub(crate) fn recount(&mut self, numbers: &[usize], from: Shows, to: Shows) {
        if numbers.is_empty() {
            return;
        }
        let mut numbers = numbers.to_vec();
        numbers.sort_unstable();
        if let Some(list) = self.kinds.get_mut(&from) {
            list.retain(|n| numbers.binary_search(n).is_err());
            if list.is_empty() {
                self.kinds.remove(&from);
            }
        }
        let list = self.kinds.entry(to).or_default();
        list.extend_from_slice(&numbers);
        list.sort_unstable();
        list.dedup();
    }

    /// One warning for each kind, so a long scan does not fill the list of
    /// warnings. Blank pages are only worth one if the file has no text at all.
    /// `ocr` says whether the caller could still ask for OCR.
    pub(crate) fn report(&self, out: &mut Builder, place: &str, unit: &str, ocr: bool) {
        let hint = if ocr { " OCR may be required." } else { "" };
        let silent = silent(&out.doc.content);
        for (more, numbers) in &self.unseen {
            let hint = if *more { hint } else { "" };
            let plural = if numbers.len() > 1 { "s" } else { "" };
            let at = format!("{unit}{plural} {}", ranges(numbers));
            out.warn(format!(
                "No visible text on {at}: the text layer there does not show and was left out.{hint}"
            ));
        }
        for (shows, numbers) in &self.kinds {
            let plural = if numbers.len() > 1 { "s" } else { "" };
            let at = format!("{unit}{plural} {}", ranges(numbers));
            out.warn(match shows {
                Shows::Nothing if !silent => continue,
                Shows::Nothing => format!("Blank {at}."),
                Shows::NoPicture => format!("No text or picture {place} {at}."),
                Shows::Notes => {
                    format!("No text {place} {at}: only speaker notes, which are not included.")
                }
                Shows::Pictures => format!("No text {place} {at}: only pictures.{hint}"),
                Shows::Shapes => format!("No text {place} {at}: only drawn shapes.{hint}"),
                Shows::PicturesAndShapes => {
                    format!("No text {place} {at}: only pictures and drawn shapes.{hint}")
                }
                Shows::Unknown => format!("No text {place} {at}.{hint}"),
            });
        }
    }
}

/// `1-4, 7`. The full list is in the page routes, so a message stays short.
pub(crate) fn ranges(numbers: &[usize]) -> String {
    const SHOWN: usize = 20;
    let mut spans: Vec<(usize, usize)> = Vec::new();
    for &n in numbers {
        match spans.last_mut() {
            Some((_, last)) if *last + 1 == n => *last = n,
            _ => spans.push((n, n)),
        }
    }
    let rest: usize = spans.iter().skip(SHOWN).map(|(a, b)| b - a + 1).sum();
    let mut text = spans
        .iter()
        .take(SHOWN)
        .map(|(a, b)| {
            if a == b {
                a.to_string()
            } else {
                format!("{a}-{b}")
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    if rest > 0 {
        text += &format!(" and {rest} more");
    }
    text
}

/// Nothing but space, breaks of a line and the frame of empty tables.
pub(crate) fn silent(content: &str) -> bool {
    content.chars().all(frame)
}

fn frame(c: char) -> bool {
    c.is_whitespace() || matches!(c, '|' | '-' | ':' | '\\')
}

/// Whether these texts say nothing but what somebody wrote about the pictures between them: `said` has
/// each description as it was written, in the order of the texts. No page shows such words.
pub(crate) fn described<'a>(texts: impl Iterator<Item = &'a str>, said: &[String]) -> bool {
    let mut said = said.iter().map(|words| words.trim_start_matches(frame));
    let mut found = false;
    for text in texts {
        let mut rest = text.trim_start_matches(frame);
        while !rest.is_empty() {
            let next = said.by_ref().filter(|words| !words.is_empty());
            let Some(after) = next.into_iter().find_map(|words| rest.strip_prefix(words)) else {
                return false;
            };
            rest = after.trim_start_matches(frame);
            found = true;
        }
    }
    found
}

/// What a PDF page without text shows.
pub(crate) fn page(pdf: &PdfDocument, index: usize) -> Shows {
    let pictures = pdf.page_image_handles(index).map(|p| !p.is_empty());
    let shapes = pdf.has_painted_path(index);
    match (pictures, shapes) {
        (Ok(true), Ok(true)) => Shows::PicturesAndShapes,
        (Ok(true), _) => Shows::Pictures,
        (_, Ok(true)) => Shows::Shapes,
        (Ok(false), Ok(false)) if unpainted(pdf, index) => Shows::Nothing,
        _ => Shows::Unknown,
    }
}

// Pictures and paths are already excluded. The rest of the proof is that no
// operator paints anything else and that no annotation can be visible.
fn unpainted(pdf: &PdfDocument, index: usize) -> bool {
    use AnnotationSubtype::{Link, Popup};
    !pdf.is_encrypted()
        && pdf
            .get_annotations(index)
            .is_ok_and(|all| all.iter().all(|a| matches!(a.subtype_enum, Link | Popup)))
        && pdf
            .cached_page_content(index)
            .is_ok_and(|data| !paints(&data))
}

// A name inside a string or comment also counts. That only withholds the
// claim that a page is blank.
fn paints(content: &[u8]) -> bool {
    content
        .split(|b| b.is_ascii_whitespace() || *b == 0 || b"()<>[]{}/%".contains(b))
        .any(|word| {
            matches!(
                word,
                b"Do"
                    | b"sh"
                    | b"BI"
                    | b"Tj"
                    | b"TJ"
                    | b"'"
                    | b"\""
                    | b"S"
                    | b"s"
                    | b"f"
                    | b"F"
                    | b"f*"
                    | b"B"
                    | b"B*"
                    | b"b"
                    | b"b*"
            )
        })
}

/// A document whose text, or at least that of its body, says nothing, but which shows pictures. `ocr`
/// says whether the caller could still ask for OCR.
pub(crate) fn only_pictures(out: &mut Builder, body: bool, ocr: bool) {
    let place = match body {
        true => "The body of the document has no text,",
        false => "No text in the document:",
    };
    let hint = if ocr { " OCR may be required." } else { "" };
    out.warn(format!("{place} only pictures.{hint}"));
}

/// A page, document or message that shows pictures and nothing else, as a
/// scan does. Its words, if any, are in the pictures.
pub(crate) fn pictures(out: &mut Builder, place: &str) {
    out.warn(format!(
        "No text in {place}: only pictures. OCR may be required."
    ));
}

/// The last word on a file for which no reader found text or gave a reason.
pub(crate) fn file(out: &mut Builder) {
    if !out.doc.warnings.is_empty() {
        return;
    }
    let fields = &out.doc.metadata.fields;
    let message = if out.doc.metadata.size_bytes == 0 {
        "The file is empty."
    } else if silent(&out.doc.content) {
        let stated = |key| {
            fields
                .get("properties")
                .is_some_and(|p| p.get(key).is_some())
        };
        if ["title", "subject", "keywords", "description"]
            .into_iter()
            .any(stated)
        {
            "The file has no text. Only its document properties describe it."
        } else {
            "The file has no text."
        }
    } else if fields.get("total_cells") == Some(&0.into()) {
        "No visible worksheet has a value."
    } else {
        return;
    };
    out.warn(message.into());
}

#[cfg(test)]
mod tests {
    use super::*;
    use doctwill_core::{Format, Limits};
    use std::path::Path;

    fn builder() -> Builder {
        Builder::new(Path::new("a.pdf"), Format::Pdf, b"x", Limits::default()).unwrap()
    }

    fn warnings(found: &[(usize, Shows)]) -> Vec<String> {
        let mut pages = WithoutText::default();
        for (number, shows) in found {
            pages.add(*number, *shows);
        }
        let mut out = builder();
        pages.report(&mut out, "layer on", "page", true);
        out.doc.warnings
    }

    #[test]
    fn one_warning_names_all_pages_of_a_kind() {
        let found: Vec<_> = (1..=500)
            .map(|n| (n, Shows::Pictures))
            .chain([(502, Shows::Pictures), (501, Shows::Shapes)])
            .collect();
        assert_eq!(
            warnings(&found),
            [
                "No text layer on pages 1-500, 502: only pictures. OCR may be required.",
                "No text layer on page 501: only drawn shapes. OCR may be required.",
            ]
        );
        let apart: Vec<_> = (1..=60).map(|n| (n * 2, Shows::Unknown)).collect();
        let text = &warnings(&apart)[0];
        assert!(
            text.ends_with("38, 40 and 40 more. OCR may be required."),
            "{text}"
        );
    }

    #[test]
    fn pages_whose_text_was_left_out_say_so() {
        let mut pages = WithoutText::default();
        pages.add(1, Shows::Pictures);
        for page in [2, 3, 5] {
            pages.add_unseen(page, Shows::Pictures);
        }
        pages.add_unseen(9, Shows::Nothing);
        let mut out = builder();
        pages.report(&mut out, "layer on", "page", true);
        assert_eq!(
            out.doc.warnings,
            [
                "No visible text on page 9: the text layer there does not show and was left out.",
                "No visible text on pages 2-3, 5: the text layer there does not show and was left out. \
                 OCR may be required.",
                "No text layer on page 1: only pictures. OCR may be required.",
            ]
        );
    }

    #[test]
    fn an_empty_grid_is_not_text() {
        assert!(silent("") && silent(" \n\n| | |\n| --- | :-: |\n") && silent("\\\n"));
        assert!(!silent("| | 0 |") && !silent("\u{2026}"));
    }

    #[test]
    fn a_description_is_no_text_of_a_page() {
        let said = |all: &[&str]| all.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        let only = |texts: &[&str], all: &[&str]| described(texts.iter().copied(), &said(all));
        assert!(only(
            &["*1*", "", "*A mill*\\\n*2*"],
            &["*1*", "*A mill*", "*2*"]
        ));
        assert!(only(
            &["| *1* | *2* |\n| --- | --- |"],
            &["*logo*", "*1*", "*2*"]
        ));
        assert!(only(
            &["![one](cid:a) ![](b)"],
            &["![one](cid:a)", "![](b)"]
        ));
        // A word beside a picture, one word too many, and pictures that nobody described.
        assert!(!only(&["*1*", "Fig. 1"], &["*1*"]));
        assert!(!only(&["*1*", "*1*"], &["*1*"]));
        assert!(!only(&["", "\\"], &["*1*"]) && !only(&[], &[]));
    }

    #[test]
    fn blank_pages_need_no_ocr_and_only_matter_without_other_text() {
        assert_eq!(
            warnings(&[(1, Shows::Nothing), (2, Shows::Nothing)]),
            ["Blank pages 1-2."]
        );
        let mut pages = WithoutText::default();
        pages.add(2, Shows::Nothing);
        let mut out = builder();
        out.block(
            "Page one",
            doctwill_core::Kind::Text,
            doctwill_core::Source::Document,
            None,
        )
        .unwrap();
        pages.report(&mut out, "layer on", "page", true);
        assert!(out.doc.warnings.is_empty());
    }

    // A minimal file with one page, its content stream and one more object.
    fn pdf(content: &str, page: &str, extra: &str) -> PdfDocument {
        let objects = [
            "<</Type/Catalog/Pages 2 0 R>>".to_owned(),
            "<</Type/Pages/Kids[3 0 R]/Count 1>>".to_owned(),
            format!("<</Type/Page/Parent 2 0 R/MediaBox[0 0 99 99]/Contents 4 0 R{page}>>"),
            format!("<</Length {}>>stream\n{content}\nendstream", content.len()),
            extra.to_owned(),
        ];
        let mut file = String::from("%PDF-1.7\n");
        let mut table = String::from("xref\n0 6\n0000000000 65535 f \n");
        for (i, object) in objects.iter().enumerate() {
            table += &format!("{:010} 00000 n \n", file.len());
            file += &format!("{} 0 obj\n{object}\nendobj\n", i + 1);
        }
        let at = file.len();
        file += &format!("{table}trailer\n<</Size 6/Root 1 0 R>>\nstartxref\n{at}\n%%EOF\n");
        PdfDocument::from_bytes(file.into_bytes()).unwrap()
    }

    #[test]
    fn only_a_page_that_paints_nothing_is_blank() {
        let look =
            |content: &str, page: &str, extra: &str| super::page(&pdf(content, page, extra), 0);
        assert_eq!(look("", "", "null"), Shows::Nothing);
        assert_eq!(look("q 1 0 0 1 5 5 cm 0.5 g Q", "", "null"), Shows::Nothing);
        assert_eq!(look("10 10 m 90 90 l S", "", "null"), Shows::Shapes);
        let picture = "<</Type/XObject/Subtype/Image/Width 1/Height 1/ColorSpace/DeviceGray\
                       /BitsPerComponent 8/Length 1>>stream\nx\nendstream";
        let resources = "/Resources<</XObject<</I 5 0 R>>>>";
        assert_eq!(
            look("q 99 0 0 99 0 0 cm /I Do Q", resources, picture),
            Shows::Pictures
        );
        // Text that could not be decoded, or a note, is not a blank page.
        assert_eq!(look("BT (x) Tj ET", "", "null"), Shows::Unknown);
        let note = "<</Type/Annot/Subtype/Text/Rect[0 0 9 9]/Contents(Check)>>";
        assert_eq!(look("", "/Annots[5 0 R]", note), Shows::Unknown);
    }
}
