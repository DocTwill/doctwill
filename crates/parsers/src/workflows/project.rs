//! MS-OVBA 2.3.4.2 (dir), 2.3.4.3 (module streams) and 2.4.1 (compression).
//! Bound expansion *while* decoding. Reading the entire project first and checking
//! the size afterwards would let many directory entries expand the same bytes.
use super::MAX_PART;
use cfb::CompoundFile;
use std::{
    collections::HashSet,
    io::{Cursor, Read},
};

pub(super) struct Module {
    pub name: String,
    pub standard: bool,
    pub form: bool,
    pub code: String,
}

fn word(input: &mut &[u8]) -> Option<usize> {
    Some(u16::from_le_bytes(input.split_off(..2)?.try_into().ok()?) as usize)
}

fn expand(mut input: &[u8], limit: usize) -> Option<Vec<u8>> {
    if input.split_off_first()? != &1 {
        return None;
    }
    let mut result = Vec::new();
    while !input.is_empty() {
        if input.first() == Some(&0) && input.get(1) == Some(&0) && input.iter().all(|c| *c == 0) {
            break;
        }
        let head = word(&mut input)?;
        if head & 0x7000 != 0x3000 {
            return None;
        }
        let mut chunk = input.split_off(..(head & 0xfff) + 1)?;
        let start = result.len();
        let end = (start + 4096).min(limit);
        if head & 0x8000 == 0 {
            if chunk.len() != 4096 || start + 4096 > end {
                return None;
            }
            result.extend_from_slice(chunk);
            continue;
        }
        while let Some(flags) = chunk.split_off_first() {
            for bit in 0..8 {
                if chunk.is_empty() {
                    break;
                }
                if result.len() == end {
                    return None;
                }
                if flags & (1 << bit) == 0 {
                    result.push(*chunk.split_off_first()?);
                } else {
                    let token = word(&mut chunk)?;
                    // Offset uses ceil(log2(bytes already produced in this chunk)), at least 4.
                    let used = result.len() - start;
                    let width = (used.checked_sub(1)?.checked_ilog2().unwrap_or(0) + 1).max(4);
                    let distance = (token >> (16 - width)) + 1;
                    let length = (token & (0xffff >> width)) + 3;
                    if distance > used || result.len() + length > end {
                        return None;
                    }
                    // Copy tokens can refer back to the beginning of their own output.
                    for _ in 0..length {
                        result.push(result[result.len() - distance]);
                    }
                }
            }
        }
    }
    Some(result)
}

fn stream(
    file: &mut CompoundFile<Cursor<Vec<u8>>>,
    name: &str,
    offset: usize,
    left: &mut usize,
) -> Option<Vec<u8>> {
    if name.contains(['/', '\\', '\0']) || name.is_empty() {
        return None;
    }
    let mut bytes = vec![];
    file.open_stream(format!("VBA/{name}"))
        .ok()?
        .take(*left as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    *left = left.checked_sub(bytes.len())?;
    expand(bytes.get(offset..)?, *left)
}

fn decode(page: u16, bytes: &[u8]) -> Option<String> {
    // Code page zero means the writer's system default. Only invariant ASCII is safe.
    if page == 0 {
        return Some(
            bytes
                .iter()
                .map(|&b| {
                    if b.is_ascii() {
                        b as char
                    } else {
                        char::REPLACEMENT_CHARACTER
                    }
                })
                .collect(),
        );
    }
    Some(
        codepage::to_encoding_no_replacement(page)?
            .decode_without_bom_handling(bytes)
            .0
            .into_owned(),
    )
}

pub(super) fn read(bytes: Vec<u8>) -> Option<Vec<Module>> {
    let mut file = CompoundFile::open(Cursor::new(bytes)).ok()?;
    let mut left = MAX_PART * 2; // compressed streams, metadata and decoded source share this budget
    let directory = stream(&mut file, "dir", 0, &mut left)?;
    left = left.checked_sub(directory.len())?;
    let mut data = directory.as_slice();
    let wide = |bytes: &[u8]| {
        let (pairs, remainder) = bytes.as_chunks::<2>();
        remainder.is_empty().then_some(())?;
        char::decode_utf16(pairs.iter().copied().map(u16::from_le_bytes))
            .collect::<Result<String, _>>()
            .ok()
    };
    let mut page = None;
    let mut count = None;
    let mut modules = Vec::new();
    let mut seen = HashSet::new();
    let (mut name, mut part, mut offset, mut standard) = (None, None, None, None);
    while !data.is_empty() {
        let tag = word(&mut data)?;
        let size = u32::from_le_bytes(data.split_off(..4)?.try_into().ok()?) as usize;
        // PROJECTVERSION stores a minor version after the four-byte major version.
        let field = data.split_off(..size.checked_add(usize::from(tag == 9) * 2)?)?;
        match tag {
            3 => page = Some(u16::from_le_bytes(field.try_into().ok()?)),
            0x0f => count = Some(u16::from_le_bytes(field.try_into().ok()?) as usize),
            0x19 => name = Some(decode(page?, field)?),
            0x47 => name = Some(wide(field)?),
            0x32 => part = Some(wide(field)?),
            0x1a => part = Some(decode(page?, field)?),
            0x31 => offset = Some(u32::from_le_bytes(field.try_into().ok()?) as usize),
            0x21 | 0x22 => standard = Some(tag == 0x21),
            0x2b => {
                let name = name.take()?;
                if !super::lex::identifier(&name) || !seen.insert(name.to_lowercase()) {
                    return None;
                }
                let raw = stream(&mut file, &part.take()?, offset.take()?, &mut left)?;
                let code = decode(page?, &raw)?;
                if code.trim().is_empty() || code.contains('\0') {
                    return None;
                }
                left = left.checked_sub(code.len())?;
                modules.push(Module {
                    form: file.is_storage(&name),
                    name,
                    standard: standard.take()?,
                    code,
                });
            }
            0x10 => break,
            _ => (), // Project properties, library references and Unicode mirrors of MBCS fields.
        }
    }
    if modules.len() != count? || modules.is_empty() {
        return None;
    }
    modules.sort_by(|a, b| a.name.cmp(&b.name));
    Some(modules)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unknown_system_codepage_preserves_only_ascii() {
        assert_eq!(decode(0, b"'\x81").unwrap(), "'�");
        assert_eq!(decode(932, &[0x93, 0xfa, 0x96, 0x7b]).unwrap(), "日本");
    }
    #[test]
    fn overlapping_backreferences_are_local_to_the_chunk_and_bounded() {
        let bytes = [1, 3, 0xb0, 2, b'x', 4, 0];
        assert_eq!(expand(&bytes, 8).unwrap(), b"xxxxxxxx");
        assert!(expand(&bytes, 7).is_none());
        assert!(expand(&[1, 2, 0xb0, 1, 0, 0], 10).is_none());
        assert!(expand(&[1, 0xff, 0x3f, 1], 4096).is_none());
    }
}
