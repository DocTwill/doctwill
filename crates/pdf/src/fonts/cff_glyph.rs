// Added by DocTwill to pdf_oxide 0.3.78.
//! Whether a glyph of a CFF program draws anything (Technical Notes 5176 and
//! 5177), without a look at the other glyphs.
use super::cff_encoding::dict_entries;

/// Steps through the program of a glyph that has drawn nothing yet. A letter
/// begins after a few hints.
pub(super) const STEPS: usize = 4096;

/// What a glyph draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Draws {
    Nothing,
    /// Only short lines, as for a dot, if any.
    Little,
    Ink,
}

/// An INDEX, whose entries are only read when they are asked for.
struct Index<'a> {
    places: &'a [u8],
    size: usize,
    count: usize,
    /// The entries, from the byte before the first one.
    data: &'a [u8],
}

impl<'a> Index<'a> {
    fn new(cff: &'a [u8], at: usize) -> Option<Self> {
        let data = cff.get(at..)?;
        let count = usize::from(u16::from_be_bytes([*data.first()?, *data.get(1)?]));
        let size = match count {
            0 => 1,
            _ => usize::from(*data.get(2)?),
        };
        let end = 3 + (count + 1) * size;
        let (places, data) = match count {
            0 => (&data[2..2], &data[1..]),
            _ => (data.get(3..end)?, data.get(end - 1..)?),
        };
        (1..=4).contains(&size).then_some(Self {
            places,
            size,
            count,
            data,
        })
    }

    fn place(&self, entry: usize) -> Option<usize> {
        let at = entry * self.size;
        let bytes = self.places.get(at..at + self.size)?;
        Some(
            bytes
                .iter()
                .fold(0, |all, byte| all << 8 | usize::from(*byte)),
        )
    }

    fn get(&self, entry: usize) -> Option<&'a [u8]> {
        self.data.get(self.place(entry)?..self.place(entry + 1)?)
    }

    /// Where the next part of the program begins.
    fn end(&self, cff: &[u8]) -> Option<usize> {
        let last = match self.count {
            0 => 1,
            count => self.place(count)?,
        };
        (cff.len() - self.data.len()).checked_add(last)
    }

    /// The subroutine that a glyph calls by a number (Technical Note 5177, 4.7).
    fn subroutine(&self, number: i32) -> Option<&'a [u8]> {
        let first = match self.count {
            0..=1239 => 107,
            1240..=33899 => 1131,
            _ => 32768,
        };
        self.get(usize::try_from(number.checked_add(first)?).ok()?)
    }
}

/// Where a CFF program has its glyphs and the subroutines that they call.
#[derive(Debug)]
pub(super) struct CffPlaces {
    glyphs: usize,
    global: usize,
    /// The subroutines that only the glyphs of one of its fonts call.
    local: Vec<Option<usize>>,
    /// What tells the font of a glyph, in a program with several.
    select: Option<usize>,
    /// The part of its height that one unit of an outline has.
    pub unit: f32,
}

impl CffPlaces {
    /// No answer for a program with a part that goes on beyond its end. Viewers do
    /// not open one.
    pub fn new(cff: &[u8]) -> Option<Self> {
        let names = Index::new(cff, usize::from(*cff.get(2)?))?;
        let top_dicts = Index::new(cff, names.end(cff)?)?;
        let strings = Index::new(cff, top_dicts.end(cff)?)?;
        let find = |entries: &[(u16, Vec<i32>)], wanted: u16| {
            let entry = entries.iter().find(|(operator, _)| *operator == wanted);
            entry.map(|(_, numbers)| numbers.clone())
        };
        let at = |offset: i32| usize::try_from(offset).ok();
        let top = dict_entries(top_dicts.get(0)?)?;
        let first = |wanted| at(*find(&top, wanted)?.first()?);
        let whole = |index: usize| {
            let end = Index::new(cff, index)?.end(cff)?;
            (end <= cff.len()).then_some(index)
        };
        // The Private DICT tells its subroutines, counted from itself.
        let local = |entries: &[(u16, Vec<i32>)]| {
            let (size, start) = match find(entries, 18).as_deref() {
                Some(&[size, start]) if size != 0 => (at(size)?, at(start)?),
                _ => return Some(None),
            };
            let private = cff.get(start..start.checked_add(size)?)?;
            let private = dict_entries(&private[..size.min(1 << 12)]).unwrap_or_default();
            match find(&private, 19).as_deref() {
                Some(&[subroutines, ..]) if subroutines != 0 => {
                    whole(start.checked_add(at(subroutines)?)?).map(Some)
                }
                _ => Some(None),
            }
        };
        let (mut parts, mut select) = (vec![local(&top)?], None);
        if let Some(fonts) = first(0x0c24) {
            let fonts = Index::new(cff, whole(fonts)?)?;
            let of = |font| local(&dict_entries(fonts.get(font)?)?);
            parts = (0..fonts.count.min(256)).map(of).collect::<Option<_>>()?;
            select = Some(first(0x0c25)?);
        }
        let matrix = ttf_parser::cff::Table::parse(cff).map(|table| table.matrix());
        Some(Self {
            glyphs: whole(first(17)?)?,
            global: whole(strings.end(cff)?)?,
            local: parts,
            select,
            unit: matrix.map_or(0.001, |matrix| matrix.sy.abs()),
        })
    }

    /// The subroutines that only some glyphs call, for one of them.
    fn local<'a>(&self, cff: &'a [u8], glyph: u16) -> Option<Index<'a>> {
        let font = match self.select {
            None => 0,
            Some(select) => {
                let (format, select) = cff.get(select..)?.split_first()?;
                match format {
                    0 => *select.get(usize::from(glyph))?,
                    3 => {
                        let (count, ranges) = select.split_first_chunk()?;
                        let count = usize::from(u16::from_be_bytes(*count));
                        let (ranges, _) = ranges.get(..3 * count)?.as_chunks::<3>();
                        let begins = |[a, b, _]: &[u8; 3]| u16::from_be_bytes([*a, *b]);
                        let after = ranges.partition_point(|range| begins(range) <= glyph);
                        ranges.get(after.checked_sub(1)?)?[2]
                    }
                    _ => return None,
                }
            }
        };
        Index::new(cff, (*self.local.get(usize::from(font))?)?)
    }

    /// What a glyph draws, where a line or curve with a number of `least` units
    /// is ink. No answer for a glyph that is not there or that calls what is not
    /// there.
    pub fn draws(&self, cff: &[u8], glyph: u16, least: i32) -> Option<Draws> {
        let glyphs = Index::new(cff, self.glyphs)?;
        let mut open = vec![(glyphs.get(usize::from(glyph))?, 0)];
        let (mut local, mut global) = (None, None);
        // The number before an operator, the largest one, and how many.
        let (mut last, mut largest, mut count) = (0, 0, 0);
        let (mut stems, mut found) = (0, Draws::Nothing);
        for _ in 0..STEPS {
            let Some((program, at)) = open.last_mut() else {
                return Some(found);
            };
            let Some(&byte) = program.get(*at) else {
                open.pop();
                continue;
            };
            *at += 1;
            let next = |i: usize| program.get(*at + i).copied();
            if byte == 28 || byte >= 32 {
                let first = i32::from(byte);
                let whole = || Some(i32::from(i16::from_be_bytes([next(0)?, next(1)?])));
                let (value, size) = match byte {
                    28 => (whole()?, 2),
                    0..=246 => (first - 139, 0),
                    247..=250 => ((first - 247) * 256 + i32::from(next(0)?) + 108, 1),
                    251..=254 => ((251 - first) * 256 - i32::from(next(0)?) - 108, 1),
                    255 => (whole()?, 4),
                };
                *at += size;
                (last, largest, count) = (value, largest.max(value.abs()), count + 1);
                continue;
            }
            let draws = match byte {
                5..=8 | 24..=27 | 30 | 31 => true,
                12 => {
                    let flex = matches!(next(0)?, 34..=37);
                    *at += 1;
                    flex
                }
                10 | 29 => {
                    let list = match byte {
                        10 => local.get_or_insert_with(|| self.local(cff, glyph)),
                        _ => global.get_or_insert_with(|| Index::new(cff, self.global)),
                    };
                    let called = list.as_ref()?.subroutine(last)?;
                    count = usize::saturating_sub(count, 1);
                    open.push((called, 0));
                    continue;
                }
                11 => {
                    open.pop();
                    continue;
                }
                // With four numbers it is made of two other glyphs.
                14 => return Some(if count >= 4 { Draws::Ink } else { found }),
                1 | 3 | 18 | 19 | 20 | 23 => {
                    stems += count / 2;
                    if byte == 19 || byte == 20 {
                        *at += usize::div_ceil(stems, 8);
                    }
                    false
                }
                _ => false,
            };
            if draws && largest >= least {
                return Some(Draws::Ink);
            }
            if draws {
                found = Draws::Little;
            }
            (largest, count) = (0, 0);
        }
        Some(found)
    }
}
