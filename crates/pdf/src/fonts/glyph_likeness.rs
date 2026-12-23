// Added by DocTwill to pdf_oxide 0.3.78.
//! What a glyph must look like to be a certain character.
//!
//! A letter stands on the line or hangs below it, it is as high as an x or as a
//! capital, and it is narrow like an i or wide like an m. Fonts differ in all of
//! that, but less than the letters do. So a glyph is compared with the character
//! of two common fonts, one with serifs and one without, carried over to the
//! heights and the width of its own font.
use super::glyph_forms::FORMS;
use super::outline_edges::{Ink, Lines, Mark};
use unicode_normalization::UnicodeNormalization;

/// How far an edge may lie from the one of a common font, in heights of an x.
/// The steps between the heights of letters are 0.4 of it.
const SLACK: f32 = 0.16;

/// The heights of a small x and of a capital H in the two common fonts.
const HEIGHTS: [(f32, f32); 2] = [(528., 688.), (459., 655.)];

/// A glyph with ink: its width, and where the ink ends below and above.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Form {
    /// `None` if the file does not tell it.
    pub width: Option<f32>,
    pub low: f32,
    pub high: f32,
    /// How wide the ink is, in heights of its own.
    pub slim: f32,
    pub mark: Option<Mark>,
    pub lines: Option<Lines>,
}

impl Form {
    pub fn new(ink: &Ink, width: Option<f32>) -> Self {
        Self {
            width,
            low: ink.low,
            high: ink.high,
            slim: ink.slim,
            mark: ink.mark,
            lines: ink.lines,
        }
    }
}

/// Greek and Cyrillic letters and drawn signs. A few of them behind Latin letters
/// are more likely glyphs of another order that look alike.
pub(super) fn script(c: char) -> Option<usize> {
    match c {
        '\u{370}'..'\u{400}' => Some(0),
        '\u{400}'..'\u{530}' => Some(1),
        '\u{2190}'..'\u{2700}' => Some(2),
        _ => None,
    }
}

/// What the two common fonts tell of a character.
pub(super) fn known_form(c: char) -> Option<&'static [i16; 6]> {
    let code = u16::try_from(u32::from(c)).ok()?;
    let place = FORMS.binary_search_by_key(&code, |(code, _)| *code).ok()?;
    Some(&FORMS[place].1)
}

/// Whether a letter has the height of an x or of a capital, without an accent.
fn is_low(c: char, height: f32) -> bool {
    known_form(c).is_some_and(|known| f32::from(known[2]) < 1.1 * height)
}

fn median(mut values: Vec<f32>) -> Option<f32> {
    let half = values.len() / 2;
    (!values.is_empty()).then(|| *values.select_nth_unstable_by(half, f32::total_cmp).1)
}

/// The height of a small x and of a capital, if the characters are right.
pub(super) fn heights(read: &[(char, Form)]) -> Option<(f32, f32)> {
    let of = |wanted: fn(char) -> bool| {
        let found = read.iter().filter(|(c, _)| wanted(*c));
        median(found.map(|(_, form)| form.high).collect())
    };
    let small = of(|c| c.is_lowercase() && is_low(c, HEIGHTS[0].0));
    let capital = of(|c| c.is_uppercase() && is_low(c, HEIGHTS[0].1))
        .or_else(|| of(|c| matches!(c, 'b' | 'd' | 'h' | 'k' | 'l')).map(|high| 0.96 * high))
        .or_else(|| of(|c| c.is_ascii_digit()));
    let (small, capital) = match (small, capital) {
        (Some(small), Some(capital)) => (small, capital),
        (Some(small), None) => (small, 1.42 * small),
        (None, Some(capital)) => (0.72 * capital, capital),
        (None, None) => return None,
    };
    (small > 0. && capital > 1.05 * small).then_some((small, capital))
}

/// The characters that hang below the line in some fonts only.
pub(super) fn can_hang(c: char) -> bool {
    matches!(c, 'f' | 'J' | 'Q' | 'ƒ' | 'ﬁ' | 'ﬂ')
}

/// Whether a glyph has the edges of a character in one of the common fonts,
/// carried over to the heights of this one.
pub(super) fn fits(c: char, form: Form, (small, capital): (f32, f32)) -> bool {
    let Some(known) = known_form(c) else {
        return false;
    };
    let slack = SLACK * small;
    let near = |a: f32, b: f32, slack: f32| (a - b).abs() <= slack;
    if c.is_ascii_digit() {
        // Old figures go up and down like small letters.
        let (low, high) = match c {
            '0'..='2' => (0., small),
            '6' | '8' => (0., capital),
            _ => (capital - 2. * small, small),
        };
        let is_old =
            near(form.low, low.min(-0.07 * small), 2. * slack) || near(form.low, low, slack);
        let is_old = is_old && near(form.high, high, slack);
        return is_old || near(form.low, 0., slack) && near(form.high, capital, 1.5 * slack);
    }
    HEIGHTS.iter().enumerate().any(|(font, &(x, cap))| {
        let edge = |at: usize| f32::from(known[3 * font + at]);
        let (low, high) = (edge(1), edge(2));
        let carried = |y: f32| match y <= x {
            true => y * small / x,
            false => small + (y - x) * (capital - small) / (cap - x),
        };
        if low > 0.4 * x && high > 1.1 * x {
            // Quotes, accents and raised signs hang at any height above.
            return form.low > 0.3 * small
                && form.high > small
                && form.high < 1.3 * capital
                && near(form.high - form.low, (high - low) * small / x, 1.5 * slack);
        }
        let slack_below = if c.is_alphabetic() {
            slack
        } else {
            1.5 * slack
        };
        let below = if low < -0.1 * x {
            form.low < -0.07 * small
        } else {
            near(form.low, carried(low), slack_below)
        };
        let below = below || can_hang(c);
        let slack = if high > 1.1 * x {
            1.5 * slack
        } else {
            slack_below
        };
        below && near(form.high, carried(high), slack)
    })
}

/// The accent above a letter, or the one that a sign is.
pub(super) fn accent(c: char) -> Option<char> {
    Some(match c {
        '´' => '\u{301}',
        'ˆ' => '\u{302}',
        '˜' => '\u{303}',
        '¯' => '\u{304}',
        '˘' => '\u{306}',
        '˙' => '\u{307}',
        '¨' => '\u{308}',
        '˚' => '\u{30a}',
        '˝' => '\u{30b}',
        'ˇ' => '\u{30c}',
        // Beside a high letter it is drawn as a comma.
        'ď' | 'ľ' | 'ť' | 'Ľ' => return None,
        _ => c
            .nfd()
            .nth(1)
            .filter(|c| !matches!(c, '\u{327}' | '\u{328}'))?,
    })
}

/// Whether a glyph is drawn like a character: by its edges, and by the accent
/// above it. `None` if the accent cannot be seen, or if the common fonts do not
/// have the character.
pub(super) fn is_like(c: char, form: Form, heights: (f32, f32)) -> Option<bool> {
    known_form(c)?;
    if !fits(c, form, heights) {
        return Some(false);
    }
    let Some(accent) = accent(c) else {
        // No other letter has a gap between two parts, one above the other.
        let is_parted = form.mark.is_some_and(|mark| !mark.is_alone);
        let is_dotted = matches!(c, 'i' | 'j' | 'і' | 'ј' | 'ﬁ' | 'ĳ') || c.nfd().nth(1).is_some();
        return Some(!is_parted || is_dotted || !c.is_alphabetic());
    };
    // An accent can touch its letter.
    let is_sign = !c.is_alphabetic() || c.nfd().nth(1).is_none();
    let mark = form.mark.filter(|mark| mark.is_alone == is_sign)?;
    let is_one = mark.pieces == 1;
    let is_upright = mark.lean.abs() < 0.3;
    Some(match accent {
        '\u{300}' => mark.lean < -0.3,
        // The Greek accent stands upright.
        '\u{301}' if script(c) == Some(0) => is_one && mark.lean > -0.1,
        '\u{301}' => is_one && mark.lean > 0.3,
        '\u{30b}' => mark.lean > 0.3,
        '\u{302}' => is_one && mark.foot > 1.3 * mark.top,
        '\u{30c}' => mark.top > 1.3 * mark.foot,
        '\u{306}' => is_one && is_upright && mark.width > 1.4 && mark.foot < 1.2 * mark.top,
        '\u{303}' | '\u{304}' => {
            let is_level = (mark.top - mark.foot).abs() <= 0.5 || mark.lean.abs() > 0.4;
            is_one && mark.width > 1.8 && is_level
        }
        '\u{308}' => mark.pieces == 2 && is_upright,
        '\u{307}' | '\u{30a}' => is_one && mark.width < 1.4 && is_upright,
        _ => return None,
    })
}

/// How much the widths of letters and figures go with those of a common font.
#[derive(Clone, Copy, Debug)]
pub(super) struct Likeness {
    /// From -1 to 1 (correlation).
    pub alike: f32,
    /// Which of the two common fonts it is, and how much wider this one is.
    font: usize,
    scale: f32,
}

/// Compare the widths of letters and figures with those of the two common fonts.
/// `None` if they are too few or all the same.
pub(super) fn likeness(read: &[(char, Form)]) -> Option<Likeness> {
    let by = |font: usize| {
        let read = read.iter().filter(|(c, _)| c.is_alphanumeric());
        let widths = read.filter_map(|(c, form)| Some((known_form(*c)?[3 * font], form.width?)));
        let widths: Vec<(f32, f32)> = widths.map(|(a, b)| (f32::from(a), b)).collect();
        let count = widths.len() as f32;
        if count < 4. {
            return None;
        }
        let sums = widths
            .iter()
            .fold((0., 0.), |sum, w| (sum.0 + w.0, sum.1 + w.1));
        let mean = (sums.0 / count, sums.1 / count);
        let (mut both, mut known, mut own) = (0f32, 0f32, 0f32);
        for (a, b) in widths {
            let (a, b) = (a - mean.0, b - mean.1);
            both += a * b;
            known += a * a;
            own += b * b;
        }
        let varies = known > 0. && own > 1e-5 * mean.1 * mean.1 * count;
        varies.then(|| Likeness {
            alike: both / (known * own).sqrt(),
            font,
            scale: mean.1 / mean.0,
        })
    };
    let both = [by(0), by(1)].into_iter().flatten();
    both.max_by(|a, b| a.alike.total_cmp(&b.alike))
}

/// Below this width in thousandths of the em a character is thin. The widths of
/// thin ones vary more.
const THIN: f32 = 400.;

/// Whether a character is about as wide as in the common font, measured by the
/// letters. Its edges alone do not tell a euro from a fraction. In thousands of
/// fonts nearly all of these are from 0.8 to 1.3 times as wide. Thin characters
/// vary more, and so do Greek and Cyrillic letters, which have other forms in
/// italics.
pub(super) fn is_as_wide(c: char, width: f32, likeness: Option<Likeness>) -> bool {
    let is_money = matches!(c, '£' | '¥' | '€' | '¢' | '₣' | '₤');
    let is_checked = (c.is_alphanumeric() || is_money) && script(c).is_none();
    let known = likeness.zip(known_form(c)).filter(|_| is_checked);
    known.is_none_or(|(likeness, known)| {
        let usual = f32::from(known[3 * likeness.font]);
        usual < THIN || (0.75..1.5).contains(&(width / likeness.scale / usual))
    })
}

/// The same for any character, thin ones too, with more room for them.
pub(super) fn can_be_as_wide(c: char, width: f32, likeness: Option<Likeness>) -> bool {
    let known = likeness.zip(known_form(c));
    known.is_none_or(|(likeness, known)| {
        let usual = f32::from(known[3 * likeness.font]);
        let widths = if usual < THIN { 0.5..2. } else { 0.75..1.5 };
        widths.contains(&(width / likeness.scale / usual))
    })
}

/// The same character for the file and for a guess.
pub(super) fn is_same(known: char, guess: char) -> bool {
    let plain = |c: char| match c {
        '\u{ad}' | '\u{2010}' | '\u{2011}' | '−' => '-',
        '’' => '\'',
        '‘' => '`',
        'ˆ' => '^',
        '˜' => '~',
        'μ' => 'µ',
        'Ω' => 'Ω',
        '∆' => 'Δ',
        _ => c,
    };
    known == guess || plain(known) == plain(guess)
}
