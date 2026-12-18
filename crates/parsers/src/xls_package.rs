//! Excel's built-in default also applies to Standard-encrypted OOXML
//! workbooks ([MS-OFFCRYPTO] 2.4.1, note 26). No other password is tried.
use aes::{
    Aes128,
    cipher::{BlockCipherDecrypt, KeyInit},
};
use doctwill_core::{Error, Limits, Result};
use sha1::{Digest, Sha1};
use std::io::{Cursor, Read, Seek, SeekFrom};

#[cfg(test)]
mod tests;

fn decrypt(cipher: &Aes128, data: &mut [u8]) {
    for block in data.as_chunks_mut::<16>().0 {
        cipher.decrypt_block(block.into());
    }
}

/// Standard encryption fixes the work at 50,000 rounds (§2.3.4.7).
/// Reject Agile and external providers before reading any variable fields.
fn verified(info: &mut (impl Read + Seek)) -> Option<Aes128> {
    let mut head = [0u8; 44];
    info.read_exact(&mut head).ok()?;
    let field = |i: usize| u32::from_le_bytes(head.as_chunks::<4>().0[i]);
    let size = field(2);
    if !matches!(head, [2..=4, 0, 2, 0, ..])
        || field(1) & 0x3c != 0x24
        || field(3) != field(1)
        || field(4) != 0
        || field(5) != 0x660e // AES-128
        || field(6) != 0x8004 // SHA-1
        || field(7) != 128
        || field(8) != 0x18
        || size < 34
        || !size.is_multiple_of(2)
        || info.seek(SeekFrom::End(0)).ok()? != 12 + u64::from(size) + 72
    {
        return None;
    }
    info.seek(SeekFrom::End(-74)).ok()?;
    // Two-byte CSP name terminator, then the 72-byte AES verifier
    // (salt size, salt, verifier, SHA-1 size and two encrypted blocks).
    let mut proof = [0; 74];
    info.read_exact(&mut proof).ok()?;
    if proof[..6] != [0, 0, 16, 0, 0, 0] || proof[38..42] != [20, 0, 0, 0] {
        return None;
    }
    let units = super::xls_filepass::DEFAULT.map(|b| [b, 0]);
    let mut h = Sha1::new()
        .chain_update(&proof[6..22])
        .chain_update(units.as_flattened())
        .finalize();
    for i in 0u32..50_000 {
        h = Sha1::new()
            .chain_update(i.to_le_bytes())
            .chain_update(h)
            .finalize();
    }
    let final_hash = Sha1::new().chain_update(h).chain_update([0; 4]).finalize();
    // AES-128 takes only the first 16 bytes of X1.
    let mut pad = [0x36; 64];
    for (byte, hash) in pad.iter_mut().zip(final_hash) {
        *byte ^= hash;
    }
    let cipher = Aes128::new_from_slice(&Sha1::digest(pad)[..16]).ok()?;
    decrypt(&cipher, &mut proof[22..38]);
    decrypt(&cipher, &mut proof[42..]);
    (Sha1::digest(&proof[22..38])[..] == proof[42..62]).then_some(cipher)
}

/// Verify before opening the package stream, then decrypt in place. The
/// 64-bit size excludes both the header and the last block's padding.
pub(super) fn open(data: &[u8], limits: Limits) -> Result<Option<Vec<u8>>> {
    if data.len() > limits.max_input_bytes {
        return Err(Error::Limit("max_input_bytes", limits.max_input_bytes));
    }
    let Ok(mut file) = cfb::CompoundFile::open(Cursor::new(data)) else {
        return Ok(None);
    };
    let Some(cipher) = file
        .open_stream("EncryptionInfo")
        .ok()
        .and_then(|mut info| verified(&mut info))
    else {
        return Ok(None);
    };
    let Ok(mut stream) = file.open_stream("EncryptedPackage") else {
        return Ok(None);
    };
    let mut length = [0; 8];
    if stream.read_exact(&mut length).is_err() {
        return Ok(None);
    }
    let n = u64::from_le_bytes(length);
    let Some(size) = n.checked_next_multiple_of(16) else {
        return Ok(None);
    };
    if n == 0 || size > data.len() as u64 || stream.len() != size + 8 {
        return Ok(None);
    }
    if size > limits.max_archive_bytes as u64 {
        return Err(Error::Limit("max_archive_bytes", limits.max_archive_bytes));
    }
    let mut package = vec![0; size as usize];
    if stream.read_exact(&mut package).is_err() {
        return Ok(None);
    }
    decrypt(&cipher, &mut package);
    package.truncate(n as usize);
    Ok(Some(package))
}
