//! One directory at a time, including damaged documents. TIFF 6.0 sections
//! 4–6, 10–12 and 21: packed samples, palette, fax strips and YCbCr.
mod planes;
mod rest;
use super::{Page, check};
use doctwill_core::{Error, Limits, Result, invalid};
use image::{DynamicImage, metadata::Orientation};
pub(super) use rest::{half, lab};
use std::{
    collections::HashSet,
    io::{BufReader, Read, Seek, SeekFrom},
};
use tiff::{
    decoder::{Decoder, DecodingResult},
    tags::Tag,
};

/// The offset of each page's directory, in file order. Loops and pages past `max` are not followed.
pub(super) fn pages(bytes: &[u8], max: usize) -> Result<(Vec<u64>, bool)> {
    let little = match bytes.get(..2) {
        Some(b"II") => true,
        Some(b"MM") => false,
        _ => return Err(invalid("not a TIFF file")),
    };
    let u16_at = |at: u64| -> Option<u64> {
        let b: [u8; 2] = *bytes.get(usize::try_from(at).ok()?..)?.first_chunk()?;
        Some(u64::from(if little {
            u16::from_le_bytes(b)
        } else {
            u16::from_be_bytes(b)
        }))
    };
    let u32_at = |at: u64| -> Option<u64> {
        let b: [u8; 4] = *bytes.get(usize::try_from(at).ok()?..)?.first_chunk()?;
        Some(u64::from(if little {
            u32::from_le_bytes(b)
        } else {
            u32::from_be_bytes(b)
        }))
    };
    let u64_at = |at: u64| -> Option<u64> {
        let b: [u8; 8] = *bytes.get(usize::try_from(at).ok()?..)?.first_chunk()?;
        Some(if little {
            u64::from_le_bytes(b)
        } else {
            u64::from_be_bytes(b)
        })
    };
    let big = match u16_at(2) {
        Some(42) => false,
        Some(43) => true,
        _ => return Err(invalid("not a TIFF file")),
    };
    let mut next = if big { u64_at(8) } else { u32_at(4) }.unwrap_or(0);
    let mut seen = HashSet::new();
    let mut pages = Vec::new();
    while next != 0 && seen.insert(next) {
        if pages.len() == max {
            return Ok((pages, true));
        }
        let (count, entry, size) = if big {
            (u64_at(next), 20u64, 8u64)
        } else {
            (u16_at(next), 12, 2)
        };
        let Some(count) = count else { break };
        pages.push(next);
        let after = next
            .checked_add(size)
            .and_then(|v| v.checked_add(count.checked_mul(entry)?))
            .ok_or_else(|| invalid("TIFF directory overflow"))?;
        next = if big { u64_at(after) } else { u32_at(after) }.unwrap_or(0);
    }
    Ok((pages, false))
}

/// The bytes of a TIFF file whose first page is the one at `directory`,
/// without copying the file: only the header is changed.
struct Turned<'a> {
    head: Vec<u8>,
    bytes: &'a [u8],
    at: u64,
    palette: Option<usize>,
}

impl Read for Turned<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let at = self.at as usize;
        let n = if at < self.head.len() {
            let n = buf.len().min(self.head.len() - at);
            buf[..n].copy_from_slice(&self.head[at..at + n]);
            n
        } else if at < self.bytes.len() {
            let n = buf.len().min(self.bytes.len() - at);
            buf[..n].copy_from_slice(&self.bytes[at..at + n]);
            n
        } else {
            0
        };
        // Expose palette indices as greyscale samples to the strip/tile
        // decoder. The original ColorMap is applied below.
        if let Some(i) = self
            .palette
            .and_then(|p| p.checked_sub(at))
            .filter(|&i| i < n)
        {
            buf[i] = 1;
        }
        self.at += n as u64;
        Ok(n)
    }
}

impl Seek for Turned<'_> {
    fn seek(&mut self, from: SeekFrom) -> std::io::Result<u64> {
        let length = self.bytes.len() as i128;
        let to = match from {
            SeekFrom::Start(n) => i128::from(n),
            SeekFrom::End(n) => length + i128::from(n),
            SeekFrom::Current(n) => i128::from(self.at) + i128::from(n),
        };
        if !(0..=u64::MAX as i128).contains(&to) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "seek before the start",
            ));
        }
        self.at = to as u64;
        Ok(self.at)
    }
}

/// A page's pixel limit is independent of earlier pages. Bound total work
/// as well: at default settings 128 full-size pages or over 500 ordinary
/// 200-dpi fax pages. Repeated offsets get a separate, much smaller budget
/// because another directory can refer to the same data at almost no cost.
pub(super) struct Work {
    pixels: u64,
    reused: u64,
    bytes: u64,
    offsets: HashSet<u64>,
    /// The strips that the reader for rare kinds has seen
    rare: HashSet<u64>,
}

impl Work {
    pub(super) fn new(limits: &Limits) -> Self {
        Self {
            pixels: limits.max_pixels.saturating_mul(128),
            reused: limits.max_pixels.saturating_mul(2),
            bytes: (limits.max_media_bytes as u64).saturating_mul(4),
            offsets: HashSet::new(),
            rare: HashSet::new(),
        }
    }
}

/// One page of a TIFF file, decoded with its own orientation. What the usual reader refuses is
/// tried once more by the one for rare kinds.
pub(super) fn page(bytes: &[u8], directory: u64, limits: &Limits, work: &mut Work) -> Result<Page> {
    match usual(bytes, directory, limits, work) {
        Err(first) if !matches!(first, Error::Limit(..)) => {
            rest::page(bytes, directory, limits, work).map_err(|error| match error {
                Error::Unsupported(_) => error,
                _ => first,
            })
        }
        result => result,
    }
}

fn usual(bytes: &[u8], directory: u64, limits: &Limits, work: &mut Work) -> Result<Page> {
    if work.pixels == 0 {
        return Err(Error::Limit("max_pixels", limits.max_pixels as usize));
    }
    let big = bytes.get(2..4) == Some(&[43, 0][..]) || bytes.get(2..4) == Some(&[0, 43][..]);
    let little = bytes.get(..2) == Some(b"II");
    let mut head = bytes
        .get(..if big { 16 } else { 8 })
        .ok_or_else(|| invalid("short TIFF"))?
        .to_vec();
    if big {
        let value = if little {
            directory.to_le_bytes()
        } else {
            directory.to_be_bytes()
        };
        head[8..16].copy_from_slice(&value);
    } else {
        let directory = u32::try_from(directory).map_err(invalid)?;
        let value = if little {
            directory.to_le_bytes()
        } else {
            directory.to_be_bytes()
        };
        head[4..8].copy_from_slice(&value);
    }

    let first = usize::try_from(directory).map_err(invalid)?;
    let start = first
        .checked_add(if big { 8 } else { 2 })
        .ok_or_else(|| invalid("TIFF offset overflow"))?;
    let count = if big {
        let b = bytes
            .get(first..start)
            .ok_or_else(|| invalid("short BigTIFF directory"))?
            .try_into()
            .map_err(invalid)?;
        usize::try_from(if little {
            u64::from_le_bytes(b)
        } else {
            u64::from_be_bytes(b)
        })
        .map_err(invalid)?
    } else {
        usize::from(word(
            bytes
                .get(first..start)
                .ok_or_else(|| invalid("short TIFF directory"))?,
            little,
        ))
    };
    let entry = if big { 20 } else { 12 };
    let entries = bytes
        .get(start..)
        .and_then(|b| b.get(..count.checked_mul(entry)?))
        .ok_or_else(|| invalid("short TIFF directory"))?;
    if count > limits.max_entries.max(256) {
        return Err(invalid("too many TIFF directory entries"));
    }
    let mut palette = None;
    let mut special = false;
    for (i, e) in entries.chunks_exact(entry).enumerate() {
        let offset = if big { 12 } else { 8 };
        // Only SHORT values stored in the entry itself, never the offset
        // of an array such as RGB BitsPerSample.
        let mut one = [0; 8];
        let len = offset - 4;
        one[if little { 0 } else { len - 1 }] = 1;
        if word(&e[2..], little) != 3 || e[4..offset] != one[..len] {
            continue;
        }
        match (word(e, little), word(&e[offset..], little)) {
            (262, 3) => palette = Some(start + i * entry + offset + usize::from(!little)),
            (259, 2..=4) | (262, 6) | (258, 2 | 4) => special = true,
            _ => (),
        }
    }
    let reader = || {
        BufReader::new(Turned {
            head: head.clone(),
            bytes,
            at: 0,
            palette,
        })
    };
    let mut decoder = Decoder::new(reader()).map_err(invalid)?;
    let (w, h) = decoder.dimensions().map_err(invalid)?;
    check(limits, w, h)?;
    // Charge a directory before expanding its first strip, including
    // when the same compressed bytes are referenced by multiple pages.
    let pixels = u64::from(w) * u64::from(h);
    work.pixels = work
        .pixels
        .checked_sub(pixels)
        .ok_or_else(|| invalid("TIFF exceeds total pixel budget"))?;
    let samples = decoder
        .find_tag_unsigned::<u32>(Tag::SamplesPerPixel)
        .map_err(invalid)?
        .unwrap_or(1);
    if samples > 5 {
        return Err(invalid("excessive TIFF samples per pixel"));
    }
    let mut cap = tiff::decoder::Limits::default();
    // The decoder also uses this allowance for short tag arrays,
    // including BitsPerSample for a one-pixel RGBA image.
    cap.decoding_buffer_size = cap
        .decoding_buffer_size
        .min(pixels.saturating_mul(16).max(4096) as usize);
    cap.intermediate_buffer_size = cap.intermediate_buffer_size.min(limits.max_media_bytes);
    decoder = decoder.with_limits(cap);
    validate_chunks(bytes, &mut decoder, limits, (w, h), work)?;
    let reverse = decoder
        .find_tag_unsigned::<u16>(Tag::FillOrder)
        .map_err(invalid)?
        == Some(2);
    let compression = decoder
        .find_tag_unsigned::<u16>(Tag::Compression)
        .map_err(invalid)?
        .unwrap_or(1);
    // FillOrder applies to the strip bitstream. JPEG always specifies
    // its own bit and byte order, independent of the surrounding TIFF.
    let reverse = reverse && !matches!(compression, 6 | 7);
    let photo = decoder
        .get_tag_u32(Tag::PhotometricInterpretation)
        .map_err(invalid)?;
    if palette.is_none()
        && let Some(layout) = planes::Layout::select(
            &mut decoder,
            photo,
            samples as usize,
            compression,
            reverse,
            little,
        )?
    {
        let orientation = decoder
            .find_tag_unsigned::<u8>(Tag::Orientation)
            .map_err(invalid)?
            .and_then(Orientation::from_exif)
            .unwrap_or(Orientation::NoTransforms);
        return Ok(Page::new(
            layout.read(bytes, &mut decoder, w, h)?,
            orientation,
        ));
    }
    if reverse && !matches!(compression, 2..=4) {
        // TIFF 6.0 section 8. Reverse bits within each uncompressed byte
        // before looking up the sample. Reversing decoded bytes of a
        // compressed strip would not reverse the original coded stream.
        if compression != 1
            || samples != 1
            || !matches!(
                decoder
                    .find_tag_unsigned::<u16>(Tag::BitsPerSample)
                    .map_err(invalid)?
                    .unwrap_or(1),
                1 | 2 | 4 | 8
            )
        {
            return Err(invalid(
                "unsupported TIFF FillOrder 2 for this compression or sample format",
            ));
        }
        special = true;
    }
    if photo == 6 && !matches!(compression, 6 | 7) {
        return rest::page(bytes, directory, limits, work);
    }
    if !special && palette.is_none() {
        let decoder = image::codecs::tiff::TiffDecoder::new(reader()).map_err(invalid)?;
        return super::decoded(decoder, limits, true);
    }
    let orientation = decoder
        .find_tag_unsigned::<u8>(Tag::Orientation)
        .map_err(invalid)?
        .and_then(Orientation::from_exif)
        .unwrap_or(Orientation::NoTransforms);
    let output = if matches!(compression, 2..=4) {
        fax(bytes, &mut decoder, (w, h), compression, photo)?
    } else if photo == 6 {
        let DecodingResult::U8(mut data) = decoder.read_image().map_err(invalid)? else {
            return Err(invalid("expected 8-bit YCbCr"));
        };
        if data.len() != w as usize * h as usize * 3 {
            return Err(invalid("short YCbCr image"));
        }
        // TIFF default coefficients and ReferenceBlackWhite, ITU-R BT.601.
        for p in data.as_chunks_mut::<3>().0 {
            let y = f32::from(p[0]);
            let cb = f32::from(p[1]) - 128.;
            let cr = f32::from(p[2]) - 128.;
            p[0] = (y + 1.402 * cr).round() as u8;
            p[1] = (y - 0.344136 * cb - 0.714136 * cr).round() as u8;
            p[2] = (y + 1.772 * cb).round() as u8;
        }
        image::RgbImage::from_raw(w, h, data)
            .ok_or_else(|| invalid("wrong YCbCr dimensions"))?
            .into()
    } else {
        let bits = decoder
            .find_tag_unsigned::<u32>(Tag::BitsPerSample)
            .map_err(invalid)?
            .unwrap_or(1);
        if !matches!(bits, 1 | 2 | 4 | 8) {
            return Err(invalid("unsupported TIFF index depth"));
        }
        let n = 1usize << bits;
        let colors = if palette.is_some() {
            let map = decoder.get_tag_u16_vec(Tag::ColorMap).map_err(invalid)?;
            if map.len() != 3 * n {
                return Err(invalid("wrong TIFF ColorMap size"));
            }
            (0..n)
                .map(|i| image::Rgb([0, 1, 2].map(|k| (map[i + k * n] >> 8) as u8)))
                .collect::<Vec<_>>()
        } else {
            (0..n)
                .map(|i| image::Rgb([(255 * i / (n - 1)) as u8; 3]))
                .collect()
        };
        let DecodingResult::U8(mut data) = decoder.read_image().map_err(invalid)? else {
            return Err(invalid("expected packed TIFF samples"));
        };
        if reverse {
            data.iter_mut().for_each(|v| *v = v.reverse_bits());
        }
        let stride = (w as usize * bits as usize).div_ceil(8);
        if data.len() != stride * h as usize {
            return Err(invalid("wrong TIFF row size"));
        }
        image::RgbImage::from_fn(w, h, |x, y| {
            let x = x as usize * bits as usize;
            let value = data[y as usize * stride + x / 8] >> (8 - bits as usize - x % 8);
            colors[usize::from(value) & (n - 1)]
        })
        .into()
    };
    Ok(Page::new(output, orientation))
}

fn word(b: &[u8], little: bool) -> u16 {
    if little {
        u16::from_le_bytes([b[0], b[1]])
    } else {
        u16::from_be_bytes([b[0], b[1]])
    }
}

/// Read only the strip/tile directory. Bound work even if a decoder
/// visits every padded tile and all entries point to the same bytes.
fn validate_chunks<R: Read + Seek>(
    bytes: &[u8],
    decoder: &mut Decoder<R>,
    limits: &Limits,
    (w, h): (u32, u32),
    work: &mut Work,
) -> Result<()> {
    let tiled = decoder.get_chunk_type() == tiff::decoder::ChunkType::Tile;
    let (offsets, lengths) = if tiled {
        (Tag::TileOffsets, Tag::TileByteCounts)
    } else {
        (Tag::StripOffsets, Tag::StripByteCounts)
    };
    let offsets = decoder.get_tag_u64_vec(offsets).map_err(invalid)?;
    let lengths = decoder.get_tag_u64_vec(lengths).map_err(invalid)?;
    if offsets.len() != lengths.len() || offsets.len() > limits.max_blocks {
        return Err(invalid("wrong TIFF chunk count"));
    }
    let (cw, ch) = decoder.chunk_dimensions();
    if !tiled && cw != w {
        return Err(invalid("invalid TIFF strip width"));
    }
    let ch = if tiled { ch } else { ch.min(h) };
    check(limits, cw, ch)?;
    let max = u64::from(cw).saturating_mul(u64::from(ch));
    if max.saturating_mul(offsets.len() as u64) > limits.max_pixels.saturating_mul(5) {
        return Err(invalid("excessive TIFF tile padding"));
    }
    let jpeg = decoder
        .find_tag_unsigned::<u16>(Tag::Compression)
        .map_err(invalid)?
        == Some(7);
    let tables = if jpeg {
        decoder
            .find_tag(Tag::JPEGTables)
            .map_err(invalid)?
            .map(|v| v.into_u8_vec())
            .transpose()
            .map_err(invalid)?
    } else {
        None
    };
    let mut budget = limits.max_media_bytes as u64;
    for (offset, len) in offsets.into_iter().zip(lengths) {
        if work.offsets.len() >= limits.max_blocks {
            return Err(Error::Limit("max_blocks", limits.max_blocks));
        }
        // StripByteCounts may include final padding that the writer
        // never emitted. The decoder can only read the available suffix.
        let available = (bytes.len() as u64)
            .checked_sub(offset)
            .ok_or_else(|| invalid("TIFF chunk outside input"))?;
        let len = len.min(available);
        if !work.offsets.insert(offset) {
            work.reused = work
                .reused
                // Even two pixels can cost one full decoder setup.
                .checked_sub(max.max(4096))
                .ok_or_else(|| invalid("TIFF exceeds the repeated strip or tile budget"))?;
        }
        work.bytes = work
            .bytes
            .checked_sub(len)
            .ok_or_else(|| invalid("TIFF exceeds the input work budget"))?;
        let cost = len.saturating_add(tables.as_ref().map_or(0, |b| b.len() as u64));
        budget = budget
            .checked_sub(cost)
            .ok_or(Error::Limit("max_media_bytes", limits.max_media_bytes))?;
        if jpeg {
            let end = offset + len;
            let data = &bytes[offset as usize..end as usize];
            let combined;
            let input = if let Some(t) = &tables {
                if t.len() < 2 || data.len() < 2 {
                    return Err(invalid("short TIFF JPEG tables"));
                }
                combined = [&t[..t.len() - 2], &data[2..]].concat();
                &combined[..]
            } else {
                data
            };
            let (x, y) = doctwill_pdf::decoders::jpeg_dimensions(input).map_err(invalid)?;
            if x > cw || y > ch {
                return Err(invalid("JPEG exceeds TIFF chunk dimensions"));
            }
        }
    }
    Ok(())
}

struct Runs<'a> {
    out: &'a mut [u8],
    at: usize,
    lines: u32,
}
impl hayro_ccitt::Decoder for Runs<'_> {
    fn push_pixels(&mut self, white: bool, count: u32) {
        let end = self.at.saturating_add(count as usize);
        if let Some(part) = self.out.get_mut(self.at..end) {
            part.fill(if white { 255 } else { 0 });
        }
        self.at = end;
    }
    fn next_line(&mut self) {
        self.lines += 1;
    }
}

fn fax<R: Read + Seek>(
    bytes: &[u8],
    decoder: &mut Decoder<R>,
    (w, h): (u32, u32),
    compression: u16,
    photo: u32,
) -> Result<DynamicImage> {
    let field = |d: &mut Decoder<R>, tag| d.find_tag_unsigned::<u32>(tag).map_err(invalid);
    let inverse = field(decoder, Tag::FillOrder)? == Some(2);
    let rows = field(decoder, Tag::RowsPerStrip)?.unwrap_or(h).min(h);
    let options = field(decoder, Tag::from_u16_exhaustive(292))?.unwrap_or(0);
    let offsets = decoder
        .get_tag_u64_vec(Tag::StripOffsets)
        .map_err(invalid)?;
    let lengths = decoder
        .get_tag_u64_vec(Tag::StripByteCounts)
        .map_err(invalid)?;
    if rows == 0
        || offsets.len() != h.div_ceil(rows) as usize
        || lengths.len() != offsets.len()
        || photo > 1
    {
        return Err(invalid("invalid fax strips"));
    }
    let mut image = image::GrayImage::new(w, h);
    let mut budget = bytes.len();
    for ((start, len), strip) in offsets
        .into_iter()
        .zip(lengths)
        .zip(image.chunks_mut(w as usize * rows as usize))
    {
        let data = bytes
            .get(usize::try_from(start).map_err(invalid)?..)
            .map(|b| &b[..len.min(b.len() as u64) as usize])
            .ok_or_else(|| invalid("short fax strip"))?;
        budget = budget
            .checked_sub(data.len())
            .ok_or_else(|| invalid("overlapping fax strips"))?;
        let reversed;
        let data = if inverse {
            reversed = data.iter().map(|v| v.reverse_bits()).collect::<Vec<_>>();
            &reversed
        } else {
            data
        };
        fax_strip(data, compression, options, photo, strip, w)?;
    }
    Ok(image.into())
}

/// The rows of one strip or tile of fax data, white as 255.
pub(super) fn fax_strip(
    data: &[u8],
    compression: u16,
    options: u32,
    photo: u32,
    strip: &mut [u8],
    w: u32,
) -> Result<()> {
    use hayro_ccitt::{DecodeSettings, DecoderContext, EncodingMode};
    let lines = (strip.len() / w as usize) as u32;
    let mut ctx = DecoderContext::new(DecodeSettings {
        columns: w,
        rows: lines,
        end_of_block: false,
        end_of_line: compression == 3,
        rows_are_byte_aligned: compression == 2,
        encoding: match compression {
            4 => EncodingMode::Group4,
            3 if options & 1 != 0 => EncodingMode::Group3_2D { k: 4 },
            _ => EncodingMode::Group3_1D,
        },
        invert_black: photo == 1,
    });
    let mut runs = Runs {
        out: strip,
        at: 0,
        lines: 0,
    };
    hayro_ccitt::decode(data, &mut runs, &mut ctx).map_err(invalid)?;
    if runs.lines != lines || runs.at != strip.len() {
        return Err(invalid("incomplete fax strip"));
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tiff_pages_follow_the_chain_and_stop_at_a_loop() {
        // Two directories pointing at each other.
        let mut bytes = b"II*\0\x08\0\0\0".to_vec();
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&14u32.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&8u32.to_le_bytes());
        let (found, more) = pages(&bytes, 100).unwrap();
        assert_eq!(found, vec![8, 14]);
        assert!(!more);
        assert_eq!(pages(&bytes, 1).unwrap(), (vec![8], true));
    }
}
