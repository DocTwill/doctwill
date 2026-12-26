//! [MS-EMFPLUS] 2.3.3.3, Header flag D means that standard EMF
//! drawing records accompany the EMF+ alternative. Use exactly one stream.
use super::*;
use sight::{CORNERS, Sight, rectangle};

mod grounds;

/// Whether a record holds EMF+ records.
pub(super) fn holds(k: u32, r: Record<'_>) -> bool {
    k == 70 && r.0.get(12..16) == Some(b"EMF+")
}

pub(super) fn dual(records: &[(u32, Record<'_>)]) -> Result<bool> {
    for (k, r) in records {
        if holds(*k, *r) && r.word(16)? == 0x4001 {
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
                } else {
                    d.cleared(argb(r.dword(0)?));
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
                            upright: false,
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

/// A path or region of EMF+ records, as far as a clip needs it.
enum Figure {
    Everything,
    /// The corners of one figure of straight lines.
    Lines(Vec<Point>),
    Other,
}

impl Figure {
    /// [MS-EMFPLUS] 2.2.1.6, EmfPlusPath: one figure of a few points.
    fn path(r: Record<'_>, at: usize) -> Result<Self> {
        let (count, flags) = (r.dword(at + 4)? as usize, r.dword(at + 8)?);
        // Relative points and packed kinds of points are left alone.
        if !(4..CORNERS).contains(&count) || flags & 0x1800 != 0 {
            return Ok(Self::Other);
        }
        let small = flags & 0x4000 != 0;
        let stride = if small { 4 } else { 8 };
        let mut points = Vec::with_capacity(count);
        for i in 0..count {
            let kind = r.slice(at + 12 + count * stride + i, 1)?[0] & 7;
            if kind != u8::from(i > 0) {
                return Ok(Self::Other);
            }
            let p = at + 12 + i * stride;
            points.push(if small {
                r.point(p)?
            } else {
                Point::from_xy(r.float(p)?, r.float(p + 4)?)
            });
        }
        Ok(Self::Lines(points))
    }
    fn corners(rect: Rect) -> Self {
        let (l, t, r, b) = (rect.left(), rect.top(), rect.right(), rect.bottom());
        Self::Lines([(l, t), (r, t), (r, b), (l, b)].map(Point::from).to_vec())
    }
    /// 2.2.1.8, EmfPlusRegion: a region of one node.
    fn region(r: Record<'_>) -> Result<Self> {
        Ok(match r.dword(8)? {
            0x1000_0000 => Self::corners(rect(r, 12, false)?),
            0x1000_0001 => Self::path(r, 16)?,
            0x1000_0003 => Self::Everything,
            _ => Self::Other,
        })
    }
}

/// The clip of the EMF+ records of a drawing whose other records draw the same. A viewer shows
/// one kind or the other, so words show for sure only where both clips do.
pub(super) struct Beside {
    pub clip: Sight,
    world: Transform,
    /// Pixels of the device in a unit of the page.
    scale: f32,
    dpi: f32,
    saved: HashMap<u32, (Sight, Transform, f32)>,
    figures: HashMap<u16, Figure>,
    grounds: Option<grounds::Grounds>,
    /// A record could not be read, so what follows cannot be told.
    lost: bool,
}

impl Beside {
    fn new() -> Self {
        Self {
            clip: Sight::default(),
            world: Transform::identity(),
            scale: 1.,
            dpi: 96.,
            saved: HashMap::new(),
            figures: HashMap::new(),
            grounds: None,
            lost: false,
        }
    }
    fn combine(&mut self, mode: u16, figure: &Figure, device: Transform) {
        let t = (self.world.post_scale(self.scale, self.scale)).post_concat(device);
        // 2.1.1.4, CombineMode: replace, intersect, union, exclusive or, exclude.
        let mode = match mode >> 8 & 15 {
            0 => 5,
            n @ (1 | 2 | 4) => u32::from(n),
            _ => 0,
        };
        let (area, hole) = match figure {
            Figure::Everything => (Sight::default(), None),
            Figure::Lines(corners) => {
                let mut corners = corners.clone();
                t.map_points(&mut corners);
                let found = rectangle(&corners).map(|span| (span, true));
                (Sight::only(found), found)
            }
            Figure::Other => (Sight::unknown(), None),
        };
        self.clip = self.clip.combined(mode, area, hole);
    }
    fn step(&mut self, k: u16, flags: u16, r: Record<'_>, device: Transform) -> Result<()> {
        let t = (self.world.post_scale(self.scale, self.scale)).post_concat(device);
        if let Some(grounds) = &mut self.grounds
            && grounds
                .step(k, flags, r, t, &self.clip, &self.figures)
                .is_err()
        {
            // Incomplete modern paint cannot establish contrast. Keep
            // following the clip even when the paint is not understood.
            self.grounds = None;
        }
        match k {
            0x4001 => {
                self.dpi = (r.dword(8)? as f32).max(1.);
                if flags & 1 != 0 {
                    self.grounds = Some(grounds::Grounds::default());
                }
            }
            0x4008 => {
                let figure = match flags >> 8 {
                    3 => Figure::path(r, 0)?,
                    4 => Figure::region(r)?,
                    _ => Figure::Other,
                };
                self.figures.insert(flags & 255, figure);
            }
            0x4025 | 0x4027 | 0x4028 => {
                if self.saved.len() >= 4096 {
                    return Err(short());
                }
                let id = r.dword(if k == 0x4027 { 32 } else { 0 })?;
                let state = (self.clip.clone(), self.world, self.scale);
                self.saved.insert(id, state);
                if k != 0x4025 {
                    // A container has a place of its own on the page.
                    self.clip = Sight::unknown();
                }
            }
            0x4026 | 0x4029 => {
                let state = self.saved.get(&r.dword(0)?).ok_or_else(short)?;
                (self.clip, self.world, self.scale) = state.clone();
            }
            0x4030 => {
                let unit = match flags & 255 {
                    3 => self.dpi / 72.,
                    4 => self.dpi,
                    5 => self.dpi / 300.,
                    6 => self.dpi / 25.4,
                    _ => 1.,
                };
                self.scale = unit * r.float(0)?;
            }
            0x402a => self.world = r.matrix(0)?,
            0x402b => self.world = Transform::identity(),
            0x402c..=0x402f => {
                let t = match k {
                    0x402c => r.matrix(0)?,
                    0x402d => Transform::from_translate(r.float(0)?, r.float(4)?),
                    0x402e => Transform::from_scale(r.float(0)?, r.float(4)?),
                    _ => Transform::from_rotate(r.float(0)?),
                };
                self.world = if flags & 0x2000 != 0 {
                    self.world.post_concat(t)
                } else {
                    self.world.pre_concat(t)
                };
            }
            0x4031 => self.clip = Sight::default(),
            0x4032 => self.combine(flags, &Figure::corners(rect(r, 0, false)?), device),
            0x4033 | 0x4034 => {
                let figure = self.figures.remove(&(flags & 255)).ok_or_else(short)?;
                self.combine(flags, &figure, device);
                self.figures.insert(flags & 255, figure);
            }
            0x4035 => {
                let t = (self.world.post_scale(self.scale, self.scale)).post_concat(device);
                let mut by = [Point::zero(), Point::from_xy(r.float(0)?, r.float(4)?)];
                t.map_points(&mut by);
                let by = Point::from_xy(by[1].x - by[0].x, by[1].y - by[0].y);
                self.clip = self.clip.moved(by);
            }
            _ => (),
        }
        Ok(())
    }
}

impl Drawing<'_> {
    /// While the words are gathered: the clip that EMF+ records set.
    pub(super) fn watch_plus(&mut self, data: &[u8]) {
        let device = self.device;
        let Some(scene) = &mut self.scene else {
            return;
        };
        let beside = scene.beside.get_or_insert_with(Beside::new);
        let mut rest = data.get(4..).unwrap_or_default();
        while !rest.is_empty() && !beside.lost {
            let head = Record(rest);
            let found = (|| {
                let (k, flags) = (head.word(0)?, head.word(2)?);
                let (n, size) = (head.dword(4)? as usize, head.dword(8)? as usize);
                if n < 12 || !n.is_multiple_of(4) || n > rest.len() || size > n - 12 {
                    return Err(short());
                }
                // Clips, whether or not they can be told.
                self.doubt |= matches!(k, 0x4032..=0x4035);
                beside.step(k, flags, Record(head.slice(12, size)?), device)?;
                Ok::<_, Error>(n)
            })();
            match found {
                Ok(n) => rest = rest.get(n..).unwrap_or_default(),
                Err(_) => beside.lost = true,
            }
        }
        if beside.lost {
            self.doubt = true;
            beside.clip = Sight::unknown();
        }
    }
}
