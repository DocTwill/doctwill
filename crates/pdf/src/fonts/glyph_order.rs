// Added by DocTwill to pdf_oxide 0.3.78.
//! The characters of a font that only numbers its glyphs.
//!
//! Many programs put a font into a file without saying which glyph is which
//! character. There is no ToUnicode, and a glyph has a number instead of a name:
//! its place in the font program, or a name such as C84. The number is rarely
//! arbitrary. In nearly every font the glyphs stand in the order of the
//! characters, so that one shift leads from the number to the character. It is 0
//! where the number is the code of the character, and 29 in the fonts of Windows.
//! For the characters behind `~` there are a few orders that all makers of fonts
//! know.
//!
//! Which shift it is, and whether there is one, is a guess, and wrong letters are
//! worse than none. So the glyphs must prove it by their form. A guess counts if
//! nearly all glyphs have the edges of the characters that it gives them, and if
//! their widths go with the widths of common fonts. Without that the glyphs stay
//! without a character, and so does a glyph that does not fit its own one,
//! whatever the others prove. Figures and signs must prove their own places.
use super::character_order::{ascii, Order, ADOBE, WINDOWS};
use super::cyrillic_run;
use super::far_glyphs;
use super::figure_proof::Letters;
use super::font_dict::{expand_ligature_char, Encoding, FontInfo};
use super::glyph_likeness::{heights, is_like, is_same, likeness, Likeness};
use super::listed_orders::{characters, letters, lists_for};
use super::shown_glyphs::{shown_glyphs, Numbering, Shown, NUMBERINGS};
use std::collections::HashMap;

/// Glyphs that must fit their characters. One fits by chance in one of two or
/// three cases, so ten do once in some thousands, before their widths count.
/// With five of them one font in ten was read wrongly, with twenty the fonts of
/// titles would stay without letters.
pub(super) const LEAST: usize = 10;

/// How much the widths must go with those of a common font (correlation), and
/// for a shift that is rare. A wrong guess has 0 on average and seldom more than
/// 0.6, a right one 0.9 and more except for handwriting.
const ALIKE: f32 = 0.8;
const VERY_ALIKE: f32 = 0.9;

/// The part of the glyphs that a guess must give a character. A font with an
/// order of its own can have a few capitals where they fit by chance, and its
/// other letters far away. A font that is there as a whole has many glyphs
/// besides letters, but then more than forty letters fit.
const SHARE: f32 = 0.4;
const MANY: usize = 40;

/// The number of the blank in the fonts whose order is listed.
const LISTED_BLANK: u16 = 3;

/// The different figures that tell one version of a font from another.
const FIGURES: usize = 4;

/// All shifts for a number, the usual ones first. Between the start of the font
/// and the blank other makers put none to six glyphs.
const SHIFTS: [i32; 9] = [WINDOWS, 0, ADOBE, 30, 28, 27, 32, 26, 25];

/// What a guess makes of the glyphs.
pub(super) struct Reading {
    /// The glyphs that fit their characters, and those that do not.
    pub text: Vec<(u16, char)>,
    misfits: Vec<(u16, char)>,
    pub likeness: Option<Likeness>,
    /// The part of the glyphs that it gives a character, without those that have
    /// one of another script already.
    pub share: f32,
    pub heights: (f32, f32),
}

impl Reading {
    /// Read the glyphs by a guess: the character for a number.
    pub fn new(
        glyphs: &[Shown],
        numbering: Numbering,
        guess: &dyn Fn(u32) -> Option<char>,
    ) -> Option<Self> {
        let guessed = glyphs.iter().filter_map(|glyph| {
            let c = guess(glyph.numbers[numbering as usize]?)?;
            Some((glyph, c))
        });
        let guessed: Vec<_> = guessed.collect();
        if guessed.len() < LEAST {
            return None;
        }
        let is_open = |glyph: &&Shown| glyph.known.is_none_or(|c| c.is_ascii());
        let open = glyphs.iter().filter(is_open).count();
        let read: Vec<_> = guessed.iter().map(|(glyph, c)| (*c, glyph.form)).collect();
        let heights = heights(&read)?;
        let (right, wrong): (Vec<_>, Vec<_>) =
            guessed.iter().partition(|(glyph, c)| match glyph.known {
                Some(known) => is_same(known, *c),
                None => is_like(*c, glyph.form, heights) != Some(false),
            });
        let keys =
            |read: Vec<(&Shown, char)>| read.iter().map(|(glyph, c)| (glyph.key, *c)).collect();
        Some(Self {
            likeness: likeness(&read),
            share: guessed.len() as f32 / open.max(1) as f32,
            heights,
            text: keys(right),
            misfits: keys(wrong),
        })
    }

    /// Whether the glyphs prove the guess: `more` of them than usual must fit,
    /// and at most this part of a hundred may not.
    pub fn is_proven(&self, more: usize, misfits: usize, alike: f32) -> bool {
        let fits = self.text.len();
        if fits < LEAST + more
            || 100 * self.misfits.len() > misfits * (fits + self.misfits.len())
            || self.share < SHARE && fits < MANY
        {
            return false;
        }
        match self.likeness {
            Some(likeness) => likeness.alike >= alike,
            // All letters of a typewriter have one width. More must fit.
            None => alike == ALIKE && 2 * fits >= 3 * LEAST && 20 * self.misfits.len() <= fits,
        }
    }

    /// The letters, and the figures and signs whose places are proven. In a font
    /// that is sure the letters that do not fit count too.
    fn settled(self, glyphs: &[Shown], is_sure: bool) -> Vec<(u16, char)> {
        let letters = Letters {
            heights: self.heights,
            likeness: self.likeness,
        };
        let is_low = |(_, c): &(u16, char)| *c < 'A';
        let is_spare = |(_, c): &(u16, char)| matches!(c, '['..='`' | '{'..='~');
        let (mut low, text): (Vec<_>, Vec<_>) = self.text.into_iter().partition(is_low);
        let (low_misfits, misfits): (Vec<_>, Vec<_>) = self.misfits.into_iter().partition(is_low);
        low.extend(low_misfits);
        let (spare, mut text): (Vec<_>, Vec<_>) = text.into_iter().partition(is_spare);
        let (spare_misfits, misfits): (Vec<_>, Vec<_>) = misfits.into_iter().partition(is_spare);
        if is_sure {
            text.extend(misfits);
        }
        // An alphabet with more letters than the English one has them in the places
        // of these signs, as in the national forms of ISO 646. A letter can have the
        // edges of the sign, so most of them must fit.
        if spare_misfits.len() < spare.len() {
            text.extend(spare);
            if is_sure {
                text.extend(spare_misfits);
            }
        }
        let guesses: HashMap<u16, char> = low.into_iter().collect();
        let low = glyphs
            .iter()
            .filter_map(|glyph| Some((*guesses.get(&glyph.key)?, glyph)));
        text.extend(letters.prove(low.collect()));
        text
    }

    pub fn rank(&self) -> f32 {
        let alike = self.likeness.map_or(0., |likeness| likeness.alike);
        self.text.len() as f32 - 3. * self.misfits.len() as f32 + alike
    }
}

/// The order of the glyphs of a font, proven by their forms.
#[derive(Clone, Debug)]
pub(super) struct GlyphOrder {
    text: HashMap<u16, char>,
    /// The CID or the byte that stands for a blank, with a glyph or without one.
    blank: Option<u16>,
    /// Whether the CIDs are the numbers of the characters in Unicode.
    is_unicode: bool,
    /// Whether the file itself tells most of the letters. Then the order only
    /// fills the gaps.
    is_told: bool,
}

impl GlyphOrder {
    /// The codes that the file names are read first and by themselves. A font program can
    /// have the same glyphs once more for other codes, and the file gives those a width that
    /// is not theirs.
    fn new(font: &FontInfo) -> Option<Self> {
        if is_pictures(&font.base_font) {
            return None;
        }
        let named = Self::of(font, shown_glyphs(font, false)?);
        if font.program_codes.is_empty() {
            return named;
        }
        let all = shown_glyphs(font, true).and_then(|glyphs| Self::of(font, glyphs));
        match (named, all) {
            (Some(mut named), Some(all)) => {
                let differs =
                    |(key, c): (&u16, &char)| named.text.get(key).is_some_and(|own| own != c);
                if !all.text.iter().any(differs) {
                    for (key, c) in all.text {
                        named.text.entry(key).or_insert(c);
                    }
                }
                Some(named)
            }
            (named, all) => named.or(all),
        }
    }

    fn of(font: &FontInfo, mut glyphs: Vec<Shown>) -> Option<Self> {
        if glyphs.len() < LEAST {
            return None;
        }
        let told = glyphs.iter().filter(|glyph| glyph.known.is_some()).count();
        let is_told = 2 * told > glyphs.len();
        if let Some(text) = read_by_lists(&glyphs, lists_for(&font.base_font)) {
            // The blank has the number 3 in all these fonts, and no ink.
            let is_key =
                |glyph: &Shown| glyph.numbers[Numbering::Place as usize] == Some(glyph.key.into());
            let has_blank = glyphs
                .iter()
                .all(|glyph| is_key(glyph) && glyph.key != LISTED_BLANK);
            return Some(Self {
                text,
                blank: has_blank.then_some(LISTED_BLANK),
                is_unicode: false,
                is_told,
            });
        }
        let run = cyrillic_run::find(&glyphs);
        for glyph in &mut glyphs {
            let read = || run.as_ref()?.text.get(&glyph.key).copied();
            glyph.known = glyph.known.or_else(read);
        }
        let family = Order::of_family(&font.base_font);
        let mut proven = proven(&glyphs, font.subtype == "Type0", family.is_some()).into_iter();
        let Some((numbering, shift, best)) = proven.next() else {
            let mut text = run.map_or_else(HashMap::new, |run| run.without_a_lone_half());
            text.extend(read_as_a_whole(&glyphs, family).unwrap_or_default());
            return (!text.is_empty()).then_some(Self {
                text,
                blank: None,
                is_unicode: false,
                is_told,
            });
        };
        let latin: HashMap<u16, char> = best.text.iter().copied().collect();
        // Two guesses that both hold and differ prove nothing.
        let mut others = proven.flat_map(|(_, _, other)| other.text);
        if others.any(|(key, c)| latin.get(&key).is_some_and(|known| *known != c)) {
            return None;
        }
        // The place of a glyph says more than its form, which a maker is free to
        // draw. A code of one byte can be put to any use.
        let (fits, misfits) = (best.text.len(), best.misfits.len());
        let is_sure = numbering != Numbering::Code || font.subtype == "Type0";
        let is_sure = is_sure && fits >= 2 * LEAST && 20 * misfits <= fits;
        let (heights, likeness) = (best.heights, best.likeness);
        let mut text = run.map_or_else(HashMap::new, |run| run.text);
        text.extend(best.settled(&glyphs, is_sure));
        let far = far_glyphs::Font {
            family: family.filter(|_| shift == WINDOWS),
            heights,
            likeness,
            widths: far_glyphs::widths(&glyphs, &text),
        };
        text.extend(far.read(&glyphs, numbering, shift));
        // The number of the blank is the CID or the byte itself, and it has no ink.
        let is_key = |glyph: &Shown| glyph.numbers[numbering as usize] == Some(glyph.key.into());
        let blank = u16::try_from(32 - shift).ok();
        let is_blank = |blank: &u16| {
            glyphs
                .iter()
                .all(|glyph| is_key(glyph) && glyph.key != *blank)
        };
        let blank = blank.filter(is_blank);
        let is_code = numbering == Numbering::Code && shift == 0 && font.subtype == "Type0";
        Some(Self {
            text,
            blank,
            is_unicode: is_code && are_unicode(&glyphs),
            is_told,
        })
    }
}

/// The guesses for the characters from `!` to `~` that the glyphs prove, the best
/// one first.
fn proven(glyphs: &[Shown], is_composite: bool, is_family: bool) -> Vec<(Numbering, i32, Reading)> {
    let mut proven = Vec::new();
    for numbering in NUMBERINGS {
        for shift in SHIFTS {
            // The codes of a font with 256 of them are not places of glyphs.
            if numbering == Numbering::Code && shift != 0 && !is_composite {
                continue;
            }
            let guess = |number: u32| ascii(number, shift);
            let Some(mut reading) = Reading::new(glyphs, numbering, &guess) else {
                continue;
            };
            // What the other glyphs are is known by the name of the font.
            if shift == WINDOWS && is_family {
                reading.share = 1.;
            }
            let is_proven = match shift {
                0 | WINDOWS => reading.is_proven(0, 10, ALIKE),
                _ => reading.is_proven(2, 3, VERY_ALIKE),
            };
            if is_proven {
                proven.push((numbering, shift, reading));
            }
        }
    }
    proven.sort_by(|a, b| b.2.rank().total_cmp(&a.2.rank()));
    proven
}

/// Read a font whose family has an order of its own, by the lists of its versions. The
/// letters prove a list as they prove a shift.
fn read_by_lists(glyphs: &[Shown], lists: &[&str]) -> Option<HashMap<u16, char>> {
    let lists: Vec<HashMap<u32, char>> = lists.iter().map(|list| characters(list)).collect();
    let guesses = lists
        .iter()
        .flat_map(|list| NUMBERINGS.map(|numbering| (list, numbering)));
    let read = guesses.filter_map(|(list, numbering)| {
        let guess = |number: u32| list.get(&number).copied();
        let ascii = |number: u32| guess(number).filter(char::is_ascii);
        let mut reading = Reading::new(glyphs, numbering, &ascii)?;
        // What the other glyphs are is known by the name of the font.
        reading.share = 1.;
        if !reading.is_proven(0, 10, ALIKE) {
            return None;
        }
        // The place of a glyph says more than its form then.
        let (fits, misfits) = (reading.text.len(), reading.misfits.len());
        let is_sure = fits >= 2 * LEAST && 20 * misfits <= fits;
        let (heights, likeness) = (reading.heights, reading.likeness);
        let mut text: HashMap<u16, char> = reading.settled(glyphs, is_sure).into_iter().collect();
        let font = far_glyphs::Font {
            family: None,
            heights,
            likeness,
            widths: far_glyphs::widths(glyphs, &text),
        };
        let numbered = |glyph: &Shown| glyph.numbers[numbering as usize];
        let far = glyphs.iter().filter_map(|glyph| {
            let c = guess(numbered(glyph)?)?;
            (!c.is_ascii()).then_some((glyph, c))
        });
        let (wrong, right): (Vec<_>, Vec<_>) =
            far.partition(|(glyph, c)| !is_sure && font.is_right(glyph, *c) == Some(false));
        if 3 * wrong.len() <= right.len() {
            text.extend(right.iter().map(|(glyph, c)| (glyph.key, *c)));
        }
        // Where the versions of a font differ, a figure or two fit both of them.
        let is_disputed = |glyph: &&Shown| {
            let number = numbered(glyph);
            let said = |list: &HashMap<u32, char>| list.get(&number?).copied();
            let own = said(list);
            lists.iter().filter_map(said).any(|c| Some(c) != own)
        };
        let disputed: Vec<u16> = glyphs
            .iter()
            .filter(is_disputed)
            .map(|glyph| glyph.key)
            .collect();
        let is_figure = |key: &&u16| text.get(key).is_some_and(char::is_ascii_digit);
        if disputed.iter().filter(is_figure).count() < FIGURES {
            // A number that lacks one of its figures is a wrong number.
            let has_figures = disputed.iter().any(|key| is_figure(&key));
            text.retain(|key, c| !disputed.contains(key) && !(has_figures && c.is_ascii_digit()));
        }
        Some(text)
    });
    read.max_by_key(HashMap::len)
}

/// Read a font for another script. It can have a few Latin letters only, too few
/// to prove a shift. Then the order as a whole must be proven.
fn read_as_a_whole(glyphs: &[Shown], family: Option<Order>) -> Option<Vec<(u16, char)>> {
    let orders = family.map_or(vec![Order::ARIAL, Order::VERDANA], |order| vec![order]);
    let guesses = orders
        .iter()
        .flat_map(|order| [Numbering::Place, Numbering::Code].map(|numbering| (*order, numbering)));
    let mut readings = guesses.filter_map(|(order, numbering)| {
        let guess = |number: u32| match number {
            4..98 => ascii(number, WINDOWS),
            _ => order.character(number, WINDOWS),
        };
        let reading = Reading::new(glyphs, numbering, &guess)?;
        let is_proven = reading.is_proven(2, 5, 0.85);
        is_proven.then(|| reading.settled(glyphs, false))
    });
    readings.next()
}

/// Whether the CIDs of a font can be numbers of Unicode, if those of its Latin
/// letters are. The older codes of Chinese, Japanese and Korean lie among the
/// ideographs and syllables. A font by Unicode has the quotes, the punctuation or
/// the letters of these scripts too, which are far from there.
fn are_unicode(glyphs: &[Shown]) -> bool {
    let has = |wanted: fn(u16) -> bool| glyphs.iter().any(|glyph| wanted(glyph.key));
    let is_east = has(|cid| (0x3400..0xe000).contains(&cid));
    !is_east || has(|cid| matches!(cid, 0x2010..=0x2026 | 0x3001..=0x30ff | 0xff01..=0xff60))
}

impl FontInfo {
    /// The CID or the byte that a code stands for.
    pub(super) fn key_of(&self, code: u32, width: usize) -> Option<u16> {
        let key = u16::try_from(code).ok()?;
        match (&self.code_to_cid, self.subtype == "Type0") {
            (Some(encoding), true) => encoding.cid_for_width(key, width),
            (None, true) if !matches!(self.encoding, Encoding::Identity) => None,
            _ => Some(key),
        }
    }

    /// The text of a glyph by its place in a proven order. For use only after
    /// the usual ways and the proof of a blank have failed.
    pub(super) fn text_by_order(&self, code: u32, width: usize) -> Option<String> {
        if self.tex_slots.is_some() {
            return None;
        }
        let key = self.key_of(code, width)?;
        let order = self.glyph_order.get_or_init(|| GlyphOrder::new(self));
        let order = order.as_ref()?;
        if order.blank == Some(key) {
            return Some(" ".to_owned());
        }
        let c = order.text.get(&key).copied().or_else(|| {
            let is_told = |c: &char| *c > '\u{17f}' && !is_none(*c);
            let c = char::from_u32(key.into()).filter(is_told);
            c.filter(|_| order.is_unicode)
        })?;
        let letters = expand_ligature_char(c).or_else(|| letters(c));
        Some(letters.map_or_else(|| c.to_string(), str::to_owned))
    }

    /// Whether the letters are known by the order of the glyphs alone.
    pub(super) fn is_read_by_order(&self) -> bool {
        let order = self.glyph_order.get().and_then(Option::as_ref);
        order.is_some_and(|order| !order.is_told)
    }

    /// The character that the file itself tells for a CID or a byte.
    pub(super) fn told_character(&self, key: u16) -> Option<char> {
        if self.code_to_cid.is_some() {
            return None;
        }
        let text = self.char_to_unicode_uncached(key.into(), 0)?;
        let mut characters = text.chars();
        let c = characters.next().filter(|_| characters.next().is_none())?;
        (!is_none(c)).then_some(c)
    }
}

/// Whether a character says nothing: a control character, or one for private use.
fn is_none(c: char) -> bool {
    c.is_control() || matches!(c, '\u{e000}'..='\u{f8ff}' | '\u{fff0}'..='\u{ffff}')
}

/// Whether the name of a font says that it has signs in the place of letters.
/// Greek letters and arrows can have the edges of the letters that they replace.
pub(super) fn is_pictures(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let mut parts = [
        "symbol", "dingbat", "wingding", "webding", "marlett", "mtextra",
    ]
    .iter();
    parts.any(|part| name.contains(part))
}
