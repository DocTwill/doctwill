//! Guard the inner compressed image, which can disagree with /Width and
//! /Height or the dimensions of a TIFF tile.
use super::picture_limits::{check_scan, PIXELS, SCAN_PIXELS};
use crate::error::{Error, Result};
use std::array::from_fn;

fn unsafe_header() -> Error {
    Error::Image("invalid or excessive compressed image header".into())
}

fn take<'a>(b: &mut &'a [u8], n: usize) -> Result<&'a [u8]> {
    let (part, tail) = b.split_at_checked(n).ok_or_else(unsafe_header)?;
    *b = tail;
    Ok(part)
}

/// T.81 B.2: only one frame, at most four components. The SOF fixes
/// MCU storage. After the first SOS the entropy stream may be damaged,
/// but every further scan still requires an FF DA marker.
pub fn jpeg_dimensions(data: &[u8]) -> Result<(u32, u32)> {
    jpeg_frame(data).map(|frame| frame.size)
}

struct Frame<'a> {
    size: (u32, u32),
    progressive: bool,
    components: &'a [[u8; 3]],
    ended: bool,
}

fn jpeg_frame(mut data: &[u8]) -> Result<Frame<'_>> {
    if take(&mut data, 2)? != b"\xff\xd8" {
        return Err(unsafe_header());
    }
    let mut dimensions = None;
    let mut markers = 0;
    while !data.is_empty() {
        if data[0] != 255 {
            let Some(offset) = memchr::memchr(255, data) else {
                break;
            };
            data = &data[offset..];
        }
        if take(&mut data, 1)? != [255] {
            return Err(unsafe_header());
        }
        while data.first() == Some(&255) {
            data = &data[1..];
        }
        let marker = take(&mut data, 1)?[0];
        if marker == 0xd9 {
            break;
        }
        markers += 1;
        if markers > 65536 {
            return Err(unsafe_header());
        }
        let n = usize::from(u16::from_be_bytes(
            take(&mut data, 2)?
                .try_into()
                .map_err(|_| unsafe_header())?,
        ));
        let part = take(&mut data, n.checked_sub(2).ok_or_else(unsafe_header)?)?;
        match marker {
            0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf => {
                if dimensions.is_some() || part.len() < 6 {
                    return Err(unsafe_header());
                }
                let h = u32::from(u16::from_be_bytes([part[1], part[2]]));
                let w = u32::from(u16::from_be_bytes([part[3], part[4]]));
                let channels = usize::from(part[5]);
                if !(1..=4).contains(&channels)
                    || part.len() != 6 + 3 * channels
                    || h == 0
                    || w == 0
                {
                    return Err(unsafe_header());
                }
                let mut blocks = 0;
                for component in part[6..].as_chunks::<3>().0 {
                    let (x, y) = (component[1] >> 4, component[1] & 15);
                    if !(1..=4).contains(&x) || !(1..=4).contains(&y) {
                        return Err(unsafe_header());
                    }
                    blocks += u32::from(x) * u32::from(y);
                }
                // Maximum sum of component sampling factors in one MCU.
                if blocks > 10 {
                    return Err(unsafe_header());
                }
                dimensions = Some(Frame {
                    size: (w, h),
                    progressive: matches!(marker, 0xc2 | 0xca),
                    components: part[6..].as_chunks::<3>().0,
                    ended: false,
                });
            }
            0xda => {
                let mut frame = dimensions.ok_or_else(unsafe_header)?;
                frame.ended = check_scans(data)?;
                return Ok(frame);
            }
            0xdc => return Err(unsafe_header()), // DNL cannot change the checked size.
            _ => (),
        }
    }
    Err(unsafe_header())
}

/// Follow marker lengths through progressive scans. A phone's motion
/// photo can append megabytes of video after EOI. Conversely comments
/// between scans can contain an FF D9 pair that is not a marker.
fn check_scans(mut data: &[u8]) -> Result<bool> {
    let mut scans = 1;
    let mut markers = 0;
    while let Some(at) = memchr::memchr(255, data) {
        data = &data[at + 1..];
        while data.first() == Some(&255) {
            data = &data[1..];
        }
        let Some((&marker, tail)) = data.split_first() else {
            break;
        };
        data = tail;
        match marker {
            0xd9 => return Ok(true),
            0 | 0xd0..=0xd7 => continue,
            0xda => {
                scans += 1;
                if scans > 100 {
                    return Err(unsafe_header());
                }
            }
            0xc4 | 0xcc | 0xdb | 0xdd | 0xe0..=0xef | 0xfe => (),
            _ => break,
        }
        markers += 1;
        if markers > 65536 {
            return Err(unsafe_header());
        }
        let Some(len) = data.first_chunk().copied().map(u16::from_be_bytes) else {
            break;
        };
        if len < 2 {
            break;
        }
        let Some(rest) = data.get(usize::from(len)..) else {
            break;
        };
        data = rest;
    }
    // Marker synchronization was lost. Let the decoder recover any
    // remaining pixels, but every possible SOS now counts against it.
    if memchr::memmem::find_iter(data, b"\xff\xda")
        .nth(100 - scans)
        .is_some()
    {
        return Err(unsafe_header());
    }
    Ok(false)
}

/// A tolerant JPEG decoder can replace all remaining rows with grey.
/// On files without an end marker distinguish that case from a complete
/// scan missing only the marker. T.81 C.1 forbids an all-ones Huffman
/// code. Supply stuffed ones for lookahead, so an unfinished scan fails
/// instead of decoding synthetic zeroes when the decoder reaches EOI.
pub fn jpeg_ends_early(data: &[u8]) -> bool {
    use std::io::Read;
    if data.ends_with(b"\xff\xd9") || !data.starts_with(b"\xff\xd8") {
        return false;
    }
    let Ok(frame) = jpeg_frame(data) else {
        return false;
    };
    if frame.ended {
        return false;
    }
    let (w, h) = frame.size;
    let progressive = frame.progressive;
    // Progressive decoders can keep all coefficients even at preview size.
    if u64::from(w) * u64::from(h) > if progressive { PIXELS } else { SCAN_PIXELS } {
        return true;
    }
    let body = data.strip_suffix(&[255]).unwrap_or(data);
    // T.81 G.1.2.2. A DC refinement scan has one raw bit per block.
    // It can run out of bits even if all the missing bits leave the
    // reconstructed samples unchanged after rounding.
    if progressive && short_dc_refinement(body, &frame) {
        return true;
    }
    let probe = |padding: &[u8]| {
        let input = body.chain(padding).chain(&b"\xff\xd9"[..]);
        let mut decoder = jpeg_decoder::Decoder::new(input);
        decoder.set_max_decoding_buffer_size(4 * PIXELS as usize);
        if !progressive {
            decoder.scale(1, 1)?;
        }
        decoder.decode()
    };
    match probe(&[255, 0].repeat(16)) {
        // Progressive refinement scans may need only raw bits. If changing
        // the lookahead changes a pixel, the original bytes did not suffice.
        Ok(first) if progressive => !probe(&[0; 8]).is_ok_and(|second| first == second),
        Err(jpeg_decoder::Error::Io(_) | jpeg_decoder::Error::Format(_)) => true,
        _ => false,
    }
}

fn short_dc_refinement(data: &[u8], frame: &Frame<'_>) -> bool {
    let Some(at) = memchr::memmem::rfind(data, b"\xff\xda") else {
        return false;
    };
    let Some(header) = data.get(at + 4..) else {
        return false;
    };
    let Some(channels @ 1..=4) = header.first().copied() else {
        return false;
    };
    let tail = 1 + usize::from(channels) * 2;
    let Some([0, 0, shift, bits @ ..]) = header.get(tail..) else {
        return false;
    };
    if shift >> 4 == 0 || memchr::memmem::find(bits, b"\xff\xc4").is_some() {
        return false;
    }
    let horizontal = |c: &[u8; 3]| u32::from(c[1] >> 4);
    let vertical = |c: &[u8; 3]| u32::from(c[1] & 15);
    let cols = 8 * frame.components.iter().map(horizontal).max().unwrap_or(1);
    let rows = 8 * frame.components.iter().map(vertical).max().unwrap_or(1);
    let (w, h) = frame.size;
    let mut blocks = 0;
    for entry in header[1..tail].as_chunks::<2>().0 {
        let Some(c) = frame.components.iter().find(|c| c[0] == entry[0]) else {
            return false;
        };
        blocks += if channels == 1 {
            (w * horizontal(c)).div_ceil(cols) * (h * vertical(c)).div_ceil(rows)
        } else {
            w.div_ceil(cols) * h.div_ceil(rows) * horizontal(c) * vertical(c)
        };
    }
    let bytes = bits.len() - memchr::memmem::find_iter(bits, b"\xff\x00").count();
    bytes * 8 < blocks as usize
}

pub(crate) fn check_jpeg(data: &[u8], declared: (u32, u32)) -> Result<()> {
    check_scan(jpeg_dimensions(data)?, declared, SCAN_PIXELS)
}

fn jbig2_limits(width: u32, height: u32) -> Result<jbig2_decoder::Limits> {
    let area = u64::from(width) * u64::from(height);
    if area == 0 || area > SCAN_PIXELS {
        return Err(unsafe_header());
    }
    let mut limits = jbig2_decoder::Limits::default();
    limits.max_pages = 1;
    // The same axis limits cover the page and the concatenated patterns
    // in a halftone dictionary, which can be wider than the whole page.
    // Bound the area separately, allowing for padded PDF dimensions.
    limits.max_width = u32::from(u16::MAX);
    limits.max_height = u32::from(u16::MAX);
    limits.max_pixels_per_page = (u64::from(width.saturating_add(63))
        * u64::from(height.saturating_add(63)))
    .min(SCAN_PIXELS);
    // Symbols, shared dictionaries and retained structures keep the
    // same caps even when the page bitmap is larger.
    let extra_pixels = area.saturating_sub(PIXELS);
    let area = area.min(PIXELS);
    limits.max_stream_bytes = 64 << 20;
    limits.max_decoder_managed_memory_bytes = (16 << 20) + area * 4;
    limits.max_retained_state_bytes = (8 << 20) + area * 2;
    limits.max_cumulative_decoded_bitmap_bytes = (16 << 20) + area * 8;
    // A generic arithmetic region charges per decoded bit, including
    // those in the additional rows of a full-size 600 dpi page.
    limits.max_work_units = (64 << 20) + area * 64 + extra_pixels * 20;
    limits.max_symbols = 65535;
    limits.max_segments = 4096;
    Ok(limits)
}

/// The pages of a JBIG2 file that stands on its own.
pub struct Jbig2File(jbig2_decoder::DecodedDocument);

impl Jbig2File {
    /// Reads all pages, if none has more than `pixels` and all together no more than a large scan.
    pub fn open(bytes: &[u8], pixels: u64) -> Result<Self> {
        // jbig2enc, which most programs use, names a page in the segment that ends the file.
        let mended;
        let last = bytes.len().saturating_sub(11);
        let bytes = if matches!(bytes, [.., 0x33, 0, page, 0, 0, 0, 0] if *page != 0) {
            mended = [&bytes[..last + 6], &[0; 5]].concat();
            &mended
        } else {
            bytes
        };
        let failure = |e| Error::Image(format!("JBIG2 decode error: {e}"));
        let mut limits = jbig2_decoder::Limits::default();
        limits.max_width = u32::from(u16::MAX);
        limits.max_height = u32::from(u16::MAX);
        let said = jbig2_decoder::Decoder::new(limits)
            .inspect(bytes)
            .map_err(failure)?;
        let pages = said.pages();
        let wide = pages.iter().map(|page| page.width()).max().unwrap_or(0);
        let high: u64 = pages.iter().map(|page| u64::from(page.height())).sum();
        let large = |page: &jbig2_decoder::PageInfo| {
            u64::from(page.width()) * u64::from(page.height()) > pixels
        };
        if pages.is_empty() || pages.iter().any(large) {
            return Err(unsafe_header());
        }
        let mut limits = jbig2_limits(wide, u32::try_from(high).map_err(|_| unsafe_header())?)?;
        limits.max_pages = pages.len() as _;
        let decoder = jbig2_decoder::Decoder::new(limits);
        decoder.decode(bytes).map(Self).map_err(failure)
    }

    pub fn count(&self) -> usize {
        self.0.pages().len()
    }

    /// Width, height and a byte for each pixel, white as 255.
    pub fn page(&self, number: usize) -> (u32, u32, Vec<u8>) {
        let map = self.0.pages()[number].bitmap();
        let (w, h) = (map.width(), map.height());
        let rows = map.bytes().chunks_exact(map.stride()).take(h as usize);
        let dots = rows.flat_map(|row| {
            (0..w as usize).map(|x| {
                if row[x / 8] & (0x80 >> (x % 8)) == 0 {
                    255
                } else {
                    0
                }
            })
        });
        (w, h, dots.collect())
    }
}

/// JBIG2 dictionary symbol dimensions are entropy coded. Bound them
/// *inside* the codec as they become known, including globals, retained
/// references, halftone grids, cumulative bitmap bytes and decode work.
pub(crate) fn jbig2(
    bytes: &[u8],
    shared: Option<&[u8]>,
    width: u32,
    height: u32,
) -> Result<Vec<u8>> {
    use jbig2_decoder::{Decoder, EmbeddedPolicy};
    // A bilevel page with shared symbols can be just a few kilobytes.
    // The entropy decoder bounds every allocation, including globals.
    let decoder = Decoder::new(jbig2_limits(width, height)?);
    let failure = |e| Error::Image(format!("JBIG2 decode error: {e}"));
    let globals = shared
        .map(|data| decoder.parse_globals(data))
        .transpose()
        .map_err(failure)?;
    let decode = |input: &[u8]| {
        decoder.decode_embedded_with_policy(input, globals.as_ref(), EmbeddedPolicy::BestEffort)
    };
    let doc = decode(bytes)
        .or_else(|err| {
            if bytes.ends_with(b"\n") {
                decode(bytes.trim_ascii_end())
            } else {
                Err(err)
            }
        })
        .map_err(failure)?
        .value;
    let [page] = doc.pages() else {
        return Err(unsafe_header());
    };
    let map = page.bitmap();
    if map.width() < width || map.height() < height {
        return Err(unsafe_header());
    }
    // The eight pixels of a byte at once. A bit that is set is black.
    let pixel = |byte: usize, bit: usize| if byte & (0x80 >> bit) == 0 { 255 } else { 0 };
    let table: [[u8; 8]; 256] = from_fn(|byte| from_fn(|bit| pixel(byte, bit)));
    let (whole, rest) = (width as usize / 8, width as usize % 8);
    let mut pixels = Vec::with_capacity(width as usize * height as usize);
    for row in map.bytes().chunks_exact(map.stride()).take(height as usize) {
        for byte in &row[..whole] {
            pixels.extend_from_slice(&table[usize::from(*byte)]);
        }
        if rest > 0 {
            pixels.extend_from_slice(&table[usize::from(row[whole])][..rest]);
        }
    }
    Ok(pixels)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn jpeg_tail_is_not_counted_as_scans_but_comments_are_not_eoi() {
        let mut stream = vec![255, 217];
        stream.extend([255, 218, 0, 2].repeat(101));
        assert!(check_scans(&stream).is_ok());
        let mut comment = vec![255, 254, 0, 4, 255, 217];
        comment.extend_from_slice(&stream[2..]);
        assert!(check_scans(&comment).is_err());
    }
    #[test]
    fn scan_limits_keep_the_source_and_output_separate() {
        let size = (4960, 7016);
        assert!(check_scan(size, size, SCAN_PIXELS).is_ok());
        assert!(check_scan(size, (32, 32), SCAN_PIXELS).is_err());
        assert!(check_scan(size, size, PIXELS).is_err());
        assert!(jbig2_limits(size.0, size.1).unwrap().max_pixels_per_page > PIXELS);
    }
    #[test]
    fn a_cut_inter_scan_table_cannot_hide_a_scan_bomb() {
        let mut jpeg = vec![
            255, 216, 255, 194, 0, 11, 8, 0, 48, 0, 64, 1, 1, 17, 0, 255, 218, 0, 8, 1, 1, 0, 0, 0,
            0, 255, 196, 255, 255, 0,
        ];
        assert_eq!(jpeg_dimensions(&jpeg).unwrap(), (64, 48));
        jpeg.extend([255, 218].repeat(100));
        assert!(jpeg_dimensions(&jpeg).is_err());
    }

    #[test]
    fn wide_halftone_dictionary_does_not_increase_the_page_budget() {
        let limits = jbig2_limits(399, 400).unwrap();
        assert!(limits.max_width >= 10_000 && limits.max_height >= 8);
        assert!(limits.max_pixels_per_page >= 10_000 * 8);
        assert_eq!(limits.max_pixels_per_page, 462 * 463);
        assert!(jbig2_limits(65535, 65535).is_err());
    }

    #[test]
    fn huge_jbig2_page_and_reference_list_are_refused() {
        let mut page = vec![0, 0, 0, 1, 48, 0, 1, 0, 0, 0, 19];
        page.extend_from_slice(&[255; 19]);
        assert!(jbig2(&page, None, 64, 48).is_err());
        assert!(jbig2(&[0, 0, 0, 1, 48, 255, 255, 255, 255], None, 64, 48).is_err());
    }
}
