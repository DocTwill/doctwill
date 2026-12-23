//! TIFF 6.0 sections 8, 13–15 and 21. Each plane has its own grid of
//! padded tiles. Chunk numbering and the last tile's dimensions restart
//! with each plane. FillOrder applies before decompressing a chunk.
use super::{Decoder, DynamicImage, Read, Result, Seek, Tag, invalid, word};

pub(super) fn expand(src: &[u8], compression: u16, out: &mut [u8]) -> Result<()> {
    let bad = || invalid("wrong expanded TIFF strip or tile size");
    match compression {
        1 => out.copy_from_slice(src.get(..out.len()).ok_or_else(bad)?),
        5 => {
            let mut codec = weezl::decode::Decoder::with_tiff_size_switch(weezl::BitOrder::Msb, 8);
            let mut remaining = src;
            let mut written = 0;
            while written < out.len() {
                let result = codec.decode_bytes(remaining, &mut out[written..]);
                result.status.map_err(invalid)?;
                if result.consumed_in == 0 && result.consumed_out == 0 {
                    return Err(bad());
                }
                remaining = &remaining[result.consumed_in..];
                written += result.consumed_out;
            }
        }
        8 | 32946 => {
            flate2::read::ZlibDecoder::new(src)
                .read_exact(out)
                .map_err(|_| bad())?;
        }
        32773 => {
            let mut input = src;
            let mut dst = out;
            while !dst.is_empty() {
                let (&code, rest) = input.split_first().ok_or_else(bad)?;
                input = rest;
                if code == 128 {
                    continue;
                }
                let literal = code < 128;
                let n = if literal {
                    1 + usize::from(code)
                } else {
                    257 - usize::from(code)
                };
                let (run, tail) = dst.split_at_mut(dst.len().min(n));
                if literal {
                    let (body, rest) = input.split_at_checked(run.len()).ok_or_else(bad)?;
                    run.copy_from_slice(body);
                    input = rest;
                } else {
                    let (&value, rest) = input.split_first().ok_or_else(bad)?;
                    run.fill(value);
                    input = rest;
                }
                dst = tail;
            }
        }
        _ => return Err(invalid("unsupported TIFF plane compression")),
    }
    Ok(())
}

// Extra channels participate in prediction and the row stride even
// when they have no visual meaning. Omit them only after reconstruction.
fn compact<T: Copy>(data: &mut Vec<T>, samples: usize, colours: usize, alpha: Option<usize>) {
    let kept = colours + usize::from(alpha.is_some());
    if kept == samples {
        return;
    }
    let count = data.len() / samples;
    for index in 0..count {
        let (start, out) = (index * samples, index * kept);
        data.copy_within(start..start + colours, out);
        if let Some(channel) = alpha {
            data[out + colours] = data[start + channel];
        }
    }
    data.truncate(count * kept);
}

fn cmyk<T>(data: &mut Vec<T>, samples: usize, max: u32)
where
    T: Copy + Default + Into<u32> + TryFrom<u32>,
{
    let kept = samples - 1;
    let count = data.len() / samples;
    for i in 0..count {
        let start = i * samples;
        let out = i * kept;
        let white = max - data[start + 3].into();
        for c in 0..3 {
            let v = ((max - data[start + c].into()) * white + max / 2) / max;
            data[out + c] = T::try_from(v).unwrap_or_default();
        }
        if samples == 5 {
            data[out + 3] = data[start + 4];
        }
    }
    data.truncate(count * kept);
}

pub(super) struct Layout {
    samples: usize,
    colours: usize,
    alpha: Option<(usize, bool)>,
    photo: u32,
    depth: usize,
    predictor: u16,
    floating: bool,
    planar: bool,
    reverse: bool,
    compression: u16,
    little: bool,
}

impl Layout {
    pub(super) fn select<R: Read + Seek>(
        decoder: &mut Decoder<R>,
        photo: u32,
        samples: usize,
        compression: u16,
        reverse: bool,
        little: bool,
    ) -> Result<Option<Self>> {
        let colours = match photo {
            0 | 1 => 1,
            2 => 3,
            5 => 4,
            _ => return Ok(None),
        };
        let tiled = decoder.get_chunk_type() == tiff::decoder::ChunkType::Tile;
        let planar = samples > 1
            && decoder
                .find_tag_unsigned::<u16>(Tag::PlanarConfiguration)
                .map_err(invalid)?
                == Some(2);
        let bits = decoder
            .find_tag(Tag::BitsPerSample)
            .map_err(invalid)?
            .map(|tag| tag.into_u16_vec())
            .transpose()
            .map_err(invalid)?
            .unwrap_or_else(|| vec![1]);
        let depth = usize::from(
            *bits
                .first()
                .ok_or_else(|| invalid("missing TIFF bit depth"))?,
        );
        let formats = decoder
            .find_tag(Tag::SampleFormat)
            .map_err(invalid)?
            .map(|tag| tag.into_u16_vec())
            .transpose()
            .map_err(invalid)?;
        let unsigned = formats.as_ref().is_none_or(|v| v.iter().all(|&t| t == 1));
        let floating = formats
            .as_ref()
            .is_some_and(|v| !v.is_empty() && v.iter().all(|&t| t == 3))
            && depth == 32
            && photo <= 2
            && samples <= 4;
        let predictor = decoder
            .find_tag_unsigned::<u16>(Tag::Predictor)
            .map_err(invalid)?
            .unwrap_or(1);
        let int_rgb = photo == 2 && unsigned && depth == 32;
        let extra = samples > colours;
        if !(extra || reverse || int_rgb || (tiled && (planar || compression == 5))) {
            return Ok(None);
        }
        if !(unsigned || floating && predictor == 1)
            || bits.iter().any(|&n| usize::from(n) != depth)
            || !(colours..=5).contains(&samples)
            || !(matches!(depth, 8 | 16)
                || int_rgb && samples <= 4
                || floating
                || samples == 1 && matches!(depth, 1 | 2 | 4))
            || !matches!(predictor, 1 | 2)
            || predictor == 2 && depth < 8
            || !matches!(compression, 1 | 5 | 8 | 32946 | 32773)
        {
            // A decoder that has discarded an unspecified channel cannot
            // reverse prediction with the original pixel stride.
            if int_rgb || extra && (predictor == 2 || tiled) {
                return Err(invalid("unsupported TIFF predictor or extra sample layout"));
            }
            return Ok(None);
        }
        // TIFF 6.0 section 8. A zero extra sample is unspecified, not
        // coverage. Preserve the historical RGBA assumption only for
        // an absent tag on a file with exactly one additional channel.
        let tags = decoder
            .find_tag(Tag::ExtraSamples)
            .map_err(invalid)?
            .map(|tag| tag.into_u16_vec())
            .transpose()
            .map_err(invalid)?;
        let alpha = match tags {
            Some(t) => t
                .into_iter()
                .take(samples - colours)
                .enumerate()
                .find(|(_, tag)| matches!(*tag, 1 | 2))
                .map(|(i, tag)| (colours + i, tag == 1)),
            None if photo == 2 && samples == 4 => Some((3, false)),
            None => None,
        };
        Ok(Some(Self {
            samples,
            colours,
            alpha,
            planar,
            reverse,
            compression,
            little,
            depth,
            predictor,
            floating,
            photo,
        }))
    }
    pub(super) fn read<R: Read + Seek>(
        &self,
        bytes: &[u8],
        decoder: &mut Decoder<R>,
        width: u32,
        height: u32,
    ) -> Result<DynamicImage> {
        let samples = self.samples;
        let (depth, photo, predictor) = (self.depth, self.photo, self.predictor);
        let tiled = decoder.get_chunk_type() == tiff::decoder::ChunkType::Tile;
        let (offsets, lengths) = if tiled {
            (Tag::TileOffsets, Tag::TileByteCounts)
        } else {
            (Tag::StripOffsets, Tag::StripByteCounts)
        };
        let offsets = decoder.get_tag_u64_vec(offsets).map_err(invalid)?;
        let lengths = decoder.get_tag_u64_vec(lengths).map_err(invalid)?;
        let (cw, ch) = decoder.chunk_dimensions();
        let (cw, ch) = (
            cw as usize,
            if tiled { ch } else { ch.min(height) } as usize,
        );
        let (w, h) = (width as usize, height as usize);
        let across = w.div_ceil(cw);
        let per_plane = across * h.div_ceil(ch);
        let planes = if self.planar { samples } else { 1 };
        let channels = samples / planes;
        if offsets.len() != per_plane * planes || lengths.len() != offsets.len() {
            return Err(invalid("wrong TIFF plane chunk count"));
        }
        let row_bytes = |width: usize| {
            if depth >= 8 {
                width * channels * (depth / 8)
            } else {
                (width * depth).div_ceil(8)
            }
        };
        let stride = row_bytes(cw);
        // Page and padded tile dimensions, including all planes and
        // summed compressed lengths, have been checked by validate_chunks.
        let size = w * h * samples;
        let mut data8 = vec![0u8; if depth >= 16 { 0 } else { size }];
        let mut data16 = vec![0u16; if depth >= 16 { size } else { 0 }];
        let mut tile = vec![0u8; stride * ch.min(h)];
        let mut reversed = Vec::new();
        for (i, (offset, len)) in offsets.into_iter().zip(lengths).enumerate() {
            let rest = bytes
                .get(usize::try_from(offset).map_err(invalid)?..)
                .ok_or_else(|| invalid("bad TIFF chunk offset"))?;
            let mut src = &rest[..rest.len().min(usize::try_from(len).map_err(invalid)?)];
            if self.reverse {
                reversed.clear();
                reversed.extend(src.iter().map(|b| b.reverse_bits()));
                src = &reversed;
            }
            let number = i % per_plane;
            let left = number % across * cw;
            let top = number / across * ch;
            let rows = ch.min(h - top);
            let cols = cw.min(w - left);
            // The final visible row can end before right or bottom
            // tile padding. No decoder needs to consume that padding.
            let needed = (rows - 1) * stride + row_bytes(cols);
            expand(src, self.compression, &mut tile[..needed])?;
            for y in 0..rows {
                let row = &tile[y * stride..(y + 1) * stride];
                let base = ((top + y) * w + left) * samples + i / per_plane;
                let mut previous = [0u32; 4];
                for j in 0..cols * channels {
                    let at = base + j * planes;
                    let differenced = predictor == 2 && j >= channels;
                    if depth == 32 {
                        // Preserve full precision until prediction has
                        // been reversed in the stored sample domain.
                        let raw = row[4 * j..4 * j + 4].try_into().map_err(invalid)?;
                        let value = if self.little {
                            u32::from_le_bytes(raw)
                        } else {
                            u32::from_be_bytes(raw)
                        };
                        if self.floating {
                            // Floating-point RGB samples are normalized,
                            // including associated and straight coverage.
                            let unit = f32::from_bits(value);
                            if !unit.is_finite() {
                                return Err(invalid("nonfinite TIFF sample"));
                            }
                            data16[at] = (unit.clamp(0., 1.) * 65535.).round() as u16;
                            continue;
                        }
                        let prev = &mut previous[j % channels];
                        *prev = if differenced {
                            prev.wrapping_add(value)
                        } else {
                            value
                        };
                        data16[at] = ((u64::from(*prev) + 32768) / 65537) as u16;
                    } else if depth == 16 {
                        let sample = word(&row[2 * j..], self.little);
                        data16[at] = if differenced {
                            sample.wrapping_add(data16[at - samples])
                        } else {
                            sample
                        };
                    } else {
                        let sample = if depth == 8 {
                            row[j]
                        } else {
                            let mask = (1usize << depth) - 1;
                            let index =
                                usize::from(row[j * depth / 8] >> (8 - depth - j * depth % 8))
                                    & mask;
                            (255 * index / mask) as u8
                        };
                        data8[at] = if differenced {
                            sample.wrapping_add(data8[at - samples])
                        } else {
                            sample
                        };
                    }
                }
            }
        }
        // TIFF ExtraSamples=1 stores colour multiplied by alpha. Return
        // straight samples to extraction and let the shared OCR stage
        // apply the white background exactly once.
        let alpha = self.alpha.map(|(channel, _)| channel);
        compact(&mut data8, samples, self.colours, alpha);
        compact(&mut data16, samples, self.colours, alpha);
        let mut samples = self.colours + usize::from(alpha.is_some());
        if self.alpha.is_some_and(|(_, associated)| associated) {
            for px in data8.chunks_exact_mut(samples) {
                let (colours, alpha) = px.split_at_mut(samples - 1);
                let a = u16::from(alpha[0]);
                for v in colours {
                    *v = (u16::from(*v).min(a) * 255 + a / 2)
                        .checked_div(a)
                        .unwrap_or(0) as u8;
                }
            }
            for px in data16.chunks_exact_mut(samples) {
                let (colours, alpha) = px.split_at_mut(samples - 1);
                let a = u32::from(alpha[0]);
                for v in colours {
                    *v = (u32::from(*v).min(a) * 65535 + a / 2)
                        .checked_div(a)
                        .unwrap_or(0) as u16;
                }
            }
        }
        if photo == 0 {
            for value in data8.iter_mut().step_by(samples) {
                *value = !*value;
            }
            for value in data16.iter_mut().step_by(samples) {
                *value = !*value;
            }
        }
        if photo == 5 {
            cmyk(&mut data8, samples, 255);
            cmyk(&mut data16, samples, 65535);
            samples -= 1;
        }
        macro_rules! output {
            ($kind:ident,$values:expr) => {
                image::ImageBuffer::from_raw(width, height, $values).map(DynamicImage::$kind)
            };
        }
        match (samples, depth >= 16) {
            (1, false) => output!(ImageLuma8, data8),
            (2, false) => output!(ImageLumaA8, data8),
            (3, false) => output!(ImageRgb8, data8),
            (4, false) => output!(ImageRgba8, data8),
            (1, true) => output!(ImageLuma16, data16),
            (2, true) => output!(ImageLumaA16, data16),
            (3, true) => output!(ImageRgb16, data16),
            (4, true) => output!(ImageRgba16, data16),
            _ => None,
        }
        .ok_or_else(|| invalid("wrong TIFF plane buffer size"))
    }
}
