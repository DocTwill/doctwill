//! Small bounded readers for legacy picture containers. Never execute
//! PostScript, inspect a layer as a separate picture, or follow a link.
use super::{Page, be16, be32, check, le16, le32};
use doctwill_core::{Error, Limits, Result, invalid};
use image::{DynamicImage, ImageFormat, Rgb, RgbImage, metadata::Orientation};
use std::io::Read;

fn take<'a>(bytes: &mut &'a [u8], n: usize) -> Result<&'a [u8]> {
    let (part, rest) = bytes
        .split_at_checked(n)
        .ok_or_else(|| invalid("short picture data"))?;
    *bytes = rest;
    Ok(part)
}

/// ICO directory bytes store 256 as zero. Area takes precedence over depth.
pub(super) fn icon(bytes: &[u8], limits: &Limits) -> Result<Page> {
    let count = usize::from(le16(bytes, 4).ok_or_else(|| invalid("short directory"))?);
    if count > limits.max_entries {
        return Err(Error::Limit("max_entries", limits.max_entries));
    }
    let pointer = bytes[2] == 2;
    let dimension = |n: u8| if n == 0 { 256 } else { u32::from(n) };
    let entry = bytes
        .get(6..6 + count * 16)
        .ok_or_else(|| invalid("short directory"))?
        .as_chunks::<16>()
        .0
        .iter()
        // max_by_key keeps the last equal key. Prefer the earliest
        // entry in the file when both area and colour depth agree.
        .rev()
        .max_by_key(|e| {
            // A pointer has the place of its point there.
            let depth = if pointer { None } else { le16(*e, 6) };
            (dimension(e[0]) * dimension(e[1]), depth)
        })
        .ok_or_else(|| invalid("empty directory"))?;
    check(limits, dimension(entry[0]), dimension(entry[1]))?;
    let (start, len) = (
        le32(entry, 12).unwrap() as usize,
        le32(entry, 8).unwrap() as usize,
    );
    let data = bytes
        .get(start..)
        .and_then(|b| b.get(..len))
        .ok_or_else(|| invalid("short icon"))?;
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        return super::raster(data, ImageFormat::Png, limits);
    }
    // Keep the icon mask with the DIB. The image crate consumes one entry.
    let mut one = b"\0\0\x01\0\x01\0".to_vec();
    one.extend_from_slice(&entry[..12]);
    if pointer {
        one[10..14].fill(0);
    }
    one.extend_from_slice(&22u32.to_le_bytes());
    one.extend_from_slice(data);
    super::raster(&one, ImageFormat::Ico, limits)
}

fn sample(row: &[u8], x: usize, depth: usize) -> usize {
    usize::from(row[x * depth / 8] >> (8 - depth - x * depth % 8)) & ((1 << depth) - 1)
}

/// ZSoft PCX, planar rows with per-plane padding and byte runs.
pub(super) fn pcx(mut bytes: &[u8], limits: &Limits) -> Result<DynamicImage> {
    let head = take(&mut bytes, 128)?;
    let side = |at| {
        u32::from(le16(head, at + 4).unwrap())
            .checked_sub(u32::from(le16(head, at).unwrap()))
            .map(|v| v + 1)
            .ok_or_else(|| invalid("reversed PCX bounds"))
    };
    let (w, h) = (side(4)?, side(6)?);
    check(limits, w, h)?;
    let (bits, planes, stride) = (
        usize::from(head[3]),
        usize::from(head[65]),
        usize::from(le16(head, 66).unwrap()),
    );
    if !matches!((bits, planes), (8, 1 | 3) | (1, 1..=4) | (2 | 4, 1))
        || stride * 8 < w as usize * bits
    {
        return Err(invalid("invalid PCX planes"));
    }
    let mut palette = &head[16..64];
    if bits == 8 && planes == 1 {
        palette = &[];
        if bytes.len() >= 769 && bytes[bytes.len() - 769] == 12 {
            palette = &bytes[bytes.len() - 768..];
            bytes = &bytes[..bytes.len() - 769];
        }
    }
    if (stride * planes) as u64 * u64::from(h) > bytes.len() as u64 * 63 {
        return Err(invalid("missing PCX rows"));
    }
    let mut row = vec![0; stride * planes];
    let mut im = RgbImage::new(w, h);
    for dest in im.rows_mut() {
        let mut at = 0;
        while at < row.len() {
            let code = take(&mut bytes, 1)?[0];
            let (n, v) = if head[2] == 1 && code >= 192 {
                (usize::from(code & 63), take(&mut bytes, 1)?[0])
            } else {
                (1, code)
            };
            if n == 0 || at + n > row.len() {
                return Err(invalid("PCX run exceeds row"));
            }
            row[at..at + n].fill(v);
            at += n;
        }
        for (x, p) in dest.enumerate() {
            if bits == 8 && planes == 3 {
                *p = Rgb([row[x], row[x + stride], row[x + 2 * stride]]);
                continue;
            }
            let mut index = 0;
            for i in 0..planes {
                index |= sample(&row[stride * i..], x, bits) << (bits * i);
            }
            *p = if palette.is_empty() {
                Rgb([index as u8; 3])
            } else if bits * planes == 1 && palette[..6] == [0; 6] {
                Rgb([index as u8 * 255; 3])
            } else {
                Rgb(palette[index * 3..index * 3 + 3].try_into().unwrap())
            };
        }
    }
    Ok(im.into())
}

/// PackBits encodes literal and repeated units. A 16-bit PICT repeats
/// two-byte units. Each scanline has an explicit byte count.
fn unpack(mut src: &[u8], dst: &mut [u8], unit: usize) -> Result<()> {
    let mut at = 0;
    while !src.is_empty() {
        let code = take(&mut src, 1)?[0];
        if code == 128 {
            continue;
        }
        let literal = code < 128;
        let count = if literal {
            usize::from(code) + 1
        } else {
            257 - usize::from(code)
        };
        let end = at + count * unit;
        let row = dst
            .get_mut(at..end)
            .ok_or_else(|| invalid("PackBits run exceeds row"))?;
        if literal {
            row.copy_from_slice(take(&mut src, count * unit)?);
        } else {
            let v = take(&mut src, unit)?;
            for p in row.chunks_exact_mut(unit) {
                p.copy_from_slice(v);
            }
        }
        at = end;
    }
    if at != dst.len() {
        return Err(invalid("short PackBits row"));
    }
    Ok(())
}

/// Adobe Photoshop File Formats specification, image data section. Only
/// the merged planes represent what is on screen. Alpha has a white matte.
pub(super) fn psd(mut bytes: &[u8], limits: &Limits) -> Result<DynamicImage> {
    let head = take(&mut bytes, 26)?;
    let (w, h) = (be32(head, 18)?, be32(head, 14)?);
    check(limits, w, h)?;
    let (channels, bits, mode) = (
        usize::from(be16(head, 12)?),
        usize::from(be16(head, 22)?),
        be16(head, 24)?,
    );
    let used = match mode {
        0..=2 => 1,
        3 => 3,
        4 => 4,
        // Two inks are kept as one grey, and the rule for them is not public.
        8 => 1,
        9 => 3,
        _ => return Err(invalid("unsupported Photoshop colour mode")),
    };
    // Large documents, PSB, have longer numbers in two places.
    let version = be16(head, 4)?;
    let large = version == 2;
    if !matches!(version, 1 | 2)
        || channels < used
        || channels > 56
        || !matches!(
            (mode, bits),
            (0, 1) | (1 | 3 | 4 | 8 | 9, 8 | 16) | (1 | 3, 32) | (2, 8)
        )
    {
        return Err(invalid("unsupported Photoshop header"));
    }
    let section = |b: &mut &[u8]| -> Result<usize> { Ok(be32(take(b, 4)?, 0)? as usize) };
    let length = section(&mut bytes)?;
    let colors = take(&mut bytes, length)?;
    if mode == 2 && colors.len() < 768 {
        return Err(invalid("short PSD palette"));
    }
    let resources = section(&mut bytes)?;
    take(&mut bytes, resources)?;
    if large && section(&mut bytes)? != 0 {
        return Err(invalid("short picture data"));
    }
    let layers = section(&mut bytes)?;
    take(&mut bytes, layers)?;
    let method = be16(take(&mut bytes, 2)?, 0)?;
    let stride = (w as usize * bits).div_ceil(8);
    let plane = stride * h as usize;
    let size = plane * used;
    let mut decoded;
    let data = match method {
        0 => take(&mut bytes, size)?,
        1 => {
            let each = if large { 4 } else { 2 };
            let counts = take(&mut bytes, each * channels * h as usize)?;
            decoded = vec![0; size];
            for (i, row) in decoded.chunks_exact_mut(stride).enumerate() {
                let count = if large {
                    be32(counts, i * 4)? as usize
                } else {
                    usize::from(be16(counts, i * 2)?)
                };
                unpack(take(&mut bytes, count)?, row, 1)?;
            }
            &decoded
        }
        2 | 3 => {
            decoded = vec![0; size];
            flate2::read::ZlibDecoder::new(bytes).read_exact(&mut decoded)?;
            if method == 3 {
                if bits != 8 {
                    return Err(invalid("unsupported PSD predictor depth"));
                }
                for row in decoded.chunks_exact_mut(stride) {
                    for i in 1..row.len() {
                        row[i] = row[i].wrapping_add(row[i - 1]);
                    }
                }
            }
            &decoded
        }
        _ => return Err(invalid("unknown PSD compression")),
    };
    Ok(RgbImage::from_fn(w, h, |x, y| {
        let row = y as usize * stride;
        let index = row + x as usize * bits / 8;
        let v = data[index];
        if bits == 32 {
            // Amounts of light, not steps
            let light = |plane: usize| {
                let part = data[index + plane..].first_chunk().copied();
                super::light::shown(part.map_or(0., f32::from_be_bytes))
            };
            return Rgb(if mode == 1 {
                [light(0); 3]
            } else {
                [0, 1, 2].map(|i| light(i * plane))
            });
        }
        Rgb(match mode {
            0 => [255 - 255 * sample(&data[row..], x as usize, 1) as u8; 3],
            1 | 8 => [v; 3],
            9 => {
                let side = |i: usize| f32::from(data[index + plane * i]) - 128.;
                super::tiff::lab([f32::from(v) * 100. / 255., side(1), side(2)], false)
            }
            2 => [0, 256, 512].map(|base| colors[base + usize::from(v)]),
            3 => [v, data[index + plane], data[index + plane * 2]],
            _ => [0, 1, 2].map(|i| {
                (u16::from(data[index + plane * i]) * u16::from(data[index + 3 * plane]) / 255)
                    as u8
            }),
        })
    })
    .into())
}

/// EPSF binary headers have offsets to a TIFF or WMF preview. EPSI stores
/// packed hex greys with zero meaning white. Never interpret the program.
pub(super) fn eps(bytes: &[u8], limits: &Limits) -> Result<Page> {
    if bytes.starts_with(b"\xc5\xd0\xd3\xc6") {
        for (at, kind) in [
            (20, doctwill_core::Format::Tiff),
            (12, doctwill_core::Format::Wmf),
        ] {
            let Some(start) = le32(bytes, at).filter(|n| *n >= 30) else {
                continue;
            };
            let n = le32(bytes, at + 4).ok_or_else(|| invalid("short preview header"))?;
            let preview = bytes
                .get(start as usize..)
                .and_then(|b| b.get(..n as usize))
                .ok_or_else(|| invalid("short preview"))?;
            if super::identify(preview) == Some(kind) {
                return super::decode(preview, limits)?
                    .next()
                    .ok_or_else(|| invalid("empty preview"))?;
            }
        }
        // An EPSF file can contain a complete PostScript section with no preview.
        // Recognize its header without interpreting the program.
        if let Some(start) = le32(bytes, 4).filter(|&n| n >= 30)
            && let Some(len) = le32(bytes, 8)
            && let Some(program) = bytes
                .get(start as usize..)
                .and_then(|b| b.get(..len as usize))
            && program.starts_with(b"%!PS-Adobe-")
        {
            return Err(Error::Unsupported(
                "this EPS file has no supported preview".into(),
            ));
        }
    } else {
        let mut lines = bytes
            .split(|&b| matches!(b, b'\r' | b'\n'))
            .filter(|line| !line.is_empty());
        if let Some(line) = lines.find_map(|l| l.strip_prefix(b"%%BeginPreview:")) {
            let mut words = std::str::from_utf8(line)
                .map_err(invalid)?
                .split_ascii_whitespace();
            let mut number = || {
                words
                    .next()
                    .and_then(|s| s.parse::<u32>().ok())
                    .ok_or_else(|| invalid("bad EPSI preview header"))
            };
            let (w, h, bits, count) = (number()?, number()?, number()? as usize, number()?);
            check(limits, w, h)?;
            if !matches!(bits, 1 | 2 | 4 | 8) {
                return Err(invalid("bad EPSI depth"));
            }
            let stride = (w as usize * bits).div_ceil(8);
            let mut raw = vec![0; stride * h as usize];
            let mut pos = 0;
            for line in lines.take(count as usize) {
                let body = line
                    .strip_prefix(b"%")
                    .ok_or_else(|| invalid("bad EPSI line"))?;
                for &digit in body.iter().filter(|c| !c.is_ascii_whitespace()) {
                    let v = char::from(digit)
                        .to_digit(16)
                        .ok_or_else(|| invalid("bad EPSI hex digit"))?
                        as u8;
                    *raw.get_mut(pos / 2)
                        .ok_or_else(|| invalid("long EPSI preview"))? |= v << (4 * (1 - pos % 2));
                    pos += 1;
                }
            }
            if pos != 2 * raw.len() {
                return Err(invalid("short EPSI preview"));
            }
            let im = image::GrayImage::from_fn(w, h, |x, y| {
                let index = sample(&raw[y as usize * stride..], x as usize, bits);
                image::Luma([255 - (255 * index / ((1 << bits) - 1)) as u8])
            });
            return Ok(Page::new(im.into(), Orientation::NoTransforms));
        }
    }
    Err(invalid("no supported EPS preview"))
}

/// QuickDraw picture opcodes (Inside Macintosh: Imaging With QuickDraw,
/// appendix A). A single BitsRect, PackBitsRect or DirectBitsRect, with
/// setup records only. Refuse overlays instead of returning a partial image.
pub(super) fn pict(data: &[u8], limits: &Limits) -> Result<DynamicImage> {
    let offset =
        super::identify::pict_start(data).ok_or_else(|| invalid("missing PICT version"))?;
    let v2 = data[offset + 10] == 0;
    let mut bytes = &data[offset + if v2 { 14 } else { 12 }..];
    let mut result = None;
    while !bytes.is_empty() {
        if v2 && (data.len() - bytes.len()) % 2 == 1 {
            take(&mut bytes, 1)?;
        }
        let op = if v2 {
            be16(take(&mut bytes, 2)?, 0)?
        } else {
            u16::from(take(&mut bytes, 1)?[0])
        };
        let skip = match op {
            0 | 0x1e => 0,
            0x0c00 => 24,
            1 => {
                let n = be16(take(&mut bytes, 2)?, 0)?;
                if n != 10 {
                    return Err(invalid("non-rectangular PICT clip"));
                }
                8
            }
            0x1a | 0x1b | 0x1d | 0x1f => 6,
            0xa0 => 2,
            0xa1 => usize::from(be16(take(&mut bytes, 4)?, 2)?),
            0x90 | 0x98 | 0x9a if result.is_none() => {
                result = Some(quickdraw(&mut bytes, op, limits)?);
                continue;
            }
            // What QuickTime packed. The words that follow are for computers without it.
            0x8200 | 0x8201 if result.is_none() => {
                let size = be32(take(&mut bytes, 4)?, 0)? as usize;
                let data = take(&mut bytes, size)?;
                let start = memchr::memmem::find(data, b"\xff\xd8\xff").ok_or_else(|| {
                    Error::Unsupported("a PICT picture that QuickTime packed".into())
                })?;
                return super::raster(&data[start..], ImageFormat::Jpeg, limits).map(|p| p.image);
            }
            0xff => return result.ok_or_else(|| invalid("no bitmap in PICT")),
            _ => return Err(invalid(format!("unsupported PICT opcode {op:#x}"))),
        };
        take(&mut bytes, skip)?;
    }
    Err(invalid("missing PICT end"))
}

fn quickdraw(bytes: &mut &[u8], op: u16, limits: &Limits) -> Result<DynamicImage> {
    if op == 0x9a {
        take(bytes, 4)?;
    }
    let header = take(bytes, 10)?;
    let stride = usize::from(be16(header, 0)? & 0x3fff);
    let side = |at| -> Result<u32> {
        let end = i32::from(be16(header, at + 4)? as i16);
        u32::try_from(end - i32::from(be16(header, at)? as i16)).map_err(invalid)
    };
    let (w, h) = (side(4)?, side(2)?);
    check(limits, w, h)?;
    let mut palette = [Rgb([0; 3]); 256];
    palette[0] = Rgb([255; 3]);
    let (bits, pack, components) = if header[0] & 128 != 0 {
        let pix = take(bytes, 36)?;
        let bits = usize::from(be16(pix, 18)?);
        if bits <= 8 {
            let table = take(bytes, 8)?;
            let n = usize::from(be16(table, 6)?) + 1;
            if n > 256 {
                return Err(invalid("oversized QuickDraw palette"));
            }
            for i in 0..n {
                let e = take(bytes, 8)?;
                let idx = if table[4] & 0x80 != 0 {
                    i
                } else {
                    usize::from(be16(e, 0)?)
                };
                *palette
                    .get_mut(idx)
                    .ok_or_else(|| invalid("invalid QuickDraw colour index"))? =
                    Rgb([e[2], e[4], e[6]]);
            }
        }
        (bits, be16(pix, 2)?, usize::from(be16(pix, 20)?))
    } else {
        (1, 0, 1)
    };
    if !matches!(bits, 1 | 2 | 4 | 8 | 16 | 32)
        || stride * 8 < w as usize * bits
        || (bits == 32 && !matches!(components, 3 | 4))
    {
        return Err(invalid("invalid PICT depth or row size"));
    }
    let transfer = take(bytes, 18)?;
    if transfer[..8] != header[2..] || !matches!(be16(transfer, 16)?, 0 | 64) {
        return Err(invalid("unsupported PICT crop or transfer mode"));
    }
    let packed = op != 0x90 && stride >= 8 && !matches!(pack, 1 | 2);
    let planar = bits == 32 && packed;
    let len = if planar {
        w as usize * components
    } else if pack == 2 {
        w as usize * 3
    } else {
        stride
    };
    if pack == 2 && bits != 32 {
        return Err(invalid("invalid PICT packing"));
    }
    // QuickDraw uses a word count for rows over 250 bytes. Some
    // writers use a word for smaller rows too. Zero is not a possible
    // encoded byte count for a nonempty row.
    let long_counts = stride > 250 || bytes.first() == Some(&0);
    let mut row = vec![0; len];
    let mut image = RgbImage::new(w, h);
    for dest in image.rows_mut() {
        if packed {
            let n = if long_counts {
                usize::from(be16(take(bytes, 2)?, 0)?)
            } else {
                usize::from(take(bytes, 1)?[0])
            };
            unpack(take(bytes, n)?, &mut row, if bits == 16 { 2 } else { 1 })?;
        } else {
            row.copy_from_slice(take(bytes, len)?);
        }
        for (x, p) in dest.enumerate() {
            *p = match bits {
                16 => {
                    let n = be16(&row, x * 2)?;
                    Rgb([10, 5, 0].map(|k| (((n >> k) & 31) * 255 / 31) as u8))
                }
                32 if planar => Rgb([3, 2, 1].map(|k| row[(components - k) * w as usize + x])),
                32 => {
                    let end = (x + 1) * if pack == 2 { 3 } else { 4 };
                    Rgb(row[end - 3..end].try_into().unwrap())
                }
                _ => palette[sample(&row, x, bits)],
            }
        }
    }
    Ok(image.into())
}
