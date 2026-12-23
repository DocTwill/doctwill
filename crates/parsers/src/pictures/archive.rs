//! Formats that hardly any program writes today: Amiga pictures (IFF), GEM and PC Paint of the first
//! desktop computers, Alias pixel files, PGX of the JPEG 2000 tests, Kodak Photo CD, CALS rasters of
//! technical manuals, and MNG with its sister JNG.
use super::{
    Page, be16, be32, check, le16,
    workstation::{from_bytes, take},
};
use doctwill_core::{Error, Format, Limits, Result, invalid};
use image::{DynamicImage, GrayImage, Rgb, RgbImage};
use std::str;

fn short() -> Error {
    invalid("the data ends early")
}

/// The chunks of an Amiga file and what it is: `ILBM` with planes of bits, `PBM ` with bytes.
pub(super) fn iff(bytes: &[u8], limits: &Limits) -> Result<DynamicImage> {
    let bytewise = &bytes[8..12] == b"PBM ";
    let (mut head, mut colours, mut mode, mut body) = (None, &[][..], 0, None);
    let mut rest = &bytes[12..];
    while let Some((start, tail)) = rest.split_at_checked(8) {
        let size = be32(start, 4)? as usize;
        let data = &tail[..size.min(tail.len())];
        match &start[..4] {
            b"BMHD" if data.len() >= 20 => head = Some(data),
            b"CMAP" => colours = data,
            b"CAMG" if data.len() >= 4 => mode = be32(data, 0)?,
            b"BODY" => {
                body = Some(data);
                break;
            }
            _ => (),
        }
        rest = tail
            .get(size.saturating_add(size & 1)..)
            .unwrap_or_default();
    }
    let head = head.ok_or_else(|| invalid("no header in the IFF file"))?;
    let mut body = body.ok_or_else(|| invalid("no pixels in the IFF file"))?;
    let (w, h) = (u32::from(be16(head, 0)?), u32::from(be16(head, 2)?));
    check(limits, w, h)?;
    let (planes, mask, packed) = (usize::from(head[8]), head[9] == 1, head[10]);
    if !matches!(planes, 1..=8 | 24 | 32) || packed > 1 || bytewise && planes != 8 {
        return Err(Error::Unsupported("an IFF picture of a rare kind".into()));
    }
    let (wide, high) = (w as usize, h as usize);
    let stride = if bytewise {
        wide.next_multiple_of(2)
    } else {
        wide.div_ceil(16) * 2
    };
    let rows = if bytewise {
        1
    } else {
        planes + usize::from(mask)
    };
    let hold = mode & 0x800 != 0 && matches!(planes, 6 | 8);
    let half = mode & 0x80 != 0 && planes == 6 && !hold;
    let table: Vec<[u8; 3]> = colours.as_chunks::<3>().0.to_vec();
    let colour = |i: usize| {
        if table.is_empty() {
            return [(i * 255 / ((1 << planes.min(8)) - 1)) as u8; 3];
        }
        // The upper half of the colours are the lower ones at half their light.
        if half && i >= 32 {
            return table
                .get(i - 32)
                .copied()
                .unwrap_or_default()
                .map(|v| v / 2);
        }
        table.get(i).copied().unwrap_or_default()
    };
    let mut line = vec![0; stride * rows];
    let mut out = Vec::with_capacity(wide * high * 3);
    for _ in 0..high {
        for row in line.chunks_exact_mut(stride) {
            if packed == 0 {
                row.copy_from_slice(take(&mut body, stride)?);
                continue;
            }
            let mut at = 0;
            while at < stride {
                let code = take(&mut body, 1)?[0];
                if code == 128 {
                    continue;
                }
                let same = code > 128;
                let count = if same {
                    257 - usize::from(code)
                } else {
                    usize::from(code) + 1
                };
                let from = take(&mut body, if same { 1 } else { count })?;
                let end = (at + count).min(stride);
                if same {
                    row[at..end].fill(from[0]);
                } else {
                    row[at..end].copy_from_slice(&from[..end - at]);
                }
                at = end;
            }
        }
        // Hold-and-modify: a pixel can change one part of the pixel before it.
        let mut last = colour(0);
        for x in 0..wide {
            if bytewise {
                out.extend(colour(usize::from(line[x])));
                continue;
            }
            let bit = |plane: usize| u32::from(line[plane * stride + x / 8] >> (7 - x % 8) & 1);
            let value = (0..planes).fold(0, |v, plane| v | bit(plane) << plane);
            if planes >= 24 {
                out.extend(&value.to_le_bytes()[..3]);
                continue;
            }
            if hold {
                let bits = planes - 2;
                let low = (value & ((1 << bits) - 1)) as usize;
                let part = (low << (8 - bits) | low >> (2 * bits - 8)) as u8;
                match value >> bits {
                    0 => last = colour(low),
                    1 => last[2] = part,
                    2 => last[0] = part,
                    _ => last[1] = part,
                }
                out.extend(last);
            } else {
                out.extend(colour(value as usize));
            }
        }
    }
    from_bytes(w, h, 3, out)
}

/// GEM raster files of Ventura Publisher and Atari: black where a bit is one.
pub(super) fn is_gem(bytes: &[u8]) -> bool {
    let word = |at| be16(bytes, at).unwrap_or(0);
    word(0) == 1
        && (matches!(word(2), 8 | 9) || bytes.get(16..20) == Some(b"XIMG"))
        && matches!(word(4), 1..=4 | 8)
        && (1..=8).contains(&word(6))
        && (1..=16384).contains(&word(12))
        && (1..=16384).contains(&word(14))
}

pub(super) fn gem(bytes: &[u8], limits: &Limits) -> Result<DynamicImage> {
    let word = |at| be16(bytes, at);
    let (size, planes) = (usize::from(word(2)?) * 2, usize::from(word(4)?));
    let (pattern, w, h) = (usize::from(word(6)?), word(12)?.into(), word(14)?.into());
    check(limits, w, h)?;
    // Shares of light in thousandths: red, green, blue for each number
    let colours = (size > 22 && bytes.get(16..20) == Some(b"XIMG") && word(20)? == 0)
        .then(|| bytes.get(22..size))
        .flatten();
    let mut rest = bytes.get(size..).ok_or_else(short)?;
    let stride = (w as usize).div_ceil(8);
    let mut line = vec![0; stride * planes];
    let mut image = RgbImage::new(w, h);
    let mut y = 0;
    while y < h {
        let mut again = 1;
        if rest.starts_with(&[0, 0, 255]) {
            again = u32::from(*rest.get(3).ok_or_else(short)?).max(1);
            rest = &rest[4..];
        }
        let mut at = 0;
        while at < line.len() {
            let code = take(&mut rest, 1)?[0];
            let part = match code {
                0 => {
                    let count = usize::from(take(&mut rest, 1)?[0]);
                    take(&mut rest, pattern)?.repeat(count)
                }
                128 => {
                    let count = usize::from(take(&mut rest, 1)?[0]);
                    take(&mut rest, count)?.to_vec()
                }
                _ => vec![if code > 128 { 255 } else { 0 }; usize::from(code & 127)],
            };
            if part.is_empty() {
                return Err(invalid("an empty GEM run"));
            }
            let end = (at + part.len()).min(line.len());
            line[at..end].copy_from_slice(&part[..end - at]);
            at = end;
        }
        for y in y..(y + again).min(h) {
            for x in 0..w {
                let (byte, shift) = (x as usize / 8, 7 - x % 8);
                let bit = |plane: usize| usize::from(line[plane * stride + byte] >> shift & 1);
                let value = (0..planes).fold(0, |v, plane| v | bit(plane) << plane);
                let own = colours.and_then(|c| c.get(value * 6..value * 6 + 6));
                let pixel = own.map_or(gem_colour(planes, value), |c| {
                    [0, 2, 4].map(|i| {
                        let share = u32::from(c[i]) << 8 | u32::from(c[i + 1]);
                        (share.min(1000) * 255 / 1000) as u8
                    })
                });
                image.put_pixel(x, y, Rgb(pixel));
            }
        }
        y += again;
    }
    Ok(image.into())
}

/// The colours of GEM where a file has none of its own.
fn gem_colour(planes: usize, value: usize) -> [u8; 3] {
    if planes > 4 {
        return [255 - value as u8; 3];
    }
    if planes == 1 || value == (1 << planes) - 1 {
        return [if value == 0 { 255 } else { 0 }; 3];
    }
    let light = if value & 8 == 0 { 255 } else { 170 };
    match value & 7 {
        0 if value == 0 => [255; 3],
        0 => [187; 3],
        1 => [light, 0, 0],
        2 => [0, light, 0],
        3 => [light, light, 0],
        4 => [0, 0, light],
        5 => [light, 0, light],
        6 => [0, light, light],
        _ => [85; 3],
    }
}

/// Alias and Wavefront: five numbers and runs. Nothing else tells the format, so the runs have to
/// give the number of pixels that the header says, at the end of the file.
pub(super) fn is_pix(bytes: &[u8]) -> bool {
    let word = |at| be16(bytes, at).unwrap_or(0);
    let size = match word(8) {
        24 => 4,
        8 => 2,
        _ => return false,
    };
    let pixels = u64::from(word(0)) * u64::from(word(2));
    let runs = bytes[10..].chunks(size);
    pixels > 0
        && (bytes.len() - 10).is_multiple_of(size)
        && runs.map(|run| u64::from(run[0])).sum::<u64>() == pixels
}

pub(super) fn pix(bytes: &[u8], limits: &Limits) -> Result<DynamicImage> {
    let (w, h) = (be16(bytes, 0)?.into(), be16(bytes, 2)?.into());
    check(limits, w, h)?;
    let size = if be16(bytes, 8)? == 24 { 3 } else { 1 };
    let mut out = Vec::with_capacity(w as usize * h as usize * size);
    for run in bytes[10..].chunks_exact(size + 1) {
        for _ in 0..run[0] {
            out.extend(run[1..].iter().rev());
        }
    }
    from_bytes(w, h, size, out)
}

/// The header of a PGX file, such as `PG ML +8 157 103`, and the samples behind it.
pub(super) struct Pgx<'a> {
    /// Whether the low byte of a sample comes first
    little: bool,
    signed: bool,
    bits: u32,
    size: (u32, u32),
    data: &'a [u8],
}

pub(super) fn pgx_head(bytes: &[u8]) -> Option<Pgx<'_>> {
    let end = memchr::memchr(b'\n', &bytes[..bytes.len().min(256)])?;
    let said = str::from_utf8(&bytes[..end]).ok()?.strip_prefix("PG ")?;
    let little = said.starts_with("LM");
    let said = said.strip_prefix(if little { "LM" } else { "ML" })?;
    let numbers = said.replace(['+', '-'], " ");
    let mut numbers = numbers.split_whitespace().map(|n| n.parse::<u32>().ok());
    let (bits, w, h) = (numbers.next()??, numbers.next()??, numbers.next()??);
    let size = if bits > 8 { 2 } else { 1 };
    let need = u64::from(w) * u64::from(h) * size;
    let data = bytes[end + 1..].get(..usize::try_from(need).ok()?)?;
    let fine = (1..=16).contains(&bits) && need > 0;
    fine.then_some(Pgx {
        little,
        signed: said.contains('-'),
        bits,
        size: (w, h),
        data,
    })
}

pub(super) fn pgx(bytes: &[u8], limits: &Limits) -> Result<DynamicImage> {
    let Pgx {
        little,
        signed,
        bits,
        size: (w, h),
        data,
    } = pgx_head(bytes).ok_or_else(|| invalid("bad PGX header"))?;
    check(limits, w, h)?;
    let size = if bits > 8 { 2 } else { 1 };
    let top = (1u32 << bits) - 1;
    let step = |b: &[u8]| {
        let value = match (b, little) {
            (&[one], _) => u32::from(one),
            (b, true) => u32::from(u16::from_le_bytes([b[0], b[1]])),
            (b, false) => u32::from(u16::from_be_bytes([b[0], b[1]])),
        };
        let value = if signed {
            value + (1 << (bits - 1))
        } else {
            value
        };
        ((value & top) * 255 / top) as u8
    };
    from_bytes(w, h, 1, data.chunks_exact(size).map(step).collect())
}

/// PC Paint and Pictor: planes from the lowest row up, in blocks with a mark for runs of their own.
pub(super) fn pictor(bytes: &[u8], limits: &Limits) -> Result<DynamicImage> {
    let word = |at| le16(bytes, at).ok_or_else(short);
    let (w, h) = (u32::from(word(2)?), u32::from(word(4)?));
    check(limits, w, h)?;
    let info = *bytes.get(10).ok_or_else(short)?;
    let (bits, planes) = (usize::from(info & 15), usize::from(info >> 4) + 1);
    if !matches!((bits, planes), (1, 1..=4) | (2 | 4 | 8, 1)) || bytes.get(11) != Some(&255) {
        return Err(Error::Unsupported(
            "a PC Paint picture of a rare kind".into(),
        ));
    }
    let (kind, size) = (word(13)?, usize::from(word(15)?));
    let own = bytes.get(17..17 + size).ok_or_else(short)?;
    let mut rest = &bytes[17 + size..];
    let depth = bits * planes;
    let colour = |i: usize| -> [u8; 3] {
        let ega = |v: u8| {
            [(2, 5), (1, 4), (0, 3)]
                .map(|(full, third)| (v >> full & 1) * 170 + (v >> third & 1) * 85)
        };
        match kind {
            // Six bits a part
            4 if own.len() >= 3 * i + 3 => {
                [0, 1, 2].map(|c| own[3 * i + c].min(63) * 4 + own[3 * i + c].min(63) / 16)
            }
            3 | 5 if i < own.len() => ega(own[i]),
            _ if depth == 1 => [if i == 0 { 0 } else { 255 }; 3],
            _ if depth <= 4 => {
                ega([0, 1, 2, 3, 4, 5, 20, 7, 56, 57, 58, 59, 60, 61, 62, 63][i & 15])
            }
            _ => [i as u8; 3],
        }
    };
    let stride = (w as usize * bits).div_ceil(8);
    let need = stride * h as usize * planes;
    let mut data = Vec::with_capacity(need);
    let blocks = le16(take(&mut rest, 2)?, 0).unwrap_or(0);
    if blocks == 0 {
        data.extend(take(&mut rest, need)?);
    }
    for _ in 0..blocks {
        let head = take(&mut rest, 5)?;
        let size = usize::from(le16(head, 0).unwrap_or(0));
        let mark = head[4];
        let mut block = take(&mut rest, size.checked_sub(5).ok_or_else(short)?)?;
        while let Some((&byte, tail)) = block.split_first() {
            if data.len() >= need {
                break;
            }
            block = tail;
            if byte != mark {
                data.push(byte);
                continue;
            }
            let mut count = usize::from(take(&mut block, 1)?[0]);
            if count == 0 {
                count = usize::from(le16(take(&mut block, 2)?, 0).unwrap_or(0));
            }
            let value = take(&mut block, 1)?[0];
            data.extend(std::iter::repeat_n(value, count.min(need)));
        }
        if data.len() >= need {
            break;
        }
    }
    if data.len() < need {
        return Err(short());
    }
    Ok(RgbImage::from_fn(w, h, |x, y| {
        let (row, x) = ((h - 1 - y) as usize * stride, x as usize);
        let index = (0..planes).fold(0, |v, plane| {
            let byte = data[plane * stride * h as usize + row + x * bits / 8];
            let part = usize::from(byte >> (8 - bits - x * bits % 8)) & ((1 << bits) - 1);
            v | part << (plane * bits)
        });
        Rgb(colour(index))
    })
    .into())
}

/// Kodak Photo CD. The picture of 768 x 512 stands in every file as it is; the larger ones are
/// packed as differences to it.
pub(super) fn photo_cd(bytes: &[u8], limits: &Limits) -> Result<Page> {
    const START: usize = 96 * 2048;
    let (w, h) = (768usize, 512usize);
    check(limits, w as u32, h as u32)?;
    let data = bytes.get(START..START + w * h * 3 / 2).ok_or_else(short)?;
    let mut out = Vec::with_capacity(w * h * 3);
    for y in 0..h {
        // Two rows of light, then half a row of blue and half a row of red
        let group = &data[y / 2 * 3 * w..][..3 * w];
        for x in 0..w {
            let light = f32::from(group[y % 2 * w + x]) * 1.3584;
            let blue = (f32::from(group[2 * w + x / 2]) - 156.) * 2.2179;
            let red = (f32::from(group[2 * w + w / 2 + x / 2]) - 137.) * 1.8215;
            let green = light - 0.194 * blue - 0.509 * red;
            // More than white is kept up to 1.4 times of it.
            let step = |v: f32| (v.clamp(0., 346.) / 346.).powf(0.9) * 255. + 0.5;
            out.extend([light + red, green, light + blue].map(|v| step(v) as u8));
        }
    }
    let turn = match bytes.get(72).map(|b| b & 3) {
        Some(1) => image::metadata::Orientation::Rotate270,
        Some(2) => image::metadata::Orientation::Rotate180,
        Some(3) => image::metadata::Orientation::Rotate90,
        _ => image::metadata::Orientation::NoTransforms,
    };
    Ok(Page::new(from_bytes(w as u32, h as u32, 3, out)?, turn))
}

/// CALS rasters, MIL-R-28002: records of 128 letters, then one strip of fax data.
pub(super) fn cals(bytes: &[u8], limits: &Limits) -> Result<Page> {
    let head = bytes.get(..2048).ok_or_else(short)?;
    let said = |name: &str| {
        let line = head.as_chunks::<128>().0.iter();
        let line = line.filter_map(|line| str::from_utf8(line).ok());
        let mut found = line.filter_map(|line| line.strip_prefix(name));
        found.next().map(str::trim)
    };
    let two = |text: &str| {
        let (a, b) = text.split_once(',')?;
        Some((a.trim().parse::<u32>().ok()?, b.trim().parse::<u32>().ok()?))
    };
    if said("rtype:").is_some_and(|kind| kind != "1") {
        return Err(Error::Unsupported("a CALS raster in tiles".into()));
    }
    let size = said("rpelcnt:").and_then(two);
    let (w, h) = size.ok_or_else(|| invalid("bad CALS header"))?;
    check(limits, w, h)?;
    let mut image = GrayImage::new(w, h);
    super::tiff::fax_strip(&bytes[2048..], 4, 0, 0, &mut image, w)?;
    // How the rows run and how the lines follow, in degrees
    let turn = match said("rorient:").and_then(two) {
        Some((90, _)) => image::metadata::Orientation::Rotate270,
        Some((180, _)) => image::metadata::Orientation::Rotate180,
        Some((270, _)) => image::metadata::Orientation::Rotate90,
        _ => image::metadata::Orientation::NoTransforms,
    };
    Ok(Page::new(image.into(), turn))
}

/// The first picture of an MNG animation as a PNG file, or that of a JNG file as a JPEG.
pub(super) fn first_of_network(bytes: &[u8]) -> Result<(Format, Vec<u8>)> {
    let jpeg = bytes.starts_with(b"\x8bJNG");
    let mut rest = &bytes[8..];
    let mut out = if jpeg {
        Vec::new()
    } else {
        b"\x89PNG\r\n\x1a\n".to_vec()
    };
    let mut open = false;
    while let Some(start) = rest.first_chunk::<8>() {
        let size = be32(start, 0)? as usize;
        let chunk = rest.get(..size.saturating_add(12)).ok_or_else(short)?;
        match (&start[4..], jpeg) {
            (b"IHDR", false) => open = true,
            (b"JDAT", true) => out.extend(&chunk[8..size + 8]),
            // Twelve bits follow, for those who can read them.
            (b"JSEP", true) => break,
            (b"JHDR", false) => {
                return Err(Error::Unsupported(
                    "an MNG animation of JPEG pictures".into(),
                ));
            }
            _ => (),
        }
        if open {
            out.extend(chunk);
        }
        if &start[4..] == b"IEND" {
            break;
        }
        rest = &rest[size + 12..];
    }
    if jpeg && out.is_empty() || !jpeg && !open {
        return Err(invalid("no picture in the file"));
    }
    Ok((if jpeg { Format::Jpeg } else { Format::Png }, out))
}

/// Where the pages of a DCX file begin, each a PCX picture: how fax programs kept their pages. No
/// place counts twice, so that a small file cannot ask for the same page a thousand times.
pub(super) fn dcx(bytes: &[u8], most: usize) -> Option<(Vec<u64>, bool)> {
    let list = bytes.strip_prefix(b"\xb1\x68\xde\x3a")?;
    let mut seen = std::collections::HashSet::new();
    let places = list.as_chunks::<4>().0.iter().take(1024);
    let places = places.map(|b| u64::from(u32::from_le_bytes(*b)));
    let places = places.take_while(|&at| at != 0);
    let mut places: Vec<u64> = places
        .filter(|&at| at < bytes.len() as u64 && seen.insert(at))
        .collect();
    let more = places.len() > most;
    places.truncate(most);
    (!places.is_empty()).then_some((places, more))
}
