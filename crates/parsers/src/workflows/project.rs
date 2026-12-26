//! MS-OVBA 2.3.4.2 (dir), 2.3.4.3 (module streams) and 2.4.1 (compression).
//! Bound expansion *while* decoding. Reading the entire project first and checking
//! the size afterwards would let many directory entries expand the same bytes.
use super::{
    MAX_PART,
    container::{self, Container},
    forms,
};
use std::{
    collections::{HashMap, HashSet},
    io::Read,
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

/// The tag and the data of the next record of the directory. Not every size there counts bytes.
fn record<'a>(data: &mut &'a [u8], page: Option<u16>) -> Option<(usize, &'a [u8])> {
    let tag = word(data)?;
    let size = u32::from_le_bytes(data.split_off(..4)?.try_into().ok()?) as usize;
    let rest = *data;
    // Where the text ends whose size stands at this place.
    let past = |at: usize| {
        let start = at.checked_add(4)?;
        let size = u32::from_le_bytes(rest.get(at..start)?.try_into().ok()?);
        start.checked_add(size as usize)
    };
    // All tags are below 0x100, so a record ends where the second byte of a tag is zero. No name holds one.
    let ends = |at: &usize| match rest.get(*at..) {
        Some([]) => true,
        Some([tag, 0, ..]) => *tag != 0,
        _ => false,
    };
    let length = match tag {
        // PROJECTVERSION stores a minor version after the four-byte major version.
        0x09 => size.checked_add(2)?,
        // The whole size of a reference has to be ignored (MS-OVBA 2.3.4.2.2). Excel counts the
        // characters of the paths in it, and one of Chinese or Japanese has two bytes.
        0x0d | 0x0e | 0x2f | 0x30 => {
            let (text, more) = match tag {
                0x0e => (past(0).and_then(past), 6),
                0x30 => (past(0), 26),
                _ => (past(0), 6),
            };
            let end = text.and_then(|end| end.checked_add(more));
            end.filter(ends).unwrap_or(size)
        }
        // Some programs count the characters of a name in the same way.
        0x04 | 0x05 | 0x06 | 0x0c | 0x16 | 0x19 | 0x1a | 0x1c | 0x33 if !ends(&size) => {
            let zero = rest.iter().position(|byte| *byte == 0);
            let counts = |end: &usize| {
                let text = decode(page.unwrap_or(0), &rest[..*end]);
                text.encode_utf16().count() == size
            };
            let end = zero.and_then(|at| at.checked_sub(1));
            end.filter(counts).unwrap_or(size)
        }
        _ => size,
    };
    Some((tag, data.split_off(..length)?))
}

/// Excel for Mac has code pages of its own. Those of East Asia hold the letters of the ones of Windows
/// in the same places.
fn windows(page: u16) -> u16 {
    match page {
        10001 => 932,
        10002 => 950,
        10003 => 949,
        10008 => 936,
        page => page,
    }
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
    file: &mut Container,
    prefix: &str,
    name: &str,
    offset: usize,
    packed: &mut usize,
    left: usize,
) -> Option<Vec<u8>> {
    if name.contains(['/', '\\', '\0']) || name.is_empty() {
        return None;
    }
    let mut bytes = vec![];
    file.open_stream(format!("{prefix}VBA/{name}"))
        .ok()?
        .take(*packed as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    *packed = packed.checked_sub(bytes.len())?;
    expand(bytes.get(offset..)?, left)
}

pub(super) fn decode(page: u16, bytes: &[u8]) -> String {
    if let Some(encoding) = codepage::to_encoding_no_replacement(page) {
        return encoding.decode_without_bom_handling(bytes).0.into_owned();
    }
    if let Some((text, _)) = crate::mac_pages::decode(page, bytes) {
        return text;
    }
    // Code page zero means the writer's system default, and a few others have no table here. Only
    // invariant ASCII is safe.
    let safe = |byte: &u8| match byte.is_ascii() {
        true => *byte as char,
        false => char::REPLACEMENT_CHARACTER,
    };
    bytes.iter().map(safe).collect()
}

/// So many different words tell their code page. With half of them, one project of thirty would get
/// letters of another one.
const WORDS: usize = 16;

/// Code page zero is the one of the computer that wrote the project. Its words say which it was, by
/// the rule for text files that do not name one either.
fn guessed(codes: &[(usize, Vec<u8>)]) -> Option<u16> {
    let part = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_' || !byte.is_ascii();
    let lines = codes
        .iter()
        .flat_map(|(_, code)| code.split(|byte| *byte == b'\n'));
    let (mut words, mut sample) = (HashSet::new(), vec![]);
    for line in lines.filter(|line| !line.is_ascii()) {
        sample.extend_from_slice(line);
        sample.push(b'\n');
        if words.len() < WORDS {
            let all = line.split(|byte| !part(*byte));
            words.extend(
                all.filter(|word| !word.is_ascii())
                    .map(<[u8]>::to_ascii_lowercase),
            );
        }
    }
    if words.len() >= WORDS {
        return codepage::from_encoding(crate::route::guess_encoding(&sample));
    }
    // Even a short prompt can name a password. Require an actual non-ASCII
    // credential word in a lossless reading, never just a plausible language.
    if words.is_empty() {
        return None;
    }
    let pages = [
        65001, 932, 936, 949, 950, 874, 1250, 1251, 1252, 1253, 1254, 1255, 1256, 1257, 1258,
    ];
    pages.into_iter().find(|&page| {
        let Some(encoding) = codepage::to_encoding_no_replacement(page) else {
            return false;
        };
        let candidate = encoding.decode_without_bom_handling_and_without_replacement(&sample);
        candidate.is_some_and(|text| super::values::foreign(&text))
    })
}

pub(super) fn read(bytes: Vec<u8>) -> Option<Project> {
    read_in(&bytes, "")
}

/// Whether a legacy BIFF8 `.xls` CFB container holds an embedded VBA project storage.
pub(super) fn has_xls_vba(bytes: &[u8]) -> bool {
    container::open(bytes).is_some_and(|file| file.is_storage("_VBA_PROJECT_CUR"))
}

/// Read the VBA project embedded inside a legacy `.xls` CFB file (`_VBA_PROJECT_CUR/`).
pub(super) fn read_xls(bytes: &[u8]) -> Option<Project> {
    read_in(bytes, "_VBA_PROJECT_CUR/")
}

fn read_in(bytes: &[u8], prefix: &str) -> Option<Project> {
    let mut file = container::open(bytes)?;
    // A stream holds the compiled form of its code too, which can be longer than the code. All streams
    // together are not longer than the file, unless the directory names one of them again and again.
    let mut packed = bytes.len();
    let mut left = MAX_PART * 2; // The directory and the code of all modules.
    let directory = stream(&mut file, prefix, "dir", 0, &mut packed, left)?;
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
    let mut unsure = Vec::new();
    let mut seen = HashSet::new();
    let (mut name, mut part, mut offset, mut standard) = (None, None, None, None);
    while !data.is_empty() {
        let (tag, field) = record(&mut data, page)?;
        match tag {
            3 => page = Some(windows(u16::from_le_bytes(field.try_into().ok()?))),
            0x0f => count = Some(u16::from_le_bytes(field.try_into().ok()?) as usize),
            0x19 => name = Some(decode(page?, field)),
            0x47 => name = Some(wide(field)?),
            0x32 => part = Some(wide(field)?),
            0x1a => part = Some(decode(page?, field)),
            0x31 => offset = Some(u32::from_le_bytes(field.try_into().ok()?) as usize),
            0x21 | 0x22 => standard = Some(tag == 0x21),
            0x2b => {
                let name = name.take()?;
                if !super::lex::identifier(&name) || !seen.insert(name.to_lowercase()) {
                    return None;
                }
                let (part, offset) = (part.take()?, offset.take()?);
                let raw = stream(&mut file, prefix, &part, offset, &mut packed, left)?;
                let code = decode(page?, &raw);
                if code.trim().is_empty() || code.contains('\0') {
                    return None;
                }
                left = left.checked_sub(code.len())?;
                if page == Some(0) && !raw.is_ascii() {
                    unsure.push((modules.len(), raw));
                }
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
    if let Some(found) = guessed(&unsure) {
        page = Some(found);
        for (at, raw) in unsure {
            modules[at].code = decode(found, &raw);
        }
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
    let access = match found {
        true => access(&decode(page?, &text)),
        // Without this stream nothing says that the code may be shown, nor that it may not.
        false => Access::default(),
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
        assert_eq!(decode(0, b"'\x81"), "'�");
        assert_eq!(decode(u16::MAX, b"Sub A\x8e"), "Sub A�");
        // Apple's Thai page uses 0x8E for the right double quotation mark.
        assert_eq!(decode(10021, b"Sub A\x8e"), "Sub A”");
        assert_eq!(decode(10021, b"\xe4\xb7\xc2"), "ไทย");
        assert_eq!(decode(10029, b"Sub A\x8e"), "Sub Aé");
        assert_eq!(decode(932, &[0x93, 0xfa, 0x96, 0x7b]), "日本");
    }
    /// The tags of a directory and the length of what stands behind them.
    fn tags(mut data: &[u8], page: u16) -> Option<Vec<(usize, usize)>> {
        let mut found = vec![];
        while !data.is_empty() {
            let (tag, field) = record(&mut data, Some(page))?;
            found.push((tag, field.len()));
        }
        Some(found)
    }
    #[test]
    fn a_name_whose_size_counts_characters_ends_before_the_next_tag() {
        // The name of the first module of a Chinese workbook, with three characters in five bytes.
        let name = [0xc4, 0xa3, 0xbf, 0xe9, 0x31];
        for size in [3, 5] {
            let mut data = vec![0x19, 0, size, 0, 0, 0];
            data.extend(name);
            data.extend([0x47, 0, 6, 0, 0, 0, 0x21, 0x6a, 0x57, 0x57, 0x31, 0]);
            data.extend([0x1a, 0, size, 0, 0, 0]);
            data.extend(name);
            data.extend([0x2b, 0, 0, 0, 0, 0]);
            let all = [(0x19, 5), (0x47, 6), (0x1a, 5), (0x2b, 0)];
            assert_eq!(tags(&data, 936).unwrap(), all, "{size}");
        }
        // Four characters do not fit, and nothing says what the size counts.
        let mut data = vec![0x19, 0, 4, 0, 0, 0];
        data.extend(name);
        data.extend([0x2b, 0, 0, 0, 0, 0]);
        assert!(tags(&data, 936).is_none());
        assert!(tags(&data[..11], 936).is_none());
    }
    #[test]
    fn the_whole_size_of_a_reference_does_not_count() {
        let path = [0x2a, 0x5c, 0x47, 0xa4, 0xa4, 0xa4, 0xe5];
        let text = |size: u32| [&size.to_le_bytes()[..], &path[..]].concat();
        for (tag, texts, more) in [(0x0d, 1, 6), (0x2f, 1, 6), (0x0e, 2, 6), (0x30, 1, 26)] {
            let whole = (4 + path.len()) * texts + more;
            // The two characters of the path have four bytes. The last number of 0x30 is one.
            for size in [whole, whole - 2 * texts, whole - 4, 0] {
                let mut data = vec![tag, 0];
                data.extend((size as u32).to_le_bytes());
                (0..texts).for_each(|_| data.extend(text(7)));
                data.extend(vec![0; more - 4]);
                data.extend([1, 0, 0, 0, 0x10, 0, 0, 0, 0, 0]);
                let read = tags(&data, 950).unwrap();
                assert_eq!(read, [(tag as usize, whole), (0x10, 0)], "{tag} {size}");
            }
        }
        // Without sound sizes inside, the whole one is all there is.
        let read = tags(&[0x0d, 0, 4, 0, 0, 0, 9, 9, 9, 9, 0x10, 0, 0, 0, 0, 0], 950);
        assert_eq!(read.unwrap(), [(0x0d, 4), (0x10, 0)]);
    }
    /// Chunks of 4,096 bytes as they are, with blanks behind the last ones.
    fn packed(data: &[u8]) -> Vec<u8> {
        let mut all = vec![1];
        for chunk in data.chunks(4096) {
            all.extend(0x3fff_u16.to_le_bytes());
            all.extend(chunk);
            all.extend(vec![b' '; 4096 - chunk.len()]);
        }
        all
    }
    /// A project whose modules all name one stream, with so many bytes in front of the code.
    fn compiled(before: usize, modules: usize, code: &str) -> Vec<u8> {
        let mut dir = vec![];
        let mut add = |tag: u16, data: &[u8]| {
            dir.extend(tag.to_le_bytes());
            dir.extend((data.len() as u32).to_le_bytes());
            dir.extend(data);
        };
        add(3, &1252_u16.to_le_bytes());
        add(15, &(modules as u16).to_le_bytes());
        for i in 0..modules {
            add(0x19, format!("Module{i}").as_bytes());
            add(0x1a, b"Code");
            add(0x31, &(before as u32).to_le_bytes());
            add(0x21, &[]);
            add(0x2b, &[]);
        }
        add(0x10, &[]);
        let mut file = cfb::CompoundFile::create(std::io::Cursor::new(vec![])).unwrap();
        file.create_storage("VBA").unwrap();
        let stream = [vec![0; before], packed(code.as_bytes())].concat();
        for (name, data) in [("VBA/dir", packed(&dir)), ("VBA/Code", stream)] {
            std::io::Write::write_all(&mut file.create_stream(name).unwrap(), &data).unwrap();
        }
        file.into_inner().into_inner()
    }
    #[test]
    fn the_compiled_form_of_the_code_does_not_count_as_code() {
        let found = |bytes| read(bytes).map(|project| project.modules.len());
        let code = "Sub A()\r\nEnd Sub\r\n";
        assert_eq!(found(compiled(MAX_PART * 2 + 1, 1, code)), Some(1));
        // The code itself does, and no directory makes the reader go through a stream again and again.
        let long = code.repeat(MAX_PART / code.len());
        assert_eq!(found(compiled(0, 1, &long)), Some(1));
        assert_eq!(found(compiled(0, 3, &long)), None);
        assert_eq!(found(compiled(MAX_PART, 3, code)), None);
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
