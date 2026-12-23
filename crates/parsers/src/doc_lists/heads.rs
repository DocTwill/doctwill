//! How the headings of a Word 97 file look. The shared reader says how letters look by themselves,
//! and not what their style adds.
use super::records::{each, pages, part, properties, record, styles, take, word};
use crate::looks::Run;
use std::{collections::HashMap, iter::successors};

/// So many styles are followed, each based on the next.
const CHAIN: usize = 20;
/// The colours with a number ([MS-DOC] §2.9.119), from 2 on. Number 1 is black.
const COLORS: [[u8; 3]; 15] = [
    [0, 0, 255],
    [0, 255, 255],
    [0, 255, 0],
    [255, 0, 255],
    [255, 0, 0],
    [255, 255, 0],
    [255, 255, 255],
    [0, 0, 128],
    [0, 128, 128],
    [0, 128, 0],
    [128, 0, 128],
    [128, 0, 0],
    [128, 128, 0],
    [128, 128, 128],
    [192, 192, 192],
];

/// The look of the styles for each level of headings, where it is not that of the usual text. Of
/// several for one level, that of most paragraphs. A size is 0 if it is that of the usual text, whose
/// runs state none.
pub(super) fn looks(doc: &[u8], table: &[u8]) -> Option<HashMap<u8, Run>> {
    let sheet = part(doc, table, 0xa2)?;
    let known = styles(sheet, true, properties)?;
    let mut uses = vec![0usize; known.len()];
    let index = part(doc, table, 0x102)?;
    for page in pages(doc, index).take(doc.len() / 512).flatten() {
        for run in 0..usize::from(page[511]) {
            let style = record(page, run, true).and_then(|record| word(record, 0));
            if let Some(uses) = style.and_then(|style| uses.get_mut(usize::from(style))) {
                *uses += 1;
            }
        }
    }
    let mut most = HashMap::<u8, usize>::new();
    for (id, style) in known.iter().enumerate().filter(|&(id, _)| uses[id] > 0) {
        if let Some(level) = style.outline.filter(|level| *level < 9) {
            // The tree has six levels.
            let known = most.entry(level.min(5) + 1).or_insert(id);
            if uses[*known] < uses[id] {
                *known = id;
            }
        }
    }
    if most.is_empty() {
        return Some(HashMap::new());
    }
    let sheet = Sheet::read(sheet)?;
    let usual = sheet.look(0).size;
    let look = |id| {
        let mut look = sheet.look(id);
        if look.size == usual {
            look.size = 0;
        }
        look
    };
    let looks = most.into_iter().map(|(level, id)| (level, look(id)));
    let looks = looks.filter(|(_, look)| *look != Run::default());
    Some(looks.collect())
}

/// The styles of a file as it holds them ([MS-DOC] §2.4.6.5), and where the name begins in each.
struct Sheet<'a>(Vec<&'a [u8]>, usize);

impl<'a> Sheet<'a> {
    fn read(mut bytes: &'a [u8]) -> Option<Self> {
        let mut next = || {
            let size = word(take(&mut bytes, 2)?, 0)?;
            take(&mut bytes, size.into())
        };
        let header = next()?;
        let styles = (0..word(header, 0)?).map(|_| next());
        Some(Self(
            styles.collect::<Option<_>>()?,
            word(header, 2)?.into(),
        ))
    }

    /// The style that this one is based on.
    fn base(&self, id: usize) -> Option<usize> {
        let base = word(self.0.get(id)?, 2)? >> 4;
        (base != 0xfff).then_some(base.into())
    }

    /// What a style for paragraphs says about their letters. It stands behind its name and what it
    /// says about the paragraphs.
    fn letters(&self, id: usize) -> Option<&'a [u8]> {
        let style = self.0.get(id)?;
        let name = usize::from(word(style, self.1)?);
        let mut rest = style.get(self.1 + 4 + 2 * name..)?;
        let mut next = || {
            let size = usize::from(word(take(&mut rest, 2)?, 0)?);
            let own = rest.get(..size)?;
            rest = rest.get(size.next_multiple_of(2)..).unwrap_or_default();
            Some(own)
        };
        next()?;
        next().filter(|_| word(style, 2).is_some_and(|kind| kind & 15 == 1))
    }

    fn look(&self, id: usize) -> Run {
        let chain: Vec<_> = successors(Some(id), |id| self.base(*id))
            .take(CHAIN)
            .collect();
        let mut look = Run::default();
        for id in chain.into_iter().rev() {
            if let Some(letters) = self.letters(id) {
                add(&mut look, letters);
            }
        }
        look
    }
}

/// What a style adds to the look of the one below it.
fn add(look: &mut Run, letters: &[u8]) {
    let switch = |value, base: bool| match value {
        0 => false,
        0x80 => base,
        0x81 => !base,
        _ => true,
    };
    each(letters, |code, place| {
        let value = &letters[place];
        match code {
            0x0835 => look.bold = switch(value[0], look.bold),
            0x0836 => look.italic = switch(value[0], look.italic),
            0x083b => look.capitals = switch(value[0], look.capitals),
            0x2a3e => look.underlined = value[0] != 0,
            0x2a42 => look.color = COLORS.get(usize::from(value[0]).wrapping_sub(2)).copied(),
            0x4a43 => look.size = word(value, 0).unwrap_or_default().into(),
            0x6870 => {
                let color = [value[0], value[1], value[2]];
                look.color = Some(color).filter(|color| value[3] == 0 && *color != [0; 3]);
            }
            _ => {}
        }
    });
}
