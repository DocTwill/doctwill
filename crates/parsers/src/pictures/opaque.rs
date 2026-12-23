//! Whether nothing shows through a picture.
//!
//! A picture over a text is asked for this alone, and to decode a photo of nine million pixels takes
//! longer than to read the rest of its deck. A JPEG has no transparent points, so it is enough that the
//! decoder is sure to read it. A PNG is unpacked, but its points are not worked out. A picture that the
//! decoder may refuse and one of an unusual kind are decoded.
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
    let known = match pages.kind {
        Format::Jpeg => jpeg(bytes, limits).map(|pixels| (true, pixels)),
        Format::Png => png(bytes, limits),
        _ => None,
    };
    known.or_else(|| decoded(pages))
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
    let clear = match (bytes.get(24..29)?, decoder.color_type()) {
        ([8, 2, 0, 0, 0], ColorType::Rgb8) => false,
        ([8, 6, 0, 0, 0], ColorType::Rgba8) => true,
        _ => return None,
    };
    if decoder.is_apng().ok()? {
        return None;
    }
    let packed = image_data(&bytes)?;
    let line = 1 + width as usize * if clear { 4 } else { 3 };
    let mut lines = vec![0; line.checked_mul(height as usize)?];
    let size = libdeflater::Decompressor::new().zlib_decompress(&packed, &mut lines);
    (size.ok()? == lines.len()).then_some(())?;
    let mut open = false;
    for (n, line) in lines.chunks_exact(line).enumerate() {
        let (filter, points) = line.split_first()?;
        // What the first point of a line and the others say if they and their neighbours are opaque:
        // the difference to what the filter makes of the one before, the one above, or both.
        let [first, others] = match (filter, n) {
            (0, _) | (2, 0) => [255, 255],
            (1, _) | (4, 0) => [255, 0],
            (3, 0) => [255, 128],
            (3, _) => [128, 0],
            (2 | 4, _) => [0, 0],
            _ => return None,
        };
        if clear && !open {
            let (head, rest) = points.split_first_chunk::<4>()?;
            open = head[3] != first || rest.as_chunks::<4>().0.iter().any(|p| p[3] != others);
        }
    }
    Some((!open, u64::from(width) * u64::from(height)))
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
        let quick = match bytes.starts_with(b"\x89PNG") {
            true => png(bytes, limits),
            false => jpeg(bytes, limits).map(|pixels| (true, pixels)),
        };
        [quick, decode(bytes, limits).ok().and_then(decoded)]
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
        for (n, filter) in FILTERS.into_iter().enumerate() {
            let file = drawing(&ramp(12, 9), (n % 2 == 1).then_some((3, 4, 9)), filter);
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
        let file = photo(40, 40, 0x22);
        let (mut quick, mut refused) = (0, 0);
        let mut check = |file: &[u8], what: String| {
            let [known, read] = both(file, &limits);
            quick += usize::from(known.is_some());
            refused += usize::from(read.is_none());
            assert!(known.is_none() || known == read, "{what}");
        };
        for at in 0..file.len() {
            for new in [0, 1, 0x11, 0x22, 0xd9, 0xda, 0xff, file[at] ^ 0x10] {
                let mut wrong = file.clone();
                wrong[at] = new;
                check(&wrong, format!("{at} is {new}"));
            }
            check(&file[..at], format!("ends at {at}"));
        }
        assert!(quick > 1000 && refused > 1000, "{quick} {refused}");
    }
}
