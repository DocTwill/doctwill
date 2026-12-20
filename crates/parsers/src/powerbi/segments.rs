//! MS-XLDM §§2.3.1, 2.7.3. The IDFMETA framing is the observed
//! Desktop CP/CS/SS form. Never infer the bit width from the IDF length.
use super::{storage::Map, *};
pub(super) fn bad() -> Error {
    invalid("unsupported or malformed stored column")
}
pub(super) fn take<'a>(src: &mut &'a [u8], len: usize) -> Result<&'a [u8]> {
    let (part, tail) = src.split_at_checked(len).ok_or_else(bad)?;
    *src = tail;
    Ok(part)
}
pub(super) fn word(bytes: &[u8], offset: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(
        bytes
            .get(offset..offset + 4)
            .ok_or_else(bad)?
            .try_into()
            .map_err(invalid)?,
    ))
}
pub(super) fn size(bytes: &[u8], offset: usize) -> Result<usize> {
    let raw = bytes.get(offset..offset + 8).ok_or_else(bad)?;
    usize::try_from(u64::from_le_bytes(raw.try_into().map_err(invalid)?)).map_err(|_| bad())
}

fn vector<'a>(data: &mut &'a [u8]) -> Result<&'a [u8]> {
    let n = size(take(data, 8)?, 0)?;
    take(data, n.checked_mul(8).ok_or_else(bad)?)
}

/// For each validated run give the ID and count. A packed entry refers to
/// a consecutive portion of the same segment's 64-bit subsegment.
pub(super) fn visit(
    mut data: &[u8],
    mut meta: &[u8],
    map: Map,
    mut emit: impl FnMut(u32, usize) -> Result<()>,
) -> Result<()> {
    if map.segments == 0
        || map.rows == 0
        || map.per_segment == 0
        || map.rows.div_ceil(map.per_segment) != map.segments
        || (map.segments > 1
            && (!map.per_segment.is_power_of_two()
                || !(16384..=16777216).contains(&map.per_segment)))
        || take(&mut meta, 6)? != b"<1:CP\0"
        || size(take(&mut meta, 8)?, 0)? != map.segments
        || map.segments > meta.len() / 160
    {
        return Err(bad());
    }
    let mut remaining = map.rows;
    let mut positions = Vec::new();
    let total = data.len();
    for _ in 0..map.segments {
        doctwill_core::cancel::check()?;
        let cs = take(&mut meta, 160)?;
        let rows = remaining.min(map.per_segment);
        if &cs[..6] != b"<1:CS\0"
            || size(cs, 6)? != rows
            || word(cs, 22)? != 703066
            || &cs[59..65] != b"<1:SS\0"
            || size(cs, 93)? != rows
            || &cs[118..125] != b"SS:1>\0\x01"
            || &cs[125..131] != b"<1:CS\0"
            || &cs[148..] != b"CS:1>\0CS:1>\0"
        {
            return Err(bad());
        }
        remaining -= rows;
        let width = word(cs, 26)?.checked_sub(703030).ok_or_else(bad)? as usize;
        if !matches!(width, 1..=10 | 12 | 16 | 21 | 32) {
            return Err(bad());
        }
        let low = word(cs, 55)?;
        let min = word(cs, 73)?;
        let max = word(cs, 77)?;
        if min > max || low < 2 || (low != min && low != 2) {
            return Err(bad());
        }
        let primary_at = total - data.len();
        let runs = vector(&mut data)?;
        let secondary_at = total - data.len();
        let packed = vector(&mut data)?;
        positions.push((primary_at, runs.len() / 8, secondary_at, packed.len() / 8));
        let per_word = 64 / width;
        let mask = (1u64 << width) - 1;
        let n = size(cs, 131)?;
        if n > rows
            || (n / per_word + 1 != packed.len() / 8 && n.div_ceil(per_word) != packed.len() / 8)
            || size(cs, 38)? != runs.len() / 4
        {
            return Err(bad());
        }
        let mut seen = 0;
        let mut cursor = 0;
        let mut rle = 0;
        let mut slices = 0;
        // Only the declared runs are data. After their end marker the
        // allocated capacity can contain bytes from an older refresh.
        let used = size(cs, 102)?.checked_add(size(cs, 110)?).ok_or_else(bad)?;
        if used >= runs.len() / 8 || runs[used * 8..used * 8 + 8] != [0; 8] {
            return Err(bad());
        }
        let valid = |id: u32| (min..=max).contains(&id) || (low == 2 && id == 2);
        for pair in runs.as_chunks::<8>().0.iter().take(used) {
            let id = word(pair, 0)? as i32;
            let len = word(pair, 4)? as usize;
            if len == 0 || len > rows - seen {
                return Err(bad());
            }
            seen += len;
            if id >= 0 {
                if !valid(id as u32) {
                    return Err(bad());
                }
                emit(id as u32, len)?;
                rle += 1;
            } else {
                if id.unsigned_abs() as usize != cursor + 1 || len > n - cursor {
                    return Err(bad());
                }
                slices += 1;
                for i in cursor..cursor + len {
                    let at = i / per_word * 8;
                    let value = u64::from_le_bytes(packed[at..at + 8].try_into().map_err(invalid)?);
                    let id = low
                        .checked_add(((value >> ((i % per_word) * width)) & mask) as u32)
                        .ok_or_else(bad)?;
                    if !valid(id) {
                        return Err(bad());
                    }
                    emit(id, 1)?;
                }
                cursor += len;
            }
        }
        if cursor != n
            || seen != rows
            || rle != size(cs, 102)?
            || slices != size(cs, 110)?
            || (rle + slices + 1) * 2 != size(cs, 46)?
        {
            return Err(bad());
        }
    }
    if remaining != 0 || !data.is_empty() || take(&mut meta, 6)? != b"CP:1>\0" {
        return Err(bad());
    }
    if !meta.is_empty() {
        if take(&mut meta, 8)? != b"<1:SDOs\0" {
            return Err(bad());
        }
        for (base, runs, next, packed) in positions {
            for (at, n) in [(base, runs), (next, packed)] {
                if take(&mut meta, 9)? != b"<1:CSDOs\0"
                    || size(take(&mut meta, 8)?, 0)? != at
                    || size(take(&mut meta, 8)?, 0)? != n
                {
                    return Err(bad());
                }
            }
            if take(&mut meta, 18)? != b"CSDOs:1>\0CSDOs:1>\0" {
                return Err(bad());
            }
        }
        if meta != b"SDOs:1>\0" {
            return Err(bad());
        }
    }
    Ok(())
}
