//! What the usual TIFF reader refuses: samples of any depth from 1 to 64 bits, whole or not,
//! colours as Lab or as luminance with coarser colour, separate planes of ink, fax tiles, and strips
//! packed as Zstandard, WebP, JPEG 2000 or the JPEG of TIFF 6.0, section 22.
use super::{Page, Work, check, planes};
use crate::pictures::{jpeg, modern, raster};
use doctwill_core::{Error, Limits, Result, invalid};
use image::{DynamicImage, ImageFormat, metadata::Orientation};

/// The entries of one directory.
struct Fields<'a> {
    bytes: &'a [u8],
    little: bool,
    /// Number, kind, count and where the values stand
    entries: Vec<(u16, u16, usize, usize)>,
}

impl<'a> Fields<'a> {
    fn new(bytes: &'a [u8], directory: u64) -> Option<Self> {
        let little = bytes.starts_with(b"II");
        let mut fields = Self {
            bytes,
            little,
            entries: Vec::new(),
        };
        let big = fields.whole(2, 2)? == 43;
        let at = usize::try_from(directory).ok()?;
        let (head, size, wide) = if big { (8, 20, 8) } else { (2, 12, 4) };
        let count = usize::try_from(fields.whole(at, head)?).ok()?.min(4096);
        for i in 0..count {
            let entry = at + head + i * size;
            let Some(kind) = fields.whole(entry + 2, 2) else {
                break;
            };
            let count = usize::try_from(fields.whole(entry + 4, wide)?).ok()?;
            let value = entry + 4 + wide;
            let need = count.checked_mul(width(kind as u16))?;
            let place = if need <= wide {
                value
            } else {
                usize::try_from(fields.whole(value, wide)?).ok()?
            };
            let number = fields.whole(entry, 2)? as u16;
            fields.entries.push((number, kind as u16, count, place));
        }
        Some(fields)
    }

    /// A whole number of `size` bytes.
    fn whole(&self, at: usize, size: usize) -> Option<u64> {
        let part = self.bytes.get(at..at.checked_add(size)?)?;
        let join = |value: u64, byte: &u8| value << 8 | u64::from(*byte);
        Some(if self.little {
            part.iter().rev().fold(0, join)
        } else {
            part.iter().fold(0, join)
        })
    }

    fn list(&self, number: u16) -> Vec<u64> {
        let Some(&(_, kind, count, at)) = self.entries.iter().find(|e| e.0 == number) else {
            return Vec::new();
        };
        let size = width(kind);
        let most = self.bytes.len() / size;
        (0..count.min(most))
            .map_while(|i| self.whole(at + i * size, size))
            .collect()
    }

    fn one(&self, number: u16, usual: usize) -> usize {
        let first = self.list(number).first().copied();
        first.map_or(usual, |v| usize::try_from(v).unwrap_or(usize::MAX))
    }

    /// Values that are written as two numbers, one to be divided by the other.
    fn shares(&self, number: u16) -> Vec<f32> {
        let entry = self.entries.iter().find(|e| e.0 == number && e.1 == 5);
        let Some(&(_, _, count, at)) = entry else {
            return Vec::new();
        };
        let part = |at| self.whole(at, 4).map(|v| v as f32);
        (0..count.min(16))
            .map_while(|i| Some(part(at + 8 * i)? / part(at + 8 * i + 4)?.max(1.)))
            .collect()
    }

    fn data(&self, number: u16) -> Option<&'a [u8]> {
        let &(_, kind, count, at) = self.entries.iter().find(|e| e.0 == number)?;
        self.bytes
            .get(at..at.checked_add(count.checked_mul(width(kind))?)?)
    }
}

fn width(kind: u16) -> usize {
    match kind {
        3 | 8 => 2,
        4 | 9 | 11 | 13 => 4,
        5 | 10 | 12 | 16..=18 => 8,
        _ => 1,
    }
}

struct Layout {
    w: usize,
    h: usize,
    chunk: (usize, usize),
    samples: usize,
    bits: usize,
    /// 1 for whole numbers, 2 for whole numbers with a sign, 3 for others
    format: usize,
    planar: bool,
    compression: usize,
    predictor: usize,
    photo: usize,
    /// How many luminance samples share a colour, across and down
    coarse: (usize, usize),
    reverse: bool,
}

/// A strip or tile without its packing: bytes as the file would keep them, or finished samples.
enum Chunk {
    Bytes(Vec<u8>),
    /// Width, samples a pixel, the largest value, values
    Samples(usize, usize, u32, Vec<u16>),
}

pub(super) fn page(bytes: &[u8], directory: u64, limits: &Limits, work: &mut Work) -> Result<Page> {
    let bad = |what: &str| invalid(format!("bad TIFF {what}"));
    let fields = Fields::new(bytes, directory).ok_or_else(|| bad("directory"))?;
    let (w, h) = (fields.one(256, 0), fields.one(257, 0));
    let side = |n: usize| u32::try_from(n).map_err(|_| bad("size"));
    check(limits, side(w)?, side(h)?)?;
    // Many pages can share one strip, so all of them together have a bound as well.
    work.pixels = (work.pixels.checked_sub(w as u64 * h as u64))
        .ok_or_else(|| invalid("TIFF exceeds total pixel budget"))?;
    let bits = fields.list(258);
    let tiled = fields.entries.iter().any(|e| e.0 == 324);
    let photo = fields.one(262, 1);
    let coarse = fields.list(530);
    let coarse = (
        coarse.first().map_or(2, |&v| v as usize),
        coarse.get(1).map_or(2, |&v| v as usize),
    );
    let layout = Layout {
        w,
        h,
        chunk: if tiled {
            (fields.one(322, 0), fields.one(323, 0))
        } else {
            (w, fields.one(278, h).min(h))
        },
        samples: fields.one(277, 1),
        bits: bits.first().map_or(1, |&b| b as usize),
        format: fields.one(339, 1),
        planar: fields.one(284, 1) == 2 && fields.one(277, 1) > 1,
        compression: fields.one(259, 1),
        predictor: fields.one(317, 1),
        photo,
        coarse: if photo == 6 { coarse } else { (1, 1) },
        reverse: fields.one(266, 1) == 2,
    };
    if !(1..=8).contains(&layout.samples)
        || !(1..=64).contains(&layout.bits)
        || bits.iter().any(|&b| b as usize != layout.bits)
        || layout.chunk.0 == 0
        || layout.chunk.1 == 0
        || !matches!(layout.coarse, (1 | 2 | 4, 1 | 2 | 4))
        || layout.format == 3 && !matches!(layout.bits, 16 | 24 | 32 | 64)
    {
        return Err(bad("samples"));
    }
    let across = w.div_ceil(layout.chunk.0);
    let each = across * h.div_ceil(layout.chunk.1);
    let planes = if layout.planar { layout.samples } else { 1 };
    let offsets = fields.list(if tiled { 324 } else { 273 });
    let sizes = fields.list(if tiled { 325 } else { 279 });
    // What the padding of tiles may cost
    let padded = (layout.chunk.0 as u64)
        .saturating_mul(layout.chunk.1 as u64)
        .saturating_mul(each as u64);
    if padded > limits.max_pixels.saturating_mul(5) {
        return Err(bad("tile size"));
    }
    if layout.compression == 6
        && let Some(whole) = old_jpeg_file(&fields)
    {
        let page = raster(whole, ImageFormat::Jpeg, limits)?;
        return Ok(Page::new(page.image, orientation(&fields)));
    }
    if offsets.len() < each * planes || sizes.len() < each * planes {
        return Err(bad("strips"));
    }
    let mut values = Values::new(&layout);
    for i in 0..each * planes {
        doctwill_core::cancel::check()?;
        // A page of its own data costs its pixels, one that repeats another a share of a small budget.
        if !work.rare.insert(offsets[i]) {
            let cost = (layout.chunk.0 as u64 * layout.chunk.1 as u64).max(4096);
            work.reused = (work.reused.checked_sub(cost))
                .ok_or_else(|| invalid("TIFF exceeds the repeated strip or tile budget"))?;
        }
        let start = usize::try_from(offsets[i]).map_err(invalid)?;
        let data = bytes.get(start..).ok_or_else(|| bad("strip"))?;
        let data = &data[..data.len().min(usize::try_from(sizes[i]).map_err(invalid)?)];
        work.bytes = (work.bytes.checked_sub(data.len() as u64))
            .ok_or_else(|| invalid("TIFF exceeds the input work budget"))?;
        let place = i % each;
        let at = (
            place % across * layout.chunk.0,
            place / across * layout.chunk.1,
        );
        let rows = if tiled {
            layout.chunk.1
        } else {
            layout.chunk.1.min(h - at.1)
        };
        let chunk = unpack(&fields, &layout, data, rows, limits)?;
        values.fill(&layout, chunk, at, rows, i / each, fields.little)?;
    }
    let image = values.picture(&layout, &fields)?;
    Ok(Page::new(image, orientation(&fields)))
}

fn orientation(fields: &Fields) -> Orientation {
    Orientation::from_exif(fields.one(274, 1) as u8).unwrap_or(Orientation::NoTransforms)
}

/// How many bytes `rows` rows of a chunk take.
fn chunk_size(layout: &Layout, rows: usize) -> usize {
    row_size(layout) * rows.div_ceil(layout.coarse.1)
}

/// The bytes of a row, or of the rows that share their colours.
fn row_size(layout: &Layout) -> usize {
    let samples = if layout.planar { 1 } else { layout.samples };
    if layout.photo == 6 && !layout.planar {
        let units = layout.chunk.0.div_ceil(layout.coarse.0);
        let unit = layout.coarse.0 * layout.coarse.1 + 2;
        return (units * unit * layout.bits).div_ceil(8);
    }
    (layout.chunk.0 * samples * layout.bits).div_ceil(8)
}

fn unpack(
    fields: &Fields,
    layout: &Layout,
    data: &[u8],
    rows: usize,
    limits: &Limits,
) -> Result<Chunk> {
    let turned;
    let mut data = data;
    if layout.reverse && !matches!(layout.compression, 6 | 7 | 33003 | 33005 | 34712 | 50001) {
        turned = data.iter().map(|b| b.reverse_bits()).collect::<Vec<_>>();
        data = &turned;
    }
    let size = chunk_size(layout, rows);
    if size as u64 > limits.max_pixels.saturating_mul(32) {
        return Err(Error::Limit("max_pixels", limits.max_pixels as usize));
    }
    let name = match layout.compression {
        1 | 5 | 8 | 32946 | 32773 => {
            let mut out = vec![0; size];
            planes::expand(data, layout.compression as u16, &mut out)?;
            return Ok(Chunk::Bytes(out));
        }
        50000 => {
            use std::io::Read;
            let mut out = Vec::new();
            let mut decoder = ruzstd::decoding::StreamingDecoder::new(data).map_err(invalid)?;
            decoder
                .by_ref()
                .take(size as u64)
                .read_to_end(&mut out)
                .map_err(invalid)?;
            if out.len() < size {
                return Err(invalid("short TIFF strip"));
            }
            return Ok(Chunk::Bytes(out));
        }
        34925 => {
            use std::io::Read;
            let mut out = Vec::new();
            lzma_rust2::XzReader::new_mem_limit(data, false, 128 << 10)
                .take(size as u64)
                .read_to_end(&mut out)
                .map_err(invalid)?;
            if out.len() < size {
                return Err(invalid("short TIFF strip"));
            }
            return Ok(Chunk::Bytes(out));
        }
        2..=4 => {
            let mut out = image::GrayImage::new(layout.chunk.0 as u32, rows as u32);
            let options = fields.one(292, 0) as u32;
            super::fax_strip(
                data,
                layout.compression as u16,
                options,
                0,
                &mut out,
                layout.chunk.0 as u32,
            )?;
            // White is a zero in the data, whatever the directory makes of it.
            let bits = out.into_raw().iter().map(|&v| u16::from(v == 0)).collect();
            return Ok(Chunk::Samples(layout.chunk.0, 1, 1, bits));
        }
        6 | 7 => {
            let joined;
            let file = if layout.compression == 6 {
                joined = old_jpeg_strip(fields, layout, data, rows)?;
                &joined
            } else if let Some(tables) = fields.data(347).filter(|t| t.len() > 4 && data.len() > 2)
            {
                joined = [&tables[..tables.len() - 2], &data[2..]].concat();
                &joined
            } else {
                data
            };
            let out = jpeg::samples(file, limits)?;
            if out.short {
                return Err(invalid(crate::media::EARLY_JPEG));
            }
            let (wide, high) = (out.width as usize, out.height as usize);
            if wide > layout.chunk.0 || high > rows.next_multiple_of(16) {
                return Err(invalid("JPEG exceeds TIFF chunk dimensions"));
            }
            return Ok(Chunk::Samples(wide, out.channels, out.top, out.data));
        }
        50001 => return whole(raster(data, ImageFormat::WebP, limits)?.image, layout, rows),
        33003 | 33005 | 34712 => return whole(modern::jp2(data, limits)?, layout, rows),
        34661 => "JBIG",
        34715 => "JBIG2",
        34887 => "LERC",
        34676 | 34677 => "SGI log",
        32766 => "NeXT",
        32809 => "ThunderScan",
        other => {
            return Err(Error::Unsupported(format!(
                "a TIFF picture with compression {other}"
            )));
        }
    };
    Err(Error::Unsupported(format!(
        "a TIFF picture with {name} compression"
    )))
}

/// The samples of a strip that is a picture of its own.
fn whole(image: DynamicImage, layout: &Layout, rows: usize) -> Result<Chunk> {
    let channels = usize::from(image.color().channel_count());
    let wide = image.width() as usize;
    if wide > layout.chunk.0 || image.height() as usize > rows {
        return Err(invalid("a strip that is larger than its place"));
    }
    // WebP always gives three or four samples, also where the directory knows one.
    let data = match channels {
        1 => image.into_luma16().into_raw(),
        2 => image.into_luma_alpha16().into_raw(),
        3 => image.into_rgb16().into_raw(),
        _ => image.into_rgba16().into_raw(),
    };
    Ok(Chunk::Samples(wide, channels, 65535, data))
}

/// The one JPEG file that the first kind of JPEG in TIFF may point at.
fn old_jpeg_file<'a>(fields: &Fields<'a>) -> Option<&'a [u8]> {
    let start = fields.one(513, 0);
    let file = fields.bytes.get(start..).filter(|_| start > 0)?;
    let size = fields.one(514, file.len()).min(file.len());
    // Some programs count only the header.
    let file = if memchr::memmem::find(&file[..size], b"\xff\xda").is_some() && size > 1024 {
        &file[..size]
    } else {
        file
    };
    let frame = memchr::memmem::find(&file[..size.min(4096)], b"\xff\xc0");
    (file.starts_with(b"\xff\xd8") && frame.is_some()).then_some(file)
}

/// TIFF 6.0, section 22: the tables stand in the directory, the strips hold nothing but codes.
fn old_jpeg_strip(fields: &Fields, layout: &Layout, data: &[u8], rows: usize) -> Result<Vec<u8>> {
    let bad = || invalid("missing TIFF JPEG tables");
    let samples = if layout.planar { 1 } else { layout.samples };
    let mut out = b"\xff\xd8".to_vec();
    let mut part = |marker: u8, body: &[u8]| {
        out.extend([255, marker]);
        out.extend((body.len() as u16 + 2).to_be_bytes());
        out.extend(body);
    };
    let place = |number: u16, i: usize| -> Option<usize> {
        let list = fields.list(number);
        usize::try_from(*list.get(i).or(list.last())?).ok()
    };
    let mut frame = vec![8];
    frame.extend((rows as u16).to_be_bytes());
    frame.extend((layout.chunk.0 as u16).to_be_bytes());
    frame.push(samples as u8);
    let mut scan = vec![samples as u8];
    for i in 0..samples {
        let table = place(519, i).and_then(|at| fields.bytes.get(at..at + 64));
        part(0xdb, &[&[i as u8], table.ok_or_else(bad)?].concat());
        for (class, number) in [(0u8, 520), (16, 521)] {
            let at = place(number, i).ok_or_else(bad)?;
            let counts = fields.bytes.get(at..at + 16).ok_or_else(bad)?;
            let size: usize = counts.iter().map(|&n| usize::from(n)).sum();
            let table = fields.bytes.get(at..at + 16 + size).ok_or_else(bad)?;
            part(0xc4, &[&[class | i as u8], table].concat());
        }
        let share = if i == 0 {
            (layout.coarse.0 << 4 | layout.coarse.1) as u8
        } else {
            0x11
        };
        frame.extend([i as u8 + 1, share, i as u8]);
        scan.extend([i as u8 + 1, (i << 4 | i) as u8]);
    }
    let interval = fields.one(515, 0) as u16;
    if interval > 0 {
        part(0xdd, &interval.to_be_bytes());
    }
    part(0xc1, &frame);
    scan.extend([0, 63, 0]);
    part(0xda, &scan);
    out.extend(data);
    out.extend(b"\xff\xd9");
    Ok(out)
}

/// The samples of the whole picture.
struct Values {
    /// Whole numbers, stretched to 16 bits
    whole: Vec<u16>,
    /// Others, and those with a sign
    real: Vec<f32>,
}

impl Values {
    fn new(layout: &Layout) -> Self {
        let size = layout.w * layout.h * layout.samples;
        let real = layout.format != 1;
        Self {
            whole: vec![0; if real { 0 } else { size }],
            real: vec![0.; if real { size } else { 0 }],
        }
    }

    fn fill(
        &mut self,
        layout: &Layout,
        chunk: Chunk,
        (left, top): (usize, usize),
        rows: usize,
        plane: usize,
        little: bool,
    ) -> Result<()> {
        let (w, h, samples) = (layout.w, layout.h, layout.samples);
        let rows = rows.min(h - top);
        let cols = layout.chunk.0.min(w - left);
        let mut bytes = match chunk {
            Chunk::Samples(wide, channels, most, data) => {
                let kept = if layout.planar { 1 } else { samples };
                let (whole, most) = (!self.whole.is_empty(), most.max(1));
                if !whole || channels > kept && !(kept == 1 && channels >= 3) {
                    return Err(invalid("a strip with other samples than its picture"));
                }
                if wide < cols || data.len() < wide * channels * rows {
                    return Err(invalid("a strip that is smaller than its place"));
                }
                for (y, line) in data.chunks_exact(wide * channels).take(rows).enumerate() {
                    for (x, pixel) in line.chunks_exact(channels).take(cols).enumerate() {
                        let at = ((top + y) * w + left + x) * samples + plane;
                        for (c, &v) in pixel.iter().take(kept).enumerate() {
                            self.whole[at + c] = (u32::from(v) * 65535 / most) as u16;
                        }
                        // A WebP strip leaves out the cover where it is whole.
                        self.whole[at..at + kept][channels.min(kept)..].fill(65535);
                    }
                }
                return Ok(());
            }
            Chunk::Bytes(bytes) => bytes,
        };
        let stride = row_size(layout);
        let channels = if layout.planar { 1 } else { samples };
        predict(layout, &mut bytes, stride, channels, little);
        // Behind the predictor for numbers that are not whole, the high byte always comes first.
        let little = little && layout.predictor != 3;
        if layout.photo == 6 && !layout.planar {
            return self.coarse(layout, &bytes, (left, top), (cols, rows), little);
        }
        for y in 0..rows {
            let row = &bytes[y * stride..][..stride];
            for x in 0..cols {
                let at = ((top + y) * w + left + x) * samples + plane;
                for c in 0..channels {
                    self.put(layout, row, x * channels + c, at + c, little);
                }
            }
        }
        Ok(())
    }

    fn put(&mut self, layout: &Layout, row: &[u8], index: usize, at: usize, little: bool) {
        let bits = layout.bits;
        let value = number(row, index, bits, little);
        if layout.format == 1 {
            self.whole[at] = if bits > 16 {
                (value >> (bits - 16)) as u16
            } else {
                (value * 65535 / ((1 << bits) - 1)) as u16
            };
            return;
        }
        self.real[at] = match (layout.format, bits) {
            (3, 16) => half(value as u16),
            // Seven bits of exponent and sixteen of fraction
            (3, 24) => {
                let (sign, value) = (value >> 23 << 31, value & 0x7f_ffff);
                let exponent = match value >> 16 {
                    0 if value == 0 => 0,
                    127 => 255,
                    n => n + 64,
                };
                f32::from_bits((sign | exponent << 23 | (value & 0xffff) << 7) as u32)
            }
            (3, 32) => f32::from_bits(value as u32),
            (3, _) => f64::from_bits(value) as f32,
            _ => ((value << (64 - bits)) as i64 >> (64 - bits)) as f32,
        };
    }

    /// Luminance samples in groups that share one colour: TIFF 6.0, section 21.
    fn coarse(
        &mut self,
        layout: &Layout,
        bytes: &[u8],
        (left, top): (usize, usize),
        (cols, rows): (usize, usize),
        little: bool,
    ) -> Result<()> {
        if layout.samples != 3 || layout.format != 1 {
            return Err(invalid("unsupported TIFF colours"));
        }
        let (across, down) = layout.coarse;
        let (stride, unit) = (row_size(layout), across * down + 2);
        for y in 0..rows {
            let row = &bytes[y / down * stride..][..stride];
            for x in 0..cols {
                let first = x / across * unit;
                let at = ((top + y) * layout.w + left + x) * 3;
                let light = first + y % down * across + x % across;
                self.put(layout, row, light, at, little);
                self.put(layout, row, first + unit - 2, at + 1, little);
                self.put(layout, row, first + unit - 1, at + 2, little);
            }
        }
        Ok(())
    }

    fn picture(mut self, layout: &Layout, fields: &Fields) -> Result<DynamicImage> {
        let samples = layout.samples;
        if layout.format != 1 {
            // Values between 0 and 1 are shares of light. Others are measurements: the picture
            // shows them from the lowest to the highest.
            let known = self.real.iter().copied().filter(|v| v.is_finite());
            let (low, high) = known.fold((0f32, 1f32), |(a, b), v| (a.min(v), b.max(v)));
            let (low, high) = if low >= -0.01 && high <= 1.01 {
                (0., 1.)
            } else {
                let known = self.real.iter().copied().filter(|v| v.is_finite());
                known.fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(v), b.max(v)))
            };
            let span = (high - low).max(f32::MIN_POSITIVE);
            let share = |v: &f32| ((v - low) / span * 65535. + 0.5).clamp(0., 65535.) as u16;
            self.whole = self.real.iter().map(share).collect();
            self.real = Vec::new();
        }
        let colours = match layout.photo {
            0 | 1 | 3 | 4 => 1,
            2 | 6 | 8 | 9 => 3,
            5 => 4,
            34892 => samples.min(3),
            other => {
                return Err(Error::Unsupported(match other {
                    32803 => "a TIFF picture with the raw data of a camera".into(),
                    32844 | 32845 => "a TIFF picture with SGI log colours".into(),
                    _ => format!("a TIFF picture with colours of kind {other}"),
                }));
            }
        };
        if samples < colours {
            return Err(invalid("missing TIFF samples"));
        }
        let alpha = match fields.list(338).first() {
            Some(&kind @ (1 | 2)) if samples > colours => Some(kind == 1),
            _ => None,
        };
        let map = fields.list(320);
        let steps = 1usize << layout.bits.min(16);
        if layout.photo == 3 && map.len() < 3 * steps {
            return Err(invalid("wrong TIFF ColorMap size"));
        }
        let byte = |v: u16| ((u32::from(v) * 255 + 32767) / 65535) as u8;
        // The codes of black and white: video keeps some steps free at both ends.
        let ends = fields.shares(532);
        let ends = if ends.len() == 6 {
            ends
        } else {
            vec![0., 255., 128., 255., 128., 255.]
        };
        let daylight = fields
            .shares(318)
            .first()
            .is_some_and(|x| (x - 0.3127).abs() < 0.005);
        let mut out = Vec::with_capacity(layout.w * layout.h * 4);
        for p in self.whole.chunks_exact(samples) {
            let mut rgb = match layout.photo {
                0 => [255 - byte(p[0]); 3],
                3 => {
                    let i = (usize::from(p[0]) * (steps - 1) + 32767) / 65535;
                    [0, 1, 2].map(|c| (map[c * steps + i] >> 8) as u8)
                }
                5 => {
                    let black = 65535 - u32::from(p[3]);
                    [0, 1, 2].map(|c| {
                        let light = (65535 - u32::from(p[c])) as u64 * u64::from(black);
                        ((light * 255 + (65535 * 65535 / 2)) / (65535 * 65535)) as u8
                    })
                }
                6 => {
                    let part = |c: usize, most: f32| {
                        let (low, high) = (ends[2 * c], ends[2 * c + 1]);
                        (f32::from(p[c]) / 257. - low) * most / (high - low).max(1.)
                    };
                    let (y, cb, cr) = (part(0, 255.), part(1, 127.), part(2, 127.));
                    [
                        y + 1.402 * cr,
                        y - 0.344_136 * cb - 0.714_136 * cr,
                        y + 1.772 * cb,
                    ]
                    .map(|v| (v + 0.5).clamp(0., 255.) as u8)
                }
                8 | 9 => {
                    let light = f32::from(p[0]) / 65535. * 100.;
                    let sides = [p[1], p[2]].map(|v| {
                        if layout.photo == 9 {
                            f32::from(v) / 257. - 128.
                        } else if layout.bits == 8 {
                            f32::from((v / 257) as u8 as i8)
                        } else {
                            f32::from(v as i16) / 256.
                        }
                    });
                    lab([light, sides[0], sides[1]], daylight)
                }
                _ if colours == 3 => [byte(p[0]), byte(p[1]), byte(p[2])],
                _ => [byte(p[0]); 3],
            };
            let mut cover = 255;
            if let Some(multiplied) = alpha {
                cover = byte(p[colours]);
                if multiplied && cover > 0 {
                    let whole = |v: u8| (u32::from(v) * 255 / u32::from(cover)).min(255) as u8;
                    rgb = rgb.map(whole);
                }
            }
            out.extend(rgb);
            out.push(cover);
        }
        image::RgbaImage::from_raw(layout.w as u32, layout.h as u32, out)
            .map(DynamicImage::ImageRgba8)
            .ok_or_else(|| invalid("wrong TIFF size"))
    }
}

/// The number at `index` in a row of numbers of `bits` bits.
fn number(row: &[u8], index: usize, bits: usize, little: bool) -> u64 {
    if bits.is_multiple_of(8) {
        let size = bits / 8;
        let part = &row[index * size..][..size];
        let join = |value: u64, byte: &u8| value << 8 | u64::from(*byte);
        return if little {
            part.iter().rev().fold(0, join)
        } else {
            part.iter().fold(0, join)
        };
    }
    let (start, end) = (index * bits, (index + 1) * bits);
    let part = &row[start / 8..end.div_ceil(8)];
    let value = (part.iter()).fold(0u128, |value, byte| value << 8 | u128::from(*byte));
    (value >> (end.div_ceil(8) * 8 - end)) as u64 & ((1 << bits) - 1)
}

/// Undoes the differences that a writer made to pack better: TIFF 6.0, section 14, and its
/// technical note 3 for numbers that are not whole.
fn predict(layout: &Layout, bytes: &mut [u8], stride: usize, channels: usize, little: bool) {
    let size = layout.bits / 8;
    if !layout.bits.is_multiple_of(8) || layout.predictor < 2 {
        return;
    }
    for row in bytes.chunks_exact_mut(stride) {
        if layout.predictor == 3 {
            for i in channels..row.len() {
                row[i] = row[i].wrapping_add(row[i - channels]);
            }
            // First all high bytes, then all that follow them, and so on
            let count = row.len() / size;
            let from = row.to_vec();
            for i in 0..count {
                for part in 0..size {
                    row[i * size + part] = from[part * count + i];
                }
            }
            continue;
        }
        let mask = u64::MAX >> (64 - layout.bits);
        for i in channels..row.len() / size {
            let value = number(row, i, layout.bits, little).wrapping_add(number(
                row,
                i - channels,
                layout.bits,
                little,
            )) & mask;
            let part = &mut row[i * size..][..size];
            if little {
                part.copy_from_slice(&value.to_le_bytes()[..size]);
            } else {
                part.copy_from_slice(&value.to_be_bytes()[8 - size..]);
            }
        }
    }
}

/// A number with five bits of exponent and ten of fraction.
pub(in crate::pictures) fn half(value: u16) -> f32 {
    let (sign, exponent, fraction) = (value >> 15, value >> 10 & 31, value & 1023);
    let size = match exponent {
        0 => f32::from(fraction) / 16_777_216.,
        31 if fraction == 0 => f32::INFINITY,
        31 => f32::NAN,
        n => (1. + f32::from(fraction) / 1024.) * 2f32.powi(i32::from(n) - 15),
    };
    if sign == 1 { -size } else { size }
}

/// From L*a*b* to sRGB. Its white is that of 5,000 K, or `daylight` of 6,500 K.
pub(in crate::pictures) fn lab([light, a, b]: [f32; 3], daylight: bool) -> [u8; 3] {
    let y = (light + 16.) / 116.;
    let open = |t: f32| {
        if t > 6. / 29. {
            t * t * t
        } else {
            (t - 4. / 29.) * 108. / 841.
        }
    };
    let (x, y, z) = (open(y + a / 500.), open(y), open(y - b / 200.));
    let shares = if daylight {
        [
            3.079_954 * x - 1.537_139 * y - 0.542_816 * z,
            -0.921_259 * x + 1.876_011 * y + 0.045_247 * z,
            0.052_887 * x - 0.204_026 * y + 1.151_138 * z,
        ]
    } else {
        [
            3.021_744 * x - 1.616_867 * y - 0.404_709 * z,
            -0.943_728 * x + 1.916_142 * y + 0.027_596 * z,
            0.069_369 * x - 0.228_991 * y + 1.159_185 * z,
        ]
    };
    shares.map(crate::pictures::light::shown)
}
