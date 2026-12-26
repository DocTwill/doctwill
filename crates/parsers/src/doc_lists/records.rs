//! Read the Word 97+ properties needed for numbers and visibility. The
//! shared reader exposes neither the paragraph's ilfo nor its position.
use super::{notes::Notes, pale};
use std::{collections::HashMap, ops::Range};

/// How far from the mark of a comment the text that it is about is looked for.
const NEAR: usize = 64;

pub(super) fn word(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..)?.first_chunk().copied()?))
}

pub(super) fn long(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..)?.first_chunk().copied()?))
}

pub(super) fn take<'a>(bytes: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
    let (head, rest) = bytes.split_at_checked(n)?;
    *bytes = rest;
    Some(head)
}

/// The stream with the tables of the file, which its header names.
pub(super) fn table_name(doc: &[u8]) -> Option<&'static str> {
    let first = word(doc, 10)? & 0x200 != 0;
    Some(if first { "1Table" } else { "0Table" })
}

/// A FibRgFcLcb97 pair: a zero size means the offset is undefined.
pub(super) fn part<'a>(doc: &[u8], table: &'a [u8], pair: usize) -> Option<&'a [u8]> {
    let len = long(doc, pair + 4)? as usize;
    if len == 0 {
        return Some(&[]);
    }
    table.get(long(doc, pair)? as usize..)?.get(..len)
}

#[derive(Default, Clone, Copy)]
pub(super) struct Props {
    pub style: Option<u16>,
    pub ilfo: Option<i16>,
    pub depth: Option<u8>,
    vanish: Option<u8>,
    special: Option<bool>,
    binary: Option<bool>,
    /// Where its picture stands. Of a paragraph of Word 6 and 95 the number of the look of its mark.
    pub location: Option<u32>,
    character_style: Option<u16>,
    deleted: Option<bool>,
    /// 1 for raised text, 2 for lowered text.
    script: Option<u8>,
    huge: Option<u32>,
    /// The font and the code of a character inserted from a symbol font.
    pub symbol: Option<(u16, u16)>,
    /// The font of its letters.
    pub font: Option<u16>,
    /// There is a line below it.
    pub underlined: bool,
    /// Whether its letters are white, or look like it.
    pub pale: Option<bool>,
    /// It has a fill, or an effect that draws more of its letters than their colour.
    pub ground: bool,
    /// Its letters can stand out of their place.
    pub moved: bool,
    /// The file names a style for it and does not hold that style, so nobody knows how it looks.
    pub lost: bool,
    pub table: bool,
    /// The paragraph after the last cell of a legacy row.
    pub row_end: bool,
    pub outline: Option<u8>,
    /// The style is Word's own for the title of a document.
    pub title: bool,
    /// The style is Word's own for the names of tables and pictures.
    pub caption: bool,
    /// The style is one of Word's own for headings, not one that is made from them.
    pub heading: bool,
    /// Where the lines stand: 1 is the middle.
    pub place: Option<u8>,
    pub removed: bool,
    pub title_page: bool,
    /// Where the mark of the paragraph stands in the stream.
    pub mark: u32,
}

impl Props {
    pub fn special(self) -> bool {
        self.special == Some(true)
    }

    pub fn hidden(self) -> bool {
        self.veiled() || self.deleted == Some(true)
    }

    fn veiled(self) -> bool {
        matches!(self.vanish, Some(1 | 0x81))
    }

    pub fn state(self) -> State {
        match self.deleted {
            Some(true) => State::Deleted,
            _ if self.veiled() => State::Hidden,
            _ => State::Shown,
        }
    }

    /// Whether a style raises its text or lowers it. None where it does neither, and where it also
    /// says whether the text is shown.
    pub fn script(self) -> Option<bool> {
        match self.script {
            _ if self.vanish.is_some() || self.deleted.is_some() => None,
            Some(1) => Some(true),
            Some(2) => Some(false),
            _ => None,
        }
    }

    /// Whether nobody sees its letters on white paper, as far as it tells itself.
    pub fn sunk(self) -> bool {
        self.pale == Some(true)
            && !(self.ground || self.moved || self.lost)
            && self.special != Some(true)
            && self.binary != Some(true)
    }

    /// Visibility in the shared paragraph reader before style resolution.
    pub fn excluded(self) -> bool {
        self.vanish == Some(1) || self.deleted == Some(true)
    }

    /// Word 6 and 95 number their properties with one byte. The short form on a piece still does.
    pub fn set(&mut self, code: u8, value: &[u8]) {
        let Some(&first) = value.first() else {
            return;
        };
        match code {
            0x02 => self.style = word(value, 0),
            0x05 => self.place = Some(first),
            0x41 => self.deleted = Some(first != 0),
            0x47 => self.binary = Some(first != 0),
            0x50 => self.character_style = word(value, 0),
            0x4d => self.ground |= !matches!(first, 0 | pale::WHITE),
            0x4e | 0x4f | 0x58 | 0x59 | 0x74 => self.ground |= first != 0,
            0x5c => self.vanish = Some(first),
            0x62 => self.pale = Some(first == pale::WHITE),
            0x68 => self.script = Some(first),
            0x75 => self.special = Some(matches!(first, 1 | 0x81)),
            _ => {}
        }
    }

    pub fn resolve(mut self, extra: Self, paragraph: Self, styles: &[Self]) -> Self {
        let mut base = paragraph;
        if let Some(id) = extra.character_style.or(self.character_style) {
            base = Self::styled(styles, id);
            base.inherit(paragraph);
        }
        self.inherit(base);
        let mut result = extra;
        result.inherit(self);
        result
    }

    /// What the style with this number says.
    fn styled(styles: &[Self], id: u16) -> Self {
        let lost = || Self {
            lost: true,
            ..Self::default()
        };
        styles.get(usize::from(id)).copied().unwrap_or_else(lost)
    }

    pub fn inherit(&mut self, base: Self) {
        self.ilfo = self.ilfo.or(base.ilfo);
        self.depth = self.depth.or(base.depth);
        self.outline = self.outline.or(base.outline);
        self.title |= base.title;
        self.caption |= base.caption;
        self.place = self.place.or(base.place);
        self.vanish = match self.vanish {
            None | Some(0x80) => base.vanish,
            Some(0x81) if base.vanish.is_none() => Some(0x81),
            Some(0x81) => Some(u8::from(!matches!(base.vanish, Some(1 | 0x81)))),
            value => value,
        };
        self.location = self.location.or(base.location);
        self.special = self.special.or(base.special);
        self.binary = self.binary.or(base.binary);
        self.character_style = self.character_style.or(base.character_style);
        self.deleted = self.deleted.or(base.deleted);
        self.script = self.script.or(base.script);
        self.pale = self.pale.or(base.pale);
        self.ground |= base.ground;
        self.moved |= base.moved;
        self.lost |= base.lost;
    }
}

/// Calls `f` with the code of each property in `data` and the place of its operand. [MS-DOC] §2.6.
/// Each sprm gives its own operand size in spra. Do not search for opcodes in the bytes of another
/// property's operand.
pub(super) fn each(data: &[u8], mut f: impl FnMut(u16, Range<usize>)) -> Option<()> {
    let mut at = 0;
    while data.len() - at >= 2 {
        let code = word(data, at)?;
        at += 2;
        let size = match code >> 13 {
            0 | 1 => 1,
            2 | 4 | 5 => 2,
            3 => 4,
            6 if code == 0xd608 => {
                at += 2;
                usize::from(word(data, at - 2)?).checked_sub(1)?
            }
            6 => {
                let n = usize::from(*data.get(at)?);
                at += 1;
                if code == 0xc615 && n == 255 {
                    // PChgTabsOperand with an extended tab-stop array.
                    let add = 1 + 4 * usize::from(*data.get(at)?);
                    add + 1 + 3 * usize::from(*data.get(at + add)?)
                } else {
                    n
                }
            }
            _ => 3,
        };
        data.get(at..at + size)?;
        f(code, at..at + size);
        at += size;
    }
    Some(())
}

/// How a list of properties is read.
pub(super) type Read = fn(&[u8]) -> Option<Props>;

/// What a list of properties says about numbers and visibility.
pub(super) fn properties(data: &[u8]) -> Option<Props> {
    list(data, |_, _, _| ())
}

/// The same, with all that counts for white letters.
pub(super) fn looks(data: &[u8]) -> Option<Props> {
    list(data, pale::look)
}

fn list(data: &[u8], other: impl Fn(&mut Props, u16, &[u8])) -> Option<Props> {
    let mut props = Props::default();
    each(data, |code, place| {
        let value = &data[place];
        match code {
            0x4600 => props.style = word(value, 0),
            0x460b => props.ilfo = word(value, 0).map(|id| id as i16),
            0x260a => props.depth = Some(value[0]),
            0x2640 => props.outline = Some(value[0]),
            0x2403 | 0x2461 => props.place = Some(value[0]),
            0x2416 | 0x2417 => props.table |= value[0] != 0,
            0x6645 | 0x6646 => props.huge = long(value, 0),
            0x0800 => props.deleted = Some(value[0] != 0),
            0x083c => props.vanish = Some(value[0]),
            0x0855 => props.special = Some(matches!(value[0], 1 | 0x81)),
            0x0806 => props.binary = Some(value[0] != 0),
            0x6a03 => props.location = long(value, 0),
            0x4a30 => props.character_style = word(value, 0),
            0x2a48 => props.script = Some(value[0]),
            0x6a09 => props.symbol = word(value, 0).zip(word(value, 2)),
            0x4a4f => props.font = word(value, 0),
            0x2a3e => props.underlined = value[0] != 0,
            0x300a => props.title_page = value[0] != 0,
            code => other(&mut props, code, value),
        }
    })?;
    Some(props)
}

/// Document-level `fFacingPages` ([MS-DOC] §2.7.2 DopBase) and per-section
/// `fTitlePage` (`sprmSFTitlePage` = 0x300A in each section's `Sepx`).
pub(super) fn margins(doc: &[u8], table: &[u8]) -> (bool, Vec<bool>) {
    let even = part(doc, table, 0x192)
        .and_then(|dop| dop.first())
        .is_some_and(|b| b & 1 != 0);
    let sections = sections(doc, table);
    (
        even,
        sections.iter().map(|props| props.title_page).collect(),
    )
}

/// What each section says about its pages, or nothing where that cannot be read. Sections can share a record:
/// each is read once, and all of them together hold no more than the file.
pub(super) fn sections(doc: &[u8], table: &[u8]) -> Vec<Props> {
    let sed = part(doc, table, 0xca).unwrap_or_default();
    if sed.len() < 20 || !(sed.len() - 4).is_multiple_of(16) {
        return Vec::new();
    }
    let count = (sed.len() - 4) / 16;
    let mut room = doc.len();
    let mut read = |place: u32| {
        let at = usize::try_from(place as i32).ok()?;
        let size = usize::from(word(doc, at)?);
        room = room.checked_sub(size)?;
        looks(doc.get(at + 2..at.checked_add(2 + size)?)?)
    };
    let mut known = HashMap::new();
    let places = (0..count).map(|i| long(sed, 4 * (count + 1) + 12 * i + 2).unwrap_or(u32::MAX));
    let said = places.map(|place| {
        *known
            .entry(place)
            .or_insert_with(|| read(place).unwrap_or_default())
    });
    said.collect()
}

/// Canonical single-byte non-Western LCID for a Windows LCID, or `None` for
/// Western European (Windows-1252) and multi-byte/unmapped languages.
fn non_western_lid(lid: u16) -> Option<u16> {
    Some(match lid & 0x03ff {
        0x19 | 0x02 | 0x22 | 0x23 => 0x0419, // 1251 Cyrillic
        0x15 | 0x05 | 0x1b | 0x0e | 0x24 | 0x1a | 0x18 => 0x0415, // 1250 Central European
        0x08 => 0x0408,                      // 1253 Greek
        0x1f => 0x041f,                      // 1254 Turkish
        0x0d => 0x040d,                      // 1255 Hebrew
        0x01 => 0x0401,                      // 1256 Arabic
        0x25..=0x27 => 0x0425,               // 1257 Baltic
        0x2a => 0x042a,                      // 1258 Vietnamese
        0x1e => 0x041e,                      // 874 Thai
        _ => return None,
    })
}

/// Canonical single-byte non-Western LCID for a Windows `LOGFONT` charset
/// byte (`FFN.chs`), or `None` for Western/symbol/OEM/CJK charsets.
fn charset_lid(chs: u8) -> Option<u16> {
    Some(match chs {
        0xa1 => 0x0408, // GREEK_CHARSET, 1253
        0xa2 => 0x041f, // TURKISH_CHARSET, 1254
        0xa3 => 0x042a, // VIETNAMESE_CHARSET, 1258
        0xb1 => 0x040d, // HEBREW_CHARSET, 1255
        0xb2 => 0x0401, // ARABIC_CHARSET, 1256
        0xba => 0x0425, // BALTIC_CHARSET, 1257
        0xcc => 0x0419, // RUSSIAN_CHARSET, 1251
        0xde => 0x041e, // THAI_CHARSET, 874
        0xee => 0x0415, // EASTEUROPE_CHARSET, 1250
        _ => return None,
    })
}

/// Decode `sprmCFtc` (0x5D), `sprmCLid` (0x61), and `sprmCFSpec` (0x75) from
/// a Word 6.0 / Word 95 single-byte-opcode CHPX `grpprl`.
fn word6_chpx(grp: &[u8]) -> Option<(Option<u16>, Option<u16>, bool)> {
    let (mut ftc, mut lid, mut special) = (None, None, false);
    let rest = super::old::each(grp, false, |op, val| match op {
        93 => ftc = word(val, 0),
        97 => lid = word(val, 0),
        117 => special = val[0] != 0,
        _ => {}
    });
    rest.is_empty().then_some((ftc, lid, special))
}

/// The character set of each font of a Word 6.0 / Word 95 document (`Sttbfffn`, FIB 0xD0):
/// [u16 cbTotal] followed by [u8 cb, FFN...].
pub(super) fn old_fonts(doc: &[u8]) -> Vec<u8> {
    let table = || {
        let (at, size) = (long(doc, 0xd0)? as usize, long(doc, 0xd4)? as usize);
        doc.get(at..at.checked_add(size)?)?.get(2..)
    };
    let mut rest = table().unwrap_or_default();
    let mut fonts = Vec::new();
    while let Some((&size, more)) = rest.split_first()
        && let Some(font) = more.get(..size.into()).filter(|font| !font.is_empty())
    {
        fonts.push(font.get(3).copied().unwrap_or(0));
        rest = &more[size.into()..];
    }
    fonts
}

/// Infer the effective single-byte non-Western LCID for a Word 6.0 / Word 95
/// document whose FIB `lid` defaults to Windows-1252, using its font table
/// (`Sttbfffn`, FIB 0xD0) and character runs (`PlcBteChpx`, FIB 0xB8).
pub(super) fn word6_lid(doc: &[u8]) -> Option<u16> {
    if doc.len() < 0x180 || word(doc, 0)? != 0xa5dc {
        return None;
    }
    let flags = word(doc, 0x0a)?;
    // Skip encrypted, 2-byte (`fExtChar`), or Macintosh-charset files.
    if flags & 0x1100 != 0 || word(doc, 0x14)? == 0x0100 {
        return None;
    }
    if non_western_lid(word(doc, 0x06)?).is_some() {
        return None;
    }
    let fonts = old_fonts(doc);
    let (fc_min, fc_mac) = (long(doc, 0x18)? as usize, long(doc, 0x1c)? as usize);
    let (fc_bte, lcb_bte) = (long(doc, 0xb8)? as usize, long(doc, 0xbc)? as usize);
    if fc_mac <= fc_min || lcb_bte < 10 || !(lcb_bte - 4).is_multiple_of(6) {
        return None;
    }
    let bte = doc.get(fc_bte..fc_bte.checked_add(lcb_bte)?)?;
    let pages = (lcb_bte - 4) / 6;
    let mut votes: HashMap<u16, usize> = HashMap::new();
    let mut western = 0usize;
    for i in 0..pages {
        let pn = usize::from(word(bte, (pages + 1) * 4 + i * 2)?);
        let Some(page) = doc.get(pn.checked_mul(512)?..pn.checked_add(1)?.checked_mul(512)?) else {
            continue;
        };
        let crun = usize::from(page[511]);
        if (crun + 1) * 4 + crun > 511 {
            continue;
        }
        for r in 0..crun {
            let fc0 = (long(page, r * 4)? as usize).max(fc_min);
            let fc1 = (long(page, (r + 1) * 4)? as usize).min(fc_mac);
            if fc1 <= fc0 {
                continue;
            }
            let Some(slice) = doc.get(fc0..fc1) else {
                continue;
            };
            let hi = slice.iter().filter(|&&b| b >= 0x80).count();
            if hi == 0 {
                continue;
            }
            let boff = usize::from(page[(crun + 1) * 4 + r]);
            let (ftc, run_lid, special) = if boff == 0 {
                (None, None, false)
            } else {
                let at = boff * 2;
                let cb = usize::from(*page.get(at)?);
                page.get(at + 1..at + 1 + cb)
                    .and_then(word6_chpx)
                    .unwrap_or((None, None, false))
            };
            if special {
                continue;
            }
            let inferred = ftc
                .and_then(|id| fonts.get(usize::from(id)).copied())
                .and_then(charset_lid)
                .or_else(|| run_lid.and_then(non_western_lid))
                .or_else(|| {
                    ftc.is_none()
                        .then(|| fonts.first().copied().and_then(charset_lid))
                        .flatten()
                });
            if let Some(lid) = inferred {
                *votes.entry(lid).or_insert(0) += hi;
            } else {
                western += hi;
            }
        }
    }
    let total = western + votes.values().sum::<usize>();
    votes
        .into_iter()
        .max_by_key(|&(_, count)| count)
        .filter(|&(_, count)| count * 2 > total)
        .map(|(lid, _)| lid)
}

/// The level in the name of a style, as in "heading 2,h2", which the shared reader goes by.
fn named_level(name: &[u8]) -> Option<u8> {
    let mut units = name
        .as_chunks::<2>()
        .0
        .iter()
        .copied()
        .map(u16::from_le_bytes);
    if !b"heading "
        .iter()
        .all(|&c| units.next().is_some_and(|unit| unit | 32 == u16::from(c)))
    {
        return None;
    }
    let level = units
        .next()?
        .checked_sub(b'1'.into())
        .filter(|&level| level < 9)?;
    matches!(units.next(), None | Some(0 | 44)).then_some(level as u8)
}

/// [MS-DOC] §2.4.6.5: in a paragraph style, the first LPUpx after
/// xstzName is a PAPX. Resolve base styles once, in inheritance order.
/// Before Word 97, a name took one byte per character (not `wide`).
pub(super) fn styles(
    mut bytes: &[u8],
    wide: bool,
    properties: impl Fn(&[u8]) -> Option<Props>,
) -> Option<Vec<Props>> {
    if bytes.is_empty() {
        return Some(Vec::new());
    }
    let len = word(take(&mut bytes, 2)?, 0)?;
    let header = take(&mut bytes, len as usize)?;
    let count = word(header, 0)?;
    let fixed = word(header, 2)? as usize;
    let mut styles = Vec::new();
    let mut bases = Vec::new();
    for _ in 0..count {
        let size = word(take(&mut bytes, 2)?, 0)?;
        let style = take(&mut bytes, size as usize)?;
        let kind = word(style, 2).unwrap_or(0);
        let mut props = Props {
            lost: !matches!(kind & 15, 1 | 2),
            ..Props::default()
        };
        if !props.lost && word(style, 4)? & 15 != 0 {
            let mut start = if wide {
                fixed.checked_add(4 + 2 * usize::from(word(style, fixed)?))?
            } else {
                (fixed + 2 + usize::from(*style.get(fixed)?)).next_multiple_of(2)
            };
            // A paragraph style has PAPX then CHPX. Character styles
            // begin directly with CHPX. Each UPX is word aligned.
            if kind & 15 == 1 {
                let n = usize::from(word(style, start)?);
                if n >= 2 {
                    props = properties(style.get(start + 4..start + 2 + n)?)?;
                }
                let sti = word(style, 0)? & 0xfff;
                let level = if (1..=9).contains(&sti) {
                    Some(sti as u8 - 1)
                } else {
                    style.get(fixed + 2..start).and_then(named_level)
                };
                props.outline = props.outline.or(level);
                props.title = sti == 62;
                props.caption = sti == 34;
                props.heading = (1..=9).contains(&sti);
                start += 2 + n.next_multiple_of(2);
            }
            if kind & 15 == 2 || word(style, 4)? & 15 > 1 {
                let raw = word(style, start)
                    .and_then(|len| style.get(start + 2..start + 2 + usize::from(len)));
                if let Some(chars) = raw.and_then(&properties) {
                    props.vanish = chars.vanish;
                    props.deleted = chars.deleted;
                    props.script = chars.script;
                    props.pale = chars.pale;
                    props.ground |= chars.ground;
                    props.moved |= chars.moved;
                } else {
                    // Nobody can tell whether it has a fill.
                    props.ground = true;
                }
            }
        }
        styles.push(props);
        bases.push(
            (matches!(kind & 15, 1 | 2) && kind >> 4 != 0xfff).then_some((kind >> 4) as usize),
        );
    }
    // Taking an edge as we visit it bounds the work even for cyclic styles.
    let mut path = Vec::new();
    for i in 0..styles.len() {
        let mut current = i;
        while let Some(parent) = bases[current].take().filter(|&p| p < styles.len()) {
            path.push(current);
            current = parent;
        }
        while let Some(child) = path.pop() {
            let base = styles[current];
            styles[child].inherit(base);
            current = child;
        }
    }
    Some(styles)
}

pub(super) struct Runs(pub Vec<(u32, u32, Props)>);

/// The pages of properties that a PlcfBte names, `None` for one that the stream does not hold.
pub(super) fn pages<'a>(doc: &'a [u8], index: &[u8]) -> impl Iterator<Item = Option<&'a [u8]>> {
    page_places(index).map(|at| doc.get(at?..)?.get(..512))
}

/// Where these pages stand in the stream.
pub(super) fn page_places(index: &[u8]) -> impl Iterator<Item = Option<usize>> {
    let count = index.len().saturating_sub(4) / 8;
    (0..count).map(move |i| {
        let page = (long(index, (count + 1 + i) * 4)? & 0x3fffff) as usize;
        page.checked_mul(512)
    })
}

/// Where a page with so many runs tells the place of the record of run `i`. PAPX descriptors are 13
/// bytes, CHPX descriptors are single bytes.
fn place(runs: usize, i: usize, para: bool) -> usize {
    (runs + 1) * 4 + i * if para { 13 } else { 1 }
}

/// What a page says about its run `i`, the properties of a paragraph behind the number of its style.
/// Empty where it says nothing.
pub(super) fn record(page: &[u8], i: usize, para: bool) -> Option<&[u8]> {
    page.get(record_place(page, i, para)?)
}

/// Where that stands on the page.
pub(super) fn record_place(page: &[u8], i: usize, para: bool) -> Option<Range<usize>> {
    let offset = *page.get(place(page[511].into(), i, para))? as usize * 2;
    if offset == 0 {
        return Some(0..0);
    }
    let mut record = page.get(offset..511)?;
    let mut len = take(&mut record, 1)?[0] as usize;
    if para {
        // PapxInFkp: a leading zero introduces an even-sized
        // GrpPrlAndIstd. Otherwise its size is 2*cw - 1.
        len = if len == 0 {
            take(&mut record, 1)?[0] as usize * 2
        } else {
            len * 2 - 1
        };
    }
    let start = 511 - record.len();
    (len <= record.len()).then_some(start..start + len)
}

impl Runs {
    /// A PlcfBte indexes 512-byte formatting pages by file offset.
    pub fn read(
        doc: &[u8],
        index: &[u8],
        data: &[u8],
        para: bool,
        properties: Read,
    ) -> Option<Self> {
        let mut runs = Vec::new();
        if index.is_empty() {
            return Some(Self(runs));
        }
        if index.len().checked_sub(4)? / 8 > doc.len() / 512 {
            return None;
        }
        let mut huge = HashMap::new();
        let mut budget = data.len();
        for page in pages(doc, index) {
            let page = page?;
            let count = page[511] as usize;
            // Runs of a page share their records. The first run with each, by the place of the record.
            let (first, mut known) = (runs.len(), [None::<u8>; 256]);
            for i in 0..count {
                let start = long(page, 4 * i)?;
                let end = long(page, 4 * i + 4)?;
                if start >= end || runs.last().is_some_and(|&(_, prev, _)| prev > start) {
                    return None;
                }
                let known = &mut known[usize::from(*page.get(place(count, i, para))?)];
                if let Some(same) = *known {
                    runs.push((start, end, runs[first + usize::from(same)].2));
                    continue;
                }
                *known = Some(i as u8);
                let mut props = Props::default();
                let block = record(page, i, para)?;
                if !block.is_empty() {
                    if para {
                        props = properties(block.get(2..)?)?;
                        if let Some(at) = props.huge {
                            // sprmPHugePapx references PrcData in Data. Read
                            // each once and bound work on overlapping records.
                            if let std::collections::hash_map::Entry::Vacant(entry) = huge.entry(at)
                            {
                                let mut more = data.get(at as usize..)?;
                                let len = usize::from(word(take(&mut more, 2)?, 0)?);
                                budget = budget.checked_sub(len)?;
                                entry.insert(properties(take(&mut more, len)?)?);
                            }
                            props.inherit(huge[&at]);
                        }
                        props.style = props.style.or(word(block, 0));
                    } else {
                        props = properties(block)?;
                    }
                }
                runs.push((start, end, props));
            }
        }
        Some(Self(runs))
    }

    /// The properties at a place of the stream, and where they end.
    fn from(&self, at: usize) -> (Props, usize) {
        let i = self.0.partition_point(|run| run.1 as usize <= at);
        match self.0.get(i) {
            Some(&(start, _, _)) if at < start as usize => (Props::default(), start as usize),
            Some(&(_, end, run)) => (run, end as usize),
            None => (Props::default(), usize::MAX),
        }
    }

    /// How many bytes from `fc` on have the same properties.
    pub fn rest(&self, fc: u32) -> usize {
        let i = self.0.partition_point(|&(_, end, _)| end <= fc);
        self.0.get(i).map_or(0, |run| (run.1 - fc) as usize)
    }

    /// Where the data of the field that this character belongs to stand in the Data stream.
    pub fn place(&self, fc: u32) -> Option<u32> {
        let run = self.at(fc);
        run.location.filter(|_| run.binary == Some(true))
    }

    pub fn at(&self, fc: u32) -> Props {
        self.run(fc).1
    }

    /// The same with the end of the run, if there is one.
    pub fn run(&self, fc: u32) -> (Option<u32>, Props) {
        let i = self.0.partition_point(|&(_, end, _)| end <= fc);
        let run = self.0.get(i).filter(|&&(start, _, _)| start <= fc);
        run.map(|run| (Some(run.1), run.2)).unwrap_or_default()
    }
}

/// A Prm on a piece adds properties after the paragraph's direct formatting.
pub(super) fn piece_props(prm: u16, groups: &[Props]) -> Option<Props> {
    if prm & 1 != 0 {
        return groups.get((prm >> 1) as usize).copied();
    }
    let mut props = Props::default();
    let value = (prm >> 8) as u8;
    match (prm as u8) >> 1 {
        0x0c => props.depth = Some(value),
        code => props.set(code, &[value]),
    }
    Some(props)
}

/// What Word does with a character that a note or a shape hangs on. Of two that disagree, the
/// later one counts.
#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum State {
    Shown,
    Hidden,
    /// Deleted by a tracked change, or never used.
    Deleted,
    /// Not found, or not readable.
    #[default]
    Lost,
}

/// A valid selection cannot cross a story boundary (§2.2.3). The PLC
/// positions are relative to each part and name the beginning of a note,
/// a comment or a text box. Headers also include separator stories.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Part {
    Body,
    Footnote,
    Header,
    Comment,
    Endnote,
    Box,
    HeaderBox,
}

struct Stories<'a> {
    parts: Vec<(Part, usize, &'a [u8])>,
    index: usize,
    start: usize,
    story: usize,
    popped: usize,
}

impl<'a> Stories<'a> {
    fn read(doc: &[u8], table: &'a [u8]) -> Option<Self> {
        let mut parts = Vec::new();
        let mut end = long(doc, 0x4c)? as usize;
        parts.push((Part::Body, end, &[][..]));
        for (kind, ccp, pair) in [
            (Part::Footnote, 0x50, 3),
            (Part::Header, 0x54, 11),
            (Part::Comment, 0x5c, 5),
            (Part::Endnote, 0x60, 47),
            (Part::Box, 0x64, 56),
            (Part::HeaderBox, 0x68, 58),
        ] {
            let len = long(doc, ccp)? as usize;
            if len == 0 {
                continue;
            }
            end = end.checked_add(len)?;
            let plc = part(doc, table, 0x9a + pair * 8).unwrap_or_default();
            // A PlcftxbxTxt has a 22-byte FTXBXS per range. The
            // final CP of a note or comment PLC is undefined.
            let n = if matches!(kind, Part::Box | Part::HeaderBox) {
                plc.len().saturating_sub(4) / 26
            } else {
                (plc.len() / 4).saturating_sub(2)
            };
            parts.push((kind, end, &plc[..4 * n]));
        }
        Some(Self {
            parts,
            index: 0,
            start: 0,
            story: 0,
            popped: 0,
        })
    }

    fn at(&mut self, cp: usize) -> Option<(Part, usize, usize)> {
        while cp >= self.parts.get(self.index)?.1 {
            self.start = self.parts[self.index].1;
            self.index += 1;
            self.story = self.start;
            self.popped = 0;
        }
        let (kind, _, starts) = &mut self.parts[self.index];
        while starts.len() >= 4 && long(starts, 0)? as usize <= cp - self.start {
            self.story = self.start + long(take(starts, 4)?, 0)? as usize;
            self.popped += 1;
        }
        Some((*kind, self.story, self.popped.saturating_sub(1)))
    }
}

/// The text that Word does not show and that left the stream.
#[derive(Default)]
pub(super) struct Withheld {
    /// How many stretches of hidden text, without those that were deleted or stand in a box.
    pub count: usize,
    pub any: bool,
    /// Some could not leave it, because the same bytes show elsewhere.
    pub conflict: bool,
}

/// How many of the next characters of this size stand before the first control character, `most` of
/// them at most.
pub(super) fn letters(text: &[u8], size: usize, most: usize) -> usize {
    /// So many bytes are looked at together.
    const STEP: usize = 32;
    let text = &text[..text.len().min(most * size)];
    let control = |unit: &[u8]| unit[0] < 32 && unit[1..].iter().all(|&byte| byte == 0);
    let steps = text.as_chunks::<STEP>().0.iter();
    let clear = steps.take_while(|step| match size {
        1 => step.iter().fold(true, |clear, &byte| clear & (byte >= 32)),
        _ => {
            let units = step.as_chunks::<2>().0.iter();
            units.fold(true, |clear, &unit| {
                clear & (u16::from_le_bytes(unit) >= 32)
            })
        }
    });
    let clear = clear.count() * STEP;
    let rest = text[clear..].chunks_exact(size);
    clear / size + rest.take_while(|unit| !control(unit)).count()
}

/// Whether characters of this size hold more than white space.
fn words(text: &[u8], size: usize) -> bool {
    text.chunks_exact(size).any(|u| {
        let c = if size == 1 {
            u[0] as u16
        } else {
            u16::from_le_bytes([u[0], u[1]])
        };
        !blank(c, size)
    })
}

/// Whether a character of this size is white space. In one byte, 0x85 is an ellipsis and not the
/// control character with the same number.
pub(super) fn blank(unit: u16, size: usize) -> bool {
    (size > 1 || unit != 0x85) && char::from_u32(unit.into()).is_some_and(char::is_whitespace)
}

/// Whether a `PlcfHdd` sub-story ([MS-DOC] §2.4.6.2) is inactive for the
/// document's `fFacingPages` (`even`) and per-section `fTitlePage` flags.
fn inactive_header_story(slot: usize, even: bool, title_pages: &[bool]) -> bool {
    if slot < 6 {
        return true;
    }
    let sec = (slot - 6) / 6;
    match (slot - 6) % 6 {
        0 | 2 => !even,
        4 | 5 => !title_pages.get(sec).copied().unwrap_or(false),
        _ => false,
    }
}

// A negative prefilter only. Interpret operands exclusively through properties().
pub(super) fn may_hide(doc: &[u8], table: &[u8]) -> bool {
    let vanish = |bytes: &[u8]| {
        memchr::memmem::find_iter(bytes, &[0x3c, 8])
            .any(|i| matches!(bytes.get(i + 2), Some(1 | 0x81)))
    };
    vanish(doc)
        || part(doc, table, 0xa2).is_some_and(vanish)
        || part(doc, table, 0x1a2).is_some_and(|clx| {
            // The short form on a piece, Prm0 with isprm 0x5c.
            vanish(clx) || clx.windows(2).any(|w| matches!(w, [0xb8, 1 | 0x81]))
        })
}

/// The paragraph properties are the ones covering its terminating mark,
/// even if fast saves scattered its text across several pieces (§2.4.6.1).
/// Only track whether any nonblank text survives the shared reader, to
/// align the marks with its paragraphs. Never reconstruct the body here.
pub(super) fn paragraphs(
    doc: &mut [u8],
    table: &[u8],
    data: &[u8],
    (even, title_pages): (bool, &[bool]),
    pictures: &mut super::pictures::Anchors,
    notes: &mut Notes,
    mut emit: impl FnMut(Part, usize, Props, bool, bool) -> Option<()>,
) -> Option<Withheld> {
    let mut stories = Stories::read(doc, table)?;
    let text_len = stories.parts.last()?.1;
    if text_len > doc.len().saturating_mul(2) {
        return None;
    }
    // Most files have no white letters.
    let read = match pale::may_hold(doc, table) {
        true => looks,
        false => properties,
    };
    let para = Runs::read(doc, part(doc, table, 0x102)?, data, true, read)?;
    let chars = Runs::read(doc, part(doc, table, 0xfa)?, data, false, read)?;
    let styles = styles(part(doc, table, 0xa2)?, true, read)?;
    let sed = part(doc, table, 0xca)?;
    let sections = sed.len().saturating_sub(4) / 16;
    let mut section = 1;
    let mut clx = part(doc, table, 0x1a2)?;
    let mut groups = Vec::new();
    while clx.first() == Some(&1) {
        let size = word(take(&mut clx, 3)?, 1)?;
        groups.push(read(take(&mut clx, size as usize)?)?);
    }
    if take(&mut clx, 1)?[0] != 2 {
        return None;
    }
    let size = long(take(&mut clx, 4)?, 0)? as usize;
    let plc = take(&mut clx, size)?;
    let pieces = size.checked_sub(4)? / 12;
    let mut cp = 0;
    let mut pending = Vec::new();
    // Do not materialize more anchors than fit in the two streams.
    let mut budget = doc.len().saturating_add(table.len());
    let mut visible = false;
    let mut hidden_text = false;
    // Some files put the preceding paragraph mark in the run of hidden words.
    // Keep the start of those words only while the same character run continues.
    let mut hidden_start = None;
    let mut fields = Vec::new();
    let mut instructions = 0;
    let runs = || chars.0.iter().map(|r| &r.2);
    let veiled = styles.iter().chain(&groups).chain(runs());
    // Whether some letters are white, and stand on nothing but the paper where the text tells no other ground.
    let mut prms = (0..pieces).map(|i| word(plc, (pieces + 1) * 4 + i * 8 + 6));
    let white = |props: &Props| props.pale == Some(true);
    let bare = (veiled.clone().any(white) || prms.any(|prm| prm == Some(pale::PIECE))) && {
        let paragraphs = para.0.iter().map(|r| &r.2);
        pale::bare(doc, table, veiled.clone().chain(paragraphs))
    };
    let white_cells = if bare && para.0.iter().any(|run| run.2.table) {
        super::rows::white_cells(doc, table, data).unwrap_or_default()
    } else {
        Vec::new()
    };
    // Where text that must leave the stream begins, at the earliest. The shared reader leaves
    // the deleted text of the body out, but not that of the other stories.
    let from = if bare || veiled.copied().any(Props::veiled) {
        0
    } else if runs().any(|run| run.deleted == Some(true)) {
        stories.parts[0].1
    } else {
        let boxed = |part: &(Part, usize, &[u8])| matches!(part.0, Part::Box | Part::HeaderBox);
        let boxes = stories.parts.iter().position(boxed);
        boxes.map_or(usize::MAX, |i| stories.parts[i - 1].1)
    };
    // Fast saves can reuse the same bytes. Count every use before changing
    // a character. When even one occurrence shows, leave those bytes alone.
    let mut uses = Vec::new();
    let mut scanned = false;
    let mut withheld = Withheld::default();
    let mut spans: Vec<(Range<usize>, usize, Props)> = Vec::new();
    // Where the paragraph begins, the references to notes in it, and the next one.
    let (mut first, mut cited, mut next) = (0, Vec::new(), 0);
    let place = |notes: &Notes, i: usize| notes.references.get(i).map_or(usize::MAX, |n| n.cp);
    let mut due = place(notes, next);
    for i in 0..pieces {
        if cp == text_len {
            break;
        }
        if long(plc, i * 4)? as usize != cp {
            return None;
        }
        let end = text_len.min(long(plc, i * 4 + 4)? as usize);
        let pcd = (pieces + 1) * 4 + i * 8;
        let fc = long(plc, pcd + 2)?;
        let (base, width) = if fc & 0x40000000 != 0 {
            ((fc & 0x3fffffff) / 2, 1)
        } else {
            (fc, 2)
        };
        let extra = piece_props(word(plc, pcd + 6)?, &groups)?;
        let from = if extra.vanish.is_some() || extra.deleted == Some(true) {
            0
        } else {
            from
        };
        let count = end.checked_sub(cp)?;
        let mut next_one = 0;
        while next_one < count {
            let j = next_one;
            // Most characters are letters with which the text only goes on.
            let pos = base as usize + j * width;
            let kept = cp >= from && instructions == 0;
            let mut until = doc.len();
            let goes_on = if kept {
                j > 0 && spans.last().is_some_and(|(range, ..)| range.end == pos)
            } else if visible || instructions == 0 {
                visible
            } else {
                // In a field's instruction, it counts only whether some of it is hidden.
                hidden_text || {
                    let (mut run, direct) = (extra, chars.from(pos));
                    run.inherit(direct.0);
                    until = until.min(direct.1);
                    !run.excluded()
                }
            };
            if goes_on {
                let stop = if cp < from { due.min(from) } else { due };
                let most = (count - j).min(stop.saturating_sub(cp));
                let more = letters(doc.get(pos..until).unwrap_or_default(), width, most);
                if more > 0 {
                    if kept && let Some((range, ..)) = spans.last_mut() {
                        range.end += more * width;
                    }
                    cp += more;
                    next_one += more;
                    continue;
                }
            }
            next_one += 1;
            cp += 1;
            let fc = base.checked_add((j * width) as u32)?;
            let ch = doc.get(fc as usize..)?.get(..width)?;
            let unit = if width == 1 {
                ch[0] as u16
            } else {
                word(ch, 0)?
            };
            if cp > due {
                if instructions == 0 {
                    cited.push((next, fc, extra));
                }
                next += 1;
                due = place(notes, next);
            }
            // Inline and floating picture anchors, including in all
            // subsidiary stories. Apply the paragraph style at its mark.
            if matches!(unit, 1 | 8) {
                let result = chars.at(fc).resolve(extra, Props::default(), &styles);
                if result.special == Some(true) && result.binary != Some(true) {
                    let (kind, _, slot) = stories.at(cp - 1)?;
                    let unused =
                        kind == Part::Header && inactive_header_story(slot, even, title_pages);
                    // A field shows its result, not its instruction.
                    let state = if unused || instructions > 0 {
                        State::Deleted
                    } else {
                        pictures.state((doc, table), kind, slot)
                    };
                    let anchor = if unit == 1 {
                        result.location.map(super::pictures::Anchor::Inline)
                    } else {
                        Some(super::pictures::Anchor::Floating(
                            kind,
                            cp - 1 - stories.start,
                        ))
                    };
                    if let Some(anchor) = anchor {
                        budget =
                            budget.checked_sub(size_of::<(super::pictures::Anchor, Props)>())?;
                        pending.push((anchor, fc, extra, state));
                    }
                }
            }
            let boundary =
                unit == 12 && section < sections && long(sed, 4 * section)? as usize == cp;
            if matches!(unit, 7 | 13) || boundary {
                section += usize::from(boundary);
                let direct = para.at(fc);
                let mut props = extra;
                props.inherit(direct);
                props.table = direct.table;
                let style = extra.style.or(direct.style).unwrap_or_default();
                props.style = Some(style);
                props.mark = fc;
                props.inherit(Props::styled(&styles, style));
                for (anchor, pos, piece, state) in pending.drain(..) {
                    let run = chars.at(pos).resolve(piece, props, &styles);
                    pictures.add(anchor, state.max(run.state()));
                }
                for (i, pos, piece) in cited.drain(..) {
                    let direct = chars.at(pos);
                    let run = direct.resolve(piece, props, &styles);
                    let note = &notes.references[i];
                    // What a comment is about stands before its mark, or else after it. The mark
                    // itself can be hidden without the comment.
                    let veiled = |cp: usize| {
                        let (piece, place) = notes.text.find(cp)?;
                        notes.text.unit(doc, cp).filter(|&unit| unit > 32)?;
                        let piece = piece_props(piece.prm, &groups)?;
                        let run = chars.at(place.start as u32);
                        Some(run.resolve(piece, props, &styles).veiled())
                    };
                    let about = || {
                        let before = (first..note.cp).rev().take(NEAR);
                        before.chain((note.cp + 1..cp).take(NEAR)).find_map(veiled)
                    };
                    let state = if run.deleted == Some(true) {
                        State::Deleted
                    } else if !note.comments() {
                        [State::Shown, State::Hidden][usize::from(run.veiled())]
                    } else if about() == Some(true) {
                        State::Hidden
                    } else {
                        let mut mark = piece;
                        mark.inherit(direct);
                        // The shared reader leaves such a character out.
                        [State::Shown, State::Lost][usize::from(mark.excluded())]
                    };
                    let note = &mut notes.references[i];
                    note.state = state;
                    note.symbol = direct.symbol;
                    let width = notes.text.find(note.cp).map_or(1, |found| found.0.width);
                    note.run = chars.rest(pos) / width;
                }
                let (kind, story, slot) = stories.at(cp - 1)?;
                let state = pictures.state((doc, table), kind, slot);
                let mut hidden_after_mark = false;
                let mut stretch = false;
                for (range, size, piece) in spans.drain(..) {
                    let mut pos = range.start;
                    while pos < range.end {
                        let (direct, end) = chars.from(pos);
                        let end = end.min(range.end);
                        let run = direct.resolve(piece, props, &styles);
                        let special = run.special == Some(true);
                        let boxed = state != State::Shown;
                        if boxed && !run.hidden() && !special && words(&doc[pos..end], size) {
                            pictures.boxes.leave_out(kind, slot, state);
                        }
                        if boxed || run.hidden() {
                            hidden_text = true;
                            hidden_after_mark |= run.veiled() && hidden_start == Some((story, pos));
                            let deleted = run.deleted == Some(true);
                            if kind != Part::Body || direct.deleted != Some(true) {
                                if !scanned {
                                    uses = shared_bytes(plc, pieces, text_len, doc.len())?;
                                    scanned = true;
                                }
                                // An optional hyphen disappears without moving CPs.
                                for at in (pos..end).step_by(size) {
                                    if at + size > end
                                        || (!uses.is_empty() && uses[at..at + size].contains(&2))
                                    {
                                        pictures.boxes.unchecked |= boxed;
                                        withheld.conflict |= !boxed;
                                        continue;
                                    }
                                    let word = !deleted && !boxed && !special;
                                    withheld.count += usize::from(!stretch && word);
                                    withheld.any = true;
                                    stretch = !deleted;
                                    doc[at..at + size].copy_from_slice(&[31, 0][..size]);
                                }
                            }
                        } else {
                            let sunk = bare
                                && run.sunk()
                                && !special
                                && (!props.table
                                    || kind == Part::Body
                                        && white_cells.binary_search(&fc).is_ok())
                                && !matches!(kind, Part::Comment | Part::Box | Part::HeaderBox)
                                && words(&doc[pos..end], size);
                            if sunk && !scanned {
                                uses = shared_bytes(plc, pieces, text_len, doc.len())?;
                                scanned = true;
                            }
                            // Where the same bytes stand for other letters too, those may show.
                            if sunk && (uses.is_empty() || !uses[pos..end].contains(&2)) {
                                withheld.count += usize::from(!stretch);
                                withheld.any = true;
                                stretch = true;
                                pale::blank(&mut doc[pos..end], size);
                            } else {
                                stretch = false;
                                visible = visible || words(&doc[pos..end], size);
                            }
                        }
                        pos = end;
                    }
                }
                let empty = cp - first == 1;
                first = cp;
                let (end, mark) = chars.run(fc);
                let mark = mark.resolve(extra, props, &styles);
                let after = fc as usize + width;
                hidden_start = (unit == 13
                    && !empty
                    && mark.veiled()
                    && end.is_some_and(|end| end as usize > after))
                .then_some((story, after));
                // A hidden stand-alone mark may advance a counter without
                // printing it (§2.4.6.4). A removed item, or one with all
                // of its text and the mark hidden, never enters the list.
                // Neither does a paragraph that is only the end of a section.
                props.removed = mark.deleted == Some(true)
                    || (!visible && hidden_text && (mark.hidden() || hidden_after_mark))
                    || (boundary && empty);
                emit(
                    kind,
                    story,
                    props,
                    visible,
                    mark.deleted == Some(true) || (!visible && mark.hidden()),
                )?;
                visible = false;
                hidden_text = false;
                fields.clear();
                instructions = 0;
                continue;
            }
            // The shared reader hands on these control characters, which may stand in for text.
            let text = matches!(unit, 6 | 9 | 11 | 15..=18 | 22..=30 | 32..);
            if cp > from && instructions == 0 && text {
                let pos = fc as usize;
                if let Some((range, _, _)) = spans.last_mut()
                    && j != 0
                    && range.end == pos
                {
                    range.end += width;
                } else {
                    if spans.len() > doc.len() / 8 {
                        return None;
                    }
                    spans.push((pos..pos + width, width, extra));
                }
                continue;
            }
            if visible && !matches!(unit, 19..=21)
                || matches!(unit, 1 | 2 | 5 | 8 | 31)
                || blank(unit, width)
            {
                continue;
            }
            let mut run = extra;
            run.inherit(chars.at(fc));
            if run.excluded() {
                hidden_text = true;
                continue;
            }
            // A field's instruction has no representation in the IR.
            match unit {
                19 => {
                    fields.push(true);
                    instructions += 1;
                }
                20 if fields.last() == Some(&true) => {
                    *fields.last_mut()? = false;
                    instructions -= 1;
                }
                21 => instructions -= usize::from(fields.pop() == Some(true)),
                20 => {}
                _ => visible = instructions == 0,
            }
        }
    }
    (cp == text_len && !visible && spans.is_empty()).then_some(withheld)
}

/// A stretch of the text whose characters follow each other in the stream.
#[derive(Clone, Copy)]
pub(super) struct Piece {
    /// The position of its first character in the text, and where that stands in the stream.
    pub cp: usize,
    pub at: usize,
    /// How many characters it holds, and how many bytes each of them takes.
    pub len: usize,
    pub width: usize,
    prm: u16,
}

impl Piece {
    /// Where its characters stand in the stream.
    pub fn bytes(&self) -> Range<usize> {
        self.at..self.at + self.len * self.width
    }

    /// Whether it says nothing about the look of its characters itself.
    pub fn plain(&self) -> bool {
        self.prm == 0
    }

    /// One whose own properties do not matter.
    pub fn new(cp: usize, at: usize, len: usize, width: usize) -> Self {
        Self {
            cp,
            at,
            len,
            width,
            prm: 0,
        }
    }
}

fn pieces(plc: &[u8], count: usize, text_len: usize) -> Option<Vec<Piece>> {
    let mut pieces = Vec::new();
    for i in 0..count {
        let cp = long(plc, 4 * i)? as usize;
        if cp >= text_len {
            break;
        }
        let end = text_len.min(long(plc, 4 * i + 4)? as usize);
        let place = 4 * (count + 1) + 8 * i;
        let fc = long(plc, place + 2)? as usize;
        let (at, width) = if fc & 0x4000_0000 != 0 {
            ((fc & 0x3fff_ffff) / 2, 1)
        } else {
            (fc, 2)
        };
        pieces.push(Piece {
            cp,
            at,
            len: end.checked_sub(cp)?,
            width,
            prm: word(plc, place + 6)?,
        });
    }
    Some(pieces)
}

/// The text of all stories, for the few places that must be found again.
#[derive(Default)]
pub(super) struct Text {
    pub pieces: Vec<Piece>,
    uses: Vec<u8>,
}

impl Text {
    pub fn read(doc: &[u8], table: &[u8]) -> Option<Self> {
        let text_len = Stories::read(doc, table)?.parts.last()?.1;
        if text_len > doc.len().saturating_mul(2) {
            return None;
        }
        let mut clx = part(doc, table, 0x1a2)?;
        while clx.first() == Some(&1) {
            let size = word(take(&mut clx, 3)?, 1)?;
            take(&mut clx, size as usize)?;
        }
        if take(&mut clx, 1)?[0] != 2 {
            return None;
        }
        let size = long(take(&mut clx, 4)?, 0)? as usize;
        let plc = take(&mut clx, size)?;
        let count = size.checked_sub(4)? / 12;
        Some(Self {
            pieces: pieces(plc, count, text_len)?,
            uses: shared_bytes(plc, count, text_len, doc.len())?,
        })
    }

    /// The piece with the character at a position of the text, and where that stands in the stream.
    pub fn find(&self, cp: usize) -> Option<(Piece, Range<usize>)> {
        let i = self.pieces.partition_point(|p| p.cp + p.len <= cp);
        let piece = *self.pieces.get(i).filter(|p| p.cp <= cp)?;
        let at = piece.at + (cp - piece.cp) * piece.width;
        Some((piece, at..at + piece.width))
    }

    /// The character at a position of the text.
    pub fn unit(&self, doc: &[u8], cp: usize) -> Option<u16> {
        match *doc.get(self.find(cp)?.1)? {
            [byte] => Some(byte.into()),
            ref bytes => word(bytes, 0),
        }
    }

    /// Where the character at `cp` stands in the stream, if its bytes stand for no other as well.
    pub fn alone(&self, doc: &[u8], cp: usize) -> Option<Range<usize>> {
        let place = self.find(cp)?.1;
        doc.get(place.clone())?;
        let shared = !self.uses.is_empty() && self.uses.get(place.clone())?.contains(&2);
        (!shared).then_some(place)
    }

    /// Whether some bytes of the stream stand for several characters.
    pub fn shares(&self) -> bool {
        !self.uses.is_empty()
    }

    /// The characters at some positions of the text.
    pub fn read_out(&self, doc: &[u8], range: Range<usize>) -> String {
        let bytes = range.filter_map(|cp| doc.get(self.find(cp)?.1));
        bytes
            .map(|bytes| match bytes {
                [_] => encoding_rs::WINDOWS_1252.decode(bytes).0.into_owned(),
                _ => String::from_utf16_lossy(&[word(bytes, 0).unwrap_or_default()]),
            })
            .collect()
    }
}

/// The parts of the text, each with the position where it ends.
pub(super) fn ends(doc: &[u8], table: &[u8]) -> Option<Vec<(Part, usize)>> {
    let parts = Stories::read(doc, table)?.parts.into_iter();
    Some(parts.map(|(kind, end, _)| (kind, end)).collect())
}

/// Where the story of a part begins in the text, and how long it is.
pub(super) fn story(doc: &[u8], part: Part) -> Option<(usize, usize)> {
    let mut start = 0usize;
    for (kind, ccp) in [
        (Part::Body, 0x4c),
        (Part::Footnote, 0x50),
        (Part::Header, 0x54),
        (Part::Comment, 0x5c),
        (Part::Endnote, 0x60),
    ] {
        let len = long(doc, ccp)? as usize;
        if kind == part {
            return Some((start, len));
        }
        start = start.checked_add(len)?;
    }
    None
}

/// Expand resultless visible Word fields (`EQ` phonetic guides/equations and
/// the text of buttons) in place in the `WordDocument` stream.
pub(super) fn expand_visible_fields(doc: &mut [u8], table: &[u8]) -> bool {
    if !crate::office::fields::has_doc_keyword(doc) {
        return false;
    }
    let Some(stories) = Stories::read(doc, table) else {
        return false;
    };
    let Some(text_len) = stories.parts.last().map(|p| p.1) else {
        return false;
    };
    if text_len == 0 || text_len > doc.len().saturating_mul(2) {
        return false;
    }
    let Some(mut clx) = part(doc, table, 0x1a2) else {
        return false;
    };
    while clx.first() == Some(&1) {
        let Some(head) = take(&mut clx, 3) else {
            return false;
        };
        let Some(size) = word(head, 1) else {
            return false;
        };
        if take(&mut clx, size as usize).is_none() {
            return false;
        }
    }
    if take(&mut clx, 1).and_then(|b| b.first()) != Some(&2) {
        return false;
    }
    let Some(size) = take(&mut clx, 4)
        .and_then(|b| long(b, 0))
        .map(|n| n as usize)
    else {
        return false;
    };
    let Some(plc) = take(&mut clx, size) else {
        return false;
    };
    let Some(pieces) = size.checked_sub(4).map(|n| n / 12) else {
        return false;
    };

    let boundaries: Vec<usize> = stories.parts.iter().map(|p| p.1).collect();
    let mut part_idx = 0usize;
    let len = doc.len();
    let mut fields = Fields::new(|| shared_bytes(plc, pieces, text_len, len));
    let mut cp = 0usize;

    for i in 0..pieces {
        if cp == text_len {
            break;
        }
        if long(plc, i * 4).map(|n| n as usize) != Some(cp) {
            break;
        }
        let Some(raw_end) = long(plc, i * 4 + 4).map(|n| n as usize) else {
            break;
        };
        let end = text_len.min(raw_end);
        let Some(count) = end.checked_sub(cp) else {
            break;
        };
        let pcd = (pieces + 1) * 4 + i * 8;
        let Some(fc) = long(plc, pcd + 2) else {
            break;
        };
        let (base, width) = if fc & 0x40000000 != 0 {
            ((fc & 0x3fffffff) / 2, 1usize)
        } else {
            (fc, 2usize)
        };
        for j in 0..count {
            while part_idx < boundaries.len() && cp >= boundaries[part_idx] {
                fields.end_story();
                part_idx += 1;
            }
            cp += 1;
            let at = (base as usize).checked_add(j * width);
            if at.and_then(|at| fields.take(doc, at, width)).is_none() {
                return fields.modified;
            }
        }
    }
    fields.modified
}

struct OpenField {
    in_result: bool,
    all_wide: bool,
    slots: Vec<(usize, u8)>,
    units: Vec<u16>,
    /// Where the first field in its code begins.
    nested: Option<usize>,
}

/// The fields of a text that have not ended yet. When one ends whose code shows, the trailing slots
/// of its code are rewritten to `\x14` + display text. The text of a button can hold fields. Then
/// `\x14` alone goes before it.
/// Preserves stream length and every CP/FC offset so CHPX/PAPX formatting,
/// vanished-text blanking, and tracked deletions stay exact.
pub(super) struct Fields<F> {
    stack: Vec<OpenField>,
    /// How many of them have not come to their result.
    codes: usize,
    /// How often the text uses each byte of the stream, up to 2 times, or nothing if none is used twice.
    count: F,
    uses: Option<Vec<u8>>,
    pub modified: bool,
}

impl<F: FnMut() -> Option<Vec<u8>>> Fields<F> {
    pub fn new(count: F) -> Self {
        Self {
            stack: Vec::new(),
            codes: 0,
            count,
            uses: None,
            modified: false,
        }
    }

    /// No field goes on into the next text.
    pub fn end_story(&mut self) {
        self.stack.clear();
        self.codes = 0;
    }

    /// Whether the next character stands in no field.
    pub fn is_empty(&self) -> bool {
        self.stack.is_empty()
    }

    /// Reads the next character, which stands at `at`. `None` for a damaged file.
    pub fn take(&mut self, doc: &mut [u8], at: usize, width: usize) -> Option<()> {
        let unit = match *doc.get(at..)?.get(..width)? {
            [low, high] => u16::from_le_bytes([low, high]),
            ref one => one[0].into(),
        };
        let stack = &mut self.stack;
        match unit {
            0x13 => {
                if let Some(top) = stack.last_mut() {
                    top.nested.get_or_insert(top.units.len());
                }
                stack.push(OpenField {
                    in_result: false,
                    all_wide: true,
                    slots: Vec::new(),
                    units: Vec::new(),
                    nested: None,
                });
                self.codes += 1;
            }
            0x14 => {
                if let Some(top) = stack.last_mut().filter(|top| !top.in_result) {
                    top.in_result = true;
                    self.codes -= 1;
                }
            }
            0x15 => {
                if let Some(field) = stack.pop()
                    && !field.in_result
                {
                    self.codes -= 1;
                    if self.codes == 0 && field.slots.len() >= 2 {
                        self.show(doc, &field)?;
                    }
                }
            }
            _ => {
                // The fields around the innermost one show what stands in it.
                if self.codes == 1
                    && let Some(top) = stack.last_mut()
                    && !top.in_result
                {
                    if top.slots.len() >= 65_536 {
                        top.in_result = true;
                        self.codes = 0;
                    } else {
                        top.all_wide &= width == 2;
                        top.slots.push((at, width as u8));
                        top.units.push(unit);
                    }
                }
            }
        }
        Some(())
    }

    /// Shows the text in the code of a field. `None` if nobody knows how often a byte is used.
    fn show(&mut self, doc: &mut [u8], field: &OpenField) -> Option<()> {
        use crate::office::fields::{button_text, format_visible_field};
        let text = field.nested;
        let text = text.and_then(|nested| button_text(&field.units, nested));
        let instr = String::from_utf16_lossy(&field.units);
        let (slots, rendered) = match text {
            // The blank before the text.
            Some(text) => (&field.slots[text - 1..text], Some(String::new())),
            None => (
                &field.slots[..],
                format_visible_field(&instr, field.all_wide),
            ),
        };
        let Some(rendered) = rendered else {
            return Some(());
        };
        let out_units: Vec<u16> = rendered.encode_utf16().collect();
        let Some(sep_idx) = slots.len().checked_sub(out_units.len() + 1) else {
            return Some(());
        };
        if self.uses.is_none() {
            self.uses = Some((self.count)()?);
        }
        let shared = self.uses.as_deref().unwrap_or_default();
        let twice = |&(s, w): &(usize, u8)| shared[s..s + w as usize].contains(&2);
        if !shared.is_empty() && slots.iter().any(twice) {
            return Some(());
        }
        let text_slots = &slots[sep_idx + 1..];
        let mut pairs = text_slots.iter().zip(&out_units);
        if !pairs.all(|(&(_, w), &u)| w == 2 || u <= 0xff) {
            return Some(());
        }
        let blanks = slots[..sep_idx].iter().map(|slot| (slot, &0x20));
        let mark = std::iter::once((&slots[sep_idx], &0x14));
        for (&(s, w), &u) in blanks.chain(mark).chain(text_slots.iter().zip(&out_units)) {
            let w = usize::from(w);
            doc[s..s + w].copy_from_slice(&u16::to_le_bytes(u)[..w]);
        }
        self.modified = true;
        Some(())
    }
}

fn shared_bytes(plc: &[u8], count: usize, text_len: usize, len: usize) -> Option<Vec<u8>> {
    if count < 2 {
        return Some(Vec::new());
    }
    let place = |piece: &Piece| {
        let end = piece.at.checked_add(piece.len.checked_mul(piece.width)?)?;
        Some(piece.at..end)
    };
    let places: Option<Vec<_>> = pieces(plc, count, text_len)?.iter().map(place).collect();
    uses(places?, len)
}

/// How often some places of a stream use each of its bytes, up to 2 times, or nothing if they use none
/// twice. `None` if one lies outside.
pub(super) fn uses(mut places: Vec<Range<usize>>, len: usize) -> Option<Vec<u8>> {
    if places.iter().any(|place| place.end > len) {
        return None;
    }
    places.sort_unstable_by_key(|place| place.start);
    // Counting takes a byte for each byte of the stream. Most files use none twice.
    if places.windows(2).all(|two| two[0].end <= two[1].start) {
        return Some(Vec::new());
    }
    let mut uses = vec![0u8; len];
    for b in places.into_iter().flatten() {
        uses[b] = (uses[b] + 1).min(2);
    }
    Some(uses)
}

#[cfg(test)]
mod tests {
    use super::letters;

    #[test]
    fn letters_end_before_the_first_control_character_wherever_it_stands() {
        for (size, letter) in [(1, &b"\x80"[..]), (2, b"\x07\x01")] {
            for count in 0..80 {
                for place in 0..=count {
                    let mut text = letter.repeat(count);
                    // At the last place there is none.
                    if let Some(unit) = text.chunks_exact_mut(size).nth(place) {
                        unit.fill(0);
                        unit[0] = 31;
                    }
                    assert_eq!(letters(&text, size, count), place);
                    assert_eq!(letters(&text, size, count / 2), place.min(count / 2));
                }
            }
        }
    }
}
