//! Extra codecs for Office and camera pictures.
use super::{Page, check};
use doctwill_core::{Limits, Result, invalid};
use image::{DynamicImage, metadata::Orientation};

pub(super) fn heic(bytes: &[u8], limits: &Limits) -> Result<DynamicImage> {
    let im = super::container::heic(bytes, limits)?;
    image::RgbaImage::from_raw(im.width, im.height, im.data)
        .map(DynamicImage::ImageRgba8)
        .ok_or_else(|| invalid("invalid HEIC dimensions"))
}

pub(super) fn xr(bytes: &[u8], limits: &Limits) -> Result<Page> {
    // Probe with the same sample budget as decode. The default probe
    // otherwise rejects RGB pictures larger than about 22 megapixels.
    let options = jpeg_xr::Limits {
        max_pixels: limits.max_pixels,
        max_work: limits.max_pixels.saturating_mul(4).saturating_add(4 * 256),
    };
    let info = jpeg_xr::probe_with(bytes, &options).map_err(|e| match e {
        jpeg_xr::Error::Limit => {
            doctwill_core::Error::Limit("max_pixels", limits.max_pixels as usize)
        }
        _ => invalid(e),
    })?;
    check(limits, info.width, info.height)?;
    let mut im = jpeg_xr::decode_rgba8(bytes, &options).map_err(invalid)?;
    if im.premultiplied {
        // In PBGRA the colour already includes the coverage of the ink.
        for p in im.data.as_chunks_mut::<4>().0 {
            let white = 255 - p[3];
            for channel in &mut p[..3] {
                *channel = channel.saturating_add(white);
            }
            p[3] = 255;
        }
    }
    let rgba = image::RgbaImage::from_raw(im.width, im.height, im.data)
        .ok_or_else(|| invalid("bad pixel count"))?;
    Ok(Page::new(
        rgba.into(),
        Orientation::from_exif(im.orientation).unwrap_or(Orientation::NoTransforms),
    ))
}

/// The samples of a grey JPEG 2000 picture with all their bits, for a DICOM file. Those with a sign
/// are kept as their two's complement.
pub(super) fn jp2_grey(bytes: &[u8], limits: &Limits) -> Result<(u32, u32, Vec<u16>)> {
    let im = jp2_opened(bytes, limits)?;
    if im.color_space().num_channels() != 1 || im.has_alpha() {
        return Err(invalid("another number of colours than the header says"));
    }
    let mut ctx = hayro_jpeg2000::DecoderContext::default();
    let done = im.decode(&mut ctx).map_err(invalid)?;
    let part = &done.components()[0];
    // The header of the codestream tells the sign. The decoder moves all samples up by half of their
    // range, which is right for those without one.
    let signed = bytes.starts_with(b"\xff\x4f\xff\x51") && bytes.get(42).is_some_and(|b| *b > 127);
    let down = if signed {
        1 << (part.bit_depth().clamp(1, 16) - 1)
    } else {
        0
    };
    let word = |v: &f32| (v.round() as i32 - down) as u16;
    let data: Vec<u16> = part.samples().iter().map(word).collect();
    if data.len() != im.width() as usize * im.height() as usize {
        return Err(invalid("wrong component sizes"));
    }
    Ok((im.width(), im.height(), data))
}

fn jp2_opened<'a>(bytes: &'a [u8], limits: &Limits) -> Result<hayro_jpeg2000::Image<'a>> {
    let max = super::allocation(limits).max_alloc.unwrap_or(u64::MAX);
    doctwill_pdf::decoders::check_jpx(bytes, limits.max_pixels, max).map_err(|error| {
        if error.to_string().contains("max_pixels") {
            doctwill_core::Error::Limit("max_pixels", limits.max_pixels as usize)
        } else {
            invalid(error)
        }
    })?;
    let settings = hayro_jpeg2000::DecodeSettings::default();
    let im = hayro_jpeg2000::Image::new(bytes, &settings).map_err(invalid)?;
    check(limits, im.width(), im.height())?;
    Ok(im)
}

pub(super) fn jp2(bytes: &[u8], limits: &Limits) -> Result<DynamicImage> {
    let im = jp2_opened(bytes, limits)?;
    let (w, h) = (im.width(), im.height());
    let channels = im.color_space().num_channels();
    let alpha = im.has_alpha();
    if !matches!(channels, 1 | 3 | 4) {
        return Err(invalid("unsupported colour space"));
    }
    let mut ctx = hayro_jpeg2000::DecoderContext::default();
    let data = im.decode(&mut ctx).map_err(invalid)?.data_u8();
    let expected = w as usize * h as usize;
    let stride = usize::from(channels) + usize::from(alpha);
    if data.len() != expected * stride {
        return Err(invalid("wrong component sizes"));
    }
    let image = match (channels, alpha) {
        (1, false) => image::GrayImage::from_raw(w, h, data).map(DynamicImage::ImageLuma8),
        (1, true) => image::GrayAlphaImage::from_raw(w, h, data).map(DynamicImage::ImageLumaA8),
        (3, false) => image::RgbImage::from_raw(w, h, data).map(DynamicImage::ImageRgb8),
        (3, true) => image::RgbaImage::from_raw(w, h, data).map(DynamicImage::ImageRgba8),
        _ => {
            let mut result = Vec::with_capacity(expected * 4);
            for p in data.chunks_exact(stride) {
                result.extend(
                    p[..3]
                        .iter()
                        .map(|&c| ((255 - u16::from(c)) * (255 - u16::from(p[3])) / 255) as u8),
                );
                result.push(if alpha { p[4] } else { 255 });
            }
            image::RgbaImage::from_raw(w, h, result).map(DynamicImage::ImageRgba8)
        }
    };
    image.ok_or_else(|| invalid("bad pixel count"))
}

/// The decoder of AVIF is written in C for processors, so a browser has none.
#[cfg(target_family = "wasm")]
pub(super) fn avif(_: &[u8], _: &Limits) -> Result<Page> {
    Err(doctwill_core::Error::Unsupported(
        "this build has no decoder for AVIF pictures".into(),
    ))
}

/// The size at which an AVIF picture is shown, as its file tells it.
#[cfg(target_family = "wasm")]
pub(crate) fn avif_size(bytes: &[u8], limits: &Limits) -> Result<(u32, u32)> {
    use heic_rs::{Rotation::*, Transform::*};
    let (_, ops, _) = super::container::avif(bytes, limits)?;
    let (mut width, mut height) = super::container::avif_size(bytes, limits)?;
    for op in ops {
        (width, height) = match op {
            Rotate(Ccw90 | Ccw270) => (height, width),
            Crop(area) => {
                let area = heic_rs::transform::crop_rect(width, height, area);
                let (_, _, width, height) = area.map_err(invalid)?;
                (width, height)
            }
            Rotate(_) | Mirror(_) => (width, height),
        };
    }
    check(limits, width, height)?;
    Ok((width, height))
}

#[cfg(not(target_family = "wasm"))]
pub(super) fn avif(bytes: &[u8], limits: &Limits) -> Result<Page> {
    let (bytes, ops, premultiplied) = super::container::avif(bytes, limits)?;
    use avif_decode::Image::*;
    macro_rules! convert {
        ($im:ident,$variant:ident,$buf:ident,$f:expr) => {
            DynamicImage::$variant(
                image::$buf::from_raw(
                    $im.width() as u32,
                    $im.height() as u32,
                    $im.pixels().flat_map($f).collect(),
                )
                .ok_or_else(|| invalid("invalid AVIF dimensions"))?,
            )
        };
    }
    let im = avif_decode::Decoder::from_avif(&bytes)
        .map_err(invalid)?
        .to_image()
        .map_err(invalid)?;
    let mut image = match im {
        Rgb8(v) => convert!(v, ImageRgb8, RgbImage, |p| [p.r, p.g, p.b]),
        Rgba8(v) => convert!(v, ImageRgba8, RgbaImage, |p| [p.r, p.g, p.b, p.a]),
        Gray8(v) => convert!(v, ImageLuma8, GrayImage, |p| [p.value()]),
        Rgb16(v) => convert!(v, ImageRgb8, RgbImage, |p| [
            (p.r >> 8) as u8,
            (p.g >> 8) as u8,
            (p.b >> 8) as u8
        ]),
        Rgba16(v) => convert!(v, ImageRgba8, RgbaImage, |p| [
            (p.r >> 8) as u8,
            (p.g >> 8) as u8,
            (p.b >> 8) as u8,
            (p.a >> 8) as u8
        ]),
        Gray16(v) => convert!(v, ImageLuma8, GrayImage, |p| [(p.value() >> 8) as u8]),
    };
    check(limits, image.width(), image.height())?;
    if premultiplied && let Some(rgba) = image.as_mut_rgba8() {
        for p in rgba.pixels_mut() {
            let paper = 255 - p[3];
            for channel in &mut p.0[..3] {
                *channel = channel.saturating_add(paper);
            }
            p[3] = 255;
        }
    }
    use heic_rs::{Mirror, Rotation, Transform};
    for op in ops {
        match op {
            Transform::Rotate(r) => image.apply_orientation(match r {
                Rotation::None => Orientation::NoTransforms,
                Rotation::Ccw90 => Orientation::Rotate270,
                Rotation::Ccw180 => Orientation::Rotate180,
                Rotation::Ccw270 => Orientation::Rotate90,
            }),
            Transform::Mirror(m) => image.apply_orientation(match m {
                Mirror::LeftRight => Orientation::FlipHorizontal,
                Mirror::TopBottom => Orientation::FlipVertical,
            }),
            Transform::Crop(c) => {
                let (x, y, w, h) = heic_rs::transform::crop_rect(image.width(), image.height(), c)
                    .map_err(invalid)?;
                image = image.crop_imm(x, y, w, h);
            }
        }
    }
    Ok(Page::new(image, Orientation::NoTransforms))
}
