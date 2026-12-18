//! Only decoded pixels cross the OCR boundary. Even a metadata-free PNG
//! can conceal arbitrary data after the visible scanlines or zlib stream.
use doctwill_core::{Result, invalid};
use image::{
    ImageEncoder, RgbImage,
    codecs::png::{CompressionType, FilterType, PngEncoder},
};
use libdeflater::{CompressionLvl, Compressor};
const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

/// Strip compressed profiles and text *before* image's PNG adapter. It
/// otherwise expands iCCP while opening the file, even if no caller ever
/// asks for the profile. Keep eXIf for orientation. A retry as a still
/// picture omits the animation control and frame chunks as well.
pub(super) fn without_profiles(bytes: &[u8], still: bool) -> Result<std::borrow::Cow<'_, [u8]>> {
    let mut kept = None;
    let mut start = 8;
    let mut pos = 8;
    while let Some(head) = bytes.get(pos..).and_then(|tail| tail.get(..8)) {
        let n = u32::from_be_bytes(head[..4].try_into().map_err(invalid)?) as usize;
        if &head[4..] == b"IEND" {
            break;
        }
        let end = pos
            .checked_add(12)
            .and_then(|v| v.checked_add(n))
            .filter(|&v| v <= bytes.len())
            .ok_or_else(|| invalid("short PNG chunk"))?;
        if matches!(&head[4..], b"iCCP" | b"iTXt" | b"zTXt" | b"tEXt")
            || still && matches!(&head[4..], b"acTL" | b"fcTL" | b"fdAT")
        {
            kept.get_or_insert_with(|| bytes[..8].to_vec())
                .extend_from_slice(&bytes[start..pos]);
            start = end;
        }
        pos = end;
    }
    Ok(if let Some(mut output) = kept {
        output.extend_from_slice(&bytes[start..]);
        output.into()
    } else {
        bytes.into()
    })
}

/// The image adapter's animation interface only supports 8-bit samples.
/// Read one 16-bit APNG frame and keep its precision through extraction.
/// A separate IDAT poster is not a frame and contributes no canvas pixels.
pub(super) fn first_16(data: &[u8], limits: &doctwill_core::Limits) -> Result<image::DynamicImage> {
    use ::png::{BitDepth, ColorType, Decoder, Transformations};
    let mut decoder = Decoder::new_with_limits(
        std::io::Cursor::new(data),
        ::png::Limits {
            bytes: limits.max_media_bytes,
        },
    );
    decoder.set_transformations(Transformations::EXPAND);
    let mut reader = decoder.read_info().map_err(invalid)?;
    let (w, h) = reader.info().size();
    super::check(limits, w, h)?;
    let control = match reader.info().frame_control {
        Some(frame) => frame,
        None => *reader.next_frame_info().map_err(invalid)?,
    };
    let (x, y) = (control.x_offset, control.y_offset);
    if x > w || y > h || control.width > w - x || control.height > h - y {
        return Err(invalid("APNG frame exceeds its canvas"));
    }
    let bad = || invalid("invalid 16-bit APNG samples");
    let bytes = reader.output_buffer_size().ok_or_else(bad)?;
    if bytes > w as usize * h as usize * 8 {
        return Err(bad());
    }
    let mut frame = vec![0; bytes];
    let info = reader.next_frame(&mut frame).map_err(invalid)?;
    if info.width != control.width
        || info.height != control.height
        || info.bit_depth != BitDepth::Sixteen
    {
        return Err(bad());
    }
    let channels = info.color_type.samples();
    let mut canvas = image::ImageBuffer::new(w, h);
    let mut values = frame[..info.buffer_size()].chunks_exact(2 * channels);
    for dy in 0..info.height {
        for dx in 0..info.width {
            let pixel = values.next().ok_or_else(bad)?;
            let sample = |i: usize| u16::from_be_bytes([pixel[2 * i], pixel[2 * i + 1]]);
            let c = sample(0);
            let rgba = match info.color_type {
                ColorType::Grayscale => [c, c, c, 65535],
                ColorType::GrayscaleAlpha => [c, c, c, sample(1)],
                ColorType::Rgb => [c, sample(1), sample(2), 65535],
                ColorType::Rgba => [c, sample(1), sample(2), sample(3)],
                ColorType::Indexed => return Err(bad()),
            };
            canvas.put_pixel(x + dx, y + dy, image::Rgba(rgba));
        }
    }
    Ok(image::DynamicImage::ImageRgba16(canvas))
}

fn chunk(out: &mut Vec<u8>, name: &[u8; 4], body: &[u8]) {
    out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(name);
    out.extend_from_slice(body);
    out.extend_from_slice(&crc32fast::hash(&out[start..]).to_be_bytes());
}

fn rows(image: &RgbImage, grey: bool) -> (Vec<u8>, u8, u8) {
    let (w, h) = (image.width() as usize, image.height() as usize);
    let pixels = image.as_raw().as_slice();
    // Greyscale is lossless only if all three channels match everywhere.
    let mono = grey
        && pixels
            .as_chunks::<3>()
            .0
            .iter()
            .all(|p| matches!(p[0], 0 | 255));
    let width = if mono {
        w.div_ceil(8)
    } else if grey {
        w
    } else {
        w * 3
    };
    let mut result = Vec::with_capacity((width + 1) * h);
    // Bilevel scans contain long runs of white. Pack rows separately per PNG
    // section 7.2, including the padding bits in the last byte of each row.
    if mono {
        for row in pixels.chunks_exact(w * 3) {
            result.push(0);
            for group in row.chunks(24) {
                let byte = group
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .enumerate()
                    .fold(0, |v, (i, p)| v | ((p[0] & 128) >> i));
                result.push(byte);
            }
        }
        return (result, 1, 0);
    }
    for (y, row) in pixels.chunks_exact(w * 3).enumerate() {
        if y == 0 {
            result.push(0);
            if grey {
                result.extend(row.as_chunks::<3>().0.iter().map(|p| p[0]));
            } else {
                result.extend_from_slice(row);
            }
            continue;
        }
        let previous = &pixels[(y - 1) * w * 3..y * w * 3];
        result.push(2);
        if grey {
            result.extend(
                row.as_chunks::<3>()
                    .0
                    .iter()
                    .zip(previous.as_chunks::<3>().0)
                    .map(|(a, b)| a[0].wrapping_sub(b[0])),
            );
        } else {
            result.extend(row.iter().zip(previous).map(|(a, b)| a.wrapping_sub(*b)));
        }
    }
    (result, 8, if grey { 0 } else { 2 })
}

pub(crate) fn encode(image: &RgbImage) -> Result<Vec<u8>> {
    if image.as_raw().len() != image.width() as usize * image.height() as usize * 3 {
        return Err(invalid("wrong RGB buffer length"));
    }
    if image.width() == 0 || image.height() == 0 {
        return Err(invalid("empty picture"));
    }
    // Flat artwork has long constant runs. Filtering every row against
    // its predecessor breaks horizontal runs on both sides of each line.
    // Use adaptive filtering for colour artwork where repeats predominate.
    let rgb = image.as_raw().as_chunks::<3>().0;
    let colour = rgb.iter().any(|[r, g, b]| r != g || r != b);
    if colour
        && rgb.windows(2).step_by(8).filter(|p| p[0] == p[1]).count() * 2 >= rgb.len().div_ceil(8)
    {
        return adaptive(image);
    }
    let (rows, depth, colour) = rows(image, !colour);
    let mut compressor = Compressor::new(CompressionLvl::new(1).expect("valid deflate level"));
    let bound = compressor.zlib_compress_bound(rows.len());
    let mut out = Vec::with_capacity(bound + 57);
    out.extend_from_slice(SIGNATURE);
    let mut header = [0; 13];
    header[..4].copy_from_slice(&image.width().to_be_bytes());
    header[4..8].copy_from_slice(&image.height().to_be_bytes());
    header[8] = depth;
    header[9] = colour;
    chunk(&mut out, b"IHDR", &header);
    let pos = out.len();
    out.extend_from_slice(b"\0\0\0\0IDAT");
    out.resize(pos + 8 + bound, 0);
    let len = compressor
        .zlib_compress(&rows, &mut out[pos + 8..])
        .map_err(invalid)?;
    out.truncate(pos + 8 + len);
    out[pos..pos + 4].copy_from_slice(&u32::try_from(len).map_err(invalid)?.to_be_bytes());
    out.extend_from_slice(&crc32fast::hash(&out[pos + 4..]).to_be_bytes());
    chunk(&mut out, b"IEND", b"");
    Ok(out)
}

/// A speed choice must never make the reader lose resolution or take a JPEG.
pub(crate) fn fit(image: &RgbImage, encoded: Option<Vec<u8>>, max: usize) -> Result<Vec<u8>> {
    let png = if let Some(v) = encoded {
        v
    } else {
        encode(image)?
    };
    if png.len() > max {
        drop(png);
        return adaptive(image);
    }
    Ok(png)
}

fn adaptive(image: &RgbImage) -> Result<Vec<u8>> {
    let mut png = Vec::new();
    PngEncoder::new_with_quality(&mut png, CompressionType::Default, FilterType::Adaptive)
        .write_image(
            image.as_raw(),
            image.width(),
            image.height(),
            image::ExtendedColorType::Rgb8,
        )
        .map_err(invalid)?;
    Ok(png)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;
    #[test]
    fn round_trip_pixels_for_all_depths_and_padding() {
        for w in [1, 7, 8, 9, 17, 130] {
            for (depth, kind) in [(1, 0), (8, 0), (8, 2)] {
                let im = RgbImage::from_fn(w, 31, |x, y| {
                    let v = (x ^ y) as u8;
                    Rgb(if depth == 1 {
                        [255 * (v & 1); 3]
                    } else if kind == 0 {
                        [v; 3]
                    } else {
                        [v, 255 - v, v / 2]
                    })
                });
                let data = encode(&im).unwrap();
                assert_eq!((data[24], data[25]), (depth, kind));
                assert_eq!(image::load_from_memory(&data).unwrap().into_rgb8(), im);
            }
        }
    }
    #[test]
    fn discard_compressed_metadata_before_decode() {
        let im = RgbImage::from_fn(100, 80, |x, y| Rgb([x as u8, y as u8, 0]));
        let clean = fit(&im, None, 0).unwrap();
        for name in [b"tEXt", b"iCCP", b"iTXt", b"zTXt"] {
            let mut data = clean[..33].to_vec();
            chunk(&mut data, name, b"subject\0personal");
            data.extend_from_slice(&clean[33..]);
            assert_eq!(without_profiles(&data, false).unwrap().as_ref(), &clean);
        }
        // The decoder can still use all the visible pixels when the last
        // IEND checksum is missing.
        assert!(without_profiles(&clean[..clean.len() - 4], false).is_ok());
        assert_eq!(
            fit(&im, Some(vec![0; clean.len() + 1]), clean.len()).unwrap(),
            clean
        );
    }
}
