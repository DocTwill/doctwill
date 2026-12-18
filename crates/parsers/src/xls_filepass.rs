//! Binary workbooks with protected structure but no password to open.
//! [MS-XLS] 2.4.191 and 2.4.206, implementation notes 100 and 104, specify
//! a single fixed password for this case. Never accept a caller's password.
use doctwill_pdf::encryption::rc4_crypt;
use md5::{Digest, Md5};
use sha1::Sha1;
use std::io::{Cursor, Write};

pub(super) const DEFAULT: &[u8; 15] = b"VelvetSweatshop";
const FILE_PASS: u16 = 0x002f;
const BLOCK: usize = 1024;
// [MS-OFFCRYPTO] 2.3.7.1–2. For the one fixed 15-byte string,
// CreateXorKey_Method1 gives B359 and CreatePasswordVerifier gives 9A0A.
const XOR_KEY: u16 = 0xb359;
const XOR_VERIFIER: u16 = 0x9a0a;

fn long(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

enum Key {
    Xor,
    Rc4([u8; 5]),
    CryptoApi { hash: [u8; 20], size: usize },
}

impl Key {
    /// [MS-OFFCRYPTO] 2.3.5.2 and 2.3.6.2. Each block starts a new
    /// cipher. Only CryptoAPI zero-extends its 40-bit key to 128 bits.
    fn apply(&self, block: u32, bytes: &[u8]) -> Option<Vec<u8>> {
        let number = block.to_le_bytes();
        match self {
            Self::Xor => None,
            Self::Rc4(hash) => {
                let key = Md5::new()
                    .chain_update(hash)
                    .chain_update(number)
                    .finalize();
                rc4_crypt(&key, bytes).ok()
            }
            Self::CryptoApi { hash, size } => {
                let mut key = Sha1::new()
                    .chain_update(hash)
                    .chain_update(number)
                    .finalize();
                let size = if *size == 5 {
                    key[5..16].fill(0);
                    16
                } else {
                    *size
                };
                rc4_crypt(&key[..size], bytes).ok()
            }
        }
    }

    /// [MS-XLS] 2.4.117. Authenticate the entire verifier before touching
    /// a workbook record. The verifier and its hash share one RC4 stream.
    fn verified(version: u8, info: &[u8]) -> Option<Self> {
        // BIFF5 FilePass contains just the XORObfuscation pair. BIFF8
        // prefixes it with the two-byte encryption type.
        let xor = match (version, info) {
            (5, pair) | (6, [0, 0, pair @ ..]) => Some(pair),
            _ => None,
        };
        if let Some(pair) = xor {
            let [lo, hi, first, second] = *pair else {
                return None;
            };
            return (u16::from_le_bytes([lo, hi]) == XOR_KEY
                && u16::from_le_bytes([first, second]) == XOR_VERIFIER)
                .then_some(Self::Xor);
        }
        let units = DEFAULT.map(|c| [c, 0]);
        let password = units.as_flattened();
        match info {
            [1, 0, 1, 0, 1, 0, data @ ..] if data.len() == 48 => {
                let (salt, encrypted) = data.split_at(16);
                let digest = Md5::digest(password);
                let mut hash = Md5::new();
                for _ in 0..16 {
                    hash.update(&digest[..5]);
                    hash.update(salt);
                }
                let key = Self::Rc4(hash.finalize()[..5].try_into().ok()?);
                let check = key.apply(0, encrypted)?;
                (Md5::digest(&check[..16])[..] == check[16..]).then_some(key)
            }
            [1, 0, 2..=4, 0, 2, 0, data @ ..] => {
                // [MS-OFFCRYPTO] 2.3.5.1. Only CryptoAPI RC4 with SHA-1.
                let flags = long(data, 0)?;
                let length = usize::try_from(long(data, 4)?).ok()?;
                let (header, check) = data.get(8..)?.split_at_checked(length)?;
                if flags & 0x34 != 4
                    || long(header, 0)? != flags
                    || long(header, 4)? != 0
                    || long(header, 8)? != 0x6801
                    || long(header, 12)? != 0x8004
                    || long(header, 20)? != 1
                    || length < 34
                    || !length.is_multiple_of(2)
                    || !header.ends_with(&[0, 0])
                    || check.len() != 60
                    || long(check, 0)? != 16
                    || long(check, 36)? != 20
                {
                    return None;
                }
                let size = match long(header, 16)? {
                    0 => 5,
                    n @ 40..=128 if n % 8 == 0 => (n / 8) as usize,
                    _ => return None,
                };
                let hash = Sha1::new()
                    .chain_update(&check[4..20])
                    .chain_update(password)
                    .finalize();
                let key = Self::CryptoApi {
                    hash: hash.into(),
                    size,
                };
                let encrypted = [&check[20..36], &check[40..]].concat();
                let check = key.apply(0, &encrypted)?;
                (Sha1::digest(&check[..16])[..] == check[16..]).then_some(key)
            }
            _ => None,
        }
    }

    /// [MS-XLS] 2.2.10. A clear header, record or field still takes up
    /// its place in the keystream. Only one block of that stream is live.
    fn records(&self, raw: &mut [u8], mut at: usize) -> Option<()> {
        let mut mask = Vec::new();
        let mut previous = None;
        while at < raw.len() {
            let rest = &raw[at..];
            if rest.len() < 4 || rest.starts_with(&[0; 4]) {
                return rest.iter().all(|&b| b == 0).then_some(());
            }
            let tag = u16::from_le_bytes([rest[0], rest[1]]);
            let size = u16::from_le_bytes([rest[2], rest[3]]) as usize;
            let start = at + 4;
            at = start + size;
            let body = raw.get_mut(start..at)?;
            let skip = match tag {
                FILE_PASS => return None,
                // BOF, UsrExcl, FileLock, InterfaceHdr, RRDInfo, RRDHead.
                0x0809 | 0x0194 | 0x0195 | 0x00e1 | 0x0196 | 0x0138 => continue,
                0x0085 => 4, // BoundSheet8.lbPlyPos
                _ => 0,
            };
            let mut body = body.get_mut(skip..)?;
            if matches!(self, Self::Xor) {
                // [MS-OFFCRYPTO] 2.3.7.2–3. Method 1 starts at the end
                // offset of this record, advancing past clear fields too.
                let key = XOR_KEY.to_le_bytes();
                for (i, byte) in body.iter_mut().enumerate() {
                    let j = (at + skip + i) % 16;
                    let pad = DEFAULT.get(j).copied().unwrap_or(0xbb);
                    let xor = (pad ^ key[j % 2]).rotate_right(1);
                    *byte = (*byte ^ xor).rotate_right(5);
                }
                continue;
            }
            while !body.is_empty() {
                let pos = at - body.len();
                let block = u32::try_from(pos / BLOCK).ok()?;
                if previous != Some(block) {
                    mask = self.apply(block, &[0; BLOCK])?;
                    previous = Some(block);
                }
                let pad = &mask[pos % BLOCK..];
                let (part, rest) = body.split_at_mut(pad.len().min(body.len()));
                for (byte, key) in part.iter_mut().zip(pad) {
                    *byte ^= key;
                }
                body = rest;
            }
        }
        Some(())
    }
}

/// A private, same-size input for the normal value and visibility readers.
/// Keep the original file, all other streams (including VBA), and every
/// sheet offset intact. Never write back to the source.
pub(super) fn open(bytes: &[u8], raw: &mut [u8], name: &str) -> Option<Vec<u8>> {
    // [MS-XLS] 2.1.7.20.3. FilePass follows BOF and optional WriteProtect
    // in the Globals substream. Never search arbitrary bytes for it.
    let mut at = 0;
    let (tag, bof) = super::biff::record(raw, &mut at).ok()?;
    if tag != 0x0809 || !matches!(bof, [0, 5 | 6, 5, 0, ..]) || raw.len() > bytes.len() {
        return None;
    }
    let mut pass = at;
    let mut entry = super::biff::record(raw, &mut at).ok()?;
    if matches!(entry, (0x0086, [])) {
        pass = at;
        entry = super::biff::record(raw, &mut at).ok()?;
    }
    if entry.0 != FILE_PASS {
        return None;
    }
    let key = Key::verified(bof[1], entry.1)?;
    key.records(raw, at)?;
    let mut copy = bytes.to_vec();
    {
        let mut file = cfb::CompoundFile::open(Cursor::new(copy.as_mut_slice())).ok()?;
        let mut stream = file.open_stream(name).ok()?;
        if stream.len() != raw.len() as u64 {
            return None;
        }
        // Only in the copy passed to readers that reject FilePass, give
        // its clear payload an unknown tag. The record stays the same size.
        stream.write_all(&raw[..pass]).ok()?;
        stream.write_all(&0xffffu16.to_le_bytes()).ok()?;
        stream.write_all(&raw[pass + 2..]).ok()?;
        stream.flush().ok()?;
    }
    Some(copy)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    const XOR: &[u8] = &[0, 0, 0x59, 0xb3, 0x0a, 0x9a];

    fn record(raw: &mut Vec<u8>, tag: u16, data: &[u8]) {
        raw.extend(tag.to_le_bytes());
        raw.extend((data.len() as u16).to_le_bytes());
        raw.extend(data);
    }

    #[test]
    fn headers_clear_fields_and_unrelated_streams_keep_their_bytes() {
        let mut raw = Vec::new();
        record(&mut raw, 0x0809, &[0, 6, 5, 0, 0, 0, 0, 0]);
        let pass = raw.len();
        record(&mut raw, FILE_PASS, XOR);
        for tag in [0x0194, 0x0195, 0x00e1, 0x0196, 0x0138, 0x0809] {
            record(&mut raw, tag, b"unaltered");
        }
        record(&mut raw, 0x0085, &[100, 4, 1, 0, 1, 2, 3, 4]);
        let before = raw.clone();
        let mut file = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
        file.create_stream("Workbook")
            .unwrap()
            .write_all(&raw)
            .unwrap();
        file.create_storage("VBA").unwrap();
        file.create_stream("VBA/data")
            .unwrap()
            .write_all(b"untouched")
            .unwrap();
        file.flush().unwrap();
        let input = file.into_inner().into_inner();
        let copy = open(&input, &mut raw, "Workbook").unwrap();
        assert_eq!(copy.len(), input.len());
        assert_eq!(raw[..raw.len() - 4], before[..before.len() - 4]);
        assert_ne!(raw, before);
        let mut result = cfb::CompoundFile::open(Cursor::new(copy)).unwrap();
        let mut data = Vec::new();
        result
            .open_stream("VBA/data")
            .unwrap()
            .read_to_end(&mut data)
            .unwrap();
        assert_eq!(data, b"untouched");
        data.clear();
        result
            .open_stream("Workbook")
            .unwrap()
            .read_to_end(&mut data)
            .unwrap();
        assert_eq!(data[..pass], raw[..pass]);
        assert_eq!(data[pass + 2..], raw[pass + 2..]);
    }

    #[test]
    fn require_the_complete_pair_and_unambiguous_records() {
        for i in 0..XOR.len() {
            let mut damaged = XOR.to_vec();
            damaged[i] ^= 1;
            assert!(Key::verified(6, &damaged).is_none());
            assert!(Key::verified(6, &XOR[..i]).is_none());
        }
        assert!(Key::verified(5, XOR).is_none());
        assert!(Key::verified(6, &XOR[2..]).is_none());
        let mut second = Vec::new();
        record(&mut second, FILE_PASS, XOR);
        assert!(Key::Xor.records(&mut second, 0).is_none());
        assert!(Key::Xor.records(&mut [0x85, 0, 2, 0, 1, 2], 0).is_none());
        assert!(Key::Xor.records(&mut [0x85, 0, 255, 255], 0).is_none());
    }
}
