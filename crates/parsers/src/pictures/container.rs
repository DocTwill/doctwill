//! HEIF/AVIF item and coded-plane checks. The container's ispe is not
//! proof of the geometry a codec will allocate. Inspect both, including
//! auxiliary planes and each use of a tile, before decoding any pixels.
use super::{be16, be32, check};
use doctwill_core::{Error, Limits, Result, invalid};
use heic_rs::{
    Mirror, Transform,
    boxes::BoxIter,
    meta::{Meta, iloc::Construction, iref::RefKind},
    props::ItemProps,
};
use std::collections::HashSet;

fn bad() -> Error {
    invalid("invalid or excessive picture item layout")
}

pub(super) fn metadata<'a>(bytes: &'a [u8], limits: &Limits) -> Result<Meta<'a>> {
    let mut seen = false;
    let mut entries = 0usize;
    for b in BoxIter::new(bytes) {
        let b = match b {
            Ok(b) => b,
            // A final box can be truncated after the complete primary
            // item. The decoder and item_data check every used extent.
            Err(_) if seen => break,
            Err(e) => return Err(invalid(e)),
        };
        entries += 1;
        if entries > limits.max_entries {
            return Err(bad());
        }
        if !b.is(b"meta") {
            continue;
        }
        if seen {
            return Err(bad());
        }
        seen = true;
        let mut fields = HashSet::new();
        for child in BoxIter::new(b.payload.get(4..).ok_or_else(bad)?) {
            let child = child.map_err(invalid)?;
            if !fields.insert(child.boxtype)
                && matches!(
                    &child.boxtype,
                    b"iloc" | b"iref" | b"iinf" | b"iprp" | b"pitm"
                )
            {
                return Err(bad());
            }
            let data = child.payload;
            match &child.boxtype {
                b"iloc" => {
                    // Zero-width extent fields can describe thousands of
                    // empty extents without spending any bytes on each.
                    if data.len() < 8 || data[4] & 15 == 0 {
                        return Err(bad());
                    }
                    let n = if data[0] < 2 {
                        u32::from(be16(data, 6)?)
                    } else {
                        be32(data, 6)?
                    };
                    if n as usize > limits.max_entries {
                        return Err(bad());
                    }
                }
                b"iprp" => {
                    for part in child.children() {
                        let part = part.map_err(invalid)?;
                        if part.is(b"ipma") && be32(part.payload, 4)? as usize > limits.max_entries
                        {
                            return Err(bad());
                        }
                        if part.is(b"ipco")
                            && part
                                .children()
                                .take(limits.max_entries.saturating_add(1))
                                .count()
                                > limits.max_entries
                        {
                            return Err(bad());
                        }
                    }
                }
                b"iref" | b"iinf" if data.len() > limits.max_entries.saturating_mul(256) => {
                    return Err(bad());
                }
                _ => (),
            }
        }
    }
    let meta = heic_rs::meta::parse(bytes).map_err(invalid)?;
    let mut ids = HashSet::new();
    let mut total = 0u64;
    for loc in &meta.locations {
        if !ids.insert(loc.id)
            || loc.construction == Construction::Item
            || loc.extents.len() > limits.max_entries
        {
            return Err(bad());
        }
        total = total
            .checked_add(loc.total_length().ok_or_else(bad)?)
            .ok_or_else(bad)?;
        if total > limits.max_media_bytes as u64 {
            return Err(Error::Limit("max_media_bytes", limits.max_media_bytes));
        }
    }
    if meta.items.len() > limits.max_entries
        || meta.refs.iter().map(|r| r.to.len()).sum::<usize>() > limits.max_entries
    {
        return Err(bad());
    }
    Ok(meta)
}

pub(super) fn properties<'a>(meta: &Meta<'a>, id: u32, limits: &Limits) -> Result<ItemProps<'a>> {
    let props = heic_rs::props::gather(&meta.props, id).map_err(invalid)?;
    let size = props.ispe.ok_or_else(bad)?;
    check(limits, size.width, size.height)?;
    Ok(props)
}

fn size(p: &ItemProps<'_>) -> Result<(u32, u32)> {
    let s = p.ispe.ok_or_else(bad)?;
    Ok((s.width, s.height))
}

pub(super) fn transforms(mut props: ItemProps<'_>) -> Result<Vec<Transform>> {
    // ISO 23008-12:2022 imir 0 exchanges top and bottom. heic-rs 0.1
    // names the axis using the earlier convention. Keep ipma order.
    let mut kinds = [false; 3];
    for op in &mut props.transforms {
        let i = match op {
            Transform::Crop(_) => 0,
            Transform::Rotate(_) => 1,
            Transform::Mirror(m) => {
                *m = match m {
                    Mirror::LeftRight => Mirror::TopBottom,
                    Mirror::TopBottom => Mirror::LeftRight,
                };
                2
            }
        };
        if std::mem::replace(&mut kinds[i], true) {
            return Err(bad());
        }
    }
    Ok(props.transforms)
}

pub(super) fn heic(bytes: &[u8], limits: &Limits) -> Result<heic_rs::Image> {
    let meta = metadata(bytes, limits)?;
    let primary = meta.primary;
    let p = properties(&meta, primary, limits)?;
    let dims = size(&p)?;
    let transforms = transforms(p)?;
    let mut budget = limits.max_media_bytes;
    plane(&meta, bytes, primary, dims, limits, &mut budget)?;
    for reference in &meta.refs {
        // The decoder combines the first alpha item with the primary.
        // Depth, portrait mattes and HDR gain maps can have their own
        // resolution or codec and are never decoded for this picture.
        if reference.kind == RefKind::Auxl
            && reference.to.contains(&primary)
            && heic_rs::props::gather(&meta.props, reference.from).is_ok_and(|props| {
                props
                    .auxc
                    .is_some_and(|a| a.kind == heic_rs::props::simple::AuxKind::Alpha)
            })
        {
            plane(&meta, bytes, reference.from, dims, limits, &mut budget)?;
            break;
        }
    }
    let options = heic_rs::DecodeOptions {
        max_pixels: Some(limits.max_pixels),
        layout: heic_rs::PixelLayout::Rgba8,
        apply_transforms: false,
        decode_alpha: true,
        ..Default::default()
    };
    let image = heic_rs::decode(bytes, &options).map_err(invalid)?;
    heic_rs::transform::apply_all(image, &transforms).map_err(invalid)
}

fn plane(
    meta: &Meta<'_>,
    bytes: &[u8],
    id: u32,
    dims: (u32, u32),
    limits: &Limits,
    budget: &mut usize,
) -> Result<()> {
    let props = properties(meta, id, limits)?;
    if size(&props)? != dims {
        return Err(bad());
    }
    if !meta.item(id).ok_or_else(bad)?.is_grid() {
        return coded(meta, bytes, id, &props, limits, budget).map(drop);
    }
    let grid =
        heic_rs::grid::parse(&meta.item_data(bytes, id).map_err(invalid)?).map_err(invalid)?;
    let items = heic_rs::meta::iref::targets(&meta.refs, id, RefKind::Dimg);
    if (grid.output_width, grid.output_height) != dims
        || grid.tile_count() != items.len() as u64
        || items.len() > limits.max_entries
    {
        return Err(bad());
    }
    let mut tile = None;
    let mut pixels = 0u64;
    for &item in items {
        let p = properties(meta, item, limits)?;
        let (w, h) = size(&p)?;
        // A tile may overhang the right or bottom edge only. Entirely
        // invisible columns or rows can make a tiny canvas cost gigabytes.
        if dims.0.div_ceil(w) != grid.columns
            || dims.1.div_ceil(h) != grid.rows
            || tile.replace((w, h)).is_some_and(|prev| prev != (w, h))
        {
            return Err(bad());
        }
        let coded = coded(meta, bytes, item, &p, limits, budget)?;
        pixels = pixels.checked_add(coded).ok_or_else(bad)?;
        if pixels > limits.max_pixels {
            return Err(Error::Limit("max_pixels", limits.max_pixels as usize));
        }
    }
    Ok(())
}

fn coded(
    meta: &Meta<'_>,
    bytes: &[u8],
    id: u32,
    p: &ItemProps<'_>,
    limits: &Limits,
    budget: &mut usize,
) -> Result<u64> {
    if !meta.item(id).is_some_and(|item| item.is_hevc()) {
        return Err(bad());
    }
    let hvcc = p.hvcc.as_ref().ok_or_else(bad)?;
    let sets = hvcc.parameter_sets();
    let mut dims = None;
    for nal in &sets {
        *budget = budget.checked_sub(nal.len()).ok_or_else(bad)?;
        if nal.first().is_some_and(|b| b >> 1 & 63 == 33) {
            if dims.is_some() {
                return Err(bad());
            }
            dims = Some(sps(nal)?);
        }
    }
    let (w, h) = dims.ok_or_else(bad)?;
    check(limits, w, h)?;
    let info = heic_rs::hevc::probe(&sets).map_err(invalid)?;
    let (iw, ih) = size(p)?;
    // A conformance window can crop more than one coding tree unit,
    // for example to select one view from a stereo pair. The full
    // coded area has already passed check and counts toward grid work.
    if (iw, ih) != (info.width, info.height) || iw > w || ih > h {
        return Err(bad());
    }
    let data = meta.item_data(bytes, id).map_err(invalid)?;
    *budget = budget.checked_sub(data.len()).ok_or_else(bad)?;
    let mut reader = heic_rs::reader::Reader::new(&data);
    let mut n = 0;
    while !reader.is_empty() {
        n += 1;
        if n > limits.max_entries {
            return Err(bad());
        }
        let len = reader
            .uint(hvcc.length_size, "NAL length")
            .map_err(invalid)?;
        let nal = reader
            .take(usize::try_from(len).map_err(invalid)?, "NAL")
            .map_err(invalid)?;
        if nal.len() < 2 {
            return Err(bad());
        }
        // Camera tiles may begin with an in-band copy of hvcC. Do not
        // allow any new parameter set to override the checked dimensions.
        if matches!(nal[0] >> 1 & 63, 32..=34) && !sets.contains(&nal) {
            return Err(bad());
        }
    }
    Ok(u64::from(w) * u64::from(h))
}

/// H.265 clauses 7.3.2.2 and 7.3.3. Bound the uncropped SPS dimensions.
/// This is independent of the smaller conformance window returned by probe.
fn sps(nal: &[u8]) -> Result<(u32, u32)> {
    let mut raw = [0u8; 160];
    let mut n = 0;
    let mut zeros = 0;
    for &byte in nal.get(2..).ok_or_else(bad)? {
        // Match the decoder even on a malformed run of three or more
        // zeros. A one-byte shift here changes both coded dimensions.
        if zeros >= 2 && byte == 3 {
            zeros = 0;
            continue;
        }
        raw[n] = byte;
        n += 1;
        if n == raw.len() {
            break;
        }
        zeros = if byte == 0 { zeros + 1 } else { 0 };
    }
    let mut bits = Bits::new(&raw[..n]);
    bits.read(4)?;
    let layers = bits.read(3)?;
    bits.skip(97)?;
    if layers > 0 {
        let flags = bits.read(16)?;
        for i in 0..layers {
            let v = (flags >> (14 - 2 * i)) & 3;
            bits.skip(if v & 2 != 0 { 88 } else { 0 } + if v & 1 != 0 { 8 } else { 0 })?;
        }
    }
    bits.ue()?;
    if bits.ue()? == 3 {
        bits.skip(1)?;
    }
    Ok((bits.ue()?, bits.ue()?))
}

struct Bits<'a> {
    b: &'a [u8],
    pos: usize,
}
impl<'a> Bits<'a> {
    fn new(b: &'a [u8]) -> Self {
        Self { b, pos: 0 }
    }
    fn skip(&mut self, n: usize) -> Result<()> {
        self.pos = self.pos.checked_add(n).ok_or_else(bad)?;
        if self.pos > self.b.len() * 8 {
            return Err(bad());
        }
        Ok(())
    }
    fn read(&mut self, n: usize) -> Result<u32> {
        let first = self.pos;
        self.skip(n)?;
        let mut value = 0;
        for i in first..self.pos {
            value = (value << 1) | u32::from(self.b[i / 8] >> (7 - i % 8) & 1);
        }
        Ok(value)
    }
    fn ue(&mut self) -> Result<u32> {
        let mut n = 0;
        while self.read(1)? == 0 {
            n += 1;
            if n > 30 {
                return Err(bad());
            }
        }
        Ok((1 << n) - 1 + self.read(n)?)
    }
}

/// AV1 sequence_header_obu (AV1 section 5.5). The maximum frame size
/// controls native buffers. Check the coded sequence, including alpha,
/// before allowing even the first frame into the native decoder.
fn av1(mut data: &[u8], declared: (u32, u32), limits: &Limits) -> Result<()> {
    let mut sequence = false;
    let mut frame = false;
    let mut count = 0;
    while !data.is_empty() {
        count += 1;
        if count > limits.max_entries {
            return Err(bad());
        }
        let header = data[0];
        let kind = header >> 3 & 15;
        if header & 0x83 != 2 {
            return Err(bad());
        }
        data = data
            .get(1 + usize::from(header & 4 != 0)..)
            .ok_or_else(bad)?;
        let mut len = 0u64;
        for n in 0..8 {
            let (&byte, tail) = data.split_first().ok_or_else(bad)?;
            data = tail;
            len |= u64::from(byte & 127) << (7 * n);
            if byte & 128 == 0 {
                break;
            }
            if n == 7 {
                return Err(bad());
            }
        }
        let (body, tail) = data
            .split_at_checked(usize::try_from(len).map_err(invalid)?)
            .ok_or_else(bad)?;
        data = tail;
        if matches!(kind, 3 | 6) {
            if !sequence || frame {
                return Err(bad());
            }
            frame = true;
        }
        if kind != 1 {
            continue;
        }
        if sequence || frame {
            return Err(bad());
        }
        sequence = true;
        let mut bits = Bits::new(body);
        bits.skip(4)?;
        if bits.read(1)? != 0 {
            bits.skip(5)?;
        } else {
            // A timed operating point is a video sequence. Restrict this
            // still-image path to sequences with a bounded first frame.
            if bits.read(1)? != 0 {
                return Err(bad());
            }
            let delay = bits.read(1)? != 0;
            let n = bits.read(5)? + 1;
            for _ in 0..n {
                bits.skip(12)?;
                if bits.read(5)? > 7 {
                    bits.skip(1)?;
                }
                if delay && bits.read(1)? != 0 {
                    bits.skip(4)?;
                }
            }
        }
        let wx = bits.read(4)? as usize + 1;
        let hy = bits.read(4)? as usize + 1;
        let (w, h) = (bits.read(wx)? + 1, bits.read(hy)? + 1);
        check(limits, w, h)?;
        if (w, h) != declared {
            return Err(invalid("AV1 frame does not match image spatial extents"));
        }
    }
    if !sequence || !frame {
        return Err(bad());
    }
    Ok(())
}

/// The size of the picture before it is turned or cut.
#[cfg(target_family = "wasm")]
pub(super) fn avif_size(bytes: &[u8], limits: &Limits) -> Result<(u32, u32)> {
    let meta = metadata(bytes, limits)?;
    size(&properties(&meta, meta.primary, limits)?)
}

pub(super) fn avif<'a>(
    bytes: &'a [u8],
    limits: &Limits,
) -> Result<(std::borrow::Cow<'a, [u8]>, Vec<Transform>, bool)> {
    use std::borrow::Cow;
    let meta = metadata(bytes, limits)?;
    let props = properties(&meta, meta.primary, limits)?;
    let dims = size(&props)?;
    let mut alpha = None;
    for r in &meta.refs {
        if r.kind == RefKind::Auxl && r.to.contains(&meta.primary) {
            let aux = heic_rs::props::gather(&meta.props, r.from).map_err(invalid)?;
            if aux
                .auxc
                .is_some_and(|p| p.kind == heic_rs::props::simple::AuxKind::Alpha)
                && (aux.ispe.is_some_and(|p| (p.width, p.height) != dims)
                    || alpha.replace(r.from).is_some())
            {
                return Err(bad());
            }
        }
    }
    for id in [Some(meta.primary), alpha].into_iter().flatten() {
        let loc = meta.location(id).ok_or_else(bad)?;
        // item_data assembles the bounded extents in file order. The
        // AV1 header must agree with the primary even without alpha ispe.
        if loc.construction != Construction::File || loc.extents.is_empty() {
            return Err(bad());
        }
        av1(&meta.item_data(bytes, id).map_err(invalid)?, dims, limits)?;
    }
    let prem = meta.refs.iter().any(|r| {
        r.from == meta.primary
            && r.kind == RefKind::Other(*b"prem")
            && alpha.is_some_and(|a| r.to.contains(&a))
    });
    let mut data = Cow::Borrowed(bytes);
    // An AVIF sequence can carry an independently decodable primary
    // item. We already checked that item contains exactly one frame.
    if bytes.get(8..12) == Some(b"avis") {
        data.to_mut()[8..12].copy_from_slice(b"avif");
    }
    if prem {
        // Keep the decoder from unpremultiplying twice. Suppress only
        // the prem reference type in our private copy, then put the
        // premultiplied colours directly on white.
        let container = BoxIter::new(bytes)
            .require(b"meta", "meta")
            .map_err(invalid)?;
        let refs = BoxIter::new(container.payload.get(4..).ok_or_else(bad)?)
            .require(b"iref", "iref")
            .map_err(invalid)?;
        let body = refs.payload.get(4..).ok_or_else(bad)?;
        for r in BoxIter::new(body) {
            let r = r.map_err(invalid)?;
            if r.is(b"prem") {
                let start = (body.as_ptr() as usize) - (bytes.as_ptr() as usize) + r.offset + 4;
                data.to_mut()[start..start + 4].copy_from_slice(b"free");
            }
        }
    }
    Ok((data, transforms(props)?, prem))
}

#[test]
fn hevc_prevention_after_a_long_zero_run_keeps_the_coded_size() {
    // Single layer, profile and constraints ending in three zero bytes,
    // emulation-prevention byte, level, then two Exp-Golomb dimensions.
    let nal = [
        0x42, 1, 1, 1, 0x60, 0x11, 0x11, 0x11, 0x90, 0x11, 0x11, 0, 0, 0, 3, 0xce, 0xa0, 0, 0x1f,
        0xff, 0x20, 0, 0x3f, 0xfe, 0x40,
    ];
    assert_eq!(sps(&nal).unwrap(), (65528, 65528));
}
