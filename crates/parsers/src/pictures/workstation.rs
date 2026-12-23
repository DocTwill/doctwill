//! Small formats of workstations, phones and web pages of the nineties, which archives still hold:
//! SGI, Sun raster, XBM, XPM, XWD, WBMP, and QOI and PFM of today. Each header is checked before
//! memory is taken, and a file that ends early is an error.
use super::{be16, be32, check, le32};
use doctwill_core::{Limits, Result, invalid};
use image::{DynamicImage, GrayImage, Luma, Rgb, RgbImage, Rgba, RgbaImage};
use std::{collections::HashMap, str};

fn short() -> doctwill_core::Error {
    invalid("the data ends early")
}

/// The next `n` bytes, which `bytes` then no longer holds.
pub(super) fn take<'a>(bytes: &mut &'a [u8], n: usize) -> Result<&'a [u8]> {
    let (part, rest) = bytes.split_at_checked(n).ok_or_else(short)?;
    *bytes = rest;
    Ok(part)
}

/// A picture from its samples, one byte each, row after row.
pub(super) fn from_bytes(w: u32, h: u32, channels: usize, data: Vec<u8>) -> Result<DynamicImage> {
    match channels {
        1 => GrayImage::from_raw(w, h, data).map(DynamicImage::ImageLuma8),
        2 => image::GrayAlphaImage::from_raw(w, h, data).map(DynamicImage::ImageLumaA8),
        3 => RgbImage::from_raw(w, h, data).map(DynamicImage::ImageRgb8),
        _ => RgbaImage::from_raw(w, h, data).map(DynamicImage::ImageRgba8),
    }
    .ok_or_else(short)
}

/// SGI, or IRIS RGB: the planes one after the other, each from the lowest row to the highest.
pub(super) fn sgi(bytes: &[u8], limits: &Limits) -> Result<DynamicImage> {
    let head = bytes.get(..512).ok_or_else(short)?;
    let (packed, size) = (head[2] == 1, usize::from(head[3]));
    let dimensions = be16(head, 4)?;
    let w = u32::from(be16(head, 6)?);
    let h = if dimensions == 1 { 1 } else { be16(head, 8)? };
    let planes = if dimensions == 3 { be16(head, 10)? } else { 1 };
    let h = u32::from(h);
    check(limits, w, h)?;
    if !matches!(size, 1 | 2) || planes == 0 {
        return Err(invalid("bad SGI header"));
    }
    // Further planes have no meaning of their own.
    let channels = usize::from(planes).min(4);
    let (wide, high) = (w as usize, h as usize);
    let mut out = vec![0; wide * high * channels];
    let mut spent = 0;
    for plane in 0..channels {
        for y in 0..high {
            let row = plane * high + y;
            let to = &mut out[(high - 1 - y) * wide * channels + plane..];
            let mut to = to.iter_mut().step_by(channels).take(wide);
            if !packed {
                let line = bytes.get(512 + row * wide * size..).ok_or_else(short)?;
                let line = line.get(..wide * size).ok_or_else(short)?;
                to.zip(line.iter().step_by(size))
                    .for_each(|(to, v)| *to = *v);
                continue;
            }
            let rows = high * usize::from(planes);
            let start = be32(bytes, 512 + 4 * row)? as usize;
            let length = be32(bytes, 512 + 4 * (rows + row))? as usize;
            let line = bytes.get(start..).ok_or_else(short)?;
            let mut line = &line[..length.min(line.len())];
            // Rows may share their data, but no more than a picture of its own would hold.
            spent += line.len();
            if spent > 4 * bytes.len() + 1024 {
                return Err(invalid("SGI rows that lie over each other"));
            }
            loop {
                let code = take(&mut line, size)?[size - 1];
                let count = usize::from(code & 127);
                if count == 0 {
                    break;
                }
                if code & 128 != 0 {
                    let part = take(&mut line, count * size)?;
                    for v in part.iter().step_by(size) {
                        *to.next().ok_or_else(|| invalid("an SGI row is too long"))? = *v;
                    }
                } else {
                    let v = take(&mut line, size)?[0];
                    for _ in 0..count {
                        *to.next().ok_or_else(|| invalid("an SGI row is too long"))? = v;
                    }
                }
                if to.len() == 0 {
                    break;
                }
            }
        }
    }
    from_bytes(w, h, channels, out)
}

/// Sun raster files: rows of even length, maybe with runs behind the byte 128.
pub(super) fn sun(bytes: &[u8], limits: &Limits) -> Result<DynamicImage> {
    let field = |i: usize| be32(bytes, 4 * i);
    let (w, h, depth) = (field(1)?, field(2)?, field(3)? as usize);
    let (kind, coloured, size) = (field(5)?, field(6)?, field(7)? as usize);
    check(limits, w, h)?;
    if !matches!(depth, 1 | 4 | 8 | 24 | 32) || kind > 3 || coloured > 2 {
        return Err(invalid("unsupported Sun raster kind"));
    }
    let mut rest = bytes.get(32..).ok_or_else(short)?;
    let colours = take(&mut rest, size)?;
    let stride = (w as usize * depth).div_ceil(16) * 2;
    let mut unpacked;
    let data = if kind == 2 {
        unpacked = Vec::with_capacity(stride * h as usize);
        while unpacked.len() < stride * h as usize {
            match take(&mut rest, 1)?[0] {
                128 => match take(&mut rest, 1)?[0] {
                    0 => unpacked.push(128),
                    count => {
                        let value = take(&mut rest, 1)?[0];
                        unpacked.extend(std::iter::repeat_n(value, usize::from(count) + 1));
                    }
                },
                value => unpacked.push(value),
            }
        }
        &unpacked[..]
    } else {
        rest.get(..stride * h as usize).ok_or_else(short)?
    };
    let third = colours.len() / 3;
    let colour = |i: usize| {
        if coloured == 1 && i < third {
            Rgb([0, 1, 2].map(|c| colours[c * third + i]))
        } else if depth == 1 {
            Rgb([if i == 0 { 255 } else { 0 }; 3])
        } else {
            Rgb([(i * 255 / ((1 << depth) - 1)) as u8; 3])
        }
    };
    Ok(RgbImage::from_fn(w, h, |x, y| {
        let row = &data[y as usize * stride..];
        let x = x as usize;
        match depth {
            1 => colour(usize::from(row[x / 8] >> (7 - x % 8) & 1)),
            4 => colour(usize::from(row[x / 2] >> (4 * (1 - x % 2)) & 15)),
            8 => colour(usize::from(row[x])),
            _ => {
                let at = x * depth / 8 + depth / 8 - 3;
                let [a, b, c] = [row[at], row[at + 1], row[at + 2]];
                Rgb(if kind == 3 { [a, b, c] } else { [c, b, a] })
            }
        }
    })
    .into())
}

/// Wireless bitmap: type 0, sizes in groups of seven bits, and a one for each white pixel.
pub(super) fn wbmp_size(bytes: &[u8]) -> Option<(u32, u32, &[u8])> {
    let mut rest = bytes.strip_prefix(&[0, 0])?;
    let mut number = || {
        let mut value = 0u32;
        for _ in 0..3 {
            let (&byte, tail) = rest.split_first()?;
            rest = tail;
            value = value << 7 | u32::from(byte & 127);
            if byte < 128 {
                return Some(value).filter(|&n| n > 0);
            }
        }
        None
    };
    let (w, h) = (number()?, number()?);
    // There is no other signature, so the size has to be right.
    let size = u64::from(w.div_ceil(8)) * u64::from(h);
    (size == rest.len() as u64 && size >= 8).then_some((w, h, rest))
}

pub(super) fn wbmp(bytes: &[u8], limits: &Limits) -> Result<DynamicImage> {
    let (w, h, rows) = wbmp_size(bytes).ok_or_else(short)?;
    check(limits, w, h)?;
    let stride = w.div_ceil(8) as usize;
    let bit = |x: u32, y: u32| rows[y as usize * stride + x as usize / 8] >> (7 - x % 8) & 1;
    Ok(GrayImage::from_fn(w, h, |x, y| Luma([255 * bit(x, y)])).into())
}

/// The numbers in the braces of an XBM file and its size. The file is a piece of a C program:
/// `#define NAME_width 16`, `#define NAME_height 16`, `static char NAME_bits[] = { 0x00, … };`
pub(super) fn xbm_head(bytes: &[u8]) -> Option<(u32, u32, usize)> {
    let head = &bytes[..bytes.len().min(4096)];
    let open = memchr::memchr(b'{', head)?;
    let text = str::from_utf8(&head[..open]).ok()?;
    if !text.trim_start().starts_with(['#', '/']) || !text.contains("_bits") {
        return None;
    }
    let side = |name: &str| {
        text.lines().find_map(|line| {
            let mut words = line.strip_prefix("#define")?.split_whitespace();
            words.next().filter(|word| word.ends_with(name))?;
            words.next()?.parse::<u32>().ok().filter(|&n| n > 0)
        })
    };
    Some((side("_width")?, side("_height")?, open + 1))
}

pub(super) fn xbm(bytes: &[u8], limits: &Limits) -> Result<DynamicImage> {
    let (w, h, start) = xbm_head(bytes).ok_or_else(|| invalid("bad XBM header"))?;
    check(limits, w, h)?;
    // XBM of X10 has words of 16 bits.
    let head = str::from_utf8(&bytes[..start]).unwrap_or_default();
    let wide = head.contains("short");
    let mut data = Vec::new();
    let body = &bytes[start..];
    let end = memchr::memchr(b'}', body).unwrap_or(body.len());
    for word in body[..end].split(|&b| b == b',') {
        let word = str::from_utf8(word.trim_ascii()).map_err(invalid)?;
        if word.is_empty() {
            continue;
        }
        let digits = word.strip_prefix("0x").or(word.strip_prefix("0X"));
        let value = digits.map_or_else(|| word.parse(), |d| u16::from_str_radix(d, 16));
        let value = value.map_err(invalid)?.to_le_bytes();
        data.extend_from_slice(&value[..1 + usize::from(wide)]);
    }
    let stride = if wide {
        w.div_ceil(16) * 2
    } else {
        w.div_ceil(8)
    } as usize;
    if data.len() < stride * h as usize {
        return Err(short());
    }
    Ok(GrayImage::from_fn(w, h, |x, y| {
        let byte = data[y as usize * stride + x as usize / 8];
        Luma([if byte >> (x % 8) & 1 == 1 { 0 } else { 255 }])
    })
    .into())
}

/// The strings of an XPM file, without what a C program says around them.
fn strings(bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut rest = bytes;
    std::iter::from_fn(move || {
        loop {
            let at = memchr::memchr2(b'"', b'/', rest)?;
            let tail = &rest[at..];
            if tail.starts_with(b"/*") {
                rest = &tail[memchr::memmem::find(tail, b"*/")? + 2..];
                continue;
            }
            if tail[0] == b'/' {
                rest = &tail[1..];
                continue;
            }
            let end = 1 + memchr::memchr(b'"', &tail[1..])?;
            rest = &tail[end + 1..];
            return Some(&tail[1..end]);
        }
    })
}

pub(super) fn is_xpm(bytes: &[u8]) -> bool {
    let start = bytes.trim_ascii_start();
    start.starts_with(b"! XPM2") || start.starts_with(b"/* XPM */")
}

pub(super) fn xpm(bytes: &[u8], limits: &Limits) -> Result<DynamicImage> {
    let bad = || invalid("bad XPM header");
    let bytes = bytes.trim_ascii_start();
    let mut lines: Box<dyn Iterator<Item = &[u8]>> = if bytes.starts_with(b"! XPM2") {
        let lines = bytes.split(|&b| b == b'\n').skip(1);
        Box::new(lines.map(|line| line.strip_suffix(b"\r").unwrap_or(line)))
    } else {
        Box::new(strings(&bytes[9..]))
    };
    let head = str::from_utf8(lines.next().ok_or_else(bad)?).map_err(invalid)?;
    let numbers: Vec<u32> = head
        .split_whitespace()
        .map_while(|n| n.parse().ok())
        .collect();
    let &[w, h, count, size, ..] = &numbers[..] else {
        return Err(bad());
    };
    check(limits, w, h)?;
    let size = size as usize;
    if !(1..=8).contains(&size) || count == 0 || count as usize > bytes.len() {
        return Err(bad());
    }
    let mut colours = HashMap::new();
    for _ in 0..count {
        let line = lines.next().ok_or_else(short)?;
        let (key, said) = line.split_at_checked(size).ok_or_else(bad)?;
        let said = str::from_utf8(said).map_err(invalid)?;
        colours.insert(key, xpm_colour(said));
    }
    let mut image = RgbaImage::new(w, h);
    for row in image.rows_mut() {
        let line = lines.next().ok_or_else(short)?;
        let mut keys = line.chunks_exact(size);
        for pixel in row {
            let key = keys.next().ok_or_else(short)?;
            *pixel = Rgba(
                *colours
                    .get(key)
                    .ok_or_else(|| invalid("an XPM colour is missing"))?,
            );
        }
    }
    Ok(image.into())
}

/// The colour of `s NAME c #RRGGBB m white`: the one for screens with colours, if there is one.
fn xpm_colour(said: &str) -> [u8; 4] {
    let mut found: Option<(u8, String)> = None;
    let mut key = None;
    for word in said.split_whitespace() {
        let rank = match word {
            "c" => 4,
            "g" => 3,
            "g4" => 2,
            "m" => 1,
            "s" => 0,
            _ => {
                let rank = key.unwrap_or(0);
                match &mut found {
                    // A name may have several words: `dark sea green`.
                    Some((best, name)) if *best == rank => name.push_str(word),
                    Some((best, _)) if *best > rank => (),
                    _ => found = Some((rank, word.into())),
                }
                continue;
            }
        };
        key = Some(rank);
    }
    found.map_or([0, 0, 0, 255], |(_, name)| colour_name(&name))
}

/// A colour of X11 by its name or number.
fn colour_name(name: &str) -> [u8; 4] {
    let name = name.to_ascii_lowercase();
    if name == "none" {
        return [255, 255, 255, 0];
    }
    if let Some(digits) = name.strip_prefix('#') {
        let each = digits.len() / 3;
        let part = |i: usize| {
            let part = digits.get(i * each..(i + 1) * each)?;
            let value = u32::from_str_radix(part, 16).ok()?;
            Some((value * 255 / ((1u32 << (4 * each)) - 1)) as u8)
        };
        if (1..=4).contains(&each)
            && let (Some(r), Some(g), Some(b)) = (part(0), part(1), part(2))
        {
            return [r, g, b, 255];
        }
        return [0, 0, 0, 255];
    }
    // `gray50` is a share of white, and `blue3` a darker blue.
    let (word, number) = name.split_at(name.trim_end_matches(|c: char| c.is_ascii_digit()).len());
    let number = number.parse::<u32>().ok();
    if let ("gray" | "grey", Some(share)) = (word, number) {
        let value = ((share.min(100) * 255 + 50) / 100) as u8;
        return [value, value, value, 255];
    }
    let [r, g, b] = match word {
        // Four names mean something else on web pages.
        "gray" | "grey" => [190; 3],
        "green" => [0, 255, 0],
        "maroon" => [176, 48, 96],
        "purple" => [160, 32, 240],
        _ => word
            .parse::<svgtypes::Color>()
            .map_or([0; 3], |c| [c.red, c.green, c.blue]),
    };
    let share = match number {
        Some(2) => 932,
        Some(3) => 804,
        Some(4) => 548,
        _ => 1000,
    };
    let [r, g, b] = [r, g, b].map(|v| (u32::from(v) * share / 1000) as u8);
    [r, g, b, 255]
}

/// X window dumps: a header of 100 bytes or more, colours, and an image as the server keeps it.
pub(super) fn is_xwd(bytes: &[u8]) -> bool {
    [be32(bytes, 4).ok(), le32(bytes, 4)].contains(&Some(7)) && xwd_fields(bytes).is_some()
}

/// The 25 numbers of the header, if they are possible ones.
fn xwd_fields(bytes: &[u8]) -> Option<[u32; 25]> {
    let big = be32(bytes, 4).ok()? == 7;
    let mut fields = [0; 25];
    for (i, field) in fields.iter_mut().enumerate() {
        *field = if big {
            be32(bytes, 4 * i).ok()?
        } else {
            le32(bytes, 4 * i)?
        };
    }
    let fine = fields[1] == 7
        && (100..=65536).contains(&fields[0])
        && fields[2] <= 2
        && (1..=32).contains(&fields[3])
        && fields[7] <= 1
        && matches!(fields[8], 8 | 16 | 32)
        && fields[9] <= 1
        && matches!(fields[11], 1 | 4 | 8 | 16 | 24 | 32)
        && fields[13] <= 5
        && fields[19] <= 65536;
    fine.then_some(fields)
}

pub(super) fn xwd(bytes: &[u8], limits: &Limits) -> Result<DynamicImage> {
    let fields = xwd_fields(bytes).ok_or_else(|| invalid("bad XWD header"))?;
    let big = be32(bytes, 4)? == 7;
    let [
        size,
        _,
        format,
        depth,
        w,
        h,
        _,
        high_first,
        unit,
        high_bit,
        _,
        bits,
        stride,
        ..,
    ] = fields;
    let (kind, masks, count) = (fields[13], [fields[14], fields[15], fields[16]], fields[19]);
    check(limits, w, h)?;
    let mut rest = bytes.get(size as usize..).ok_or_else(short)?;
    let mut colours = HashMap::new();
    for entry in take(&mut rest, 12 * count as usize)?.as_chunks::<12>().0 {
        let number = if big {
            be32(entry, 0)?
        } else {
            le32(entry, 0).unwrap_or(0)
        };
        let part = |at: usize| entry[at + usize::from(!big)];
        colours.insert(number, Rgb([part(4), part(6), part(8)]));
    }
    let stride = stride as usize;
    let planes = if format == 2 { 1 } else { depth as usize };
    if stride * 8 < w as usize * if format == 2 { bits as usize } else { 1 } {
        return Err(invalid("bad XWD row size"));
    }
    let rows = rest.get(..stride * h as usize * planes).ok_or_else(short)?;
    // Where a unit of pixels is written with its low byte first, a bit stands in another byte.
    let unit = unit as usize / 8;
    let turn = (high_first == 0) != (high_bit == 0) && unit > 1;
    let bit = |plane: usize, x: usize, y: usize| {
        let mut at = x / 8;
        if turn {
            at = at / unit * unit + unit - 1 - at % unit;
        }
        let byte = rows[(plane * h as usize + y) * stride + at];
        u32::from(if high_bit == 1 {
            byte >> (7 - x % 8) & 1
        } else {
            byte >> (x % 8) & 1
        })
    };
    let pixel = |x: usize, y: usize| -> u32 {
        if format != 2 || bits == 1 {
            return (0..planes).fold(0, |value, plane| value << 1 | bit(plane, x, y));
        }
        let row = &rows[y * stride..][..stride];
        if bits == 4 {
            let high = x.is_multiple_of(2) == (high_bit == 1);
            return u32::from(if high {
                row[x / 2] >> 4
            } else {
                row[x / 2] & 15
            });
        }
        let size = bits as usize / 8;
        let part = &row[x * size..][..size];
        let join = |value: u32, &byte: &u8| value << 8 | u32::from(byte);
        if high_first == 1 {
            part.iter().fold(0, join)
        } else {
            part.iter().rev().fold(0, join)
        }
    };
    let direct = kind >= 4 && masks.iter().all(|&m| m != 0);
    Ok(RgbImage::from_fn(w, h, |x, y| {
        let value = pixel(x as usize, y as usize);
        if direct {
            return Rgb(masks.map(|mask| {
                let top = mask >> mask.trailing_zeros();
                (u64::from((value & mask) >> mask.trailing_zeros()) * 255 / u64::from(top)) as u8
            }));
        }
        colours.get(&value).copied().unwrap_or_else(|| {
            // A screen of one bit shows a zero as white.
            let value = if depth == 1 { value ^ 1 } else { value };
            let top = (1u64 << depth) - 1;
            Rgb([(u64::from(value).min(top) * 255 / top) as u8; 3])
        })
    })
    .into())
}

/// The Quite OK Image format, version 1.0.
pub(super) fn qoi(bytes: &[u8], limits: &Limits) -> Result<DynamicImage> {
    let (w, h) = (be32(bytes, 4)?, be32(bytes, 8)?);
    check(limits, w, h)?;
    let channels = usize::from(*bytes.get(12).ok_or_else(short)?);
    if !matches!(channels, 3 | 4) {
        return Err(invalid("bad QOI header"));
    }
    let mut rest = bytes.get(14..).ok_or_else(short)?;
    let (mut seen, mut pixel) = ([[0u8; 4]; 64], [0, 0, 0, 255u8]);
    let mut run = 0;
    let size = w as usize * h as usize * channels;
    let mut out = Vec::with_capacity(size);
    while out.len() < size {
        if run > 0 {
            run -= 1;
        } else {
            let code = take(&mut rest, 1)?[0];
            match code {
                254 => pixel[..3].copy_from_slice(take(&mut rest, 3)?),
                255 => pixel.copy_from_slice(take(&mut rest, 4)?),
                0..=63 => pixel = seen[usize::from(code)],
                64..=127 => {
                    for (value, shift) in pixel.iter_mut().zip([4, 2, 0]) {
                        *value = value.wrapping_add(code >> shift & 3).wrapping_sub(2);
                    }
                }
                128..=191 => {
                    let green = (code & 63).wrapping_sub(32);
                    let more = take(&mut rest, 1)?[0];
                    let other = |v: u8| green.wrapping_add(v).wrapping_sub(8);
                    for (value, step) in
                        pixel
                            .iter_mut()
                            .zip([other(more >> 4), green, other(more & 15)])
                    {
                        *value = value.wrapping_add(step);
                    }
                }
                _ => run = code & 63,
            }
            let place = pixel.iter().zip([3, 5, 7, 11]);
            let place: usize = place.map(|(&v, factor)| usize::from(v) * factor).sum();
            seen[place % 64] = pixel;
        }
        out.extend_from_slice(&pixel[..channels]);
    }
    from_bytes(w, h, channels, out)
}

/// The size of a portable float map, its channels, bytes a sample, their scale and its rows.
pub(super) struct Floats<'a> {
    pub width: u32,
    pub height: u32,
    pub channels: usize,
    pub half: bool,
    pub little: bool,
    pub rows: &'a [u8],
}

/// `PF`, `Pf` and, with numbers of 16 bits, `PH` and `Ph`: a header in text, then rows from the lowest.
pub(super) fn floats(bytes: &[u8]) -> Option<Floats<'_>> {
    let (kind, _) = bytes.split_first_chunk::<2>()?;
    let (channels, half) = match kind {
        b"PF" => (3, false),
        b"Pf" => (1, false),
        b"PH" => (3, true),
        b"Ph" => (1, true),
        _ => return None,
    };
    let mut at = 2;
    let mut word = || {
        let start = at
            + bytes
                .get(at..)?
                .iter()
                .take(64)
                .position(|b| !b.is_ascii_whitespace())?;
        let size = bytes[start..]
            .iter()
            .take(32)
            .position(u8::is_ascii_whitespace)?;
        at = start + size;
        str::from_utf8(&bytes[start..at]).ok()
    };
    let (w, h) = (word()?.parse::<u32>().ok()?, word()?.parse::<u32>().ok()?);
    let scale = word()?
        .parse::<f32>()
        .ok()
        .filter(|v| v.is_finite() && *v != 0.)?;
    let size = if half { 2 } else { 4 };
    let need = u64::from(w) * u64::from(h) * channels as u64 * size;
    let rows = bytes.get(at + 1..)?.get(..usize::try_from(need).ok()?)?;
    (need > 0).then_some(Floats {
        width: w,
        height: h,
        channels,
        half,
        little: scale < 0.,
        rows,
    })
}
