//! Whether nothing shows through a picture.
//!
//! A picture over a text is asked for this alone, and to decode a photo of nine million pixels takes
//! longer than to read the rest of its deck. A JPEG has no transparent points, so it is enough that the
//! decoder is sure to read it. A progressive one is decoded as far as its first scan. A PNG is unpacked,
//! but its points are not worked out. A picture that the decoder may refuse and one of an unusual kind are
//! decoded.
use super::{Cursor, Limits, allocation, be32, check, decode, png::without_profiles};
use doctwill_core::Format;
use image::{
    ColorType, DynamicImage, ImageDecoder,
    codecs::{jpeg::JpegDecoder, png::PngDecoder},
};
use std::borrow::Cow;

/// Whether nothing shows through the first page of a picture, and the number of its pixels. Nothing for
/// one that cannot be read.
pub(crate) fn opaque(bytes: &[u8], limits: &Limits) -> Option<(bool, u64)> {
    let pages = decode(bytes, limits).ok()?;
    quick(pages.kind, bytes, limits).or_else(|| decoded(pages))
}

/// The answer of the decoder without its work, for the usual kinds of pictures.
fn quick(kind: Format, bytes: &[u8], limits: &Limits) -> Option<(bool, u64)> {
    match kind {
        Format::Jpeg => jpeg(bytes, limits)
            .or_else(|| progressive(bytes, limits))
            .map(|pixels| (true, pixels)),
        Format::Png => png(bytes, limits),
        _ => None,
    }
}

/// The answer of the decoded pixels.
fn decoded(mut pages: super::Pages<'_>) -> Option<(bool, u64)> {
    let page = pages.next()?.ok()?;
    let pixels = u64::from(page.image.width()) * u64::from(page.image.height());
    // The points are looked at where they are. A copy of them can be larger than the file.
    use DynamicImage::*;
    let open = match &page.image {
        ImageLumaA8(image) => image.pixels().any(|point| point[1] < u8::MAX),
        ImageRgba8(image) => image.pixels().any(|point| point[3] < u8::MAX),
        ImageLumaA16(image) => image.pixels().any(|point| point[1] < u16::MAX),
        ImageRgba16(image) => image.pixels().any(|point| point[3] < u16::MAX),
        other => other.color().has_alpha(),
    };
    Some((!open, pixels))
}

/// The pixels of a JPEG that the decoder is sure to read. It takes a wrong code for a wrong colour, so
/// only the headers can make it give up.
fn jpeg(bytes: &[u8], limits: &Limits) -> Option<u64> {
    /// The blocks of the colours of a smaller picture can be larger than it is.
    const SIDE: u32 = 32;
    let (width, height) = doctwill_pdf::decoders::jpeg_dimensions(bytes).ok()?;
    check(limits, width, height).ok()?;
    let mut decoder = JpegDecoder::new(Cursor::new(bytes)).ok()?;
    decoder.set_limits(allocation(limits)).ok()?;
    let same = decoder.dimensions() == (width, height) && width.min(height) >= SIDE;
    (same && one_scan(bytes).is_some()).then(|| u64::from(width) * u64::from(height))
}

/// The pixels of a progressive JPEG that the decoder is sure to read. Each scan after the first one adds
/// finer steps to all points, which takes most of the time and changes nothing about the answer. The
/// decoder reads the file as if it ended after the first scan. Of the others only the headers can make it
/// give up.
fn progressive(bytes: &[u8], limits: &Limits) -> Option<u64> {
    let end = first_scan(bytes)?;
    let short = [&bytes[..end], &[0xff, 0xd9]].concat();
    let page = decode(&short, limits).ok()?.next()?.ok()?;
    Some(u64::from(page.image.width()) * u64::from(page.image.height()))
}

/// Where the first scan of a progressive JPEG ends, if nothing is wrong with the headers behind it.
fn first_scan(bytes: &[u8]) -> Option<usize> {
    /// The decoder refuses more.
    const SCANS: usize = 100;
    let (mut at, mut colours, mut first, mut scans) = (2, None, None, 0);
    loop {
        let [0xff, kind, ..] = *bytes.get(at..)? else {
            return None;
        };
        if let (0xd9, Some(first)) = (kind, first) {
            return Some(first);
        }
        let size = bytes.get(at + 2..)?.first_chunk()?;
        let end = at + 2 + usize::from(u16::from_be_bytes(*size));
        let part = bytes.get(at + 4..end)?;
        at = end;
        match (kind, colours) {
            (0xc2, None) => {
                let [_, _, _, _, _, 3, list @ ..] = part else {
                    return None;
                };
                let list = list.as_chunks::<3>().0;
                colours = Some(<[_; 3]>::try_from(list).ok()?.map(|[name, ..]| name));
            }
            (0xc4, _) => codes(part)?,
            (0xda, Some(colours)) if scans < SCANS => {
                scan(part, colours)?;
                scans += 1;
                let marker = |at: &usize| bytes.get(at + 1) != Some(&0);
                let mut found = memchr::memchr_iter(0xff, &bytes[at..]).map(|found| at + found);
                at = found.find(marker)?;
                first = first.or(Some(at));
            }
            (0xdb | 0xe0..=0xef | 0xfe, _) if first.is_none() => {}
            _ => return None,
        }
    }
}

/// Something, if the decoder takes these tables for the codes of a scan.
fn codes(mut part: &[u8]) -> Option<()> {
    while let Some((number, rest)) = part.split_first() {
        let (lengths, rest) = rest.split_first_chunk::<16>()?;
        let (names, rest) = rest.split_at_checked(lengths.iter().map(|&n| usize::from(n)).sum())?;
        let steps = number >> 4 == 0;
        let known = number & 15 < 4 && number >> 4 < 2 && names.len() <= 256;
        // No code has ones only, and each is longer than the ones before it.
        let mut code = 0_u32;
        let fits = lengths.iter().zip(1..).all(|(&count, length)| {
            code = 2 * code + u32::from(count);
            code < 1 << length
        });
        (known && fits && !(steps && names.iter().any(|&name| name > 15))).then_some(())?;
        part = rest;
    }
    Some(())
}

/// Something, if this is the header of a scan for one or more of these three colours.
fn scan(part: &[u8], colours: [u8; 3]) -> Option<()> {
    let (&count, rest) = part.split_first()?;
    let (named, [from, to, steps]) = rest.split_last_chunk::<3>()?;
    let mut names: Vec<_> = named.chunks(2).map(|named| named[0]).collect();
    let whole = named.len() == 2 * usize::from(count) && !names.is_empty();
    let known = names.iter().all(|name| colours.contains(name));
    names.sort_unstable();
    names.dedup();
    let once = names.len() == usize::from(count);
    (whole && known && once && from <= to && *to < 64 && steps >> 4 < 14 && steps & 15 < 14)
        .then_some(())
}

/// Something, if a JPEG whose headers are read has one scan for its three colours, every table that they
/// name, and no other marker in its codes than those that start them anew.
fn one_scan(bytes: &[u8]) -> Option<()> {
    let (mut at, mut frame) = (2, None);
    // Which of the four tables are there: for steps, and for the first and the other codes of a block.
    let (mut steps, mut codes) = ([false; 4], [[false; 4]; 2]);
    let scan = loop {
        let [0xff, kind, high, low] = *bytes.get(at..)?.first_chunk()? else {
            return None;
        };
        let end = at + 2 + usize::from(u16::from_be_bytes([high, low]));
        let mut part = bytes.get(at + 4..end)?;
        at = end;
        match kind {
            0xc0 if frame.is_none() => frame = Some(part),
            0xc4 => {
                while let Some((number, rest)) = part.split_first() {
                    let (lengths, rest) = rest.split_first_chunk::<16>()?;
                    let table = codes.get_mut(usize::from(number >> 4))?;
                    *table.get_mut(usize::from(number & 15))? = true;
                    part = rest.get(lengths.iter().map(|&n| usize::from(n)).sum()..)?;
                }
            }
            0xdb => {
                while let Some((number, rest)) = part.split_first() {
                    *steps.get_mut(usize::from(number & 15))? = true;
                    part = rest.get(64 * (1 + usize::from(number >> 4))..)?;
                }
            }
            0xda => break part,
            // Adobe says which colours the three are: these two numbers do not stand for four.
            0xee if part.starts_with(b"Adobe") && *part.get(11)? > 1 => return None,
            0xdd | 0xe0..=0xef | 0xfe => {}
            _ => return None,
        }
    };
    let [_, _, _, _, _, 3, colours @ ..] = frame? else {
        return None;
    };
    let [3, named @ ..] = scan else {
        return None;
    };
    // The light may have two or four blocks for one of each colour.
    let blocks: [u8; 3] = std::array::from_fn(|i| colours.get(3 * i + 1).copied().unwrap_or(0));
    if !matches!(blocks, [0x11 | 0x21 | 0x22, 0x11, 0x11]) {
        return None;
    }
    let colours = colours.as_chunks::<3>().0.iter();
    for ([id, _, step], [name, tables]) in colours.zip(named.as_chunks::<2>().0) {
        let all = id == name
            && *steps.get(usize::from(*step))?
            && *codes[0].get(usize::from(tables >> 4))?
            && *codes[1].get(usize::from(tables & 15))?;
        all.then_some(())?;
    }
    let codes = bytes.get(at..)?;
    for at in memchr::memchr_iter(0xff, codes) {
        match codes.get(at + 1)? {
            0 | 0xd0..=0xd7 => {}
            0xd9 => return Some(()),
            _ => return None,
        }
    }
    None
}

/// The answer for a PNG with eight bits for each colour that the decoder is sure to read.
fn png(bytes: &[u8], limits: &Limits) -> Option<(bool, u64)> {
    let (width, height) = (be32(bytes, 16).ok()?, be32(bytes, 20).ok()?);
    check(limits, width, height).ok()?;
    let bytes = without_profiles(bytes, false).ok()?;
    // The decoder reads what comes before the points itself.
    let mut decoder = PngDecoder::with_limits(Cursor::new(&bytes), allocation(limits)).ok()?;
    decoder.set_limits(allocation(limits)).ok()?;
    let (point, shows): (usize, Option<Shows>) = match (bytes.get(24..28)?, decoder.color_type()) {
        ([8, 2, 0, 0], ColorType::Rgb8) => (3, None),
        ([8, 4, 0, 0], ColorType::La8) => (2, Some(shows::<2>)),
        ([8, 6, 0, 0], ColorType::Rgba8) => (4, Some(shows::<4>)),
        _ => return None,
    };
    if decoder.is_apng().ok()? {
        return None;
    }
    let pictures: Vec<_> = match bytes.get(28)? {
        0 => vec![(width, height)],
        // Seven smaller pictures with every eighth, fourth or second point of some lines.
        1 => PASSES
            .map(|[left, top, across, down]| {
                let count = |all: u32, from, step| all.saturating_sub(from).div_ceil(step);
                (count(width, left, across), count(height, top, down))
            })
            .into_iter()
            .filter(|&(width, height)| width > 0 && height > 0)
            .collect(),
        _ => return None,
    };
    let sizes = pictures.iter().map(|&(width, height)| {
        let line = 1 + (width as usize).checked_mul(point)?;
        Some((line, line.checked_mul(height as usize)?))
    });
    let sizes: Vec<_> = sizes.collect::<Option<_>>()?;
    let all = sizes
        .iter()
        .try_fold(0_usize, |all, (_, size)| all.checked_add(*size));
    let packed = image_data(&bytes)?;
    let mut lines = vec![0; all?];
    let size = libdeflater::Decompressor::new().zlib_decompress(&packed, &mut lines);
    (size.ok()? == lines.len()).then_some(())?;
    let (mut open, mut rest) = (false, &lines[..]);
    for (line, size) in sizes {
        let (picture, after) = rest.split_at(size);
        rest = after;
        for (n, line) in picture.chunks_exact(line).enumerate() {
            let (filter, points) = line.split_first()?;
            // What the first point of a line and the others say if they and their neighbours are
            // opaque: the difference to what the filter makes of the one before, the one above, or both.
            let [first, others] = match (filter, n) {
                (0, _) | (2, 0) => [255, 255],
                (1, _) | (4, 0) => [255, 0],
                (3, 0) => [255, 128],
                (3, _) => [128, 0],
                (2 | 4, _) => [0, 0],
                _ => return None,
            };
            if let (Some(shows), false) = (shows, open) {
                open = shows(points, first, others)?;
            }
        }
    }
    Some((!open, u64::from(width) * u64::from(height)))
}

/// Where the pictures of an interlaced PNG begin, and how far their points are from each other.
const PASSES: [[u32; 4]; 7] = [
    [0, 0, 8, 8],
    [4, 0, 8, 8],
    [0, 4, 4, 8],
    [2, 0, 4, 4],
    [0, 2, 2, 4],
    [1, 0, 2, 2],
    [0, 1, 1, 2],
];

type Shows = fn(&[u8], u8, u8) -> Option<bool>;

/// Whether something else than this stands at the end of the first point of a line, or at the end of
/// one of the others.
fn shows<const N: usize>(points: &[u8], first: u8, others: u8) -> Option<bool> {
    let (head, rest) = points.split_first_chunk::<N>()?;
    let mut rest = rest.as_chunks::<N>().0.iter();
    Some(head[N - 1] != first || rest.any(|point| point[N - 1] != others))
}

/// The packed points of a PNG, if nothing is wrong with any piece of them and nothing follows them.
fn image_data(bytes: &[u8]) -> Option<Cow<'_, [u8]>> {
    let (mut at, mut data) = (8, None::<Cow<'_, [u8]>>);
    loop {
        let end = at + 8 + be32(bytes, at).ok()? as usize;
        let named = bytes.get(at + 4..end)?;
        let (name, piece) = named.split_first_chunk::<4>()?;
        let sum = be32(bytes, end).ok()?;
        match (name, &mut data) {
            (b"IDAT", _) if crc32fast::hash(named) != sum => return None,
            (b"IDAT", None) => data = Some(piece.into()),
            (b"IDAT", Some(data)) => data.to_mut().extend_from_slice(piece),
            (b"IEND", _) => return data,
            (_, None) => {}
            (_, Some(_)) => return None,
        }
        at = end + 4;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{
        ImageEncoder, Rgba, RgbaImage,
        codecs::{
            jpeg::JpegEncoder,
            png::{CompressionType, FilterType, PngEncoder},
        },
    };

    /// A picture whose colours are written once for so many blocks of light. The codes do not follow.
    fn photo(width: u32, height: u32, blocks: u8) -> Vec<u8> {
        let image = image::RgbImage::from_fn(width, height, |x, y| {
            image::Rgb([(x * 7) ^ y, y * 5, x * y].map(|v| v as u8))
        });
        let mut bytes = Vec::new();
        JpegEncoder::new_with_quality(&mut bytes, 60)
            .encode_image(&image)
            .unwrap();
        let frame = memchr::memmem::find(&bytes, &[0xff, 0xc0]).unwrap();
        assert_eq!(bytes[frame + 11], 0x11);
        bytes[frame + 11] = blocks;
        bytes
    }

    fn both(bytes: &[u8], limits: &Limits) -> [Option<(bool, u64)>; 2] {
        let kind = match bytes.starts_with(b"\x89PNG") {
            true => Format::Png,
            false => Format::Jpeg,
        };
        let known = quick(kind, bytes, limits);
        [known, decode(bytes, limits).ok().and_then(decoded)]
    }

    /// The codes of a scan: a text of zeros and ones, with ones at its end.
    fn packed(text: &str) -> Vec<u8> {
        let bytes = text
            .as_bytes()
            .chunks(8)
            .map(|bits| (0..8).fold(0, |byte, i| 2 * byte + u8::from(bits.get(i) != Some(&b'0'))));
        let bytes = bytes.flat_map(|byte| match byte {
            0xff => vec![0xff, 0],
            byte => vec![byte],
        });
        bytes.collect()
    }

    /// A progressive photo: a scan with one step for each block of all colours, one with a finer step for
    /// each colour, and one that halves the first steps.
    fn finer(width: usize, height: usize, blocks: u8) -> Vec<u8> {
        let part = |kind: u8, content: &[u8]| {
            let size = (content.len() as u16 + 2).to_be_bytes();
            [&[0xff, kind], &size[..], content].concat()
        };
        // Two codes: 0 for the first name and 10 for the other.
        let table = |number: u8, names: [u8; 2]| {
            let lengths = [1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
            part(0xc4, &[&[number], &lengths[..], &names].concat())
        };
        let [across, down] = [blocks >> 4, blocks & 15].map(usize::from);
        let units = width.div_ceil(8 * across) * height.div_ceil(8 * down);
        let all = units * (across * down + 2);
        let step = |n: usize| match n % 3 {
            0 => format!("10{:04b}", 5 * n % 16),
            _ => "0".to_owned(),
        };
        let [high, low] = [height as u16, width as u16].map(u16::to_be_bytes);
        let frame = [8, high[0], high[1], low[0], low[1], 3];
        let colours = [1, blocks, 0, 2, 0x11, 0, 3, 0x11, 0];
        let mut file = [
            vec![0xff, 0xd8],
            part(0xdb, &[&[0], &[3; 64][..]].concat()),
            part(0xc2, &[&frame[..], &colours].concat()),
            table(0, [0, 4]),
            part(0xda, &[3, 1, 0, 2, 0, 3, 0, 0, 0, 1]),
            packed(&(0..all).map(step).collect::<String>()),
            table(0x10, [0, 0x11]),
        ]
        .concat();
        for colour in 1..=3 {
            let own = match colour {
                1 => width.div_ceil(8) * height.div_ceil(8),
                _ => width.div_ceil(8 * across) * height.div_ceil(8 * down),
            };
            file.extend(part(0xda, &[1, colour, 0, 1, 63, 0]));
            file.extend(packed(&"1010".repeat(own)));
        }
        file.extend(part(0xda, &[3, 1, 0, 2, 0, 3, 0, 0, 0, 0x10]));
        file.extend(packed(&"01".repeat(all / 2)));
        file.extend([0xff, 0xd9]);
        file
    }

    /// The same drawing in seven passes, each line with this filter or, for a number above four, with one
    /// after the other.
    fn laced(image: &RgbaImage, filter: u8) -> Vec<u8> {
        let mut lines = Vec::new();
        for [left, top, across, down] in PASSES {
            let row = |y: u32| -> Vec<u8> {
                let points = (left..image.width()).step_by(across as usize);
                points.flat_map(|x| image.get_pixel(x, y).0).collect()
            };
            let mut above = vec![0; 4 * image.width() as usize];
            for (n, y) in (top..image.height()).step_by(down as usize).enumerate() {
                let line = row(y);
                if line.is_empty() {
                    break;
                }
                let filter = if filter > 4 { n as u8 % 5 } else { filter };
                lines.push(filter);
                for (i, &byte) in line.iter().enumerate() {
                    let left = i.checked_sub(4).map_or(0, |i| line[i]);
                    let corner = i.checked_sub(4).map_or(0, |i| above[i]);
                    let [a, b, c] = [left, above[i], corner].map(i32::from);
                    let near = [a, b, c].into_iter().min_by_key(|p| (a + b - c - p).abs());
                    let guess = match filter {
                        0 => 0,
                        1 => a,
                        2 => b,
                        3 => (a + b) / 2,
                        _ => near.unwrap(),
                    };
                    lines.push(byte.wrapping_sub(guess as u8));
                }
                above = line;
            }
        }
        let mut squeezed = vec![0; lines.len() + 100];
        let level = libdeflater::CompressionLvl::fastest();
        let size = libdeflater::Compressor::new(level).zlib_compress(&lines, &mut squeezed);
        squeezed.truncate(size.unwrap());
        let [width, height] = [image.width(), image.height()].map(u32::to_be_bytes);
        let head = [&width[..], &height, &[8, 6, 0, 0, 1]].concat();
        let mut file = b"\x89PNG\r\n\x1a\n".to_vec();
        for (name, piece) in [(b"IHDR", &head), (b"IDAT", &squeezed), (b"IEND", &vec![])] {
            file.extend((piece.len() as u32).to_be_bytes());
            let named = [&name[..], piece].concat();
            file.extend(&named);
            file.extend(crc32fast::hash(&named).to_be_bytes());
        }
        file
    }

    /// A drawing with this much of it to see at one point, if at any.
    fn drawing(image: &RgbaImage, open: Option<(u32, u32, u8)>, filter: FilterType) -> Vec<u8> {
        let mut image = image.clone();
        if let Some((x, y, seen)) = open {
            image.get_pixel_mut(x, y)[3] = seen;
        }
        let mut bytes = Vec::new();
        PngEncoder::new_with_quality(&mut bytes, CompressionType::Fast, filter)
            .write_image(
                &image,
                image.width(),
                image.height(),
                ColorType::Rgba8.into(),
            )
            .unwrap();
        bytes
    }

    const FILTERS: [FilterType; 6] = [
        FilterType::NoFilter,
        FilterType::Sub,
        FilterType::Up,
        FilterType::Avg,
        FilterType::Paeth,
        FilterType::Adaptive,
    ];

    fn ramp(width: u32, height: u32) -> RgbaImage {
        let point = |x, y| Rgba([(x * 9) as u8, (y * 31) as u8, (x ^ y) as u8, 255]);
        RgbaImage::from_fn(width, height, point)
    }

    #[test]
    fn one_open_point_of_a_drawing_is_seen_whatever_its_filter() {
        let limits = Limits::default();
        for (width, height) in [(1, 1), (1, 6), (6, 1), (9, 7)] {
            let (image, pixels) = (ramp(width, height), u64::from(width * height));
            for filter in FILTERS {
                let whole = drawing(&image, None, filter);
                assert_eq!(both(&whole, &limits), [Some((true, pixels)); 2]);
                for at in 0..width * height {
                    for seen in [0, 127, 128, 254] {
                        let file = drawing(&image, Some((at % width, at / width, seen)), filter);
                        assert_eq!(both(&file, &limits), [Some((false, pixels)); 2]);
                    }
                }
            }
        }
        for (width, height) in [(1, 1), (1, 9), (5, 2), (9, 10)] {
            let (image, pixels) = (ramp(width, height), u64::from(width * height));
            for filter in 0..=5 {
                let whole = laced(&image, filter);
                assert_eq!(both(&whole, &limits), [Some((true, pixels)); 2]);
                for at in 0..width * height {
                    let mut image = image.clone();
                    image.get_pixel_mut(at % width, at / width)[3] = 254;
                    let file = laced(&image, filter);
                    assert_eq!(both(&file, &limits), [Some((false, pixels)); 2]);
                }
            }
            for seen in [255, 254] {
                let mut gray = DynamicImage::from(image.clone()).into_luma_alpha8();
                gray.get_pixel_mut(width / 2, height / 2)[1] = seen;
                let mut file = Vec::new();
                (PngEncoder::new(&mut file).write_image(
                    &gray,
                    width,
                    height,
                    ColorType::La8.into(),
                ))
                .unwrap();
                assert_eq!(both(&file, &limits), [Some((seen == 255, pixels)); 2]);
            }
        }
        // Without a share for what shows through, nothing does.
        let mut plain = Vec::new();
        let image = DynamicImage::from(ramp(9, 7)).into_rgb8();
        let encoder = PngEncoder::new(&mut plain);
        (encoder.write_image(&image, 9, 7, ColorType::Rgb8.into())).unwrap();
        assert_eq!(both(&plain, &limits), [Some((true, 63)); 2]);
    }

    #[test]
    fn a_damaged_drawing_gets_the_answer_of_the_decoder() {
        let limits = Limits::default();
        let (mut quick, mut refused) = (0, 0);
        let mut check = |file: &[u8], what: String| {
            let [known, read] = both(file, &limits);
            quick += usize::from(known.is_some());
            refused += usize::from(read.is_none());
            assert!(known.is_none() || known == read, "{what}");
        };
        // The sums of the pieces are put right, so that the damage behind them is seen.
        let mended = |file: &mut [u8]| {
            let mut at = 8;
            while let Ok(size) = be32(file, at) {
                let end = at + 8 + size as usize;
                let Some(sum) = file.get(at + 4..end).map(crc32fast::hash) else {
                    return;
                };
                let Some(place) = file.get_mut(end..end + 4) else {
                    return;
                };
                place.copy_from_slice(&sum.to_be_bytes());
                at = end + 4;
            }
        };
        let files = FILTERS.into_iter().enumerate();
        let files = files.map(|(n, filter)| {
            let open = (n % 2 == 1).then_some((3, 4, 9));
            drawing(&ramp(12, 9), open, filter)
        });
        let files = files.chain([1, 5].map(|filter| laced(&ramp(7, 6), filter)));
        for (n, file) in files.enumerate() {
            for at in 0..file.len() {
                for new in [0, 1, 4, 5, 0x78, 0xff, file[at] ^ 0x10] {
                    let mut wrong = file.clone();
                    wrong[at] = new;
                    check(&wrong, format!("{n}: {at} is {new}"));
                    mended(&mut wrong);
                    check(&wrong, format!("{n}: {at} is {new}, with its sum"));
                }
                check(&file[..at], format!("{n} ends at {at}"));
            }
        }
        assert!(quick > 100 && refused > 1000, "{quick} {refused}");
    }

    #[test]
    fn a_usual_photo_lets_nothing_through() {
        let limits = Limits::default();
        for blocks in [0x11, 0x21, 0x22] {
            for (width, height) in
                (32..=66).flat_map(|w| [32, 33, 40, 47, 48, 49, 65].map(|h| (w, h)))
            {
                let file = photo(width, height, blocks);
                let answer = Some((true, u64::from(width * height)));
                assert_eq!(
                    both(&file, &limits),
                    [answer; 2],
                    "{width} {height} {blocks}"
                );
            }
        }
        for blocks in [0x11, 0x21, 0x12, 0x22, 0x41] {
            for (width, height) in [(1, 1), (8, 8), (17, 5), (40, 33), (66, 100)] {
                let answer = Some((true, (width * height) as u64));
                let file = finer(width, height, blocks);
                assert_eq!(
                    both(&file, &limits),
                    [answer; 2],
                    "{width} {height} {blocks}"
                );
            }
        }
        // Too small, too large for the limits, or of another kind: only the decoder knows.
        for file in [
            photo(31, 40, 0x22),
            photo(40, 31, 0x11),
            photo(40, 40, 0x12),
        ] {
            assert_eq!(jpeg(&file, &limits), None);
        }
        let few = Limits {
            max_pixels: 1599,
            ..limits
        };
        assert_eq!(both(&photo(40, 40, 0x11), &few), [None; 2]);
    }

    #[test]
    fn a_damaged_photo_gets_the_answer_of_the_decoder() {
        let limits = Limits::default();
        for file in [photo(40, 40, 0x22), finer(40, 40, 0x22)] {
            let (mut quick, mut refused) = (0, 0);
            let mut check = |file: &[u8], what: String| {
                let [known, read] = both(file, &limits);
                quick += usize::from(known.is_some());
                refused += usize::from(read.is_none());
                assert!(known.is_none() || known == read, "{what}");
            };
            for at in 0..file.len() {
                let near = file[at] ^ 0x10;
                for new in [0, 1, 0x11, 0x22, 0xd9, 0xda, 0xfe, 0xff, near] {
                    let mut wrong = file.clone();
                    wrong[at] = new;
                    check(&wrong, format!("{at} is {new}"));
                }
                check(&file[..at], format!("ends at {at}"));
                let shorter = [&file[..at], &file[at + 1..]].concat();
                check(&shorter, format!("{at} is missing"));
            }
            assert!(quick > 1000 && refused > 200, "{quick} {refused}");
        }
    }
}
