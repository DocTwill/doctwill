// Modified by DocTwill from pdf_oxide 0.3.78 for read-only document extraction.
//! JPEG 2000 (`/JPXDecode`) image decoding via hayro-jpeg2000.
//!
//! ISO 32000-1 §7.4.9: a `/JPXDecode` stream is a JPEG 2000 codestream — either a
//! raw J2K codestream or a JP2-boxed file. hayro-jpeg2000 handles both. This decodes
//! the codestream to interleaved 8-bit-per-component samples; the caller maps the
//! component count to a colour space and applies `/Decode`, `/SMask`, etc.
//!
//! Feature-gated (`jpeg2000`): when the feature is off the call site returns the
//! existing `UnsupportedFilter` error rather than panicking.

use crate::error::Error;
use crate::error::Result;

/// Pass-through filter for `/JPXDecode`.
///
/// Like `DCTDecode`/`JBIG2Decode`, the JPEG 2000 codestream is not decompressed
/// by the generic filter pipeline — it is handed to the image extractor, which
/// decodes it with hayro-jpeg2000 (`decode_jpx`). So this decoder returns its input
/// unchanged. It is always available (even without the `jpeg2000` feature) so the
/// pipeline can surface the codestream; the extractor's feature-gated path then
/// either decodes it or returns a typed `UnsupportedFilter` error.
pub struct JpxDecoder;

impl super::StreamDecoder for JpxDecoder {
    fn decode(&self, input: &[u8]) -> Result<Vec<u8>> {
        Ok(input.to_vec())
    }

    fn name(&self) -> &str {
        "JPXDecode"
    }
}

/// A decoded JPEG 2000 image: interleaved 8-bit samples plus component count.
pub struct JpxImage {
    /// `width * height * num_components` bytes, component-interleaved (row-major).
    pub samples: Vec<u8>,
    pub num_components: u8,
    /// Dimensions of the samples actually decoded. When `decode_jpx_at` was
    /// given a target resolution these may be smaller than the `/Width` and
    /// `/Height` of the image dictionary, so callers must take the geometry
    /// from here rather than from the dictionary.
    pub width: u32,
    pub height: u32,
}

/// Decode a JP2/J2K codestream to interleaved 8-bit-per-component samples.
///
/// hayro-jpeg2000 yields one f32 plane per component (normalized to the component's
/// bit depth); `DecodedImage::data_u8()` interleaves these to 8-bit samples.
/// Components are assumed to share the image dimensions (no chroma subsampling) —
/// the common case for PDF image XObjects; a subsampled component is rejected with a
/// typed error rather than producing misaligned output.
/// Decode a JP2/J2K codestream, optionally at no more than `target` resolution.
///
/// JPEG 2000 is inherently multi-resolution: the codestream stores successive
/// resolution levels, so a smaller image can be produced by decoding fewer of
/// them rather than by decoding everything and shrinking afterwards. When the
/// caller knows the image will be drawn smaller than its stored size — which
/// on a page it usually is — this avoids materialising the full-resolution
/// samples at all.
///
/// That difference is not marginal. One page in the wild carries a
/// 12608 x 16806 JPX image; decoding it at full resolution peaks at 11.3 GB,
/// which no browser tab or phone will survive, for a picture that is painted
/// into a fraction of that.
///
/// `target` is a hint: the decoder picks the smallest resolution level that
/// still covers it, so the result is never smaller than requested and may be
/// larger.
pub fn decode_jpx_at(
    bytes: &[u8],
    target: Option<(u32, u32)>,
    declared: (u32, u32),
) -> Result<JpxImage> {
    decode_jpx_with(bytes, target, declared, true)
}

/// Decode a JP2/J2K codestream to its palette *indices*, one byte per pixel.
///
/// For an image whose dictionary declares an `/Indexed` colour space, the
/// codestream's single component is an index into the dictionary's lookup
/// table, and §7.4.9 (`docs/spec/pdf.md`:3143) has the dictionary win: "If
/// present, it shall determine how the image samples are interpreted, and
/// the colour space specifications in the JPEG2000 data shall be ignored". A JP2 file may carry a palette box of its own for
/// the same indices; resolving through it yields three colour components
/// where the dictionary expects one, and the first of them — the red
/// channel — then stands in for the whole pixel. That is how a page whose
/// palette is four shades of blue came out `R = G = B`.
///
/// The samples are the raw index values, not rescaled to 8 bits, so they can
/// be looked up in the dictionary's table directly. Indices wider than a byte
/// are refused: an `/Indexed` table is indexed by 0..`hival` and "`hival`
/// shall be no greater than 255" (§8.6.6.3, pdf.md:10992), so a component
/// deeper than 8 bits cannot be one.
pub fn decode_jpx_indices_at(
    bytes: &[u8],
    target: Option<(u32, u32)>,
    declared: (u32, u32),
) -> Result<JpxImage> {
    decode_jpx_with(bytes, target, declared, false)
}

fn decode_jpx_with(
    bytes: &[u8],
    target: Option<(u32, u32)>,
    declared: (u32, u32),
    resolve_palette_indices: bool,
) -> Result<JpxImage> {
    use hayro_jpeg2000::{DecodeSettings, DecoderContext, Image};

    use super::picture_limits::{check_pdf_jpx, JPX_OUTPUT};
    check_pdf_jpx(bytes, declared)?;
    let settings = DecodeSettings {
        target_resolution: target,
        resolve_palette_indices,
        ..DecodeSettings::default()
    };

    let image = Image::new(bytes, &settings).map_err(|e| {
        Error::UnsupportedFilter(format!("JPXDecode: JPEG 2000 decode failed: {e:?}"))
    })?;

    let width = image.width();
    let height = image.height();
    let area = u64::from(width) * u64::from(height);
    let channels = u64::from(image.color_space().num_channels()) + u64::from(image.has_alpha());
    if area > JPX_OUTPUT || area.saturating_mul(channels) > 240_000_000 {
        return Err(Error::Image(
            "JPXDecode exceeds the PDF sample budget".into(),
        ));
    }
    let npix = area as usize;

    let mut ctx = DecoderContext::default();
    let decoded = image.decode(&mut ctx).map_err(|e| {
        Error::UnsupportedFilter(format!("JPXDecode: JPEG 2000 decode failed: {e:?}"))
    })?;

    let comps = decoded.components();
    if comps.is_empty() {
        return Err(Error::UnsupportedFilter(
            "JPXDecode: JPEG 2000 image has no components".to_string(),
        ));
    }
    let num_components = comps.len();

    // Palette indices are wanted as they are: the decoder's own interleave
    // would rescale a 4-bit index to the 8-bit range (0..15 → 0..255), and a
    // lookup table cannot be read with that.
    if !resolve_palette_indices {
        let comp = &comps[0];
        if comp.bit_depth() > 8 {
            return Err(Error::UnsupportedFilter(format!(
                "JPXDecode: a {}-bit component cannot index a colour table",
                comp.bit_depth()
            )));
        }
        let s = comp.samples();
        if s.len() != npix {
            return Err(Error::UnsupportedFilter(format!(
                "JPXDecode: index component holds {} samples for a {width}x{height} image",
                s.len()
            )));
        }
        let samples = s
            .iter()
            .map(|&v| v.round().clamp(0.0, 255.0) as u8)
            .collect();
        return Ok(JpxImage {
            samples,
            num_components: 1,
            width,
            height,
        });
    }

    // Fast path: every component is full-resolution (the common case) → use the
    // decoder's own interleave.
    if comps.iter().all(|c| c.samples().len() == npix) {
        return Ok(JpxImage {
            samples: decoded.data_u8(),
            num_components: num_components as u8,
            width,
            height,
        });
    }

    // Chroma-subsampled path (WS1.7). hayro-jpeg2000 0.4 does not expose
    // per-component dimensions, so only the unambiguous 2×2 (4:2:0) case is
    // recovered: a component with ⌈w/2⌉·⌈h/2⌉ samples is nearest-upsampled to
    // full resolution; any other ratio (or non-8-bit depth, where the f32→u8
    // scaling would differ) stays unsupported rather than guessing. Components
    // are then interleaved manually since `data_u8` assumes equal plane sizes.
    let (w, h) = (width as usize, height as usize);
    let (sw, sh) = (width.div_ceil(2) as usize, height.div_ceil(2) as usize);
    let mut planes: Vec<Vec<u8>> = Vec::with_capacity(num_components);
    for (ci, comp) in comps.iter().enumerate() {
        if comp.bit_depth() != 8 {
            return Err(Error::UnsupportedFilter(format!(
                "JPXDecode: subsampled component {ci} with {}-bit depth not supported",
                comp.bit_depth()
            )));
        }
        let s = comp.samples();
        let plane = if s.len() == npix {
            s.iter()
                .map(|&v| v.round().clamp(0.0, 255.0) as u8)
                .collect()
        } else if s.len() == sw * sh {
            upsample_nearest_u8(s, sw, sh, w, h)
        } else {
            return Err(Error::UnsupportedFilter(format!(
                "JPXDecode: subsampled component {ci} ({} samples) — only 2×2 (4:2:0) \
                 subsampling of a {width}×{height} image is supported",
                s.len()
            )));
        };
        planes.push(plane);
    }

    let mut samples = vec![0u8; npix * num_components];
    for (ci, plane) in planes.iter().enumerate() {
        for (i, &px) in plane.iter().enumerate() {
            samples[i * num_components + ci] = px;
        }
    }
    Ok(JpxImage {
        samples,
        width,
        height,
        num_components: num_components as u8,
    })
}

/// Nearest-neighbour upsample of an `sw×sh` f32 sample plane to `fw×fh` u8.
fn upsample_nearest_u8(sub: &[f32], sw: usize, sh: usize, fw: usize, fh: usize) -> Vec<u8> {
    let mut out = vec![0u8; fw * fh];
    for y in 0..fh {
        let sy = (y * sh / fh).min(sh.saturating_sub(1));
        for x in 0..fw {
            let sx = (x * sw / fw).min(sw.saturating_sub(1));
            out[y * fw + x] = sub[sy * sw + sx].round().clamp(0.0, 255.0) as u8;
        }
    }
    out
}
