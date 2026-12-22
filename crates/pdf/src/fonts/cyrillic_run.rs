// Added by DocTwill to pdf_oxide 0.3.78.
//! The Cyrillic letters of a font that only numbers its glyphs. They stand
//! together in the order of Unicode in nearly all fonts, wherever that begins.
use super::character_order::{Order, WINDOWS};
use super::glyph_likeness::fits;
use super::glyph_order::{Reading, LEAST};
use super::shown_glyphs::{Shown, NUMBERINGS};
use std::collections::HashMap;

const FIRST: u32 = 0x410;
const COUNT: u32 = 64;

/// Letters that must stand near each other.
const ENOUGH: usize = LEAST + 2;

/// The letters of other languages before and behind them. The common fonts of
/// Windows leave out two that Unicode has.
const AROUND: [(&str, &str); 2] = [
    ("ЁЂЃЄЅІЇЈЉЊЋЌЎЏ", "ёђѓєѕіїјљњћќўџҐґ"),
    ("ЀЁЂЃЄЅІЇЈЉЊЋЌЍЎЏ", "ѐёђѓєѕіїјљњћќѝўџ"),
];

/// The Cyrillic letters of a font.
pub(super) struct Run {
    pub text: HashMap<u16, char>,
    /// Whether they stand at the place of the fonts of Windows, where nothing
    /// parts the capitals from the small letters.
    is_usual: bool,
}

impl Run {
    /// The capitals of some fonts do not stand before the small letters. Three of
    /// them prove no place of their own.
    pub fn without_a_lone_half(mut self) -> HashMap<u16, char> {
        for is_half in [char::is_uppercase, char::is_lowercase] {
            let count = self.text.values().filter(|c| is_half(**c)).count();
            if !self.is_usual && count < LEAST / 2 {
                self.text.retain(|_, c| !is_half(*c));
            }
        }
        self.text
    }
}

/// Look for the Cyrillic letters.
pub(super) fn find(glyphs: &[Shown]) -> Option<Run> {
    for numbering in NUMBERINGS {
        let numbered = glyphs
            .iter()
            .filter_map(|glyph| Some((glyph.numbers[numbering as usize]?, glyph)));
        let mut numbered: Vec<(u32, &Shown)> = numbered.collect();
        numbered.sort_by_key(|(number, _)| *number);
        let starts = starts(&numbered).into_iter();
        let proven = starts.filter_map(|start| {
            let guess = |number: u32| letter(start, number);
            let mut reading = Reading::new(glyphs, numbering, &guess)?;
            reading.share = 1.;
            reading.is_proven(2, 5, 0.85).then_some((start, reading))
        });
        let mut proven: Vec<(u32, Reading)> = proven.collect();
        proven.sort_by(|a, b| b.1.rank().total_cmp(&a.1.rank()));
        let mut proven = proven.into_iter();
        let Some((start, best)) = proven.next() else {
            continue;
        };
        // The places next to the right one must be much worse.
        if proven.any(|(_, other)| 4. * other.rank() >= 3. * best.rank()) {
            return None;
        }
        let mut text: HashMap<u16, char> = best.text.into_iter().collect();
        for (before, behind) in AROUND {
            let first = start.checked_sub(before.chars().count() as u32);
            let around = |number: u32| {
                let place = |start: u32| usize::try_from(number.checked_sub(start)?).ok();
                let before = first.and_then(|first| before.chars().nth(place(first)?));
                before.or_else(|| behind.chars().nth(place(start + COUNT)?))
            };
            let read = numbered
                .iter()
                .filter_map(|(number, glyph)| Some((glyph, around(*number)?)));
            let read: Vec<_> = read.collect();
            let fits = |(glyph, c): &(&&Shown, char)| fits(*c, glyph.form, best.heights);
            if read.iter().all(fits) {
                text.extend(read.iter().map(|(glyph, c)| (glyph.key, *c)));
                break;
            }
        }
        let mut orders = [Order::ARIAL, Order::VERDANA].iter();
        let is_usual = orders.any(|order| order.character(start, WINDOWS) == Some('А'));
        return Some(Run { text, is_usual });
    }
    None
}

/// The letter for a number, if the capital А has the number `start`.
fn letter(start: u32, number: u32) -> Option<char> {
    let place = number.checked_sub(start).filter(|place| *place < COUNT)?;
    char::from_u32(FIRST + place)
}

/// The numbers that the capital А can have: from there on nearly all glyphs hang
/// below the line where the letters do.
fn starts(numbered: &[(u32, &Shown)]) -> Vec<u32> {
    let hangs = |c: char| matches!(c, 'Д' | 'Ц' | 'Щ' | 'д' | 'р' | 'у' | 'ф' | 'ц' | 'щ');
    let mut starts = Vec::new();
    for (at, window) in numbered.windows(ENOUGH).enumerate() {
        let behind = at.checked_sub(1).map_or(0, |at| numbered[at].0 + 1);
        let first = behind.max((window[ENOUGH - 1].0 + 1).saturating_sub(COUNT));
        starts.extend((first..=window[0].0).filter(|start| {
            let (mut count, mut wrong) = (0, 0);
            let letters = numbered[at..]
                .iter()
                .map_while(|(number, glyph)| Some((letter(*start, *number)?, glyph.form)));
            for (c, form) in letters {
                count += 1;
                wrong += u32::from(hangs(c) != (form.low < -0.07 * form.high));
                // More of them can never be a tenth of all.
                if 10 * wrong > COUNT {
                    break;
                }
            }
            10 * wrong <= count
        }));
    }
    starts
}
