//! Decoder input bounds shared by file pictures and PDF image streams.
//! The PDF dictionary is not authoritative about the inner image size.
use crate::error::{Error, Result};

pub(super) const PIXELS: u64 = 32_000_000;
pub(super) const ALLOCATION: u64 = 16 * PIXELS + (64 << 20);

/// A page rendered at 32 MP can contain a 600 dpi scan. Permit a larger
/// source only if the dictionary and the coded dimensions agree. A blank
/// page compresses to very few bytes, so bound the actual work instead.
pub(crate) const SCAN_PIXELS: u64 = 160_000_000;
pub(super) const JPX_OUTPUT: u64 = 80_000_000;
pub(super) fn check_scan(actual: (u32, u32), declared: (u32, u32), ceiling: u64) -> Result<()> {
    let area = u64::from(actual.0) * u64::from(actual.1);
    if area > PIXELS && (actual != declared || area > ceiling) {
        return Err(Error::Image(
            "invalid or excessive PDF scan dimensions".into(),
        ));
    }
    Ok(())
}

/// For JPEG 2000 the decoder can discard resolution levels. Check both
/// the full-resolution packet layout and the reduced sample buffer.
pub(super) fn check_pdf_jpx(bytes: &[u8], declared: (u32, u32)) -> Result<()> {
    let (s, _) = codestream(bytes)?;
    let width = long(s, 8)?
        .checked_sub(long(s, 16)?)
        .ok_or_else(malformed)?;
    let height = long(s, 12)?
        .checked_sub(long(s, 20)?)
        .ok_or_else(malformed)?;
    check_scan((width, height), declared, 256_000_000)?;
    check_layout(bytes, 256_000_000, ALLOCATION, JPX_OUTPUT)
}

fn malformed() -> Error {
    Error::Image("unsafe or truncated JPEG 2000 header".into())
}
fn word(b: &[u8], i: usize) -> Result<u16> {
    b.get(i..)
        .and_then(|v| v.first_chunk())
        .copied()
        .map(u16::from_be_bytes)
        .ok_or_else(malformed)
}
fn long(b: &[u8], i: usize) -> Result<u32> {
    b.get(i..)
        .and_then(|v| v.first_chunk())
        .copied()
        .map(u32::from_be_bytes)
        .ok_or_else(malformed)
}

/// JPEG 2000 Part 1, annex I. Walk every box before the decoder sees it.
/// In particular a three-column palette does not make a 256-component
/// codestream a three-component allocation.
fn next_box<'a>(bytes: &mut &'a [u8]) -> Result<(&'a [u8], &'a [u8])> {
    let (header, len) = match long(bytes, 0)? {
        0 => (8, bytes.len()),
        1 => {
            let len = u64::from_be_bytes(
                bytes
                    .get(8..16)
                    .ok_or_else(malformed)?
                    .try_into()
                    .map_err(|_| malformed())?,
            );
            (16, usize::try_from(len).map_err(|_| malformed())?)
        }
        n => (8, n as usize),
    };
    let (part, tail) = bytes.split_at_checked(len).ok_or_else(malformed)?;
    let data = part.get(header..).ok_or_else(malformed)?;
    *bytes = tail;
    Ok((&part[4..8], data))
}

fn codestream(mut bytes: &[u8]) -> Result<(&[u8], u64)> {
    if bytes.starts_with(b"\xff\x4f") {
        return Ok((bytes, 0));
    }
    let mut stream = None;
    let mut palette = 0;
    while !bytes.is_empty() {
        let (kind, mut data) = match next_box(&mut bytes) {
            Ok(pair) => pair,
            // A PDF stream length can include the final line break.
            // The decoder likewise stops on the first incomplete box.
            Err(_) if stream.is_some() => break,
            Err(error) => return Err(error),
        };
        match kind {
            b"jp2c" => {
                if stream.replace(data).is_some() {
                    return Err(malformed());
                }
            }
            b"jp2h" => {
                while !data.is_empty() {
                    let (name, body) = next_box(&mut data)?;
                    match name {
                        b"ihdr" if word(body, 8)? > 5 => return Err(malformed()),
                        b"pclr" => {
                            let n = u64::from(*body.get(2).ok_or_else(malformed)?);
                            if n == 0 || n > 5 || word(body, 0)? > 1024 {
                                return Err(malformed());
                            }
                            palette = n;
                        }
                        b"cmap" if body.len() > 20 => return Err(malformed()),
                        b"cdef" if word(body, 0)? > 5 => return Err(malformed()),
                        _ => (),
                    }
                }
            }
            _ => (),
        }
    }
    Ok((stream.ok_or_else(malformed)?, palette))
}

struct Geometry {
    pixels: u64,
    components: u64,
    tile_x: u64,
    tile_y: u64,
    tiles: u64,
    expanded: u64,
}

impl Geometry {
    // ITU-T T.800 A.5.1, SIZ. Bound the reference grid as well as the
    // cropped image. Tile arrays are built before reading any tile data.
    fn read(s: &[u8], palette: u64, max_pixels: u64) -> Result<Self> {
        if !s.starts_with(b"\xff\x4f\xff\x51") {
            return Err(malformed());
        }
        let components = u64::from(word(s, 40)?);
        if !(1..=5).contains(&components) || u64::from(word(s, 4)?) != 38 + components * 3 {
            return Err(malformed());
        }
        let axis = |at| -> Result<(u64, u64, u64)> {
            let n = u64::from(long(s, at)?);
            let origin = u64::from(long(s, at + 8)?);
            let tile = u64::from(long(s, at + 16)?);
            let start = u64::from(long(s, at + 24)?);
            if n <= origin
                || tile == 0
                || start > origin
                || start + tile <= origin
                || start + tile > u64::from(u32::MAX)
            {
                return Err(malformed());
            }
            Ok((n, tile.min(n), (n - start).div_ceil(tile)))
        };
        let (w, tile_x, nx) = axis(8)?;
        let (h, tile_y, ny) = axis(12)?;
        let pixels = w * h;
        let tiles = nx * ny;
        if pixels > max_pixels {
            return Err(Error::Image("JPEG 2000 exceeds max_pixels".into()));
        }
        // Isot is 16 bits. Each tile must have at least SOT and SOD.
        if tiles > 65535 || tiles > s.len() as u64 / 14 {
            return Err(malformed());
        }
        Ok(Self {
            pixels,
            components,
            tile_x,
            tile_y,
            tiles,
            expanded: components.max(palette),
        })
    }
    // A.6.1 and A.6.2. Count the maximum per-component working set of a
    // tile. Account for a partial block on each grid boundary. Saturation
    // means refusal, never a wrap to a smaller cost.
    fn style(&self, data: &[u8]) -> Result<(u64, u64)> {
        let flags = *data.first().ok_or_else(malformed)?;
        let levels = *data.get(1).ok_or_else(malformed)?;
        let x = u32::from(*data.get(2).ok_or_else(malformed)?) + 2;
        let y = u32::from(*data.get(3).ok_or_else(malformed)?) + 2;
        if levels > 30
            || x + y > 12
            || data.len()
                != 6 + if flags & 1 != 0 {
                    usize::from(levels) + 1
                } else {
                    0
                }
        {
            return Err(malformed());
        }
        let mut precincts = 0u64;
        let mut blocks = 0u64;
        for r in 0..=levels {
            let scale = 1u64 << (levels - r);
            let (w, h) = (self.tile_x.div_ceil(scale), self.tile_y.div_ceil(scale));
            let pp = if flags & 1 != 0 {
                data[6 + usize::from(r)]
            } else {
                0xff
            };
            let (px, py) = (u32::from(pp & 15), u32::from(pp >> 4));
            let count = |a, b| (w.div_ceil(1u64 << a) + 1) * (h.div_ceil(1u64 << b) + 1);
            precincts = precincts.saturating_add(count(px, py));
            // Each non-lowest resolution stores three high-frequency bands.
            let shift = u32::from(r > 0);
            let bands = if r == 0 { 1 } else { 3 };
            blocks = blocks
                .saturating_add(count(px.min(x + shift), py.min(y + shift)).saturating_mul(bands));
        }
        Ok((precincts, blocks))
    }
}

/// Admit only bounded JP2/J2K codestreams, before constructing the decoder.
/// A layer creates a packet per component, resolution and precinct. Both
/// COD and COC may be replaced in tile parts, including later tile parts.
pub fn check_jpx(bytes: &[u8], max_pixels: u64, max_bytes: u64) -> Result<()> {
    check_layout(bytes, max_pixels, max_bytes, max_pixels)
}

fn check_layout(bytes: &[u8], max_pixels: u64, max_bytes: u64, max_samples: u64) -> Result<()> {
    let (s, palette) = codestream(bytes)?;
    let g = Geometry::read(s, palette, max_pixels)?;
    let mut pos = 4 + usize::from(word(s, 4)?);
    let mut layers = 0u64;
    let (mut precincts, mut blocks) = (0, 0);
    let mut tile_end = None;
    let mut parts = 0u64;
    while pos < s.len() {
        // After a complete tile part the only continuation is SOT.
        // Some encoders omit EOC and leave a few trailing bytes.
        if parts != 0 && tile_end.is_none() && !s[pos..].starts_with(b"\xff\x90") {
            break;
        }
        let marker = word(s, pos)?;
        if marker == 0xffd9 {
            break;
        }
        if marker == 0xff93 {
            let end = tile_end.take().ok_or_else(malformed)?;
            if end < pos + 2 || end > s.len() {
                return Err(malformed());
            }
            pos = end;
            continue;
        }
        if (0xff30..=0xff3f).contains(&marker) {
            pos += 2;
            continue;
        }
        let n = usize::from(word(s, pos + 2)?);
        let next = pos.checked_add(2 + n).ok_or_else(malformed)?;
        let data = s.get(pos + 4..next).ok_or_else(malformed)?;
        match marker {
            0xff90 => {
                if n != 10 || tile_end.is_some() {
                    return Err(malformed());
                }
                let len = long(data, 2)? as usize;
                tile_end = Some(if len == 0 {
                    s.len()
                } else {
                    pos.checked_add(len).ok_or_else(malformed)?
                });
                parts += 1;
            }
            0xff52 | 0xff53 => {
                let (prec, cb) = if marker == 0xff52 {
                    layers = layers.max(u64::from(word(data, 2)?));
                    if layers == 0 || layers > 32 || data.len() < 10 {
                        return Err(malformed());
                    }
                    // Scod and the SPcod bytes, excluding progression and MCT.
                    let mut style = [0u8; 37];
                    let fields = &data[5..];
                    style[0] = data[0];
                    style
                        .get_mut(1..=fields.len())
                        .ok_or_else(malformed)?
                        .copy_from_slice(fields);
                    g.style(&style[..=fields.len()])?
                } else {
                    g.style(data.get(1..).ok_or_else(malformed)?)?
                };
                precincts = precincts.max(prec);
                blocks = blocks.max(cb);
            }
            // QCD/QCC contain at most 3*levels+1 step sizes. Longer
            // arrays would be cloned for every component of every tile.
            0xff5c | 0xff5d if n <= 200 => (),
            // A.7.4 and A.7.5. Packed packet headers are contained
            // in the length-checked marker segment. They do not change
            // the geometry, number of precincts or number of layers.
            0xff60 if parts == 0 => (),
            0xff61 if tile_end.is_some() => (),
            0xff64 | 0xff55 | 0xff63 | 0xff5e | 0xff58 => (),
            _ => return Err(malformed()),
        }
        pos = next;
    }
    if tile_end.is_some() || parts == 0 || layers == 0 {
        return Err(malformed());
    }
    // One f32 plane per coded channel, interleaved output, tile
    // coefficients and transforms. Bound the additional vectors for
    // packets, tag trees, code blocks and per-tile component state.
    let packets = precincts.saturating_mul(layers);
    let structure = packets
        .saturating_mul(128)
        .saturating_add(precincts.saturating_mul(512))
        .saturating_add(blocks.saturating_mul(512))
        .saturating_add(g.tiles.saturating_mul(4096))
        .saturating_mul(g.components);
    // A reduced PDF decode checks the actual resolution again before
    // allocating sample buffers. Packet counts always use the full grid.
    let samples = g
        .pixels
        .min(max_samples)
        .saturating_mul(4 * g.components + g.expanded)
        .saturating_add(
            g.tile_x
                .saturating_mul(g.tile_y)
                .min(max_samples)
                .saturating_mul(16),
        );
    let structural = structure.saturating_add(parts.saturating_mul(512));
    let work = structure
        .saturating_add(samples)
        .saturating_add(parts.saturating_mul(512));
    // Full-resolution planes are bounded by max_pixels. Apply the
    // independent byte limit to the packet/block bookkeeping itself.
    if structural > max_bytes
        || work > max_bytes.saturating_add(max_pixels.saturating_mul(24))
        || work > g.pixels.saturating_mul(128).saturating_add(4 << 20)
    {
        return Err(Error::Image(
            "JPEG 2000 exceeds the decoder memory budget".into(),
        ));
    }
    Ok(())
}

#[test]
fn packed_packet_headers_and_trailing_bytes_do_not_change_tile_geometry() {
    let mut head = vec![0xff, 0x4f, 0xff, 0x51, 0, 41, 0, 0];
    for v in [256u32, 256, 0, 0, 256, 256, 0, 0] {
        head.extend(v.to_be_bytes());
    }
    head.extend([0, 1, 7, 1, 1]);
    head.extend([0xff, 0x52, 0, 12, 0, 0, 0, 1, 0, 0, 4, 4, 0, 1]);
    for main in [true, false] {
        let mut data = head.clone();
        if main {
            data.extend([0xff, 0x60, 0, 8, 0, 0, 0, 0, 1, 0]);
        }
        data.extend([
            0xff,
            0x90,
            0,
            10,
            0,
            0,
            0,
            0,
            0,
            if main { 14 } else { 20 },
            0,
            1,
        ]);
        if !main {
            data.extend([0xff, 0x61, 0, 4, 0, 0]);
        }
        data.extend([0xff, 0x93, 0, 0, 0, 0]);
        assert!(check_jpx(&data, PIXELS, ALLOCATION).is_ok());
        assert!(check_jpx(&data, 32, ALLOCATION).is_err());
    }
}
