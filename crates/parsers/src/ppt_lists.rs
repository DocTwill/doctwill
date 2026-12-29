//! The bullets, automatic numbers, signs and fields of binary decks.
//!
//! The shared reader passes over what stands in front of a paragraph, so no text of a `.ppt` was a
//! list. [MS-PPT] keeps a bullet as a flag of a paragraph run (`TextPFException.bulletFlags`) and an
//! automatic number apart from it, in the tag `___PPT9` of the shape or, for a text of the outline,
//! of the document (`StyleTextProp9Atom`). What a text leaves open its master says.
//!
//! It names the font of the letters of a run too, but not the one of its signs
//! (`TextCFException.symbolFontRef`), without which the code of a sign says nothing.
//!
//! A field is a `*` in the text and a record behind it that tells its place and what it shows. The file
//! keeps no copy of that: the number of a slide follows from its place, a date is the one of the day. The
//! words of a footer come with the slide in any case.
use crate::{
    office::{
        bullets::{self, Counter, Mark},
        letters,
    },
    picture_signs::Picture,
    ppt_charts::Charts,
    ppt_pictures::records,
    ppt_scene::{self, Head, Stage, Title, ground::Grounds},
    ppt_tables::{Listed, Live, SLIDE, read_i32, read_u16, read_u32},
    slide_heads,
    slide_titles::{Hand, Line},
    symbol_fonts::{self, Font, is_code},
};
use office_oxide::{
    ir::{DocumentIR, Element, Heading, InlineContent, ListItem, Paragraph, TextSpan},
    ppt::{PptDocument, TextRun, TextType},
};
use std::{borrow::Cow, collections::HashMap, ops::Range, rc::Rc};

/// How many signs of a deck get a piece of text of their own, a hundred times those of real decks.
const SIGNS: usize = 1 << 16;
/// What PowerPoint shows on a master for the number of a slide.
const ANY_NUMBER: &str = "‹#›";
const DOCUMENT_ATOM: u16 = 0x03E9;
const SLIDE_ATOM: u16 = 0x03EF;
const ENVIRONMENT: u16 = 0x03F2;
const DRAWING: u16 = 0x040C;
const DOCUMENT_INFO: u16 = 0x07D0;
const FONTS: u16 = 0x07D5;
const OUTLINE_REFERENCE: u16 = 0x0F9E;
const TEXT_HEADER: u16 = 0x0F9F;
const TEXT_CHARS: u16 = 0x0FA0;
const TEXT_STYLE: u16 = 0x0FA1;
const MASTER_STYLE: u16 = 0x0FA3;
const TEXT_BYTES: u16 = 0x0FA8;
const TEXT_STYLE_9: u16 = 0x0FAC;
const MASTER_STYLE_9: u16 = 0x0FAD;
const OUTLINE_STYLES_9: u16 = 0x0FAE;
const OUTLINE_HEADER_9: u16 = 0x0FAF;
const FONT: u16 = 0x0FB7;
const NAME: u16 = 0x0FBA;
const SLIDE_NUMBER: u16 = 0x0FD8;
/// `DateTimeMCAtom`, `GenericDateMCAtom`, `HeaderMCAtom`, `FooterMCAtom`, `RTFDateTimeMCAtom`.
const OTHER_FIELDS: [u16; 5] = [0x0FF7, 0x0FF8, 0x0FF9, 0x0FFA, 0x1015];
const TAGS: u16 = 0x1388;
const TAG: u16 = 0x138A;
const TAG_DATA: u16 = 0x138B;
const DRAWN: u16 = 0xF002;
const GROUP: u16 = 0xF003;
const SHAPE: u16 = 0xF004;
const TEXT_BOX: u16 = 0xF00D;
const CLIENT_DATA: u16 = 0xF011;

/// The types of text, `TextTypeEnum` ([MS-PPT] 2.13.33).
const TYPES: usize = 9;
/// `TextAutoNumberSchemeEnum` by the names that PPTX gives the same schemes.
const SCHEMES: [&str; 41] = [
    "alphaLcPeriod",
    "alphaUcPeriod",
    "arabicParenR",
    "arabicPeriod",
    "romanLcParenBoth",
    "romanLcParenR",
    "romanLcPeriod",
    "romanUcPeriod",
    "alphaLcParenBoth",
    "alphaLcParenR",
    "alphaUcParenBoth",
    "alphaUcParenR",
    "arabicParenBoth",
    "arabicPlain",
    "romanUcParenBoth",
    "romanUcParenR",
    "ea1ChsPlain",
    "ea1ChsPeriod",
    "circleNumDbPlain",
    "circleNumWdWhitePlain",
    "circleNumWdBlackPlain",
    "ea1ChtPlain",
    "ea1ChtPeriod",
    "arabic1Minus",
    "arabic2Minus",
    "hebrew2Minus",
    "ea1JpnKorPlain",
    "ea1JpnKorPeriod",
    "arabicDbPlain",
    "arabicDbPeriod",
    "thaiAlphaPeriod",
    "thaiAlphaParenR",
    "thaiAlphaParenBoth",
    "thaiNumPeriod",
    "thaiNumParenR",
    "thaiNumParenBoth",
    "hindiAlphaPeriod",
    "hindiNumPeriod",
    "ea1JpnChsDbPeriod",
    "hindiNumParenR",
    "hindiAlpha1Period",
];

/// The fields of a style, from the front.
struct Fields<'a>(&'a [u8]);

impl Fields<'_> {
    fn skip(&mut self, count: usize) -> Option<()> {
        self.0 = self.0.get(count..)?;
        Some(())
    }

    fn short(&mut self) -> Option<u16> {
        let (field, rest) = self.0.split_first_chunk()?;
        self.0 = rest;
        Some(u16::from_le_bytes(*field))
    }

    fn long(&mut self) -> Option<u32> {
        let (field, rest) = self.0.split_first_chunk()?;
        self.0 = rest;
        Some(u32::from_le_bytes(*field))
    }

    /// `TextPFException`: whether the paragraphs bear a bullet, if it says so.
    fn paragraph(&mut self) -> Option<Option<bool>> {
        let masks = self.long()?;
        let flags = if masks & 0xF != 0 { self.short()? } else { 0 };
        // The fields from bulletChar to defaultTabSize: two bytes each, the colour four.
        self.skip(2 * (masks & 0xFDD0).count_ones() as usize)?;
        self.skip(if masks & 0x20 != 0 { 4 } else { 0 })?;
        if masks & 0x10_0000 != 0 {
            let stops = self.short()?;
            self.skip(4 * usize::from(stops))?;
        }
        let rest = [0x1_0000, 0xE_0000, 0x20_0000]; // fontAlign, wrapFlags, textDirection
        self.skip(2 * rest.iter().filter(|&bits| masks & bits != 0).count())?;
        Some((masks & 1 != 0).then_some(flags & 1 != 0))
    }

    /// `TextCFException`.
    fn characters(&mut self) -> Option<Look> {
        let masks = self.long()?;
        let style = if masks & 0x3FFF != 0 {
            self.short()?
        } else {
            0
        };
        let mut look = Look {
            bold: (masks & 1 != 0).then_some(style & 1 != 0),
            ..Look::default()
        };
        if masks & 0x3C00 != 0 {
            look.entry = style >> 10 & 0xF;
        }
        // The fonts of the letters, of old East Asian text and of ANSI text come first.
        self.skip(2 * (masks & 0x61_0000).count_ones() as usize)?;
        if masks & 0x80_0000 != 0 {
            look.signs = Some(self.short()?);
        }
        if masks & 0x2_0000 != 0 {
            look.size = Some(self.short()?).filter(|size| (1..=4000).contains(size));
        }
        // The colour and the position.
        self.skip(if masks & 0x4_0000 != 0 { 4 } else { 0 })?;
        self.skip(if masks & 0x8_0000 != 0 { 2 } else { 0 })?;
        Some(look)
    }

    /// `TextPFException9` and `TextCFException9`: the automatic number of the paragraphs.
    fn number(&mut self) -> Option<Number> {
        let masks = self.long()?;
        self.skip(if masks & 0x80_0000 != 0 { 2 } else { 0 })?;
        let mut number = Number::default();
        if masks & 0x200_0000 != 0 {
            number.on = Some(self.short()? == 1);
        }
        if masks & 0x100_0000 != 0 {
            number.scheme = Some((self.short()?, self.short()?));
        }
        let masks = self.long()?;
        self.skip(if masks & 0x10_0000 != 0 { 4 } else { 0 })?;
        Some(number)
    }

    /// `StyleTextProp9`: a number with the `TextSIException` that follows it.
    fn entry(&mut self) -> Option<Number> {
        let number = self.number()?;
        let masks = self.long()?;
        self.skip(2 * (masks & 0x47).count_ones() as usize)?;
        self.skip(if masks & 0x20 != 0 { 4 } else { 0 })?;
        if masks & 0x200 != 0 {
            let tags = self.long()? as usize;
            self.skip(tags.checked_mul(4)?)?;
        }
        Some(number)
    }
}

/// What a style says of automatic numbers: whether there is one, its scheme and its start.
#[derive(Clone, Copy, Default)]
struct Number {
    on: Option<bool>,
    scheme: Option<(u16, u16)>,
}

/// What a run of characters or a level of a style says of the look of letters.
#[derive(Clone, Copy, Default)]
struct Look {
    /// The number of the entry of `StyleTextProp9Atom` for them.
    entry: u16,
    /// The font of their signs.
    signs: Option<u16>,
    /// Their size in points, and whether they are bold.
    size: Option<u16>,
    bold: Option<bool>,
}

/// The styles of a master, level by level for each type of text.
#[derive(Clone, Default)]
pub(crate) struct Styles {
    bullets: [Vec<Option<bool>>; TYPES],
    letters: [Vec<Look>; TYPES],
    numbers: [Vec<Number>; TYPES],
}

/// What a type of text says of a level. What it leaves open the level above it says, and then the
/// type that it stands for: a half body is a body.
fn said<L: Copy, T>(
    styles: &[Vec<L>; TYPES],
    kind: u32,
    level: usize,
    says: impl Fn(L) -> Option<T>,
) -> Option<T> {
    let whole = match kind {
        5 | 7 | 8 => 1,
        6 => 0,
        _ => kind,
    };
    [kind, whole].iter().find_map(|&kind| {
        let levels = styles.get(kind as usize)?.iter().take(level + 1);
        levels.rev().find_map(|&level| says(level))
    })
}

impl Styles {
    /// Take over the styles that a document or master holds. Each type of text is one record.
    fn read(&mut self, holder: &[u8]) {
        for (_, kind, record, body) in records(holder) {
            let slot = usize::from(kind);
            if record != MASTER_STYLE || slot >= TYPES {
                continue;
            }
            let mut fields = Fields(body);
            let count = fields.short().unwrap_or(0).min(5);
            (self.bullets[slot], self.letters[slot]) = (0..count)
                .map_while(|_| {
                    // Only the types that stand for another one number their levels.
                    fields.skip(if kind >= 5 { 2 } else { 0 })?;
                    Some((fields.paragraph()?, fields.characters()?))
                })
                .unzip();
        }
        for (_, kind, record, body) in added(holder) {
            let slot = usize::from(kind);
            if record == MASTER_STYLE_9 && slot < TYPES {
                let mut fields = Fields(body);
                let count = fields.short().unwrap_or(0).min(5);
                self.numbers[slot] = (0..count).map_while(|_| fields.number()).collect();
            }
        }
    }
}

fn child(holder: &[u8], kind: u16) -> Option<&[u8]> {
    records(holder)
        .find(|record| record.2 == kind)
        .map(|record| record.3)
}

/// The records that PowerPoint 2000 added to a holder, in its tag `___PPT9`.
fn added(holder: &[u8]) -> impl Iterator<Item = (u16, u16, u16, &[u8])> {
    const PPT9: &[u8] = b"_\0_\0_\0P\0P\0T\09\0";
    let data = records(holder)
        .filter(|record| record.2 == TAGS)
        .flat_map(|record| records(record.3))
        .filter(|record| record.2 == TAG)
        .find(|record| child(record.3, NAME).is_some_and(|name| name.starts_with(PPT9)))
        .and_then(|record| child(record.3, TAG_DATA));
    records(data.unwrap_or_default())
}

/// Whether a character may stand for something else: the code of a sign, or the place of a field.
fn stands_in(c: char) -> bool {
    is_code(c) || c == '*'
}

/// A text with its styles, as the file stores it.
#[derive(Default)]
pub(crate) struct Text<'a> {
    kind: u32,
    /// The characters, of two bytes each if `wide`.
    chars: &'a [u8],
    wide: bool,
    style: &'a [u8],
    numbers: &'a [u8],
    /// The places of its fields, and whether each is the number of the slide.
    fields: Vec<(usize, bool)>,
}

impl<'a> Text<'a> {
    fn size(&self) -> usize {
        if self.wide { 2 } else { 1 }
    }

    pub(crate) fn len(&self) -> usize {
        self.chars.len() / self.size()
    }

    fn part(&self, from: usize, to: usize) -> impl Iterator<Item = u16> + 'a {
        let size = self.size();
        (self.chars[from * size..to * size].chunks_exact(size))
            .map(|unit| u16::from_le_bytes([unit[0], unit.get(1).copied().unwrap_or(0)]))
    }

    fn units(&self) -> impl Iterator<Item = u16> + 'a {
        self.part(0, self.len())
    }

    /// The same at once, which is faster.
    fn all(&self) -> Vec<u16> {
        if self.wide {
            let (units, _) = self.chars.as_chunks();
            units.iter().map(|unit| u16::from_le_bytes(*unit)).collect()
        } else {
            self.chars.iter().map(|&unit| unit.into()).collect()
        }
    }

    pub(crate) fn string(&self) -> String {
        let letters = char::decode_utf16(self.units());
        letters
            .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect()
    }

    /// Whether it has letters of the scripts of Asia, some of which are read from the right.
    pub(crate) fn foreign(&self) -> bool {
        let letter = |unit| matches!(unit, 0x0590..=0x08FF | 0x2E80..=0xDFFF | 0xF900..=0xFEFE);
        self.wide && self.units().any(letter)
    }

    /// Whether it is the title of a slide ([MS-PPT] 2.13.33 `Tx_TYPE_TITLE`, `Tx_TYPE_CENTERTITLE`).
    pub(crate) fn title(&self) -> bool {
        matches!(self.kind, 0 | 6)
    }

    /// Whether it has words. The number of the slide is none.
    pub(crate) fn says(&self) -> bool {
        const STAR: u16 = b'*' as u16;
        (self.units().enumerate()).any(|(at, unit)| {
            unit > 0x20 && unit != 0xA0 && !(unit == STAR && self.fields.contains(&(at, true)))
        })
    }

    /// The places of the units that end a paragraph.
    fn breaks(&self) -> impl Iterator<Item = usize> {
        (memchr::memchr2_iter(10, 13, self.chars))
            .filter(|at| !self.wide || at % 2 == 0 && self.chars.get(at + 1) == Some(&0))
            .map(|at| at / self.size())
    }

    /// Whether it has the code of a sign.
    fn has_codes(&self) -> bool {
        let code = |at: usize| at % 2 == 1 && self.chars[at - 1] >= 0x20;
        self.wide && memchr::memchr_iter(0xF0, self.chars).any(code)
    }

    /// Whether this is the text that the shared reader gives.
    fn is(&self, text: &str) -> bool {
        let (mut signs, mut units) = (text.chars(), self.units());
        loop {
            match (signs.next(), units.next()) {
                (None, None) => return true,
                (Some(sign), Some(unit)) if u32::from(sign) == u32::from(unit) => {}
                // One half of a pair
                (Some(sign), Some(unit @ 0xD800..=0xDFFF)) => {
                    let units = std::iter::once(unit).chain(units);
                    return char::decode_utf16(units)
                        .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
                        .eq(std::iter::once(sign).chain(signs));
                }
                _ => return false,
            }
        }
    }

    /// Where each run of its paragraphs ends, its level, and whether it bears a bullet. The runs of its
    /// characters follow.
    fn paragraphs(&self) -> (Vec<(usize, usize, Option<bool>)>, Fields<'a>) {
        let mut fields = Fields(self.style);
        let (mut runs, mut end) = (Vec::new(), 0usize);
        while end <= self.len()
            && let Some(count) = fields.long().filter(|&count| count > 0)
            && let Some(level) = fields.short()
            && let Some(bullet) = fields.paragraph()
        {
            end = end.saturating_add(count as usize);
            runs.push((end, usize::from(level), bullet));
        }
        (runs, fields)
    }

    /// Its lines as one sees them in a box that is `wide` points wide inside. Each knows the unit at which
    /// it begins.
    pub(crate) fn lines(&self, styles: &Styles, wide: f64) -> Vec<Line> {
        let (runs, mut fields) = self.paragraphs();
        let (mut looks, mut end) = (Vec::new(), 0usize);
        while end <= self.len()
            && let Some(count) = fields.long().filter(|&count| count > 0)
            && let Some(look) = fields.characters()
        {
            end = end.saturating_add(count as usize);
            looks.push((end, look));
        }
        let (mut runs, mut looks) = (runs.iter().peekable(), looks.iter().peekable());
        let mut lines = Vec::new();
        let close = |hand: Hand, across: f64, lines: &mut _| {
            let rows = |_| (across / wide.max(1.0) - 0.02).ceil().max(1.0);
            hand.end(1.0, rows, lines);
        };
        let units = self.all();
        let (mut start, mut piece) = (0, String::new());
        for end in self.breaks().chain([self.len()]) {
            while runs.next_if(|run| run.0 <= start).is_some() {}
            let (level, bullet) = runs.peek().map_or((0, None), |run| (run.1, run.2));
            let bullet = bullet.or_else(|| said(&styles.bullets, self.kind, level, |says| says));
            let usual =
                |says: fn(Look) -> Option<u16>| said(&styles.letters, self.kind, level, says);
            let size = usual(|look| look.size).unwrap_or(18);
            let bold = usual(|look| look.bold.map(u16::from)) == Some(1);
            let mut hand = Hand::new(start);
            hand.line.formula = false;
            hand.line.listed = bullet == Some(true);
            let (mut at, mut across) = (start, 0.0);
            while at < end {
                while looks.next_if(|run| run.0 <= at).is_some() {}
                let (until, look) = looks.peek().map_or((end, Look::default()), |run| **run);
                let (size, bold) = (look.size.unwrap_or(size), look.bold.unwrap_or(bold));
                // Two units that are one sign look as the first one does.
                let until = match units[..end].get(until) {
                    Some(0xDC00..=0xDFFF) => until + 1,
                    _ => until.min(end),
                };
                for sign in char::decode_utf16(units[at..until].iter().copied()) {
                    let sign = sign.unwrap_or(char::REPLACEMENT_CHARACTER);
                    at += sign.len_utf16();
                    if sign != '\u{b}' {
                        across += letters::wide(sign) * f64::from(size);
                        piece.push(sign);
                        continue;
                    }
                    hand.say(&piece, 100 * i32::from(size), bold);
                    piece.clear();
                    let mut next = hand.below(at);
                    next.line.formula = false;
                    let own = std::mem::replace(&mut hand, next);
                    close(own, std::mem::take(&mut across), &mut lines);
                }
                hand.say(&piece, 100 * i32::from(size), bold);
                piece.clear();
            }
            close(hand, across, &mut lines);
            start = end + 1;
        }
        lines
    }

    /// The level and the mark of each paragraph with words, and what stands for the codes of its signs
    /// and for its fields, on a slide with this `number`. A text with more of them than `room` still
    /// allows keeps them as they are.
    fn marks(
        &self,
        styles: &Styles,
        fonts: &HashMap<u16, Font>,
        number: &str,
        room: &mut usize,
    ) -> Marks {
        let length = self.len();
        let (runs, mut fields) = self.paragraphs();
        // The entries for numbers belong to runs of characters that name the same one, in their
        // order. An entry whose place does not fit the name is passed over ([MS-PPT] 2.9.67).
        let mut numbers: Vec<(usize, u16, Number)> = Vec::new();
        let mut entries = Fields(self.numbers);
        let mut entries = std::iter::from_fn(|| entries.entry()).fuse().enumerate();
        let codes = self.has_codes();
        let code = |unit: u16| self.wide && matches!(unit, 0xF020..=0xF0FF);
        let sign = |unit: &u16| code(*unit) || *unit == u16::from(b'*');
        let count = if codes || !self.fields.is_empty() {
            self.units().filter(sign).count()
        } else {
            0
        };
        let shown: HashMap<_, _> = self.fields.iter().copied().collect();
        let signs = count > 0 && count <= *room;
        *room -= if signs { count } else { 0 };
        // Where each run of characters ends, and the font of its signs.
        let (mut looks, mut end) = (Vec::new(), 0usize);
        while (codes && signs || !self.numbers.is_empty())
            && end <= length
            && let Some(count) = fields.long().filter(|&count| count > 0)
            && let Some(look) = fields.characters()
        {
            end = end.saturating_add(count as usize);
            let name = look.entry;
            looks.push((end, look.signs.and_then(|font| fonts.get(&font).copied())));
            if let Some(last) = numbers.last_mut().filter(|last| last.1 == name) {
                last.0 = end;
                continue;
            }
            let number = (entries.find(|(place, _)| place % 16 == usize::from(name)))
                .map_or_else(Number::default, |(_, number)| number);
            numbers.push((end, name, number));
        }
        let mut found = Marks::default();
        let mut looks = looks.iter().peekable();
        let units = self.units().enumerate().filter(|(_, unit)| sign(unit));
        for (at, unit) in units.take(if signs { count } else { 0 }) {
            found.signs.push(if code(unit) {
                while looks.next_if(|run| run.0 <= at).is_some() {}
                let font = looks.peek().and_then(|run| run.1);
                font.map(|font| font.name().into())
            } else {
                let shown = shown.get(&at).map(|&own| if own { number } else { "" });
                shown.map(|shown| symbol_fonts::showing(shown).into())
            });
        }
        let (mut runs, mut numbers) = (runs.iter().peekable(), numbers.iter().peekable());
        let space = |unit: u16| char::from_u32(unit.into()).is_some_and(char::is_whitespace);
        let mut start = 0;
        for end in self.breaks().chain([length]) {
            if !self.part(start, end).all(space) {
                while runs.next_if(|run| run.0 <= start).is_some() {}
                while numbers.next_if(|run| run.0 <= start).is_some() {}
                let (level, bullet) = runs.peek().map_or((0, None), |run| (run.1, run.2));
                let own = numbers
                    .peek()
                    .map_or_else(Number::default, |number| number.2);
                found
                    .lines
                    .push((level, self.mark(level, bullet, own, styles)));
            }
            start = end + 1;
        }
        found
    }

    fn mark(
        &self,
        level: usize,
        bullet: Option<bool>,
        own: Number,
        styles: &Styles,
    ) -> Mark<'static> {
        let bullet = bullet.or_else(|| said(&styles.bullets, self.kind, level, |says| says));
        if bullet != Some(true) {
            return Mark::Plain;
        }
        let on = own
            .on
            .or_else(|| said(&styles.numbers, self.kind, level, |says| says.on));
        if on != Some(true) {
            return Mark::Bullet;
        }
        let scheme =
            (own.scheme).or_else(|| said(&styles.numbers, self.kind, level, |says| says.scheme));
        // PowerPoint writes no scheme for `1.`, its first choice.
        let (scheme, start) = scheme.unwrap_or((3, 1));
        let name = SCHEMES.get(usize::from(scheme)).unwrap_or(&SCHEMES[3]);
        Mark::Number(name, start.into())
    }
}

/// What a text shows beside its words.
#[derive(Default)]
struct Marks {
    /// The level and the mark of each paragraph with words.
    lines: Vec<(usize, Mark<'static>)>,
    /// The font of each character that stands in for something: a symbol font or what a field shows.
    signs: Vec<Option<Cow<'static, str>>>,
}

impl Marks {
    fn plain(&self) -> bool {
        self.lines.iter().all(|(_, mark)| *mark == Mark::Plain)
            && self.signs.iter().all(Option::is_none)
    }
}

/// The text atoms of a text box or of an entry of the outline. A text of the outline comes with the
/// first shape that names it, so that a file whose shapes all name one costs no more than its size.
fn texts<'a>(
    holder: &'a [u8],
    outline: &mut [Option<Text<'a>>],
    numbers: &'a [u8],
) -> Vec<Text<'a>> {
    let mut found: Vec<Text<'a>> = Vec::new();
    for (_, _, record, body) in records(holder) {
        match record {
            TEXT_HEADER => found.push(Text {
                kind: read_u32(body, 0).unwrap_or(4),
                numbers,
                ..Text::default()
            }),
            OUTLINE_REFERENCE => {
                let text = read_u32(body, 0).and_then(|place| outline.get_mut(place as usize));
                found.extend(text.and_then(Option::take));
            }
            _ => {
                let Some(text) = found.last_mut() else {
                    continue;
                };
                match record {
                    TEXT_CHARS | TEXT_BYTES => {
                        (text.chars, text.wide) = (body, record == TEXT_CHARS);
                    }
                    TEXT_STYLE => text.style = body,
                    _ if record == SLIDE_NUMBER || OTHER_FIELDS.contains(&record) => {
                        let place = read_u32(body, 0).map(|place| place as usize);
                        (text.fields).extend(place.map(|place| (place, record == SLIDE_NUMBER)));
                    }
                    _ => {}
                }
            }
        }
    }
    found
}

/// Gather the texts of the shapes of a slide, in the order of the file.
fn gather<'a>(
    holder: &'a [u8],
    outline: &mut [Option<Text<'a>>],
    depth: usize,
    found: &mut Vec<Text<'a>>,
) {
    for (_, _, record, body) in records(holder) {
        match record {
            DRAWING | DRAWN | GROUP if depth > 0 => gather(body, outline, depth - 1, found),
            SHAPE => {
                if let Some(text) = child(body, TEXT_BOX) {
                    let data = child(body, CLIENT_DATA).unwrap_or_default();
                    found.extend(within(text, data, outline));
                }
            }
            _ => {}
        }
    }
}

/// The texts of the box of a shape. `data` is what PowerPoint adds to the shape.
fn within<'a>(text: &'a [u8], data: &'a [u8], outline: &mut [Option<Text<'a>>]) -> Vec<Text<'a>> {
    let numbers = added(data).find(|record| record.2 == TEXT_STYLE_9);
    texts(text, outline, numbers.map_or(&[][..], |record| record.3))
}

/// The texts of a slide, or of all masters, with their marks.
struct Marked<'a> {
    texts: Vec<Text<'a>>,
    marks: Vec<Marks>,
    /// Cells of a matched table cannot supply the marks or position of a
    /// slide text, even where both have exactly the same words.
    cells: Vec<Option<usize>>,
    table: Option<usize>,
    /// The place after the last text that was asked for.
    next: usize,
    /// How many texts may still be looked at: a few times all of them, so that a file whose texts
    /// come in another order costs no more than a few readings of it.
    looks: usize,
}

impl<'a> Marked<'a> {
    fn new(texts: Vec<Text<'a>>, marks: Vec<Marks>) -> Self {
        Self {
            looks: 1000 + 4 * texts.len(),
            texts,
            marks,
            cells: Vec::new(),
            table: None,
            next: 0,
        }
    }

    /// `None` if no text has anything beside its words.
    fn some(texts: Vec<Text<'a>>, marks: Vec<Marks>) -> Option<Self> {
        (!marks.iter().all(Marks::plain)).then(|| Self::new(texts, marks))
    }

    /// The marks of a text of the shared reader. It gives the texts in the order of the file, except
    /// for the shapes of a grid, which it gives after the others.
    fn find(&mut self, text: &str) -> Option<usize> {
        let count = self.texts.len();
        let place = (self.next..count)
            .chain(0..self.next.min(count))
            .take(self.looks)
            .inspect(|_| self.looks -= 1)
            .find(|&place| {
                (self.cells.is_empty() || self.cells[place] == self.table)
                    && self.texts[place].is(text)
            })?;
        self.next = place + 1;
        Some(place)
    }

    /// Make lists of the paragraphs that bear marks and name the fonts of their signs. `elements`
    /// begins with one for each paragraph with words of `runs`, of which one can hold the title of the
    /// slide, and others the `heads` below it. `told` gets the place of the text of each run, if it has
    /// one, and which elements are its own now.
    fn list<'r>(
        &mut self,
        elements: &mut Vec<Element>,
        runs: impl Iterator<Item = &'r TextRun>,
        (title, heads): (Option<&Title>, &[Head]),
        mut told: impl FnMut(Option<usize>, Range<usize>),
    ) {
        let titled = title.is_some()
            || elements
                .iter()
                .any(|own| matches!(own, Element::Heading(_)));
        let level = crate::slide_titles::LEVEL + u8::from(titled);
        let mut rest = std::mem::take(elements).into_iter();
        for run in runs {
            let lines = run.text.split(['\r', '\n']);
            let count = lines.filter(|line| !line.trim().is_empty()).count();
            let place = self.find(&run.text);
            let start = elements.len();
            let marks = place.map(|place| &self.marks[place]);
            let marks = marks.filter(|marks| marks.lines.len() == count && !marks.plain());
            let mut signs = marks.map_or(&[][..], |marks| &marks.signs).iter().cloned();
            let named = signs.len() > 0;
            let mut lines = rest.by_ref().take(count).map(|line| match named {
                true => name_signs(line, &mut signs),
                false => line,
            });
            let title = title.filter(|title| place.is_some() && title.text == place);
            let marks = marks.map_or(&[][..], |marks| &marks.lines);
            let mut counter = Counter::default();
            let done = title.map_or(0, |title| {
                entitle(
                    &mut lines,
                    &run.text,
                    title.end,
                    (marks, &mut counter),
                    elements,
                )
            });
            let marks = marks.get(done..).unwrap_or_default();
            let own = place.map_or(&[][..], |place| {
                let heads = &heads[heads.partition_point(|head| head.text < place)..];
                &heads[..heads.partition_point(|head| head.text == place)]
            });
            if !own.is_empty() {
                let (lines, marks) = raise(lines, (&run.text, done), marks, own, level);
                group(lines.into_iter(), &marks, counter, elements);
            } else if marks.is_empty() {
                elements.extend(lines);
            } else {
                group(lines, marks, counter, elements);
            }
            told(place, start..elements.len());
        }
        elements.extend(rest);
    }

    /// The notes of a slide as lines, each with its mark.
    fn spoken<'r>(&mut self, runs: impl Iterator<Item = &'r TextRun>) -> String {
        let mut paragraphs = Vec::new();
        for run in runs {
            let text = raised(run);
            let lines = text.split(['\r', '\n']);
            let lines: Vec<_> = lines.filter(|line| !line.trim().is_empty()).collect();
            let marks = self.find(&run.text).map(|place| &self.marks[place]);
            let marks = marks.filter(|marks| marks.lines.len() == lines.len());
            let mut signs = marks.map_or(&[][..], |marks| &marks.signs).iter();
            for (place, line) in lines.into_iter().enumerate() {
                let mut words = String::with_capacity(line.len());
                for piece in line.split_inclusive(stands_in) {
                    let (before, sign) =
                        piece.split_at(piece.find(stands_in).unwrap_or(piece.len()));
                    let font = if sign.is_empty() { None } else { signs.next() };
                    let shown = font.and_then(Option::as_deref);
                    let shown = shown.and_then(|font| symbol_fonts::shown(sign, font));
                    words += before;
                    words += shown.as_deref().unwrap_or(sign);
                }
                let (level, mark) = marks.map_or((0, Mark::Plain), |marks| marks.lines[place]);
                let words = words.split('\u{b}').map(str::trim);
                let words: Vec<_> = words.filter(|words| !words.is_empty()).collect();
                paragraphs.push((level, mark, words.join("\n")));
            }
        }
        bullets::written(paragraphs.into_iter())
    }
}

/// A text of a deck with [marks](doctwill_core::scripts) around what stands higher or lower than the
/// rest. None of them goes over the end of a line.
pub(crate) fn raised(run: &TextRun) -> Cow<'_, str> {
    let mut looks = (run.char_formats.iter())
        .filter_map(|look| Some((look, look.format.position.filter(|height| *height != 0)?)))
        .peekable();
    if looks.peek().is_none() {
        return run.text.as_str().into();
    }
    let (mut out, mut piece) = (String::with_capacity(run.text.len() + 16), String::new());
    let mut last = None;
    for (at, sign) in run.text.chars().enumerate() {
        while looks.next_if(|(look, _)| look.end <= at).is_some() {}
        let own = looks.peek().filter(|(look, _)| look.start <= at);
        let own = own.filter(|_| !matches!(sign, '\r' | '\n' | '\u{b}'));
        let own = own.map(|(_, height)| i32::from(*height));
        if own != last {
            bullets::push(last, &std::mem::take(&mut piece), &mut out);
            last = own;
        }
        piece.push(sign);
    }
    bullets::push(last, &piece, &mut out);
    out.into()
}

/// Make a heading of the lines of a text that are the title of its slide: all, or those before the unit
/// `end`. Gives the number of paragraphs that are done with.
fn entitle<'a>(
    lines: &mut impl Iterator<Item = Element>,
    text: &str,
    end: Option<usize>,
    (marks, counter): (&[(usize, Mark<'a>)], &mut Counter<'a>),
    out: &mut Vec<Element>,
) -> usize {
    let units = |text: &str| text.encode_utf16().count();
    let soft = |item: &InlineContent| matches!(item, InlineContent::LineBreak);
    let end = end.unwrap_or(usize::MAX);
    let (mut title, mut below) = (Vec::new(), Vec::new());
    let (mut done, mut next) = (0, 0);
    for line in text.split(['\r', '\n']) {
        let start = next;
        if start >= end {
            break;
        }
        next += units(line) + 1;
        let words = line.trim_start();
        if words.is_empty() {
            continue;
        }
        let Some(mut own) = lines.next() else {
            break;
        };
        let (Element::Paragraph(Paragraph { content, .. })
        | Element::Heading(Heading { content, .. })) = &mut own
        else {
            out.push(own);
            break;
        };
        let label = marks
            .get(done)
            .map(|&(level, mark)| counter.next(level, mark));
        done += 1;
        if next > end {
            // The title ends at a break within this paragraph, whose blanks at the ends are gone.
            let own = (end - start).saturating_sub(units(line) - units(words));
            let breaks = words.encode_utf16().take(own).filter(|unit| *unit == 0x0B);
            let mut places = (0..content.len()).filter(|&at| soft(&content[at]));
            if let Some(place) = breaks
                .count()
                .checked_sub(1)
                .and_then(|last| places.nth(last))
            {
                below = content.split_off(place + 1);
            }
        }
        if let Some(label) = label.flatten() {
            bullets::put(content, &label);
        }
        if !title.is_empty() {
            title.push(InlineContent::LineBreak);
        }
        title.append(content);
    }
    while title.pop_if(|item| soft(item)).is_some() {}
    if !title.is_empty() {
        out.push(Element::Heading(Heading {
            level: crate::slide_titles::LEVEL,
            content: title,
            ..Heading::default()
        }));
    }
    if !below.is_empty() {
        out.push(Element::Paragraph(Paragraph {
            content: below,
            ..Paragraph::default()
        }));
    }
    done
}

/// Make headings of the lines of a text that are `heads` within its slide. Of the `text` the first
/// paragraphs are `done` with. What stands before or behind a heading in the same paragraph becomes one of
/// its own.
fn raise<'a>(
    lines: impl Iterator<Item = Element>,
    (text, done): (&str, usize),
    marks: &[(usize, Mark<'a>)],
    heads: &[Head],
    level: u8,
) -> (Vec<Element>, Vec<(usize, Mark<'a>)>) {
    let units = |text: &str| text.encode_utf16().count();
    let mut next = 0;
    let paragraphs = text.split(['\r', '\n']).filter_map(|line| {
        let start = next;
        next += units(line) + 1;
        let words = line.trim_start();
        (!words.is_empty()).then(|| (start + units(line) - units(words), words))
    });
    let (mut out, mut told) = (Vec::new(), Vec::new());
    let mut heads = heads.iter().peekable();
    // Whether the last element is the heading in hand.
    let mut open = false;
    for (at, (line, (start, words))) in lines.zip(paragraphs.skip(done)).enumerate() {
        let (depth, mark) = marks.get(at).copied().unwrap_or((0, Mark::Plain));
        while heads.next_if(|head| head.units.end <= start).is_some() {
            open = false;
        }
        let near = heads
            .peek()
            .is_some_and(|head| head.units.start < start + units(words));
        let mut line = line;
        let own = match &mut line {
            Element::Paragraph(own) if near => std::mem::take(own),
            _ => {
                out.push(line);
                told.push((depth, mark));
                continue;
            }
        };
        let mut pieces = own.content.iter().cloned();
        let (mut start, mut first) = (start, true);
        for words in words.split('\u{b}') {
            let ends = |item: &InlineContent| !matches!(item, InlineContent::LineBreak);
            let piece: Vec<InlineContent> = pieces.by_ref().take_while(ends).collect();
            while heads.next_if(|head| head.units.end <= start).is_some() {
                open = false;
            }
            let head = heads.peek().is_some_and(|head| head.units.contains(&start));
            start += units(words) + 1;
            if piece.is_empty() {
                continue;
            }
            // A line goes on with the heading or with the paragraph that it stands in.
            let last = match out.last_mut() {
                Some(Element::Heading(last)) if head && open => Some(&mut last.content),
                Some(Element::Paragraph(last)) if !head && !open && !first => {
                    Some(&mut last.content)
                }
                _ => None,
            };
            if let Some(last) = last {
                last.push(InlineContent::LineBreak);
                last.extend(piece);
            } else if head {
                out.push(Element::Heading(Heading {
                    level,
                    content: piece,
                    ..Heading::default()
                }));
                told.push((depth, Mark::Plain));
            } else {
                let mark = if first { mark } else { Mark::Plain };
                let own = Paragraph {
                    content: Vec::new(),
                    ..own.clone()
                };
                out.push(Element::Paragraph(Paragraph {
                    content: piece,
                    ..own
                }));
                told.push((depth, mark));
            }
            (open, first) = (head, false);
        }
    }
    (out, told)
}

/// Give each code of a sign and each field a piece of text of its own, which names its font.
fn name_signs(
    mut line: Element,
    fonts: &mut impl Iterator<Item = Option<Cow<'static, str>>>,
) -> Element {
    let (Element::Paragraph(Paragraph { content, .. }) | Element::Heading(Heading { content, .. })) =
        &mut line
    else {
        return line;
    };
    for item in std::mem::take(content) {
        let InlineContent::Text(span) = item else {
            content.push(item);
            continue;
        };
        // Each piece ends with a sign, but for the last one.
        for piece in span.text.split_inclusive(stands_in) {
            let (words, sign) = piece.split_at(piece.find(stands_in).unwrap_or(piece.len()));
            for text in [words, sign].into_iter().filter(|text| !text.is_empty()) {
                let font = if text.starts_with(stands_in) {
                    fonts.next().flatten()
                } else {
                    None
                };
                content.push(InlineContent::Text(TextSpan {
                    text: text.to_string(),
                    font_name: font
                        .map_or_else(|| span.font_name.clone(), |font| Some(font.into())),
                    ..span.clone()
                }));
            }
        }
    }
    line
}

fn group<'a>(
    lines: impl Iterator<Item = Element>,
    marks: &[(usize, Mark<'a>)],
    mut counter: Counter<'a>,
    out: &mut Vec<Element>,
) {
    let mut items = Vec::new();
    for (mut line, &(level, mark)) in lines.zip(marks) {
        let label = counter.next(level, mark);
        if let Some(label) = label
            && let Element::Paragraph(Paragraph { content, .. })
            | Element::Heading(Heading { content, .. }) = &mut line
        {
            bullets::put(content, &label);
        }
        if mark != Mark::Plain && matches!(line, Element::Paragraph(_)) {
            let content = vec![line];
            items.push((
                level,
                ListItem {
                    content,
                    nested: None,
                },
            ));
            continue;
        }
        out.extend(bullets::list(std::mem::take(&mut items)));
        out.push(line);
    }
    out.extend(bullets::list(items));
}

/// The symbol fonts of a deck by the numbers that its texts give them.
fn symbol_fonts(environment: &[u8]) -> HashMap<u16, Font> {
    let fonts = records(child(environment, FONTS).unwrap_or_default());
    let named = fonts
        .filter(|record| record.2 == FONT)
        .filter_map(|record| {
            // lfFaceName: 32 characters, of which the first zero ends the name.
            let name = record.3.get(..64)?.as_chunks::<2>().0.iter();
            let name = name.map(|&unit| u16::from_le_bytes(unit));
            let name: Vec<u16> = name.take_while(|&unit| unit != 0).collect();
            Some((record.1, Font::named(&String::from_utf16_lossy(&name))?))
        });
    named.collect()
}

/// The ordinary deck reader supplies inline text of master shapes.
/// WordArt and references into the master's own outline need the same
/// visibility checks, with at most one visit to each physical master.
fn master_words(
    deck: &PptDocument,
    ir: &mut DocumentIR,
    masters: &HashMap<u32, Listed<'_>>,
    listed: &[Listed<'_>],
    size: Option<[f64; 2]>,
    art: bool,
) {
    use crate::ppt_pictures::{MAIN_MASTER, MASTER_OBJECTS, MAX_MASTER_CHAIN, slide_master_ref};
    use crate::ppt_tables::{shape_wordart, wordart_paragraph};
    use std::collections::HashSet;
    if size.is_none()
        || listed.len() != deck.slides.len()
        || !art && masters.values().all(|m| m.outline.is_empty())
    {
        return;
    }
    let active = listed
        .iter()
        .zip(&deck.slides)
        .filter_map(|(entry, slide)| {
            if slide.hidden {
                return None;
            }
            slide_master_ref(entry.body, MASTER_OBJECTS)
        });
    let mut seen: HashSet<String> = deck
        .master_text
        .iter()
        .map(|run| run.text.trim().to_owned())
        .collect();
    // A title master uses the same record type as a slide. A second
    // directory entry for the live slide cannot also be a master.
    let mut used: HashSet<usize> = listed.iter().filter_map(|entry| entry.place).collect();
    let mut extra = Vec::new();
    for first in active {
        let mut next = Some(first);
        for _ in 0..MAX_MASTER_CHAIN {
            let Some(master) = next.and_then(|id| masters.get(&id)) else {
                break;
            };
            let Some(place) = master.place else { break };
            if !matches!(master.kind, MAIN_MASTER | SLIDE) || !used.insert(place) {
                break;
            }
            next = if master.kind == SLIDE {
                slide_master_ref(master.body, MASTER_OBJECTS)
            } else {
                None
            };
            if !art && master.outline.is_empty() {
                continue;
            }
            // The slide parser can assume a missing text role is an
            // ordinary box. A master must prove that role explicitly.
            let known = records(master.outline)
                .all(|(_, _, kind, data)| kind != TEXT_HEADER || data.len() == 4);
            let mut outline: Vec<_> = if known {
                texts(master.outline, &mut [], &[])
                    .into_iter()
                    .map(Some)
                    .collect()
            } else {
                Vec::new()
            };
            for shape in ppt_scene::shapes(master.body) {
                let Some(bytes) = shape.fixed(size) else {
                    continue;
                };
                let referenced = || {
                    let (body, _) = shape.text()?;
                    let mut refs = records(body).filter(|item| item.2 == OUTLINE_REFERENCE);
                    let id = u32::from_le_bytes(refs.next()?.3.try_into().ok()?) as usize;
                    if refs.next().is_some()
                        || records(body)
                            .any(|item| matches!(item.2, TEXT_HEADER | TEXT_BYTES | TEXT_CHARS))
                    {
                        return None;
                    }
                    let text = outline.get_mut(id)?.take()?;
                    // Only Tx_TYPE_OTHER can contain fixed words. The
                    // other classes supply editable placeholder prompts.
                    (text.kind == 4 && text.fields.is_empty()).then(|| text.string())
                };
                let wordart = || art.then(|| shape_wordart(bytes)).flatten();
                let Some(words) = wordart().or_else(referenced) else {
                    continue;
                };
                let words = words.trim();
                if words.chars().all(|c| c.is_whitespace() || c == '*')
                    || !seen.insert(words.to_owned())
                {
                    continue;
                }
                extra.push(wordart_paragraph(words.to_owned()));
            }
        }
    }
    if extra.is_empty() {
        return;
    }
    if ir.sections.len() == deck.slides.len() {
        ir.sections.push(office_oxide::ir::Section::default());
    }
    if let Some(section) = ir.sections.get_mut(deck.slides.len()) {
        section.elements.extend(extra);
    }
}

/// Give the texts of a deck the lists that its slides show, and its signs their fonts, and put what each
/// slide gives into the order of reading. `spoken` has the notes of each slide, or nothing if nobody asks
/// for them. `art` says whether the deck has WordArt. An object that is a chart gets the mark of `charts`
/// for a name. Gives the pictures of the shapes of each slide.
pub(crate) fn apply(
    live: &Live<'_>,
    deck: &PptDocument,
    ir: &mut DocumentIR,
    spoken: &mut [Rc<str>],
    art: bool,
    charts: &mut Charts<'_>,
) -> Vec<Vec<Picture>> {
    let environment = child(live.document, ENVIRONMENT).unwrap_or_default();
    let fonts = symbol_fonts(environment);
    let mut room = SIGNS;
    let mut common = Styles::default();
    common.read(environment);
    let info = child(live.document, DOCUMENT_INFO).unwrap_or_default();
    common.read(info);
    // The numbers of outline texts, by the slide and the place of the text in its outline.
    let mut outlines = HashMap::new();
    let styles = added(info).find(|record| record.2 == OUTLINE_STYLES_9);
    let mut name = None;
    for (_, place, record, body) in styles.iter().flat_map(|record| records(record.3)) {
        match record {
            OUTLINE_HEADER_9 => name = read_u32(body, 0).map(|slide| (slide, place)),
            TEXT_STYLE_9 => {
                if let Some(name) = name.take() {
                    outlines.insert(name, body);
                }
            }
            _ => {}
        }
    }
    let masters = live.list(1).into_iter().rev();
    let masters: HashMap<u32, Listed<'_>> = masters.map(|master| (master.id, master)).collect();
    let holds = |slide: &[u8]| child(slide, SLIDE_ATOM).and_then(|atom| read_u32(atom, 12));
    let master_styles = |mut own: u32| {
        let mut styles = common.clone();
        // A title master names the main master, which alone holds styles.
        for _ in 0..8 {
            let Some(holder) = masters.get(&own) else {
                break;
            };
            if holder.kind != SLIDE {
                styles.read(holder.body);
                break;
            }
            own = holds(holder.body).unwrap_or(0);
        }
        styles
    };
    let mut styles: HashMap<u32, Styles> = HashMap::new();
    let pages = if spoken.is_empty() {
        Vec::new()
    } else {
        live.list(2)
    };
    let mut pages: HashMap<u32, &[u8]> = pages.iter().map(|page| (page.id, page.body)).collect();
    let mut spoken = spoken.iter_mut();
    // DocumentAtom ([MS-PPT] 2.4.2): the number of the first slide stands behind two sizes, a scale and
    // two references. Slides that do not show count too.
    let atom = child(live.document, DOCUMENT_ATOM).unwrap_or_default();
    let numbers = usize::from(read_u16(atom, 32).unwrap_or(1))..;
    let side = |at: usize| read_i32(atom, at).filter(|&side| side > 0).map(f64::from);
    let size = side(0).zip(side(4)).map(|(width, height)| [width, height]);
    let mut grounds = Grounds::new(live.document, &masters);
    let listed = live.slides();
    let mut pictures = vec![Vec::new(); deck.slides.len()];
    let sections = deck.slides.iter().zip(&mut ir.sections).zip(&mut pictures);
    let mut opens = deck.slides.len() > slide_heads::SLIDES;
    for ((entry, number), ((slide, section), pictures)) in listed.iter().zip(numbers).zip(sections)
    {
        let opens = std::mem::take(&mut opens);
        let spoken = spoken.next().filter(|notes| !notes.is_empty());
        if slide.hidden {
            continue;
        }
        let outline = (0..=u16::MAX).zip(texts(entry.outline, &mut [], &[]));
        let mut outline: Vec<_> = outline
            .map(|(place, text)| {
                let numbers = outlines.get(&(entry.id, place)).copied();
                let numbers = numbers.unwrap_or_default();
                Some(Text { numbers, ..text })
            })
            .collect();
        let shapes = ppt_scene::shapes(entry.body);
        let (mut found, mut ends) = (Vec::new(), Vec::with_capacity(shapes.len()));
        for shape in &shapes {
            if let Some((text, data)) = shape.text() {
                found.extend(within(text, data, &mut outline));
            }
            ends.push(found.len());
        }
        let own = holds(entry.body).unwrap_or(0);
        let styles = &*styles.entry(own).or_insert_with(|| master_styles(own));
        let dark = grounds.dark(entry.body, &shapes);
        let stage = Stage {
            records: entry.body,
            shapes: &shapes,
            texts: &found,
            ends: &ends,
            slide,
            size,
            opens,
            art,
            styles,
            dark: &dark,
        };
        let (plan, title, heads) = stage.page();
        let number = number.to_string();
        // The notes stand on a page of their own, which the slide names. Another slide that names the same
        // one keeps them as the shared reader gives them.
        let page = child(entry.body, SLIDE_ATOM).and_then(|atom| read_u32(atom, 16));
        if let Some(spoken) = spoken
            && let Some(page) = page.and_then(|page| pages.remove(&page))
        {
            let mut found = Vec::new();
            gather(page, &mut [], 64, &mut found);
            let marks = found.iter();
            let marks = marks.map(|text| text.marks(styles, &fonts, &number, &mut room));
            let marks = marks.collect();
            if let Some(mut marked) = Marked::some(found, marks) {
                let runs = slide.text_runs.iter();
                let runs = runs.filter(|run| run.text_type == TextType::Notes);
                *spoken = marked.spoken(runs).into();
            }
        }
        let marks = found.iter();
        let marks = marks.map(|text| text.marks(styles, &fonts, &number, &mut room));
        let marks: Vec<Marks> = marks.collect();
        let headed = title.is_some() || !heads.is_empty();
        if plan.is_none() && !headed && marks.iter().all(Marks::plain) {
            continue;
        }
        let mut spans = vec![None; found.len()];
        let mut marked = Marked::new(found, marks);
        // Only restrict matching if all cell ranges are known. A group
        // with extra text may still yield a valid table and list marks.
        if !slide.tables.is_empty()
            && let Some(page) = &plan
            && page.cell_texts().count() == slide.tables.len()
        {
            marked.cells.resize(marked.texts.len(), None);
            for (table, range) in page.cell_texts() {
                marked.cells[range].fill(Some(table));
            }
        }
        // The notes of a slide stand beside its text.
        let runs = slide.text_runs.iter();
        let runs = runs.filter(|run| run.text_type != TextType::Notes);
        // Behind the texts of its shapes the shared reader gives those that belong to none.
        let (mut behind, mut known) = (false, true);
        marked.list(
            &mut section.elements,
            runs,
            (title.as_ref(), &heads),
            |place, span| match place.map(|place| &mut spans[place]) {
                Some(own @ None) => {
                    known &= !behind;
                    *own = Some(span);
                }
                _ => behind = true,
            },
        );
        let tables = section
            .elements
            .iter_mut()
            .filter_map(|element| match element {
                Element::Table(table) => Some(table),
                _ => None,
            });
        marked.next = 0;
        for (index, (table, grid)) in tables.zip(&slide.tables).enumerate() {
            marked.table = Some(index);
            let rows = table.rows.iter_mut().zip(&grid.rows);
            for (cell, runs) in rows.flat_map(|(row, runs)| row.cells.iter_mut().zip(runs)) {
                marked.list(&mut cell.content, runs.iter(), (None, &[]), |_, _| {});
            }
        }
        if let Some(plan) = plan {
            let chart = |object| charts.mark(live, object);
            *pictures = plan.arrange(&mut section.elements, known.then_some(&spans), chart);
        }
    }
    // The texts of the masters stand together behind the slides.
    if let Some(section) = ir.sections.get_mut(deck.slides.len()) {
        let (mut found, mut marks) = (Vec::new(), Vec::new());
        let mut seen = std::collections::HashSet::new();
        for master in live.list(1) {
            if !seen.insert(master.place) {
                continue;
            }
            gather(master.body, &mut [], 64, &mut found);
            let styles = &*(styles.entry(master.id)).or_insert_with(|| master_styles(master.id));
            let own = found[marks.len()..].iter();
            marks.extend(own.map(|text| text.marks(styles, &fonts, ANY_NUMBER, &mut room)));
        }
        if let Some(mut marked) = Marked::some(found, marks) {
            let runs = deck.master_text.iter();
            marked.list(&mut section.elements, runs, (None, &[]), |_, _| {});
        }
    }
    master_words(deck, ir, &masters, &listed, size, art);
    pictures
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entry_belongs_to_the_next_run_of_characters_that_names_it() {
        // [MS-PPT] 2.9.67: 18 entries, of which each turns numbers on and starts at its place.
        let mut numbers = Vec::new();
        for place in 0..18u16 {
            numbers.extend(0x300_0000u32.to_le_bytes());
            for field in [1, 2, place + 1] {
                numbers.extend(u16::to_le_bytes(field));
            }
            numbers.extend([0; 8]);
        }
        // One paragraph run over the text, then a run of characters for each paragraph.
        let names = [0u16, 1, 1, 3, 0, 1];
        let mut style = 13u32.to_le_bytes().to_vec();
        style.extend([0, 0, 1, 0, 0, 0, 1, 0]);
        for name in names {
            style.extend(2u32.to_le_bytes());
            style.extend(0x3C00u32.to_le_bytes());
            style.extend((name << 10).to_le_bytes());
        }
        let text = Text {
            kind: 1,
            chars: b"a\rb\rc\rd\re\rf\r",
            style: &style,
            numbers: &numbers,
            ..Text::default()
        };
        let marks = text.marks(&Styles::default(), &HashMap::new(), "", &mut 0);
        let starts: Vec<_> = (marks.lines.into_iter())
            .map(|(_, mark)| match mark {
                Mark::Number("arabicParenR", start) => start,
                other => panic!("{other:?}"),
            })
            .collect();
        // The names 1 and 1 are one run. After 3 the next entry for 0 is the one at 16.
        assert_eq!(starts, [1, 2, 2, 4, 17, 18]);
        assert!(text.is("a\rb\rc\rd\re\rf\r"));
    }

    #[test]
    fn a_text_is_known_by_all_its_letters() {
        let wide =
            |text: &str| -> Vec<u8> { text.encode_utf16().flat_map(u16::to_le_bytes).collect() };
        let shows = |chars: &[u8], wide, text: &str| {
            let own = Text {
                chars,
                wide,
                ..Text::default()
            };
            assert_eq!(own.is(text), own.string() == text, "{chars:?} {text:?}");
            own.is(text)
        };
        for text in ["", "a", "Pumps\r1 of 2", "Größe", "ポンプ", "a\u{1F600}b"] {
            assert!(shows(&wide(text), true, text), "{text}");
            for other in [
                "b",
                "Pumps\r1 of 3",
                "pumps\r1 of 2",
                "Grösse",
                "Gr\u{fffd}ße",
                "a?b",
            ] {
                assert!(!shows(&wide(text), true, other), "{text} {other}");
            }
        }
        // A last byte alone is no letter, and one half of a pair is an unknown one.
        assert!(shows(&[b'a', 0, b'b'], true, "a"));
        assert!(shows(&[0x3D, 0xD8, b'b', 0], true, "\u{fffd}b"));
        assert!(!shows(&[0x61, 0x30], true, "a"));
        assert!(shows(b"ab", false, "ab"));
        assert!(shows(b"\xe4b", false, "äb"));
        assert!(!shows(b"\xe4b", false, "ab"));
    }

    #[test]
    fn a_half_body_takes_from_the_body_what_its_own_style_leaves_open() {
        let mut styles = Styles::default();
        styles.bullets[1] = vec![Some(true), None, Some(false)];
        styles.bullets[7] = vec![None, None];
        let bullet = |kind, level| said(&styles.bullets, kind, level, |says| says);
        assert_eq!(bullet(7, 0), Some(true));
        assert_eq!(bullet(7, 1), Some(true));
        assert_eq!(bullet(7, 4), Some(false));
        assert_eq!(bullet(4, 0), None);
        assert_eq!(bullet(99, 0), None);
    }

    #[test]
    fn a_style_that_breaks_off_leaves_plain_paragraphs() {
        let text = Text {
            kind: 1,
            chars: b"one\rtwo",
            style: &[8, 0, 0, 0, 0, 0, 1, 0],
            numbers: &[0xFF; 7],
            ..Text::default()
        };
        let marks = text.marks(&Styles::default(), &HashMap::new(), "", &mut 0);
        assert_eq!(marks.lines, [(0, Mark::Plain); 2]);
    }
}
