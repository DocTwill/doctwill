//! [MS-DOC] 2.9.33 permits 101 runs on a ChpxFkp. The shared reader
//! ignores pages with 64 or more, including every revision and visibility
//! flag on those pages. Give it the same runs over two smaller pages.
//! Append the new pages and index to private streams. No character, file
//! offset of the text, or offset of a property block within its page moves.
use super::records::{long, part, properties};
use std::{
    collections::HashSet,
    io::{Cursor, Seek, SeekFrom, Write},
};

#[derive(Default)]
pub(super) struct Pages {
    first: usize,
    extra: Vec<u8>,
    index: Vec<u8>,
    table: &'static str,
    length: usize,
}

impl Pages {
    pub fn read(doc: &[u8], table: &[u8], name: &'static str) -> Option<Self> {
        let plc = part(doc, table, 0xfa)?;
        let count = plc.len().checked_sub(4)? / 8;
        if count > doc.len() / 512 || plc.len() != count * 8 + 4 {
            return None;
        }
        let first = doc.len().next_multiple_of(512);
        let mut pages = Self {
            first,
            table: name,
            length: table.len(),
            ..Self::default()
        };
        let mut numbers = Vec::new();
        let mut seen = HashSet::new();
        for i in 0..count {
            let slot = 4 * (count + 1 + i);
            let id = (long(plc, slot)? & 0x3fffff) as usize;
            let page = doc.get(id * 512..)?.get(..512)?;
            let n = page[511] as usize;
            pages.index.extend_from_slice(&plc[i * 4..i * 4 + 4]);
            // This repair is for visibility. Leave pages carrying only
            // typography alone so unrelated styling is unchanged.
            let excluded = |&offset: &u8| {
                let at = usize::from(offset) * 2;
                if at == 0 {
                    return false;
                }
                let len = usize::from(page[at]);
                page.get(at + 1..at + 1 + len)
                    .and_then(properties)
                    .is_some_and(|p| p.excluded())
            };
            if n < 64 || (n <= 101 && !page[4 * (n + 1)..4 * (n + 1) + n].iter().any(excluded)) {
                numbers.extend_from_slice(&plc[slot..slot + 4]);
                continue;
            }
            if n > 101 || !seen.insert(id) {
                return None;
            }
            let rgb = 4 * (n + 1);
            if page[rgb..rgb + n]
                .iter()
                .any(|&off| off != 0 && usize::from(off) * 2 < rgb + n)
            {
                return None;
            }
            let mid = n / 2;
            pages.index.extend_from_slice(&page[4 * mid..4 * mid + 4]);
            for range in [0..mid, mid..n] {
                let number = (pages.extra.len() + first) / 512;
                if number > 0x3fffff {
                    return None;
                }
                numbers.extend_from_slice(&(number as u32).to_le_bytes());
                let mut copy = *page.first_chunk::<512>()?;
                let size = 4 * (range.len() + 1);
                copy[..size].copy_from_slice(&page[4 * range.start..4 * (range.end + 1)]);
                copy[size..size + range.len()]
                    .copy_from_slice(&page[rgb + range.start..rgb + range.end]);
                copy[511] = range.len() as u8;
                pages.extra.extend_from_slice(&copy);
            }
        }
        if pages.extra.is_empty() {
            return None;
        }
        pages
            .index
            .extend_from_slice(&plc[4 * count..4 * count + 4]);
        pages.index.extend(numbers);
        Some(pages)
    }

    pub fn empty(&self) -> bool {
        self.extra.is_empty()
    }

    pub fn apply(self, bytes: &mut Vec<u8>) -> std::io::Result<()> {
        let mut file = cfb::CompoundFile::open(Cursor::new(bytes))?;
        let mut table = file.open_stream(self.table)?;
        if table.len() != self.length as u64 {
            return Err(std::io::Error::other("inconsistent Word table length"));
        }
        table.seek(SeekFrom::End(0))?;
        table.write_all(&self.index)?;
        table.flush()?;
        drop(table);
        let mut word = file.open_stream("/WordDocument")?;
        word.seek(SeekFrom::Start(0xfa))?;
        word.write_all(&(self.length as u32).to_le_bytes())?;
        word.write_all(&(self.index.len() as u32).to_le_bytes())?;
        word.set_len(self.first as u64)?;
        word.seek(SeekFrom::End(0))?;
        word.write_all(&self.extra)?;
        word.flush()
    }
}
