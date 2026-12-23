// Added by DocTwill to pdf_oxide 0.3.78.
//! Text of a font that would be full of holes.
//!
//! The order of the glyphs tells most letters of a font and can leave some of
//! them without a proof. A text with a gap here and there can still be read, and
//! so can one that lacks its figures or its bullets. With many letters missing
//! inside of its words it is made of scraps that look like words. Then no letter
//! of the font on this page is given, and the warning counts them all.
use super::PageFont;
use crate::layout::TextSpan;
use std::{collections::HashMap, sync::Arc};

/// One letter in ten may be missing, or one word in four may have a gap between
/// two of its letters, and a word or two in any case. In 4,990 public files 96
/// texts of such a font on a page lack letters. Those that lack more are in two
/// files. The others with so many letters missing lack whole words and signs,
/// and those with so many words torn are headings of a few words.
const ONE_LETTER_IN: usize = 10;
const ONE_WORD_IN: usize = 4;
const A_FEW: usize = 3;

/// What the text of a font on a page lacks.
#[derive(Default)]
struct Lack {
    letters: usize,
    missing: usize,
    words: usize,
    torn: usize,
}

/// The letters since the last blank, sign or gap.
#[derive(Default)]
struct Word {
    known: bool,
    gap: bool,
    torn: bool,
}

impl Word {
    fn read(&mut self, known: bool) {
        self.torn |= known && self.gap;
        self.gap |= self.known && !known;
        self.known |= known;
    }

    fn end(&mut self, lack: &mut Lack) {
        let Self { known, torn, .. } = std::mem::take(self);
        lack.words += usize::from(known);
        lack.torn += usize::from(torn);
    }
}

/// Take the letters of such fonts for unknown ones, all of them.
pub(crate) fn leave_out(spans: &mut [TextSpan], fonts: &[Option<PageFont>]) {
    let font_of = |span: &TextSpan| {
        let font = fonts.get(span.sequence)?.as_ref()?;
        font.is_read_by_order().then(|| Arc::as_ptr(font.shared()))
    };
    let mut found: HashMap<_, (Lack, Word, [f32; 2])> = HashMap::new();
    for span in spans.iter() {
        let Some(font) = font_of(span) else { continue };
        let (lack, word, end) = found.entry(font).or_default();
        // One word can be shown letter by letter.
        let near = 0.1 * span.font_size.abs();
        let place = &span.bbox;
        if (place.x - end[0]).abs() > near || (place.y - end[1]).abs() > near {
            word.end(lack);
        }
        for c in span.text.chars() {
            let known = c != '\u{fffd}';
            lack.letters += usize::from(!c.is_whitespace());
            lack.missing += usize::from(!known);
            match !known || c.is_alphanumeric() {
                true => word.read(known),
                false => word.end(lack),
            }
        }
        *end = [place.x + place.width, place.y];
    }
    found.retain(|_, (lack, word, _)| {
        word.end(lack);
        ONE_LETTER_IN * lack.missing > lack.letters
            && ONE_WORD_IN * lack.torn > lack.words
            && lack.torn >= A_FEW
    });
    if found.is_empty() {
        return;
    }
    for span in spans {
        if font_of(span).is_some_and(|font| found.contains_key(&font)) {
            let unknown = |c: char| if c.is_whitespace() { c } else { '\u{fffd}' };
            span.text = span.text.chars().map(unknown).collect();
        }
    }
}
