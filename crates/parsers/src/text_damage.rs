//! Damage in text files. Decode before handling NULs: ASCII in UTF-16
//! has a zero byte at every other position.
use doctwill_core::{Builder, Format};
use encoding_rs::{Encoding, UTF_16BE, UTF_16LE};
use memchr::{memchr, memchr_iter};

/// ASCII is common to UTF-8 and legacy text, so it provides no evidence.
/// Count Unicode scalars, not their widths, and each maximal malformed
/// subsequence once. At four valid multibyte sequences per malformed one,
/// at least four fifths of the non-ASCII signs already have one reading.
/// A single coincidental pair in a code page cannot decide the encoding.
pub(super) fn damaged_utf8(bytes: &[u8]) -> Option<usize> {
    let (mut valid, mut errors, mut bad) = (0usize, 0usize, 0usize);
    for piece in bytes.utf8_chunks() {
        valid += piece.valid().chars().filter(|c| !c.is_ascii()).count();
        if !piece.invalid().is_empty() {
            errors += 1;
            bad += piece.invalid().len();
        }
    }
    (errors != 0 && valid / 4 >= errors).then_some(bad)
}

/// A byte order mark is authoritative, but UTF-8 record separators in
/// the raw payload that disappear entirely on decoding are worth a warning.
/// Never silently override a mark, even if both readings are valid Unicode.
pub(super) fn mark(out: &mut Builder, bytes: &[u8], decoded: &str) {
    let Some((encoding, n)) = Encoding::for_bom(bytes) else {
        return;
    };
    if encoding != UTF_16LE && encoding != UTF_16BE {
        return;
    }
    let body = &bytes[n..];
    if !body.contains(&0)
        && body.iter().any(|b| matches!(b, b'\n' | b'\r' | b'\t'))
        && !decoded.contains(['\n', '\r', '\t'])
        && std::str::from_utf8(body).is_ok()
    {
        out.warn(format!(
            "The {} byte order mark conflicts with apparent UTF-8 line or field separators. Check the source encoding.",
            encoding.name()
        ));
    }
}

/// Like the signature check for a file without a name, count C0 controls
/// other than ordinary whitespace, page breaks and ISO-2022 escapes. A
/// legacy encoding can decode almost any bytes, including random data.
/// Only check a guess, never an explicit encoding or valid UTF-8.
pub(super) fn binary(bytes: &[u8], encoding: &Encoding) -> bool {
    if encoding == UTF_16LE || encoding == UTF_16BE {
        return false;
    }
    // A damaged sector alone does not make the surrounding text binary.
    // Require abnormal controls in every complete block, so that an
    // intact stretch anywhere in a long file preserves the partial read.
    // At least two are needed to distinguish damage from a stray control.
    if bytes.is_empty() {
        return false;
    }
    let block = bytes.len().min(256);
    let controls = |part: &[u8]| {
        let count = part
            .iter()
            .filter(|&&b| matches!(b, 1..=8 | 11 | 14..=26 | 28..=31 | 127))
            .count();
        count > 1 && count * 50 > part.len()
    };
    bytes.chunks_exact(block).all(controls) && controls(&bytes[bytes.len() - block..])
}

pub(super) fn gaps(out: &mut Builder, mut bytes: Vec<u8>) -> Vec<u8> {
    let Some(mut at) = memchr(0, &bytes) else {
        return bytes;
    };
    // XML and JSON have their own syntax errors. Never repair a structured
    // value by deleting its bad bytes or joining digits across the damage.
    if !matches!(
        out.doc.metadata.format,
        Format::Txt | Format::Md | Format::Html | Format::Csv | Format::Tsv
    ) {
        return bytes;
    }
    // Preserve isolated NULs in text exports and logs. A contiguous hole
    // must not glue together the words on either side or fill an index
    // with thousands of invisible characters.
    if !memchr_iter(0, &bytes[at..]).any(|i| bytes.get(at + i + 1) == Some(&0)) {
        return bytes;
    }
    if bytes.iter().all(|b| *b == 0) {
        out.warn("The file contains only NUL characters. No text could be read.".into());
        out.field("incomplete", true);
        return Vec::new();
    }
    let mut write = at;
    let mut holes = 0;
    while at < bytes.len() {
        let start = at;
        while at < bytes.len() && bytes[at] == 0 {
            at += 1;
        }
        if at - start > 1 {
            holes += 1;
            bytes[write] = b' ';
            write += 1;
        } else {
            bytes[write] = 0;
            write += 1;
        }
        let next = memchr(0, &bytes[at..]).map_or(bytes.len(), |i| i + at);
        bytes.copy_within(at..next, write);
        write += next - at;
        at = next;
    }
    bytes.truncate(write);
    out.field("incomplete", true);
    out.warn(format!(
        "Replaced {holes} run(s) of NUL characters with spaces. Text may be missing at these gaps."
    ));
    bytes
}
