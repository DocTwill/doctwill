//! Text in fonts that are older than Unicode: Kruti Dev and AARitu for Hindi, SutonnyMJ
//! for Bengali, CirTimes for Serbian, LitNusx for Georgian, Arial Armenian.
//!
//! A file says the codes of such a font, and these are Latin letters and signs:
//! `fgUnh` where the page shows `हिन्दी`. The name of the font tells the code that it
//! has. The words have to look like it too: signs and capital letters stand inside
//! them, `fu;e` or `KwgwU`, far more often than in any language. Neither is a proof
//! alone. Another font can have such a name, and a file can say the right letters
//! for such a font.
//!
//! These fonts draw the parts of a syllable from left to right: the vowel sign "ि"
//! before its consonant, the hook of an "r" behind the syllable that it begins.
//! Unicode writes them as they are spoken.
use super::vowel_signs::{read as characters, write};
use crate::{
    fonts::{
        old_codes::{family, Code, Letters, HOOK, TAIL},
        PageFont,
    },
    layout::TextSpan,
};

/// No syllable has more signs or more joined consonants than this.
const PARTS: usize = 16;

/// A character with its width.
type Char = (char, f32);

/// The code that the name of a font tells.
pub(super) fn code(font: Option<&PageFont>) -> Option<Code> {
    font?.named_glyphs().old
}

/// Whether two resources are one such font. Word gives the glyphs that its simple
/// font cannot have a font of its own, and a word goes on from one to the other.
pub(super) fn are_one(font: &PageFont, other: &PageFont) -> bool {
    let name = |font: &PageFont| {
        let name = font.base_font.split_once('+');
        name.map_or(0, |(subset, _)| subset.len() + 1)
    };
    code(Some(font)).is_some() && font.base_font[name(font)..] == other.base_font[name(other)..]
}

/// What the words in one code on a page say.
#[derive(Default, Clone, Copy)]
struct Words {
    count: usize,
    /// Those that look like the code.
    alike: usize,
    /// Those with letters of a script that no such font has.
    named: usize,
    /// Whether one has "ে" before a letter or "র্" or "্য" behind one, as in the Bengali
    /// code. In other fonts "†" is behind a word and "©" before one.
    bengali: bool,
    /// Curved quotation marks that are the letters which Kruti Dev has at their
    /// codes, and those that Word has set for the straight ones.
    own: usize,
    typed: usize,
}

impl Words {
    fn see(&mut self, code: Code, word: &str) {
        let sign = |c: char| match code {
            // A note stands in brackets and an address has "@" inside in any font.
            Code::Cyrillic => "{}|~^`".contains(c),
            // Figures, fractions and signs, which are the commonest letters of the script.
            Code::Armenian => matches!(c, '²'..='¿' | '×' | '÷'),
            _ => !c.is_alphanumeric() && !".,:!?()-'\"*%/‘’“”…–—".contains(c),
        };
        let letter = |c: char| match code {
            Code::Armenian => c.is_ascii_alphabetic() || matches!(c, '²'..='ý'),
            _ => c.is_ascii_alphabetic(),
        };
        let (mut alike, mut letters) = (false, false);
        let (mut earlier, mut before) = (' ', ' ');
        for c in word.chars() {
            let capital = before.is_ascii_lowercase() && c.is_ascii_uppercase();
            let capital = capital && code != Code::Cyrillic;
            alike |= letter(c) && (capital || before != ' ' && sign(before));
            letters |= before != ' ' && (letter(c) || letter(before));
            self.bengali |= match (before, c) {
                ('†' | '‡', c) => c.is_ascii_alphabetic() || c == '`',
                (before, '©' | '¨') => before.is_ascii_alphabetic(),
                _ => false,
            };
            // "ष्" stands before "ट", "ठ", "ण" and "प", "श्" before "च", "छ", "त", "न", "ल" and "व",
            // at the begin of a word and behind a sound through the nose.
            let first = match c {
                'V' | 'B' | '.' | 'i' | 'Q' => Some(true),
                'p' | 'P' | 'N' | 'r' | 'R' | 'u' | 'U' | 'y' | 'Y' | 'o' | 'O' => Some(false),
                _ => matches!(earlier, ' ' | 'a').then_some(false),
            };
            match (before, first) {
                ('‘' | '’', Some(true)) | ('“' | '”', Some(false)) => self.own += 1,
                ('‘' | '’', Some(false)) | ('“' | '”', Some(true)) => self.typed += 1,
                _ => {}
            }
            (earlier, before) = (before, c);
        }
        let named = |c: char| c >= '\u{370}' && c.is_alphabetic() && code.letters(c).is_none();
        self.count += usize::from(letters);
        self.alike += usize::from(alike);
        self.named += usize::from(word.contains(named));
    }

    fn are_in(&self, code: Code) -> bool {
        // One word of so many looks like the code, at least. Many fonts have a name that
        // ends with "MJ", and "iPhone" and "kHz" a capital letter inside in each of them.
        let (least, known) = match code {
            Code::Bijoy => (4, self.bengali),
            _ => (20, true),
        };
        known && self.alike * least >= self.count && self.alike > self.named
    }

    /// The letter for a curved quotation mark in Kruti Dev. The font has "ष्" at the
    /// codes of ‘ and ’, and "श्" at those of “ and ”. Word sets the same marks for the
    /// straight ones, and these stand for the letters the other way round.
    fn quoted(&self, mark: char) -> Option<&'static str> {
        let own = match (self.own, self.typed) {
            (own, typed) if own > 2 * typed => true,
            (own, typed) if typed > 2 * own => false,
            _ => return None,
        };
        let single = matches!(mark, '‘' | '’');
        Some(if single == own { "ष्" } else { "श्" })
    }

    /// The letters of a glyph between two others. None, if it is not known.
    fn letters(&self, code: Code, word: &[Char], at: usize) -> Option<Letters> {
        let c = word[at].0;
        let next = word.get(at + 1).map(|next| next.0);
        let before = at.checked_sub(1).map(|at| word[at].0);
        Some(Letters::Other(match (code, c) {
            (Code::KrutiDev, '‘' | '’' | '“' | '”') => self.quoted(c)?,
            // The same two dots are the last sound of a syllable and a colon.
            (Code::KrutiDev | Code::Walkman | Code::Ritu, '%')
                if next == Some('&') || before.is_none_or(|c| c.is_ascii_digit()) =>
            {
                ":"
            }
            // Before "ক", "খ", "গ" and "ঘ" half an "ঙ", elsewhere the vowel "ৈ".
            (Code::Bijoy, '•' | '‣') => match next {
                Some('K' | 'L' | 'M' | 'N' | '¶' | 'ÿ') if at > 0 => "ঙ্",
                _ => "ৈ",
            },
            // Behind a whole "র" the "য" is the one that is drawn below.
            (Code::Bijoy, '¨') if before == Some('i') => "\u{200d}্য",
            _ => return code.letters(c),
        }))
    }
}

fn virama(c: char) -> bool {
    matches!(c, '\u{94d}' | '\u{9cd}')
}

fn nukta(c: char) -> bool {
    matches!(c, '\u{93c}' | '\u{9bc}')
}

fn consonant(c: char) -> bool {
    matches!(c, '\u{915}'..='\u{939}' | '\u{995}'..='\u{9b9}' | '\u{9dc}' | '\u{9dd}' | '\u{9df}')
}

/// A vowel sign that is drawn before its consonants.
fn drawn_first(c: char) -> bool {
    matches!(c, '\u{93f}' | '\u{9bf}' | '\u{9c7}' | '\u{9c8}')
}

/// The place of a sign behind its consonant, or none: vowels stand before the signs
/// for a sound through the nose and a breath.
fn rank(c: char) -> Option<u8> {
    match c {
        '\u{93c}' | '\u{9bc}' => Some(0),
        '\u{93e}'..='\u{94c}' | '\u{9be}'..='\u{9cc}' | '\u{9d7}' => Some(1),
        '\u{900}'..='\u{903}' | '\u{981}'..='\u{983}' => Some(2),
        _ => None,
    }
}

/// Two parts of a glyph that Unicode has as one letter.
fn joined(first: char, second: char) -> Option<char> {
    Some(match (first, second) {
        ('अ', 'ा') => 'आ',
        ('अ', 'ॅ') => 'ॲ',
        ('आ', 'े') => 'ओ',
        ('आ', 'ै') => 'औ',
        ('आ', 'ॅ') => 'ऑ',
        ('ए', 'े') => 'ऐ',
        ('ए', 'ॅ') => 'ऍ',
        ('ा', 'े') => 'ो',
        ('ा', 'ै') => 'ौ',
        ('ा', 'ॅ') => 'ॉ',
        ('অ', 'া') => 'আ',
        ('ে', 'া') => 'ো',
        ('ে', 'ৗ') => 'ৌ',
        _ => return None,
    })
}

/// The end of the joined consonants that begin at a place, or that place.
fn consonants(chars: &[Char], at: usize) -> usize {
    let is = |at: usize, kind: fn(char) -> bool| chars.get(at).is_some_and(|c| kind(c.0));
    let (mut next, mut end) = (at, at);
    while is(next, consonant) {
        end = next + 1 + usize::from(is(next + 1, nukta));
        if !is(end, virama) {
            break;
        }
        next = end + 1;
    }
    end
}

/// The begin of the syllable at the end of a text: joined consonants with their signs.
fn syllable(chars: &[Char]) -> Option<usize> {
    let signs = chars
        .iter()
        .rev()
        .take(PARTS)
        .take_while(|c| rank(c.0).is_some());
    let mut at = chars.len() - signs.count();
    let before = |at: usize, kind: fn(char) -> bool| at > 0 && kind(chars[at - 1].0);
    let mut begin = None;
    for _ in 0..PARTS {
        at -= usize::from(before(at, nukta));
        if !before(at, consonant) {
            break;
        }
        at -= 1;
        begin = Some(at);
        if !before(at, virama) {
            break;
        }
        at -= 1;
    }
    begin
}

/// The "इ" at the end of a text, or before a sound through the nose. With a hook above it is an "ई".
fn hooked(chars: &[Char]) -> Option<usize> {
    let mut last = chars.iter().enumerate().rev().take(2);
    let at = last.find(|(_, c)| rank(c.0) != Some(2))?.0;
    (chars[at].0 == 'इ').then_some(at)
}

/// Puts what a glyph shows behind the glyphs before it.
fn put(out: &mut Vec<Char>, c: char, width: f32) -> Option<()> {
    let last = out.last_mut();
    match (last, c) {
        // The bar completes half a letter: "ख्" and "ा" are "ख".
        (Some(last), 'ा') if last.0 == '\u{94d}' => {
            let room = last.1 + width;
            out.pop();
            out.last_mut()?.1 += room;
        }
        (Some(last), c) if virama(c) && last.0 == c => last.1 += width,
        (_, TAIL) => {
            let signs = |c: &Char| rank(c.0).is_some() || virama(c.0);
            let back = out
                .iter()
                .rev()
                .take(PARTS)
                .take_while(|c| signs(c))
                .count();
            let letter = out.len().checked_sub(back + 1)?;
            out[letter].0 = match out[letter].0 {
                'व' => 'क',
                'प' => 'फ',
                'उ' => 'ऊ',
                'र' if back == 0 => {
                    out.push(('ू', width));
                    return Some(());
                }
                _ => return None,
            };
            out[letter].1 += width;
        }
        _ => out.push((c, width)),
    }
    Some(())
}

/// The parts of the syllables of a word as they are spoken. None, if a sign has no letter.
fn spoken(drawn: &[Char]) -> Option<Vec<Char>> {
    let mut chars: Vec<Char> = Vec::with_capacity(drawn.len() + 1);
    let mut at = 0;
    while let Some(&(c, width)) = drawn.get(at) {
        at += 1;
        if drawn_first(c) {
            let nasal = drawn[at..]
                .iter()
                .take_while(|c| rank(c.0) == Some(2))
                .count();
            let end = consonants(drawn, at + nasal);
            if end == at + nasal {
                return None;
            }
            chars.extend_from_slice(&drawn[at + nasal..end]);
            chars.extend_from_slice(&drawn[at - 1..at + nasal]);
            at = end;
        } else if c != HOOK {
            // A joined consonant stands before all signs of its syllable.
            let signs = |c: &&Char| rank(c.0) > Some(0);
            let signs = match virama(c) {
                true => chars.iter().rev().take(PARTS).take_while(signs).count(),
                false => 0,
            };
            let end = if signs > 0 { consonants(drawn, at) } else { at };
            let place = chars.len() - signs;
            chars.splice(place..place, drawn[at - 1..end].iter().copied());
            at = end;
        } else if let Some(at) = hooked(&chars) {
            chars[at] = ('ई', chars[at].1 + width);
        } else {
            let begin = syllable(&chars)?;
            let bengali = chars[begin].0 >= '\u{980}';
            let hook = if bengali {
                ['র', '\u{9cd}']
            } else {
                ['र', '\u{94d}']
            };
            chars.splice(begin..begin, [(hook[0], width), (hook[1], 0.)]);
        }
    }
    for signs in chars.chunk_by_mut(|a, b| rank(a.0).is_some() && rank(b.0).is_some()) {
        signs.sort_by_key(|c| rank(c.0));
    }
    let mut out: Vec<Char> = Vec::with_capacity(chars.len());
    for (c, width) in chars {
        match out.last_mut() {
            Some(last) if joined(last.0, c).is_some() => {
                *last = (joined(last.0, c)?, last.1 + width);
            }
            _ => out.push((c, width)),
        }
    }
    Some(out)
}

/// The letters that the glyphs of a word show. None, if one of them is not known.
fn shown(code: Code, word: &[Char], words: &Words) -> Option<Vec<Char>> {
    let mut out = Vec::with_capacity(2 * word.len());
    for (at, &(c, mut width)) in word.iter().enumerate() {
        match words.letters(code, word, at)? {
            Letters::Same => out.push((c, width)),
            Letters::Other(letters) => {
                for letter in letters.chars() {
                    put(&mut out, letter, std::mem::take(&mut width))?;
                }
            }
        }
    }
    if code.has_signs() {
        spoken(&out)
    } else {
        Some(out)
    }
}

/// Fonts of a page whose code is not known here. It is a rare page that has two of them.
const MAX_OTHERS: usize = 16;

/// The words of a page in one such font whose code is not known here.
#[derive(Default)]
struct Coded<'a> {
    font: &'a str,
    count: usize,
    alike: usize,
    named: usize,
}

impl Coded<'_> {
    fn see(&mut self, word: &str) {
        let letter = |c: char| c.is_alphabetic() && c < '\u{250}';
        let sign = |c: char| !c.is_alphanumeric() && !".,:!?()-'\"*%/‘’“”…–—".contains(c);
        let mut pairs = word.chars().zip(word.chars().skip(1));
        let alike = pairs.any(|(a, b)| {
            letter(a) && sign(b) || sign(a) && letter(b) || a.is_lowercase() && b.is_uppercase()
        });
        self.count += usize::from(word.contains(letter));
        self.alike += usize::from(alike);
        self.named += usize::from(word.contains(|c: char| c.is_alphabetic() && !letter(c)));
    }

    /// Whether the words look like codes: one of five, and in other fonts it is hardly one of thirty.
    fn are_codes(&self) -> bool {
        self.alike >= 3 && self.alike * 5 >= self.count && self.alike > self.named
    }
}

/// Writes the letters that the page shows into the runs of a page that are set in
/// such a font. Returns the names of the fonts whose words stay as they are, in codes.
pub(super) fn read<'a>(
    runs: impl Iterator<Item = &'a mut TextSpan>,
    fonts: &[Option<PageFont>],
) -> Vec<String> {
    let mut others: Vec<Coded> = Vec::new();
    let old = |run: &'a mut TextSpan| {
        let font = fonts.get(run.sequence)?.as_ref()?;
        if font.named_glyphs().other {
            let name = family(&font.base_font).split(',').next()?;
            if others.len() < MAX_OTHERS && others.iter().all(|other| other.font != name) {
                others.push(Coded {
                    font: name,
                    ..Coded::default()
                });
            }
            if let Some(font) = others.iter_mut().find(|other| other.font == name) {
                run.text.split_whitespace().for_each(|word| font.see(word));
            }
        }
        Some((font.named_glyphs().old?, run))
    };
    let mut runs: Vec<(Code, &mut TextSpan)> = runs.filter_map(old).collect();
    let mut words = [Words::default(); Code::COUNT];
    for (code, run) in &runs {
        let words = &mut words[*code as usize];
        run.text
            .split_whitespace()
            .for_each(|word| words.see(*code, word));
    }
    for (code, run) in &mut runs {
        let words = &words[*code as usize];
        if !words.are_in(*code) {
            continue;
        }
        let chars = characters(run);
        let mut out = Vec::with_capacity(chars.len());
        for part in chars.chunk_by(|a, b| a.0.is_whitespace() == b.0.is_whitespace()) {
            let is_word = !part[0].0.is_whitespace();
            match is_word.then(|| shown(*code, part, words)).flatten() {
                Some(letters) => out.extend(letters),
                None => out.extend_from_slice(part),
            }
        }
        write(run, &out);
    }
    let codes = others.iter().filter(|font| font.are_codes());
    codes.map(|font| font.font.to_owned()).collect()
}
