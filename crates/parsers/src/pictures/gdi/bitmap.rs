//! Bitmap transfer records use a DIB or BITMAPINFO and a separate byte array.
use super::*;
use tiny_skia::{FilterQuality, PixmapPaint};
pub(super) struct Transfer {
    pub at: Point,
    pub size: Point,
    pub origin: Point,
    pub source: Point,
    pub rop: u32,
}

impl Drawing<'_> {
    fn transfer_cost(&mut self, op: &Transfer) -> Result<()> {
        let t = self.matrix()?;
        let size = t.get_scale();
        let (w, h) = (op.size.x.abs() * size.0, op.size.y.abs() * size.1);
        let canvas = self.canvas.as_ref().ok_or_else(short)?;
        let tiles = vector::tiles(canvas.width(), canvas.height());
        self.charge(((((w + 1.) * (h + 1.) * 4.) as u64).saturating_add(256)).saturating_mul(tiles))
    }
    pub(super) fn fill_path(&mut self, path: &Path, t: Transform, mix: u32) -> Result<()> {
        if self.dc.pattern.is_some() || mix != 13 {
            self.combine(path, t, mix, None)
        } else if let Some(color) = self.dc.fill {
            self.paint(path, t, color, None)
        } else {
            Ok(())
        }
    }

    /// Windows raster operations act on bytes after clipping, not on alpha.
    /// The same operation combines a bitmap pattern and a solid source.
    pub(super) fn combine(
        &mut self,
        path: &Path,
        t: Transform,
        mix: u32,
        pen: Option<Color>,
    ) -> Result<()> {
        let Some(map) = self.canvas.as_ref() else {
            return Ok(());
        };
        let (w, h) = (map.width(), map.height());
        self.path_cost(path, t)?;
        self.charge(u64::from(w) * u64::from(h))?;
        let mut coverage = Mask::new(w, h).ok_or_else(short)?;
        coverage.fill_path(path, self.dc.rule, false, t);
        let solid = pen.or(self.dc.fill).map(|c| {
            let c = c.to_color_u8();
            [c.red(), c.green(), c.blue()]
        });
        let mut origin = self.dc.origin;
        self.device.map_point(&mut origin);
        let map = self.canvas.as_mut().ok_or_else(short)?;
        for (i, px) in map.data_mut().as_chunks_mut::<4>().0.iter_mut().enumerate() {
            if coverage.data()[i] == 0 || self.dc.clip.as_ref().is_some_and(|m| m.data()[i] == 0) {
                continue;
            }
            let source = if let Some(c) = solid {
                c
            } else if let Some(pattern) = &self.dc.pattern {
                let x = (i as i64 % i64::from(w) - origin.x as i64)
                    .rem_euclid(i64::from(pattern.width()));
                let y = (i as i64 / i64::from(w) - origin.y as i64)
                    .rem_euclid(i64::from(pattern.height()));
                pattern.get_pixel(x as u32, y as u32).0
            } else {
                return Ok(());
            };
            for j in 0..3 {
                let (a, b) = (source[j], px[j]);
                px[j] = match mix {
                    1 => 0,
                    2 => !(a | b),
                    3 => !a & b,
                    4 => !a,
                    5 => a & !b,
                    6 => !b,
                    7 => a ^ b,
                    8 => !(a & b),
                    9 => a & b,
                    10 => !(a ^ b),
                    11 => b,
                    12 => !a | b,
                    13 => a,
                    14 => a | !b,
                    15 => a | b,
                    16 => 255,
                    _ => return Err(short()),
                };
            }
        }
        self.marks += 1;
        Ok(())
    }
    pub(super) fn alpha(&mut self, op: Transfer, info: &[u8], bits: &[u8], k: u32) -> Result<()> {
        self.transfer_cost(&op)?;
        let r = Record(info);
        if r.dword(0)? < 40
            || r.word(14)? != 32
            || !matches!(r.dword(16)?, 0 | 3)
            || op.source.x <= 0.
            || op.source.y <= 0.
            || op.origin.x < 0.
            || op.origin.y < 0.
            || op.size.x <= 0.
            || op.size.y <= 0.
        {
            self.miss(k);
            return Ok(());
        }
        let (w, h) = (r.dword(4)?, (r.dword(8)? as i32).unsigned_abs());
        super::super::check(self.limits, w, h)?;
        self.charge(u64::from(w) * u64::from(h))?;
        // AlphaBlend takes an upper-left source rectangle regardless
        // of the DIB's row order. Crop before scaling so the sampler
        // neither paints nor interpolates pixels outside this rectangle.
        let (left, top) = (op.origin.x as u32, op.origin.y as u32);
        let (cw, ch) = (op.source.x as u32, op.source.y as u32);
        if cw > w || ch > h || left > w - cw || top > h - ch {
            self.miss(k);
            return Ok(());
        }
        let bottom = r.long(8)? > 0.;
        let stride = w as usize * 4;
        let span = cw as usize * 4;
        let bits = Record(bits).slice(0, stride * h as usize)?;
        let mut map = Pixmap::new(cw, ch).ok_or_else(short)?;
        let alpha = op.rop >> 24 == 1;
        for (y, row) in map.data_mut().chunks_exact_mut(span).enumerate() {
            let y = top as usize + y;
            let start = if bottom { h as usize - y - 1 } else { y };
            let data = Record(bits).slice(start * stride + left as usize * 4, span)?;
            for (p, v) in row
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(data.as_chunks::<4>().0)
            {
                let a = if alpha { v[3] } else { 255 };
                *p = [v[2].min(a), v[1].min(a), v[0].min(a), a];
            }
        }
        let paint = PixmapPaint {
            quality: FilterQuality::Bilinear,
            opacity: ((op.rop >> 16) & 255) as f32 / 255.,
            ..PixmapPaint::default()
        };
        let t = Transform::from_scale(op.size.x / op.source.x, op.size.y / op.source.y)
            .post_translate(op.at.x, op.at.y)
            .post_concat(self.matrix()?);
        self.canvas.as_mut().ok_or_else(short)?.draw_pixmap(
            0,
            0,
            map.as_ref(),
            &paint,
            t,
            self.dc.clip.as_deref(),
        );
        self.marks += 1;
        Ok(())
    }
    pub(super) fn bitmap(&mut self, mut op: Transfer, bytes: &[u8], k: u32) -> Result<()> {
        if self.canvas.is_none() {
            return Ok(());
        }
        let matrix = self.matrix()?;
        let dest = Point::from_xy(op.at.x + op.size.x, op.at.y + op.size.y);
        let Ok(rect) = bounds(op.at, dest) else {
            return Ok(());
        };
        let path = PathBuilder::from_rect(rect);
        // [MS-WMF] ternary raster operations. Zero and one are black
        // and white, PATCOPY uses only the current brush, DSTCOPY is a no-op.
        match op.rop {
            0xaa0029 => return Ok(()),
            0x000042 => return self.paint(&path, matrix, Color::BLACK, None),
            0xff0062 => return self.paint(&path, matrix, Color::WHITE, None),
            0xf00021 => return self.fill_path(&path, matrix, 13),
            0x5a0049 => return self.fill_path(&path, matrix, 7),
            0xa000c9 => return self.fill_path(&path, matrix, 9),
            0xcc0020 => (),
            _ => {
                self.miss(k);
                return Ok(());
            }
        }
        if bytes.len() > self.limits.max_media_bytes {
            return Err(Error::Limit("max_media_bytes", self.limits.max_media_bytes));
        }
        self.transfer_cost(&op)?;
        // A short RLE stream can allocate the entire image before it
        // fails. Debit the source size even when no pixels are returned.
        let header = Record(bytes);
        if bytes.len() >= 12 {
            let (w, h) = if header.dword(0)? == 12 {
                (u32::from(header.word(4)?), u32::from(header.word(6)?))
            } else {
                (header.dword(4)?, (header.dword(8)? as i32).unsigned_abs())
            };
            self.charge(u64::from(w) * u64::from(h))?;
        }
        let image = match super::super::dib(bytes, self.limits) {
            Ok(p) => crate::picture::standard(p.image, p.turn),
            Err(err @ Error::Limit(..)) => return Err(err),
            Err(_) => {
                self.miss(k);
                return Ok(());
            }
        };
        let (w, h) = image.dimensions();
        if op.source.x == 0. || op.source.y == 0. {
            self.miss(k);
            return Ok(());
        }
        // DIB APIs number scanlines from the storage origin, unlike
        // BitBlt and StretchBlt which take device-context coordinates.
        if matches!(k, 80 | 81 | 0x0f43) && (header.dword(0)? == 12 || header.long(8)? > 0.) {
            op.origin.y = h as f32 - op.origin.y - op.source.y;
        }
        let sx = op.size.x / op.source.x;
        let sy = op.size.y / op.source.y;
        let x = op.at.x - op.origin.x * sx;
        let y = op.at.y - op.origin.y * sy;
        let t = Transform::from_scale(sx, sy)
            .post_translate(x, y)
            .post_concat(matrix);
        let mut map = Pixmap::new(w, h).ok_or_else(short)?;
        for (a, b) in map
            .data_mut()
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(image.as_raw().as_chunks::<3>().0)
        {
            *a = [b[0], b[1], b[2], 255];
        }
        let saved = self.dc.clip.clone();
        if op.origin != Point::zero()
            || op.source.x.abs() < w as f32
            || op.source.y.abs() < h as f32
        {
            self.clip(&path, matrix, 1, k)?;
        }
        let canvas = self.canvas.as_mut().ok_or_else(short)?;
        let paint = PixmapPaint {
            quality: FilterQuality::Bilinear,
            ..PixmapPaint::default()
        };
        canvas.draw_pixmap(0, 0, map.as_ref(), &paint, t, self.dc.clip.as_deref());
        self.dc.clip = saved;
        self.marks += 1;
        Ok(())
    }
}
