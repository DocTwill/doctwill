//! MS-OVBA 2.3.4.2 (dir), 2.3.4.3 (module streams) and 2.4.1 (compression).
//! Bound expansion *while* decoding. Reading the entire project first and checking
//! the size afterwards would let many directory entries expand the same bytes.
use super::{MAX_PART, forms};
use cfb::CompoundFile;
use std::{
    collections::{HashMap, HashSet},
    io::{Cursor, Read},
};

pub(super) struct Project {
    pub modules: Vec<Module>,
    pub access: Access,
    pub forms: HashMap<String, forms::FormDesign>,
}

pub(super) struct Module {
    pub name: String,
    pub standard: bool,
    pub form: bool,
    pub code: String,
}

/// What the text stream PROJECT (MS-OVBA 2.3.1) says about who may see the code.
#[derive(Default)]
pub(super) struct Access {
    /// Excel asks for a password before it shows the code, or it does not say whether it does.
    pub locked: bool,
    /// Modules of the workbook and of its sheets, in lower case.
    pub documents: HashSet<String>,
}

/// The data behind the key of a field such as `CMG` (MS-OVBA 2.4.3.3).
fn decrypt(text: &str) -> Option<Vec<u8>> {
    let text = text.trim().trim_matches('"');
    let bytes: Option<Vec<u8>> = text
        .as_bytes()
        .chunks(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok())
        .collect();
    let bytes = bytes?;
    let [seed, version, key, rest @ ..] = &bytes[..] else {
        return None;
    };
    if seed ^ version != 2 {
        return None;
    }
    let (mut plain, mut one, mut two) = (seed ^ key, *key, *version);
    let mut open = rest.iter().map(|&byte| {
        let value = byte ^ two.wrapping_add(plain);
        (two, one, plain) = (one, byte, value);
        value
    });
    let skip = usize::from((seed & 6) / 2);
    let data: Vec<u8> = open.by_ref().skip(skip).collect();
    let length = u32::from_le_bytes(data.get(..4)?.try_into().ok()?) as usize;
    data.get(4..4 + length).map(<[u8]>::to_vec)
}

fn access(text: &str) -> Access {
    let mut access = Access::default();
    for line in text.lines() {
        if line.starts_with("[Host Extender Info]") {
            break;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match key.trim().to_ascii_uppercase().as_str() {
            "DOCUMENT" => {
                let name = value.split('/').next().unwrap_or(value);
                access.documents.insert(name.trim().to_lowercase());
            }
            // Any of the three kinds of protection. A value that cannot be read counts as one.
            "CMG" => {
                let state = decrypt(value);
                access.locked |= state.is_none_or(|state| state.iter().any(|byte| *byte != 0));
            }
            // A password, or the mark of a project that nobody is meant to see.
            "DPB" => access.locked |= decrypt(value).is_none_or(|data| data != [0]),
            "GC" => access.locked |= decrypt(value).is_none_or(|data| data != [0xff]),
            _ => (),
        }
    }
    access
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
    file: &mut CompoundFile<Cursor<&[u8]>>,
    prefix: &str,
    name: &str,
    offset: usize,
    left: &mut usize,
) -> Option<Vec<u8>> {
    if name.contains(['/', '\\', '\0']) || name.is_empty() {
        return None;
    }
    let mut bytes = vec![];
    file.open_stream(format!("{prefix}VBA/{name}"))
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

pub(super) fn read(bytes: Vec<u8>) -> Option<Project> {
    read_in(&bytes, "")
}

/// Whether a legacy BIFF8 `.xls` CFB container holds an embedded VBA project storage.
pub(super) fn has_xls_vba(bytes: &[u8]) -> bool {
    CompoundFile::open(Cursor::new(bytes))
        .ok()
        .is_some_and(|file| file.is_storage("_VBA_PROJECT_CUR"))
}

/// Read the VBA project embedded inside a legacy `.xls` CFB file (`_VBA_PROJECT_CUR/`).
pub(super) fn read_xls(bytes: &[u8]) -> Option<Project> {
    read_in(bytes, "_VBA_PROJECT_CUR/")
}

fn read_in(bytes: &[u8], prefix: &str) -> Option<Project> {
    let mut file = CompoundFile::open(Cursor::new(bytes)).ok()?;
    let mut left = MAX_PART * 2; // compressed streams, metadata and decoded source share this budget
    let directory = stream(&mut file, prefix, "dir", 0, &mut left)?;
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
                let raw = stream(&mut file, prefix, &part.take()?, offset.take()?, &mut left)?;
                let code = decode(page?, &raw)?;
                if code.trim().is_empty() || code.contains('\0') {
                    return None;
                }
                left = left.checked_sub(code.len())?;
                modules.push(Module {
                    form: file.is_storage(format!("{prefix}{name}")),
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
    let mut text = vec![];
    let found = file
        .open_stream(format!("{prefix}PROJECT"))
        .is_ok_and(|stream| {
            stream
                .take(left.min(MAX_PART) as u64)
                .read_to_end(&mut text)
                .is_ok()
        });
    let access = match decode(page?, &text).filter(|_| found) {
        Some(text) => access(&text),
        // Without this stream nothing says that the code may be shown, nor that it may not.
        None => Access::default(),
    };
    let mut form_designs = HashMap::new();
    if !access.locked {
        let cp = page?;
        let mut form_budget = left.min(MAX_PART);
        for module in &modules {
            if module.form {
                let design = forms::read(&mut file, prefix, &module.name, cp, &mut form_budget);
                if design.caption.is_some() || !design.controls.is_empty() {
                    form_designs.insert(module.name.to_lowercase(), design);
                }
            }
        }
    }
    Some(Project {
        modules,
        access,
        forms: form_designs,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_locked_project_is_known_by_its_protection() {
        // The examples of MS-OVBA 3.1.1, 3.1.2 and 3.1.3: no protection, no password, visible.
        let open = "ID=\"{917DED54-440B-4FD1-A5C1-74ACF261E600}\"\r\nDocument=Sheet1/&H00000000\r\nCMG=\"0705D8E3D8EDDBF1DBF1DBF1DBF1\"\r\nDPB=\"0E0CD1ECDFF4E7F5E7F5E7\"\r\nGC=\"1517CAF1D6F9D7F9D706\"\r\n";
        let read = access(open);
        assert!(!read.locked);
        assert!(read.documents.contains("sheet1"));
        assert!(access(&open.replace("DPB=\"0E0C", "DPB=\"0E0D")).locked);
        assert!(access("CMG=\"not hexadecimal\"").locked);
        assert!(!access("Module=Module1\r\n[Host Extender Info]\r\nDPB=1").locked);
    }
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
