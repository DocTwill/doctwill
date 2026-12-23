//! The names in a compound file stand in trees, the shorter one first and then by their capital
//! letters (MS-CFB 2.6.4). Some programs that write macro projects sort them in another way, and
//! then no name is found. All of them are there, so a copy gets its trees in order.
use cfb::CompoundFile;
use std::{borrow::Cow, collections::HashSet, io::Cursor};

/// The number that stands for no entry.
const NONE: u32 = u32::MAX;
/// From here on, the number of a sector is a mark.
const MARKS: u32 = 0xffff_fffa;
/// Where an entry names the ones beside it, and the first one inside of it.
const LEFT: usize = 68;
const RIGHT: usize = 72;
const INSIDE: usize = 76;

pub(super) type Container<'a> = CompoundFile<Cursor<Cow<'a, [u8]>>>;

pub(super) fn open(bytes: &[u8]) -> Option<Container<'_>> {
    let open = |bytes| CompoundFile::open(Cursor::new(bytes)).ok();
    open(Cow::Borrowed(bytes)).or_else(|| open(Cow::Owned(sorted(bytes)?)))
}

fn word(bytes: &[u8], at: usize) -> Option<u32> {
    let word = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(word.try_into().ok()?))
}

/// Where the entries of the directory stand in the file.
fn entries(bytes: &[u8]) -> Option<Vec<usize>> {
    let size: usize = match bytes.get(30)? {
        9 => 512,
        12 => 4096,
        _ => return None,
    };
    let start = |sector: u32| {
        let after = (sector < MARKS)
            .then_some(sector as usize)?
            .checked_add(1)?;
        after.checked_mul(size)
    };
    // No chain of sectors is longer than the file.
    let most = bytes.len() / size;
    // The sectors of the table that says which sector follows which.
    let numbers = |at: usize, count: usize| (0..count).filter_map(move |i| word(bytes, at + 4 * i));
    let mut table: Vec<_> = numbers(76, 109).collect();
    let mut more = word(bytes, 68)?;
    for _ in 0..most {
        let Some(at) = start(more) else {
            break;
        };
        table.extend(numbers(at, size / 4 - 1));
        more = word(bytes, at.checked_add(size - 4)?)?;
    }
    let mut found = vec![];
    let mut sector = word(bytes, 48)?;
    for _ in 0..most {
        let Some(at) = start(sector) else {
            break;
        };
        found.extend((at..at.checked_add(size)?).step_by(128));
        let part = start(*table.get(sector as usize / (size / 4))?)?;
        sector = word(bytes, part.checked_add(4 * (sector as usize % (size / 4)))?)?;
    }
    Some(found)
}

/// A copy in which each entry of a storage stands to the right of the one before it.
fn sorted(bytes: &[u8]) -> Option<Vec<u8>> {
    let entries = entries(bytes)?;
    let place = |id: u32| entries.get(id as usize).copied();
    let mut copy = bytes.to_vec();
    let mut put = |at: usize, id: u32| {
        copy[at..at + 4].copy_from_slice(&id.to_le_bytes());
    };
    let mut seen = HashSet::from([0]);
    let mut storages = vec![place(0)?];
    while let Some(storage) = storages.pop() {
        let mut names = vec![];
        let mut open = vec![word(bytes, storage + INSIDE)?];
        while let Some(id) = open.pop() {
            if id == NONE {
                continue;
            }
            // Two others that name the same entry make no tree.
            if !seen.insert(id) {
                return None;
            }
            let at = place(id)?;
            let entry = bytes.get(at..at + 128)?;
            let length = (u16::from_le_bytes([entry[64], entry[65]]) as usize).clamp(2, 64) - 2;
            let units = entry[..length].as_chunks::<2>().0;
            let units = units.iter().copied().map(u16::from_le_bytes);
            let letters: Vec<_> = char::decode_utf16(units.clone())
                .filter_map(|c| c.ok()?.to_uppercase().next())
                .collect();
            names.push((units.count(), letters, id, at));
            open.extend([word(entry, LEFT)?, word(entry, RIGHT)?]);
            if entry[66] == 1 {
                storages.push(at);
            }
        }
        names.sort_unstable();
        let mut before = storage + INSIDE;
        for (_, _, id, at) in names {
            put(before, id);
            put(at + LEFT, NONE);
            before = at + RIGHT;
        }
        put(before, NONE);
    }
    Some(copy)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    /// A container of either version with streams in the storage `VBA`, and the names of these.
    fn made(version: cfb::Version, count: usize) -> (Vec<u8>, Vec<String>) {
        let mut file = CompoundFile::create_with_version(version, Cursor::new(vec![])).unwrap();
        file.create_storage("VBA").unwrap();
        let names = [
            "dir",
            "Module1",
            "Über",
            "über2",
            "_VBA_PROJECT",
            "ThisWorkbook",
        ];
        let more = (0..count).map(|i| format!("Sheet{i}"));
        let names: Vec<_> = names.map(str::to_owned).into_iter().chain(more).collect();
        for name in &names {
            let mut stream = file.create_stream(format!("VBA/{name}")).unwrap();
            stream.write_all(name.as_bytes()).unwrap();
        }
        (file.into_inner().into_inner(), names)
    }
    fn text(file: &mut Container, name: &str) -> String {
        let mut text = String::new();
        let mut stream = file.open_stream(format!("VBA/{name}")).unwrap();
        stream.read_to_string(&mut text).unwrap();
        text
    }
    /// Two entries change their places in the tree.
    fn swapped(bytes: &[u8], a: usize, b: usize) -> Vec<u8> {
        let mut copy = bytes.to_vec();
        for i in (0..LEFT).chain(INSIDE..128) {
            copy.swap(a + i, b + i);
        }
        copy
    }
    #[test]
    fn a_container_with_its_names_in_another_order_is_read() {
        for (version, count) in [
            (cfb::Version::V3, 1),
            (cfb::Version::V4, 1),
            (cfb::Version::V3, 900),
        ] {
            let (bytes, names) = made(version, count);
            let entries = entries(&bytes).unwrap();
            // Entry 0 is the root and entry 1 the storage.
            let bad = swapped(
                &swapped(&bytes, entries[2], entries[3]),
                entries[5],
                entries[7],
            );
            assert!(CompoundFile::open(Cursor::new(&bad[..])).is_err());
            let mut file = open(&bad).unwrap();
            for name in &names {
                assert_eq!(text(&mut file, name), *name);
            }
            let found = file.read_storage("VBA").unwrap().count();
            assert_eq!(found, names.len());
        }
    }
    #[test]
    fn a_container_without_a_tree_stays_closed() {
        let (bytes, _) = made(cfb::Version::V3, 1);
        let entries = entries(&bytes).unwrap();
        for id in [1, 2, 0x7fff_ffff] {
            let mut bad = swapped(&bytes, entries[2], entries[3]);
            for at in [LEFT, RIGHT] {
                bad[entries[4] + at..entries[4] + at + 4].copy_from_slice(&u32::to_le_bytes(id));
            }
            assert!(open(&bad).is_none(), "{id}");
        }
        // The chain of the directory, and that of the table, come back to themselves.
        for at in [48, 68] {
            for sector in [0, 1, 2, MARKS - 1] {
                let mut bad = swapped(&bytes, entries[2], entries[3]);
                bad[at..at + 4].copy_from_slice(&u32::to_le_bytes(sector));
                let _ = open(&bad);
            }
        }
        for end in (0..bytes.len()).step_by(61) {
            let _ = sorted(&bytes[..end]);
        }
        assert!(sorted(&[0; 4096]).is_none());
    }
}
