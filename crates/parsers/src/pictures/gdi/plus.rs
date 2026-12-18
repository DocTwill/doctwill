//! [MS-EMFPLUS] 2.3.3.3, Header flag D means that standard EMF
//! drawing records accompany the EMF+ alternative. Use exactly one stream.
use super::*;
pub(super) fn dual(records: &[(u32, Record<'_>)]) -> Result<bool> {
    for (k, r) in records {
        if *k == 70 && r.0.get(12..16) == Some(b"EMF+") && r.word(16)? == 0x4001 {
            return Ok(r.word(18)? & 1 != 0);
        }
    }
    Ok(false)
}

fn rect(r: Record<'_>, at: usize, small: bool) -> Result<Rect> {
    let (x, y, w, h) = if small {
        (
            r.small(at)?,
            r.small(at + 2)?,
            r.small(at + 4)?,
            r.small(at + 6)?,
        )
    } else {
        (
            r.float(at)?,
            r.float(at + 4)?,
            r.float(at + 8)?,
            r.float(at + 12)?,
        )
    };
    Rect::from_xywh(x, y, w, h).ok_or_else(short)
}
fn argb(v: u32) -> Color {
    let [b, g, r, a] = v.to_le_bytes();
    Color::from_rgba8(r, g, b, a)
}

pub(super) fn play(d: &mut Drawing<'_>, data: &[u8]) -> Result<()> {
    let mut rest = &data[4..];
    let mut records = 0usize;
    while !rest.is_empty() {
        records += 1;
        if records > d.limits.max_blocks {
            return Err(Error::Limit("max_blocks", d.limits.max_blocks));
        }
        let head = Record(rest);
        let k = u32::from(head.word(0)?);
        let flags = head.word(2)?;
        let n = head.dword(4)? as usize;
        let size = head.dword(8)? as usize;
        if n < 12 || !n.is_multiple_of(4) || size > n - 12 {
            return Err(short());
        }
        let r = Record(head.slice(12, size)?);
        rest = rest.get(n..).ok_or_else(short)?;
        let small = flags & 0x4000 != 0;
        let id = 0x10000 + u32::from(flags & 255);
        match k {
            0x4001 | 0x4002 | 0x4004 | 0x401e | 0x401f | 0x4021 | 0x4022 | 0x4024 => (),
            0x4008 if flags & 0xff00 == 0x0100 && r.dword(4)? == 0 => {
                d.insert(id, Object::Brush(Some(argb(r.dword(8)?))))?;
            }
            0x4008 if flags & 0xff00 == 0x0600 => {
                let length = r.dword(20)? as usize;
                if length > 1024 {
                    return Err(invalid("excessive EMF+ font family length"));
                }
                let name = text::utf16(r.slice(24, length * 2)?);
                let style = r.dword(12)?;
                let height = r.float(4)?
                    * match r.dword(8)? {
                        3 => d.units / 72.,
                        4 => d.units,
                        5 => d.units / 300.,
                        6 => d.units / 25.4,
                        _ => 1.,
                    };
                d.insert(
                    id,
                    Object::Font(Arc::new(Font {
                        name,
                        height: -height,
                        weight: if style & 1 != 0 { 700 } else { 400 },
                        italic: style & 2 != 0,
                        underline: style & 4 != 0,
                        strikeout: style & 8 != 0,
                        ..Font::default()
                    })),
                )?;
            }
            0x4009 => {
                if let Some(map) = d.canvas.as_ref() {
                    d.charge(u64::from(map.width()) * u64::from(map.height()))?;
                    d.canvas.as_mut().ok_or_else(short)?.fill(argb(r.dword(0)?));
                    d.marks += 1;
                }
            }
            0x400a | 0x400e | 0x401c => {
                let color = if flags & 0x8000 != 0 {
                    argb(r.dword(0)?)
                } else if let Some(Object::Brush(Some(color))) =
                    d.objects.get(&(0x10000 + r.dword(0)?))
                {
                    *color
                } else {
                    d.miss(k);
                    continue;
                };
                if k == 0x401c {
                    let Some(Object::Font(font)) = d.objects.get(&id) else {
                        d.miss(k);
                        continue;
                    };
                    let font = Arc::clone(font);
                    let area = rect(r, 12, false)?;
                    let value = r.slice(28, r.dword(8)? as usize * 2)?;
                    let saved = d.dc.clone();
                    d.dc.font = font;
                    d.dc.ink = color;
                    d.dc.opaque = false;
                    if r.dword(4)? != u32::MAX {
                        d.miss(k);
                    }
                    d.text(
                        text::Text {
                            at: Point::from_xy(area.x(), area.y()),
                            value,
                            wide: true,
                            flags: 0,
                            area: None,
                            advances: Vec::new(),
                        },
                        k,
                    )?;
                    d.dc = saved;
                } else if k == 0x400a {
                    let count = r.dword(4)? as usize;
                    if count > d.limits.max_blocks {
                        return Err(short());
                    }
                    for i in 0..count {
                        let area = rect(r, 8 + i * if small { 8 } else { 16 }, small)?;
                        d.paint(&PathBuilder::from_rect(area), d.matrix()?, color, None)?;
                    }
                } else {
                    let area = rect(r, 4, small)?;
                    d.paint(
                        &PathBuilder::from_oval(area).ok_or_else(short)?,
                        d.matrix()?,
                        color,
                        None,
                    )?;
                }
            }
            0x4025 => d.save()?,
            0x4026 => d.restore(-1)?,
            0x402a => d.dc.world = r.matrix(0)?,
            0x402b => d.dc.world = Transform::identity(),
            0x402c..=0x402f => {
                let t = match k {
                    0x402c => r.matrix(0)?,
                    0x402d => Transform::from_translate(r.float(0)?, r.float(4)?),
                    0x402e => Transform::from_scale(r.float(0)?, r.float(4)?),
                    _ => Transform::from_rotate(r.float(0)?),
                };
                d.dc.world = if flags & 0x2000 != 0 {
                    d.dc.world.post_concat(t)
                } else {
                    d.dc.world.pre_concat(t)
                };
            }
            0x4031 => d.dc.clip = None,
            0x4032 => {
                let mode = match flags >> 8 & 15 {
                    0 => 5,
                    1 => 1,
                    2 => 2,
                    3 => 3,
                    4 => 4,
                    _ => {
                        d.miss(k);
                        continue;
                    }
                };
                d.clip(
                    &PathBuilder::from_rect(rect(r, 0, false)?),
                    d.matrix()?,
                    mode,
                    k,
                )?;
            }
            _ => d.miss(k),
        }
    }
    Ok(())
}
