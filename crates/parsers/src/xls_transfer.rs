//! Recovery of transferred workbooks after the ordinary reader failed.
//! The input still supplies the document's length and digest. The usual
//! workbook reader handles visibility, cell limits and formula extraction.
use crate::{
    route::confirmed_book,
    xls_records::{long, record, word},
};
use bytes::Bytes;
use doctwill_core::{Error, Format, Limits, Result};
use memchr::memchr_iter;

pub(super) const CFB: &[u8] = b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1";
const ZIP: &[u8] = b"PK\x03\x04";

pub(super) struct Repair {
    pub format: Format,
    pub copy: Bytes,
    pub notice: &'static str,
    pub incomplete: bool,
}

/// Attempt a transfer repair only for the workbook format requested.
pub(super) fn workbook(input: &[u8], format: Format, limits: Limits) -> Result<Option<Repair>> {
    if !matches!(
        format,
        Format::Xls | Format::Xlsx | Format::Xlsm | Format::Ods
    ) {
        return Ok(None);
    }
    Ok(repair(input, limits)?.filter(|repair| {
        repair.format == format
            || matches!(repair.format, Format::Xlsx | Format::Xlsm)
                && matches!(format, Format::Xlsx | Format::Xlsm)
    }))
}

#[cold]
pub(super) fn repair(input: &[u8], limits: Limits) -> Result<Option<Repair>> {
    let legacy = input.starts_with(CFB);
    if !(legacy || input.starts_with(ZIP)) {
        return Ok(None);
    }
    if input.len() > limits.max_input_bytes {
        return Err(Error::Limit("max_input_bytes", limits.max_input_bytes));
    }
    let maximum = limits.max_archive_bytes;
    let limit = || Error::Limit("max_archive_bytes", maximum);
    if let Some(size) = paired(input)
        && confirmed_book(input).is_none()
    {
        if size > maximum {
            return Err(limit());
        }
        let mut copy = Vec::with_capacity(size);
        let mut start = 0;
        for lf in memchr_iter(b'\n', input) {
            copy.extend_from_slice(&input[start..lf - 1]);
            start = lf;
        }
        copy.extend_from_slice(&input[start..]);
        if let Some(format) = confirmed_book(&copy) {
            return Ok(Some(Repair {
                format,
                copy: copy.into(),
                incomplete: false,
                notice: "Repaired workbook transfer by undoing inserted carriage returns before line feeds.",
            }));
        }
    }
    if legacy && let Some(stream) = complete(input) {
        if stream.len() > maximum {
            return Err(limit());
        }
        if let Some(copy) = crate::xls_flat::settle(stream) {
            if copy.len() > maximum {
                return Err(limit());
            }
            return Ok(Some(Repair {
                format: Format::Xls,
                copy: copy.into(),
                incomplete: true,
                notice: "Recovered the complete worksheet records before a missing XLS container directory. Other streams may be missing.",
            }));
        }
    }
    Ok(None)
}

/// The transfer inserted exactly one CR per LF, even after an existing CR.
/// Any unpaired LF rules that out.
fn paired(input: &[u8]) -> Option<usize> {
    let mut size = input.len();
    for lf in memchr_iter(b'\n', input) {
        if lf == 0 || input[lf - 1] != b'\r' {
            return None;
        }
        size -= 1;
    }
    (size < input.len()).then_some(size)
}

/// A workbook stream sometimes starts in the very first sector. Accept
/// only complete BIFF5/8 globals and exactly the consecutive worksheet
/// streams named there. Never search arbitrary bytes for a record.
fn complete(input: &[u8]) -> Option<&[u8]> {
    const BOF: u16 = 0x0809;
    const EOF: u16 = 0x000a;
    const BOUNDSHEET: u16 = 0x0085;
    const FILEPASS: u16 = 0x002f;
    let sector = match (word(input, 26)?, word(input, 30)?) {
        (3, 9) => 512usize,
        (4, 12) => 4096,
        _ => return None,
    };
    let directory = usize::try_from(long(input, 48)?).ok()?;
    if word(input, 28)? != 0xfffe
        || word(input, 32)? != 6
        || directory >= 0xffff_fffa
        || directory.checked_add(2)?.checked_mul(sector)? <= input.len()
    {
        return None;
    }
    let first_fat = usize::try_from(long(input, 76)?).ok()?;
    let end = directory
        .min(first_fat)
        .checked_add(1)?
        .checked_mul(sector)?;
    let stream = input.get(sector..end.min(input.len()))?;
    let read = |at: &mut usize| {
        let size = usize::from(word(stream, *at + 2)?);
        let (tag, data) = record(stream, at)?;
        (tag != FILEPASS && tag != 0 && size <= 8224 && data.len() == size).then_some((tag, data))
    };
    let mut at = 0;
    let (BOF, globals) = read(&mut at)? else {
        return None;
    };
    let version = word(globals, 0)?;
    if !matches!(version, 0x0500 | 0x0600) || word(globals, 2)? != 0x0005 {
        return None;
    }
    let mut offsets = Vec::new();
    loop {
        match read(&mut at)? {
            (EOF, []) => break,
            (BOUNDSHEET, data) => {
                let count = usize::from(*data.get(6)?);
                if count == 0 || count > 31 || data[4] > 2 || data[5] != 0 || offsets.len() >= 65535
                {
                    return None;
                }
                let name = if version == 0x0600 {
                    8 + count * (1 + usize::from(*data.get(7)? & 1))
                } else {
                    7 + count
                };
                if name != data.len() {
                    return None;
                }
                offsets.push(long(data, 0)? as usize);
            }
            (EOF | BOF, _) => return None,
            _ => {}
        }
    }
    if offsets.is_empty() {
        return None;
    }
    offsets.sort_unstable();
    for offset in offsets {
        if at != offset {
            return None;
        }
        let (BOF, sheet) = read(&mut at)? else {
            return None;
        };
        if word(sheet, 0)? != version || word(sheet, 2)? != 0x0010 {
            return None;
        }
        loop {
            match read(&mut at)? {
                (EOF, []) => break,
                (EOF | BOF | BOUNDSHEET, _) => return None,
                _ => {}
            }
        }
    }
    stream.get(..at)
}
