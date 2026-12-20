//! [MS-EMF] records are DWORD-aligned and include their eight-byte header.
//! Make one measuring pass and then paint. Offsets in variable-size records
//! are relative to their record, never to another file or a memory address.
use super::*;
use super::{bitmap::Transfer, text::Text};

/// The records of an EMF and the frame they draw in.
struct Opened<'a> {
    records: Vec<(u32, Record<'a>)>,
    size: Point,
    device: Transform,
    units: f32,
    dual: bool,
    inconsistent: bool,
    ends: bool,
}

pub(super) fn render(bytes: &[u8], limits: &Limits, dpi: Option<u32>) -> Result<Page> {
    let opened = open(bytes, limits)?;
    let mut drawing = Drawing::new("EMF", opened.units, opened.device, limits);
    // Dual metafiles explicitly carry alternative drawing commands in
    // ordinary EMF. Painting both streams would darken or duplicate text.
    for paint in [false, true] {
        if paint {
            drawing.begin(opened.size, dpi)?;
            if opened.inconsistent {
                drawing.miss(1);
            }
            if !opened.ends {
                drawing.miss(14);
            }
        }
        for &(k, record) in &opened.records {
            drawing.emf(k, record, opened.dual)?;
        }
    }
    drawing.finish()
}

/// [MS-EMF] 2.3.3.4.3: an EMR_COMMENT_MULTIFORMATS holds the same picture in
/// other formats. Office for Mac puts a PDF there, signed `PDF `.
fn pdf<'a>(records: &[(u32, Record<'a>)]) -> Option<&'a [u8]> {
    const PDF: u32 = 0x5044_4620;
    records.iter().find_map(|&(k, r)| {
        if k != 70 || r.0.get(12..16) != Some(b"GDIC") || r.dword(16).ok()? != 0x4000_0004 {
            return None;
        }
        let count = (r.dword(36).ok()? as usize).min(16);
        (0..count).find_map(|i| {
            let at = 40 + 16 * i;
            if r.dword(at).ok()? != PDF {
                return None;
            }
            let (size, offset) = (
                r.dword(at + 8).ok()? as usize,
                r.dword(at + 12).ok()? as usize,
            );
            let data = r.slice(12usize.checked_add(offset)?, size).ok()?;
            data.starts_with(b"%PDF-").then_some(data)
        })
    })
}

pub(super) fn words<'a>(bytes: &'a [u8], limits: &Limits) -> Result<Drawn<'a>> {
    let opened = open(bytes, limits)?;
    let mut drawing = Drawing::new("EMF", opened.units, opened.device, limits);
    drawing.gather(opened.size);
    let walked = opened
        .records
        .iter()
        .try_for_each(|&(k, record)| drawing.emf(k, record, opened.dual));
    let words = drawing.words(walked)?;
    Ok(match pdf(&opened.records) {
        Some(data) => Drawn::Pdf(data, words),
        None => Drawn::Records(words),
    })
}

fn open<'a>(bytes: &'a [u8], limits: &Limits) -> Result<Opened<'a>> {
    let head = Record(bytes);
    if bytes.len() < 88 || head.dword(0)? != 1 || head.dword(4)? < 88 {
        return Err(invalid("invalid EMF header"));
    }
    // A comment is never an image source. In particular a comment-only
    // envelope holding another EMF must stop here, even if the inner length
    // disagrees with the comment record size.
    let body = head.dword(4)? as usize;
    if head.dword(52)? == 3
        && le32(bytes, body) == Some(70)
        && bytes.get(body..).and_then(|b| b.get(52..56)) == Some(b" EMF")
    {
        return Err(Error::Unsupported(
            "it is an EMF drawing, which is not rendered".into(),
        ));
    }
    let expected = head.dword(52)? as usize;
    if expected > 32768 {
        return Err(invalid("too many EMF records"));
    }
    if expected > limits.max_blocks {
        return Err(Error::Limit("max_blocks", limits.max_blocks));
    }
    let mut records = Vec::new();
    let mut start = 0;
    while start < bytes.len() {
        let k = head.dword(start)?;
        let len = head.dword(start + 4)? as usize;
        if len < 8 || !len.is_multiple_of(4) || records.len() >= 32768 {
            return Err(short());
        }
        if records.len() >= limits.max_blocks {
            return Err(Error::Limit("max_blocks", limits.max_blocks));
        }
        records.push((k, Record(head.slice(start, len)?)));
        start += len;
        if k == 14 {
            break;
        }
    }
    // A lone bitmap is a screenshot only if the complete wrapper was
    // verified by bitmap_in_emf. Do not trust a broken wrapper here.
    let ends = records.last().map(|p| p.0) == Some(14);
    let inconsistent = start != head.dword(48)? as usize || records.len() != expected;
    if records.get(1).is_some_and(|r| r.0 == 81) && records.len() <= 3 && (inconsistent || !ends) {
        return Err(invalid("invalid EMF bitmap wrapper"));
    }
    let first = head.pair(8)?;
    let last = head.pair(16)?;
    let extent = Point::from_xy(last.x - first.x + 1., last.y - first.y + 1.);
    if extent.x <= 0. || extent.y <= 0. || records.len() <= 2 {
        return Err(Error::Unsupported(
            "it is an EMF drawing, which is not rendered".to_string(),
        ));
    }
    let frame = head.pair(24)?;
    let end = head.pair(32)?;
    let (device, mm) = (head.pair(72)?, head.pair(80)?);
    let units = if device.x > 0. && mm.x > 0. {
        25.4 * device.x / mm.x
    } else {
        96.
    };
    let sx = 96. / units;
    let sy = if device.y > 0. && mm.y > 0. {
        96. * mm.y / (25.4 * device.y)
    } else {
        sx
    };
    // The frame in 0.01 mm, unlike the ink bounds in pixels, includes
    // margins. If a producer omitted the frame use the inclusive bounds.
    let (origin, size) = if end.x > frame.x && end.y > frame.y {
        (
            Point::from_xy(frame.x * 96. / 2540., frame.y * 96. / 2540.),
            Point::from_xy(
                (end.x - frame.x) * 96. / 2540.,
                (end.y - frame.y) * 96. / 2540.,
            ),
        )
    } else {
        (
            Point::from_xy(first.x * sx, first.y * sy),
            Point::from_xy(extent.x * sx, extent.y * sy),
        )
    };
    let device = Transform::from_scale(sx, sy).post_translate(-origin.x, -origin.y);
    let dual = plus::dual(&records)?;
    Ok(Opened {
        records,
        size,
        device,
        units,
        dual,
        inconsistent,
        ends,
    })
}

impl Drawing<'_> {
    /// While the words are gathered: clips that may hide part of the text, and the
    /// colours of solid fills.
    fn watch_emf(&mut self, k: u32, r: Record<'_>) {
        match k {
            30 => {
                let rect = r.pair(8).and_then(|p| bounds(p, r.pair(16)?)).ok();
                self.clipped(rect, self.matrix().ok());
            }
            // Offset, exclude and path clips.
            26 | 29 | 67 => self.hidden = true,
            75 => {
                let whole = || -> Option<bool> {
                    let n = r.dword(8).ok()? as usize;
                    let mode = r.dword(12).ok()?;
                    if n == 0 {
                        return Some(mode == 5);
                    }
                    let region = Record(r.slice(16, n).ok()?);
                    if region.dword(8).ok()? != 1 || !matches!(mode, 1 | 2 | 5) {
                        return Some(false);
                    }
                    let rect = bounds(region.pair(32).ok()?, region.pair(40).ok()?).ok();
                    Some(self.covers(rect, Some(self.device)))
                };
                if whole() != Some(true) {
                    self.hidden = true;
                }
            }
            // Areas filled with the brush of the context.
            3 | 8 | 42..=44 | 46 | 47 | 53 | 62 | 63 | 74 | 86 | 91 => self.filled(self.dc.fill),
            71 => {
                let brush = r.dword(28).ok().and_then(|id| self.brush_color(id));
                self.filled(brush);
            }
            76 if r.dword(88).ok() == Some(0) => match r.dword(40).ok() {
                Some(0x00F0_0021) => self.filled(self.dc.fill),
                Some(0x0000_0042) => self.filled(Some(Color::BLACK)),
                Some(0x00FF_0062) => self.filled(Some(Color::WHITE)),
                _ => (),
            },
            70 => {
                // EMF+ clips: SetClipRect, SetClipPath, SetClipRegion, OffsetClip.
                let data = r.dword(8).ok().and_then(|n| r.slice(12, n as usize).ok());
                if let Some(data) = data.filter(|d| d.starts_with(b"EMF+")) {
                    let mut at = 4;
                    while let (Some(kind), Some(size)) = (le16(data, at), le32(data, at + 4)) {
                        if matches!(kind, 0x4032..=0x4035) {
                            self.hidden = true;
                        }
                        if size < 12 {
                            break;
                        }
                        at += size as usize;
                    }
                }
            }
            _ => (),
        }
    }
    fn emf(&mut self, k: u32, r: Record<'_>, dual: bool) -> Result<()> {
        if self.pieces.is_some() {
            self.watch_emf(k, r);
        }
        match k {
            1 | 14 => (),
            9 => self.dc.win_size = r.pair(8)?,
            10 => self.dc.window = r.pair(8)?,
            11 => self.dc.view_size = r.pair(8)?,
            12 => self.dc.viewport = r.pair(8)?,
            13 => self.dc.origin = r.pair(8)?,
            17 => self.dc.mode = r.dword(8)?,
            18 => self.dc.opaque = r.dword(8)? == 2,
            19 => {
                self.dc.rule = if r.dword(8)? == 2 {
                    FillRule::Winding
                } else {
                    FillRule::EvenOdd
                }
            }
            20 => self.dc.mix = r.dword(8)?,
            21 => (), // DIB stretching uses the raster sampler.
            22 => self.dc.align = r.dword(8)?,
            24 => self.dc.ink = r.color(8)?,
            25 => self.dc.paper = r.color(8)?,
            27 => self.move_to(r.pair(8)?),
            28 => (), // The meta region is the current clip.
            29 | 30 => {
                let rect = bounds(r.pair(8)?, r.pair(16)?)?;
                if k == 30 {
                    self.intersect_rect(rect, self.matrix()?, k)?;
                } else {
                    self.clip(&PathBuilder::from_rect(rect), self.matrix()?, 4, k)?;
                }
            }
            31 | 32 => {
                let size = if k == 31 {
                    &mut self.dc.view_size
                } else {
                    &mut self.dc.win_size
                };
                let x = r.long(8)? / r.long(12)?;
                let y = r.long(16)? / r.long(20)?;
                if x.is_finite() && y.is_finite() && x != 0. && y != 0. {
                    size.x *= x;
                    size.y *= y;
                } else {
                    self.miss(k);
                }
            }
            33 => self.save()?,
            34 => {
                if self.restore(r.dword(8)? as i32).is_err() {
                    self.miss(k);
                }
            }
            35 | 36 => {
                let Ok(matrix) = r.matrix(8) else {
                    self.miss(k);
                    return Ok(());
                };
                let next = match if k == 35 { 4 } else { r.dword(32)? } {
                    1 => Transform::identity(),
                    2 => self.dc.world.pre_concat(matrix),
                    3 => self.dc.world.post_concat(matrix),
                    4 => matrix,
                    _ => return Err(short()),
                };
                if next.is_valid() && next.invert().is_some() {
                    self.dc.world = next;
                } else {
                    self.miss(k);
                }
            }
            37 => self.select(r.dword(8)?, k),
            38 | 95 => {
                let at = if k == 38 { 12 } else { 28 };
                let style = r.dword(at)?;
                if style & 15 > 6 || (k == 95 && r.dword(at + 8)? != 0) {
                    self.miss(k);
                }
                let pen = Pen {
                    style,
                    width: r.long(at + 4)?,
                    color: r.color(at + 12)?,
                };
                self.insert(r.dword(8)?, Object::Pen(pen))?;
            }
            39 => {
                let obj = self.brush(k, r.dword(12)?, r.color(16)?);
                self.insert(r.dword(8)?, obj)?;
            }
            40 => {
                self.objects.remove(&r.dword(8)?);
            }
            48 | 52 => (), // No indexed brush, so realising a palette has no effect.
            49 => self.insert(r.dword(8)?, Object::Palette)?,
            54 => self.line_to(r.pair(8)?)?,
            57 => self.dc.clockwise = r.dword(8)? == 2,
            58 => self.dc.miter = r.float(8)?.max(1.),
            59 => self.path = Some(PathBuilder::new()),
            60 => (),
            61 => match self.path.as_mut() {
                Some(path) => path.close(),
                None => self.miss(k),
            },
            62..=64 | 67 => {
                if let Some(path) = self.path.take().and_then(|pb| pb.finish()) {
                    if k == 67 {
                        self.clip(&path, self.matrix()?, r.dword(8)?, k)?;
                    } else {
                        self.shape(path, k != 64, k != 62)?;
                    }
                }
            }
            68 => self.path = None,
            70 => {
                let data = r.slice(12, r.dword(8)? as usize)?;
                if data.starts_with(b"EMF+") {
                    if !dual {
                        plus::play(self, data)?;
                    }
                } else if data.get(40..44) == Some(b" EMF") {
                    // Never recurse into comments, even when they hold a whole drawing.
                    self.miss(k);
                }
            }
            75 if self.canvas.is_some() => {
                let n = r.dword(8)? as usize;
                let mode = r.dword(12)?;
                if n == 0 && mode == 5 {
                    self.dc.clip = None;
                } else {
                    let region = Record(r.slice(16, n)?);
                    let count = region.dword(8)? as usize;
                    let mut path = PathBuilder::new();
                    if count > self.limits.max_entries {
                        return Err(short());
                    }
                    self.geometry(count.saturating_mul(5))?;
                    if count > 1024 {
                        return Err(invalid("excessive EMF clip region"));
                    }
                    // RGN_COPY is expressed directly in device space and
                    // replaces any prior mask. Office often repeats the
                    // same region for every label in a chart.
                    let key = region.slice(0, 32 + count * 16)?;
                    if mode == 5
                        && let Some((saved, rule, mask)) = &self.last_region
                        && key == saved
                        && self.dc.rule == *rule
                    {
                        self.dc.clip = Some(Arc::clone(mask));
                        return Ok(());
                    }
                    for i in 0..count {
                        let at = 32 + i * 16;
                        path.push_rect(bounds(region.pair(at)?, region.pair(at + 8)?)?);
                    }
                    if let Some(path) = path.finish() {
                        self.clip(&path, self.device, mode, k)?;
                        if mode == 5
                            && let Some(mask) = &self.dc.clip
                        {
                            self.last_region = Some((key.to_vec(), self.dc.rule, Arc::clone(mask)));
                        }
                    }
                }
            }
            94 if self.canvas.is_some() => {
                let info = r.slice(r.dword(16)? as usize, r.dword(20)? as usize)?;
                let bits = r.slice(r.dword(24)? as usize, r.dword(28)? as usize)?;
                let len = info.len().saturating_add(bits.len());
                if len > self.limits.max_media_bytes {
                    return Err(Error::Limit("max_media_bytes", self.limits.max_media_bytes));
                }
                let bitmap = [info, bits].concat();
                // Saved contexts and the object table can keep many patterns
                // alive after a brush is replaced. Limit their combined size
                // before decoding even a run-length compressed DIB.
                let mut limits = *self.limits;
                limits.max_pixels = self.pattern_pixels;
                let page = super::super::dib(&bitmap, &limits)?;
                let pattern = crate::picture::standard(page.image, page.turn);
                self.pattern_pixels -= u64::from(pattern.width()) * u64::from(pattern.height());
                self.charge(u64::from(pattern.width()) * u64::from(pattern.height()))?;
                self.insert(r.dword(8)?, Object::Pattern(Arc::new(pattern)))?;
            }
            82 => {
                let f = Font::read(r, 12, true)?;
                self.insert(r.dword(8)?, Object::Font(Arc::new(f)))?;
            }
            83 | 84 => {
                let flags = r.dword(52)?;
                let n = r.dword(44)? as usize;
                let wide = k == 84 || flags & 16 != 0;
                if n > 8192 {
                    return Err(invalid("metafile text run limit exceeded"));
                }
                if n > self.limits.max_blocks {
                    return Err(Error::Limit("max_blocks", self.limits.max_blocks));
                }
                let value = r.slice(r.dword(48)? as usize, n * if wide { 2 } else { 1 })?;
                let area = if flags & 6 != 0 {
                    bounds(r.pair(56)?, r.pair(64)?).ok()
                } else {
                    None
                };
                let dx = r.dword(72)? as usize;
                let mut advances = Vec::new();
                if dx != 0 && (self.canvas.is_some() || self.pieces.is_some()) {
                    for i in 0..n {
                        advances.push(if flags & 0x2000 != 0 {
                            r.pair(dx + 8 * i)?
                        } else {
                            Point::from_xy(r.long(dx + 4 * i)?, 0.)
                        });
                    }
                }
                self.text(
                    Text {
                        at: r.pair(36)?,
                        value,
                        flags,
                        wide,
                        advances,
                        area,
                    },
                    k,
                )?;
            }
            115 if r.dword(8)? == 0 => (), // LAYOUT_LTR
            98 if r.dword(8)? == 1 => (),  // ICM_OFF
            _ if self.canvas.is_none() => {
                // Records that paint lines, areas or pictures.
                self.inked |=
                    matches!(k, 2..=8 | 15 | 42..=47 | 55 | 62..=64 | 76..=81 | 85..=91 | 114);
            }
            2..=8 | 85..=91 => self.poly(k, r)?,
            15 => {
                let p = r.pair(8)?;
                let rect = Rect::from_xywh(p.x, p.y, 1., 1.).ok_or_else(short)?;
                self.paint(
                    &PathBuilder::from_rect(rect),
                    self.matrix()?,
                    r.color(16)?,
                    None,
                )?;
            }
            42 | 43 => {
                let (Ok(p), Ok(q)) = (r.pair(8), r.pair(16)) else {
                    self.miss(k);
                    return Ok(());
                };
                if [p.x, p.y, q.x, q.y].iter().any(|v| v.abs() > 16_777_216.) {
                    self.miss(k);
                    return Ok(());
                }
                let rect = bounds(p, q)?;
                self.shape(
                    if k == 42 {
                        PathBuilder::from_oval(rect).ok_or_else(short)?
                    } else {
                        PathBuilder::from_rect(rect)
                    },
                    true,
                    true,
                )?;
            }
            44 => self.round_rect(bounds(r.pair(8)?, r.pair(16)?)?, r.pair(24)?)?,
            45..=47 | 55 => self.arc(
                bounds(r.pair(8)?, r.pair(16)?)?,
                r.pair(24)?,
                r.pair(32)?,
                match k {
                    45 => arcs::Closure::Open,
                    46 => arcs::Closure::Chord,
                    47 => arcs::Closure::Pie,
                    _ => arcs::Closure::FromCurrent,
                },
            )?,
            76 | 77 | 80 | 81 | 114 => self.blit(r, k)?,
            _ => self.miss(k),
        }
        Ok(())
    }
    fn poly(&mut self, k: u32, r: Record<'_>) -> Result<()> {
        let small = k >= 85;
        let kind = if small { k - 83 } else { k };
        let stride = if small { 4 } else { 8 };
        let mut start = 28;
        let count = r.dword(24)? as usize;
        let (groups, total) = if kind >= 7 {
            start = 32 + count * 4;
            (count, r.dword(28)? as usize)
        } else {
            (1, count)
        };
        self.geometry(total)?;
        if total > self.limits.max_blocks || groups > self.limits.max_blocks {
            return Err(Error::Limit("max_blocks", self.limits.max_blocks));
        }
        let data = Record(r.slice(start, total * stride)?);
        let mut offset = 0;
        let mut pb = PathBuilder::new();
        for i in 0..groups {
            let n = if kind >= 7 {
                r.dword(32 + 4 * i)? as usize
            } else {
                total
            };
            if n == 0 {
                continue;
            }
            if n > total - offset {
                return Err(short());
            }
            let mut p = Vec::with_capacity(n);
            for j in offset..offset + n {
                p.push(if small {
                    data.point(j * 4)?
                } else {
                    data.pair(j * 8)?
                });
            }
            offset += n;
            let append = matches!(kind, 5 | 6);
            let first = if append { self.dc.current } else { p[0] };
            let points = if append { p.as_slice() } else { &p[1..] };
            let builder = if append {
                self.dc.current = p[n - 1];
                self.path.as_mut().unwrap_or(&mut pb)
            } else {
                &mut pb
            };
            if !append || builder.is_empty() {
                builder.move_to(first.x, first.y);
            }
            if matches!(kind, 2 | 5) {
                if !points.len().is_multiple_of(3) {
                    return Err(short());
                }
                for [a, b, c] in points.as_chunks::<3>().0 {
                    builder.cubic_to(a.x, a.y, b.x, b.y, c.x, c.y);
                }
            } else {
                for q in points {
                    builder.line_to(q.x, q.y);
                }
            }
            if matches!(kind, 3 | 8) {
                builder.close();
            }
        }
        if offset != total {
            return Err(short());
        }
        if let Some(path) = pb.finish() {
            self.shape(path, matches!(kind, 3 | 8), true)?;
        }
        Ok(())
    }
    fn blit(&mut self, r: Record<'_>, k: u32) -> Result<()> {
        let dibits = matches!(k, 80 | 81);
        let at = r.pair(24)?;
        let size = if k == 81 {
            r.pair(72)?
        } else if k == 80 {
            r.pair(40)?
        } else {
            r.pair(32)?
        };
        let (origin, source, off, rop) = if dibits {
            (
                r.pair(32)?,
                r.pair(40)?,
                48,
                if k == 80 { 0xcc0020 } else { r.dword(68)? },
            )
        } else {
            (
                r.pair(44)?,
                if k == 76 { size } else { r.pair(100)? },
                84,
                r.dword(40)?,
            )
        };
        let info = r.slice(r.dword(off)? as usize, r.dword(off + 4)? as usize)?;
        let bits = r.slice(r.dword(off + 8)? as usize, r.dword(off + 12)? as usize)?;
        let op = Transfer {
            at,
            size,
            origin,
            source,
            rop,
        };
        if k == 114 {
            // AlphaBlend has blend flags instead of a raster operation.
            return self.alpha(op, info, bits, k);
        }
        if info.len().saturating_add(bits.len()) > self.limits.max_media_bytes {
            return Err(Error::Limit("max_media_bytes", self.limits.max_media_bytes));
        }
        let mut bitmap = Vec::with_capacity(info.len() + bits.len());
        bitmap.extend_from_slice(info);
        bitmap.extend_from_slice(bits);
        self.bitmap(op, &bitmap, k)
    }
}
