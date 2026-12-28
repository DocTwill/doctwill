//! Byte signatures are the only way in. A page owns its pixels, so a long
//! TIFF can be processed a page at a time, including after a damaged page.
mod archive;
mod container;
mod dicom;
mod gdi;
mod identify;
mod jpeg;
mod jpeg_ls;
mod legacy;
mod light;
mod modern;
#[cfg(target_family = "wasm")]
pub(crate) use modern::avif_size;
mod opaque;
mod patches;
pub(crate) mod png;
mod svg;
mod texture;
mod tiff;
mod vector;
mod workstation;
pub(crate) use gdi::Words;
pub(crate) use identify::{foreign, identify};
pub(crate) use opaque::opaque;

use crate::{picture::check, route};
use doctwill_core::{Error, Format, Limits, Result, invalid, quietly};
use doctwill_pdf::decoders::Jbig2File;
use image::{
    DynamicImage, GenericImageView, ImageDecoder, ImageFormat, ImageReader, metadata::Orientation,
};
use std::io::Cursor;

pub(crate) struct Page {
    pub image: DynamicImage,
    pub turn: Orientation,
    pub stored: (u32, u32),
    pub warnings: Vec<String>,
}

impl Page {
    pub fn new(image: DynamicImage, turn: Orientation) -> Self {
        Self {
            stored: image.dimensions(),
            image,
            turn,
            warnings: Vec::new(),
        }
    }
}

pub(crate) struct Pages<'a> {
    data: std::borrow::Cow<'a, [u8]>,
    dpi: Option<u32>,
    kind: Format,
    limits: Limits,
    directories: std::vec::IntoIter<u64>,
    /// Where the pages of a DCX file begin
    starts: Vec<u64>,
    /// The pages of a JBIG2 file
    dots: Option<Jbig2File>,
    work: tiff::Work,
    pub more: bool,
}

/// Recognise a file, bound its page directory and decode only as requested.
pub(crate) fn decode<'a>(bytes: &'a [u8], limits: &Limits) -> Result<Pages<'a>> {
    decode_at(bytes, limits, None)
}

pub(crate) fn decode_at<'a>(
    bytes: &'a [u8],
    limits: &Limits,
    dpi: Option<u32>,
) -> Result<Pages<'a>> {
    use std::{borrow::Cow, io::Read};
    if bytes.len() > limits.max_media_bytes {
        return Err(Error::Limit("max_media_bytes", limits.max_media_bytes));
    }
    let compressed = bytes.starts_with(&[0x1f, 0x8b, 8]);
    let data = if compressed {
        let mut decoded = Vec::new();
        flate2::read::GzDecoder::new(bytes)
            .take((limits.max_media_bytes as u64).saturating_add(1))
            .read_to_end(&mut decoded)
            .map_err(invalid)?;
        if decoded.len() > limits.max_media_bytes {
            return Err(Error::Limit("max_media_bytes", limits.max_media_bytes));
        }
        if decoded.starts_with(&[0x1f, 0x8b]) {
            return Err(invalid("nested compressed drawing"));
        }
        Cow::Owned(decoded)
    } else {
        Cow::Borrowed(bytes)
    };
    let kind = identify(&data).ok_or_else(|| {
        let name = foreign(&data).unwrap_or("unknown picture signature");
        Error::Unsupported(name.into())
    })?;
    if compressed && !matches!(kind, Format::Emf | Format::Wmf | Format::Svg) {
        return Err(invalid("not a compressed drawing"));
    }
    if limits.max_entries == 0 {
        return Err(Error::Limit("max_entries", 0));
    }
    let mut dots = None;
    let (offsets, more) = if kind == Format::Tiff {
        tiff::pages(bytes, limits.max_entries)?
    } else if kind == Format::Jbig2 {
        let file = quietly(|| Jbig2File::open(bytes, limits.max_pixels))
            .unwrap_or_else(|_| Err(doctwill_pdf::Error::Image("the decoder panicked".into())))
            .map_err(|error| invalid(format!("Cannot read a JBIG2 picture: {error}")))?;
        let count = file.count();
        let most = count.min(limits.max_entries);
        dots = Some(file);
        ((0..most as u64).collect(), count > most)
    } else {
        archive::dcx(bytes, limits.max_entries).unwrap_or((vec![0], false))
    };
    if offsets.is_empty() {
        return Err(invalid("TIFF has no readable directory"));
    }
    Ok(Pages {
        data,
        dpi,
        kind,
        limits: *limits,
        starts: if kind == Format::Pcx {
            offsets.clone()
        } else {
            Vec::new()
        },
        directories: offsets.into_iter(),
        dots,
        work: tiff::Work::new(limits),
        more,
    })
}

/// How many pixels a PNG or a JPEG has, as its header says.
pub(crate) fn pixels(bytes: &[u8]) -> Option<u64> {
    let (width, height) = match identify(bytes)? {
        Format::Png => (be32(bytes, 16).ok()?, be32(bytes, 20).ok()?),
        Format::Jpeg => doctwill_pdf::decoders::jpeg_dimensions(bytes).ok()?,
        _ => return None,
    };
    Some(u64::from(width) * u64::from(height))
}

/// Whether the bytes are a Windows metafile, compressed or not.
pub(crate) fn is_metafile(bytes: &[u8]) -> bool {
    matches!(identify(bytes), Some(Format::Emf | Format::Wmf))
}

/// A drawing with its own text. Leave ordinary SVG icons on the photo path.
pub(crate) fn is_drawing(bytes: &[u8]) -> bool {
    match identify(bytes) {
        Some(Format::Svg) => memchr::memmem::find(bytes, b"<text").is_some(),
        Some(Format::Emf | Format::Wmf) => true,
        _ => false,
    }
}

/// What a drawing says itself.
pub(crate) enum Said {
    /// The PDF that a Mac version of Office keeps beside the drawing commands, and
    /// the lines of the records for a PDF that cannot be read.
    Pdf(Vec<u8>, Words),
    /// The lines of its text records.
    Lines(Words),
}

impl Said {
    /// Whether it has no words of its own and leaves none out either.
    pub fn nothing(&self) -> bool {
        matches!(self, Self::Lines(words) if words.lines.is_empty()
            && words.unread == 0
            && words.hidden == 0
            && !words.cut)
    }
}

/// Whether [`said`] can find anything in a picture, by its first bytes.
pub(crate) fn may_say(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0x1f, 0x8b, 8]) || is_drawing(bytes)
}

/// How a picture stands in its document.
#[derive(Clone, Copy)]
pub(crate) struct Stand<'a> {
    pub covers: &'a [crate::office_cut::BoxArea],
    /// The part of it that shows.
    pub crop: Option<crate::office_cut::Crop>,
    /// What lies below it is surely dark, so white letters show without a ground of their own.
    pub dark: bool,
}

impl From<Option<crate::office_cut::Crop>> for Stand<'_> {
    fn from(crop: Option<crate::office_cut::Crop>) -> Self {
        Self {
            crop,
            dark: false,
            covers: &[],
        }
    }
}

/// The text of an embedded EMF, WMF or SVG without OCR. Nothing for a
/// metafile that only wraps a bitmap. A crop leaves the words of the part that is left.
pub(crate) fn said<'a>(
    bytes: &[u8],
    limits: &Limits,
    stand: impl Into<Stand<'a>>,
) -> Result<Option<(Format, Said)>> {
    use std::io::Read;
    let stand = stand.into();
    if bytes.len() > limits.max_media_bytes {
        return Err(Error::Limit("max_media_bytes", limits.max_media_bytes));
    }
    let mut decoded = Vec::new();
    let data = if bytes.starts_with(&[0x1f, 0x8b, 8]) {
        flate2::read::GzDecoder::new(bytes)
            .take((limits.max_media_bytes as u64).saturating_add(1))
            .read_to_end(&mut decoded)
            .map_err(invalid)?;
        if decoded.len() > limits.max_media_bytes {
            return Err(Error::Limit("max_media_bytes", limits.max_media_bytes));
        }
        decoded.as_slice()
    } else {
        bytes
    };
    let kind = match identify(data) {
        Some(Format::Svg) if is_drawing(data) => {
            let words = quietly(|| svg::words(data, limits, stand))
                .ok()
                .and_then(Result::ok)
                .unwrap_or_else(|| Words {
                    hidden: 1,
                    ..Default::default()
                });
            return Ok(Some((Format::Svg, Said::Lines(words))));
        }
        Some(kind @ (Format::Emf | Format::Wmf)) if bitmap_in_emf(data).is_none() => kind,
        _ => return Ok(None),
    };
    let drawn = quietly(|| gdi::words(data, limits, kind == Format::Emf, stand))
        .unwrap_or_else(|_| Err(invalid("the metafile reader panicked")))?;
    Ok(Some((
        kind,
        match drawn {
            gdi::Drawn::Pdf(data, words) => Said::Pdf(data.to_vec(), words),
            gdi::Drawn::Records(words) => Said::Lines(words),
        },
    )))
}

impl ExactSizeIterator for Pages<'_> {}
impl Iterator for Pages<'_> {
    type Item = Result<Page>;
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.directories.size_hint()
    }
    fn next(&mut self) -> Option<Self::Item> {
        self.frame().map(|(result, _)| result)
    }
}

impl Pages<'_> {
    /// Keep the reason for a stopped drawing separate from the diagnostic.
    /// An embedded picture can then fall back to its native text records.
    pub(crate) fn frame(&mut self) -> Option<(Result<Page>, bool)> {
        let dir = self.directories.next()?;
        let name = route::describe(self.kind);
        let mut native = false;
        let page = quietly(|| {
            if self.kind == Format::Tiff {
                return tiff::page(&self.data, dir, &self.limits, &mut self.work);
            }
            if let Some(file) = &self.dots {
                let (w, h, dots) = file.page(dir as usize);
                let image = workstation::from_bytes(w, h, 1, dots)?;
                return Ok(Page::new(image, Orientation::NoTransforms));
            }
            // Only the pages of a DCX file begin behind its start. Each ends where another begins.
            let next = self.starts.iter().filter(|&&start| start > dir).min();
            let end = next.map_or(self.data.len(), |&next| next as usize);
            let data = &self.data[dir as usize..end];
            page(self.kind, data, &self.limits, self.dpi)
        })
        .unwrap_or_else(|_| Err(invalid("the decoder panicked")))
        .map_err(|err| match err {
            Error::Limit(gdi::DRAWING_WORK, _) => {
                native = true;
                invalid(format!(
                    "Cannot read {name}: metafile exceeds drawing work limit"
                ))
            }
            Error::Limit(..) | Error::Unsupported(_) => err,
            Error::Invalid(msg) => invalid(format!("Cannot read {name}: {msg}")),
            _ => invalid(format!("Cannot read {name}: {err}")),
        });
        Some((page, native))
    }
}

fn page(kind: Format, bytes: &[u8], limits: &Limits, dpi: Option<u32>) -> Result<Page> {
    use Format::*;
    let map = (kind == Pnm).then(|| workstation::floats(bytes)).flatten();
    let mut im = match kind {
        Pnm if map.is_some() => light::floats(&map.unwrap(), limits)?,
        Avif => return modern::avif(bytes, limits),
        Heic => modern::heic(bytes, limits)?,
        Jxr => return modern::xr(bytes, limits),
        Jp2 => modern::jp2(bytes, limits)?,
        Jxl => {
            return Ok(Page::new(
                roomy(|| jxl(bytes, limits))?,
                Orientation::NoTransforms,
            ));
        }
        Ico => return legacy::icon(bytes, limits),
        Dib => return dib(bytes, limits),
        // Some writers leave bfOffBits zero and put the scanlines
        // immediately after the DIB header and colour table.
        Bmp if le32(bytes, 10) == Some(0) => return dib(&bytes[14..], limits),
        Pcx => legacy::pcx(bytes, limits)?,
        Psd => legacy::psd(bytes, limits)?,
        Eps => return legacy::eps(bytes, limits),
        Pict => legacy::pict(bytes, limits)?,
        Sgi => workstation::sgi(bytes, limits)?,
        Ras => workstation::sun(bytes, limits)?,
        Xbm => workstation::xbm(bytes, limits)?,
        Xpm => workstation::xpm(bytes, limits)?,
        Xwd => workstation::xwd(bytes, limits)?,
        Wbmp => workstation::wbmp(bytes, limits)?,
        Qoi => workstation::qoi(bytes, limits)?,
        Hdr => light::hdr(bytes, limits)?,
        Exr => light::exr(bytes, limits)?,
        Dpx => light::dpx(bytes, limits)?,
        Cin => light::cineon(bytes, limits)?,
        Fits => light::fits(bytes, limits)?,
        Dds => texture::dds(bytes, limits)?,
        Iff => archive::iff(bytes, limits)?,
        Gem => archive::gem(bytes, limits)?,
        Pix => archive::pix(bytes, limits)?,
        Pgx => archive::pgx(bytes, limits)?,
        Pic => archive::pictor(bytes, limits)?,
        Pcd => return archive::photo_cd(bytes, limits),
        Cals => return archive::cals(bytes, limits),
        Dcm => return dicom::read(bytes, limits),
        Png if matches!(bytes[0], 0x8a | 0x8b) => {
            let (kind, first) = archive::first_of_network(bytes)?;
            return page(kind, &first, limits, dpi);
        }
        Emf | Wmf => {
            if let Some(data) = bitmap_in_emf(bytes) {
                return dib(data, limits);
            }
            return gdi::render(bytes, limits, dpi, kind == Emf);
        }
        Svg => return svg::render(bytes, limits, dpi),
        _ => {
            let format = match kind {
                Png => ImageFormat::Png,
                Jpeg => ImageFormat::Jpeg,
                Bmp => ImageFormat::Bmp,
                Gif => ImageFormat::Gif,
                Webp => ImageFormat::WebP,
                Pnm => ImageFormat::Pnm,
                Tga => ImageFormat::Tga,
                _ => return Err(Error::Unsupported(route::describe(kind).into())),
            };
            return raster(bytes, format, limits);
        }
    };
    check(limits, im.width(), im.height())?;
    if matches!(kind, Sgi | Qoi | Exr | Dpx | Dds) {
        uncovered(&mut im);
    }
    Ok(Page::new(im, Orientation::NoTransforms))
}

/// Some programs leave zeros in the fourth part of each pixel. A picture without any cover would be an
/// empty page, so it is shown as if it had none of these parts.
fn uncovered(im: &mut DynamicImage) {
    let (samples, size) = match im {
        DynamicImage::ImageRgba8(im) => (im.as_mut(), 4),
        DynamicImage::ImageLumaA8(im) => (im.as_mut(), 2),
        _ => return,
    };
    if samples.iter().skip(size - 1).step_by(size).all(|&v| v == 0) {
        let covers = samples.iter_mut().skip(size - 1).step_by(size);
        covers.for_each(|v| *v = 255);
    }
}

/// A decoder that calls itself for each level that a file describes can need more than the 2 MiB of an
/// ordinary Rust thread, or the 512 KiB of some systems. Who called us decides how much is there, so the
/// work gets a thread with room.
fn roomy<T: Send>(work: impl FnOnce() -> Result<T> + Send) -> Result<T> {
    // A browser starts no thread. How much stack there is was set when the program was linked.
    if cfg!(target_family = "wasm") {
        return quietly(work).unwrap_or_else(|_| Err(invalid("the decoder panicked")));
    }
    std::thread::scope(|scope| {
        let thread = std::thread::Builder::new().stack_size(16 << 20);
        let thread = thread.spawn_scoped(scope, || quietly(work))?;
        match thread.join() {
            Ok(Ok(result)) => result,
            _ => Err(invalid("the decoder panicked")),
        }
    })
}

/// Frames that the first picture of a JPEG XL file can be painted on. The decoder calls itself for
/// each one, so the stack sets an end. Programs that save layers write some dozens.
const LAYERS: usize = 500;

/// A JPEG XL file up to its first whole picture. Reads the headers of the frames, paints nothing, and stops past
/// the limit of frames.
fn opened(bytes: &[u8]) -> jxl_oxide::Result<Option<jxl_oxide::JxlImage>> {
    use jxl_oxide::{InitializeResult, JxlImage};
    let part = |at: usize| &bytes[at..bytes.len().min(at + 4096)];
    let (mut at, mut start) = (0, JxlImage::builder().build_uninit());
    let mut image = loop {
        let used = start.feed_bytes(part(at))?;
        at += used;
        match start.try_init()? {
            InitializeResult::Initialized(image) => break image,
            InitializeResult::NeedMoreData(_) if used == 0 => return Ok(None),
            InitializeResult::NeedMoreData(more) => start = more,
        }
    };
    while image.num_loaded_keyframes() == 0 && image.num_loaded_frames() <= LAYERS {
        let used = image.feed_bytes(part(at))?;
        if used == 0 {
            break;
        }
        at += used;
    }
    Ok(Some(image))
}

/// The frames that come before the first whole picture.
fn layers(image: &jxl_oxide::JxlImage) -> usize {
    let below = |i: &usize| image.frame(*i).is_some_and(|f| !f.header().is_keyframe());
    (0..image.num_loaded_frames()).take_while(below).count()
}

fn jxl(bytes: &[u8], limits: &Limits) -> Result<DynamicImage> {
    let mut decoder = jxl_oxide::integration::JxlDecoder::new(bytes).map_err(invalid)?;
    // JPEG XL applies its codestream orientation as part of rendering.
    // JPEG XL allocates float grids and temporary wavelet planes.
    // Its tracker uses bytes, not output samples.
    let (w, h) = decoder.dimensions();
    check(limits, w, h)?;
    // What is damaged before the first picture is the decoder's to tell.
    if let Ok(Some(image)) = opened(bytes) {
        if layers(&image) > LAYERS {
            return Err(invalid(format!(
                "more than {LAYERS} frames make up the picture"
            )));
        }
        if patches::too_many(&image) {
            return Err(invalid(format!(
                "its patches cover the picture more than {} times",
                patches::TIMES
            )));
        }
    }
    let mut cap = allocation(limits);
    cap.max_alloc = Some(
        limits
            .max_pixels
            .saturating_mul(32)
            .saturating_add(limits.max_media_bytes as u64),
    );
    decoder.set_limits(cap).map_err(invalid)?;
    DynamicImage::from_decoder(decoder).map_err(|e| {
        if e.to_string().contains("allocate") {
            invalid("JPEG XL exceeded the decoder memory budget")
        } else {
            invalid(e)
        }
    })
}

fn allocation(limits: &Limits) -> image::Limits {
    // Include scratch space for planar channels, transforms and wide samples.
    let mut cap = image::Limits::default();
    cap.max_alloc = Some(
        limits
            .max_pixels
            .saturating_mul(16)
            .saturating_add(limits.max_media_bytes as u64),
    );
    cap
}

fn raster(bytes: &[u8], format: ImageFormat, limits: &Limits) -> Result<Page> {
    if format == ImageFormat::Pnm
        && bytes.starts_with(b"P7")
        && let Some(pam) = identify::pnm(bytes)
        && pam.cmyk
    {
        check(limits, pam.width, pam.height)?;
        let mut image = image::RgbImage::new(pam.width, pam.height);
        let max = pam.maximum;
        let depth = if max > 255 { 2 } else { 1 };
        for (pixel, samples) in image.pixels_mut().zip(pam.body.chunks_exact(4 * depth)) {
            let mut inks = [0; 4];
            for (ink, s) in inks.iter_mut().zip(samples.chunks_exact(depth)) {
                let sample = if depth == 1 {
                    u32::from(s[0])
                } else {
                    u32::from(u16::from_be_bytes([s[0], s[1]]))
                };
                *ink = 255
                    * max
                        .checked_sub(sample)
                        .ok_or_else(|| invalid("CMYK PAM sample exceeds MAXVAL"))?
                    / max;
            }
            pixel.0 = [0, 1, 2].map(|i| ((inks[i] * inks[3] + 127) / 255) as u8);
        }
        return Ok(Page::new(image.into(), Orientation::NoTransforms));
    }
    if format == ImageFormat::Jpeg {
        if jpeg::rare(bytes) {
            let samples = jpeg::samples(bytes, limits)?;
            let short = samples.short;
            let mut page = Page::new(samples.picture()?, Orientation::NoTransforms);
            if short {
                page.warnings.push(crate::media::EARLY_JPEG.into());
            }
            return Ok(page);
        }
        let (w, h) = doctwill_pdf::decoders::jpeg_dimensions(bytes).map_err(invalid)?;
        check(limits, w, h)?;
    }
    if format == ImageFormat::WebP {
        webp(bytes, limits)?;
    }
    if format == ImageFormat::Gif {
        gif(bytes, limits)?;
    }
    if format == ImageFormat::Png && bytes.len() >= 24 {
        check(limits, be32(bytes, 16)?, be32(bytes, 20)?)?;
        let stripped = png::without_profiles(bytes, false)?;
        let decode_png = |data: &[u8]| -> Result<Page> {
            use image::{AnimationDecoder, codecs::png::PngDecoder};

            let mut decoder =
                PngDecoder::with_limits(Cursor::new(data), allocation(limits)).map_err(invalid)?;
            if decoder.is_apng().map_err(invalid)? {
                // An APNG may have an independent poster before its first frame.
                let turn = decoder.orientation().unwrap_or(Orientation::NoTransforms);
                if data.get(24) == Some(&16) {
                    drop(decoder);
                    return Ok(Page::new(png::first_16(data, limits)?, turn));
                }
                let frame = decoder
                    .apng()
                    .map_err(invalid)?
                    .into_frames()
                    .next()
                    .ok_or_else(|| invalid("missing animation frame"))?
                    .map_err(invalid)?;
                return Ok(Page::new(frame.into_buffer().into(), turn));
            }
            decoded(decoder, limits, true)
        };
        return decode_png(&stripped).or_else(|err| {
            // A damaged animation sequence can still have a complete,
            // independently decodable default picture.
            match png::without_profiles(&stripped, true)? {
                std::borrow::Cow::Owned(still) => decode_png(&still),
                std::borrow::Cow::Borrowed(_) => Err(err),
            }
        });
    }
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    reader.limits(allocation(limits));
    let decoder = reader.into_decoder().map_err(invalid)?;
    decoded(decoder, limits, true)
}

fn decoded(mut decoder: impl ImageDecoder, limits: &Limits, exif: bool) -> Result<Page> {
    let (w, h) = decoder.dimensions();
    check(limits, w, h)?;
    decoder.set_limits(allocation(limits)).map_err(invalid)?;
    let orientation = if exif {
        decoder.orientation().unwrap_or(Orientation::NoTransforms)
    } else {
        Orientation::NoTransforms
    };
    Ok(Page::new(
        DynamicImage::from_decoder(decoder).map_err(invalid)?,
        orientation,
    ))
}

fn dib(bytes: &[u8], limits: &Limits) -> Result<Page> {
    let decoder = image::codecs::bmp::BmpDecoder::new_without_file_header(Cursor::new(bytes))
        .map_err(invalid)?;
    decoded(decoder, limits, false)
}

fn le16(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..)?.first_chunk().copied()?))
}
fn le32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..)?.first_chunk().copied()?))
}
fn be16(b: &[u8], at: usize) -> Result<u16> {
    b.get(at..)
        .and_then(|v| v.first_chunk())
        .copied()
        .map(u16::from_be_bytes)
        .ok_or_else(|| invalid("short picture header"))
}
fn be32(b: &[u8], at: usize) -> Result<u32> {
    b.get(at..)
        .and_then(|v| v.first_chunk())
        .copied()
        .map(u32::from_be_bytes)
        .ok_or_else(|| invalid("short picture header"))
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

/// GIF logical screen and first frame each cause an allocation. No later
/// frame is read, however many the file appends.
fn gif(b: &[u8], limits: &Limits) -> Result<()> {
    let bad = || invalid("short GIF header");
    let (w, h) = (
        u32::from(le16(b, 6).ok_or_else(bad)?),
        u32::from(le16(b, 8).ok_or_else(bad)?),
    );
    check(limits, w, h)?;
    let flags = *b.get(10).ok_or_else(bad)?;
    let mut i = 13
        + if flags & 128 == 0 {
            0
        } else {
            6usize << (flags & 7)
        };
    while b.get(i) == Some(&0x21) {
        i += 2;
        loop {
            let n = usize::from(*b.get(i).ok_or_else(bad)?);
            i += 1 + n;
            if n == 0 {
                break;
            }
        }
    }
    if b.get(i) != Some(&0x2c) {
        return Err(bad());
    }
    let fw = u32::from(le16(b, i + 5).ok_or_else(bad)?);
    let fh = u32::from(le16(b, i + 7).ok_or_else(bad)?);
    check(limits, fw, fh)?;

    Ok(())
}

/// A VP8/VP8L bitstream may disagree with the extended canvas, including
/// in the first animation frame. Validate RIFF lengths before EXIF access.
fn webp(b: &[u8], limits: &Limits) -> Result<()> {
    let bad = || invalid("invalid WebP chunk");
    let end = (le32(b, 4).ok_or_else(bad)? as usize)
        .saturating_add(8)
        .min(b.len());
    let mut data = b.get(12..end).ok_or_else(bad)?;
    let mut frame = false;
    let mut found = false;
    let u24_at = |b: &[u8], i| -> Result<u32> {
        let p = b.get(i..).and_then(|v: &[u8]| v.get(..3)).ok_or_else(bad)?;
        Ok(u32::from_le_bytes([p[0], p[1], p[2], 0]) + 1)
    };
    let mut count = 0;
    while data.len() >= 8 {
        count += 1;
        if count > limits.max_entries {
            return Err(Error::Limit("max_entries", limits.max_entries));
        }
        let len = le32(data, 4).ok_or_else(bad)? as usize;
        let body = data.get(8..).and_then(|v| v.get(..len)).ok_or_else(bad)?;
        match &data[..4] {
            b"VP8X" => check(limits, u24_at(body, 4)?, u24_at(body, 7)?)?,
            b"ANMF" if !frame => {
                check(limits, u24_at(body, 6)?, u24_at(body, 9)?)?;
                webp_frame(body.get(16..).ok_or_else(bad)?, limits)?;
                frame = true;
                found = true;
            }
            b"VP8 " | b"VP8L" => {
                webp_frame(data, limits)?;
                found = true;
            }
            _ => (),
        }
        data = data.get(8 + len + (len & 1)..).unwrap_or_default();
    }
    if !found {
        return Err(bad());
    }
    Ok(())
}
fn webp_frame(mut data: &[u8], limits: &Limits) -> Result<()> {
    let bad = || invalid("short WebP frame");
    if data.starts_with(b"ALPH") {
        let len = le32(data, 4).ok_or_else(bad)? as usize;
        data = data.get(8 + len + (len & 1)..).ok_or_else(bad)?;
    }
    let (w, h) = if data.starts_with(b"VP8L") {
        let v = le32(data, 9).ok_or_else(bad)?;
        ((v & 0x3fff) + 1, ((v >> 14) & 0x3fff) + 1)
    } else if data.starts_with(b"VP8 ") {
        (
            u32::from(le16(data, 14).ok_or_else(bad)? & 0x3fff),
            u32::from(le16(data, 16).ok_or_else(bad)? & 0x3fff),
        )
    } else {
        return Err(bad());
    };
    check(limits, w, h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_decoder_has_more_stack_than_the_thread_that_asks() {
        fn deep(level: usize) -> usize {
            let frame = std::hint::black_box([level; 128]);
            if level == 0 {
                return frame[0];
            }
            deep(level - 1) + usize::from(frame[127] == level)
        }
        // At least 4 MiB: 4,096 levels of 1 KiB.
        let small = std::thread::Builder::new().stack_size(256 << 10);
        let asked = small.spawn(|| roomy(|| Ok(deep(4096)))).unwrap().join();
        assert_eq!(asked.unwrap().unwrap(), 4096);
        assert!(roomy(|| -> Result<()> { panic!("a fault in a decoder") }).is_err());
    }

    #[test]
    fn only_a_metafile_may_hold_text_of_its_own() {
        use std::io::Write;
        let mut emf = vec![0; 108];
        emf[0] = 1;
        emf[40..44].copy_from_slice(b" EMF");
        let mut packed = flate2::write::GzEncoder::new(Vec::new(), Default::default());
        packed.write_all(&emf).unwrap();
        let wmf = b"\xd7\xcd\xc6\x9a".to_vec();
        for file in [emf, packed.finish().unwrap(), wmf] {
            assert!(may_say(&file));
        }
        for file in [&b"\x89PNG\r\n\x1a\n"[..], b"\xff\xd8\xff", b"<svg/>", b""] {
            assert!(!may_say(file));
            assert!(said(file, &Limits::default(), None).unwrap().is_none());
        }
    }

    #[test]
    fn a_picture_on_thousands_of_frames_is_refused() {
        // Eight frames, each painted on the one before
        let mut frames = [0; 53];
        frames[0] = 0x42;
        (frames[27], frames[40]) = (4, 4);
        let file = |n| [&[0xff, 0x0a, 0xdf, 0x0a][..], &frames.repeat(n)].concat();
        let count = |file: &[u8]| layers(&opened(file).unwrap().unwrap());
        assert_eq!(count(&file(10)), 80);
        // As deep as it goes, the stack is enough.
        assert_eq!(count(&file(62)), 496);
        assert!(roomy(|| jxl(&file(62), &Limits::default())).is_err());
        for n in [100, 1_000, 400_000] {
            let file = file(n);
            let error = roomy(|| jxl(&file, &Limits::default())).unwrap_err();
            assert!(
                error.to_string().contains("more than 500 frames"),
                "{error}"
            );
        }
    }

    /// A grey picture of 64 x 64 whose last frame puts the first one down
    /// again, as often as the bits after `list` say.
    const PATCHED: &str = "ff0af8017e80a0b811080602002c001b120110c0fb87840860000826104040014509\
        002c001b120110c0fb079908600058601000";
    const TWICE: &str = "58000a29a20160fdf54510c6ff1b120110c0fb8781086000";
    const FULL: &str = "58000a29a60160fdf54510c6ff7f4322000278ff3010010c";
    /// 4,294,967,295 times, one more than 32 bits can add to the decoder's count
    const WRAPS: &str = "70000a29ae0100d65fdffa118411e0fffeffffff0d890008e0fdc3400430";
    /// 1,000 x 1,000, and 250,000 times
    const LONG: &str = "ff0a3a1fe87c80a0b811080602002c001b120110c0fb87840860000826104040014509\
        002c001b120110c0fb0799086000586010\
        0070000a29ae0100d65fdffa118412d2f9f38fd03724022080f70f0311c000";

    fn bytes(parts: &[&str]) -> Vec<u8> {
        let digits: Vec<u8> = parts.concat().bytes().filter(|b| *b > b' ').collect();
        let byte = |pair: &[u8]| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16);
        digits.chunks(2).map(|pair| byte(pair).unwrap()).collect()
    }

    #[test]
    fn patches_that_cover_a_picture_without_end_are_refused() {
        let read = |file: &[u8]| roomy(|| jxl(file, &Limits::default()));
        for list in [TWICE, FULL] {
            let image = read(&bytes(&[PATCHED, list])).unwrap();
            assert_eq!(image.dimensions(), (64, 64));
        }
        for file in [bytes(&[PATCHED, WRAPS]), bytes(&[LONG])] {
            let error = read(&file).unwrap_err().to_string();
            assert!(error.contains("more than 64 times"), "{error}");
            // A file that ends early is painted as far as it goes.
            for end in 1..file.len() {
                let _ = read(&file[..end]);
            }
        }
    }
}
