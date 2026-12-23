// Added by DocTwill to pdf_oxide 0.3.78.
//! What the glyphs of a font show of the text that they stand for.
//!
//! A font can have letters without an outline, and a dot that stands for a
//! sentence. No reader of the page sees such a text, and every program that
//! asks the font reads it.
use super::cff_encoding::{cff_table, parse_cff_gid_mapping, Sound};
use super::cff_glyph::{CffPlaces, Draws};
use super::font_dict::{standard_encoding_lookup, Encoding, FontInfo};
use super::outline_edges::{self, Outline};
use super::program_names::glyph_names;
use super::truetype_cmap::mac_roman_to_unicode;
use crate::replacement::{is_letter, is_small};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{LazyLock, OnceLock};
use ttf_parser::{cmap, Face, PlatformId, RawFace, TableRecord};
use unicode_normalization::UnicodeNormalization;

/// The parts of a composed glyph that are looked at. An accented letter has two
/// or three, and a part can be composed again.
const PARTS: usize = 64;

/// What is no larger, against the height of the font, is no letter: a quarter
/// of a point in a font of twelve. The dot of an i is four times as large.
const TINY: f32 = 0.02;

/// The width that each of several letters in one glyph needs, against the height
/// of the font. The narrowest ones take 0.08, a dot has 0.1 for all. Such a
/// glyph must be twice as high, which a dash is not.
const ROOM: f32 = 0.06;

/// The most letters of a ligature that has a code for each of them, as "ffi".
/// Only the first of its glyphs draws. A letter that the font lacks is taken for
/// the rest of one, too.
pub(crate) const FEW: usize = 3;

/// What a reader sees of the text of a glyph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shows {
    /// All of it, as far as the font tells.
    Text,
    /// The glyph draws nothing.
    Nothing,
    /// The glyph is too narrow for so many letters.
    Less,
}

/// What was found for each code, two bits each and 0 for nothing yet. Codes of
/// one byte and codes of two are different ones.
#[derive(Debug, Default)]
pub struct KnownInk {
    short: [AtomicU64; 8],
    long: OnceLock<Box<[AtomicU64; 1 << 11]>>,
    program: OnceLock<Option<Program>>,
    /// The glyphs by the encoding inside a CFF program.
    built_in: OnceLock<HashMap<u8, u16>>,
    /// The glyphs by the names that the file gives the codes.
    named: OnceLock<HashMap<u8, u16>>,
    /// What is known of a CFF program that was opened for its outlines.
    pub(super) sound: Sound,
}

impl KnownInk {
    /// For a font whose program is `damaged`, as the sum of its packed data tells. Its glyphs
    /// are not those of the author then, and no letter was hidden by them.
    pub(crate) fn new(damaged: bool) -> Self {
        let known = Self::default();
        if damaged {
            let _ = known.program.set(None);
        }
        known
    }

    /// Where the answer for a code is, and at which bit.
    fn place(&self, code: u16, width: usize) -> (&AtomicU64, u16) {
        let at = usize::from(code >> 5);
        let word = match width {
            2 => {
                let new = || Box::new([const { AtomicU64::new(0) }; 1 << 11]);
                &self.long.get_or_init(new)[at]
            }
            _ => &self.short[at % 8],
        };
        (word, (code & 31) * 2)
    }

    pub(crate) fn get(&self, code: u16, width: usize) -> Option<Shows> {
        let (word, at) = self.place(code, width);
        match word.load(Relaxed) >> at & 3 {
            0 => None,
            1 => Some(Shows::Text),
            2 => Some(Shows::Nothing),
            _ => Some(Shows::Less),
        }
    }

    fn set(&self, code: u16, width: usize, shows: Shows) {
        let bits = match shows {
            Shows::Text => 1,
            Shows::Nothing => 2,
            Shows::Less => 3,
        };
        let (word, at) = self.place(code, width);
        word.fetch_or(bits << at, Relaxed);
    }

    fn program(&self, data: &[u8]) -> Option<&Program> {
        self.program.get_or_init(|| Program::new(data)).as_ref()
    }
}

/// Where a font program has its glyphs, found once for all codes. The ranges
/// are those of its data.
#[derive(Debug)]
enum Program {
    Cff(Range<usize>, CffPlaces),
    TrueType(TrueType),
}

impl Program {
    /// No answer for a program that viewers do not open. They take another font
    /// then.
    fn new(data: &[u8]) -> Option<Self> {
        let Some(cff) = cff_table(data) else {
            return TrueType::new(data).map(Self::TrueType);
        };
        let start = cff.as_ptr() as usize - data.as_ptr() as usize;
        Some(Self::Cff(start..start + cff.len(), CffPlaces::new(cff)?))
    }

    /// What a glyph draws. No answer for one that is missing or damaged.
    fn draws(&self, data: &[u8], glyph: u16) -> Option<Draws> {
        match self {
            Self::Cff(cff, places) => {
                let least = (TINY / places.unit).min(1e6) as i32;
                places.draws(&data[cff.clone()], glyph, least)
            }
            Self::TrueType(program) => program.draws(data, glyph, &mut { PARTS }),
        }
    }

    /// A unit of the program, against the height of the font.
    fn unit(&self) -> f32 {
        match self {
            Self::Cff(_, places) => places.unit,
            Self::TrueType(program) => 1.0 / program.em,
        }
    }
}

fn number(bytes: &[u8], at: usize) -> Option<u16> {
    let pair = bytes.get(at..at + 2)?;
    Some(u16::from_be_bytes([pair[0], pair[1]]))
}

fn side(bytes: &[u8], at: usize) -> Option<f32> {
    let edge = |at| number(bytes, at).map(|edge| f32::from(edge as i16));
    Some(edge(at + 4)? - edge(at)?)
}

#[derive(Debug)]
struct TrueType {
    /// Where each glyph begins, in numbers of four bytes or of two.
    places: Range<usize>,
    long: bool,
    glyphs: Range<usize>,
    /// The table that has the glyphs for the codes.
    codes: Range<usize>,
    em: f32,
}

impl TrueType {
    /// The tables as viewers take them: the first one of a name, and none that
    /// is empty or goes beyond the file. They do not open a program without a
    /// whole header and its widths.
    fn new(data: &[u8]) -> Option<Self> {
        let records = RawFace::parse(data, 0).ok()?.table_records;
        let whole = |table: TableRecord| {
            let start = usize::try_from(table.offset).ok()?;
            let end = start.checked_add(usize::try_from(table.length).ok()?)?;
            (start < end && end <= data.len()).then_some(start..end)
        };
        let names = [
            b"cmap", b"glyf", b"head", b"hhea", b"hmtx", b"loca", b"maxp",
        ];
        let mut tables = [const { None }; 7];
        for table in records {
            let name = table.tag.to_bytes();
            let found = names.iter().position(|other| **other == name);
            if let Some(found) = found.filter(|found| tables[*found].is_none()) {
                tables[found] = whole(table);
            }
        }
        let [codes, glyphs, head, widths, all_widths, places, maxp] = tables;
        let (head, ..) = (
            data[head?].get(..54)?,
            data[widths?].get(..36)?,
            all_widths?,
        );
        // A header of a damaged stream holds anything. Viewers have nothing of it.
        let long = match number(head, 50)? {
            0 => false,
            1 => true,
            _ if head[12..16] == [0x5f, 0x0f, 0x3c, 0xf5] => true,
            _ => return None,
        };
        // Nor do they open one with a height that no font can have.
        let em = number(head, 18).filter(|em| (16..=16384).contains(em))?;
        let count = usize::from(number(&data[maxp?], 4)?);
        let mut places = match (places, &glyphs) {
            (Some(places), _) => places,
            // A program without outlines draws nothing.
            (None, None) if !data.starts_with(b"OTTO") => 0..0,
            _ => return None,
        };
        // Where a file says that there are fewer places than glyphs, they go on up
        // to the next table.
        let end = places.start + (count + 1) * if long { 4 } else { 2 };
        if end > places.end {
            let others = records.into_iter().map(|table| table.offset as usize);
            let next = others.filter(|at| *at > places.start).min();
            if end <= next.unwrap_or(data.len()).min(data.len()) {
                places.end = end;
            }
        }
        Some(Self {
            places,
            long,
            glyphs: glyphs.unwrap_or_default(),
            codes: codes.unwrap_or_default(),
            em: f32::from(em),
        })
    }

    /// The data of a glyph, which has none if it draws nothing. Viewers mend an
    /// end that lies before its start, and the end of the last one.
    fn get<'a>(&self, data: &'a [u8], glyph: u16) -> Option<&'a [u8]> {
        let places = &data[self.places.clone()];
        let place = |at: usize| match self.long {
            true => {
                let bytes = places.get(at * 4..at * 4 + 4)?;
                Some(u32::from_be_bytes(bytes.try_into().ok()?) as usize)
            }
            false => Some(usize::from(number(places, at * 2)?) * 2),
        };
        let at = usize::from(glyph);
        let glyphs = &data[self.glyphs.clone()];
        let (start, end) = (place(at)?, place(at + 1)?);
        let mended = end < start || end > glyphs.len() && place(at + 2).is_none();
        glyphs.get(start..if mended { glyphs.len() } else { end })
    }

    /// What a glyph draws. No answer for one that is damaged.
    fn draws(&self, program: &[u8], glyph: u16, left: &mut usize) -> Option<Draws> {
        let data = self.get(program, glyph)?;
        let contours = match data {
            [] => 0,
            _ => number(data, 0)? as i16,
        };
        if contours == 0 {
            return Some(Draws::Nothing);
        }
        if contours > 0 {
            let large = side(data, 2)?.max(side(data, 4)?) >= TINY * self.em;
            return Some(if large { Draws::Ink } else { Draws::Little });
        }
        // It is made of others: flags, a glyph, where it is put, and up to four
        // numbers that turn and stretch it.
        let (mut at, mut found) = (10, Draws::Nothing);
        loop {
            *left = left.checked_sub(1)?;
            let (flags, part) = (number(data, at)?, number(data, at + 2)?);
            at += if flags & 0x1 != 0 { 8 } else { 6 };
            let turns = match flags {
                _ if flags & 0x8 != 0 => 1,
                _ if flags & 0x40 != 0 => 2,
                _ if flags & 0x80 != 0 => 4,
                _ => 0,
            };
            let turn = |i| Some(f32::from(number(data, at + 2 * i)? as i16) / 16384.0);
            let flat = |i| turn(i).is_some_and(|turn| turn.abs() < TINY);
            if turns == 0 || !(0..turns).all(flat) {
                match self.draws(program, part, left) {
                    Some(Draws::Ink) => return Some(Draws::Ink),
                    Some(Draws::Little) => found = Draws::Little,
                    _ => {}
                }
            }
            at += 2 * turns;
            if flags & 0x20 == 0 {
                return Some(found);
            }
        }
    }
}

impl FontInfo {
    /// What a reader sees of the text of a code, which is known from now on. A
    /// font that draws its glyphs by content streams is asked whether the one for
    /// the code `paints`.
    pub(crate) fn shows(
        &self,
        code: u16,
        width: usize,
        paints: impl FnOnce() -> Option<bool>,
    ) -> Shows {
        let found = self.find_shows(code, width, paints);
        self.known_ink.set(code, width, found);
        found
    }

    fn find_shows(&self, code: u16, width: usize, paints: impl FnOnce() -> Option<bool>) -> Shows {
        let text = self.glyph_text(code.into(), width);
        let Some(text) = text.filter(|text| !text.chars().all(char::is_whitespace)) else {
            return Shows::Text;
        };
        let count = letters(&text);
        let inked = match self.subtype.as_str() {
            "Type3" => paints(),
            _ => self.inked(code, width),
        };
        match inked {
            Some(false) => Shows::Nothing,
            _ if count > 1 && !self.has_room(code, width, count) && !is_sign(&text) => Shows::Less,
            _ => Shows::Text,
        }
    }

    /// Whether the glyph for a code draws more than a dot. A glyph that is not
    /// there or that cannot be read draws nothing. Viewers find the glyph of a
    /// simple font in several ways, and any that they may take can do so.
    fn inked(&self, code: u16, width: usize) -> Option<bool> {
        let data = self.embedded_font_data.as_deref()?;
        let program = self.known_ink.program(data)?;
        let inked = |glyph: u16| match program.draws(data, glyph) {
            Some(Draws::Ink) => true,
            Some(Draws::Little) => {
                let size = self.ink_size(glyph);
                size.is_some_and(|[wide, high]| wide.max(high) >= TINY)
            }
            _ => false,
        };
        match self.subtype.as_str() {
            "Type0" => self.composite_glyph(code, width).map(inked),
            _ => Some(self.simple_glyphs(u8::try_from(code).ok()?)?.any(inked)),
        }
    }

    /// The width and the height of what a glyph draws, against the height of
    /// the font.
    fn ink_size(&self, glyph: u16) -> Option<[f32; 2]> {
        let data = self.embedded_font_data.as_deref()?;
        let unit = self.known_ink.program(data)?.unit();
        let size = outline_edges::size(self, glyph)?;
        Some(size.map(|side| side * unit))
    }

    /// The closed lines that the glyph for a code draws, against the height of
    /// the font, if the file has its program and it can be read.
    pub(crate) fn outline(&self, code: u16, width: usize) -> Option<Outline> {
        let data = self.embedded_font_data.as_deref()?;
        let glyph = self.glyph_for(code, width)?;
        let unit = self.known_ink.program(data)?.unit();
        let mut path = outline_edges::outline(self, glyph)?;
        let points = path.iter_mut().flatten().flatten();
        points.for_each(|part| *part *= unit);
        Some(path)
    }

    /// The first glyph that viewers may take for a code.
    fn glyph_for(&self, code: u16, width: usize) -> Option<u16> {
        match u8::try_from(code).ok().filter(|_| width != 2) {
            Some(byte) if self.subtype != "Type0" => self.simple_glyphs(byte)?.next(),
            _ => self.composite_glyph(code, width),
        }
    }

    /// Whether a glyph that says no letter is as large as one. Its sign tells where
    /// nothing else does.
    pub(crate) fn has_shape(
        &self,
        code: u16,
        width: usize,
        paints: impl FnOnce() -> Option<bool>,
    ) -> bool {
        let drawn = self.subtype == "Type3";
        let inked = if drawn {
            paints()
        } else {
            self.inked(code, width)
        };
        match inked {
            Some(false) => false,
            Some(true) if !drawn => self.has_room(code, width, 1),
            _ => {
                let text = self.glyph_text(code.into(), width);
                text.is_none_or(|text| !text.chars().all(is_small))
            }
        }
    }

    /// Whether the glyph for a code is large enough for a number of letters.
    fn has_room(&self, code: u16, width: usize, count: usize) -> bool {
        let byte = u8::try_from(code).ok().filter(|_| width != 2);
        let own = self.embedded_font_data.is_some() || self.subtype == "Type3";
        let sign = byte.filter(|_| !own);
        if let Some(sign) = sign.and_then(|byte| self.encoded_letter(byte)) {
            // Without a program of its own, a font shows the sign of its encoding.
            return letters(&sign.nfkc().to_string()) >= count;
        }
        let glyph = self.glyph_for(code, width);
        let least = ROOM * count as f32;
        match glyph.and_then(|glyph| self.ink_size(glyph)) {
            Some([wide, high]) => wide >= least && high >= 2.0 * ROOM,
            // The advance of a dot is wider than its ink.
            None => (self.width_for_code(code, width) * self.font_matrix_a).abs() >= 2.0 * least,
        }
    }

    /// The glyph for a code of a composite font, where that is sure. One that is
    /// missing is glyph 0 (9.7.6.3).
    fn composite_glyph(&self, code: u16, width: usize) -> Option<u16> {
        let cid = match &self.code_to_cid {
            Some(map) => map.cid_for_width(code, width)?,
            None if width == 2 && matches!(self.encoding, Encoding::Identity) => code,
            None => return None,
        };
        let missing = match self.cid_font_type.as_deref()? {
            // A program that is not keyed by CIDs has its glyphs by them (9.7.4.2).
            "CIDFontType0" if self.cff_cid_to_gid.is_none() => return Some(cid),
            "CIDFontType0" => Some(0),
            _ => self.cid_to_gid_map.as_ref().map(|_| 0),
        };
        self.cid_gid(cid).or(missing)
    }

    /// The letter that the encoding of a simple font has for a code.
    fn encoded_letter(&self, byte: u8) -> Option<char> {
        match &self.encoding {
            Encoding::Custom(letters) => letters.get(&byte).copied(),
            Encoding::Standard(name) => standard_encoding_lookup(name, byte)?.chars().next(),
            Encoding::Identity => None,
        }
    }

    /// The glyphs that viewers may take for a code of a simple font (9.6.6.4). A code
    /// without any gets glyph 0, as in a composite font, and that is often a box. No
    /// answer where nothing tells them.
    fn simple_glyphs(&self, byte: u8) -> Option<impl Iterator<Item = u16> + '_> {
        let data = self.embedded_font_data.as_deref()?;
        let by_name = self.cff_gid_map.as_ref().map(|map| {
            // A name that the program does not have leaves its own encoding.
            let built_in = || parse_cff_gid_mapping(data).unwrap_or_default();
            let built_in = || self.known_ink.built_in.get_or_init(built_in).get(&byte);
            map.get(&byte).or_else(built_in).copied()
        });
        let program = match by_name {
            Some(_) => None,
            None if !self.is_truetype_font => return None,
            None => match self.known_ink.program(data)? {
                Program::TrueType(program) => Some(program),
                Program::Cff(..) => return None,
            },
        };
        let tables = program.and_then(|program| cmap::Table::parse(&data[program.codes.clone()]));
        let tables = tables.map(|tables| tables.subtables).unwrap_or_default();
        let count = tables.len().min(PARTS as u16);
        // By the code itself first, which finds most of them. In a table of the
        // Macintosh, the letter that the encoding names has a code of its own.
        let letter = self.encoded_letter(byte);
        let codes = [0, 0xf000, 0xf100, 0xf200].map(|page| page + u32::from(byte));
        let tables = (0..count).filter_map(move |table| tables.get(table));
        // One kind of table is made for whole planes and has no order to search in.
        let tables =
            tables.filter(|table| !matches!(table.format, cmap::Format::ManyToOneRangeMappings(_)));
        let by_code = tables.flat_map(move |table| {
            let old = move || {
                let old = letter.filter(|_| table.platform_id == PlatformId::Macintosh);
                let mut codes = old.map(|_| 128..=255)?;
                let code =
                    codes.find(|code| mac_roman_to_unicode(*code) == letter.unwrap_or_default());
                code.map(u32::from)
            };
            let letter = std::iter::once_with(move || old().or(letter.map(u32::from))).flatten();
            let codes = codes.into_iter().chain(letter);
            codes.filter_map(move |code| table.glyph_index(code))
        });
        let named = move || {
            let named = || self.named_glyphs_of(data);
            let named = program.map(|_| self.known_ink.named.get_or_init(named));
            named?.get(&byte).copied()
        };
        let named = std::iter::once_with(named).flatten();
        // Without any table, the code is the number of the glyph.
        let number = program.filter(|_| count == 0).map(|_| u16::from(byte));
        let found = by_code.map(|glyph| glyph.0).chain(named).chain(number);
        let found = by_name.flatten().into_iter().chain(found);
        let mut found = found.filter(|glyph| *glyph != 0).peekable();
        let missing = found.peek().is_none().then_some(0);
        Some(found.chain(missing))
    }

    /// The first glyph of a TrueType program with the name of each code.
    fn named_glyphs_of(&self, data: &[u8]) -> HashMap<u8, u16> {
        let mut found: HashMap<&str, Option<u16>> = HashMap::new();
        found.extend(self.diff_glyph_names.values().map(|name| (&name[..], None)));
        if let Some(face) = Face::parse(data, 0).ok().filter(|_| !found.is_empty()) {
            for (glyph, name) in (0..=u16::MAX).zip(glyph_names(&face)) {
                if let Some(first) = name.and_then(|name| found.get_mut(name)) {
                    first.get_or_insert(glyph);
                }
            }
        }
        let glyph = |(code, name): (&u8, &String)| Some((*code, (*found.get(&name[..])?)?));
        self.diff_glyph_names.iter().filter_map(glyph).collect()
    }
}

/// The most digits on each side of a fraction that is one sign.
const DIGITS: usize = 3;

/// Whether a text is what one sign stands for: a fraction, or what Unicode has as one
/// character, such as "TM", "No.", "a.m.", "km²", "VIII" and "ffi".
fn is_sign(text: &str) -> bool {
    static SIGNS: LazyLock<HashSet<String>> = LazyLock::new(|| {
        let blocks = [
            '\u{2100}'..='\u{218f}',
            '\u{2460}'..='\u{24ff}',
            '\u{3200}'..='\u{33ff}',
            '\u{fb00}'..='\u{fdff}',
            '\u{1f100}'..='\u{1f2ff}',
        ];
        let signs = blocks
            .into_iter()
            .flatten()
            .map(|sign| spelled(&sign.to_string()));
        signs.filter(|sign| letters(sign) > 1).collect()
    });
    let text = spelled(text);
    let is_number = |digits: &str| {
        let some = (1..=DIGITS).contains(&digits.len());
        some && digits.bytes().all(|digit| digit.is_ascii_digit())
    };
    text.split_once('/')
        .is_some_and(|(up, down)| is_number(up) && is_number(down))
        || SIGNS.contains(&text)
}

/// The letters, the digits and the strokes of a sign, without case and forms.
fn spelled(sign: &str) -> String {
    let parts = sign.nfkc().map(|c| if c == '\u{2044}' { '/' } else { c });
    let parts = parts.filter(|c| is_letter(*c) || *c == '/');
    parts.flat_map(char::to_lowercase).collect()
}

/// How many letters and digits a text has.
pub(crate) fn letters(text: &str) -> usize {
    text.chars().filter(|c| is_letter(*c)).count()
}
