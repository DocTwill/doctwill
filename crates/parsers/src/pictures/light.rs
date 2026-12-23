//! Pictures whose samples are amounts of light or measurements, not steps between black and white:
//! OpenEXR, Radiance HDR, portable float maps, film scans (DPX, Cineon) and FITS. A screen shows
//! less than they hold, so each reader ends with the steps of an ordinary picture.
use super::{be16, be32, check, tiff::half, workstation};
use doctwill_core::{Error, Limits, Result, invalid};
use image::{DynamicImage, RgbaImage};
use std::{io::Cursor, str};

fn short() -> Error {
    invalid("the data ends early")
}

/// An amount of light between 0 and 1 as a step of sRGB, IEC 61966-2-1.
pub(super) fn shown(light: f32) -> u8 {
    let v = light.clamp(0., 1.);
    let v = if v <= 0.003_130_8 {
        12.92 * v
    } else {
        1.055 * v.powf(1. / 2.4) - 0.055
    };
    (v * 255. + 0.5) as u8
}

/// Amounts of light, four numbers a pixel, as an ordinary picture. White is 1, and what is up to
/// there comes out as every other program shows it. Where more than one pixel in a hundred is
/// brighter, the whole range is brought together as Reinhard and others describe it in
/// "Photographic tone reproduction for digital images" (2002): the middle of the picture becomes a
/// middle grey, its brightest point white. A picture that never reaches a quarter of white has a
/// unit of its own and is stretched.
fn developed(w: u32, h: u32, mut data: Vec<f32>) -> Result<DynamicImage> {
    let sane = |v: f32| {
        if v.is_nan() { 0. } else { v.clamp(0., 1e9) }
    };
    data.iter_mut().for_each(|v| *v = sane(*v));
    let pixels = data.as_chunks_mut::<4>().0;
    let step = pixels.len().div_ceil(1 << 20).max(1);
    let bright = |p: &[f32; 4]| p[0].max(p[1]).max(p[2]);
    let mut sample: Vec<f32> = pixels.iter().step_by(step).map(bright).collect();
    let peak = pixels.iter().map(bright).fold(0., f32::max);
    let place = sample.len() * 99 / 100;
    let common = *sample.select_nth_unstable_by(place, f32::total_cmp).1;
    if common > 1.001 {
        let weight = |p: &[f32; 4]| 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2];
        let logs = pixels.iter().step_by(step).map(|p| (weight(p) + 1e-6).ln());
        let middle = (logs.map(f64::from).sum::<f64>() / sample.len() as f64).exp() as f32;
        let scale = 0.18 / middle.max(1e-6);
        let white = (peak * scale).max(1e-6);
        for p in pixels.iter_mut() {
            let light = weight(p) * scale;
            let to = light * (1. + light / (white * white)) / (1. + light);
            let factor = if light > 0. { scale * to / light } else { 0. };
            p[..3].iter_mut().for_each(|v| *v *= factor);
        }
    } else if peak > 0. && peak < 0.25 {
        for p in pixels.iter_mut() {
            p[..3].iter_mut().for_each(|v| *v /= peak);
        }
    }
    let out = pixels.iter().flat_map(|p| {
        let cover = p[3].min(1.);
        [
            shown(p[0]),
            shown(p[1]),
            shown(p[2]),
            (cover * 255. + 0.5) as u8,
        ]
    });
    RgbaImage::from_raw(w, h, out.collect())
        .map(DynamicImage::ImageRgba8)
        .ok_or_else(short)
}

/// Measurements from the lowest to the highest as greys, or as they are if they lie between 0 and 1.
fn measured(w: u32, h: u32, channels: usize, data: &[f32]) -> Result<DynamicImage> {
    let known = || data.iter().copied().filter(|v| v.is_finite());
    let (low, high) = known().fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(v), b.max(v)));
    let (low, high) = if low >= 0. && high <= 1. {
        (0., 1.)
    } else {
        (low, high)
    };
    let span = (high - low).max(f32::MIN_POSITIVE);
    let step = |v: &f32| ((v - low) / span * 255. + 0.5).clamp(0., 255.) as u8;
    workstation::from_bytes(w, h, channels, data.iter().map(step).collect())
}

/// Whether a header of lines ends with an empty one, and the size of a picture stands behind it.
pub(super) fn is_hdr(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(64 << 10)];
    let known = head.starts_with(b"#?RADIANCE") || head.starts_with(b"#?RGBE");
    known
        && memchr::memmem::find(head, b"\n\n")
            .is_some_and(|at| matches!(head.get(at + 2..at + 4), Some([b'+' | b'-', b'X' | b'Y'])))
}

/// Radiance: a header in text, then rows of three fractions and an exponent, mostly in runs.
pub(super) fn hdr(bytes: &[u8], limits: &Limits) -> Result<DynamicImage> {
    let bad = || invalid("bad Radiance header");
    let mut rest = bytes;
    let mut line = || -> Result<&str> {
        let end = memchr::memchr(b'\n', &rest[..rest.len().min(4096)]).ok_or_else(bad)?;
        let (line, tail) = rest.split_at(end);
        rest = &tail[1..];
        Ok(str::from_utf8(line).unwrap_or("?").trim_end())
    };
    let (mut other_colours, mut gamma) = (false, 1.);
    for i in 0.. {
        let said = line()?;
        if said.is_empty() {
            break;
        }
        other_colours |= said.starts_with("FORMAT=32-bit_rle_xyze");
        // Some programs keep the steps of a screen and say so.
        if let Some(value) = said.strip_prefix("GAMMA=") {
            gamma = value.trim().parse().unwrap_or(1f32);
        }
        if i > 1000 {
            return Err(bad());
        }
    }
    let open = (0.3..0.9).contains(&gamma);
    // The first side is the one that runs slower.
    let words: Vec<&str> = line()?.split_whitespace().collect();
    let &[slow, rows, fast, columns] = &words[..] else {
        return Err(bad());
    };
    let (rows, columns) = (rows.parse::<u32>(), columns.parse::<u32>());
    let (rows, columns) = (rows.map_err(invalid)?, columns.map_err(invalid)?);
    let turned = slow.ends_with('X');
    let (w, h) = if turned {
        (rows, columns)
    } else {
        (columns, rows)
    };
    check(limits, w, h)?;
    let (rows, columns) = (rows as usize, columns as usize);
    let mut out = vec![0f32; rows * columns * 4];
    let mut row = vec![[0u8; 4]; columns];
    for y in 0..rows {
        radiance_row(&mut rest, &mut row)?;
        for (x, &[r, g, b, exponent]) in row.iter().enumerate() {
            let size = if exponent == 0 {
                0.
            } else {
                2f32.powi(i32::from(exponent) - 136)
            };
            let mut light = [r, g, b].map(|v| f32::from(v) * size);
            if open {
                light = light.map(|v| v.powf(1. / gamma));
            }
            if other_colours {
                let [x, y, z] = light;
                light = [
                    3.240_5 * x - 1.537_1 * y - 0.498_5 * z,
                    -0.969_3 * x + 1.876 * y + 0.041_6 * z,
                    0.055_6 * x - 0.204 * y + 1.057_2 * z,
                ];
            }
            // Down and right are the usual directions: `-Y 480 +X 640`.
            let y = if slow.starts_with(if turned { '-' } else { '+' }) {
                rows - 1 - y
            } else {
                y
            };
            let x = if fast.starts_with(if turned { '+' } else { '-' }) {
                columns - 1 - x
            } else {
                x
            };
            let at = if turned {
                x * rows + y
            } else {
                y * columns + x
            };
            out[at * 4..][..4].copy_from_slice(&[light[0], light[1], light[2], 1.]);
        }
    }
    developed(w, h, out)
}

fn radiance_row(rest: &mut &[u8], row: &mut [[u8; 4]]) -> Result<()> {
    let head = *rest.first_chunk::<4>().ok_or_else(short)?;
    let size = usize::from(head[2]) << 8 | usize::from(head[3]);
    if head[..2] == [2, 2] && size == row.len() && (8..32768).contains(&size) {
        *rest = &rest[4..];
        for part in 0..4 {
            let mut x = 0;
            while x < size {
                let count = usize::from(workstation::take(rest, 1)?[0]);
                let (count, same) = if count > 128 {
                    (count - 128, true)
                } else {
                    (count, false)
                };
                let to = row
                    .get_mut(x..x + count)
                    .filter(|to| !to.is_empty())
                    .ok_or_else(|| invalid("a Radiance row is too long"))?;
                let from = workstation::take(rest, if same { 1 } else { count })?;
                for (i, pixel) in to.iter_mut().enumerate() {
                    pixel[part] = from[if same { 0 } else { i }];
                }
                x += count;
            }
        }
        return Ok(());
    }
    // The older way: pixels as they are, and `1 1 1 n` for the last one n times more.
    let (mut x, mut shift) = (0, 0);
    while x < row.len() {
        let pixel = *workstation::take(rest, 4)?.first_chunk::<4>().unwrap();
        if pixel[..3] == [1, 1, 1] && x > 0 && shift < 24 {
            let count = usize::from(pixel[3]) << shift;
            let end = (x + count).min(row.len());
            let last = row[x - 1];
            row[x..end].fill(last);
            x = end;
            shift += 8;
        } else {
            row[x] = pixel;
            x += 1;
            shift = 0;
        }
    }
    Ok(())
}

/// Portable float maps. Programs write the steps of ordinary pictures into them as well as light.
pub(super) fn floats(map: &workstation::Floats, limits: &Limits) -> Result<DynamicImage> {
    let (w, h) = (map.width, map.height);
    check(limits, w, h)?;
    let size = if map.half { 2 } else { 4 };
    let value = |b: &[u8]| match (map.half, map.little) {
        (true, true) => half(u16::from_le_bytes([b[0], b[1]])),
        (true, false) => half(u16::from_be_bytes([b[0], b[1]])),
        (false, true) => f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
        (false, false) => f32::from_be_bytes([b[0], b[1], b[2], b[3]]),
    };
    let rows = map.rows.chunks_exact(w as usize * map.channels * size);
    let data: Vec<f32> = rows
        .rev()
        .flat_map(|r| r.chunks_exact(size).map(value))
        .collect();
    if map.channels == 1 || data.iter().all(|&v| v <= 1.001) {
        return measured(w, h, map.channels, &data);
    }
    let light = data.as_chunks::<3>().0.iter();
    developed(w, h, light.flat_map(|p| [p[0], p[1], p[2], 1.]).collect())
}

/// OpenEXR: the first layer that has colours, else the first one with a luminance or anything else.
pub(super) fn exr(bytes: &[u8], limits: &Limits) -> Result<DynamicImage> {
    // The names of this crate come first.
    use doctwill_core::Error;
    use exr::prelude::*;
    let meta = MetaData::read_from_buffered(Cursor::new(bytes), false).map_err(invalid)?;
    let mut samples = 0u64;
    let most = (meta.headers.iter()).map(|header| header.channels.list.len());
    if meta.headers.len() > 256 || most.max().unwrap_or(0) > 256 {
        return Err(Error::Unsupported(
            "an OpenEXR picture with hundreds of layers".into(),
        ));
    }
    for header in &meta.headers {
        use exr::compression::Compression::*;
        // The library reads DWA with paler colours than the reference does, and what it makes of the
        // newer kinds is not proven.
        if !matches!(
            header.compression,
            Uncompressed | RLE | ZIP1 | ZIP16 | PIZ | PXR24 | B44 | B44A
        ) {
            let name = header.compression.to_string();
            return Err(Error::Unsupported(format!(
                "an OpenEXR picture with {name}"
            )));
        }
        let size = header.layer_size;
        let side = |n: usize| u32::try_from(n).map_err(invalid);
        check(limits, side(size.width())?, side(size.height())?)?;
        samples = samples.saturating_add(size.area() as u64 * header.channels.list.len() as u64);
    }
    if samples > limits.max_pixels.saturating_mul(8) {
        return Err(Error::Limit("max_pixels", limits.max_pixels as usize));
    }
    let image = read()
        .no_deep_data()
        .largest_resolution_level()
        .all_channels()
        .all_layers()
        .all_attributes()
        .non_parallel()
        .from_buffered(Cursor::new(bytes))
        .map_err(|error| match error {
            exr::error::Error::NotSupported(what) => {
                Error::Unsupported(format!("an OpenEXR picture with {what}"))
            }
            other => invalid(other),
        })?;
    // `diffuse.R` is a channel of a layer inside of a layer.
    let find = |layer: usize, group: &str, name: &str| {
        let list = &image.layer_data[layer].channel_data.list;
        list.iter().position(|channel| {
            let full = channel.name.to_string();
            let (before, last) = full.rsplit_once('.').unwrap_or(("", &full));
            before == group && last.eq_ignore_ascii_case(name)
        })
    };
    let mut choice: Option<(usize, [usize; 3], Option<usize>, bool)> = None;
    for (layer, data) in image.layer_data.iter().enumerate() {
        for channel in &data.channel_data.list {
            let full = channel.name.to_string();
            let group = full.rsplit_once('.').map_or("", |(group, _)| group);
            let named = |name: &str| find(layer, group, name);
            if let (Some(r), Some(g), Some(b)) = (named("R"), named("G"), named("B")) {
                choice = Some((layer, [r, g, b], named("A"), true));
                break;
            }
            if choice.is_none()
                && let Some(y) = named("Y")
            {
                choice = Some((layer, [y; 3], named("A"), true));
            }
        }
        if choice.is_some_and(|(_, [r, g, _], ..)| r != g) {
            break;
        }
    }
    let (layer, colours, alpha, light) = choice.unwrap_or((0, [0; 3], None, false));
    let layer = image.layer_data.get(layer).ok_or_else(short)?;
    let size = layer.size;
    let value = |channel: usize, at: usize| match &layer.channel_data.list[channel].sample_data {
        FlatSamples::F16(v) => v.get(at).map_or(0., |v| v.to_f32()),
        FlatSamples::F32(v) => v.get(at).copied().unwrap_or(0.),
        FlatSamples::U32(v) => v.get(at).map_or(0., |&v| v as f32),
    };
    if layer.channel_data.list.is_empty() {
        return Err(invalid("no OpenEXR channels"));
    }
    // The pixels may be a part of the picture, or stand out of it.
    let window = image.attributes.display_window;
    let place = layer.attributes.layer_position - window.position;
    let inside = place.x() >= 0
        && place.y() >= 0
        && place.x() as usize + size.width() <= window.size.width()
        && place.y() as usize + size.height() <= window.size.height();
    let (whole, place) = match (u32::try_from(window.size.0), u32::try_from(window.size.1)) {
        (Ok(w), Ok(h)) if inside && check(limits, w, h).is_ok() => {
            (window.size, (place.x() as usize, place.y() as usize))
        }
        _ => (size, (0, 0)),
    };
    let (w, h) = (whole.width(), whole.height());
    if !light {
        let mut data = vec![f32::NAN; w * h];
        for y in 0..size.height() {
            for x in 0..size.width() {
                let v = value(0, y * size.width() + x);
                data[(place.1 + y) * w + place.0 + x] = v;
            }
        }
        return measured(w as u32, h as u32, 1, &data);
    }
    let mut data = vec![0f32; w * h * 4];
    for y in 0..size.height() {
        for x in 0..size.width() {
            let from = y * size.width() + x;
            let cover = alpha.map_or(1., |a| value(a, from));
            let to = &mut data[((place.1 + y) * w + place.0 + x) * 4..][..4];
            // The colours are those of the light that comes through the cover.
            let factor = if cover > 0. { 1. / cover } else { 1. };
            for (to, &channel) in to.iter_mut().zip(&colours) {
                *to = value(channel, from) * factor;
            }
            to[3] = cover;
        }
    }
    developed(w as u32, h as u32, data)
}

/// The code of a film scan as light: 95 is black and 685 white, and 500 codes are a density of one.
/// Kodak's rule for its ten bits (Kennel and Snider, "Gray-scale transformations", 1993).
fn from_film(share: f32) -> f32 {
    let open = |code: f32| 10f32.powf((code - 685.) * 0.002 / 0.6);
    (open(share * 1023.) - open(95.)) / (1. - open(95.))
}

/// SMPTE 268M, the format of film scanners. Kodak's Cineon files are read by [`cineon`].
pub(super) fn dpx(bytes: &[u8], limits: &Limits) -> Result<DynamicImage> {
    let little = bytes.starts_with(b"XPDS");
    let long = |at: usize| {
        let value = be32(bytes, at)?;
        Ok::<_, Error>(if little { value.swap_bytes() } else { value })
    };
    let word = |at: usize| {
        let value = be16(bytes, at)?;
        Ok::<_, Error>(if little { value.swap_bytes() } else { value })
    };
    let (w, h) = (long(772)?, long(776)?);
    check(limits, w, h)?;
    let element = bytes.get(800..804).ok_or_else(short)?;
    let (kind, transfer, bits) = (element[0], element[1], u32::from(element[3]));
    let (packing, encoding) = (word(804)?, word(806)?);
    let start = match long(808)? {
        0 | u32::MAX => long(4)?,
        n => n,
    };
    let (channels, order): (usize, &[usize]) = match kind {
        0..=4 | 6 => (1, &[0, 0, 0]),
        50 => (3, &[0, 1, 2]),
        51 => (4, &[0, 1, 2, 3]),
        52 => (4, &[3, 2, 1, 0]),
        102 => (3, &[1, 0, 2]),
        100 => (2, &[1, 0]),
        _ => return Err(Error::Unsupported(format!("a DPX picture of kind {kind}"))),
    };
    if encoding != 0 || word(770)? > 1 && kind < 50 && kind != 6 {
        let what = if encoding != 0 {
            "runs"
        } else {
            "separate planes"
        };
        return Err(Error::Unsupported(format!("a DPX picture with {what}")));
    }
    let data = bytes.get(start as usize..).ok_or_else(short)?;
    let padding = match long(812)? {
        u32::MAX => 0,
        n => n as usize,
    };
    let film = matches!(transfer, 1 | 3) && kind < 100;
    let rows = Rows {
        data,
        bits,
        little,
        packing,
        padding,
    };
    scan(w, h, channels, order, kind, film, &rows)
}

/// How the samples of a film scan stand in its rows.
struct Rows<'a> {
    data: &'a [u8],
    bits: u32,
    little: bool,
    /// 0: one after the other; 1 and 2: filled up to whole words, below or above the samples
    packing: u16,
    padding: usize,
}

impl Rows<'_> {
    fn size(&self, count: usize) -> Option<usize> {
        Some(match (self.bits, self.packing) {
            (8, _) => count,
            (16, _) | (12, 1 | 2) => count * 2,
            (10, 1 | 2) => count.div_ceil(3) * 4,
            (32, _) => count * 4,
            (1 | 10 | 12, 0) => (count * self.bits as usize).div_ceil(32) * 4,
            _ => return None,
        })
    }

    fn long(&self, row: &[u8], i: usize) -> u32 {
        let word = [0, 1, 2, 3].map(|k| row.get(i * 4 + k).copied().unwrap_or(0));
        if self.little {
            u32::from_le_bytes(word)
        } else {
            u32::from_be_bytes(word)
        }
    }

    /// A sample as a share of the largest one.
    fn sample(&self, row: &[u8], i: usize) -> f32 {
        let top = ((1u64 << self.bits.min(31)) - 1) as f32;
        let value = match (self.bits, self.packing) {
            (8, _) => u32::from(row[i]),
            (16, _) | (12, 1 | 2) => {
                let pair = [row[2 * i], row[2 * i + 1]];
                let value = if self.little {
                    u16::from_le_bytes(pair)
                } else {
                    u16::from_be_bytes(pair)
                };
                u32::from(match (self.bits, self.packing) {
                    (12, 1) => value >> 4,
                    (12, _) => value & 0xfff,
                    _ => value,
                })
            }
            (10, 1 | 2) => {
                let shift = 20 - 10 * (i % 3) as u32 + if self.packing == 1 { 2 } else { 0 };
                self.long(row, i / 3) >> shift & 1023
            }
            (32, _) => return f32::from_bits(self.long(row, i)),
            _ => {
                let at = i * self.bits as usize;
                let pair = u64::from(self.long(row, at / 32))
                    | u64::from(self.long(row, at / 32 + 1)) << 32;
                (pair >> (at % 32)) as u32 & ((1 << self.bits) - 1)
            }
        };
        value as f32 / top
    }
}

fn scan(
    w: u32,
    h: u32,
    channels: usize,
    order: &[usize],
    kind: u8,
    film: bool,
    rows: &Rows,
) -> Result<DynamicImage> {
    let unsupported = || Error::Unsupported(format!("a film scan of {} bits", rows.bits));
    let count = w as usize * channels;
    let size = rows.size(count).ok_or_else(unsupported)?;
    // Each row should end on a whole word of 32 bits. Some programs write it otherwise.
    let last = h as usize - 1;
    let strides = [size.next_multiple_of(4) + rows.padding, size + rows.padding];
    let stride = (strides.into_iter())
        .find(|stride| stride.saturating_mul(last).saturating_add(size) <= rows.data.len())
        .ok_or_else(short)?;
    let mut out = Vec::with_capacity(w as usize * h as usize * 4);
    for y in 0..h as usize {
        let row = &rows.data[y * stride..];
        for x in 0..w as usize {
            let part = |c: usize| rows.sample(row, x * channels + c);
            let mut colour = [0f32; 3];
            if kind == 100 {
                // Blue and red differences take turns.
                let pair = x / 2 * 2;
                let other = (pair + 1).min(w as usize - 1);
                colour = [
                    part(1),
                    rows.sample(row, pair * 2),
                    rows.sample(row, other * 2),
                ];
            } else {
                for (to, &from) in colour.iter_mut().zip(order) {
                    *to = part(from);
                }
            }
            if kind >= 100 {
                // ITU-R BT.709 with the range of video
                let light = (colour[0] * 255. - 16.) / 219.;
                let sides = [colour[1], colour[2]].map(|v| (v * 255. - 128.) / 224.);
                colour = [
                    light + 1.5748 * sides[1],
                    light - 0.1873 * sides[0] - 0.4681 * sides[1],
                    light + 1.8556 * sides[0],
                ];
            }
            out.extend(colour.map(|v| {
                if film {
                    shown(from_film(v))
                } else {
                    (v * 255. + 0.5).clamp(0., 255.) as u8
                }
            }));
            out.push(if order.len() == 4 {
                (part(order[3]) * 255. + 0.5) as u8
            } else {
                255
            });
        }
    }
    RgbaImage::from_raw(w, h, out)
        .map(DynamicImage::ImageRgba8)
        .ok_or_else(short)
}

/// Kodak Cineon: ten bits a colour, three colours a word, codes of film density.
pub(super) fn cineon(bytes: &[u8], limits: &Limits) -> Result<DynamicImage> {
    let little = bytes.starts_with(b"\xd7\x5f\x2a\x80");
    let long = |at: usize| {
        let value = be32(bytes, at)?;
        Ok::<_, Error>(if little { value.swap_bytes() } else { value })
    };
    let (w, h) = (long(200)?, long(204)?);
    check(limits, w, h)?;
    let (channels, bits) = (bytes[193], u32::from(bytes[198]));
    let (channels, order): (usize, &[usize]) = match channels {
        1 => (1, &[0, 0, 0]),
        3 => (3, &[0, 1, 2]),
        n => {
            return Err(Error::Unsupported(format!(
                "a Cineon picture of {n} planes"
            )));
        }
    };
    let rows = Rows {
        data: bytes.get(long(4)? as usize..).ok_or_else(short)?,
        bits,
        little,
        packing: 1,
        padding: 0,
    };
    scan(w, h, channels, order, 50, true, &rows)
}

/// FITS, the format of telescopes: cards of 80 letters, then numbers from the lowest row up.
pub(super) fn fits(bytes: &[u8], limits: &Limits) -> Result<DynamicImage> {
    let mut at = 0;
    // The first part may hold nothing but its header.
    for _ in 0..64 {
        let (mut bits, mut sides, mut parts) = (0i64, Vec::new(), 0);
        let (mut scale, mut zero) = (1f64, 0f64);
        let (mut extra, mut groups) = (0i64, 1i64);
        let mut picture = at == 0;
        let mut empty = None;
        let mut ended = false;
        while !ended {
            let block = bytes.get(at..at + 2880).ok_or_else(short)?;
            at += 2880;
            for card in block.as_chunks::<80>().0 {
                let Ok(card) = str::from_utf8(card) else {
                    continue;
                };
                let (name, said) = card.split_at_checked(8).unwrap_or((card, ""));
                let said = said.strip_prefix('=').unwrap_or("");
                let said = said.split('/').next().unwrap_or("").trim();
                let whole = said.parse::<i64>();
                let real = said.replace(['D', 'd'], "E").parse::<f64>();
                match name.trim_end() {
                    "END" => {
                        ended = true;
                        break;
                    }
                    "XTENSION" => picture = said.starts_with("'IMAGE"),
                    "BITPIX" => bits = whole.map_err(invalid)?,
                    "NAXIS" => parts = whole.map_err(invalid)?,
                    "BSCALE" => scale = real.unwrap_or(1.),
                    "BZERO" => zero = real.unwrap_or(0.),
                    "BLANK" => empty = whole.ok(),
                    "PCOUNT" => extra = whole.unwrap_or(0),
                    "GCOUNT" => groups = whole.unwrap_or(1),
                    name if name.starts_with("NAXIS") => {
                        sides.push(whole.map_err(invalid)?.max(0));
                    }
                    _ => (),
                }
            }
            if at > 2880 * 4096 {
                return Err(invalid("a FITS header without end"));
            }
        }
        if !matches!(bits, 8 | 16 | 32 | 64 | -32 | -64) || !(0..=999).contains(&parts) {
            return Err(invalid("bad FITS header"));
        }
        let bytes_each = bits.unsigned_abs() / 8;
        let count = sides
            .iter()
            .try_fold(1i64, |all, side| all.checked_mul(*side));
        let count = count.ok_or_else(|| invalid("bad FITS size"))?;
        let count = if parts == 0 || sides.is_empty() {
            0
        } else {
            count
        };
        let size = (count.saturating_add(extra.max(0)))
            .saturating_mul(groups.max(1))
            .saturating_mul(bytes_each as i64);
        if picture && sides.len() >= 2 && count > 0 {
            let (w, h) = (sides[0], sides[1]);
            let side = |n: i64| u32::try_from(n).map_err(invalid);
            check(limits, side(w)?, side(h)?)?;
            // Three planes are colours. Of any other number the first one is shown.
            let planes = if sides.get(2) == Some(&3) { 3 } else { 1 };
            let (wide, high, each) = (w as usize, h as usize, bytes_each as usize);
            let need = wide * high * planes * each;
            let data = bytes.get(at..at + need).ok_or_else(short)?;
            let value = |i: usize| {
                let part = &data[i * each..][..each];
                let join = part.iter().fold(0u64, |v, b| v << 8 | u64::from(*b));
                let whole = match bits {
                    8 => join as i64,
                    16 => i64::from(join as u16 as i16),
                    32 => i64::from(join as u32 as i32),
                    64 => join as i64,
                    -32 => return f64::from(f32::from_bits(join as u32)) * scale + zero,
                    _ => return f64::from_bits(join) * scale + zero,
                };
                if empty == Some(whole) {
                    f64::NAN
                } else {
                    whole as f64 * scale + zero
                }
            };
            let mut out = Vec::with_capacity(wide * high * planes);
            for y in (0..high).rev() {
                for x in 0..wide {
                    for plane in 0..planes {
                        out.push(value((plane * high + y) * wide + x) as f32);
                    }
                }
            }
            if bits == 8 && scale == 1. && zero == 0. {
                out.iter_mut().for_each(|v| *v /= 255.);
            }
            return measured(w as u32, h as u32, planes, &out);
        }
        at = usize::try_from(size)
            .ok()
            .and_then(|size| size.checked_next_multiple_of(2880))
            .and_then(|size| at.checked_add(size))
            .filter(|&at| at < bytes.len())
            .ok_or_else(|| Error::Unsupported("a FITS file without a plain picture".into()))?;
    }
    Err(Error::Unsupported(
        "a FITS file without a plain picture".into(),
    ))
}
