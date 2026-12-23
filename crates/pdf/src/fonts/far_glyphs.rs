// Added by DocTwill to pdf_oxide 0.3.78.
//! The glyphs behind `~` of a font whose other letters are read by their order.
//!
//! The makers of fonts do not agree on what follows there. So all orders that are
//! known are tried. Those that the forms of the glyphs speak against are out, and
//! the others must agree.
use super::character_order::Order;
use super::glyph_likeness::{
    accent, can_hang, is_as_wide, is_like, is_same, known_form, script, Likeness,
};
use super::glyph_order::LEAST;
use super::shown_glyphs::{Numbering, Shown};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use unicode_normalization::UnicodeNormalization;

/// Letters of another script, or drawn signs, that must fit behind Latin letters
/// of a font that is not known by its name.
const FEW: usize = 4;

/// What the letters up to `~` tell of a font.
pub(super) struct Font {
    /// The order, if the font is known by its name.
    pub family: Option<Order>,
    pub heights: (f32, f32),
    pub likeness: Option<Likeness>,
    pub widths: BTreeMap<char, f32>,
}

/// The widths of the letters that are read.
pub(super) fn widths(glyphs: &[Shown], text: &HashMap<u16, char>) -> BTreeMap<char, f32> {
    let widths = glyphs
        .iter()
        .filter_map(|glyph| Some((*text.get(&glyph.key)?, glyph.form.width?)));
    widths.collect()
}

/// A glyph, the character that an order gives it, and whether it is drawn like
/// that. `None` if its accent is not seen, which may be another one.
type Said<'a> = (&'a Shown, char, Option<bool>);

/// What an order makes of the glyphs.
struct Read {
    text: BTreeMap<u16, char>,
    /// The letters with an accent that is seen.
    seen: BTreeSet<u16>,
    /// Whether the forms do not speak against it.
    holds: bool,
    is_proven: bool,
}

impl Font {
    /// Read the glyphs behind `~`, by their numbers and the shift that leads from
    /// a number to a character.
    pub fn read(&self, glyphs: &[Shown], numbering: Numbering, shift: i32) -> HashMap<u16, char> {
        let far = glyphs.iter().filter_map(|glyph| {
            let number = glyph.numbers[numbering as usize]?;
            (i64::from(number) + i64::from(shift) > 126).then_some((glyph, number))
        });
        let mut far: Vec<_> = far.collect();
        far.sort_by_key(|(_, number)| *number);
        let orders = match &self.family {
            Some(order) => std::slice::from_ref(order),
            None => Order::behind(shift),
        };
        let read = orders.iter().map(|order| self.read_by(*order, &far, shift));
        let read: Vec<Read> = read.collect();
        // An order that holds as a whole says more than the beginning of another.
        let is_whole = read.iter().any(|order| order.is_proven && order.holds);
        let proven = |order: &&Read| order.is_proven && order.holds >= is_whole;
        let agreed = |glyph: &Shown| {
            let said = |order: &Read| order.text.get(&glyph.key).copied();
            let mut all = read.iter().filter(proven).map(said);
            if let Some(c) = all.next() {
                // All that are proven must agree, and none that can be right may
                // differ.
                let mut rivals = read.iter().filter(|order| order.holds).filter_map(said);
                return c.filter(|_| {
                    all.all(|other| other == c) && rivals.all(|other| Some(other) == c)
                });
            }
            // A letter with an accent that is seen is known where all orders have
            // the same one.
            let mut all = read.iter().filter_map(said);
            let c = all.next().filter(|c| all.all(|other| other == *c));
            c.filter(|_| read.iter().any(|order| order.seen.contains(&glyph.key)))
        };
        far.iter()
            .filter_map(|(glyph, _)| Some((glyph.key, agreed(glyph)?)))
            .collect()
    }

    /// What an order makes of the glyphs, as far as they allow it.
    fn read_by(&self, order: Order, far: &[(&Shown, u32)], shift: i32) -> Read {
        let is_known = self.family == Some(order);
        let said = far.iter().filter_map(|(glyph, number)| {
            let c = order.character(*number, shift)?;
            Some((*glyph, c, self.is_right(glyph, c)))
        });
        let mut said: Vec<Said> = said.collect();
        let is_wrong = |(.., right): &Said| *right == Some(false);
        let wrong = said.iter().filter(|said| is_wrong(said)).count();
        let has = |wanted: char| said.iter().any(|(_, c, _)| *c == wanted);
        // A quotation that begins also ends.
        let ends = (!has('‘') || has('’')) && (!has('“') || has('”') || has('„'));
        let holds = match is_known {
            true => 3 * wrong <= said.len(),
            false => 9 * wrong <= said.len() && ends,
        };
        // Makers leave characters out or put others in. An order can be right up
        // to there.
        if !holds {
            said.truncate(said.iter().position(is_wrong).unwrap_or(0));
        }
        // A single glyph that is drawn in another way does not matter between many
        // that are right.
        let is_right = |(.., right): &&Said| *right == Some(true);
        let count = said.iter().filter(is_right).count();
        if count >= 2 * LEAST && 20 * wrong <= count {
            let last = said.iter().rposition(|said| is_right(&said));
            for (glyph, _, right) in &mut said[..last.unwrap_or(0)] {
                if glyph.known.is_none() {
                    *right = Some(true);
                }
            }
        }
        let has_accent = |(_, c, _): &&Said| accent(*c).is_some();
        let sees_accents = said.iter().filter(is_right).filter(has_accent).count() >= 3;
        let mut counts = [0; 3];
        for script in said
            .iter()
            .filter(is_right)
            .filter_map(|(_, c, _)| script(*c))
        {
            counts[script] += 1;
        }
        said.retain(|(_, c, right)| {
            let is_likely = script(*c).is_none_or(|script| counts[script] >= FEW);
            right.unwrap_or(is_known || sees_accents) && (is_known || is_likely)
        });
        let least = match order {
            _ if !holds => FEW + 1,
            _ if is_known => 1,
            // Of most glyphs it says nothing.
            _ if 2 * said.len() < far.len() => FEW + 1,
            Order::Unicode => 3,
            _ => 2,
        };
        let right = said.iter().filter(|(_, c, _)| self.has_letter(*c)).count();
        // A letter of the right width with an accent that is seen. Where more
        // glyphs do not fit the order than do, it is there by chance.
        let seen = said
            .iter()
            .filter(is_right)
            .filter(has_accent)
            .filter(|(_, c, _)| c.is_alphabetic() && self.has_letter(*c) && wrong <= count);
        Read {
            seen: seen.map(|(glyph, ..)| glyph.key).collect(),
            text: said.iter().map(|(glyph, c, _)| (glyph.key, *c)).collect(),
            holds: holds && right > 0,
            is_proven: right >= least,
        }
    }

    /// Whether the letter without its accent is read, if there is one. An accent
    /// tells nothing of the order without its letter to measure by.
    fn has_letter(&self, c: char) -> bool {
        let base = c.nfd().next();
        base.is_none_or(|base| base == c || self.widths.contains_key(&base))
    }

    /// Whether a glyph is drawn like a character and as wide.
    pub fn is_right(&self, glyph: &Shown, c: char) -> Option<bool> {
        if let Some(known) = glyph.known {
            return Some(is_same(known, c));
        }
        // A letter with an accent is as wide as without it, except for thin ones.
        let base = c.nfd().next().filter(|base| *base != c);
        let base = base.filter(|base| !matches!(base, 'i' | 'l' | 't' | 'd' | 'L'));
        let width = base.and_then(|base| self.widths.get(&base));
        let is_wide = match (width, glyph.form.width) {
            (Some(base), Some(width)) => (base - width).abs() <= 0.06 * base,
            (None, Some(width)) => is_as_wide(c, width, self.likeness),
            _ => true,
        };
        // A letter that stands on the line does so in every font.
        let stands = known_form(c).is_some_and(|known| c.is_alphabetic() && known[1].abs() <= 20);
        let stands = stands && !can_hang(c);
        if !is_wide || stands && glyph.form.low.abs() > 0.1 * self.heights.0 {
            return Some(false);
        }
        is_like(c, glyph.form, self.heights)
    }
}
