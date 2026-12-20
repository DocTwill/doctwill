//! [MS-WMF] records are sized in words. A placeable header gives the
//! logical rectangle and units per inch. Without it use SetWindowExt.
use super::*;
use super::{bitmap::Transfer, text::Text};

/// The records of a WMF and the frame they draw in.
struct Opened<'a> {
    records: Vec<(u32, Record<'a>)>,
    first: Point,
    rect: Rect,
    size: Point,
    device: Transform,
    units: f32,
}

pub(super) fn render(bytes: &[u8], limits: &Limits, dpi: Option<u32>) -> Result<Page> {
    let opened = open(bytes, limits)?;
    let mut drawing = Drawing::new("WMF", opened.units, opened.device, limits);
    for paint in [false, true] {
        if paint {
            drawing.begin(opened.size, dpi)?;
        }
        drawing.frame_view(&opened);
        for &(k, record) in &opened.records {
            drawing.wmf(k, record)?;
        }
    }
    drawing.finish()
}

pub(super) fn words(bytes: &[u8], limits: &Limits) -> Result<Words> {
    let opened = open(bytes, limits)?;
    let mut drawing = Drawing::new("WMF", opened.units, opened.device, limits);
    drawing.gather(opened.size);
    drawing.frame_view(&opened);
    let walked = opened
        .records
        .iter()
        .try_for_each(|&(k, record)| drawing.wmf(k, record));
    drawing.words(walked)
}

fn open<'a>(bytes: &'a [u8], limits: &Limits) -> Result<Opened<'a>> {
    let file = Record(bytes);
    let placeable = file.dword(0)? == 0x9ac6cdd7;
    let start = if placeable { 22 } else { 0 };
    let head = Record(file.slice(start, 18)?);
    if head.word(2)? != 9 || !matches!(head.word(0)?, 1 | 2) {
        return Err(short());
    }
    let mut records = Vec::new();
    let mut pos = start + 18;
    let mut window = Point::zero();
    let mut extent = Point::zero();
    while pos < bytes.len() {
        let n = (file.dword(pos)? as usize)
            .checked_mul(2)
            .ok_or_else(short)?;
        if n < 6 {
            return Err(short());
        }
        let k = u32::from(file.word(pos + 4)?);
        let args = Record(file.slice(pos + 6, n - 6)?);
        if records.len() >= 32768 {
            return Err(invalid("too many WMF records"));
        }
        if records.len() >= limits.max_blocks {
            return Err(Error::Limit("max_blocks", limits.max_blocks));
        }
        records.push((k, args));
        if k == 0x020b {
            window = args.reverse(0)?;
        }
        if k == 0x020c && extent == Point::zero() {
            extent = args.reverse(0)?;
        }
        if k == 0 {
            break;
        }
        pos += n;
    }
    if records.last().map(|r| r.0) != Some(0) {
        return Err(invalid("missing WMF end"));
    }
    if records.len() == 1 {
        return Err(Error::Unsupported(
            "the WMF drawing has no painting records".into(),
        ));
    }
    let (first, end, units) = if placeable {
        (file.point(6)?, file.point(10)?, f32::from(file.word(14)?))
    } else {
        (
            window,
            Point::from_xy(window.x + extent.x, window.y + extent.y),
            96.,
        )
    };
    let rect = bounds(first, end)?;
    if units == 0. {
        return Err(short());
    }
    let scale = 96. / units;
    let device = Transform::from_translate(-rect.x(), -rect.y()).post_scale(scale, scale);
    let size = Point::from_xy(rect.width() * scale, rect.height() * scale);
    Ok(Opened {
        records,
        first,
        rect,
        size,
        device,
        units,
    })
}

impl Drawing<'_> {
    /// The placeable rectangle is also the default viewport.
    fn frame_view(&mut self, opened: &Opened<'_>) {
        self.dc.viewport = opened.first;
        self.dc.window = opened.first;
        self.dc.view_size = Point::from_xy(opened.rect.width(), opened.rect.height());
        self.dc.win_size = self.dc.view_size;
    }
    fn create(&mut self, obj: Object) -> Result<()> {
        // WMF assigns the lowest empty slot, reusing a deleted object.
        let id = self.vacant.pop_first().unwrap_or(self.objects.len() as u32);
        self.insert(id, obj)
    }
    /// While the words are gathered: clips that may hide part of the text, and the
    /// colours of solid fills.
    fn watch_wmf(&mut self, k: u32, r: Record<'_>) {
        match k {
            0x0416 => {
                let rect = r.reverse(0).and_then(|p| bounds(p, r.reverse(4)?)).ok();
                self.clipped(rect, self.matrix().ok());
            }
            // Exclude, region and offset clips.
            0x0415 | 0x012c | 0x0220 => self.hidden = true,
            // Areas filled with the brush of the context.
            0x0418 | 0x041b | 0x061c | 0x081a | 0x0830 | 0x0324 | 0x0538 | 0x012b | 0x0419
            | 0x0548 => self.filled(self.dc.fill),
            0x0228 => {
                let brush = r
                    .word(2)
                    .ok()
                    .and_then(|id| self.brush_color(u32::from(id)));
                self.filled(brush);
            }
            0x061d => match r.dword(0).ok() {
                Some(0x00F0_0021) => self.filled(self.dc.fill),
                Some(0x0000_0042) => self.filled(Some(Color::BLACK)),
                Some(0x00FF_0062) => self.filled(Some(Color::WHITE)),
                _ => (),
            },
            _ => (),
        }
    }
    fn wmf(&mut self, k: u32, r: Record<'_>) -> Result<()> {
        if self.pieces.is_some() {
            self.watch_wmf(k, r);
        }
        match k {
            0 | 0x0035 | 0x0234 => (),
            0x001e => self.save()?,
            0x0127 => self.restore(i32::from(r.word(0)? as i16))?,
            0x0102 => self.dc.opaque = r.word(0)? == 2,
            0x0103 => self.dc.mode = u32::from(r.word(0)?),
            0x0104 => self.dc.mix = u32::from(r.word(0)?),
            0x0106 => {
                self.dc.rule = if r.word(0)? == 2 {
                    FillRule::Winding
                } else {
                    FillRule::EvenOdd
                }
            }
            0x0107 => (),
            0x012e => self.dc.align = u32::from(r.word(0)?),
            0x0201 => self.dc.paper = r.color(0)?,
            0x0209 => self.dc.ink = r.color(0)?,
            0x020b => self.dc.window = r.reverse(0)?,
            0x020c => self.dc.win_size = r.reverse(0)?,
            0x020d => self.dc.viewport = r.reverse(0)?,
            0x020e => self.dc.view_size = r.reverse(0)?,
            0x020f | 0x0211 => {
                let p = if k == 0x020f {
                    &mut self.dc.window
                } else {
                    &mut self.dc.viewport
                };
                p.x += r.small(2)?;
                p.y += r.small(0)?;
            }
            0x0410 | 0x0412 => {
                let p = if k == 0x0410 {
                    &mut self.dc.win_size
                } else {
                    &mut self.dc.view_size
                };
                p.x *= r.small(6)? / r.small(4)?;
                p.y *= r.small(2)? / r.small(0)?;
            }
            0x0214 => self.move_to(r.reverse(0)?),
            0x0213 => self.line_to(r.reverse(0)?)?,
            0x012d => {
                let id = u32::from(r.word(0)?);
                self.select(
                    if id & 0x8000 != 0 {
                        0x80000000 | (id & 0x7fff)
                    } else {
                        id
                    },
                    k,
                );
            }
            0x01f0 => {
                let id = u32::from(r.word(0)?);
                if self.objects.remove(&id).is_some() {
                    self.vacant.insert(id);
                }
            }
            0x02fa => self.create(Object::Pen(Pen {
                color: r.color(6)?,
                width: r.small(2)?,
                style: u32::from(r.word(0)?),
            }))?,
            0x02fb => self.create(Object::Font(Arc::new(Font::read(r, 0, false)?)))?,
            0x02fc => {
                let brush = self.brush(k, u32::from(r.word(0)?), r.color(2)?);
                self.create(brush)?;
            }
            0x00f7 => self.create(Object::Palette)?,
            0x0a32 | 0x0521 => {
                let (at, flags, len, start, area) = if k == 0x0521 {
                    let n = usize::from(r.word(0)?);
                    (r.reverse(2 + n.next_multiple_of(2))?, 0, n, 2, None)
                } else {
                    let flags = u32::from(r.word(6)?);
                    let area = if flags & 6 != 0 {
                        Some(bounds(r.point(8)?, r.point(12)?)?)
                    } else {
                        None
                    };
                    (
                        r.reverse(0)?,
                        flags,
                        usize::from(r.word(4)?),
                        if area.is_some() { 16 } else { 8 },
                        area,
                    )
                };
                let value = r.slice(start, len)?;
                let dx = start + len.next_multiple_of(2);
                let mut advances = Vec::new();
                if k == 0x0a32 && r.0.len() >= dx + len * 2 {
                    for i in 0..len {
                        advances.push(Point::from_xy(r.small(dx + 2 * i)?, 0.));
                    }
                }
                self.text(
                    Text {
                        at,
                        flags,
                        value,
                        area,
                        wide: false,
                        advances,
                    },
                    k,
                )?;
            }
            _ if self.canvas.is_none() => {
                // Records that paint lines, areas or pictures.
                self.inked |= matches!(
                    k,
                    0x0228
                        | 0x0418
                        | 0x0419
                        | 0x041b
                        | 0x061c
                        | 0x0817
                        | 0x081a
                        | 0x0830
                        | 0x0324
                        | 0x0325
                        | 0x0538
                        | 0x0922
                        | 0x0940
                        | 0x0b23
                        | 0x0b41
                        | 0x0f43
                );
            }
            0x0415 | 0x0416 | 0x0418 | 0x041b => {
                let rect = bounds(r.reverse(0)?, r.reverse(4)?)?;
                let path = if k == 0x0418 {
                    PathBuilder::from_oval(rect).ok_or_else(short)?
                } else {
                    PathBuilder::from_rect(rect)
                };
                if k == 0x415 || k == 0x416 {
                    self.clip(&path, self.matrix()?, if k == 0x415 { 4 } else { 1 }, k)?;
                } else {
                    self.shape(path, true, true)?;
                }
            }
            0x061c => self.round_rect(bounds(r.reverse(4)?, r.reverse(8)?)?, r.reverse(0)?)?,
            0x0817 | 0x0830 | 0x081a => self.arc(
                bounds(r.reverse(8)?, r.reverse(12)?)?,
                r.reverse(4)?,
                r.reverse(0)?,
                match k {
                    0x0817 => arcs::Closure::Open,
                    0x0830 => arcs::Closure::Chord,
                    _ => arcs::Closure::Pie,
                },
            )?,
            0x0324 | 0x0325 | 0x0538 => {
                let poly = k == 0x0538;
                let groups = if poly { usize::from(r.word(0)?) } else { 1 };
                let mut pos = if poly { 2 + groups * 2 } else { 2 };
                let mut path = PathBuilder::new();
                for i in 0..groups {
                    let n = r.word(if poly { 2 + i * 2 } else { 0 })?;
                    self.geometry(n as usize)?;
                    for j in 0..n {
                        let p = r.point(pos)?;
                        if j == 0 {
                            path.move_to(p.x, p.y);
                        } else {
                            path.line_to(p.x, p.y);
                        }
                        pos += 4;
                    }
                    if k != 0x325 {
                        path.close();
                    }
                }
                if let Some(path) = path.finish() {
                    self.shape(path, k != 0x325, true)?;
                }
            }
            0x0f43 | 0x0b41 | 0x0940 => {
                let base = if k == 0x0f43 { 6 } else { 4 };
                let pos = if k == 0x0940 { base } else { base + 4 };
                let op = Transfer {
                    rop: r.dword(0)?,
                    origin: r.reverse(pos)?,
                    source: if k == 0x0940 {
                        r.reverse(pos + 4)?
                    } else {
                        r.reverse(base)?
                    },
                    size: r.reverse(pos + 4)?,
                    at: r.reverse(pos + 8)?,
                };
                self.bitmap(op, r.0.get(pos + 12..).ok_or_else(short)?, k)?;
            }
            // ESCAPE may contain another metafile, a program or a filename.
            // It is deliberately never interpreted.
            _ => self.miss(k),
        }
        Ok(())
    }
}
