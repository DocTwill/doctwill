//! MS-XLDM §§2.3.2, 2.7.4. Data IDs start at 3, with 2 reserved
//! for null. A genuine zero-length dictionary string is still a value.
use super::{
    segments::{bad, size, take, word},
    storage::Encoding,
    *,
};
use chrono::{NaiveDate, TimeDelta};

struct Tree {
    first: [u32; 16],
    values: [Vec<u8>; 16],
}
impl Tree {
    fn new(bytes: &[u8]) -> Result<Self> {
        let mut tree = Self {
            first: [0; 16],
            values: Default::default(),
        };
        for i in 0..256 {
            let len = (bytes[i / 2] >> (4 * (i % 2))) & 15;
            if len != 0 {
                tree.values[usize::from(len)].push(i as u8);
            }
        }
        let mut next = 0;
        for n in 1..=15 {
            next *= 2;
            tree.first[n] = next;
            next += tree.values[n].len() as u32;
            if next > 1 << n {
                return Err(bad());
            }
        }
        if next != 32768 {
            return Err(bad());
        }
        Ok(tree)
    }
    fn decode(&self, data: &[u8], start: usize, end: usize, high: Option<u8>) -> Result<String> {
        let mut decoded = Vec::new();
        let mut code = 0;
        let mut n = 0;
        for bit in start..end {
            // Most significant bit first inside little-endian 16-bit words.
            code = (code << 1) | u32::from((data[(bit / 8) ^ 1] >> (7 - bit % 8)) & 1);
            n += 1;
            if n > 15 {
                return Err(bad());
            }
            if let Some(i) = code.checked_sub(self.first[n])
                && let Some(&ch) = self.values[n].get(i as usize)
            {
                decoded.push(ch);
                if let Some(h) = high {
                    decoded.push(h);
                }
                n = 0;
                code = 0;
            }
        }
        if n != 0 {
            return Err(bad());
        }
        utf16(&decoded)
    }
}

fn utf16(bytes: &[u8]) -> Result<String> {
    if !bytes.len().is_multiple_of(2) {
        return Err(bad());
    }
    char::decode_utf16(
        bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|w| u16::from_le_bytes([w[0], w[1]])),
    )
    .collect::<std::result::Result<String, _>>()
    .map_err(|_| bad())
}

fn strings(mut bytes: &[u8], count: usize) -> Result<Vec<Option<String>>> {
    let pages = size(bytes, 45)?;
    take(&mut bytes, 53)?;
    let handles_len = count
        .checked_mul(8)
        .and_then(|x| x.checked_add(12))
        .ok_or_else(bad)?;
    let (mut pages_data, handles) = bytes
        .split_at_checked(bytes.len().checked_sub(handles_len).ok_or_else(bad)?)
        .ok_or_else(bad)?;
    if size(handles, 0)? != count || word(handles, 8)? != 8 || pages > pages_data.len() / 34 {
        return Err(bad());
    }
    let mut out = Vec::new();
    for page in 0..pages {
        let head = take(&mut pages_data, 30)?;
        let n = size(head, 17)?;
        // MS-XLDM §2.3.2.1.2.4 PageContainsNULLs. The verified form
        // has exactly one empty entry on an uncompressed flagged page.
        let mut needs_null = match head[8] {
            0 => false,
            1 if head[25] == 0 => true,
            _ => return Err(bad()),
        };
        if n > count - out.len()
            || size(head, 9)? != out.len()
            || word(head, 26)? != 0xaabbccdd
            || size(head, 0)? != head[25] as usize
        {
            return Err(bad());
        }
        let (data, tree, high, bound) = match head[25] {
            0 => {
                // MS-XLDM §2.3.2.1.2.4.1. AllocationSize is in bytes,
                // BufferUsedCharacters excludes unused UTF-16 capacity.
                let info = take(&mut pages_data, 24)?;
                let used = size(info, 8)?;
                let len = size(info, 16)?;
                if len % 2 != 0 || used > len / 2 {
                    return Err(bad());
                }
                (take(&mut pages_data, len)?, None, None, used)
            }
            1 => {
                let info = take(&mut pages_data, 16)?;
                let bits = word(info, 0)? as usize;
                let high = match word(info, 4)? {
                    703121 => Some(take(&mut pages_data, 1)?[0]),
                    703122 => None,
                    _ => return Err(bad()),
                };
                let lookup = word(take(&mut pages_data, 4)?, 0)?;
                let tree = Tree::new(take(&mut pages_data, 128)?)?;
                let len = size(take(&mut pages_data, 8)?, 0)?;
                if !(2..=12).contains(&lookup)
                    || len % 2 != 0
                    || len != size(info, 8)?
                    || bits.div_ceil(8) > len
                {
                    return Err(bad());
                }
                (take(&mut pages_data, len)?, Some(tree), high, bits)
            }
            _ => return Err(bad()),
        };
        for k in 0..n {
            let at = 12 + 8 * out.len();
            let start = word(handles, at)? as usize;
            let stop = if k + 1 < n {
                word(handles, at + 8)? as usize
            } else {
                bound
            };
            if start > stop
                || stop > bound
                || (k == 0 && start != 0)
                || word(handles, at + 4)? as usize != page
            {
                return Err(bad());
            }
            let value = if let Some(tree) = &tree {
                tree.decode(data, start, stop, high)?
            } else {
                let raw = &data[start * 2..stop * 2];
                utf16(raw.strip_suffix(&[0, 0]).ok_or_else(bad)?)?
            };
            if head[8] == 1 && value.is_empty() {
                if !needs_null {
                    return Err(bad());
                }
                needs_null = false;
                out.push(None);
            } else {
                out.push(Some(value));
            }
        }
        if needs_null || word(take(&mut pages_data, 4)?, 0)? != 0xabcdabcd {
            return Err(bad());
        }
    }
    if !pages_data.is_empty() || out.len() != count {
        return Err(bad());
    }
    Ok(out)
}

fn date(v: f64) -> Result<String> {
    if !v.is_finite() || !(0.0..2958466.0).contains(&v) {
        return Err(bad());
    }
    let epoch = NaiveDate::from_ymd_opt(1899, 12, 30).ok_or_else(bad)?;
    let day = epoch
        .checked_add_signed(TimeDelta::days(v.trunc() as i64))
        .ok_or_else(bad)?;
    // Power BI stores fractions in 1/300-second ticks (Desktop data
    // types). Nine fractional digits preserve distinct ticks on replay.
    let raw = v.fract() * 25_920_000.;
    let ticks = raw.round();
    // The double stores whole days and the time in one significand.
    // Allow half a step at this date, still well under a single tick.
    let tolerance = ((v.next_up() - v) * 25_920_000.0 / 2.0).max(0.001);
    if (raw - ticks).abs() > tolerance || ticks >= 25_920_000. {
        return Err(bad());
    }
    if ticks == 0. {
        return Ok(day.to_string());
    }
    let nanos = (ticks as i64 * 10_000_000 + 1) / 3;
    let stamp = day.and_hms_opt(0, 0, 0).ok_or_else(bad)? + TimeDelta::nanoseconds(nanos);
    Ok(stamp.format("%Y-%m-%dT%H:%M:%S%.f").to_string())
}

fn decimal(value: i128, scale: u32) -> String {
    if scale == 0 {
        return value.to_string();
    }
    let sign = if value < 0 { "-" } else { "" };
    let v = value.unsigned_abs();
    let power = 10u128.pow(scale);
    format!(
        "{sign}{}.{:0width$}",
        v / power,
        v % power,
        width = scale as usize
    )
}

// Microsoft's "Data types supported in tabular models" reserves both
// extremes of the 64-bit integer and floating stores for null.
fn integer(ty: i64, value: i128) -> Result<Option<String>> {
    let value = i64::try_from(value).map_err(|_| bad())?;
    Ok(match (ty, value) {
        (6 | 10, i64::MIN | i64::MAX) => None,
        (6, _) => Some(value.to_string()),
        (10, _) => Some(decimal(i128::from(value), 4)),
        (11, 0 | 1) => Some((value == 1).to_string()),
        _ => return Err(bad()),
    })
}

pub(super) struct Values {
    ty: i64,
    encoding: Encoding,
    entries: Vec<Option<String>>,
}
impl Values {
    pub fn new(ty: i64, encoding: Encoding, bytes: Option<&[u8]>, rows: usize) -> Result<Self> {
        if encoding.flags != Some(if ty == 2 { 3 } else { 0 })
            || !matches!((ty, encoding.ty), (2, 2) | (6 | 10 | 11, 6) | (8 | 9, 8))
        {
            return Err(bad());
        }
        let mut entries = Vec::new();
        match (encoding.kind, bytes) {
            (1, Some(bytes)) => {
                let n = size(bytes, 28)?;
                if n > rows || n > bytes.len() / 4 {
                    return Err(bad());
                }
                let kind = word(bytes, 0)?;
                if kind == 2 && ty == 2 {
                    entries = strings(bytes, n)?;
                } else {
                    let width = word(bytes, 36)? as usize;
                    let raw = bytes.get(40..).ok_or_else(bad)?;
                    if !matches!(width, 4 | 8)
                        || raw.len() / width != n
                        || !raw.len().is_multiple_of(width)
                    {
                        return Err(bad());
                    }
                    for b in raw.chunks_exact(width) {
                        let v = match (kind, width) {
                            (0, 4) => integer(ty, i128::from(word(b, 0)? as i32))?,
                            (0, 8) => integer(
                                ty,
                                i128::from(i64::from_le_bytes(b.try_into().map_err(invalid)?)),
                            )?,
                            (1, 8) => {
                                let x = f64::from_le_bytes(b.try_into().map_err(invalid)?);
                                match ty {
                                    8 | 9 if x.abs() == f64::MAX => None,
                                    9 => Some(date(x)?),
                                    8 if x.is_finite() => Some(x.to_string()),
                                    _ => return Err(bad()),
                                }
                            }
                            _ => return Err(bad()),
                        };
                        entries.push(v);
                    }
                }
            }
            (1 | 2, None) => (),
            _ => return Err(bad()),
        }
        if encoding.kind == 1
            && (encoding.base != 2 || encoding.last != Some(entries.len() as i64 + 2))
        {
            return Err(bad());
        }
        Ok(Self {
            ty,
            encoding,
            entries,
        })
    }
    pub fn value(&self, id: u32) -> Result<Option<std::borrow::Cow<'_, str>>> {
        if id == 2 {
            return Ok(None);
        }
        if id < 3 {
            return Err(bad());
        }
        if self.encoding.kind == 1 {
            return self
                .entries
                .get((id - 3) as usize)
                .map(|s| s.as_deref().map(Into::into))
                .ok_or_else(bad);
        }
        let mut value = i128::from(id) + i128::from(self.encoding.base);
        // The catalogue stores the reciprocal of the multiplier described
        // in [MS-XLDM] §2.5.2.18. Divide (ID + BaseId) by Magnitude.
        let magnitude = self.encoding.magnitude;
        let exp = (-4..=12)
            .find(|&e| magnitude == 10f64.powi(e))
            .ok_or_else(bad)?;
        if exp < 0 {
            value *= 10i128.pow((-exp) as u32);
        }
        let scale = exp.max(0) as u32;
        let text = match self.ty {
            6 | 10 if scale == 0 => return Ok(integer(self.ty, value)?.map(Into::into)),
            8 => decimal(value, scale),
            9 => date(value as f64 / 10f64.powi(scale as i32))?,
            _ => return Err(bad()),
        };
        Ok(Some(text.into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn far_future_dates_keep_their_saved_time() {
        assert_eq!(
            date(2958465.0 + 86399.0 / 86400.0).unwrap(),
            "9999-12-31T23:59:59"
        );
        assert!(date(2958465.0 + 0.25 / 25_920_000.0).is_err());
    }

    #[test]
    fn numeric_null_sentinels_are_not_extreme_values() {
        for ty in [6, 8, 10] {
            let mut data = vec![0; 28];
            data[0] = u8::from(ty == 8);
            data.extend(3u64.to_le_bytes());
            data.extend(8u32.to_le_bytes());
            if ty == 8 {
                for n in [f64::MIN, f64::MAX, 1.25] {
                    data.extend(n.to_le_bytes());
                }
            } else {
                for n in [i64::MIN, i64::MAX, i64::MAX - 1] {
                    data.extend(n.to_le_bytes());
                }
            }
            let mut enc = Encoding {
                kind: 1,
                ty: if ty == 8 { 8 } else { 6 },
                base: 2,
                flags: Some(0),
                last: Some(5),
                magnitude: 0.0,
            };
            let v = Values::new(ty, enc, Some(&data), 3).unwrap();
            assert_eq!(v.value(3).unwrap(), None);
            assert_eq!(v.value(4).unwrap(), None);
            assert!(v.value(5).unwrap().is_some());
            if ty == 6 {
                enc.kind = 2;
                enc.base = i64::MAX - 4;
                enc.magnitude = 1.0;
                let v = Values::new(ty, enc, None, 3).unwrap();
                assert!(v.value(3).unwrap().is_some());
                assert_eq!(v.value(4).unwrap(), None);
            }
        }
    }
}
