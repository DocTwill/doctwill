// Added by DocTwill to pdf_oxide 0.3.78.
//! Which figures and signs stand in the order of the letters.
//!
//! The letters prove by their heights and widths how the glyphs are numbered. That
//! says nothing of the figures, which are all equally high and wide. If a font lacks
//! one sign between `9` and `A`, its figures stand one place off the letters, and
//! 2019 would be read as 1908 without a trace.
//!
//! So the glyphs below the letters prove their places themselves: 0, 4, 6, 8 and 9
//! by their holes, 1 by being narrow, each sign by what tells it from the next. An
//! order slips as a whole, from some glyph down. A glyph is therefore read if the
//! forms from the lowest glyph up to it go with their places better than with any
//! place that is one to three steps beside.
use super::glyph_likeness::{can_be_as_wide, fits, is_same, Likeness};
use super::shown_glyphs::Shown;

/// The place that the letters give a glyph, and those beside it.
const STEPS: [i32; 7] = [0, -1, 1, -2, 2, -3, 3];

/// The heights of a small x and of a capital, and the widths, by the letters.
#[derive(Clone, Copy)]
pub(super) struct Letters {
    pub heights: (f32, f32),
    pub likeness: Option<Likeness>,
}

/// How many glyphs speak against each of the steps.
type Against = [usize; STEPS.len()];

fn is_proven(against: &Against) -> bool {
    let (own, others) = (against[0], &against[1..]);
    others.iter().all(|count| *count > own)
}

/// Whether a character from `!` to `~` has so many holes in most fonts.
fn has_holes(c: char, holes: usize) -> bool {
    match c {
        '&' | 'g' => matches!(holes, 1 | 2),
        // Some draw the bar above and below the letter only.
        '$' => holes != 1,
        '%' | '8' | 'B' => holes == 2,
        '#' | '0' | '4' | '6' | '9' | '@' | 'A' | 'D' | 'O'..='R' => holes == 1,
        'a' | 'b' | 'd' | 'e' | 'o'..='q' => holes == 1,
        _ => holes == 0,
    }
}

impl Letters {
    /// Whether a glyph has the edges of a character, but not its holes. A zero can
    /// have a stroke through it, and 4, 6 and 9 can be open.
    fn has_other_holes(self, c: char, glyph: &Shown) -> bool {
        let holes = glyph.form.lines.map(|lines| lines.holes);
        glyph.known.is_none()
            && holes.is_some_and(|holes| match (c, holes) {
                ('0', 2) | ('4' | '6' | '9' | '#' | '@' | '&', 0) | ('$', _) => false,
                _ => !has_holes(c, holes),
            })
            && fits(c, glyph.form, self.heights)
    }

    /// Whether a glyph can hardly be this character.
    fn is_other(self, c: char, glyph: &Shown) -> bool {
        match glyph.known {
            Some(known) => !is_same(known, c),
            None => {
                !fits(c, glyph.form, self.heights)
                    || self.has_other_holes(c, glyph)
                    || is_turned(c, glyph)
            }
        }
    }

    /// Whether a glyph looks unlike this character in nearly every font, by one
    /// of the things that tell the figures and signs from each other. Each bound
    /// holds for 97 of 100 fonts and more.
    fn is_unlike(self, c: char, glyph: &Shown) -> bool {
        let form = glyph.form;
        if glyph.known.is_some() || self.is_other(c, glyph) {
            return self.is_other(c, glyph);
        }
        let is_wide = |width: f32| can_be_as_wide(c, width, self.likeness);
        let hangs = form.low < -0.07 * self.heights.0;
        let is_unlike = !form.width.is_none_or(is_wide)
            || match c {
                '$' => !hangs,
                '!' | '%' | '&' | '.' | ':' => hangs,
                '*' => form.slim < 0.5,
                '1' => form.slim > 0.62,
                '0'..='9' => form.slim < 0.5,
                _ => false,
            };
        is_unlike
            || form.lines.is_some_and(|lines| {
                let is_parted = matches!(c, '!' | '"' | '%' | ':' | ';' | '=' | '?' | 'i' | 'j');
                let ends = match c {
                    '#' => lines.top < 0.33,
                    '$' | '&' => lines.top > 0.33,
                    // The 2 stands on a line, 5 and 7 hang from one.
                    '0' | '6' | '8' | '9' => lines.foot > 0.7 || lines.top > 0.6,
                    '2' | '4' => lines.top > 0.6,
                    '3' | '7' => lines.foot > 0.7,
                    '5' => lines.foot > 0.7 || lines.top > 0.95,
                    _ => false,
                };
                ends || !has_holes(c, lines.holes) || (lines.pieces > 1) != is_parted
            })
    }

    /// The figures and signs whose places are proven. `low` are the glyphs below
    /// the letters, with the characters that the shift of the letters gives them.
    pub fn prove(self, mut low: Vec<(char, &Shown)>) -> Vec<(u16, char)> {
        low.sort_by_key(|(c, _)| *c);
        let mut against = Against::default();
        let mut proven = Vec::new();
        // The figures stand in one row in every font, and so do two brackets.
        let is_row =
            |a: char, b: char| a.is_ascii_digit() && b.is_ascii_digit() || (a, b) == ('(', ')');
        for part in low.chunk_by(|a, b| is_row(a.0, b.0)) {
            let is_enclosed = is_proven(&against);
            let own = STEPS.map(|step| {
                let is_against = |(c, glyph): &&(char, &Shown)| {
                    let c = u32::from(*c).checked_add_signed(step);
                    self.is_unlike(c.and_then(char::from_u32).unwrap_or_default(), glyph)
                };
                part.iter().filter(is_against).count()
            });
            for (all, own) in against.iter_mut().zip(own) {
                *all += own;
            }
            let is_misfit = |(c, glyph): &&(char, &Shown)| self.is_other(*c, glyph);
            let misfits = part.iter().filter(is_misfit).count();
            let is_read = if part[0].0.is_ascii_digit() {
                // The figures are read together or not at all, for a number that
                // lacks one is a wrong number.
                is_proven(&against)
                    && own[1..].iter().all(|count| *count >= misfits)
                    && 2 * misfits <= part.len()
                    && !part
                        .iter()
                        .any(|(c, glyph)| self.has_other_holes(*c, glyph))
            } else {
                // Between two proven places a sign may be drawn as its maker likes.
                is_enclosed || misfits == 0 && is_proven(&against)
            };
            if is_read {
                proven.extend(part.iter().map(|(c, glyph)| (glyph.key, *c)));
            }
        }
        proven
    }
}

/// Whether a bracket opens to the other side.
fn is_turned(c: char, glyph: &Shown) -> bool {
    glyph.form.lines.is_some_and(|lines| match c {
        '(' | '<' | '[' | '{' => lines.side < -0.05,
        ')' | '>' | ']' | '}' => lines.side > 0.05,
        _ => false,
    })
}
