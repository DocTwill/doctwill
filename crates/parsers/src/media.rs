use crate::services::Session;
use doctwill_core::{Builder, Error, Kind, Result, Source, invalid};
use image::{DynamicImage, GenericImageView, ImageFormat, ImageReader};
use std::io::Cursor;

pub(crate) fn check_pixels(out: &Builder, w: u32, h: u32) -> Result<()> {
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > out.limits.max_pixels {
        return Err(Error::Limit("max_pixels", out.limits.max_pixels as usize));
    }
    Ok(())
}
fn avif(bytes: &[u8]) -> Result<DynamicImage> {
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
    let im = avif_decode::Decoder::from_avif(bytes)
        .map_err(invalid)?
        .to_image()
        .map_err(invalid)?;
    Ok(match im {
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
    })
}

// Some Office screenshots are a single uncompressed bitmap wrapped in
// an enhanced metafile. Accept only HEADER / STRETCHDIBITS / EOF. Taking
// a partial bitmap out of a vector drawing would lose labels or overlays.
fn bitmap_in_emf(bytes: &[u8]) -> Option<&[u8]> {
    fn le(b: &[u8], pos: usize) -> Option<usize> {
        Some(u32::from_le_bytes(b.get(pos..pos + 4)?.try_into().ok()?) as usize)
    }
    if bytes.get(40..44)? != b" EMF" || le(bytes, 0)? != 1 || le(bytes, 52)? != 3 {
        return None;
    }
    let header = le(bytes, 4)?;
    if header < 88 || le(bytes, 48)? != bytes.len() {
        return None;
    }
    let body = bytes.get(header..)?;
    let size = le(body, 4)?;
    let record = body.get(..size)?;
    let end = body.get(size..)?;
    if le(record, 0)? != 81
        || le(end, 0)? != 14
        || le(end, 4)? != end.len()
        || le(record, 32)? != 0
        || le(record, 36)? != 0
        || le(record, 48)? != 80
        || le(record, 52)? != 40
        || le(record, 56)? != 120
        || le(record, 64)? != 0
        || le(record, 68)? != 0x00cc0020
    {
        return None;
    }
    let dib = record.get(80..)?;
    let bpp = u16::from_le_bytes(dib.get(14..16)?.try_into().ok()?);
    if le(dib, 0)? != 40
        || le(dib, 16)? != 0
        || !matches!(bpp, 24 | 32)
        || le(record, 60)? != dib.len().checked_sub(40)?
        || le(record, 40)? < le(dib, 4)?
        || le(record, 44)? != le(dib, 8)?
    {
        return None;
    }
    Some(dib)
}

fn decode(bytes: &[u8], out: &Builder) -> Result<DynamicImage> {
    if let Some(dib) = bitmap_in_emf(bytes) {
        use image::{ImageDecoder, codecs::bmp::BmpDecoder};
        let decoder = BmpDecoder::new_without_file_header(Cursor::new(dib)).map_err(invalid)?;
        let (w, h) = decoder.dimensions();
        check_pixels(out, w, h)?;
        return DynamicImage::from_decoder(decoder).map_err(invalid);
    }
    if bytes.get(4..8) == Some(b"ftyp") {
        if matches!(bytes.get(8..12), Some(b"avif" | b"avis")) {
            return avif(bytes);
        }
        let config = heic_rs::DecodeOptions {
            max_pixels: Some(out.limits.max_pixels),
            ..Default::default()
        };
        let im = heic_rs::decode(bytes, &config).map_err(invalid)?;
        return image::RgbImage::from_raw(im.width, im.height, im.data)
            .map(DynamicImage::ImageRgb8)
            .ok_or_else(|| invalid("invalid HEIC dimensions"));
    }
    let reader = || ImageReader::new(Cursor::new(bytes)).with_guessed_format();
    let (width, height) = reader()?.into_dimensions().map_err(invalid)?;
    check_pixels(out, width, height)?;
    reader()?.decode().map_err(invalid)
}

pub fn process(
    out: &mut Builder,
    session: &mut Session,
    source: Source,
    bytes: &[u8],
    standalone: bool,
) -> Result<()> {
    let im = decode(bytes, out)?;
    let (w, h) = im.dimensions();
    check_pixels(out, w, h)?;
    if standalone {
        out.field("width", w);
        out.field("height", h);
    }
    let mut png = Cursor::new(Vec::new());
    im.write_to(&mut png, ImageFormat::Png).map_err(invalid)?;
    let read = standalone
        || session.options.force_ocr
        || (w >= 48 && h >= 20 && u64::from(w) * u64::from(h) >= 4096);
    if let Some(text) = session.image(out, png.get_ref(), (w, h), source.clone(), &[], read)? {
        out.block(&text, Kind::Ocr, source, None)?;
    } else if !session.ocr() && (standalone || session.options.extract_images) {
        let note = format!("[Image {w} × {h}]");
        out.block(&note, Kind::Image, source, None)?;
    }
    Ok(())
}

pub fn embedded(
    out: &mut Builder,
    session: &mut Session,
    source: Source,
    bytes: &[u8],
) -> Result<()> {
    match process(out, session, source, bytes, false) {
        Err(e @ Error::Limit(..)) if !session.ocr() => Err(e),
        Err(error) => {
            session.skipped_image(out, error);
            Ok(())
        }
        Ok(()) => Ok(()),
    }
}
