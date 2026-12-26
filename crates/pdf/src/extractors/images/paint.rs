//! Decode a painted image for OCR. The raw extraction API deliberately keeps
//! its original samples. A mask belongs to an occurrence on a page, and its
//! background may differ even when several pages share the same XObject.
use super::{
    ccitt_bilevel, decode_ranges, devicen_ink_count, extract_image_from_xobject,
    extract_image_from_xobject_at, parse_color_space, parse_filter_chain, ColorSpace, ImageData,
    PdfFilter, PdfImage, PdfImageHandle, PdfImageSource,
};
use crate::{
    decoders::{self, StreamDecoder},
    error::{Error, Result},
    object::{Dict, Object, ObjectRef},
    PdfDocument,
};
use image::{DynamicImage, GrayImage, Rgb, RgbImage};
use std::{cell::RefCell, collections::HashMap};

type Entries = HashMap<String, Object>;

fn invalid() -> Error {
    Error::Image("invalid or unsupported PDF image or mask".into())
}

fn number(o: &Object) -> Result<f32> {
    o.as_integer()
        .map(|i| i as f32)
        .or_else(|| o.as_real().map(|f| f as f32))
        .filter(|f| f.is_finite())
        .ok_or_else(invalid)
}

fn integer(o: &Object) -> Option<i64> {
    o.as_integer().or_else(|| {
        o.as_real()
            .filter(|v| v.fract() == 0. && v.abs() <= u32::MAX as f64)
            .map(|v| v as i64)
    })
}

#[derive(Clone, Copy)]
struct Budget {
    pixels: u64,
    bytes: usize,
}

impl Budget {
    fn check(self, w: u32, h: u32) -> Result<()> {
        if w == 0 || h == 0 || u64::from(w) * u64::from(h) > self.pixels {
            return Err(Error::Image("PDF image or mask exceeds max_pixels".into()));
        }
        Ok(())
    }
}

// Resolve only the fields used here. Resolving a whole dictionary recursively
// would follow cycles through its masks, colour spaces or metadata.
fn resolve(doc: &PdfDocument, dict: &mut Dict, name: &str) -> Result<()> {
    if let Some(o) = dict.get_mut(name) {
        if o.as_reference().is_some() {
            *o = doc.resolve_object(o)?;
        }
        if let Object::Array(items) = o {
            if items.len() > 32 {
                return Err(invalid());
            }
            for v in items {
                if v.as_reference().is_some() {
                    *v = doc.resolve_object(v)?;
                }
            }
        }
    }
    Ok(())
}

struct Plane {
    dict: Dict,
    data: bytes::Bytes,
    id: Option<ObjectRef>,
    width: u32,
    height: u32,
    depth: u8,
    stencil: bool,
    // Number of complete source rows in a truncated soft mask.
    valid_rows: Option<u32>,
}

impl Plane {
    fn auxiliary(doc: &PdfDocument, obj: Object, id: ObjectRef, cap: usize) -> Result<Vec<u8>> {
        let Object::Stream { mut dict, data } = obj else {
            return Err(invalid());
        };
        if data.len() > 64 << 20 {
            return Err(invalid());
        }
        resolve(doc, &mut dict, "Filter")?;
        let filters = parse_filter_chain(&dict);
        if filters.len() > 8 {
            return Err(invalid());
        }
        let mut bytes = doc.decode_stream_with_encryption(
            &Object::Stream {
                dict: Dict::default(),
                data,
            },
            id,
        )?;
        for filter in filters {
            bytes = match filter {
                PdfFilter::FlateDecode => {
                    decoders::FlateDecoder::with_limit(cap as u64 + 1).decode(&bytes)?
                }
                PdfFilter::ASCIIHexDecode => decoders::AsciiHexDecoder.decode(&bytes)?,
                PdfFilter::ASCII85Decode if bytes.len() <= 16 << 20 => {
                    decoders::Ascii85Decoder.decode(&bytes)?
                }
                PdfFilter::RunLengthDecode => run_length(&bytes, cap)?,
                PdfFilter::LZWDecode => lzw(&bytes, cap, true)?,
                _ => return Err(invalid()),
            };
        }
        if bytes.len() > cap {
            return Err(invalid());
        }
        Ok(bytes)
    }

    fn new(
        doc: &PdfDocument,
        object: Object,
        id: Option<ObjectRef>,
        limit: Budget,
    ) -> Result<Self> {
        let Object::Stream { mut dict, data } = object else {
            return Err(invalid());
        };
        if data.len() > limit.bytes {
            return Err(Error::Image("PDF image exceeds max_media_bytes".into()));
        }
        for name in [
            "Width",
            "Height",
            "BitsPerComponent",
            "ImageMask",
            "Decode",
            "DecodeParms",
            "Filter",
            "Matte",
            "Interpolate",
            "SMaskInData",
        ] {
            resolve(doc, &mut dict, name)?;
        }
        // §7.3.10 permits a reference at each parameter, as well as a
        // reference to the whole dictionary. Keep JBIG2Globals indirect:
        // its stream needs its own object number for decryption.
        if let Some(parms) = dict.get_mut("DecodeParms") {
            let groups = match parms {
                Object::Array(v) => v.as_mut_slice(),
                single => std::slice::from_mut(single),
            };
            for entry in groups {
                if let Object::Dictionary(params) = entry {
                    for field in [
                        "Predictor",
                        "Columns",
                        "Colors",
                        "BitsPerComponent",
                        "EarlyChange",
                        "Rows",
                        "K",
                        "BlackIs1",
                        "EndOfLine",
                        "EncodedByteAlign",
                        "EndOfBlock",
                    ] {
                        resolve(doc, params, field)?;
                    }
                }
            }
        }
        let dimension = |key: &str| {
            dict.get(key)
                .and_then(integer)
                .and_then(|v| u32::try_from(v).ok())
                .ok_or_else(invalid)
        };
        let (width, height) = (dimension("Width")?, dimension("Height")?);
        limit.check(width, height)?;
        let stencil = dict.get("ImageMask").and_then(Object::as_bool) == Some(true);
        // A fax or JBIG2 bitstream is always bilevel, even when an
        // exporter leaves the depth out or declares an eight-bit output.
        let depth = match parse_filter_chain(&dict).last() {
            Some(PdfFilter::CCITTFaxDecode | PdfFilter::JBIG2Decode) => 1,
            Some(PdfFilter::DCTDecode) => 8,
            _ => match dict.get("BitsPerComponent") {
                Some(o) => u8::try_from(integer(o).ok_or_else(invalid)?).map_err(|_| invalid())?,
                None if stencil => 1,
                None => 8,
            },
        };
        dict.insert("BitsPerComponent".into(), Object::Integer(i64::from(depth)));
        dict.insert("Width".into(), Object::Integer(i64::from(width)));
        dict.insert("Height".into(), Object::Integer(i64::from(height)));
        if !matches!(depth, 1 | 2 | 4 | 8 | 16) || (stencil && depth != 1) {
            return Err(invalid());
        }
        Ok(Self {
            dict,
            data,
            id,
            width,
            height,
            depth,
            stencil,
            valid_rows: None,
        })
    }

    fn mask(&self, doc: &PdfDocument, limit: Budget) -> Result<Mask> {
        // Table 89: a soft mask overrides both kinds of explicit Mask.
        for (key, soft) in [("SMask", true), ("Mask", false)] {
            let Some(value) = self.dict.get(key) else {
                continue;
            };
            // §7.3.10: a reference to an absent object represents null.
            let Ok(entry) = doc.resolve_object(value) else {
                continue;
            };
            match entry {
                Object::Array(ranges) if !soft => return Ok(Mask::Key(ranges)),
                obj @ Object::Stream { .. } => {
                    let mut mask = Self::new(doc, obj, value.as_reference(), limit)?;
                    mask.valid_rows = Some(mask.height);
                    if mask.dict.contains_key("OC") {
                        return Err(Error::Image("optional content on PDF image mask".into()));
                    }
                    // A mask supplies samples, never another image to paint.
                    // Ignoring its own Mask entries also terminates cycles.
                    mask.dict.remove("Mask");
                    mask.dict.remove("SMask");
                    mask.dict
                        .insert("Subtype".into(), Object::Name("Image".into()));
                    if !soft {
                        mask.stencil = true;
                    }
                    if mask.stencil && mask.depth != 1 {
                        return Err(invalid());
                    }
                    // Both grids cover the same unit square. Keep the finer
                    // resolution along each axis, including text only in alpha.
                    limit.check(self.width.max(mask.width), self.height.max(mask.height))?;
                    return Ok(Mask::Image(mask));
                }
                _ => continue,
            }
        }
        Ok(Mask::None)
    }

    // Decrypt first and cap expanding filters independently of the raster
    // decoder. An image may claim a tiny width and carry an enormous stream.
    fn unpack(
        &mut self,
        doc: &PdfDocument,
        limit: Budget,
        channels: usize,
    ) -> Result<Option<PdfFilter>> {
        use PdfFilter::*;
        let filters = parse_filter_chain(&self.dict);
        let filter_count = match self.dict.get("Filter") {
            None | Some(Object::Null) => 0,
            Some(Object::Name(_)) => 1,
            Some(Object::Array(a)) => a.len(),
            _ => return Err(invalid()),
        };
        if filters.len() != filter_count || filters.len() > 8 || !matches!(channels, 1 | 3 | 4) {
            return Err(invalid());
        }
        let parms = self.dict.remove("DecodeParms");
        self.dict.remove("Filter");
        if let Some(id) = self.id.filter(|_| doc.is_encrypted()) {
            let encrypted = Object::Stream {
                dict: Dict::default(),
                data: std::mem::take(&mut self.data),
            };
            self.data = doc.decode_stream_with_encryption(&encrypted, id)?.into();
        }
        let row = (self.width as usize * channels * usize::from(self.depth)).div_ceil(8);
        let expected = row * self.height as usize;
        for (i, filter) in filters.iter().enumerate() {
            let parameter = match &parms {
                Some(Object::Array(a)) => a.get(i),
                o => o.as_ref(),
            };
            let param = parameter.and_then(Object::as_dict);
            let int = |k: &str, default| {
                param
                    .and_then(|d| d.get(k))
                    .and_then(integer)
                    .unwrap_or(default)
            };
            let last = i + 1 == filters.len();
            // Limit the final filter to the sample prefix, including the
            // predictor's own row framing. Padding beyond the declared
            // image never has to be decoded, even for a compressed bomb.
            let predictor = int("Predictor", 1);
            let mut prediction = None;
            let mut cap = if last { expected } else { limit.bytes };
            if predictor != 1 && matches!(filter, FlateDecode | LZWDecode | RunLengthDecode) {
                let columns = int("Columns", 1);
                let colors = int("Colors", 1);
                let depth = int("BitsPerComponent", 8);
                // Some producers spell RGB as one colour and three
                // columns per pixel. Bound bytes rather than columns.
                if !(1..=cap as i64 * 8).contains(&columns)
                    || !(1..=32).contains(&colors)
                    || !matches!(depth, 1 | 2 | 4 | 8 | 16)
                    || usize::try_from(columns * colors * depth).is_err()
                {
                    return Err(invalid());
                }
                let params = decoders::DecodeParams {
                    predictor,
                    columns: columns as usize,
                    colors: colors as usize,
                    bits_per_component: depth as usize,
                };
                let stride = params.pixel_bytes_per_row();
                if stride < params.colors || stride > cap {
                    return Err(invalid());
                }
                if last {
                    cap = expected
                        .div_ceil(stride)
                        .checked_mul(params.bytes_per_row())
                        .ok_or_else(invalid)?;
                }
                prediction = Some(params);
            }
            let data = &self.data;
            let mut bytes = match filter {
                FlateDecode if last => {
                    if let Some(pixels) = decoders::FlateDecoder::image(data, cap) {
                        pixels
                    } else {
                        use std::io::Read;
                        let mut pixels = Vec::new();
                        let decoded = flate2::read::ZlibDecoder::new(&data[..])
                            .take(cap as u64)
                            .read_to_end(&mut pixels);
                        if decoded.is_ok() || pixels.len() == cap {
                            pixels
                        } else {
                            decoders::FlateDecoder::with_limit(cap as u64 + 1).decode(data)?
                        }
                    }
                }
                FlateDecode => decoders::FlateDecoder::with_limit(cap as u64 + 1).decode(data)?,
                ASCIIHexDecode => decoders::AsciiHexDecoder.decode(data)?,
                ASCII85Decode if data.len() <= limit.bytes / 4 => {
                    decoders::Ascii85Decoder.decode(data)?
                }
                RunLengthDecode => run_length(data, cap + usize::from(!last))?,
                LZWDecode => lzw(data, cap + usize::from(!last), int("EarlyChange", 1) != 0)?,
                DCTDecode | JPXDecode | JBIG2Decode | CCITTFaxDecode if last => {
                    if data.len() > limit.bytes {
                        return Err(invalid());
                    }
                    match filter {
                        DCTDecode => {
                            let (w, h) = decoders::jpeg_dimensions(data)?;
                            limit.check(w, h)?;
                            self.dimensions(w, h);
                        }
                        // Use the same packet and working memory bounds as
                        // other PDF streams, even when the media limit is low.
                        JPXDecode => {
                            decoders::check_jpx(data, limit.pixels, 16 * 32_000_000 + (64 << 20))?
                        }
                        CCITTFaxDecode => {
                            // The fax decoder takes 16-bit row widths. Its
                            // own stride must fit before we crop to Width.
                            let cols = u16::try_from(int("Columns", self.width.into()))
                                .map_err(|_| invalid())?;
                            limit.check(cols.into(), self.height)?;
                            if channels != 1 || int("Rows", 0) < 0 {
                                return Err(invalid());
                            }
                        }
                        _ => {}
                    }
                    if let Some(p) = parameter {
                        self.dict.insert("DecodeParms".into(), p.clone());
                    }
                    return Ok(Some(filter.clone()));
                }
                _ => return Err(invalid()),
            };
            if !last && bytes.len() > cap {
                return Err(invalid());
            }
            bytes.truncate(cap);
            if let Some(params) = prediction {
                bytes = decoders::decode_predictor(&bytes, &params)?;
            }
            self.data = bytes.into();
        }
        if self.data.len() < expected {
            if self.valid_rows.is_none() || self.data.len() < row {
                return Err(Error::Image("short PDF image sample stream".into()));
            }
            self.valid_rows = Some((self.data.len() / row) as u32);
            let mut padded = self.data.to_vec();
            padded.resize(expected, 0);
            self.data = padded.into();
        }
        self.data.truncate(expected);
        Ok(None)
    }
}

fn run_length(mut bytes: &[u8], cap: usize) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    while let Some((&code, rest)) = bytes.split_first() {
        if code == 128 || out.len() == cap {
            break;
        }
        if code < 128 {
            let count = (usize::from(code) + 1).min(cap - out.len());
            let (literal, tail) = rest.split_at_checked(count).ok_or_else(invalid)?;
            out.extend_from_slice(literal);
            bytes = tail;
        } else {
            let (&value, tail) = rest.split_first().ok_or_else(invalid)?;
            out.resize(cap.min(out.len() + 257 - usize::from(code)), value);
            bytes = tail;
        }
    }
    Ok(out)
}

fn lzw(mut bytes: &[u8], cap: usize, early: bool) -> Result<Vec<u8>> {
    use weezl::{decode::Decoder, BitOrder, LzwStatus};
    let mut decoder = if early {
        Decoder::with_tiff_size_switch(BitOrder::Msb, 8)
    } else {
        Decoder::new(BitOrder::Msb, 8)
    };
    let mut out = Vec::new();
    let mut buf = [0; 8192];
    loop {
        let room = buf.len().min(cap - out.len());
        if room == 0 {
            return Ok(out);
        }
        let result = decoder.decode_bytes(bytes, &mut buf[..room]);
        out.extend_from_slice(&buf[..result.consumed_out]);
        bytes = &bytes[result.consumed_in..];
        match result.status {
            Ok(LzwStatus::Done) => return Ok(out),
            Ok(LzwStatus::Ok) => {}
            _ => return Err(invalid()),
        }
    }
}

/// Respect byte padding at the end of each coded row and use white
/// for missing rows or columns in a damaged scan.
pub(crate) fn fax_rows(
    data: &[u8],
    fax: &decoders::CcittParams,
    w: u32,
    h: u32,
    white: u8,
    mask: bool,
) -> Result<(Vec<u8>, usize)> {
    super::scan_area(w, h)?;
    super::scan_area(fax.columns, fax.rows.unwrap_or(h))?;
    let (packed, rows) = if mask && fax.is_group_4() {
        // The permissive fax fallback can synthesize an all-white row
        // when it cannot read the first mode. A white soft mask exposes
        // the underlying picture. Accept only rows the T.6 reader saw.
        if fax.columns > u32::from(u16::MAX) {
            return Err(invalid());
        }
        let mut decoded = decoders::ccitt::decode(data, fax)?;
        if fax.black_is_1 {
            for b in &mut decoded.data {
                *b = !*b;
            }
        }
        (decoded.data, decoded.rows_decoded)
    } else {
        ccitt_bilevel::decompress_ccitt_reporting(data, fax)?
    };
    let source = (fax.columns as usize).div_ceil(8);
    let stride = (w as usize).div_ceil(8);
    let rows = rows.min(h as usize).min(packed.len() / source);
    if rows == 0 {
        return Err(Error::Image("fax contains no complete rows".into()));
    }
    // Restore PDF polarity, retaining white for missing pixels
    // and respecting byte padding at the end of every fax row.
    let mut pixels = vec![white; stride * h as usize];
    let bits = w.min(fax.columns) as usize;
    for (src, dst) in packed
        .chunks_exact(source)
        .zip(pixels.chunks_exact_mut(stride))
        .take(rows)
    {
        for i in 0..bits / 8 {
            dst[i] = !src[i];
        }
        if !bits.is_multiple_of(8) {
            let mask = 255u8 << (8 - bits % 8);
            dst[bits / 8] = (!src[bits / 8] & mask) | (white & !mask);
        }
    }
    Ok((pixels, rows))
}

/// Use the same bounded filter chain for soft masks in a rendered page
/// and for a separately extracted figure. The alpha decoder clears all
/// incomplete rows after applying Decode, including inverted masks.
pub(crate) fn soft_mask(
    doc: &PdfDocument,
    mask: Object,
    id: Option<ObjectRef>,
    spaces: &Entries,
) -> Result<GrayImage> {
    let limit = Budget {
        pixels: decoders::SCAN_PIXELS,
        bytes: 64 << 20,
    };
    let mut plane = Plane::new(doc, mask, id, limit)?;
    plane.valid_rows = Some(plane.height);
    plane.dict.remove("Mask");
    plane.dict.remove("SMask");
    plane
        .dict
        .insert("Subtype".into(), Object::Name("Image".into()));
    plane.alpha(doc, spaces, limit).map(|(image, _)| image)
}

/// The colours of a picture. A look at some letters asks for few of its pixels, so that they are worked out where
/// they are asked for.
pub(crate) struct Colours {
    /// How many pixels are kept from side to side and from top to bottom.
    pub size: [u32; 2],
    kept: Kept,
}

enum Kept {
    /// A picture without colours, such as a mask.
    Gray(Vec<u8>),
    Rgb(Vec<u8>),
    /// Samples, and the colours of the rows that were asked for.
    Rows(Box<Plane>, RefCell<HashMap<u32, Option<Vec<u8>>>>),
    /// All pixels, of which so many are the ones that are kept.
    Jpeg(Box<decoders::JpegPoints>, [u32; 2]),
}

impl Colours {
    /// The colour of a pixel that is kept.
    pub fn at(&self, doc: &PdfDocument, x: u32, y: u32) -> Option<[u8; 3]> {
        let pixel = |pixels: &[u8], at: usize| pixels.as_chunks::<3>().0.get(at).copied();
        let place = y as usize * self.size[0] as usize + x as usize;
        match &self.kept {
            Kept::Gray(pixels) => pixels.get(place).map(|gray| [*gray; 3]),
            Kept::Rgb(pixels) => pixel(pixels, place),
            Kept::Rows(plane, rows) => {
                let mut rows = rows.borrow_mut();
                let row = rows.entry(y).or_insert_with(|| plane.row(doc, y).ok());
                pixel(row.as_ref()?, x as usize)
            }
            Kept::Jpeg(points, all) => {
                let place = |i: usize, n: u32| middle(n as usize, all[i], self.size[i]) as u32;
                let [a, b, c, d] = points.at(place(0, x), place(1, y));
                Some(match points.has_inks() {
                    true => super::cmyk_pixel_to_rgb(a, b, c, d),
                    false => [a, b, c],
                })
            }
        }
    }

    /// All pixels that are kept, in gray if the picture has no colours.
    pub fn whole(&self, doc: &PdfDocument) -> Option<DynamicImage> {
        let [wide, high] = self.size;
        let pixels = match &self.kept {
            Kept::Gray(pixels) => {
                return GrayImage::from_raw(wide, high, pixels.clone()).map(DynamicImage::from);
            }
            Kept::Rgb(pixels) => pixels.clone(),
            Kept::Rows(plane, _) => {
                let object = Object::Stream {
                    dict: plane.dict.clone(),
                    data: plane.data.clone(),
                };
                let image = extract_image_from_xobject_at(Some(doc), &object, None, None, None);
                return image.ok()?.to_dynamic_image().ok();
            }
            Kept::Jpeg(..) => {
                let places = (0..high).flat_map(|y| (0..wide).map(move |x| (x, y)));
                let pixels: Option<Vec<_>> = places.map(|(x, y)| self.at(doc, x, y)).collect();
                pixels?.concat()
            }
        };
        RgbImage::from_raw(wide, high, pixels).map(DynamicImage::from)
    }

    /// What they take in memory, once all of them were asked for.
    pub fn bytes(&self) -> usize {
        match &self.kept {
            Kept::Jpeg(points, _) => points.bytes(),
            Kept::Gray(pixels) => pixels.len(),
            _ => 3 * self.size[0] as usize * self.size[1] as usize,
        }
    }
}

/// The colours of a picture without its masks, with no more pixels than asked for and
/// at least half as many from side to side, if it has them. Decoding it takes `room`
/// bytes at most: twice what it holds unpacked, and where a packing gives no samples,
/// a byte for each ink of a pixel and the colours.
pub(crate) fn colours(
    doc: &PdfDocument,
    id: ObjectRef,
    most: [u32; 2],
    room: usize,
) -> Result<Colours> {
    let limit = |pixels: usize| Budget {
        pixels: pixels as u64,
        bytes: room,
    };
    let mut plane = Plane::new(doc, doc.load_object(id)?, Some(id), limit(8 * room))?;
    let space = plane.space(doc, &Entries::new())?;
    let inks = space.components();
    let named = plane.dict.get("ColorSpace").and_then(devicen_ink_count);
    let bits = inks * usize::from(plane.depth);
    let fits = |plane: &Plane, more: usize| {
        let pixels = u64::from(plane.width) * u64::from(plane.height);
        pixels * (2 * bits + 8 * more) as u64 <= 8 * room as u64
    };
    if !fits(&plane, 0) || named.is_some_and(|named| named != inks) {
        return Err(invalid());
    }
    let few = |size: [u32; 2]| {
        let few = |i: usize| size[i].div_ceil(size[i].div_ceil(most[i].max(1)).max(1));
        [few(0), few(1)]
    };
    match plane.unpack(doc, limit(room / 4), inks)? {
        // A pixel that is not kept needs no colour.
        None => {
            let size = [plane.width, plane.height];
            let [wide, high] = few(size);
            if size != [wide, high] {
                plane.data = thin(&plane.data, bits, size, [wide, high]).into();
                plane.dimensions(wide, high);
            }
            // If it fails, so does each other row.
            let first = plane.row(doc, 0)?;
            let rows = RefCell::new(HashMap::from([(0, Some(first))]));
            return Ok(Colours {
                size: [wide, high],
                kept: Kept::Rows(Box::new(plane), rows),
            });
        }
        // The file itself says how large a picture of some kinds is.
        Some(filter) => {
            if !fits(&plane, inks + 3) {
                return Err(invalid());
            }
            if filter == PdfFilter::JPXDecode {
                decoders::check_jpx(&plane.data, room as u64 / 4, room as u64)?;
            }
            let is_image = plane.dict.get("Subtype").and_then(Object::as_name) == Some("Image");
            if filter == PdfFilter::DCTDecode && is_image && space != ColorSpace::Indexed {
                let (wide, high) = (plane.width, plane.height);
                decoders::raster_limits::check_jpeg(&plane.data, (wide, high))?;
                let points = decoders::JpegPoints::read(&plane.data, (wide, high), inks == 4, room);
                if let Some(points) = points {
                    let size = few([wide, high]);
                    let kept = Kept::Jpeg(Box::new(points), [wide, high]);
                    return Ok(Colours { size, kept });
                }
            }
            let name = Object::Name(format!("{filter:?}"));
            plane.dict.insert("Filter".into(), name);
        }
    }
    let object = Object::Stream {
        dict: plane.dict,
        data: plane.data,
    };
    let image = extract_image_from_xobject_at(Some(doc), &object, None, None, Some(most.into()))?;
    drop(object);
    // The extractor has already folded /Decode into the fax polarity.
    // Recover the same padded rows as to_dynamic_image, then expand just
    // the sample grid. In these PDF rows a set bit is white.
    if let (ImageData::Raw { pixels, .. }, Some(params)) = (&image.data, image.ccitt_params()) {
        let [w, h] = [image.width, image.height];
        let size = few([w, h]);
        if image.bits_per_component == 1
            && image.color_space == ColorSpace::DeviceGray
            && size != [w, h]
        {
            let mut fax = params.clone();
            fax.rows = Some(h);
            let (packed, _) = fax_rows(pixels, &fax, w, h, 255, false)?;
            let [wide, high] = size;
            let stride = (w as usize).div_ceil(8);
            let columns: Vec<_> = (0..wide as usize).map(|x| middle(x, w, wide)).collect();
            let mut gray = Vec::with_capacity(wide as usize * high as usize);
            for y in 0..high as usize {
                let row = &packed[middle(y, h, high) * stride..][..stride];
                for &x in &columns {
                    gray.push(if row[x / 8] & (0x80 >> (x % 8)) == 0 {
                        0
                    } else {
                        255
                    });
                }
            }
            return Ok(Colours {
                size,
                kept: Kept::Gray(gray),
            });
        }
    }
    let image = image.to_dynamic_image()?;
    let all = [image.width(), image.height()];
    let size = few(all);
    let pick = |pixels: Vec<u8>, bits| match size == all {
        true => pixels,
        false => thin(&pixels, bits, all, size),
    };
    // Gray stays gray: a mask has no colours, and many pixels.
    let kept = match image {
        DynamicImage::ImageLuma8(gray) => Kept::Gray(pick(gray.into_raw(), 8)),
        image => Kept::Rgb(pick(image.into_rgb8().into_raw(), 24)),
    };
    Ok(Colours { size, kept })
}

/// The pixel in the middle of one of `few` equal parts of a row or a column.
fn middle(part: usize, all: u32, few: u32) -> usize {
    (2 * part + 1) * all as usize / (2 * few as usize)
}

/// The pixels in the middle of `few` equal parts of a picture, from side to side and
/// from top to bottom. Each row of samples begins with a byte.
fn thin(samples: &[u8], bits: usize, size: [u32; 2], few: [u32; 2]) -> Vec<u8> {
    let places = |i: usize| -> Vec<usize> {
        let few = few[i];
        (0..few as usize).map(|n| middle(n, size[i], few)).collect()
    };
    let row = |count: u32| (count as usize * bits).div_ceil(8);
    let (columns, wide) = (places(0), row(size[0]));
    // The byte of each sample of one bit, and how far that lies from its end.
    let single: Vec<_> = match bits {
        1 => columns.iter().map(|x| (x / 8, 7 - x % 8)).collect(),
        _ => Vec::new(),
    };
    let mut kept = vec![0; row(few[0]) * few[1] as usize];
    for (y, out) in places(1)
        .into_iter()
        .zip(kept.chunks_exact_mut(row(few[0])))
    {
        let line = &samples[y * wide..][..wide];
        if bits == 1 {
            for (places, out) in single.chunks(8).zip(out) {
                let bits = places.iter().map(|(at, turn)| line[*at] >> turn & 1);
                *out = bits.fold(0, |all, bit| all << 1 | bit) << (8 - places.len());
            }
            continue;
        }
        if bits == 8 {
            for (x, out) in columns.iter().zip(out) {
                *out = line[*x];
            }
            continue;
        }
        if bits.is_multiple_of(8) {
            let pixels = out.chunks_exact_mut(bits / 8);
            for (x, out) in columns.iter().zip(pixels) {
                out.copy_from_slice(&line[x * bits / 8..][..bits / 8]);
            }
            continue;
        }
        for (n, x) in columns.iter().enumerate() {
            for bit in 0..bits {
                let (from, to) = (x * bits + bit, n * bits + bit);
                out[to / 8] |= (line[from / 8] >> (7 - from % 8) & 1) << (7 - to % 8);
            }
        }
    }
    kept
}

enum Mask {
    None,
    Image(Plane),
    Key(Vec<Object>),
}

impl Plane {
    /// The colours of a row of samples.
    fn row(&self, doc: &PdfDocument, y: u32) -> Result<Vec<u8>> {
        let wide = self.data.len() / self.height as usize;
        let mut dict = self.dict.clone();
        dict.insert("Height".into(), Object::Integer(1));
        let object = Object::Stream {
            dict,
            data: self.data.slice(y as usize * wide..(y as usize + 1) * wide),
        };
        let image = extract_image_from_xobject_at(Some(doc), &object, None, None, None)?;
        Ok(image.to_dynamic_image()?.into_rgb8().into_raw())
    }

    fn dimensions(&mut self, w: u32, h: u32) {
        self.dict.insert("Width".into(), Object::Integer(w.into()));
        self.dict.insert("Height".into(), Object::Integer(h.into()));
        self.width = w;
        self.height = h;
        if self.valid_rows.is_some() {
            self.valid_rows = Some(h);
        }
    }

    fn space(&mut self, doc: &PdfDocument, spaces: &Entries) -> Result<ColorSpace> {
        if self.stencil {
            self.dict
                .insert("ColorSpace".into(), Object::Name("DeviceGray".into()));
            self.dict
                .insert("BitsPerComponent".into(), Object::Integer(1));
            return Ok(ColorSpace::DeviceGray);
        }
        let Some(entry) = self.dict.get_mut("ColorSpace") else {
            if parse_filter_chain(&self.dict).contains(&PdfFilter::JPXDecode) {
                return Ok(ColorSpace::DeviceRGB);
            }
            return Err(invalid());
        };
        *entry = doc.resolve_object(entry)?;
        if let Some(cs) = entry.as_name().and_then(|n| spaces.get(n)) {
            *entry = cs.clone();
        }
        if let Object::Array(values) = entry {
            if values.first().and_then(Object::as_name) == Some("ICCBased") {
                let profile = values.get_mut(1).ok_or_else(invalid)?;
                *profile = doc.resolve_object(profile)?;
            }
            // The lookup is a separate object with its own encryption key.
            // Decoding ciphertext as a palette loses the entire illustration.
            if values.first().and_then(Object::as_name) == Some("Indexed") {
                if let Some(id) = values.get(3).and_then(Object::as_reference) {
                    let object = doc.load_object(id)?;
                    if let Object::Stream { .. } = object {
                        let lookup = Self::auxiliary(doc, object, id, 1024)?;
                        values[3] = Object::String(lookup);
                    }
                }
            }
        }
        parse_color_space(entry)
    }

    // Convert the terminal codec's output back to PDF sample order. A
    // colour key is evaluated here, before /Decode and palette expansion.
    fn samples(
        &mut self,
        doc: &PdfDocument,
        cs: ColorSpace,
        filter: Option<PdfFilter>,
    ) -> Result<Option<GrayImage>> {
        let (w, h) = (self.width, self.height);
        let params = self.dict.get("DecodeParms");
        let mut alpha = None;
        let data = match filter {
            None => return Ok(None),
            Some(PdfFilter::DCTDecode) => {
                if self.depth != 8 {
                    return Err(invalid());
                }
                match cs.components() {
                    4 => super::cmyk_jpeg_samples(&self.data)?,
                    n => {
                        let image = image::load_from_memory_with_format(
                            &self.data,
                            image::ImageFormat::Jpeg,
                        )
                        .map_err(|_| invalid())?;
                        if image.width() != w || image.height() != h {
                            return Err(invalid());
                        }
                        let actual = usize::from(image.color().channel_count());
                        if actual != n {
                            let name = match actual {
                                1 => "DeviceGray",
                                3 => "DeviceRGB",
                                _ => return Err(invalid()),
                            };
                            self.dict
                                .insert("ColorSpace".into(), Object::Name(name.into()));
                        }
                        image.into_bytes()
                    }
                }
            }
            Some(PdfFilter::JPXDecode) => {
                let indexed = cs == ColorSpace::Indexed;
                let image = if indexed {
                    decoders::jpx::decode_jpx_indices_at(&self.data, None, (w, h))?
                } else {
                    decoders::jpx::decode_jpx_at(&self.data, None, (w, h))?
                };
                self.dimensions(image.width, image.height);
                let (w, h) = (image.width, image.height);
                let count = usize::from(image.num_components);
                let n = if self.dict.contains_key("ColorSpace") {
                    cs.components()
                } else if count <= 2 {
                    1
                } else {
                    3
                };
                if !self.dict.contains_key("ColorSpace") {
                    let name = if n == 1 { "DeviceGray" } else { "DeviceRGB" };
                    self.dict
                        .insert("ColorSpace".into(), Object::Name(name.into()));
                }
                let embedded = self
                    .dict
                    .get("SMaskInData")
                    .and_then(Object::as_integer)
                    .unwrap_or(0);
                if count < n || count > n + 1 || (embedded != 0 && count != n + 1) {
                    return Err(invalid());
                }
                // Table 89 excludes JPX from the ordinary Decode transform.
                self.dict.remove("Decode");
                self.depth = 8;
                self.dict
                    .insert("BitsPerComponent".into(), Object::Integer(8));
                if count == n {
                    image.samples
                } else {
                    let mut pixels = Vec::with_capacity(w as usize * h as usize * n);
                    let mut a = Vec::with_capacity(w as usize * h as usize);
                    for sample in image.samples.chunks_exact(count) {
                        pixels.extend_from_slice(&sample[..n]);
                        a.push(sample[n]);
                    }
                    if embedded != 0 {
                        if !matches!(embedded, 1 | 2) {
                            return Err(invalid());
                        }
                        if embedded == 2 {
                            unblend(&mut pixels, &a, &vec![0.; n])?;
                        }
                        alpha = Some(GrayImage::from_raw(w, h, a).ok_or_else(invalid)?);
                    }
                    pixels
                }
            }
            Some(PdfFilter::CCITTFaxDecode) => {
                let mut fax = crate::object::extract_ccitt_params_with_width(params, Some(w))
                    .unwrap_or_else(|| decoders::CcittParams {
                        columns: w,
                        ..Default::default()
                    });
                fax.rows = Some(h);
                fax.columns = params
                    .and_then(Object::as_dict)
                    .and_then(|p| p.get("Columns"))
                    .and_then(integer)
                    .map_or(w, |v| v as u32);
                let white = if super::decode_array_inverts_1bpc(self.dict.get("Decode")) {
                    0
                } else {
                    255
                };
                let (pixels, rows) = fax_rows(
                    &self.data,
                    &fax,
                    w,
                    h,
                    white,
                    self.valid_rows.is_some() || self.stencil,
                )?;
                if self.valid_rows.is_some() || self.stencil {
                    self.valid_rows = Some(rows as u32);
                }
                pixels
            }
            Some(PdfFilter::JBIG2Decode) => {
                if self.depth != 1 || cs.components() != 1 {
                    return Err(invalid());
                }
                let shared = params
                    .and_then(Object::as_dict)
                    .and_then(|p| p.get("JBIG2Globals"))
                    .and_then(Object::as_reference)
                    .and_then(|id| doc.load_object(id).ok().map(|obj| (id, obj)))
                    .filter(|(_, obj)| !obj.is_null())
                    .map(|(id, obj)| Self::auxiliary(doc, obj, id, 64 << 20))
                    .transpose()?;
                let pixels = decoders::raster_limits::jbig2(&self.data, shared.as_deref(), w, h)?;
                let stride = (w as usize).div_ceil(8);
                if pixels.len() != w as usize * h as usize {
                    return Err(invalid());
                }
                let mut packed = vec![0; stride * h as usize];
                for (row, src) in packed
                    .chunks_exact_mut(stride)
                    .zip(pixels.chunks_exact(w as usize))
                {
                    for (x, &g) in src.iter().enumerate() {
                        row[x / 8] |= (g >> 7) << (7 - x % 8);
                    }
                }
                packed
            }
            _ => return Err(invalid()),
        };
        self.data = data.into();
        Ok(alpha)
    }

    fn color_key(&self, doc: &PdfDocument, key: &[Object], n: usize) -> Result<GrayImage> {
        if key.len() != n * 2 {
            return Err(invalid());
        }
        let depth = usize::from(self.depth);
        let max = (1u32 << depth) - 1;
        let value = |obj: &Object| {
            Ok::<_, Error>(number(&doc.resolve_object(obj)?)?.clamp(0., max as f32) as u32)
        };
        let ranges = key
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| {
                let (lo, hi) = (value(&pair[0])?, value(&pair[1])?);
                if lo > hi {
                    return Err(invalid());
                }
                Ok(lo..=hi)
            })
            .collect::<Result<Vec<_>>>()?;
        let stride = (self.width as usize * n * depth).div_ceil(8);
        if self.data.len() < stride * self.height as usize {
            return Err(invalid());
        }
        Ok(GrayImage::from_fn(self.width, self.height, |x, y| {
            let row = &self.data[y as usize * stride..];
            let clear = ranges.iter().enumerate().all(|(i, r)| {
                let bit = (x as usize * n + i) * depth;
                let at = bit / 8;
                let sample = if depth == 16 {
                    u32::from(u16::from_be_bytes([row[at], row[at + 1]]))
                } else {
                    u32::from(row[at] >> (8 - depth - bit % 8)) & max
                };
                r.contains(&sample)
            });
            image::Luma([if clear { 0 } else { 255 }])
        }))
    }

    fn image(mut self, doc: &PdfDocument) -> Result<PdfImage> {
        // ISO 32000-1 §8.9.5.2, Tables 89 and 90. Indexed images map
        // samples to palette *indices*, rounded to integers. Other colour
        // spaces use the reader's existing per-component Decode conversion.
        if let Some(decode) = self.dict.get("Decode") {
            let cs = parse_color_space(self.dict.get("ColorSpace").ok_or_else(invalid)?)?;
            let n = cs.components();
            let Some(ranges) = decode_ranges(Some(decode), n) else {
                // A short array on an ordinary picture is ignored by
                // viewers. Masks have already required an exact pair.
                self.dict.remove("Decode");
                return self.image(doc);
            };
            if ranges.iter().any(|(a, b)| !a.is_finite() || !b.is_finite()) {
                return Err(invalid());
            }
            if cs == ColorSpace::Indexed {
                if self.depth > 8 {
                    return Err(invalid());
                }
                let (lo, hi) = ranges[0];
                let depth = usize::from(self.depth);
                let max = (1usize << depth) - 1;
                if lo != 0. || hi != max as f32 {
                    let mut table = [0u8; 256];
                    for (i, slot) in table[..=max].iter_mut().enumerate() {
                        *slot = (lo + (i as f32) * (hi - lo) / max as f32)
                            .round()
                            .clamp(0., 255.) as u8;
                    }
                    let stride = (self.width as usize * depth).div_ceil(8);
                    let mut indices =
                        Vec::with_capacity(self.width as usize * self.height as usize);
                    for row in self.data.chunks_exact(stride).take(self.height as usize) {
                        for x in 0..self.width as usize {
                            let bit = x * depth;
                            let value = (row[bit / 8] >> (8 - depth - bit % 8)) as usize & max;
                            indices.push(table[value]);
                        }
                    }
                    self.data = indices.into();
                    self.dict
                        .insert("BitsPerComponent".into(), Object::Integer(8));
                }
                self.dict.remove("Decode");
            } else if self.depth == 16 && cs != ColorSpace::Lab {
                // Apply /Decode before reducing 16-bit values. Reducing
                // first can discard all the contrast in a narrow range.
                let pixels: Vec<u8> = self
                    .data
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .enumerate()
                    .map(|(i, pair)| {
                        let (lo, hi) = ranges[i % n];
                        let v = f32::from(u16::from_be_bytes(*pair)) / 65535.;
                        ((lo + v * (hi - lo)).clamp(0., 1.) * 255.).round() as u8
                    })
                    .collect();
                self.data = pixels.into();
                self.dict
                    .insert("BitsPerComponent".into(), Object::Integer(8));
                self.dict.remove("Decode");
            }
        }
        let obj = Object::Stream {
            dict: self.dict,
            data: self.data,
        };
        extract_image_from_xobject(Some(doc), &obj, None, None)
    }

    fn alpha(
        mut self,
        doc: &PdfDocument,
        spaces: &Entries,
        limit: Budget,
    ) -> Result<(GrayImage, Option<Vec<f32>>)> {
        self.dict
            .entry("ColorSpace".into())
            .or_insert_with(|| Object::Name("DeviceGray".into()));
        let cs = self.space(doc, spaces)?;
        if !matches!(
            cs,
            ColorSpace::DeviceGray
                | ColorSpace::CalGray
                | ColorSpace::ICCBased(1)
                | ColorSpace::Indexed
                | ColorSpace::DeviceRGB
        ) {
            return Err(Error::Image("unsupported PDF mask colour space".into()));
        }
        let matte = match self.dict.get("Matte") {
            Some(Object::Array(values)) if !self.stencil => {
                Some(values.iter().map(number).collect::<Result<Vec<_>>>()?)
            }
            Some(_) => return Err(invalid()),
            None => None,
        };
        let stencil = self.stencil;
        if self.dict.contains_key("Decode") {
            let pairs = decode_ranges(self.dict.get("Decode"), 1).ok_or_else(invalid)?;
            let (a, b) = pairs[0];
            if !a.is_finite()
                || !b.is_finite()
                || (stencil && !matches!((a, b), (0., 1.) | (1., 0.)))
            {
                return Err(invalid());
            }
        }
        let filter = self.unpack(doc, limit, cs.components())?;
        if self.samples(doc, cs, filter)?.is_some() {
            return Err(invalid());
        }
        let rows = self.valid_rows;
        let mut alpha = self.image(doc)?.to_dynamic_image()?.into_luma8();
        if stencil {
            for a in alpha.as_mut() {
                *a = !*a;
            }
        }
        if let Some(rows) = rows {
            let valid = rows as usize * alpha.width() as usize;
            alpha.as_mut()[valid..].fill(0);
        }
        Ok((alpha, matte))
    }
}

// ISO 32000-1 §11.6.5.3: remove the preblend in the source colour space,
// before conversion to RGB. Samples with zero opacity have no defined colour.
fn unblend(samples: &mut [u8], alpha: &[u8], matte: &[f32]) -> Result<()> {
    if !matches!(matte.len(), 1 | 3 | 4) || samples.len() != alpha.len() * matte.len() {
        return Err(invalid());
    }
    for (pixel, &a) in samples.chunks_exact_mut(matte.len()).zip(alpha) {
        if a == 0 {
            pixel.fill(0);
        } else if a != 255 {
            for (v, &m) in pixel.iter_mut().zip(matte) {
                *v = ((f32::from(*v) - m * f32::from(255 - a)) * 255. / f32::from(a))
                    .round()
                    .clamp(0., 255.) as u8;
            }
        }
    }
    Ok(())
}

// Interpolate defaults to false. Sampling at pixel centres avoids a shift
// when the grids have different sizes. Both axes only grow.
fn resize<I: image::GenericImageView>(
    im: &I,
    w: u32,
    h: u32,
    interpolate: bool,
) -> image::ImageBuffer<I::Pixel, Vec<u8>>
where
    I::Pixel: image::Pixel<Subpixel = u8> + 'static,
{
    if interpolate {
        return image::imageops::resize(im, w, h, image::imageops::FilterType::Triangle);
    }
    let sample = |i: u32, src: u32, dst: u32| {
        ((2 * u64::from(i) + 1) * u64::from(src) / (2 * u64::from(dst))) as u32
    };
    image::ImageBuffer::from_fn(w, h, |x, y| {
        im.get_pixel(sample(x, im.width(), w), sample(y, im.height(), h))
    })
}

fn composite(mut rgb: RgbImage, alpha: &GrayImage, ground: Option<[u8; 3]>) -> RgbImage {
    // Without a known ground use paper white. A white stencil or a white
    // drawing on clear film disappears there. Use black only if white would
    // erase every mark. Never infer ink from colours at zero opacity.
    let paper = ground.unwrap_or_else(|| {
        if rgb
            .pixels()
            .zip(alpha.as_raw())
            .any(|(p, &a)| a != 0 && p.0 != [255; 3])
        {
            [255; 3]
        } else {
            [0; 3]
        }
    });
    for (rgb, &a) in rgb.pixels_mut().zip(alpha.as_raw()) {
        if a == 0 {
            *rgb = Rgb(paper);
        } else if a != 255 {
            for (v, b) in rgb.0.iter_mut().zip(paper) {
                *v = ((u32::from(*v) * u32::from(a) + u32::from(b) * u32::from(255 - a) + 127)
                    / 255) as u8;
            }
        }
    }
    rgb
}

impl PdfImageHandle<'_> {
    /// A decoded image without an attached mask or form paint state.
    #[doc(hidden)]
    pub fn decoded_pixels(&self, max_pixels: u64, max_bytes: usize) -> Result<DynamicImage> {
        self.painted(None, Some([0; 3]), 255, false, max_pixels, max_bytes)
    }

    // The floor for OCR belongs to the composed picture. Consult a mask
    // dictionary before skipping a small base image, without decoding either.
    #[doc(hidden)]
    pub fn painted_size(&self) -> Result<(u32, u32, Option<ObjectRef>)> {
        let (mut width, mut height) = (self.width, self.height);
        let mut mask_id = None;
        if self.masked {
            let object = match &self.source {
                PdfImageSource::XObject(id) => self.doc.load_object(*id)?,
                PdfImageSource::Inline { stream_object, .. } => stream_object.clone(),
            };
            let dict = object.as_dict().ok_or_else(invalid)?;
            for key in ["SMask", "Mask"] {
                let Some(o) = dict.get(key) else { continue };
                if let Ok(Object::Stream { dict, .. }) = self.doc.resolve_object(o) {
                    mask_id = o.as_reference();
                    let size = |key: &str| {
                        self.doc
                            .resolve_object(dict.get(key).ok_or_else(invalid)?)?
                            .as_integer()
                            .and_then(|v| u32::try_from(v).ok())
                            .ok_or_else(invalid)
                    };
                    width = width.max(size("Width")?);
                    height = height.max(size("Height")?);
                    break;
                }
            }
        }
        Ok((width, height, mask_id))
    }

    /// Materialize the picture as painted on its page for a recognizer.
    #[doc(hidden)]
    pub fn painted(
        &self,
        ground: Option<[u8; 3]>,
        fill: Option<[u8; 3]>,
        opacity: u8,
        external_mask: bool,
        max_pixels: u64,
        max_bytes: usize,
    ) -> Result<DynamicImage> {
        let limit = Budget {
            pixels: max_pixels.min(32_000_000),
            bytes: max_bytes.min(64 << 20),
        };
        let (object, id) = match &self.source {
            PdfImageSource::XObject(id) => (self.doc.load_object(*id)?, Some(*id)),
            PdfImageSource::Inline { stream_object, .. } => (stream_object.clone(), None),
        };
        let mut base = Plane::new(self.doc, object, id, limit)?;
        let (w, h) = (base.width, base.height);
        if (w, h) != (self.width, self.height) {
            return Err(invalid());
        }
        let mask = base.mask(self.doc, limit)?;
        // Table 89: the image's own SMask overrides the current soft mask.
        // A general transparency group cannot be inferred from the image.
        if external_mask && !matches!(&mask,Mask::Image(m) if !m.stencil) {
            return Err(Error::Image(
                "unsupported graphics state soft mask on a PDF picture".into(),
            ));
        }
        if base.stencil {
            // ISO 32000-1 §8.9.6.2. Zero after Decode paints in the
            // nonstroking colour. The other sample leaves the page alone.
            if base.dict.contains_key("Mask") || base.dict.contains_key("SMask") {
                return Err(invalid());
            }
            let ink = fill.ok_or_else(|| Error::Image("unknown PDF stencil fill".into()))?;
            let (mut alpha, _) = base.alpha(self.doc, &self.color_space_resources, limit)?;
            if opacity != 255 {
                for a in alpha.as_mut() {
                    if *a != 0 {
                        *a = opacity;
                    }
                }
            }
            let rgb = RgbImage::from_pixel(w, h, Rgb(ink));
            return Ok(composite(rgb, &alpha, ground).into());
        }
        let cs = base.space(self.doc, &self.color_space_resources)?;
        let n = cs.components();
        let interpolate = base.dict.get("Interpolate").and_then(Object::as_bool) == Some(true);
        let filter = base.unpack(self.doc, limit, n)?;
        // With no mask, keep the PDF reader's tolerant handling of damaged
        // JPEGs and JPX colour dictionaries after checking the actual header.
        // Only a JPEG with a non-default Decode needs its components here.
        if !self.masked && !external_mask && opacity == 255 {
            let filter_name = match filter {
                Some(PdfFilter::JPXDecode) => Some("JPXDecode"),
                Some(PdfFilter::DCTDecode)
                    if decode_ranges(base.dict.get("Decode"), n)
                        .is_none_or(|v| v.iter().all(|&pair| pair == (0., 1.))) =>
                {
                    Some("DCTDecode")
                }
                _ => None,
            };
            if let Some(name) = filter_name {
                // DCTDecode identifies even a damaged JPEG whose initial
                // marker cannot be sniffed as a standalone image.
                if name == "DCTDecode" && n != 4 {
                    return image::load_from_memory_with_format(
                        &base.data,
                        image::ImageFormat::Jpeg,
                    )
                    .map_err(|e| Error::Decode(format!("Failed to decode JPEG: {e}")));
                }
                base.dict.remove("Decode");
                base.dict.insert("Filter".into(), Object::Name(name.into()));
                let pdf = base.image(self.doc)?;
                limit.check(pdf.width(), pdf.height())?;
                return pdf.to_dynamic_image();
            }
        }
        let embedded = base.samples(self.doc, cs, filter)?;
        let (w, h) = (base.width, base.height);
        let n = parse_color_space(base.dict.get("ColorSpace").ok_or_else(invalid)?)?.components();
        let (alpha, matte, interp) = match mask {
            Mask::None => (embedded, None, false),
            Mask::Image(m) => {
                let interp = m.dict.get("Interpolate").and_then(Object::as_bool) == Some(true);
                let (alpha, matte) = m.alpha(self.doc, &self.color_space_resources, limit)?;
                (Some(alpha), matte, interp)
            }
            Mask::Key(key) if key.len() == n * 2 => {
                (Some(base.color_key(self.doc, &key, n)?), None, false)
            }
            Mask::Key(_) => (None, None, false),
        };
        let mut image = base.image(self.doc)?;
        let Some(mut alpha) = alpha else {
            return image.to_dynamic_image();
        };
        let (width, height) = (w.max(alpha.width()), h.max(alpha.height()));
        limit.check(width, height)?;
        if alpha.dimensions() != (width, height) {
            alpha = resize(&alpha, width, height, interp);
        }
        if let Some(values) = matte {
            if cs == ColorSpace::Indexed || values.len() != n {
                return Err(invalid());
            }
            let ImageData::Raw { ref mut pixels, .. } = image.data else {
                return Err(invalid());
            };
            if (width, height) != (w, h) {
                // §11.6.5.3 requires equal dimensions when Matte is present.
                // For differing grids expand the colour samples before undoing it.
                let mut expanded = Vec::with_capacity(width as usize * height as usize * n);
                for y in 0..height {
                    for x in 0..width {
                        let sx = ((2 * x as u64 + 1) * w as u64 / (2 * width as u64)) as usize;
                        let sy = ((2 * y as u64 + 1) * h as u64 / (2 * height as u64)) as usize;
                        let i = (sy * w as usize + sx) * n;
                        expanded.extend_from_slice(pixels.get(i..i + n).ok_or_else(invalid)?);
                    }
                }
                *pixels = expanded;
                image.width = width;
                image.height = height;
            }
            unblend(pixels, alpha.as_raw(), &values)?;
        }
        // The graphics state's constant alpha affects painting, not the
        // preblend recorded in the image's own soft mask.
        if opacity != 255 {
            for a in alpha.as_mut() {
                *a = ((u16::from(*a) * u16::from(opacity) + 127) / 255) as u8;
            }
        }
        let mut rgb = image.to_dynamic_image()?.into_rgb8();
        if rgb.dimensions() != (width, height) {
            rgb = resize(&rgb, width, height, interpolate);
        }
        Ok(composite(rgb, &alpha, ground).into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn fax_picture(size: [u32; 2], coded: [u32; 2], black: bool, invert: bool) -> PdfDocument {
        use fax::{encoder::Encoder, Color, VecWriter};
        let [columns, rows] = coded;
        let mut encoder = Encoder::new(VecWriter::new());
        for y in 0..rows {
            let line = (0..columns).map(|x| {
                if (x / 5 + y / 3) % 2 == 0 {
                    Color::White
                } else {
                    Color::Black
                }
            });
            encoder.encode_line(line, columns).unwrap();
        }
        let bytes = encoder.finish().unwrap().finish();
        let mut hex = String::new();
        for byte in bytes {
            use std::fmt::Write;
            write!(hex, "{byte:02X}").unwrap();
        }
        hex.push('>');
        let [w, h] = size;
        let decode = if invert { "/Decode[1 0]" } else { "" };
        let params = format!("<</K -1/Columns {columns}/Rows {h}/BlackIs1 {black}>>");
        let image = format!(
            "<</Type/XObject/Subtype/Image/Width {w}/Height {h}/BitsPerComponent 1\
             /ColorSpace/DeviceGray{decode}/Filter[/ASCIIHexDecode/CCITTFaxDecode]\
             /DecodeParms[null {params}]/Length {}>>\nstream\n{hex}\nendstream",
            hex.len()
        );
        crate::document::tree_tests::from_objects(&[
            "<</Type/Catalog/Pages 2 0 R>>".into(),
            "<</Type/Pages/Count 0/Kids[]>>".into(),
            image,
        ])
    }

    #[test]
    fn fax_samples_only_expand_the_requested_grid() {
        let doc = fax_picture([1027, 311], [1027, 311], false, false);
        ccitt_bilevel::GRAY_CAPACITY.set(0);
        let kept = colours(&doc, ObjectRef::new(3, 0), [29, 13], 8 << 20).unwrap();
        let sampled = kept.size[0] as usize * kept.size[1] as usize;
        let allocated = ccitt_bilevel::GRAY_CAPACITY.get();
        assert_eq!(kept.bytes(), sampled);
        assert!(
            allocated <= sampled,
            "expanded {allocated} gray bytes for {sampled} samples"
        );
    }

    #[test]
    fn fax_samples_match_full_pixels_across_row_padding_and_polarity() {
        let id = ObjectRef::new(3, 0);
        let size = [37, 17];
        for coded in [[37, 17], [31, 17], [41, 17], [37, 9]] {
            for (black, invert) in [(false, false), (true, false), (false, true), (true, true)] {
                let doc = fax_picture(size, coded, black, invert);
                let full = colours(&doc, id, size, 1 << 20).unwrap();
                assert_eq!(full.size, size);
                for most in [[11, 7], [37, 4], [8, 17], [1, 1], [0, 0]] {
                    let part = colours(&doc, id, most, 1 << 20).unwrap();
                    let [wide, high] = part.size;
                    assert_eq!(part.bytes(), (wide * high) as usize);
                    for y in 0..high {
                        for x in 0..wide {
                            let at =
                                |i: usize, n: u32| ((2 * n + 1) * size[i]) / (2 * part.size[i]);
                            assert_eq!(
                                part.at(&doc, x, y),
                                full.at(&doc, at(0, x), at(1, y)),
                                "encoded {coded:?}, black={black}, invert={invert}, grid {most:?}, x={x}, y={y}"
                            );
                        }
                    }
                }
                assert!(colours(&doc, id, [1, 1], 32).is_err());
            }
        }
    }

    #[test]
    fn mask_filters_stop_after_the_declared_samples() {
        // The raw and predicted forms describe the same two pixels. Only
        // the first row belongs to the picture, even if the encoder padded it.
        for predictor in [1, 15] {
            for name in ["FlateDecode", "LZWDecode", "RunLengthDecode"] {
                for padding in [0, 4096] {
                    let mut raw = if predictor == 1 {
                        vec![255, 0]
                    } else {
                        vec![0, 255, 0]
                    };
                    raw.resize(raw.len() + padding, 42);
                    let data = match name {
                        "FlateDecode" => {
                            let mut z =
                                flate2::write::ZlibEncoder::new(Vec::new(), Default::default());
                            z.write_all(&raw).unwrap();
                            z.finish().unwrap()
                        }
                        "LZWDecode" => {
                            weezl::encode::Encoder::with_tiff_size_switch(weezl::BitOrder::Msb, 8)
                                .encode(&raw)
                                .unwrap()
                        }
                        _ => {
                            let mut v = Vec::new();
                            for chunk in raw.chunks(128) {
                                v.push((chunk.len() - 1) as u8);
                                v.extend_from_slice(chunk);
                            }
                            v.push(128);
                            v
                        }
                    };
                    let params = Object::Dictionary(Dict::from([
                        ("Predictor".into(), Object::Integer(predictor)),
                        ("Columns".into(), Object::Integer(2)),
                    ]));
                    let mut plane = Plane {
                        dict: Dict::from([
                            ("Filter".into(), Object::Name(name.into())),
                            ("DecodeParms".into(), params),
                        ]),
                        data: data.into(),
                        id: None,
                        width: 2,
                        height: 1,
                        depth: 8,
                        stencil: false,
                        valid_rows: None,
                    };
                    let doc=PdfDocument::from_bytes(b"%PDF-1.4\n1 0 obj\n<</Type/Catalog/Pages 2 0 R>>\nendobj\n2 0 obj\n<</Type/Pages/Count 0/Kids[]>>\nendobj\ntrailer<</Root 1 0 R/Size 3>>\n%%EOF\n".to_vec()).unwrap();
                    plane
                        .unpack(
                            &doc,
                            Budget {
                                pixels: 2,
                                bytes: 1 << 20,
                            },
                            1,
                        )
                        .unwrap();
                    assert_eq!(
                        plane.data.as_ref(),
                        &[255, 0],
                        "{name} {predictor} {padding}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_thinned_picture_keeps_the_samples_of_its_places() {
        let samples: Vec<u8> = (0..4000_u32).map(|n| (n * n % 251) as u8).collect();
        let sizes = [([37, 11], [13, 4]), ([16, 3], [8, 3]), ([9, 5], [9, 2])];
        for (bits, (size, few)) in [1, 4, 8, 24].iter().flat_map(|b| sizes.map(|s| (*b, s))) {
            let bit = |samples: &[u8], wide: u32, x: usize, y: usize| {
                let row = (wide as usize * bits).div_ceil(8);
                samples[y * row + x / 8] >> (7 - x % 8) & 1
            };
            let place = |i: usize, n: usize| (2 * n + 1) * size[i] as usize / (2 * few[i] as usize);
            let kept = thin(&samples, bits, size, few);
            for (x, y) in (0..few[0] as usize * bits).flat_map(|x| (0..few[1]).map(move |y| (x, y)))
            {
                let from = place(0, x / bits) * bits + x % bits;
                let wanted = bit(&samples, size[0], from, place(1, y as usize));
                assert_eq!(
                    bit(&kept, few[0], x, y as usize),
                    wanted,
                    "{bits} {size:?} {x} {y}"
                );
            }
        }
    }
}
