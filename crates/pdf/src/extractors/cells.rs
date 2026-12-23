//! Words that are spread over cells of one width.
//!
//! The LaTeX package `listings` sets code in columns, also in a font whose
//! letters differ in width. A word of `n` letters gets a box of `n` cells, and
//! the room that its letters leave is shared out evenly between them. So the
//! gaps are the same within a word, differ from one word to the next, and can
//! be wider than a space: `s t r u c t`. But the letters and the gaps of every
//! word add up to whole cells. Where many words agree on the width of a cell,
//! the gaps between words tell exactly how many cells are left blank.
use super::text::spaced_script;
use crate::content::operators::{Operator, TextElement};
use crate::content::parser::execute_with_recovery;
use crate::fonts::unicode_decode::TextCharIter;
use crate::fonts::{FontInfo, FontSet};

/// How far the moves within one word differ, in thousandths of an em. The
/// writer rounds each of them.
const ROUNDED: f32 = 2.5;
/// The least gap within a word that is taken as a sign of cells.
const SPREAD: f32 = 20.0;
/// How far a gap between words may be from whole cells, in cells.
const EXACT: f32 = 0.02;
/// How many words must agree on the width of a cell.
const WORDS: usize = 4;
/// The most glyphs of a word, and the most sizes of a page that are looked at.
const LONGEST: usize = 64;
const SIZES: usize = 64;

/// Where the package leaves room in the box of a word.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Room {
    /// On both sides, as wide as between two letters.
    Around,
    After,
    Before,
}

/// The cells of the text of one size.
#[derive(Clone, Copy, Debug)]
struct Cells {
    /// Their width in thousandths of the font size.
    width: f32,
    room: Room,
}

/// The cells of a content stream, by the size of the font.
#[derive(Clone, Debug, Default)]
pub(super) struct Columns(Vec<(f32, Cells)>);

/// What the moves of an array of strings part.
pub(super) struct Parted {
    /// For each element whether it is a move over blank cells.
    pub moves: Vec<bool>,
    /// The room before the first word and after the last one, in thousandths
    /// of the font size.
    pub before: f32,
    pub after: f32,
}

struct Glyph {
    /// The elements of the array that move the pen before it.
    moves: std::ops::Range<usize>,
    gap: f32,
    width: f32,
    /// Whether it is a letter of a script that puts blanks between words.
    letter: bool,
}

/// The glyphs of an array of strings.
fn glyphs(array: &[TextElement], font: &FontInfo) -> Vec<Glyph> {
    let letter = |c: char| c.is_alphabetic() && spaced_script(c);
    let mut found: Vec<Glyph> = Vec::new();
    let (mut start, mut gap) = (0, 0.0);
    for (at, element) in array.iter().enumerate() {
        match element {
            TextElement::Offset(by) => gap -= by,
            TextElement::String(text) => {
                for (code, length) in TextCharIter::new(text, Some(font)) {
                    let width = font.width_for_code(code, length);
                    let text = font.glyph_text(code.into(), length);
                    found.push(Glyph {
                        moves: start..at,
                        gap,
                        width,
                        letter: text.is_some_and(|text| text.contains(letter)),
                    });
                    (start, gap) = (at, 0.0);
                }
                start = at + 1;
            }
        }
    }
    found
}

/// Whether an array holds a word of four letters or more in even gaps.
pub(super) fn spread(array: &[TextElement]) -> bool {
    let gap = |part: &[TextElement]| match part {
        [TextElement::Offset(by), TextElement::String(text)] if text.len() <= 2 => -by,
        _ => 0.0,
    };
    array.windows(6).any(|part| {
        let gaps = [gap(&part[..2]), gap(&part[2..4]), gap(&part[4..])];
        gaps.iter()
            .all(|gap| *gap >= SPREAD && (gap - gaps[0]).abs() <= ROUNDED)
    })
}

/// After the glyphs from `at` that stand in even gaps.
fn even(glyphs: &[Glyph], at: usize) -> usize {
    let Some(second) = glyphs.get(at + 1) else {
        return at + 1;
    };
    let same = |glyph: &&Glyph| (glyph.gap - second.gap).abs() <= ROUNDED;
    // The gap of two moves beyond the numbers is no number, and equals nothing, not even itself.
    let more = glyphs[at + 2..].iter().take(LONGEST - 1).take_while(same);
    at + 2 + more.count()
}

/// Glyphs that may stand in one box.
#[derive(Clone, Copy)]
struct Word {
    /// After its last glyph.
    end: usize,
    /// The room before its first glyph and after its last one.
    before: f32,
    after: f32,
}

impl Columns {
    /// Look for cells in a content stream.
    pub fn find(content: &[u8], fonts: &FontSet) -> Self {
        // Of each word in even gaps, the width of a cell for both ways to
        // leave room, by the size of the font.
        let mut sizes: Vec<(f32, Vec<[f32; 2]>)> = Vec::new();
        let (mut font, mut size) = (None, 0.0);
        let _ = execute_with_recovery(content, |op| {
            match &op {
                Operator::Tf {
                    font: name,
                    size: to,
                } => (font, size) = (fonts.get(name), to.abs()),
                Operator::TJ { array } if array.len() >= 5 => {
                    let Some(font) = &font else { return Ok(()) };
                    let glyphs = glyphs(array, font);
                    let mut at = 0;
                    while at + 1 < glyphs.len() {
                        let end = even(&glyphs, at);
                        let word = &glyphs[at..end];
                        // The last glyph may be the first one of the next word.
                        at = end - 1;
                        let gap = word[1].gap;
                        let letters = word.iter().all(|glyph| glyph.letter);
                        if word.len() < 3 || gap < SPREAD || !letters {
                            continue;
                        }
                        let count = word.len() as f32;
                        let wide: f32 = word.iter().map(|glyph| glyph.width).sum();
                        let widths = [1.0, 0.0].map(|more| (wide + (count + more) * gap) / count);
                        let known = sizes.iter().position(|(known, _)| *known == size);
                        match known {
                            Some(at) => sizes[at].1.push(widths),
                            None if sizes.len() < SIZES => sizes.push((size, vec![widths])),
                            None => {}
                        }
                    }
                }
                _ => {}
            }
            Ok(())
        });
        let cells = |(size, words): &(f32, Vec<[f32; 2]>)| {
            // The most words that agree on a width, and that width.
            let agree = |kind: usize| {
                let mut widths: Vec<f32> = words.iter().map(|word| word[kind]).collect();
                widths.sort_by(f32::total_cmp);
                let (mut start, mut best) = (0, (0, 0.0));
                for (end, width) in widths.iter().enumerate() {
                    while widths[start] < width * (1.0 - EXACT / 2.0) {
                        start += 1;
                    }
                    let count = end + 1 - start;
                    if count > best.0 {
                        best = (count, widths[start + count / 2]);
                    }
                }
                best
            };
            let (around, one) = (agree(0), agree(1));
            let ((count, width), room) = match around.0 >= one.0 {
                true => (around, Room::Around),
                false => (one, Room::After),
            };
            let enough = count >= WORDS && 2 * count > words.len() && width > 0.0;
            enough.then_some((*size, Cells { width, room }))
        };
        Self(sizes.iter().filter_map(cells).collect())
    }

    /// Which moves of an array part words, if its glyphs fill cells.
    pub fn parted(&self, array: &[TextElement], font: &FontInfo, size: f32) -> Option<Parted> {
        let (_, cells) = self.0.iter().find(|(known, _)| *known == size)?;
        let glyphs = glyphs(array, font);
        let read = |room| cells.with(room).read(&glyphs, array.len());
        match cells.room {
            Room::Around => read(Room::Around),
            _ => read(Room::After).or_else(|| read(Room::Before)),
        }
    }
}

impl Cells {
    fn with(self, room: Room) -> Self {
        Self { room, ..self }
    }

    /// The words that can begin with a glyph, the longest one first and the
    /// glyph alone last.
    fn words(&self, glyphs: &[Glyph], at: usize) -> Vec<Word> {
        let mut found = Vec::new();
        let mut wide = 0.0;
        for end in at + 1..=even(glyphs, at).min(glyphs.len()) {
            let count = end - at;
            wide += glyphs[end - 1].width;
            // The package leaves room for one more gap before a comma.
            for more in [1, 0] {
                let gaps = count + usize::from(self.room == Room::Around) + more;
                let gap = (count as f32 * self.width - wide) / gaps as f32;
                let fits = match count {
                    1 => more == 0,
                    _ => (gap - glyphs[at + 1].gap).abs() <= ROUNDED,
                };
                if fits {
                    let own = usize::from(self.room != Room::Before);
                    found.push(Word {
                        end,
                        before: if self.room == Room::After { 0.0 } else { gap },
                        after: gap * (own + more) as f32,
                    });
                }
            }
        }
        found.reverse();
        found
    }

    /// How many cells are left blank between two words.
    fn blank(&self, glyphs: &[Glyph], word: Word, next: Word) -> f32 {
        (glyphs[word.end].gap - word.after - next.before) / self.width
    }

    /// The words that can follow a word, and whether whole cells part them.
    fn next(&self, glyphs: &[Glyph], word: Word) -> (Vec<Word>, bool) {
        let mut words = self.words(glyphs, word.end);
        let whole = |next: &Word| {
            let blank = self.blank(glyphs, word, *next);
            (blank - blank.round()).abs() <= EXACT && blank.round() >= 0.0
        };
        let exact = words.iter().any(whole);
        if exact {
            words.retain(whole);
        }
        (words, exact)
    }

    fn read(&self, glyphs: &[Glyph], elements: usize) -> Option<Parted> {
        let mut found = Parted {
            moves: vec![false; elements],
            before: 0.0,
            after: 0.0,
        };
        // Gaps that the cells explain, and gaps that they do not.
        let (mut right, mut wrong) = (0, 0);
        let mut words = self.words(glyphs, 0);
        let mut at = 0;
        // The longest word that whole cells part from the next one.
        let ends = |word: &&Word| word.end == glyphs.len() || self.next(glyphs, **word).1;
        while let Some(&word) = words.iter().find(ends).or(words.first()) {
            if at == 0 {
                found.before = word.before;
            }
            right += word.end - at - 1;
            found.after = word.after;
            at = word.end;
            let exact;
            (words, exact) = self.next(glyphs, word);
            if let Some(next) = words.first() {
                right += usize::from(exact);
                wrong += usize::from(!exact);
                let blank = self.blank(glyphs, word, *next).round();
                found.moves[glyphs[at].moves.clone()].fill(blank >= 1.0);
            }
        }
        (right > 2 * wrong).then_some(found)
    }
}
