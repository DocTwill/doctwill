//! List definitions and list format overrides, [MS-DOC] §§2.4.6.3–4.
//! The paragraph selects an LFO. Different LFOs can continue the same
//! sequence (lsid), with different formatting and explicit restart points.
use super::records::{long, part, properties, take, word};
use crate::office::numbering;
use std::collections::HashMap;

const LEVELS: usize = 9;
const BULLET: u8 = 0x17;
const NONE: u8 = 0xff;

/// [MS-OSHARED] §2.2.1.3 MSONFC. Do not substitute digits for an unknown
/// format: that would put a different clause number in the document.
pub(super) fn format(code: u8) -> Option<&'static str> {
    Some(match code {
        0 | 0x28 => "decimal",
        1 => "upperRoman",
        2 => "lowerRoman",
        3 => "upperLetter",
        4 => "lowerLetter",
        5 => "ordinal",
        0x0a => "ideographDigital",
        0x0b => "japaneseCounting",
        0x0e => "decimalFullWidth",
        0x12 => "decimalEnclosedCircle",
        0x16 => "decimalZero",
        0x1c => "decimalEnclosedCircleChinese",
        0x1e => "ideographTraditional",
        0x1f => "ideographZodiac",
        0x21 => "taiwaneseCounting",
        0x22 => "ideographLegalTraditional",
        0x23 => "taiwaneseCountingThousand",
        0x24 => "taiwaneseDigital",
        0x25 => "chineseCounting",
        0x26 => "chineseLegalSimplified",
        0x27 => "chineseCountingThousand",
        _ => return None,
    })
}

#[derive(Clone, Copy)]
struct Level<'a> {
    fixed: &'a [u8],
    chpx: &'a [u8],
    text: &'a [u8],
}

impl<'a> Level<'a> {
    fn read(input: &mut &'a [u8]) -> Option<Self> {
        // LVLF stores the lengths in the opposite order to the property lists.
        let fixed = take(input, 28)?;
        take(input, fixed[25] as usize)?;
        let chpx = take(input, fixed[24] as usize)?;
        let units = word(take(input, 2)?, 0)?;
        let text = take(input, 2 * usize::from(units))?;
        Some(Self { fixed, chpx, text })
    }

    fn code(self) -> u8 {
        self.fixed[4]
    }

    fn restart(self, depth: usize) -> usize {
        if self.fixed[5] & 8 == 0 {
            depth
        } else {
            self.fixed[26] as usize
        }
    }

    fn label(self, depth: usize, counts: &[Option<Counter>; LEVELS]) -> Option<String> {
        if properties(self.chpx)?.hidden() || self.code() == NONE || self.text.is_empty() {
            return Some(String::new());
        }
        // Bound the work per entry to the address space of rgbxchNums,
        // even when a broken template is reused in a long list.
        if self.text.len() > 2 * usize::from(u8::MAX) {
            return None;
        }
        if self.code() == BULLET {
            return Some("- ".into());
        }
        // rgbxchNums contains one-based offsets in UTF-16 units. A literal
        // percent, a surrogate pair or a digit in the template stays literal.
        let mut label = String::new();
        let mut rest = self.text;
        for (i, &offset) in self.fixed[6..15]
            .iter()
            .take_while(|&&v| v != 0)
            .enumerate()
        {
            if i > depth {
                return None;
            }
            let at = (usize::from(offset) - 1) * 2;
            let prefix = at.checked_sub(self.text.len() - rest.len())?;
            literal(&mut label, take(&mut rest, prefix)?)?;
            let place = usize::from(word(take(&mut rest, 2)?, 0)?);
            if place > depth {
                return None;
            }
            let counter = counts[place]?;
            let mut code = counter.code;
            if matches!(code, BULLET | NONE) {
                continue;
            }
            // Legal numbering preserves a leading zero on inherited numbers.
            if self.fixed[5] & 4 != 0 && place < depth && code != 0x16 {
                code = 0;
            }
            label.push_str(&numbering::written(counter.value?, format(code)?)?);
        }
        literal(&mut label, rest)?;
        match self.fixed[15] {
            0 | 1 if !label.ends_with(char::is_whitespace) => label.push(' '),
            0..=2 => {}
            _ => return None,
        }
        Some(label)
    }
}

fn literal(out: &mut String, raw: &[u8]) -> Option<()> {
    let units = raw
        .as_chunks::<2>()
        .0
        .iter()
        .map(|w| u16::from_le_bytes([w[0], w[1]]));
    for ch in char::decode_utf16(units) {
        let ch = ch.ok()?;
        if ch.is_control() || matches!(ch, numbering::OPEN | numbering::CLOSE) {
            return None;
        }
        out.push(ch);
    }
    Some(())
}

#[derive(Clone, Copy)]
struct Counter {
    value: Option<u32>,
    code: u8,
}

#[derive(Default)]
struct Definition<'a> {
    levels: Vec<Level<'a>>,
    counts: [Option<Counter>; LEVELS],
    story: usize,
}

#[derive(Default)]
struct Override<'a> {
    level: Option<Level<'a>>,
    start: Option<u32>,
    begun: Option<usize>,
}

struct List<'a> {
    id: u32,
    changes: [Override<'a>; LEVELS],
}

pub(super) struct Lists<'a> {
    definitions: HashMap<u32, Definition<'a>>,
    lists: Vec<List<'a>>,
}

impl<'a> Lists<'a> {
    pub(super) fn from_table(doc: &[u8], table: &'a [u8]) -> Option<Self> {
        let headers = part(doc, table, 0x2e2)?;
        // FibRgFcLcb97.lcbPlfLst should cover only cLst and the LSTFs, but some files of
        // Word 97 count the levels behind them as well. Without lists there is no table.
        let size = word(headers, 0).map_or(0, |count| 2 + 28 * usize::from(count));
        let headers = headers.get(..size)?;
        let start = (long(doc, 0x2e2)? as usize).checked_add(size)?;
        let overrides = part(doc, table, 0x2ea)?;
        let offset = long(doc, 0x2ea)? as usize;
        let end = if offset >= start { offset } else { table.len() };
        Self::read(headers, table.get(start..end)?, overrides)
    }

    fn read(headers: &[u8], mut levels: &'a [u8], mut data: &'a [u8]) -> Option<Self> {
        let headers = headers.get(2..).unwrap_or_default().as_chunks::<28>().0;
        if headers.len() > i16::MAX as usize {
            return None;
        }
        let mut definitions = HashMap::new();
        for header in headers {
            // An LSTF ends in flags after nine two-byte style ids, then grfhic.
            let id = long(header, 0)?;
            let mut def = Definition::default();
            let size = if header[26] & 1 == 0 { LEVELS } else { 1 };
            for _ in 0..size {
                def.levels.push(Level::read(&mut levels)?);
            }
            if id == u32::MAX || definitions.insert(id, def).is_some() {
                return None;
            }
        }

        // PlfLfo has parallel arrays, not a succession of (LFO, LFOData)
        // pairs. Only 1..=0x7fe can be addressed by sprmPIlfo.
        let n = long(take(&mut data, 4)?, 0)? as usize;
        let lfos = take(&mut data, n.checked_mul(16)?)?;
        let mut lists = Vec::new();
        for lfo in lfos.as_chunks::<16>().0.iter().take(0x7fe) {
            let id = long(lfo, 0)?;
            let mut changes: [Override<'_>; LEVELS] = Default::default();
            take(&mut data, 4)?; // LFOData.cp
            for _ in 0..lfo[12] {
                let record = take(&mut data, 8)?;
                let flags = record[4];
                let change = changes.get_mut((flags & 15) as usize)?;
                if change.level.is_some() || change.start.is_some() {
                    return None;
                }
                if flags & 0x20 != 0 {
                    change.level = Some(Level::read(&mut data)?);
                }
                if flags & 0x10 != 0 {
                    // With both flags the start in LFOLVL is undefined.
                    change.start = Some(long(change.level.map_or(record, |l| l.fixed), 0)?);
                }
            }
            lists.push(List { id, changes });
        }
        Some(Self { definitions, lists })
    }

    /// One pass in story order. The first visit to an override restarts
    /// that level once. A later parent restarts its children at the LVL
    /// value, subject to fNoRestart and ilvlRestartLim.
    pub(super) fn next(&mut self, story: usize, ilfo: u16, depth: usize) -> Option<String> {
        let list = self.lists.get_mut(usize::from(ilfo.checked_sub(1)?))?;
        let def = self.definitions.get_mut(&list.id)?;
        if def.story != story {
            def.counts.fill(None);
            def.story = story;
        }
        let level = |i: usize| list.changes[i].level.or_else(|| def.levels.get(i).copied());
        let this = level(depth)?;
        for i in depth + 1..LEVELS {
            if level(i).is_some_and(|l| l.restart(i) > depth) {
                def.counts[i] = None;
            }
        }
        // As for DOCX, a jump down the outline starts the missing
        // parents. The next actual item at such a level advances it.
        for (i, parent) in def.counts[..depth].iter_mut().enumerate() {
            if parent.is_none()
                && let Some(l) = level(i)
            {
                let n = list.changes[i].start.or_else(|| long(l.fixed, 0));
                *parent = Some(Counter {
                    value: n.filter(|&v| v <= 0x7fff),
                    code: l.code(),
                });
            }
        }
        let change = &mut list.changes[depth];
        let value = if change.begun != Some(story) && change.start.is_some() {
            change.start.filter(|&n| n <= 0x7fff)
        } else if let Some(previous) =
            def.counts[depth].filter(|c| !matches!(c.code, BULLET | NONE))
        {
            previous.value.and_then(|n| n.checked_add(1))
        } else {
            long(this.fixed, 0).filter(|&n| n <= 0x7fff)
        };
        change.begun = Some(story);
        def.counts[depth] = Some(Counter {
            value,
            code: this.code(),
        });
        this.label(depth, &def.counts)
    }
}
